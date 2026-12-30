//! The rolled sheet's view (D239 RP2b; D17, D20): a mesh of the rolled sheet (`paper::roll::mesh`)
//! drawn with the flat sheet's picture as its texture, as the R3.3a spike's Blender check rendered
//! the same mesh (ROLL-REFERENCE §6), shaded by the spike's field model (§3).
//!
//! - **Projection**: oblique and parallel, `screen = (x − 0.2 z, y − 0.2 z)` (§1), in page quanta;
//!   the nearer of two faces is the one further along the view `(0.2, 0.2, 1)`, kept per pixel.
//! - **Faces**: a face whose winding on screen is its winding on the flat sheet shows the front, its
//!   picture sampled at the place on the flat sheet it came from (bilinear, premultiplied); one
//!   turned over shows the back, the paper's colour without the map's ink.
//! - **Light**: brightness against flat paper `b = (0.70·max(N·L, 0) + 0.47·(1 + N_z)/2 +
//!   0.5·(1 − N_z)/2) ÷ (0.70·L_z + 0.47)` with the sun towards `L = (−0.35, −0.55, 0.76)`, a sky and
//!   light bounced from the table (§3), shown as `b^(1/2.2)`: darker scales the colour, lighter moves
//!   it towards the colour at full strength. Flat paper facing up is drawn exactly as its picture.
//! - **Shadow and occlusion** (RP2c): the sun's share at a point is what a map of the mesh seen
//!   from the sun (the view's resolution when the mesh fits the window, coarser when the window
//!   shows only part of it) leaves lit of a square of samples about it, each
//!   compared with the point's own plane; the square widens with the distance to what hides it,
//!   found near the point and as far as the widest penumbra reaches (the 4° sun's penumbra). The sky's share is the same over nine maps, straight up and eight round at
//!   45° (a quarter of the view's resolution), each weighted by its cosine: the occlusion inside
//!   the roll and at its foot. Where no face is, the table under the pixel is lit the same way and
//!   drawn as black at `1 − b^(1/2.2)`: the roll's cast shadow, over any background.
//! - **Torn edges**: where the paper lies flat and no whole cell of the mesh is, the flat picture is
//!   shown, so its edge is the flat sheet's own; on a roll the cells the outline cuts are drawn too,
//!   each pixel where the picture is at least half there (#801). Those cells cast no shadow.
//! - **Not yet**: the sheen and the paper's rim (its cut edge).
//!
//! Pixels are premultiplied RGBA8 in sRGB, as the raster's; nothing is drawn where no face is. The
//! picture is taken as opaque paper: a face hides what is behind it whatever its alpha.
//!
//! **Bounds**: the window's pixels are counted before anything is allocated (20 bytes each, the
//! nearest face's depth and where on it, 4 for the image, and 12.5 for the light's maps, which keep
//! a floor of 4096 cells each however small the view);
//! each pixel is shaded once; a face with a vertex that is not finite or past
//! [`MAX_COORDINATE`] is passed over, and the cancel token is read at every row a face covers.
//! Canonical: only `+ − × ÷ √` and comparisons, serial, so the same mesh gives the same pixels.

use fantasymapcraft_base::io::Sink;
use fantasymapcraft_base::{Parallel, parallel::map};
use fantasymapcraft_derive::{CancelToken, DisplayList, InOrder, MAX_RASTER_SIDE, Pixels, Progress, RenderError, Target};

use crate::ExportError;
use crate::raster::Raster;
use fantasymapcraft_geom::{GridPoint, GridRect};

/// How far up a point's height moves it on screen, each way (§1's oblique view).
pub const TILT: f64 = 0.2;

/// The most pixels a rolled view has: its colour and its depth are held whole.
pub const MAX_ROLLED_PIXELS: u64 = 1 << 25;

/// The largest coordinate, height or flat place a drawn vertex may have, in page quanta.
pub const MAX_COORDINATE: f64 = (1u64 << 52) as f64;

/// The faces drawn between looks at the cancel token.
const CANCEL_EVERY: usize = 4096;

/// The fewest cells a light's map may be held to, however small the view.
const MIN_MAP_CELLS: usize = 1 << 12;

/// The sun's and the sky's least bias, in cells of their maps: the sky's maps are coarser, so the
/// tight turns of a roll still hide the sky from each other.
const SUN_BIAS: f64 = 1.5;
const SKY_BIAS: f64 = 0.5;

/// The widest the sun's penumbra is drawn each side, in cells of its map.
const MAX_PENUMBRA: f64 = 16.0;

/// A mesh of the rolled sheet, as `paper::roll::RolledMesh` holds it.
#[derive(Clone, Copy, Debug)]
pub struct Surface<'a> {
    /// Each vertex on the rolled sheet, in page quanta, and its height over the table.
    pub positions: &'a [[f64; 3]],
    /// Each vertex's place on the flat sheet, in page quanta.
    pub flat: &'a [[f64; 2]],
    /// Each vertex's unit normal on the front face.
    pub normals: &'a [[f64; 3]],
    /// Three vertex indices each.
    pub triangles: &'a [[u32; 3]],
    /// The faces of the cells the paper's outline cuts, past it in part: the picture cuts them.
    pub rim: &'a [[u32; 3]],
}

impl Surface<'_> {
    /// Every face: the whole ones, then the rim's.
    pub(crate) fn faces(&self) -> impl Iterator<Item = &[u32; 3]> {
        self.triangles.iter().chain(self.rim)
    }

    /// The face [`Surface::faces`] gives `k`th.
    fn nth(&self, k: usize) -> Option<&[u32; 3]> {
        self.triangles.get(k).or_else(|| self.rim.get(k.checked_sub(self.triangles.len())?))
    }
}

/// The flat sheet's picture: `pixels` cover `area` of the flat page.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    pub pixels: &'a Pixels,
    pub area: GridRect,
}

/// Where a roll takes the paper off the flat sheet: past the line through `origin` across the unit
/// vector `outward` (page quanta), as `paper::roll::Roll` starts. Short of every zone the sheet lies
/// as it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub origin: [f64; 2],
    pub outward: [f64; 2],
}

impl Zone {
    /// Whether the flat place `p` is past the line.
    fn holds(&self, p: [f64; 2]) -> bool {
        (p[0] - self.origin[0]) * self.outward[0] + (p[1] - self.origin[1]) * self.outward[1] > 0.0
    }
}

impl Zone {
    /// The corners of the part of `r` past the line (none when it holds none of it).
    fn part_of(&self, r: GridRect) -> Vec<[f64; 2]> {
        let (lo, hi) = (r.min(), r.max());
        let corners = [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|(x, y)| [x as f64, y as f64]);
        let past = |p: [f64; 2]| (p[0] - self.origin[0]) * self.outward[0] + (p[1] - self.origin[1]) * self.outward[1];
        let mut out = Vec::new();
        for (p, q) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            let (a, b) = (past(*p), past(*q));
            if a > 0.0 {
                out.push(*p);
            }
            if (a > 0.0) != (b > 0.0) {
                let t = a / (a - b);
                out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
            }
        }
        out
    }
}

/// What [`draw_over`] draws over a flat picture: the rolls' `zones`, and the colour of the `table`
/// seen where the paper has rolled away.
#[derive(Clone, Copy, Debug)]
pub struct Over<'a> {
    pub zones: &'a [Zone],
    pub table: [u8; 3],
}

