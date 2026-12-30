//! The map on its sheet of paper as a 3D model (D99): glTF 2.0 in one binary file (`.glb`, the
//! Khronos specification §4), which 3D programs, game engines and web viewers open.
//!
//! - **The sheet**: a rolled sheet's mesh ([`Surface`]) with the cells its edge cuts, or a quad over the target's area when the
//!   paper lies flat, as two surfaces: the front with the map's picture on it, and the back, the
//!   paper's colour alone, one sheet's thickness ([`THICKNESS`]) behind it along the normals. Each
//!   shows from its own side only, so a program that draws both sides still shows the nearer one.
//! - **Space**: metres, right-handed, `+Y` up (glTF's): the sheet lies on the table at `y = 0` with
//!   its middle at the origin, its top edge away (`−Z`), at the size an SVG of the same area
//!   declares (a map unit is a CSS pixel, 1/96 of an inch: [`METRES_PER_MU`]).
//! - **The pictures**: the flat raster of the target as a PNG in the file, drawn band by band. Where
//!   the paper is not, its pixels are clear and the material cuts them away (`MASK`); their colour
//!   is the back's, so a viewer blending neighbours has no dark line along the edge. The back has a
//!   picture of its own, the one colour with the same parts cut away (a bit a pixel).
//! - **Light** is the viewer's: no shading or shadow is drawn into the picture.
//!
//! **Bounds**: a `.glb` gives its length before its data, so the PNGs are held whole, compressed, in
//! blocks counted against the allowance before anything is drawn ([`held_bytes`]); the geometry is
//! written straight from the mesh. Faces with a vertex that is missing, not finite or past
//! [`MAX_COORDINATE`] are left out, and vertices no face uses are not written.
//! The same input gives the same bytes on every target: only `+ − × ÷ √` and the PNG writer's
//! pinned settings.

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_base::io::{IoRefusal, RefusalKind, Sink};
use fantasymapcraft_derive::{CancelToken, DisplayList, Progress, RenderError, Target};

use crate::ExportError;
use crate::png_export::{encoder_bytes, write_cut_png, write_raster_png};
use crate::raster::Raster;
use crate::rolled::{MAX_COORDINATE, Share, Surface, refused};

/// The media type of what [`write_glb_within`] writes.
pub const MEDIA_TYPE: &str = "model/gltf-binary";

/// A map unit in metres: a CSS pixel, 1/96 of an inch, as an SVG declares it.
pub const METRES_PER_MU: f64 = 0.0254 / 96.0;

/// How far the back lies behind the front, of the area's shorter side: a tenth of a millimetre on
/// a sheet 40 cm across, as paper is, and far thinner than the gap between a roll's turns.
pub const THICKNESS: f64 = 1.0 / 4000.0;

/// The sheet a model is made of.
#[derive(Clone, Copy, Debug)]
pub struct Sheet<'a> {
    /// The rolled sheet's mesh, its flat places on the target's area; `None` for a flat sheet.
    pub rolled: Option<&'a Surface<'a>>,
    /// The colour of its back.
    pub back: [u8; 3],
}

/// Bytes gathered before they are handed on.
const CHUNK: usize = 1 << 16;

/// The blocks the compressed picture is held in: none is ever copied to grow.
const BLOCK: usize = 1 << 18;

/// The most bytes the PNG of `height` rows of `row` bytes has: its compressor spends at most 12 bits
/// on a byte (`fdeflate` 0.3.7 `tables.rs`, `HUFFMAN_LENGTHS`), so half as much again, with room for
/// its chunks' headers and the fixed part.
fn png_bytes(row: u64, height: u32) -> u64 {
    let raw = (row + 1).saturating_mul(u64::from(height));
    (raw / 16).saturating_mul(25).saturating_add(CHUNK as u64)
}

/// What holding the PNG of `height` rows of `row` bytes takes: its blocks, the last one whole, and
/// their list.
fn png_held_bytes(row: u64, height: u32) -> u64 {
    let blocks = png_bytes(row, height).div_ceil(BLOCK as u64) + 1;
    blocks.saturating_mul(BLOCK as u64 + 3 * size_of::<Vec<u8>>() as u64)
}

/// The bytes of a row of the map's picture, and of the back's.
fn rows(width: u32) -> (u64, u64) {
    (u64::from(width) * 4, u64::from(width).div_ceil(8))
}

