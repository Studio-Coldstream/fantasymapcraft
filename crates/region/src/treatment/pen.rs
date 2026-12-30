//! The pen a treatment line is drawn with (HP-02 requirement 11, D15): a line that swells and
//! thins, wanders a little to either side and, for a dry pen, breaks now and then, tapering into
//! each break.
//!
//! **Anchored to the map, not to the line** (requirement 6). The line is resampled at its vertices
//! and at its edges' lattice points ([`Lattice`]: a step apart, phased from the map's origin along
//! the edge's line, not from its ends), and the wander, the swell and the breaks at a point are
//! seeded value noise (`marks::noise`) at that point's map position, in fields of the line's own
//! seed. Nothing depends on arc length along the ring, on where the ring or an edge starts, so an
//! edit far away, even one that lengthens a long edge at its far end, leaves every point here, and
//! what the pen does there, the same bits. Two ripples have different seeds, so they are never parallel
//! copies of each other.
//!
//! **Drawn as areas.** Each unbroken run becomes a closed loop (its left side forward, its right
//! side back), and a ring with no break two loops (its two sides, the inner one reversed); the
//! loops go to `geom`'s non-zero union, so a line is an ordinary filled region that the CPU
//! renderer, the canvas and SVG all draw alike.

use fantasymapcraft_base::{QUANTA_PER_MU, Seed, blake3, canon::to_grid};
use fantasymapcraft_brush_model::BrushModelError;
use fantasymapcraft_brush_model::coast::CoastPen;
pub use fantasymapcraft_brush_model::coast::{MAX_BREAKS, MAX_PEN_WIDTH_MU, MAX_WOBBLE_MU, MIN_PEN_WIDTH_MU};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_marks::{NoiseKey, Purpose};

use fantasymapcraft_brush::BrushError;

/// The wavelength of a pen's sideways wander, in map units.
pub const WANDER_MU: f64 = 6.0;
/// The wavelength of its swell, in map units.
pub const SWELL_MU: f64 = 2.5;
/// The wavelength of its breaks, in map units.
pub const BREAK_MU: f64 = 9.0;

/// How a treatment line is drawn (see the [module](self) docs). Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pen(pub(crate) CoastPen);

impl Pen {
    /// A pen `width` wide whose width varies by up to `swell` of itself (0 to 1), that wanders up
    /// to `wobble` to either side and leaves out about `breaks` of the line (0 to
    /// [`MAX_BREAKS`]). Refused: a width below [`MIN_PEN_WIDTH_MU`] or past [`MAX_PEN_WIDTH_MU`], a wobble below
    /// 0 or past [`MAX_WOBBLE_MU`], a swell or breaks out of range, or any of them not a number.
    pub fn new(width: fantasymapcraft_base::Mu, swell: f64, wobble: fantasymapcraft_base::Mu, breaks: f64) -> Result<Self, BrushError> {
        Ok(Self(CoastPen::new(width, swell, wobble, breaks)?))
    }

    /// Its width, in quanta.
    pub fn width(&self) -> f64 {
        self.0.width()
    }

    /// How much its width may swell, as a share of itself (0 to 1).
    pub fn swell(&self) -> f64 {
        self.0.swell()
    }

    /// How far it may wander, in quanta.
    pub fn wobble(&self) -> f64 {
        self.0.wobble()
    }

    /// How much of the line it leaves out (0 to [`MAX_BREAKS`]).
    pub fn breaks(&self) -> f64 {
        self.0.breaks()
    }

    /// How far its ink may reach from the line it follows, in quanta: the wander and half the
    /// widest swell.
    pub fn reach(&self) -> f64 {
        self.0.reach()
    }

    /// The pen's resampling step for its noise, in quanta: a quarter of its shortest wavelength.
    pub(crate) fn step(&self) -> f64 {
        SWELL_MU.min(WANDER_MU) * QUANTA_PER_MU as f64 / 4.0
    }
}

/// The noise fields of one line: its own key, from the treatment's seed, what the line is and its
/// number.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ink {
    key: NoiseKey,
    pen: Pen,
}

impl Ink {
    pub(crate) fn new(seed: Seed, what: &str, n: u32, pen: Pen) -> Self {
        let mut h = blake3::Hasher::new_derive_key(b"FantasyMapCraft 2026-12-06 coast treatment line");
        h.update(&seed.0.to_le_bytes()).update(what.as_bytes()).update(&n.to_le_bytes());
        let [a, b, c, d, e, f, g, i, ..] = h.finalize();
        Self { key: NoiseKey::new(Seed(u64::from_le_bytes([a, b, c, d, e, f, g, i])), Purpose::Edge), pen }
    }