/// Where a point lands on screen, in page quanta.
fn projected(p: [f64; 3]) -> [f64; 2] {
    [p[0] - TILT * p[2], p[1] - TILT * p[2]]
}

/// The screen bounds of the mesh's faces, in page quanta: `[min x, min y, max x, max y]`.
pub fn projected_bounds(surface: &Surface) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    for t in surface.faces() {
        for &i in t {
            let Some(&p) = surface.positions.get(i as usize) else { continue };
            let [x, y] = projected(p);
            b = Some(match b {
                None => [x, y, x, y],
                Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
            });
        }
    }
    b
}

/// The sheet's height times this is farther than anything on it darkens: the sun's shadow falls
/// 0.86 of a height away and the sky's lowest maps, at 45°, one height; the rest is penumbra.
const REACH: f64 = 1.5;

/// The least rectangle holding `[min x, min y, max x, max y]`, cut to `within`; none when they do
/// not meet.
fn cut(b: [f64; 4], within: GridRect) -> Option<GridRect> {
    let (lo, hi) = (within.min(), within.max());
    let low = |v: f64, lo: i64| if v > lo as f64 { v.floor() as i64 } else { lo };
    let high = |v: f64, hi: i64| if v < hi as f64 { v.ceil() as i64 } else { hi };
    let (x0, y0, x1, y1) = (low(b[0], lo.x), low(b[1], lo.y), high(b[2], hi.x), high(b[3], hi.y));
    (x0 < x1 && y0 < y1).then(|| GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x1, y1)))
}

fn grown(b: Option<[f64; 4]>, p: [f64; 2], by: f64) -> Option<[f64; 4]> {
    let [x, y] = p;
    let [x0, y0, x1, y1] = b.unwrap_or([x, y, x, y]);
    Some([x0.min(x - by), y0.min(y - by), x1.max(x + by), y1.max(y + by)])
}

/// The faces of `surface` with a corner in one of `zones`: those a roll has moved.
fn moved<'a>(surface: &'a Surface<'a>, zones: &'a [Zone]) -> impl Iterator<Item = [Vertex; 3]> + 'a {
    surface.faces().filter_map(|t| face(surface, t)).filter(|f| f.iter().any(|v| zones.iter().any(|z| z.holds(v.1))))
}

/// The part of `window` (page quanta on screen) where [`draw_over`] may draw anything: where the
/// moved paper is seen, where it was, and as far as it darkens the table and the sheet about it.
/// `None` when there is nothing to draw.
pub fn over_area(surface: &Surface, zones: &[Zone], window: GridRect) -> Option<GridRect> {
    let height = moved(surface, zones).flatten().map(|v| v.0[2]).fold(0.0, f64::max);
    let (lo, hi) = (window.min(), window.max());
    let [x0, y0, x1, y1] = [lo.x, lo.y, hi.x, hi.y].map(|v| v as f64);
    // Each part cut to the window before they are joined: rolls on two edges don't take in the sheet
    // between them.
    let mut b = None;
    for f in moved(surface, zones) {
        let seen = f.iter().fold(None, |b, v| grown(b, projected(v.0), 0.0));
        let darkened = f.iter().fold(None, |b, v| grown(b, [v.0[0], v.0[1]], REACH * height));
        for [a0, b0, a1, b1] in [seen, darkened].into_iter().flatten() {
            let [a0, b0, a1, b1] = [a0.max(x0), b0.max(y0), a1.min(x1), b1.min(y1)];
            if a0 < a1 && b0 < b1 {
                b = grown(grown(b, [a0, b0], 0.0), [a1, b1], 0.0);
            }
        }
    }
    // Where the sheet was, its torn edge and the page past it too.
    for p in zones.iter().flat_map(|z| z.part_of(window)) {
        b = grown(b, p, 0.0);
    }
    cut(b?, window)
}

/// The part of the flat sheet, within `page`, whose picture [`draw_over`] shows in `window`: that of
/// the moved faces seen there. `None` when it shows none.
pub fn front_area(surface: &Surface, zones: &[Zone], window: GridRect, page: GridRect) -> Option<GridRect> {
    let mut b = None;
    for f in moved(surface, zones) {
        let seen = f.iter().fold(None, |b, v| grown(b, projected(v.0), 0.0));
        if seen.and_then(|s| cut(s, window)).is_some() {
            b = f.iter().fold(b, |b, v| grown(b, v.1, 0.0));
        }
    }
    cut(b?, page)
}

