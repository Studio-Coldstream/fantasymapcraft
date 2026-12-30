//! A temple site: a stepped floor with rows of columns on it, seen from the front and above. Whole under its roof; roofless,
//! the beams still lying on the columns; half fallen, drums and stumps about the floor; and seen from its corner.

use fantasymapcraft_geom::BoolOp;

use super::super::form::Space;
use super::super::{Figure, Nib, Room, Tone, closed, line, poly};
use super::{FINE, POSES, grass};
use crate::hand::{HandError, V, add, combine, lerp, mul};
use crate::rng::Stream;

/// How the floor lies on the page: where its near corner is, and how far one unit along its front and along its depth goes.
#[derive(Clone, Copy)]
struct Site {
    at: Space,
    near: V,
    along: V,
    deep: V,
}

impl Site {
    /// The point `x` along, `z` deep and `y` up, in the pose's space.
    fn spot(self, x: f64, z: f64, y: f64) -> V {
        add(add(self.near, [0.0, y]), add(mul(self.along, x), mul(self.deep, z)))
    }

    /// A slab of the floor from `(x0, z0)` to `(x1, z1)`, its top at `y`, `h` thick: its top, its front and its side.
    fn slab(self, [x0, z0]: V, [x1, z1]: V, y: f64, h: f64) -> Result<Vec<Figure>, HandError> {
        let p = |x: f64, z: f64, y: f64| self.spot(x, z, y);
        let front = [p(x0, z0, y - h), p(x0, z0, y), p(x1, z0, y), p(x1, z0, y - h)];
        let side = [p(x1, z0, y - h), p(x1, z0, y), p(x1, z1, y), p(x1, z1, y - h)];
        let top = [p(x0, z0, y), p(x0, z1, y), p(x1, z1, y), p(x1, z0, y)];
        Ok(vec![self.face(&top, None)?, self.face(&side, Some(Tone::Dark))?, self.face(&front, None)?])
    }

    fn face(self, points: &[V], tone: Option<Tone>) -> Result<Figure, HandError> {
        let ring = self.at.path(points);
        let body = poly(&ring)?;
        let mut faces = vec![(Tone::Pale, body.clone())];
        faces.extend(tone.map(|t| (t, body.clone())));
        Ok(Figure { body: Some(body), faces, lines: vec![line(closed(&ring), 0.4, Nib::Edge)], pressed: Vec::new() })
    }

    /// A column at `(x, z)`, `tall` high from `y`, `half` a unit of the page broad each way; `broken` ends in a jagged top.
    fn column(self, [x, z]: V, y: f64, tall: f64, half: f64, broken: bool) -> Result<Figure, HandError> {
        let [cx, cy] = self.spot(x, z, y);
        let (h, top) = (half, cy + tall);
        let shaft = if broken {
            vec![[cx - h, cy], [cx - 0.94 * h, top - 0.8 * h], [cx - 0.3 * h, top + 0.4 * h], [cx + 0.1 * h, top - 0.9 * h], [cx + 0.92 * h, top], [cx + h, cy]]
        } else {
            vec![
                [cx - h, cy],
                [cx - 0.86 * h, top - h],
                [cx - 1.5 * h, top - 0.2 * h],
                [cx - 1.5 * h, top + 0.3 * h],
                [cx + 1.5 * h, top + 0.3 * h],
                [cx + 1.5 * h, top - 0.2 * h],
                [cx + 0.86 * h, top - h],
                [cx + h, cy],
            ]
        };
        let foot = [[cx - 1.4 * h, cy - 0.5 * h], [cx - 1.4 * h, cy + 0.5 * h], [cx + 1.4 * h, cy + 0.5 * h], [cx + 1.4 * h, cy - 0.5 * h]];
        let (shaft, foot) = (self.at.path(&shaft), self.at.path(&foot));
        let body = crate::hand::union_all([poly(&shaft)?, poly(&foot)?])?;
        let s = if self.at.flip { -1.0 } else { 1.0 };
        let right = poly(&self.at.path(&[[cx + 0.2 * h * s, cy - h], [cx + 0.2 * h * s, top + h], [cx + 3.0 * h * s, top + h], [cx + 3.0 * h * s, cy - h]]))?;
        let lines = vec![
            line(closed(&shaft), 0.36, Nib::Edge),
            line(closed(&foot), 0.3, Nib::Edge),
            line(self.at.path(&[[cx - 0.36 * h, cy + 1.2 * h], [cx - 0.32 * h, top - 1.6 * h]]), 0.34, Nib::Texture),
        ];
        Ok(Figure {
            faces: vec![(Tone::Pale, body.clone()), (Tone::Dark, combine(&body, &right, BoolOp::Intersection)?)],
            body: Some(body),
            lines,
            pressed: Vec::new(),
        })
    }