/// What [`write_glb_within`] holds at once beside the picture's parts as they are drawn, for a
/// picture of `width` by `height` pixels and a mesh of `vertices`: the compressed pictures, the
/// back's before it is compressed, their encoder, and which vertices are written.
pub fn held_bytes(width: u32, height: u32, vertices: usize) -> u64 {
    let (map, back) = rows(width);
    [png_held_bytes(map, height), png_held_bytes(back, height), back * u64::from(height), encoder_bytes(width), vertices as u64 * 8, CHUNK as u64 * 2]
        .into_iter()
        .fold(0, u64::saturating_add)
}

/// The compressed picture, in blocks, refused past `most` bytes.
struct Held {
    blocks: Vec<Vec<u8>>,
    len: u64,
    most: u64,
}

impl Held {
    /// Room for the PNG of `height` rows of `row` bytes.
    fn new(row: u64, height: u32) -> Held {
        let most = png_bytes(row, height);
        Held { blocks: Vec::with_capacity(most.div_ceil(BLOCK as u64) as usize + 1), len: 0, most }
    }
}

impl Sink for Held {
    fn write_all(&mut self, mut bytes: &[u8]) -> Result<(), IoRefusal> {
        self.len = self.len.saturating_add(bytes.len() as u64);
        if self.len > self.most {
            return Err(IoRefusal::new(RefusalKind::Io, "the picture is larger than it can be"));
        }
        while !bytes.is_empty() {
            if self.blocks.last().is_none_or(|b| b.len() == BLOCK) {
                self.blocks.push(Vec::with_capacity(BLOCK));
            }
            let Some(block) = self.blocks.last_mut() else { return Ok(()) };
            let (now, rest) = bytes.split_at(bytes.len().min(BLOCK - block.len()));
            block.extend_from_slice(now);
            bytes = rest;
        }
        Ok(())
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

/// Where the model's vertices are, from page quanta to metres.
struct Space {
    /// The area's middle and its sides, in quanta.
    middle: [f64; 2],
    corner: [f64; 2],
    sides: [f64; 2],
    /// Metres per quantum.
    scale: f64,
    /// The sheet's thickness, in quanta.
    thick: f64,
}

/// A vertex as the file holds it.
struct Vertex {
    front: [f32; 3],
    back: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

impl Space {
    fn new(target: Target) -> Space {
        let (lo, hi) = (target.area().min(), target.area().max());
        let corner = [lo.x as f64, lo.y as f64];
        let sides = [hi.x as f64 - corner[0], hi.y as f64 - corner[1]];
        Space {
            middle: [corner[0] + sides[0] / 2.0, corner[1] + sides[1] / 2.0],
            corner,
            sides,
            scale: METRES_PER_MU / QUANTA_PER_MU as f64,
            thick: sides[0].min(sides[1]) * THICKNESS,
        }
    }

    /// A vertex at `p` whose front faces along `n`, from `flat` on the flat sheet. The page's `x`
    /// runs along `X`, its `y`, down, along `Z`, and the height over the table up `Y`.
    fn vertex(&self, p: [f64; 3], n: [f64; 3], flat: [f64; 2]) -> Vertex {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        // A normal of no length or not a number: facing up.
        let n = if len.is_finite() && len > 1e-12 { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0, 0.0, 1.0] };
        let at = |behind: f64| {
            let q = [p[0] - n[0] * behind - self.middle[0], p[1] - n[1] * behind - self.middle[1], p[2] - n[2] * behind + self.thick];
            [(q[0] * self.scale) as f32, (q[2] * self.scale) as f32, (q[1] * self.scale) as f32]
        };
        Vertex {
            front: at(0.0),
            back: at(self.thick),
            normal: [n[0] as f32, n[2] as f32, n[1] as f32],
            uv: [((flat[0] - self.corner[0]) / self.sides[0]) as f32, ((flat[1] - self.corner[1]) / self.sides[1]) as f32],
        }
    }
}

/// The faces and vertices of a surface the file holds.
struct Shape<'a> {
    surface: &'a Surface<'a>,
    space: Space,
    /// The surface's vertices that a face uses, in order, and where each is among them.
    used: Vec<u32>,
    places: Vec<u32>,
    faces: usize,
}

impl<'a> Shape<'a> {
    fn new(surface: &'a Surface<'a>, space: Space) -> Shape<'a> {
        let count = surface.positions.len();
        let mut places = vec![u32::MAX; count];
        let mut faces = 0;
        for t in surface.faces().filter(|t| usable(surface, t)) {
            faces += 1;
            for &i in t {
                if let Some(p) = places.get_mut(i as usize) {
                    *p = 0;
                }
            }
        }
        let mut used = Vec::with_capacity(places.iter().filter(|&&p| p == 0).count());
        for (i, p) in (0u32..).zip(&mut places).filter(|(_, p)| **p == 0) {
            *p = used.len() as u32;
            used.push(i);
        }
        Shape { surface, space, used, places, faces }
    }