/// `b^(1/2.2)`, `b` clamped to `[0, 4]` and 0 below a thousandth: the root of `y¹¹ = b⁵` by
/// Newton's steps from `√b`.
fn display(b: f64) -> f64 {
    if b.is_nan() || b <= 1e-3 {
        return 0.0;
    }
    let b = b.min(4.0);
    let b2 = b * b;
    let b5 = b2 * b2 * b;
    let mut y = b.sqrt();
    for _ in 0..8 {
        let y2 = y * y;
        let y5 = y2 * y2 * y;
        let y10 = y5 * y5;
        y -= (y10 * y - b5) / (11.0 * y10);
    }
    y
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `v` at unit length, or straight up when it has none.
fn unit(v: [f64; 3]) -> [f64; 3] {
    let len = dot(v, v).sqrt();
    if len > 0.0 && len.is_finite() { [v[0] / len, v[1] / len, v[2] / len] } else { [0.0, 0.0, 1.0] }
}

/// The direction towards the sun (§3).
fn sun() -> [f64; 3] {
    unit([-0.35, -0.55, 0.76])
}

/// The directions the sky is looked at along: straight up and eight round at 45°.
fn sky() -> [[f64; 3]; 9] {
    let c = 0.5f64.sqrt();
    [[0.0, 0.0, 1.0], [c, 0.0, c], [0.5, 0.5, c], [0.0, c, c], [-0.5, 0.5, c], [-c, 0.0, c], [-0.5, -0.5, c], [0.0, -c, c], [0.5, -0.5, c]]
}

/// The brightness against flat paper of a point with unit normal `n` that `sun_share` of the sun
/// and `sky_share` of the sky reach (§3).
fn brightness(n: [f64; 3], sun_share: f64, sky_share: f64) -> f64 {
    let l = sun();
    (0.70 * dot(n, l).max(0.0) * sun_share + 0.47 * (1.0 + n[2]) / 2.0 * sky_share + 0.5 * (1.0 - n[2]) / 2.0) / (0.70 * l[2] + 0.47)
}

/// A premultiplied colour lit by `b`.
fn lit(c: [f64; 4], b: f64) -> [f64; 4] {
    let f = display(b);
    if f <= 1.0 {
        return [c[0] * f, c[1] * f, c[2] * f, c[3]];
    }
    // Towards the colour at full strength: its largest channel at its alpha.
    let top = c[0].max(c[1]).max(c[2]);
    if top <= 0.0 {
        return c;
    }
    let k = (f - 1.0).min(1.0);
    let full = [c[0] * c[3] / top, c[1] * c[3] / top, c[2] * c[3] / top];
    [c[0] + (full[0] - c[0]) * k, c[1] + (full[1] - c[1]) * k, c[2] + (full[2] - c[2]) * k, c[3]]
}

/// The shadow on something flat and lit by `b`: black that darkens what is under it by as much.
fn shadow(b: f64) -> [f64; 4] {
    [0.0, 0.0, 0.0, 255.0 * (1.0 - display(b).min(1.0))]
}

/// The picture's premultiplied colour at the flat place `p` (bilinear between pixel centres,
/// clamped at its edges), in `[0, 255]`.
fn sample(picture: &Picture, p: [f64; 2]) -> [f64; 4] {
    let (w, h) = (picture.pixels.width() as usize, picture.pixels.height() as usize);
    let a = picture.area;
    let (aw, ah) = (a.max().x as f64 - a.min().x as f64, a.max().y as f64 - a.min().y as f64);
    let fx = ((p[0] - a.min().x as f64) * w as f64 / aw - 0.5).clamp(0.0, (w - 1) as f64);
    let fy = ((p[1] - a.min().y as f64) * h as f64 / ah - 0.5).clamp(0.0, (h - 1) as f64);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
    let rgba = picture.pixels.rgba();
    let px = |x: usize, y: usize, k: usize| rgba.get((y * w + x) * 4 + k).copied().map_or(0.0, f64::from);
    let mut out = [0.0; 4];
    for (k, o) in out.iter_mut().enumerate() {
        let top = px(x0, y0, k) + (px(x1, y0, k) - px(x0, y0, k)) * tx;
        let bottom = px(x0, y1, k) + (px(x1, y1, k) - px(x0, y1, k)) * tx;
        *o = top + (bottom - top) * ty;
    }
    out
}

/// Whether the picture at the flat place `p` is at least half there.
fn on_paper(picture: &Picture, p: [f64; 2]) -> bool {
    sample(picture, p)[3] >= HALF
}

/// The alpha from which a pixel of a roll's torn edge is paper.
const HALF: f64 = 127.5;

/// `c`, or where it is at least half there its colour whole: in a cell the outline cuts a roll is
/// paper or not, as the face behind, which would show through, is not kept.
fn solid(c: [f64; 4]) -> [f64; 4] {
    if c[3] >= HALF { c.map(|v| v * 255.0 / c[3]) } else { c }
}

fn holds(area: GridRect, p: [f64; 2]) -> bool {
    p[0] >= area.min().x as f64 && p[0] <= area.max().x as f64 && p[1] >= area.min().y as f64 && p[1] <= area.max().y as f64
}

/// The premultiplied colour `c` laid on `under`.
fn laid(c: [f64; 4], under: [f64; 4]) -> [f64; 4] {
    let through = 1.0 - c[3] / 255.0;
    [0, 1, 2, 3].map(|k| c[k] + under[k] * through)
}

/// A vertex: its place on the rolled sheet, on the flat sheet, and its normal.
type Vertex = ([f64; 3], [f64; 2], [f64; 3]);

/// The face's three vertices, unless one is missing, not finite or past [`MAX_COORDINATE`].
fn face(surface: &Surface, t: &[u32; 3]) -> Option<[Vertex; 3]> {
    let get = |i: u32| {
        let i = i as usize;
        let v = (*surface.positions.get(i)?, *surface.flat.get(i)?, *surface.normals.get(i)?);
        let fine = |x: f64| x.is_finite() && x.abs() <= MAX_COORDINATE;
        (v.0.iter().chain(&v.1).chain(&v.2).all(|&x| fine(x))).then_some(v)
    };
    Some([get(t[0])?, get(t[1])?, get(t[2])?])
}

/// The place on the flat sheet at the weights `b` of the face's corners.
fn between(f: &[Vertex; 3], b: [f64; 3]) -> [f64; 2] {
    let [v0, v1, v2] = f;
    [b[0] * v0.1[0] + b[1] * v1.1[0] + b[2] * v2.1[0], b[0] * v0.1[1] + b[1] * v1.1[1] + b[2] * v2.1[1]]
}

fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Each pixel centre of a `w` × `h` grid inside the triangle `s` (in pixels), with its index and
/// barycentric weights; the cancel token is read at each row.
fn cover(s: [[f64; 2]; 3], w: usize, h: usize, cancel: &CancelToken, mut f: impl FnMut(usize, [f64; 3])) -> Result<(), RenderError> {
    let [s0, s1, s2] = s;
    let area = cross(s0, s1, s2);
    if area == 0.0 || !area.is_finite() {
        return Ok(());
    }
    let lo_x = s0[0].min(s1[0]).min(s2[0]).floor().max(0.0);
    let hi_x = s0[0].max(s1[0]).max(s2[0]).ceil().min(w as f64);
    let lo_y = s0[1].min(s1[1]).min(s2[1]).floor().max(0.0);
    let hi_y = s0[1].max(s1[1]).max(s2[1]).ceil().min(h as f64);
    if !(lo_x < hi_x && lo_y < hi_y) {
        return Ok(());
    }
    for py in lo_y as usize..hi_y as usize {
        if cancel.is_cancelled() {
            return Err(RenderError::Cancelled);
        }
        for px in lo_x as usize..hi_x as usize {
            let c = [px as f64 + 0.5, py as f64 + 0.5];
            let b = [cross(s1, s2, c) / area, cross(s2, s0, c) / area, cross(s0, s1, c) / area];
            if b[0] >= 0.0 && b[1] >= 0.0 && b[2] >= 0.0 {
                f(py * w + px, b);
            }
        }
    }
    Ok(())
}

/// A window's cells, [`Near::CELL`] pixels a side, close enough to raised paper for it to darken
/// what lies flat there ([`REACH`] times the sheet's height away).
struct Near {
    w: usize,
    cells: Vec<bool>,
}

impl Near {
    const CELL: usize = 8;

    fn of(surface: &Surface, origin: [f64; 2], per: [f64; 2], w: usize, h: usize) -> Near {
        let (cw, ch) = (w.div_ceil(Near::CELL), h.div_ceil(Near::CELL));
        let used = || surface.triangles.iter().filter_map(|t| face(surface, t)).filter(|f| f.iter().any(|v| v.0[2] > 0.0));
        let height = used().flatten().map(|v| v.0[2]).fold(0.0, f64::max);
        let cell = Near::CELL as f64;
        // Each way in cells, a cell more for the place within its own.
        let reach = [0, 1].map(|k| (REACH * height * per[k] / cell).ceil() + 1.0);
        // Counts up where a raised face's rectangle begins and down where it ends, summed after.
        let mut steps = vec![0i64; (cw + 1) * (ch + 1)];
        for f in used() {
            let at = |v: &Vertex, k: usize| ((v.0[k] - origin[k]) * per[k] / cell).floor();
            let span = |k: usize, n: usize| {
                let (lo, hi) = f.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(at(v, k)), hi.max(at(v, k))));
                ((lo - reach[k]).clamp(0.0, n as f64) as usize, (hi + reach[k] + 1.0).clamp(0.0, n as f64) as usize)
            };
            let ((x0, x1), (y0, y1)) = (span(0, cw), span(1, ch));
            for (x, y, by) in [(x0, y0, 1), (x1, y0, -1), (x0, y1, -1), (x1, y1, 1)] {
                if let Some(s) = steps.get_mut(y * (cw + 1) + x) {
                    *s += by;
                }
            }
        }
        let mut above = vec![0i64; cw + 1];
        let mut cells = Vec::with_capacity(cw * ch);
        for row in steps.chunks(cw + 1).take(ch) {
            let mut along = 0;
            for (x, (s, up)) in row.iter().zip(&mut above).enumerate() {
                along += s;
                *up += along;
                if x < cw {
                    cells.push(*up > 0);
                }
            }
        }
        Near { w: cw, cells }
    }

    fn holds(&self, x: usize, y: usize) -> bool {
        self.cells.get(y / Near::CELL * self.w + x / Near::CELL).copied().unwrap_or(true)
    }
}