    fn field(&self, octave: u32, x: f64, y: f64, wavelength_mu: f64) -> f64 {
        let w = wavelength_mu * QUANTA_PER_MU as f64;
        self.key.value(octave, x / w, y / w)
    }

    /// At map point `(x, y)` (quanta): the sideways offset and the half width (0 in a break).
    pub(crate) fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let pen = &self.pen;
        let offset = if pen.wobble() > 0.0 { pen.wobble() * self.field(0, x, y, WANDER_MU) } else { 0.0 };
        let swell = if pen.swell() > 0.0 { 1.0 + pen.swell() * self.field(1, x, y, SWELL_MU) } else { 1.0 };
        // Value noise gathers near 0: a threshold from −0.6 to 0 leaves out about none to 60 %.
        let taper = if pen.breaks() > 0.0 {
            let threshold = -0.6 + pen.breaks();
            ((self.field(2, x, y, BREAK_MU) - threshold) / 0.12).clamp(0.0, 1.0)
        } else {
            1.0
        };
        (offset, pen.width() * swell * taper / 2.0)
    }

    /// A random number in `[−1, 1]` at map point `(x, y)`, for what a pen does once per mark (a
    /// hatch stroke's length, its station's shift).
    pub(crate) fn jitter(&self, octave: u32, x: f64, y: f64) -> f64 {
        self.field(3 + octave, x, y, 0.37)
    }
}

/// The line through `a → b` in lowest terms: its direction `(p, q)` divided by their greatest
/// common divisor (the edge's orientation kept) and `c = q·x − p·y` for its points. Every edge
/// along one line in one direction has the same three integers, whatever its ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub p: i64,
    pub q: i64,
    pub c: i128,
}

fn gcd(mut a: i64, mut b: i64) -> i64 {
    (a, b) = (a.saturating_abs(), b.saturating_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Line {
    /// The line of `a → b`, or none for an edge of no length.
    pub(crate) fn of(a: GridPoint, b: GridPoint) -> Option<Self> {
        // Grid coordinates lie within the map's extent: differences fit an i64.
        let (dx, dy) = (b.x.saturating_sub(a.x), b.y.saturating_sub(a.y));
        let g = gcd(dx, dy);
        if g == 0 {
            return None;
        }
        let (p, q) = (dx / g, dy / g);
        Some(Self { p, q, c: i128::from(q) * i128::from(a.x) - i128::from(p) * i128::from(a.y) })
    }

    /// Its unit normal away from a canonical ring's region ([`outward`]), from `(p, q)` alone.
    pub(crate) fn normal(self) -> [f64; 2] {
        let (p, q) = (self.p as f64, self.q as f64);
        let len = (p * p + q * q).sqrt();
        outward(p / len, q / len)
    }
}

/// The unit normal of `a → b` on the side away from a canonical ring's region ([`outward`]), from
/// its line in lowest terms, so an edge lengthened along its line keeps the same bits.
fn normal(a: GridPoint, b: GridPoint) -> Option<[f64; 2]> {
    Line::of(a, b).map(Line::normal)
}

/// The outward normal of a canonical ring's unit direction `(dx, dy)`: `geom` winds outer rings
/// counter-clockwise and holes clockwise as the map is seen (`y` down), so `(−dy, dx)` points
/// out of the region on both (into the water round an island and into a lake).
pub(crate) fn outward(dx: f64, dy: f64) -> [f64; 2] {
    [-dy, dx]
}

/// A point of a resampled line: where it is, the normal there (away from the region the line
/// bounds, unit length).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Station {
    pub p: [f64; 2],
    pub n: [f64; 2],
}

fn pt(p: GridPoint) -> [f64; 2] {
    [p.x as f64, p.y as f64]
}

/// The points of an edge's lattice: on the edge's line, where its dominant coordinate (the one
/// it moves along more) is a whole multiple of `step` times that coordinate's share of the
/// direction, so consecutive points lie `step` apart along the edge. Each is computed from the
/// edge's line in lowest terms ([`Line`]), its index and `step` alone, never from the edge's ends:
/// an edge lengthened or cut at one end keeps every point along the rest of it, the same bits
/// (requirement 6). Strictly between the ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lattice {
    line: Line,
    /// Whether the dominant coordinate is `y`.
    steep: bool,
    spacing: f64,
    first: i64,
    last: i64,
    forward: bool,
}