    fn vertices(&self) -> impl Iterator<Item = Vertex> + '_ {
        let s = self.surface;
        self.used.iter().filter_map(move |&i| {
            let i = i as usize;
            Some(self.space.vertex(*s.positions.get(i)?, *s.normals.get(i)?, *s.flat.get(i)?))
        })
    }

    /// Each face's vertices among those written; the back's turned round, to show from behind.
    fn faces(&self, back: bool) -> impl Iterator<Item = [u32; 3]> + '_ {
        self.surface.faces().filter(|t| usable(self.surface, t)).filter_map(move |t| {
            let at = |i: u32| self.places.get(i as usize).copied();
            let [a, b, c] = [at(t[0])?, at(t[1])?, at(t[2])?];
            Some(if back { [a, c, b] } else { [a, b, c] })
        })
    }
}

/// Whether every vertex of a face is there, finite and within [`MAX_COORDINATE`].
fn usable(surface: &Surface, t: &[u32; 3]) -> bool {
    let within = |v: &[f64]| v.iter().all(|c| c.abs() <= MAX_COORDINATE);
    t.iter().all(|&i| {
        let i = i as usize;
        surface.positions.get(i).is_some_and(|p| within(p)) && surface.flat.get(i).is_some_and(|f| within(f)) && surface.normals.get(i).is_some()
    })
}

/// The least and greatest of each coordinate.
fn bounds(points: impl Iterator<Item = [f32; 3]>) -> ([f32; 3], [f32; 3]) {
    points.fold(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]), |(mut lo, mut hi), p| {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
        (lo, hi)
    })
}

/// The parts of the binary chunk, in order, each its bytes: the front's places, normals, picture
/// places and faces, the back's places, normals and faces, and the two pictures.
struct Parts {
    bytes: [u64; 9],
}

impl Parts {
    fn of(shape: &Shape, map: u64, back: u64) -> Parts {
        let (v, f) = (shape.used.len() as u64, shape.faces as u64 * 12);
        Parts { bytes: [v * 12, v * 12, v * 8, f, v * 12, v * 12, f, map, back] }
    }

    fn total(&self) -> u64 {
        self.bytes.iter().sum()
    }
}