/// The mesh seen from far off along `dir`: per cell of a grid across that view, how far towards
/// `dir` the nearest face is (a shadow map).
struct Map {
    dir: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    origin: [f64; 2],
    cell: f64,
    w: usize,
    h: usize,
    depth: Vec<f64>,
}

impl Map {
    /// The map along `dir` at `cell` quanta a cell, coarser until it has at most `most` cells;
    /// none for a mesh with no face.
    fn build(surface: &Surface, dir: [f64; 3], cell: f64, most: usize, cancel: &CancelToken) -> Result<Option<Map>, RenderError> {
        let up = if dir[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let u = unit(cross3(up, dir));
        let v = cross3(dir, u);
        let mut bounds: Option<[f64; 4]> = None;
        for t in surface.triangles {
            for (p, _, _) in face(surface, t).into_iter().flatten() {
                let (x, y) = (dot(p, u), dot(p, v));
                bounds = Some(match bounds {
                    None => [x, y, x, y],
                    Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                });
            }
        }
        let Some([x0, y0, x1, y1]) = bounds else { return Ok(None) };
        let side = |len: f64, cell: f64| ((len / cell).ceil().min(1e9) as usize).saturating_add(3);
        let mut cell = if cell > 0.0 && cell.is_finite() { cell } else { 1.0 };
        let mut rounds = 0;
        while side(x1 - x0, cell).saturating_mul(side(y1 - y0, cell)) > most && rounds < 400 {
            cell *= 1.25;
            rounds += 1;
        }
        let (w, h) = (side(x1 - x0, cell), side(y1 - y0, cell));
        if w.saturating_mul(h) > most {
            return Ok(None);
        }
        let origin = [x0 - cell, y0 - cell];
        let mut depth = vec![f64::NEG_INFINITY; w * h];
        for (k, t) in surface.triangles.iter().enumerate() {
            if k % CANCEL_EVERY == 0 && cancel.is_cancelled() {
                return Err(RenderError::Cancelled);
            }
            let Some(f) = face(surface, t) else { continue };
            let s = f.map(|(p, _, _)| [(dot(p, u) - origin[0]) / cell, (dot(p, v) - origin[1]) / cell]);
            let keys = f.map(|(p, _, _)| dot(p, dir));
            cover(s, w, h, cancel, |i, b| {
                let d = b[0] * keys[0] + b[1] * keys[1] + b[2] * keys[2];
                if let Some(slot) = depth.get_mut(i)
                    && d > *slot
                {
                    *slot = d;
                }
            })?;
        }
        Ok(Some(Map { dir, u, v, origin, cell, w, h, depth }))
    }

    /// The share of `(2k + 1)²` samples `r` cells apart about the point `q` (unit normal `n`) that
    /// nothing hides from far off along the map's direction, each compared with `q`'s own plane
    /// there less a bias of `base` cells and the plane's slope; and the mean gap, in quanta, to what
    /// hides the hidden ones.
    fn share(&self, q: [f64; 3], n: [f64; 3], r: f64, k: i32, base: f64) -> (f64, f64) {
        let nd = dot(n, self.dir);
        if nd.is_nan() || nd <= 0.0 {
            return (0.0, 0.0);
        }
        // A point whose samples all fall off the map is open to this light.
        let reach = r * f64::from(k) + 1.0;
        let (x, y) = ((dot(q, self.u) - self.origin[0]) / self.cell, (dot(q, self.v) - self.origin[1]) / self.cell);
        if x + reach < 0.0 || y + reach < 0.0 || x - reach > self.w as f64 || y - reach > self.h as f64 {
            return (1.0, 0.0);
        }
        let nd = nd.max(0.05);
        let (gu, gv) = (-dot(n, self.u) / nd, -dot(n, self.v) / nd);
        let key = dot(q, self.dir);
        let bias = self.cell * (base + 0.5 * (gu.abs() + gv.abs()));
        let own = |px: f64, py: f64| key + (gu * (px + 0.5 - x) + gv * (py + 0.5 - y)) * self.cell;
        // Close together, the samples share their cells: when none of them hides the point, nothing is weighed.
        if r * f64::from(k) <= 2.0 {
            let span = r * f64::from(k) + 0.5;
            let side = |c: f64, n: usize| ((c - span).max(0.0) as usize, (c + span).clamp(0.0, n as f64) as usize);
            let ((x0, x1), (y0, y1)) = (side(x, self.w), side(y, self.h));
            let clear = (y0..=y1.min(self.h.saturating_sub(1))).all(|py| {
                let row = self.depth.get(py * self.w + x0..(py * self.w + x1 + 1).min((py + 1) * self.w)).unwrap_or_default();
                row.iter().zip(x0..).all(|(&hider, px)| hider <= own(px as f64, py as f64) + bias)
            });
            if clear {
                return (1.0, 0.0);
            }
        }
        let (mut seen, mut all, mut gap, mut hidden) = (0.0, 0.0, 0.0, 0.0);
        for j in -k..=k {
            for i in -k..=k {
                // Each sample compares the four cells about it, weighted by how near it is to
                // their centres, so a shadow's edge is smooth rather than stepped.
                let (sx, sy) = (x + f64::from(i) * r - 0.5, y + f64::from(j) * r - 0.5);
                let (cx, cy) = (sx.floor(), sy.floor());
                let (tx, ty) = (sx - cx, sy - cy);
                for (ddx, ddy, wt) in [(0.0, 0.0, (1.0 - tx) * (1.0 - ty)), (1.0, 0.0, tx * (1.0 - ty)), (0.0, 1.0, (1.0 - tx) * ty), (1.0, 1.0, tx * ty)] {
                    let (px, py) = (cx + ddx, cy + ddy);
                    let inside = px >= 0.0 && py >= 0.0 && px < self.w as f64 && py < self.h as f64;
                    let hider =
                        if inside { self.depth.get(py as usize * self.w + px as usize).copied().unwrap_or(f64::NEG_INFINITY) } else { f64::NEG_INFINITY };
                    let own = own(px, py);
                    all += wt;
                    if hider <= own + bias {
                        seen += wt;
                    } else {
                        gap += wt * (hider - own);
                        hidden += wt;
                    }
                }
            }
        }
        (if all > 0.0 { seen / all } else { 1.0 }, if hidden > 0.0 { gap / hidden } else { 0.0 })
    }
}

/// The light at a point: the sun's share, with a penumbra that widens with the distance to what
/// hides it (the 4° sun), and the sky's, each direction weighted by its cosine.
struct Light {
    sun: Option<Map>,
    sky: Vec<([f64; 3], Option<Map>)>,
}

impl Light {
    /// The light's maps of `surface` for a view of `pixels` pixels, `pixel` quanta each: the sun's at the view's
    /// resolution, the sky's at a quarter.
    fn of(surface: &Surface, pixel: f64, pixels: usize, workers: &dyn Parallel, cancel: &CancelToken) -> Result<Light, RenderError> {
        let sun = Map::build(surface, sun(), pixel, pixels.max(MIN_MAP_CELLS), cancel)?;
        let built = map(workers, &sky(), |&d| Map::build(surface, d, 4.0 * pixel, (pixels / 16).max(MIN_MAP_CELLS), cancel).map(|m| (d, m)));
        Ok(Light { sun, sky: built.into_iter().collect::<Result<Vec<_>, _>>()? })
    }