impl Lattice {
    /// The lattice of `a → b` at `step` (quanta), or none for an edge of no length.
    pub(crate) fn new(a: GridPoint, b: GridPoint, step: f64) -> Option<Self> {
        let line = Line::of(a, b)?;
        if step.is_nan() || step <= 0.0 {
            return None;
        }
        let steep = line.q.unsigned_abs() > line.p.unsigned_abs();
        let (p, q) = (line.p as f64, line.q as f64);
        let (along, ua, ub) = if steep { (q.abs(), a.y as f64, b.y as f64) } else { (p.abs(), a.x as f64, b.x as f64) };
        let spacing = step * along / (p * p + q * q).sqrt();
        let (lo, hi) = (ua.min(ub), ua.max(ub));
        // Coordinates are within the map's extent and steps at least a quantum (a pen is at least
        // a quantum wide): the quotients fit an i64, and saturate if not.
        let (first, last) = (((lo / spacing).floor() as i64).saturating_add(1), ((hi / spacing).ceil() as i64).saturating_sub(1));
        Some(Self { line, steep, spacing, first, last, forward: ub > ua })
    }

    /// The point at index `j`, from the line and the spacing alone.
    fn at(self, j: i64) -> [f64; 2] {
        let u = j as f64 * self.spacing;
        let (p, q, c) = (self.line.p as f64, self.line.q as f64, self.line.c as f64);
        // On the line q·x − p·y = c.
        if self.steep { [(c + p * u) / q, u] } else { [u, (q * u - c) / p] }
    }

    /// How many points it has.
    pub(crate) fn count(self) -> u64 {
        u64::try_from(self.last.saturating_sub(self.first).saturating_add(1)).unwrap_or(0)
    }

    /// Its points in order from the edge's first end: each lattice index and position.
    pub(crate) fn points(self) -> impl Iterator<Item = (i64, [f64; 2])> {
        let n = self.count();
        (0..n).map(move |k| {
            let k = i64::try_from(k).unwrap_or(i64::MAX);
            let j = if self.forward { self.first.saturating_add(k) } else { self.last.saturating_sub(k) };
            (j, self.at(j))
        })
    }
}

/// How many points [`resample`] could make from the closed ring `points` at `step`, counted before
/// any is made.
pub(crate) fn resample_count(points: &[GridPoint], step: f64) -> u64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let at = |k: usize| points.get(k % n).copied().unwrap_or_default();
            Lattice::new(at(i), at(i + 1), step).map_or(0, |l| l.count()).saturating_add(1)
        })
        .fold(0, u64::saturating_add)
}

/// The closed ring `points` resampled: its vertices (each with the mean of its two edges'
/// normals) and its edges' lattice points at `step` ([`Lattice`]) that `keep` keeps, given their
/// lattice index and position.
pub(crate) fn resample(points: &[GridPoint], step: f64, keep: &dyn Fn(i64, [f64; 2]) -> bool) -> Vec<Station> {
    let n = points.len();
    let mut out = Vec::new();
    for i in 0..n {
        let at = |k: usize| points.get(k % n).copied().unwrap_or_default();
        let (prev, a, b) = (at(i + n - 1), at(i), at(i + 1));
        let Some(nb) = normal(a, b) else { continue };
        let na = normal(prev, a).unwrap_or(nb);
        let (mx, my) = (na[0] + nb[0], na[1] + nb[1]);
        let ml = (mx * mx + my * my).sqrt();
        let mean = if ml > 1e-9 { [mx / ml, my / ml] } else { nb };
        out.push(Station { p: pt(a), n: mean });
        if let Some(l) = Lattice::new(a, b, step) {
            out.extend(l.points().filter(|&(j, p)| keep(j, p)).map(|(_, p)| Station { p, n: nb }));
        }
    }
    out
}

