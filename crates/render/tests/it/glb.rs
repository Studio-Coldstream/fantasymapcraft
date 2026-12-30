//! The 3D model of the map on its sheet (D99), read back by the tests' own reader of binary glTF:
//! its chunks and parts fit the file, its faces show the map above and plain paper behind, a rolled
//! sheet is the rolled mesh, and what does not fit or cannot be drawn is refused.

use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, NoProgress, RenderError, Target};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_render::ExportError;
use fantasymapcraft_render::glb::{METRES_PER_MU, Sheet, held_bytes, write_glb_within};
use fantasymapcraft_render::rolled::Surface;
use serde_json::Value;

use super::*;

const BACK: [u8; 3] = [200, 190, 170];

/// One surface of a model: its places, normals, places on the picture and faces.
struct Part {
    at: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    faces: Vec<[u32; 3]>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| f64::from(a[k]) - f64::from(b[k]))
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Part {
    /// The side a face shows from: the normal of its anticlockwise winding (glTF 2.0 §3.7.2.1).
    fn shows(&self, f: &[u32; 3]) -> [f64; 3] {
        let [a, b, c] = f.map(|i| self.at[i as usize]);
        let (u, v) = (sub(b, a), sub(c, a));
        [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
    }
}

/// Reads a `.glb`, checking its form as it goes (glTF 2.0 §3.6, §4.4): the front, the back, the
/// PNGs of each one's picture and the JSON.
fn read(file: &[u8]) -> (Part, Part, [Vec<u8>; 2], Value) {
    let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!((&file[..4], word(4), word(8)), (&b"glTF"[..], 2, file.len()), "the header and the length");
    let text = word(12);
    assert_eq!((&file[16..20], text % 4), (&b"JSON"[..], 0));
    let json: Value = serde_json::from_slice(&file[20..20 + text]).unwrap();
    let bin = 20 + text;
    assert_eq!((&file[bin + 4..bin + 8], word(bin) % 4, bin + 8 + word(bin)), (&b"BIN\0"[..], 0, file.len()));
    let bin = &file[bin + 8..];
    let length = json["buffers"][0]["byteLength"].as_u64().unwrap() as usize;
    assert!((length..length + 4).contains(&bin.len()), "padded by at most three bytes");
    let view = |i: &Value| {
        let v = &json["bufferViews"][i.as_u64().unwrap() as usize];
        let (at, len) = (v["byteOffset"].as_u64().unwrap() as usize, v["byteLength"].as_u64().unwrap() as usize);
        assert!(at + len <= length, "a view within the buffer");
        (at, &bin[at..at + len])
    };
    let words = |i: &Value, each: usize| -> (Vec<[u8; 4]>, Value) {
        let a = json["accessors"][i.as_u64().unwrap() as usize].clone();
        let (at, bytes) = view(&a["bufferView"]);
        assert_eq!((at % 4, bytes.len()), (0, a["count"].as_u64().unwrap() as usize * each * 4), "aligned, and as long as it says");
        (bytes.as_chunks::<4>().0.to_vec(), a)
    };
    let vec3 = |i: &Value| -> (Vec<[f32; 3]>, Value) {
        let (w, a) = words(i, 3);
        (w.as_chunks::<3>().0.iter().map(|p| p.map(f32::from_le_bytes)).collect(), a)
    };
    let part = |k: usize| {
        let p = &json["meshes"][0]["primitives"][k];
        let (at, a) = vec3(&p["attributes"]["POSITION"]);
        for k in 0..3 {
            // Read as the single precision a viewer compares them in.
            let says = |name: &str| a[name][k].as_f64().unwrap() as f32;
            let (lo, hi) = at.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
            assert_eq!((says("min"), says("max")), (lo, hi), "the bounds are the places' own");
        }
        let (normals, _) = vec3(&p["attributes"]["NORMAL"]);
        assert!(normals.iter().all(|n| (dot(sub(*n, [0.0; 3]), sub(*n, [0.0; 3])) - 1.0).abs() < 1e-5), "unit normals");
        let uv = match &p["attributes"]["TEXCOORD_0"] {
            Value::Null => Vec::new(),
            i => words(i, 2).0.as_chunks::<2>().0.iter().map(|p| p.map(f32::from_le_bytes)).collect(),
        };
        let faces: Vec<[u32; 3]> = words(&p["indices"], 1).0.as_chunks::<3>().0.iter().map(|f| f.map(u32::from_le_bytes)).collect();
        assert!(faces.iter().flatten().all(|&i| (i as usize) < at.len()), "faces of vertices there are");
        assert_eq!(normals.len(), at.len());
        Part { at, normals, uv, faces }
    };
    // Each part's material shows the picture of its own, cut where it is clear.
    let png = [0, 1].map(|k| {
        let material = &json["materials"][json["meshes"][0]["primitives"][k]["material"].as_u64().unwrap() as usize];
        assert_eq!(material["alphaMode"], "MASK");
        let texture = material["pbrMetallicRoughness"]["baseColorTexture"]["index"].as_u64().unwrap() as usize;
        let image = json["textures"][texture]["source"].as_u64().unwrap() as usize;
        view(&json["images"][image]["bufferView"]).1.to_vec()
    });
    (part(0), part(1), png, json)
}

/// Land on paper that leaves a clear margin, on a page of 96 by 64 map units.
fn map() -> (GridRect, DisplayList) {
    let mu = |n: i64| n * 1024;
    let page = GridRect::new(GridPoint::new(mu(-10), mu(5)), GridPoint::new(mu(86), mu(69)));
    let paper = fill(super::rect(mu(-6), mu(9), mu(82), mu(65)), PAPER);
    let land = fill(super::rect(mu(-6), mu(9), mu(30), mu(30)), LAND);
    (page, list(vec![group(CoreKind::WorldLand, 1.0, None, vec![paper, land])], Defs::default()))
}

fn write(dl: &DisplayList, target: Target, rolled: Option<&Surface>, allowance: u64) -> Result<Vec<u8>, ExportError> {
    let mut out = VecSink::default();
    write_glb_within(dl, target, Sheet { rolled, back: BACK }, &mut out, &CancelToken::new(), &NoProgress, allowance)?;
    Ok(out.0)
}

#[test]
fn a_flat_map_is_a_sheet_with_the_map_above_and_plain_paper_behind() {
    let (page, dl) = map();
    // A width of no whole bytes in the back's picture.
    let (w, h) = (99, 66);
    let target = Target::raster(page, w, h).unwrap();
    let (front, back, [png, behind], _) = read(&write(&dl, target, None, 1 << 30).unwrap());
    // Lying on the table, its middle at the origin, the size an SVG of it declares.
    for (k, side) in [(0, 96.0), (2, 64.0)] {
        let (lo, hi) = front.at.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
        assert!((f64::from(hi - lo) - side * METRES_PER_MU).abs() < 1e-6 && (hi + lo).abs() < 1e-6, "axis {k}: {lo} to {hi}");
    }
    // The picture the right way round: its left at −X, its top at −Z, away from the viewer.
    for (p, uv) in front.at.iter().zip(&front.uv) {
        assert_eq!((p[0] > 0.0, p[2] > 0.0), (uv[0] == 1.0, uv[1] == 1.0), "{p:?} shows {uv:?}");
    }
    assert!(front.faces.iter().all(|f| front.shows(f)[1] > 0.0), "the map shows from above");
    assert!(back.faces.iter().all(|f| back.shows(f)[1] < 0.0), "the back from below");
    assert!(back.at[0][1] >= 0.0 && back.at[0][1] < front.at[0][1], "the back lies on the table, under the map");
    assert_eq!(back.uv, front.uv, "the back is cut where the front is");
    // The picture is the map's, and where the paper is not, clear with the paper's colour; the back's
    // is that colour alone, clear in the same places.
    let mut plain = VecSink::default();
    fantasymapcraft_render::write_png(&dl, target, &mut plain, &CancelToken::new(), &NoProgress).unwrap();
    let (got, want) = (super::export::decode(&png), super::export::decode(&plain.0));
    let most = fantasymapcraft_render::picture::Most { side: w, pixels: u64::from(w * h) };
    let behind = fantasymapcraft_render::picture::decode(&behind, most).unwrap();
    assert_eq!((got.0, got.1, behind.width(), behind.height()), (w, h, w, h));
    for (b, f) in behind.rgba().as_chunks::<4>().0.iter().zip(got.2.as_chunks::<4>().0) {
        assert_eq!(*b, [BACK[0], BACK[1], BACK[2], if f[3] < 128 { 0 } else { 255 }]);
    }
    let mut clear = 0;
    for (g, w) in got.2.as_chunks::<4>().0.iter().zip(want.2.as_chunks::<4>().0) {
        if w[3] == 0 {
            clear += 1;
            assert_eq!(*g, [BACK[0], BACK[1], BACK[2], 0]);
        } else {
            assert_eq!(g, w);
        }
    }
    assert!(clear > 0, "the paper leaves a clear margin");
}

#[test]
fn a_rolled_map_is_the_rolled_mesh_with_its_back_a_sheets_thickness_behind() {
    const PX: u32 = 512;
    let (page, flat, rolled) = super::rolled::rolled_map(PX);
    let m = &rolled.mesh;
    let surface = Surface { positions: &m.positions, flat: &m.flat, normals: &m.normals, triangles: &m.triangles, rim: &m.rim };
    let (_, dl) = map();
    let target = Target::raster(page, flat.width(), flat.height()).unwrap();
    let (front, back, ..) = read(&write(&dl, target, Some(&surface), 1 << 30).unwrap());
    let faces: Vec<[u32; 3]> = m.triangles.iter().chain(&m.rim).copied().collect();
    assert_eq!((front.faces.len(), back.faces.len()), (faces.len(), faces.len()));
    let scale = METRES_PER_MU / 1024.0;
    let middle = [page.min().x + page.max().x, page.min().y + page.max().y].map(|c| c as f64 / 2.0);
    let side = [page.max().x - page.min().x, page.max().y - page.min().y].map(|c| c as f64);
    // Every face's corners where the mesh has them, showing the place on the map it has them at.
    let lifted = f64::from(front.at[front.faces[0][0] as usize][1]) - m.positions[m.triangles[0][0] as usize][2] * scale;
    let mut seen = vec![false; front.at.len()];
    for (f, t) in front.faces.iter().zip(&faces) {
        for (&i, &j) in f.iter().zip(t) {
            let (i, j) = (i as usize, j as usize);
            let (p, q) = (front.at[i], m.positions[j]);
            let want = [(q[0] - middle[0]) * scale, q[2] * scale + lifted, (q[1] - middle[1]) * scale];
            assert!((0..3).all(|k| (f64::from(p[k]) - want[k]).abs() < 1e-6), "{p:?} is not {want:?}");
            let on = [(m.flat[j][0] - page.min().x as f64) / side[0], (m.flat[j][1] - page.min().y as f64) / side[1]];
            assert!((0..2).all(|k| (f64::from(front.uv[i][k]) - on[k]).abs() < 1e-6));
            seen[i] = true;
        }
    }
    assert!(seen.iter().all(|&s| s), "no vertex that no face uses");
    assert!(front.at.len() < m.positions.len(), "the mesh has some, past the paper's edge");
    // Faces show from the side their normals point to, and the back's from the other.
    let agree = |p: &Part| p.faces.iter().filter(|f| dot(p.shows(f), sub(p.normals[f[0] as usize], [0.0; 3])) > 0.0).count();
    let most = faces.len() * 99 / 100;
    assert!(agree(&front) > most && agree(&back) > most, "{} and {} of {}", agree(&front), agree(&back), faces.len());
    assert!(front.normals.iter().any(|n| n[1] < -0.5), "the roll turns the map over");
    // The back is behind the front by the same little everywhere, against its normal.
    let gap = |i: usize| dot(sub(front.at[i], back.at[i]), sub(front.normals[i], [0.0; 3]));
    let thick = gap(0);
    assert!(thick > 0.0 && thick < side[0] * scale / 1000.0, "{thick} m");
    assert!((0..front.at.len()).all(|i| (gap(i) - thick).abs() < thick / 50.0));
    assert!(back.at.iter().all(|p| p[1] > -1e-6), "nothing under the table");
    // The faces reach the paper's torn edge everywhere: its pixels are all on one but for the thinnest
    // tips, so the edge is the picture's and not the grid's.
    let n = PX as usize;
    let mut covered = vec![false; n * n];
    for f in &front.faces {
        let uv = f.map(|i| front.uv[i as usize].map(|c| f64::from(c) * n as f64));
        let span = |k: usize| {
            let (lo, hi) = uv.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
            ((lo - 0.5).ceil().max(0.0) as usize)..((hi - 0.5).floor() + 1.0).clamp(0.0, n as f64) as usize
        };
        for y in span(1) {
            span(0).for_each(|x| covered[y * n + x] = true);
        }
    }
    let paper = flat.rgba().as_chunks::<4>().0.iter().map(|px| px[3] == 255);
    let (on, off) = paper.zip(&covered).filter(|(paper, _)| *paper).fold((0, 0), |(on, off), (_, c)| if *c { (on + 1, off) } else { (on, off + 1) });
    assert!(off * 5000 < on, "{off} pixels of the paper are on no face, {on} are");
}

/// A face that cannot be drawn is left out; a model that cannot be made or held is refused, and a
/// sink's refusal and a cancel stop it.
#[test]
fn what_cannot_be_written_is_left_out_or_refused() {
    let (page, dl) = map();
    let target = Target::raster(page, 96, 64).unwrap();
    let (lo, hi) = (page.min(), page.max());
    let corners = [[lo.x, lo.y], [hi.x, lo.y], [hi.x, hi.y], [lo.x, hi.y]].map(|p| p.map(|c| c as f64));
    let mut places = corners.map(|[x, y]| [x, y, 0.0]);
    places[1][2] = f64::NAN;
    let surface =
        Surface { positions: &places, flat: &corners, normals: &[[0.0, 0.0, 1.0]; 4], triangles: &[[0, 3, 2], [0, 2, 1], [0, 3, 9]], rim: &[[3, 1, 2]] };
    let (front, ..) = read(&write(&dl, target, Some(&surface), 1 << 30).unwrap());
    assert_eq!((front.faces.len(), front.at.len()), (1, 3), "only the face whose corners are all there");
    let none = Surface { triangles: &[[0, 2, 1]], rim: &[], ..surface };
    assert_eq!(write(&dl, target, Some(&none), 1 << 30), Err(ExportError::Render(RenderError::BadOutput)));

    // With as little room as it can be drawn in, a few rows at a time, it is the same file.
    let held = held_bytes(96, 64, 4);
    let sheet = Sheet { rolled: None, back: BACK };
    let go = CancelToken::new();
    let within = |allowance: u64| {
        let mut out = VecSink::default();
        write_glb_within(&dl, target, sheet, &mut out, &go, &NoProgress, allowance).map(|most| (most, out.0))
    };
    let (roomy, whole) = within(1 << 30).unwrap();
    let (tight, parts) = (0..).map(|k| held + k * 4096).find_map(|a| within(a).ok()).unwrap();
    assert!(tight < roomy, "drawn in smaller parts: {tight} bytes held, not {roomy}");
    assert!(parts == whole, "the same file");

    let mut out = VecSink::default();
    let short = write_glb_within(&dl, target, sheet, &mut out, &go, &NoProgress, held - 1);
    assert!(matches!(short, Err(ExportError::OverBudget { .. })), "{short:?}");
    assert!(out.0.is_empty(), "refused before anything is written");
    let stopped = CancelToken::new();
    stopped.cancel();
    let cancelled = write_glb_within(&dl, target, sheet, &mut out, &stopped, &NoProgress, 1 << 30);
    assert_eq!(cancelled, Err(ExportError::Render(RenderError::Cancelled)));
    let refused = write_glb_within(&dl, target, sheet, &mut Full, &go, &NoProgress, 1 << 30);
    assert!(matches!(refused, Err(ExportError::Write { .. })), "{refused:?}");
}

/// A sink with no room.
struct Full;

impl Sink for Full {
    fn write_all(&mut self, _: &[u8]) -> Result<(), IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Io, "no room"))
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}