    fn at(&self, q: [f64; 3], n: [f64; 3]) -> (f64, f64) {
        let sun = match &self.sun {
            None => 1.0,
            Some(map) => {
                // Look for what hides the sun near the point and as far as the widest penumbra
                // reaches, then soften by the distance to it.
                let (near, near_gap) = map.share(q, n, 1.0, 1, SUN_BIAS);
                let (far, far_gap) = map.share(q, n, MAX_PENUMBRA / 2.0, 2, SUN_BIAS);
                if near >= 1.0 && far >= 1.0 {
                    1.0
                } else {
                    let gap = if near < 1.0 { near_gap } else { far_gap };
                    let r = (0.035 * gap / (2.0 * map.cell)).clamp(0.75, MAX_PENUMBRA / 2.0);
                    map.share(q, n, r, 2, SUN_BIAS).0
                }
            }
        };
        let (mut seen, mut all) = (0.0, 0.0);
        for (d, map) in &self.sky {
            let weight = dot(n, *d).max(0.0);
            let share = map.as_ref().map_or(1.0, |m| m.share(q, n, 1.0, 1, SKY_BIAS).0);
            seen += weight * share;
            all += weight;
        }
        (sun, if all > 0.0 { seen / all } else { 1.0 })
    }
}

/// The sheet `rolled` drawn over the screen window `area` (page quanta, after the projection) at
/// `width` × `height` pixels: its front face showing `front`, its back face the paper's colour, each
/// lit by the sun and sky that reach it; where no face is, short of every zone `front` as it lies
/// there (the sheet's torn edge), and under what is seen through, the shadow the sheet casts on the
/// table, as translucent black. Refused when a side is 0 or past [`MAX_RASTER_SIDE`], the pixels
/// pass [`MAX_ROLLED_PIXELS`], the window is empty, or `cancel` is set.
pub fn draw(rolled: Rolled<'_>, front: &Picture, area: GridRect, width: u32, height: u32, cancel: &CancelToken) -> Result<Pixels, RenderError> {
    paint(rolled, Some(front), None, (area, [width, height]), &InOrder, cancel)
}

/// What [`draw`] shows over the flat sheet's own picture, to be laid on it: the paper the rolls
/// moved and, where it was, the table in `over`'s colour, both opaque; elsewhere only the shadow
/// that falls there, as translucent black. So the flat part of the sheet, its torn edge with it,
/// stays the picture underneath to the pixel. `front` holds at least [`front_area`]'s part of the
/// flat sheet (`None` when that is `None`). The rows are shaded on `workers`, however many the
/// same pixels. Refused as [`draw`] is.
pub fn draw_over(
    surface: &Surface,
    front: Option<&Picture>,
    back: [u8; 3],
    over: Over<'_>,
    (area, size): (GridRect, [u32; 2]),
    workers: &dyn Parallel,
    cancel: &CancelToken,
) -> Result<Pixels, RenderError> {
    paint(Rolled { surface, zones: over.zones, back, flat: None }, front, Some(over.table), (area, size), workers, cancel)
}

/// [`draw`], or [`draw_over`] with a colour for the `table`.
fn paint(
    Rolled { surface, zones, back, .. }: Rolled<'_>,
    front: Option<&Picture>,
    table: Option<[u8; 3]>,
    (area, [width, height]): (GridRect, [u32; 2]),
    workers: &dyn Parallel,
    cancel: &CancelToken,
) -> Result<Pixels, RenderError> {
    if !(1..=MAX_RASTER_SIDE).contains(&width) || !(1..=MAX_RASTER_SIDE).contains(&height) || u64::from(width) * u64::from(height) > MAX_ROLLED_PIXELS {
        return Err(RenderError::TooLarge { width, height, max: MAX_RASTER_SIDE });
    }
    if area.min().x >= area.max().x
        || area.min().y >= area.max().y
        || front.is_some_and(|f| f.area.min().x >= f.area.max().x || f.area.min().y >= f.area.max().y)
    {
        return Err(RenderError::EmptyArea);
    }
    let (w, h) = (width as usize, height as usize);
    let (sx, sy) = (width as f64 / (area.max().x as f64 - area.min().x as f64), height as f64 / (area.max().y as f64 - area.min().y as f64));
    let (ox, oy) = (area.min().x as f64, area.min().y as f64);
    let light = Light::of(surface, (1.0 / sx).max(1.0 / sy), w * h, workers, cancel)?;
    // First the nearest face at each pixel and where on it; then each pixel shaded once.
    let back = [f64::from(back[0]), f64::from(back[1]), f64::from(back[2]), 255.0];
    let mut depth = vec![f64::NEG_INFINITY; w * h];
    let mut hit = vec![(u32::MAX, [0.0f32; 2]); w * h];
    // Whether a face shows its front: its winding on screen is its winding on the flat sheet.
    let facing = |f: &[Vertex; 3]| {
        let s = f.map(|v| projected(v.0));
        (cross(s[0], s[1], s[2]) > 0.0) == (cross(f[0].1, f[1].1, f[2].1) > 0.0)
    };
    // Whether a flat place has rolled away.
    let gone = |p: [f64; 2]| zones.iter().any(|z| z.holds(p));
    for (k, t) in surface.faces().enumerate() {
        if k % CANCEL_EVERY == 0 && cancel.is_cancelled() {
            return Err(RenderError::Cancelled);
        }
        let Some(f) = face(surface, t) else { continue };
        // A cell the outline cuts: only where it has rolled, and the picture there is paper.
        let rim = k >= surface.triangles.len();
        if rim && !f.iter().any(|v| gone(v.1)) {
            continue;
        }
        let [v0, v1, v2] = f;
        let screen = [v0.0, v1.0, v2.0].map(|p| {
            let [x, y] = projected(p);
            [(x - ox) * sx, (y - oy) * sy]
        });
        let keys = [v0.0, v1.0, v2.0].map(|p| TILT * p[0] + TILT * p[1] + p[2]);
        if cross(v0.1, v1.1, v2.1) == 0.0 {
            continue;
        }
        let Ok(id) = u32::try_from(k) else { break };
        cover(screen, w, h, cancel, |i, b| {
            let d = b[0] * keys[0] + b[1] * keys[1] + b[2] * keys[2];
            if let (Some(slot), Some(at)) = (depth.get_mut(i), hit.get_mut(i))
                && !d.is_nan()
                && d > *slot
                && (!rim || front.is_some_and(|front| on_paper(front, between(&f, b)) && gone(between(&f, b))))
            {
                *slot = d;
                *at = (id, [b[1] as f32, b[2] as f32]);
            }
        })?;
    }
    drop(depth);
    // Laid over a flat picture (with a table), the table is painted in; else it stays translucent.
    let over = table.is_some();
    let opaque = |c: [f64; 4]| table.map_or(c, |t| laid(c, [f64::from(t[0]), f64::from(t[1]), f64::from(t[2]), 255.0]));
    // What lies flat too far from any raised paper to be darkened has the whole light: it is not worked out there.
    let near = Near::of(surface, [ox, oy], [sx, sy], w, h);
    let dark = |i: usize| near.holds(i % w, i / w);
    let shade = |i: usize, (id, [b1, b2]): (u32, [f32; 2])| {
        let shown = match surface.nth(id as usize).and_then(|t| face(surface, t)) {
            Some(f) => {
                let [v0, v1, v2] = f;
                let (b1, b2) = (f64::from(b1), f64::from(b2));
                let b = [1.0 - b1 - b2, b1, b2];
                let mix3 = |a: [f64; 3], m: [f64; 3], c: [f64; 3]| [0, 1, 2].map(|j| b[0] * a[j] + b[1] * m[j] + b[2] * c[j]);
                let q = mix3(v0.0, v1.0, v2.0);
                let n = unit(mix3(v0.2, v1.2, v2.2));
                let place = between(&f, b);
                if over && !gone(place) {
                    if !dark(i) {
                        return [0; 4];
                    }
                    let (sun, sky) = light.at(q, n);
                    shadow(brightness(n, sun, sky))
                } else if facing(&f) {
                    // A face that leans hides part of the sky from itself, however far from raised paper.
                    let (sun, sky) = if gone(place) || dark(i) || n[2] < 1.0 { light.at(q, n) } else { (1.0, 1.0) };
                    // No picture, no front: [`front_area`] says there is none to show.
                    let paper = front.map_or(back, |front| sample(front, place));
                    let b = brightness(n, sun, sky);
                    opaque(if !gone(place) {
                        // Lying flat, its torn edge shows the table under it, in the same light.
                        laid(lit(paper, b), shadow(b))
                    } else if id as usize >= surface.triangles.len() {
                        lit(solid(paper), b)
                    } else {
                        lit(paper, b)
                    })
                } else {
                    let n = [-n[0], -n[1], -n[2]];
                    let (sun, sky) = light.at(q, n);
                    lit(back, brightness(n, sun, sky))
                }
            }
            // Where no face is, the sheet's edge where it lies flat and the table: darker where the
            // sheet hides the sun or the sky from it.
            None => {
                let q = [ox + ((i % w) as f64 + 0.5) / sx, oy + ((i / w) as f64 + 0.5) / sy, 0.0];
                let up = [0.0, 0.0, 1.0];
                let b = if dark(i) {
                    let (sun, sky) = light.at(q, up);
                    brightness(up, sun, sky)
                } else {
                    1.0
                };
                let place = [q[0], q[1]];
                match front {
                    _ if gone(place) => opaque(shadow(b)),
                    Some(front) if !over && holds(front.area, place) => laid(lit(sample(front, place), b), shadow(b)),
                    _ => shadow(b),
                }
            }
        };
        premultiplied(shown)
    };
    let rows: Vec<usize> = (0..h).collect();
    let shaded = map(workers, &rows, |&y| {
        if cancel.is_cancelled() {
            return Vec::new();
        }
        hit.get(y * w..(y + 1) * w).unwrap_or_default().iter().enumerate().flat_map(|(x, &at)| shade(y * w + x, at)).collect::<Vec<u8>>()
    });
    if cancel.is_cancelled() {
        return Err(RenderError::Cancelled);
    }
    drop(hit);
    let mut colour = Vec::with_capacity(w * h * 4);
    for row in shaded {
        colour.extend(row);
    }
    Pixels::new(width, height, colour)
}

/// The most bytes [`draw`] holds for a view of `pixels`: the nearest face's depth and where on
/// it, the image, and the light's maps (the sun's at most one cell a pixel, each of the sky's nine
/// one per sixteen, each at least 4096 cells).
pub fn draw_bytes(pixels: u64) -> u64 {
    let min = MIN_MAP_CELLS as u64;
    let sun = pixels.max(min).saturating_mul(8);
    let sky = (pixels / 16).max(min).saturating_mul(8 * 9);
    pixels.saturating_mul(24).saturating_add(sun).saturating_add(sky)
}

/// A rolled sheet to draw: its mesh, where its rolls take it off the flat sheet, and the colour of
/// its back (straight sRGB).
#[derive(Clone, Copy, Debug)]
pub struct Rolled<'a> {
    pub surface: &'a Surface<'a>,
    pub zones: &'a [Zone],
    pub back: [u8; 3],
    /// What of the flat sheet its picture shows, when that is not what the view does: a sheet that reaches past its map (D330) is wound
    /// up out of sight there. The picture is drawn at the view's scale.
    pub flat: Option<GridRect>,
}