    /// A drum fallen from a column, lying at `(x, z)`.
    fn drum(self, [x, z]: V, y: f64, r: f64, long: f64) -> Result<Vec<Figure>, HandError> {
        let [cx, cy] = self.spot(x, z, y);
        let end = |c: V| -> Vec<V> { super::oval([0.0, 0.0], 1.0, 1.0).into_iter().map(|q| add(c, [0.62 * r * q[0], r * q[1]])).collect() };
        let (a, b) = ([cx, cy + r], [cx + long, cy + r + 0.16 * long]);
        let side = [[a[0], a[1] - r], [a[0], a[1] + r], [b[0], b[1] + r], [b[0], b[1] - r]];
        let far = self.face(&end(b), Some(Tone::Dark))?;
        let mut barrel = self.face(&side, None)?;
        let low = poly(&self.at.path(&[side[0], lerp(side[0], side[1], 0.4), lerp(side[3], side[2], 0.4), side[3]]))?;
        barrel.faces.push((Tone::Dark, low));
        Ok(vec![far, barrel, self.face(&end(a), None)?])
    }

    /// A beam lying on the columns from `(x0, z0)` to `(x1, z1)`, its foot at `y`, `h` high; `tone` for one turned from the light.
    fn beam(self, a: V, b: V, y: f64, h: f64, tone: Option<Tone>) -> Result<Figure, HandError> {
        let p = |q: V, y: f64| self.spot(q[0], q[1], y);
        let mut f = self.face(&[p(a, y), p(a, y + h), p(b, y + h), p(b, y)], tone)?;
        f.lines.push(line(self.at.path(&[p(a, y + 0.55 * h), p(b, y + 0.55 * h)]), 0.36, Nib::Edge));
        Ok(f)
    }
}

/// The temple site in its `shape` (0 to [`POSES`] − 1).
pub(in super::super) fn columns(rng: &mut Stream, r: Room, shape: u32) -> Result<Vec<Figure>, HandError> {
    let shape = shape % POSES;
    let at = Space::new(r, 66.0, false);
    // The front along x from 0 to 1, the depth from 0 to 1.
    let site = if shape == 3 {
        Site { at, near: [38.0, 2.0], along: [58.0, 13.0], deep: [-34.0, 14.0] }
    } else {
        Site { at, near: [3.0, 2.0], along: [74.0, 0.0], deep: [20.0, 16.0] }
    };
    let mut out = Vec::new();
    for (k, h) in [(0.0, 2.6), (1.0, 2.6), (2.0, 2.6)] {
        let inset = 0.035 * k;
        if shape == 3 {
            out.extend(corner_slab(site, inset, (k + 1.0) * h, h)?);
        } else {
            out.extend(site.slab([inset, inset], [1.0 - inset, 1.0 - inset], (k + 1.0) * h, h)?);
        }
    }
    let floor = 7.8;
    match shape {
        0 => whole(site, floor, &mut out)?,
        1 => roofless(site, floor, &mut out)?,
        2 => fallen(site, rng, floor, &mut out)?,
        _ => cornered(site, floor, &mut out)?,
    }
    out.push(grass(at, rng, if shape == 3 { &[[20.0, 3.0], [78.0, 3.0]] } else { &[[88.0, 3.4], [97.0, 10.0]] }));
    Ok(out)
}

/// A slab seen from its corner: both its near sides show, the right one from the light.
fn corner_slab(site: Site, inset: f64, y: f64, h: f64) -> Result<Vec<Figure>, HandError> {
    let (a, b) = (inset, 1.0 - inset);
    let p = |x: f64, z: f64, y: f64| site.spot(x, z, y);
    Ok(vec![
        site.face(&[p(a, a, y), p(a, b, y), p(b, b, y), p(b, a, y)], None)?,
        site.face(&[p(a, a, y - h), p(a, a, y), p(a, b, y), p(a, b, y - h)], None)?,
        site.face(&[p(a, a, y - h), p(a, a, y), p(b, a, y), p(b, a, y - h)], Some(Tone::Dark))?,
    ])
}

const TALL: f64 = 26.0;
/// The columns' lines, inside the floor's edge.
const EDGE: f64 = 0.13;

/// `n` places from one line to the other.
fn row(n: u32) -> impl Iterator<Item = f64> {
    (0..n).map(move |k| EDGE + (1.0 - 2.0 * EDGE) * f64::from(k) / f64::from(n - 1))
}