fn grid(x: f64, y: f64) -> Result<GridPoint, BrushError> {
    match (to_grid(x), to_grid(y)) {
        (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
        _ => Err(BrushModelError::OutOfRange { field: "treatment.position" }.into()),
    }
}

/// The loops of the closed line `stations` drawn with `ink`: two for an unbroken line, one per run
/// between breaks otherwise (see the [module](self) docs).
pub(crate) fn draw_ring(stations: &[Station], ink: &Ink) -> Result<Vec<Vec<GridPoint>>, BrushError> {
    let marks: Vec<(Station, f64)> = stations
        .iter()
        .map(|s| {
            let (offset, half) = ink.at(s.p[0], s.p[1]);
            (Station { p: [s.p[0] + s.n[0] * offset, s.p[1] + s.n[1] * offset], n: s.n }, half)
        })
        .collect();
    let side = |s: &Station, h: f64| grid(s.p[0] + s.n[0] * h, s.p[1] + s.n[1] * h);
    let n = marks.len();
    let Some(first_break) = marks.iter().position(|(_, h)| *h <= 0.0) else {
        let outer = marks.iter().map(|(s, h)| side(s, *h)).collect::<Result<Vec<_>, _>>()?;
        let inner = marks.iter().rev().map(|(s, h)| side(s, -*h)).collect::<Result<Vec<_>, _>>()?;
        return Ok(vec![outer, inner]);
    };
    // Runs between breaks, the ring read from its first break round to it again, each closed by
    // the break points either side (where the half width is 0).
    let mut loops = Vec::new();
    let mut run: Vec<(Station, f64)> = Vec::new();
    let mut before = marks.get(first_break).map(|m| m.0);
    for k in 1..=n {
        let Some(&(s, h)) = marks.get((first_break + k) % n) else { continue };
        if h > 0.0 {
            run.push((s, h));
            continue;
        }
        if let (Some(b), false) = (before, run.is_empty()) {
            let mut l = vec![side(&b, 0.0)?];
            for (s, h) in &run {
                l.push(side(s, *h)?);
            }
            l.push(side(&s, 0.0)?);
            for (s, h) in run.iter().rev() {
                l.push(side(s, -*h)?);
            }
            loops.push(l);
        }
        run.clear();
        before = Some(s);
    }
    Ok(loops)
}

/// A short open mark from `a` to `b` (quanta) drawn with `ink`, tapering from the pen's width at
/// `a` to a third of it at `b`: one loop.
pub(crate) fn draw_mark(a: [f64; 2], b: [f64; 2], ink: &Ink, steps: u32) -> Result<Option<Vec<GridPoint>>, BrushError> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 0.0 {
        return Ok(None);
    }
    let side = [-dy / len, dx / len];
    let steps = steps.max(1);
    let mut left = Vec::new();
    let mut right = Vec::new();
    for k in 0..=steps {
        let t = f64::from(k) / f64::from(steps);
        let (x, y) = (a[0] + dx * t, a[1] + dy * t);
        let (offset, half) = ink.at(x, y);
        let half = half.max(ink.pen.width() / 6.0) * (1.0 - 0.66 * t);
        let (cx, cy) = (x + side[0] * offset * 0.25, y + side[1] * offset * 0.25);
        left.push(grid(cx + side[0] * half, cy + side[1] * half)?);
        right.push(grid(cx - side[0] * half, cy - side[1] * half)?);
    }
    left.extend(right.into_iter().rev());
    Ok(Some(left))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two edges from the origin along one line, one lengthened (the review's counterexample: a
    /// direction 559 and 693 times `(31191, 19420)`, step 640): every index both have is the same
    /// point, the same bits, and so is the normal.
    #[test]
    fn a_lattice_point_is_the_same_bits_on_every_edge_along_its_line() {
        let (p, q) = (31_191, 19_420);
        let a = GridPoint::new(0, 0);
        let (short, long) = (GridPoint::new(p * 559, q * 559), GridPoint::new(p * 693, q * 693));
        let (x, y) = (Lattice::new(a, short, 640.0).unwrap(), Lattice::new(a, long, 640.0).unwrap());
        let long_points: std::collections::BTreeMap<i64, [u64; 2]> = y.points().map(|(j, p)| (j, p.map(f64::to_bits))).collect();
        let mut shared = 0;
        for (j, point) in x.points() {
            assert_eq!(long_points.get(&j), Some(&point.map(f64::to_bits)), "index {j}");
            shared += 1;
        }
        assert!(shared > 12_123, "only {shared} points shared");
        assert_eq!(normal(a, short).map(|n| n.map(f64::to_bits)), normal(a, long).map(|n| n.map(f64::to_bits)));
    }
}