/// The size in pixels of the flat picture of `flat` beside a view of `area`, `width` by `height`: at the view's scale, or finer by less than a pixel.
/// `None` when a side is past what a picture may have.
pub fn flat_size(flat: Option<GridRect>, area: GridRect, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
    let Some(flat) = flat else { return Some([width, height]) };
    let side = |n: u32, (lo, hi): (i64, i64), (flo, fhi): (i64, i64)| {
        let (whole, part) = (i128::from(hi) - i128::from(lo), i128::from(fhi) - i128::from(flo));
        let n = (i128::from(n) * part + whole - 1).checked_div(whole)?;
        u32::try_from(n).ok().filter(|n| (1..=MAX_RASTER_SIDE).contains(n))
    };
    let across = side(width, (area.min().x, area.max().x), (flat.min().x, flat.max().x))?;
    Some([across, side(height, (area.min().y, area.max().y), (flat.min().y, flat.max().y))?])
}

/// Whether a raster target of `width` by `height` pixels can be drawn rolled
/// ([`MAX_ROLLED_PIXELS`]); a larger one is drawn flat.
pub fn fits(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) <= MAX_ROLLED_PIXELS
}

/// The rolled view of `dl` over `target` (a raster target), within `allowance` bytes for drawing
/// it beside what the caller's writer holds at once with it (`writer`, from the view's pixels and
/// width): the flat picture drawn whole, a part at a time, then the rolled sheet drawn with it over
/// the same window. Refused with [`ExportError::OverBudget`] when the flat picture, the view, the
/// writer and four rows of a part do not fit together, and as too large past
/// [`MAX_ROLLED_PIXELS`] (ask [`fits`] first). Progress runs to four fifths over the flat picture
/// and to nine tenths with the view. Returns the view and the most held at once.
fn view_within(
    dl: &DisplayList,
    target: Target,
    (rolled, workers): (Rolled<'_>, &dyn Parallel),
    cancel: &CancelToken,
    progress: &dyn Progress,
    allowance: u64,
    writer: impl Fn(u64, u32) -> u64,
) -> Result<(Pixels, u64), ExportError> {
    let flat_share = Share { inner: progress, of: (4, 5) };
    let progress: &dyn Progress = &flat_share;
    let area = target.area();
    let fantasymapcraft_derive::TargetKind::Raster { width, height } = target.kind() else { return Err(RenderError::BadOutput.into()) };
    let too_large = || RenderError::TooLarge { width, height, max: MAX_RASTER_SIDE };
    let [across, down] = flat_size(rolled.flat, area, [width, height]).ok_or_else(too_large)?;
    if !fits(width, height) {
        return Err(too_large().into());
    }
    let flat_area = rolled.flat.unwrap_or(area);
    let raster = Raster::prepare(dl, if rolled.flat.is_some() { Target::raster(flat_area, across, down)? } else { target }, cancel, progress)?;
    let (pixels, under) = (u64::from(width) * u64::from(height), u64::from(across) * u64::from(down));
    let held = under.saturating_mul(4).saturating_add(draw_bytes(pixels)).saturating_add(writer(pixels, width));
    if held > allowance {
        return Err(ExportError::OverBudget { needed: held, allowance });
    }
    let plan = raster.plan(allowance - held, 0, cancel, progress)?;
    let mut flat = Vec::with_capacity((under as usize).saturating_mul(4));
    for (i, parts) in (0u32..).zip(&plan.bands) {
        if let [_] = parts.as_slice() {
            flat.extend(raster.draw_band(i, cancel, progress)?.into_rgba());
        } else {
            for rect in parts {
                flat.extend(raster.draw(*rect, cancel)?.into_rgba());
            }
            progress.report(raster.band_done(i), raster.progress_total());
        }
    }
    let flat = Pixels::new(across, down, flat)?;
    let view = paint(rolled, Some(&Picture { pixels: &flat, area: flat_area }), None, (area, [width, height]), workers, cancel)?;
    drop(flat);
    flat_share.inner.report(9, 10);
    Ok((view, held.saturating_add(plan.most)))
}

/// Writes the rolled view of `dl` over `target` (a raster target) to `sink` as a PNG, within
/// `allowance` bytes for drawing and encoding (beside the display list, its scene and the mesh,
/// which the caller admits); as [`view_within`] draws it, shaded on `workers`, however many the same pixels. Returns the most it holds at once.
pub fn write_rolled_png_within(
    dl: &DisplayList,
    target: Target,
    (rolled, workers): (Rolled<'_>, &dyn Parallel),
    sink: &mut dyn Sink,
    cancel: &CancelToken,
    progress: &dyn Progress,
    allowance: u64,
) -> Result<u64, ExportError> {
    let (view, held) = view_within(dl, target, (rolled, workers), cancel, progress, allowance, |_, width| crate::png_export::encoder_bytes(width))?;
    crate::write_pixels_png(view, sink)?;
    Ok(held)
}

/// Bytes of base64 gathered before they are handed on.
const BASE64_CHUNK: usize = 1 << 16;

/// A document of a rolled view (D242): an SVG or a PDF, at the `size` a flat map's document of the
/// same area would declare (the area's map units as CSS pixels when `None`); a PDF with the title it is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Document<'a> {
    Svg(Option<crate::svg::Size>),
    Pdf(Option<crate::svg::Size>, Option<&'a str>),
}

/// Where a rolled document goes: the raster `target` its view is drawn over (its area is the
/// document's) and the `document` that holds it.
#[derive(Clone, Copy, Debug)]
pub struct Out<'a> {
    pub target: Target,
    pub document: Document<'a>,
}

/// What a PDF of a view of `pixels` holds beside the view (D242), counted from how the writer
/// stores an image: the pixels it is given (4 bytes each), its colour and alpha apart (4 more),
/// each compressed (at most as large again, with a margin for data that does not compress), the
/// finished document in memory, and the document's fixed part.
fn pdf_image_bytes(pixels: u64) -> u64 {
    pixels.saturating_mul(14).saturating_add(1 << 20)
}

/// What `document`'s writer holds beside a view of `pixels`, `width` wide.
fn writer_bytes(document: Document<'_>, pixels: u64, width: u32) -> u64 {
    match document {
        Document::Svg(_) => crate::png_export::encoder_bytes(width).saturating_add(BASE64_CHUNK as u64),
        Document::Pdf(..) => pdf_image_bytes(pixels),
    }
}

/// What [`write_rolled_document_within`] holds for a view `width` by `height` before its flat
/// picture's parts, which the prepared scene sizes: the flat picture, the view and its maps, and
/// the writer. `under` is the flat picture's size ([`flat_size`]). A caller choosing a picture's size keeps this within its allowance.
pub fn document_bytes([width, height]: [u32; 2], under: [u32; 2], document: Document<'_>) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    (u64::from(under[0]) * u64::from(under[1])).saturating_mul(4).saturating_add(draw_bytes(pixels)).saturating_add(writer_bytes(document, pixels, width))
}

/// [`write_rolled_png_within`] as a document (D242), the view as one picture in it:
/// - an SVG: the `<svg>` element as a flat map's document of the same area and size declares it,
///   holding one `<image>` over the whole `viewBox`, the view as a PNG in a `data:` URL, encoded
///   into the document as it is written, never held whole;
/// - a PDF: a page sized as a flat map's PDF of the same area and size, the view drawn as one image
///   where the area is on it.
///
/// Returns the most it holds at once.
pub fn write_rolled_document_within(
    dl: &DisplayList,
    out: Out<'_>,
    (rolled, workers): (Rolled<'_>, &dyn Parallel),
    sink: &mut dyn Sink,
    cancel: &CancelToken,
    progress: &dyn Progress,
    allowance: u64,
) -> Result<u64, ExportError> {
    let writer = |pixels, width| writer_bytes(out.document, pixels, width);
    let page = match out.document {
        Document::Pdf(size, _) => Some(crate::pdf::page(out.target.area(), size)?),
        Document::Svg(_) => None,
    };
    let (view, held) = view_within(dl, out.target, (rolled, workers), cancel, progress, allowance, writer)?;
    match (out.document, page) {
        (Document::Pdf(_, title), Some(page)) => pdf(view, out.target.area(), page, title, sink, cancel)?,
        (Document::Svg(size), _) => svg(view, out.target.area(), size, sink)?,
        (Document::Pdf(..), None) => return Err(RenderError::BadOutput.into()),
    }
    progress.report(1, 1);
    Ok(held)
}

pub(crate) fn refused(e: fantasymapcraft_base::io::IoRefusal) -> ExportError {
    ExportError::Write { detail: e.detail().to_owned() }
}

/// The SVG of [`write_rolled_document_within`].
fn svg(view: Pixels, area: GridRect, size: Option<crate::svg::Size>, sink: &mut dyn Sink) -> Result<(), ExportError> {
    let mut head = String::new();
    crate::svg::root(&mut head, area, size, true);
    let (w, h) = crate::svg::sides(area);
    let at = |q: i64| q as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64;
    for (name, v) in [("<image x=\"", at(area.min().x)), ("\" y=\"", at(area.min().y)), ("\" width=\"", w), ("\" height=\"", h)] {
        head.push_str(name);
        // Writing to a String does not fail.
        let _ = crate::num::shortest(&mut head, v);
    }
    head.push_str("\" preserveAspectRatio=\"none\" xlink:href=\"data:image/png;base64,");
    sink.write_all(head.as_bytes()).map_err(refused)?;
    let mut base64 = Base64::new(sink);
    crate::write_pixels_png(view, &mut base64)?;
    base64.finish().map_err(refused)?;
    sink.write_all(b"\"/>\n</svg>\n").map_err(refused)
}

/// The PDF of [`write_rolled_document_within`], on a page `pw` by `ph` points.
fn pdf(view: Pixels, area: GridRect, (pw, ph): (f64, f64), title: Option<&str>, sink: &mut dyn Sink, cancel: &CancelToken) -> Result<(), ExportError> {
    use craft_pdf::write::{self, backend as k};
    let (width, height) = (view.width(), view.height());
    let mut rgba = view.into_rgba();
    crate::png_export::unpremultiply(&mut rgba);
    let (w, h) = crate::svg::sides(area);
    let scale = (pw / w).min(ph / h);
    let failed = || RenderError::Failed(fantasymapcraft_base::Message::new("The PDF geometry or page size exceeds the supported limits."));
    let bytes = write::guard(|| -> Result<Vec<u8>, ExportError> {
        let mut writer = crate::pdf::new_writer(title);
        let mut page = writer.document_mut().start_page_with(k::page::PageSettings::new(k::geom::Size::from_wh(pw as f32, ph as f32).ok_or_else(failed)?));
        let mut s = page.surface();
        s.push_transform(&k::geom::Transform::from_translate(((pw - w * scale) / 2.0) as f32, ((ph - h * scale) / 2.0) as f32));
        let shown = k::geom::Size::from_wh((w * scale) as f32, (h * scale) as f32).ok_or_else(failed)?;
        s.draw_image(k::image::Image::from_rgba8(rgba, width, height), shown);
        s.pop();
        s.finish();
        page.finish();
        writer.finish().map_err(|_| RenderError::Failed(fantasymapcraft_base::Message::new("The PDF writer could not finish the document.")).into())
    })?;
    if cancel.is_cancelled() {
        return Err(RenderError::Cancelled.into());
    }
    sink.write_all(&bytes).map_err(refused)
}

/// A [`Sink`] that writes what it is given as base64 (RFC 4648, padded) to another, in chunks of
/// about [`BASE64_CHUNK`] bytes; [`Base64::finish`] writes the rest.
pub struct Base64<'a> {
    sink: &'a mut dyn Sink,
    pending: [u8; 3],
    held: usize,
    out: Vec<u8>,
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

impl<'a> Base64<'a> {
    /// Nothing written yet to `sink`.
    pub fn new(sink: &'a mut dyn Sink) -> Base64<'a> {
        Base64 { sink, pending: [0; 3], held: 0, out: Vec::with_capacity(BASE64_CHUNK) }
    }

    fn quad(&mut self, b: [u8; 3], n: usize) {
        let v = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            let c = if i <= n { BASE64[((v >> (18 - 6 * i)) & 63) as usize] } else { b'=' };
            self.out.push(c);
        }
    }

    /// Writes what is held, padded.
    pub fn finish(&mut self) -> Result<(), fantasymapcraft_base::io::IoRefusal> {
        if self.held > 0 {
            let mut b = self.pending;
            b[self.held..].fill(0);
            self.quad(b, self.held);
            self.held = 0;
        }
        self.sink.write_all(&self.out)?;
        self.out.clear();
        Ok(())
    }
}

impl Sink for Base64<'_> {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), fantasymapcraft_base::io::IoRefusal> {
        for &b in bytes {
            self.pending[self.held] = b;
            self.held += 1;
            if self.held == 3 {
                self.quad(self.pending, 3);
                self.held = 0;
                if self.out.len() >= BASE64_CHUNK {
                    self.sink.write_all(&self.out)?;
                    self.out.clear();
                }
            }
        }
        Ok(())
    }

    fn sync_data(&mut self) -> Result<(), fantasymapcraft_base::io::IoRefusal> {
        self.sink.sync_data()
    }

    fn sync_all(&mut self) -> Result<(), fantasymapcraft_base::io::IoRefusal> {
        self.sink.sync_all()
    }
}