fn whole(site: Site, floor: f64, out: &mut Vec<Figure>) -> Result<(), HandError> {
    // The dark of the hall behind the columns.
    let p = |x: f64, z: f64, y: f64| site.spot(x, z, y);
    let (a, b) = (EDGE, 1.0 - EDGE);
    let hall = poly(&site.at.path(&[p(a + 0.05, 0.42, floor), p(a + 0.05, 0.42, floor + TALL), p(b - 0.02, 0.42, floor + TALL), p(b - 0.02, 0.42, floor)]))?;
    for x in row(7).rev_all() {
        out.push(site.column([x, b], floor, TALL, 1.7, false)?);
    }
    out.push(Figure { body: Some(hall.clone()), faces: vec![(Tone::Black, hall)], ..Figure::default() });
    for z in [0.7, 0.42] {
        out.push(site.column([b, z], floor, TALL, 1.8, false)?);
    }
    for x in row(7) {
        out.push(site.column([x, a], floor, TALL, 1.9, false)?);
    }
    let y = floor + TALL;
    let (l, r) = (a - 0.05, b + 0.05);
    out.push(site.beam([r, l], [r, r], y, 4.6, Some(Tone::Dark))?);
    out.push(site.beam([l, l], [r, l], y, 4.6, None)?);
    // The roof slopes to the long front; its gable at the right.
    let (e, top) = (y + 4.6, 15.0);
    let (rl, rr) = (l - 0.02, r + 0.02);
    out.push(site.face(&[p(rr, l, e), p(rr, 0.5, e + top - 8.0), p(rr, r, e)], Some(Tone::Dark))?);
    let mut slope = site.face(&[p(rl, l, e), p(rl, 0.5, e + top - 8.0), p(rr, 0.5, e + top - 8.0), p(rr, l, e)], Some(Tone::Roof))?;
    for k in 1..14 {
        let x = rl + (rr - rl) * f64::from(k) / 14.0;
        slope.lines.push(line(site.at.path(&[p(x, l, e + 0.6), p(x, 0.5, e + top - 8.6)]), 0.34, Nib::Tile));
    }
    out.push(slope);
    Ok(())
}

/// The other way round, for the row behind.
trait RevAll: Iterator<Item = f64> + Sized {
    fn rev_all(self) -> std::vec::IntoIter<f64> {
        let mut all: Vec<f64> = self.collect();
        all.reverse();
        all.into_iter()
    }
}
impl<I: Iterator<Item = f64>> RevAll for I {}

fn roofless(site: Site, floor: f64, out: &mut Vec<Figure>) -> Result<(), HandError> {
    let (a, b) = (EDGE, 1.0 - EDGE);
    let y = floor + TALL;
    let (l, r) = (a - 0.05, b + 0.05);
    for x in row(6) {
        out.push(site.column([x, b], floor, TALL, 1.7, false)?);
    }
    out.push(site.beam([l, r], [r, r], y, 4.0, None)?);
    // An altar in the middle of the floor.
    out.extend(site.slab([0.42, 0.42], [0.58, 0.62], floor + 5.0, 5.0)?);
    for z in [0.68, 0.4] {
        out.push(site.column([a, z], floor, TALL, 1.8, false)?);
        out.push(site.column([b, z], floor, TALL, 1.8, false)?);
    }
    out.push(site.beam([l, r], [l, l], y, 4.0, None)?);
    out.push(site.beam([r, l], [r, r], y, 4.0, Some(Tone::Dark))?);
    for x in row(6) {
        out.push(site.column([x, a], floor, TALL, 1.9, false)?);
    }
    // The front beam and the gable above it, open to the sky.
    out.push(site.beam([l, l], [r, l], y, 4.6, None)?);
    let p = |x: f64, y: f64| site.spot(x, l, y);
    let e = y + 4.6;
    let mut gable = site.face(&[p(l - 0.02, e), p(0.5, e + 12.0), p(r + 0.02, e)], None)?;
    gable.lines.push(line(closed(&site.at.path(&[p(l + 0.1, e + 1.4), p(0.5, e + 9.4), p(r - 0.1, e + 1.4)])), 0.45, Nib::Edge));
    out.push(gable);
    Ok(())
}