/// The file's JSON: what each part of the binary chunk is (glTF 2.0 §3 and §5).
fn json(shape: &Shape, parts: &Parts) -> String {
    let (v, i) = (shape.used.len(), shape.faces * 3);
    let triple = |p: [f32; 3]| format!("[{},{},{}]", p[0], p[1], p[2]);
    let place = |view: usize, (lo, hi): ([f32; 3], [f32; 3])| {
        format!(r#"{{"bufferView":{view},"componentType":5126,"count":{v},"type":"VEC3","min":{},"max":{}}}"#, triple(lo), triple(hi))
    };
    let floats = |view: usize, kind: &str| format!(r#"{{"bufferView":{view},"componentType":5126,"count":{v},"type":"{kind}"}}"#);
    let faces = |view: usize| format!(r#"{{"bufferView":{view},"componentType":5125,"count":{i},"type":"SCALAR"}}"#);
    let accessors = [
        place(0, bounds(shape.vertices().map(|v| v.front))),
        floats(1, "VEC3"),
        floats(2, "VEC2"),
        faces(3),
        place(4, bounds(shape.vertices().map(|v| v.back))),
        floats(5, "VEC3"),
        faces(6),
    ]
    .join(",");
    let mut at = 0;
    let views: Vec<String> = parts
        .bytes
        .iter()
        .enumerate()
        .map(|(k, &len)| {
            // What a graphics card takes it for: indices, vertices, or nothing (the pictures).
            let target = match k {
                3 | 6 => r#","target":34963"#,
                7 | 8 => "",
                _ => r#","target":34962"#,
            };
            let view = format!(r#"{{"buffer":0,"byteOffset":{at},"byteLength":{len}{target}}}"#);
            at += len;
            view
        })
        .collect();
    format!(
        concat!(
            r#"{{"asset":{{"version":"2.0","generator":"FantasyMapCraft"}},"scene":0,"scenes":[{{"nodes":[0]}}],"#,
            r#""nodes":[{{"mesh":0,"name":"Map"}}],"#,
            r#""meshes":[{{"name":"Map","primitives":["#,
            r#"{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}},"#,
            r#"{{"attributes":{{"POSITION":4,"NORMAL":5,"TEXCOORD_0":2}},"indices":6,"material":1}}]}}],"#,
            r#""materials":[{{"name":"Map","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"metallicFactor":0,"roughnessFactor":1}},"alphaMode":"MASK"}},"#,
            r#"{{"name":"Back of the paper","pbrMetallicRoughness":{{"baseColorTexture":{{"index":1}},"metallicFactor":0,"roughnessFactor":1}},"alphaMode":"MASK"}}],"#,
            r#""textures":[{{"sampler":0,"source":0}},{{"sampler":0,"source":1}}],"#,
            r#""samplers":[{{"magFilter":9729,"minFilter":9987,"wrapS":33071,"wrapT":33071}}],"#,
            r#""images":[{{"name":"Map","mimeType":"image/png","bufferView":7}},{{"name":"Back of the paper","mimeType":"image/png","bufferView":8}}],"#,
            r#""accessors":[{accessors}],"bufferViews":[{views}],"buffers":[{{"byteLength":{total}}}]}}"#,
        ),
        accessors = accessors,
        views = views.join(","),
        total = parts.total(),
    )
}

/// Numbers on their way to the sink, little-endian as glTF has them.
struct Out<'a> {
    sink: &'a mut dyn Sink,
    cancel: &'a CancelToken,
    pending: Vec<u8>,
}

impl Out<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<(), ExportError> {
        self.pending.extend_from_slice(bytes);
        if self.pending.len() >= CHUNK { self.flush() } else { Ok(()) }
    }

    fn floats<const N: usize>(&mut self, of: impl Iterator<Item = [f32; N]>) -> Result<(), ExportError> {
        of.flatten().try_for_each(|c| self.put(&c.to_le_bytes()))
    }

    fn indices(&mut self, of: impl Iterator<Item = [u32; 3]>) -> Result<(), ExportError> {
        of.flatten().try_for_each(|i| self.put(&i.to_le_bytes()))
    }

    fn flush(&mut self) -> Result<(), ExportError> {
        if self.cancel.is_cancelled() {
            return Err(RenderError::Cancelled.into());
        }
        self.sink.write_all(&self.pending).map_err(refused)?;
        self.pending.clear();
        Ok(())
    }
}

/// Writes `sheet` with the raster of `dl` over `target` (a raster target, whose area the sheet is
/// flat on) as its picture to `sink`, as a `.glb` (see the [module](self) docs), within `allowance`
/// bytes for drawing and writing (beside the display list, its scene and the mesh, which the caller
/// admits). Refused with [`ExportError::OverBudget`] before anything is drawn when the picture does
/// not fit, and as bad output when the mesh has no face to draw. Returns the most it holds at once.
pub fn write_glb_within(
    dl: &DisplayList,
    target: Target,
    sheet: Sheet<'_>,
    sink: &mut dyn Sink,
    cancel: &CancelToken,
    progress: &dyn Progress,
    allowance: u64,
) -> Result<u64, ExportError> {
    let (lo, hi) = (target.area().min(), target.area().max());
    let corners = [[lo.x, lo.y], [hi.x, lo.y], [hi.x, hi.y], [lo.x, hi.y]].map(|p| p.map(|c| c as f64));
    let flat_places = corners.map(|[x, y]| [x, y, 0.0]);
    let flat_sheet = Surface { positions: &flat_places, flat: &corners, normals: &[[0.0, 0.0, 1.0]; 4], triangles: &[[0, 3, 2], [0, 2, 1]], rim: &[] };
    let surface = sheet.rolled.unwrap_or(&flat_sheet);
    let drawing = Share { inner: progress, of: (9, 10) };
    let raster = Raster::prepare(dl, target, cancel, &drawing)?;
    let (width, height) = (raster.width(), raster.height());
    let held = held_bytes(width, height, surface.positions.len());
    if held > allowance {
        return Err(ExportError::OverBudget { needed: held, allowance });
    }
    let plan = raster.plan(allowance - held, 0, cancel, &drawing)?;
    let shape = Shape::new(surface, Space::new(target));
    if shape.faces == 0 {
        return Err(RenderError::BadOutput.into());
    }
    let (map_row, back_row) = rows(width);
    let (mut map, mut back) = (Held::new(map_row, height), Held::new(back_row, height));
    // Where the map's picture shows: at least half opaque, as the material cuts it.
    let mut cut = Vec::with_capacity((back_row * u64::from(height)) as usize);
    let mut keep = |pixels: &[u8]| {
        for row in pixels.chunks(map_row as usize) {
            cut.extend(row.chunks(4 * 8).map(|eight| (0..).zip(eight.as_chunks::<4>().0).fold(0u8, |bits, (k, px)| bits | (px[3] >> 7) << (7 - k))));
        }
    };
    write_raster_png(&raster, &plan.bands, &mut map, sheet.back, &mut keep, cancel, &drawing)?;
    drop(raster);
    write_cut_png(width, height, sheet.back, &cut, &mut back)?;
    drop(cut);

    let parts = Parts::of(&shape, map.len, back.len);
    let mut json = json(&shape, &parts);
    // Each chunk ends on a multiple of four: the JSON with spaces, the binary one with zeros.
    while !json.len().is_multiple_of(4) {
        json.push(' ');
    }
    let pad = (4 - parts.total() % 4) % 4;
    let (text, binary) = (json.len() as u64, parts.total() + pad);
    let word = |n: u64| u32::try_from(n).map(u32::to_le_bytes).map_err(|_| ExportError::from(RenderError::BadOutput));
    let mut out = Out { sink, cancel, pending: Vec::with_capacity(CHUNK + 64) };
    out.put(b"glTF")?;
    out.put(&2u32.to_le_bytes())?;
    out.put(&word(12 + 8 + text + 8 + binary)?)?;
    out.put(&word(text)?)?;
    out.put(b"JSON")?;
    out.put(json.as_bytes())?;
    out.put(&word(binary)?)?;
    out.put(b"BIN\0")?;
    out.floats(shape.vertices().map(|v| v.front))?;
    out.floats(shape.vertices().map(|v| v.normal))?;
    out.floats(shape.vertices().map(|v| v.uv))?;
    out.indices(shape.faces(false))?;
    out.floats(shape.vertices().map(|v| v.back))?;
    out.floats(shape.vertices().map(|v| v.normal.map(|c| -c)))?;
    out.indices(shape.faces(true))?;
    out.flush()?;
    for block in map.blocks.iter().chain(&back.blocks) {
        if cancel.is_cancelled() {
            return Err(RenderError::Cancelled.into());
        }
        out.sink.write_all(block).map_err(refused)?;
    }
    out.sink.write_all(&[0; 3][..pad as usize]).map_err(refused)?;
    progress.report(1, 1);
    Ok(held.saturating_add(plan.most))
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_derive::Pixels;

    use super::*;

    /// A picture that does not compress stays within what is counted for it before it is drawn.
    #[test]
    fn a_picture_of_noise_is_held_within_its_bound() {
        let (w, h) = (701, 503);
        let mut x = 0x9E37_79B9_7F4A_7C15_u64;
        let mut noise = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        };
        let rgba: Vec<u8> = (0..w * h).flat_map(|_| [noise(), noise(), noise(), 255]).collect();
        let raw = rgba.len() as u64;
        let mut held = Held::new(u64::from(w) * 4, h);
        crate::write_pixels_png(Pixels::new(w, h, rgba).unwrap(), &mut held).unwrap();
        assert!(held.len > raw * 3 / 4, "the noise does not compress: {} of {raw}", held.len);
        assert_eq!(held.blocks.iter().map(|b| b.len() as u64).sum::<u64>(), held.len);
        assert!(held.blocks.iter().map(|b| b.capacity() as u64).sum::<u64>() <= png_held_bytes(u64::from(w) * 4, h));
    }
}