/// `inner`'s progress scaled to the share `of` of its whole.
pub(crate) struct Share<'a> {
    pub inner: &'a dyn Progress,
    pub of: (u64, u64),
}

impl Progress for Share<'_> {
    fn report(&self, done: u64, total: u64) {
        self.inner.report(done.min(total).saturating_mul(self.of.0), total.saturating_mul(self.of.1));
    }
}

/// A premultiplied colour in `[0, 255]` as RGBA8, each channel at most its alpha (NaN to 0).
fn premultiplied(c: [f64; 4]) -> [u8; 4] {
    let a = if c[3].is_nan() { 0.0 } else { c[3].clamp(0.0, 255.0) };
    [c[0], c[1], c[2], a].map(|v| (v.max(0.0).min(a) + 0.5).floor() as u8)
}

#[cfg(test)]
mod tests {
    use super::{Base64, Light, Near, Surface};
    use fantasymapcraft_base::io::{IoRefusal, RefusalKind, Sink};
    use fantasymapcraft_derive::{CancelToken, InOrder};

    #[derive(Default)]
    struct Kept(Vec<u8>, Option<usize>);

    impl Sink for Kept {
        fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
            if self.1.is_some_and(|n| self.0.len() + bytes.len() > n) {
                return Err(IoRefusal::new(RefusalKind::StorageFull, "full"));
            }
            self.0.extend_from_slice(bytes);
            Ok(())
        }
        fn sync_data(&mut self) -> Result<(), IoRefusal> {
            Ok(())
        }
        fn sync_all(&mut self) -> Result<(), IoRefusal> {
            Ok(())
        }
    }

    /// A plate held over the flat sheet: every flat pixel [`Near`] leaves out of the light's working has the whole of it,
    /// and the plate darkens some of the others.
    #[test]
    fn what_is_too_far_to_be_darkened_has_the_whole_light() {
        const PX: usize = 240;
        let (cell, high, side) = (10.0, 300.0, PX as f64 * 10.0);
        let square = |x0: f64, x1: f64, z: f64| [[x0, x0, z], [x1, x0, z], [x1, x1, z], [x0, x1, z]];
        let positions: Vec<[f64; 3]> = square(0.0, side, 0.0).into_iter().chain(square(900.0, 1900.0, high)).collect();
        let flat: Vec<[f64; 2]> = positions.iter().map(|p| [p[0], p[1]]).collect();
        let normals = vec![[0.0, 0.0, 1.0]; positions.len()];
        let surface = Surface { positions: &positions, flat: &flat, normals: &normals, triangles: &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]], rim: &[] };
        let light = Light::of(&surface, cell, PX * PX, &InOrder, &CancelToken::new()).unwrap();
        let near = Near::of(&surface, [0.0, 0.0], [1.0 / cell; 2], PX, PX);
        let (mut far, mut dark) = (0, 0);
        for y in 0..PX {
            for x in 0..PX {
                let got = light.at([(x as f64 + 0.5) * cell, (y as f64 + 0.5) * cell, 0.0], [0.0, 0.0, 1.0]);
                if near.holds(x, y) {
                    dark += usize::from(got.0 < 1.0);
                } else {
                    assert_eq!(got, (1.0, 1.0), "at {x}, {y}");
                    far += 1;
                }
            }
        }
        assert!(far > 1000 && dark > 1000, "{far} pixels left out, {dark} darkened");
    }

    fn encoded(bytes: &[u8], parts: usize) -> String {
        let mut kept = Kept::default();
        let mut b = Base64 { sink: &mut kept, pending: [0; 3], held: 0, out: Vec::new() };
        for part in bytes.chunks(parts.max(1)) {
            b.write_all(part).unwrap();
        }
        b.finish().unwrap();
        String::from_utf8(kept.0).unwrap()
    }

    /// RFC 4648 §10's vectors, whole and a byte at a time; a refusal of the sink underneath comes back.
    #[test]
    fn base64_matches_the_rfcs_vectors_and_passes_a_refusal_on() {
        for (plain, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(encoded(plain.as_bytes(), 6), want, "{plain}");
            assert_eq!(encoded(plain.as_bytes(), 1), want, "{plain}, a byte at a time");
        }
        let mut full = Kept(Vec::new(), Some(2));
        let mut b = Base64 { sink: &mut full, pending: [0; 3], held: 0, out: Vec::new() };
        b.write_all(b"foo").unwrap();
        assert!(b.finish().is_err(), "the sink's refusal is passed on");
    }
}