fn fallen(site: Site, rng: &mut Stream, floor: f64, out: &mut Vec<Figure>) -> Result<(), HandError> {
    let (a, b) = (EDGE, 1.0 - EDGE);
    let mut stump = || rng.range(0.92, 1.08);
    for (x, tall) in row(6).zip([1.0, 1.0, 0.62, 0.24, 1.0, 0.4]) {
        let whole = tall > 0.99;
        out.push(site.column([x, b], floor, TALL * if whole { 1.0 } else { tall * stump() }, 1.7, !whole)?);
    }
    out.push(site.beam([a - 0.05, b], [a + 0.2, b], floor + TALL, 4.0, None)?);
    out.push(site.column([a, 0.55], floor, TALL * 0.5 * stump(), 1.8, true)?);
    out.extend(site.drum([0.6, 0.68], floor, 2.4, 6.0)?);
    out.push(site.column([b, 0.5], floor, TALL * 0.7 * stump(), 1.8, true)?);
    out.extend(site.drum([0.42, 0.44], floor, 2.6, 6.0)?);
    for (x, tall) in row(6).zip([1.0, 1.0, 1.0, 0.36, 0.14, 0.78]) {
        let whole = tall > 0.99;
        out.push(site.column([x, a], floor, TALL * if whole { 1.0 } else { tall * stump() }, 1.9, !whole)?);
    }
    // What is left of the front beam, broken off past the third column.
    let p = |x: f64, y: f64| site.spot(x, a - 0.03, y);
    let y = floor + TALL;
    let beam = [p(a - 0.05, y), p(a - 0.05, y + 4.6), p(a + 0.27, y + 4.6), p(a + 0.3, y + 3.0), p(a + 0.345, y + 2.6), p(a + 0.335, y)];
    out.push(site.face(&beam, None)?);
    // A column down across the steps, and blocks before them.
    out.extend(site.drum([0.6, 0.02], floor - 3.4, 2.3, 7.4)?);
    let at = site.at;
    for (x, y, w) in [(44.0, -1.6, 5.0), (69.0, -2.0, 6.4), (86.0, 5.0, 4.6)] {
        out.push(site.face(&[[x, y], [x + 0.6, y + 0.6 * w], [x + 0.8 * w, y + 0.74 * w], [x + w, y + 0.1 * w]], None)?);
        out.push(Figure { lines: vec![line(at.path(&[[x + 0.62 * w, y + 0.66 * w], [x + 0.7 * w, y + 0.1 * w]]), FINE, Nib::Stroke)], ..Figure::default() });
    }
    Ok(())
}

fn cornered(site: Site, floor: f64, out: &mut Vec<Figure>) -> Result<(), HandError> {
    let (a, b) = (EDGE, 1.0 - EDGE);
    let tall = 23.0;
    let y = floor + tall;
    let p = |x: f64, z: f64, y: f64| site.spot(x, z, y);
    // The hall behind the columns: its lit wall, and its long one in the shade of the roof.
    let inner = |x0: f64, z0: f64, x1: f64, z1: f64| poly(&site.at.path(&[p(x0, z0, floor), p(x0, z0, y), p(x1, z1, y), p(x1, z1, floor)]));
    for (dark, tone) in [(inner(0.24, 0.26, 0.24, 0.86)?, Tone::Dark), (inner(0.24, 0.26, 0.9, 0.26)?, Tone::Black)] {
        out.push(Figure { body: Some(dark.clone()), faces: vec![(Tone::Pale, dark.clone()), (tone, dark)], ..Figure::default() });
    }
    for z in row(5).rev_all() {
        out.push(site.column([a, z], floor, tall, 1.6, false)?);
    }
    for x in row(7).rev_all() {
        out.push(site.column([x, a], floor, tall, 1.75, false)?);
    }
    let (l, r) = (a - 0.05, b + 0.05);
    out.push(site.beam([l, l], [l, r], y, 4.4, None)?);
    out.push(site.beam([l, l], [r, l], y, 4.4, Some(Tone::Dark))?);
    // The gable over the short side, the roof along the long one.
    let e = y + 4.4;
    let mut gable = site.face(&[p(l, l - 0.03, e), p(l, 0.5, e + 10.0), p(l, r + 0.03, e)], None)?;
    gable.lines.push(line(closed(&site.at.path(&[p(l, l + 0.12, e + 1.4), p(l, 0.5, e + 7.6), p(l, r - 0.12, e + 1.4)])), 0.42, Nib::Edge));
    let mut slope = site.face(&[p(l, l - 0.03, e), p(l, 0.5, e + 10.0), p(r, 0.5, e + 10.0), p(r, l - 0.03, e)], Some(Tone::Roof))?;
    for k in 1..12 {
        let x = l + (r - l) * f64::from(k) / 12.0;
        slope.lines.push(line(site.at.path(&[p(x, l - 0.03, e + 0.5), p(x, 0.5, e + 9.6)]), 0.34, Nib::Tile));
    }
    out.push(slope);
    out.push(gable);
    Ok(())
}
