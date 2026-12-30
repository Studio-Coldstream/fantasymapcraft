//! The coast synthesiser, outline to land (D64; recipe [`OUTLINE_RECIPE`]): a rough closed sketch,
//! a shore character and a seed become land whose coast has long smooth beach arcs, jagged rocky
//! runs and inlets where rivers meet the sea, and stays within a band of the sketch.
//!
//! **How.** The sketch is resolved into a region by `geom` (a sketch that crosses itself is
//! allowed), and each of its rings is resampled at an even spacing (the band over `2 + 2·detail`)
//! and smoothed, which rounds the sketch's corners. The ring is cut into **runs**, beach or rocky:
//! each run's kind is drawn with the rockiness as its chance, nudged towards rocky on headlands
//! and towards beach in bays of the sketch, and its length drawn from its kind's range (beaches
//! long, rocky runs shorter). Each sample then moves along the coast's seaward normal:
//!
//! - **beach**: a gentle bay across the whole run (deeper for a longer run) and a faint ripple;
//! - **rocky**: gradient noise of many octaves whose scale, strength, roughness and seaward lean
//!   are drawn per run, so one rocky stretch has headlands and coves a few bands across with fine
//!   detail on them and the next is a short fine jag. The noise runs on a phase that advances
//!   at each sample's own scale, so the scale changes smoothly along the coast without a seam;
//! - both: one slow swell, and the kinds blended over about half a band where runs meet; the move
//!   eases off as it nears its limit instead of flattening against it.
//!
//! Each sample's total move from its point on the sketch is then held within its band: the band
//! times [`Shore::band_share`] of its kind.
//!
//! **Inlets** open at each river mouth given and at seeded beach bays, each one of three kinds,
//! drawn: most river mouths open an **estuary**, a funnel cut from the land that widens toward
//! the sea from a narrow rounded head where the river leaves it, along a gently curving centre
//! line, its mouth opening through a shallow dent in the coast; most seeded inlets are **open
//! bays**, a dent in the coast itself (each sample moved inland by a bowl of its distance along
//! the coast, with its own reach and shape on each side), wider at the mouth than deep and
//! meeting the coast smoothly; now and then either is a **cove**, a narrow entrance to a round
//! basin. Each draws its size from a wide range, and its head may lie past the band (a river's
//! always does), up to [`INLET_REACH`] bands from the sketch.
//!
//! The moved rings are put on the grid and resolved by `geom`, the inlets taken away, and pieces of
//! land or water smaller than half a band square are not kept. The result is refused past
//! [`MAX_VERTICES`] points or [`MAX_RINGS`] rings.
//!
//! **Reported.** [`Coast::runs`] gives, per run, the coast points well inside it (past its blend)
//! that are still on the land's coast, in unbroken stretches (each point a vertex of the land, and
//! the land's coast running straight from each to the next), so callers and tests can tell a
//! beach from a rocky stretch. [`Coast::inlets`] gives each inlet whose head is on the land's
//! coast; a river mouth whose inlet did not survive (cut off, or its land too small to keep) is
//! listed in [`Coast::lost_mouths`].

use std::collections::BTreeMap;

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::{Mu, QUANTA_PER_MU};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, boolean};

use crate::error::{WorldgenError, count, number};
use crate::noise::{Stream, derive, fbm1};
use crate::{MAX_RINGS, MAX_VERTICES, Recipe};

/// The coast synthesiser's recipe. Its version changes whenever its output for some input does.
pub const OUTLINE_RECIPE: Recipe = Recipe { id: "worldgen.outline", version: 3 };

/// The most points a sketch may have.
pub const MAX_SKETCH_POINTS: usize = 4096;
/// The coast band's bounds, in map units.
pub const MIN_BAND_MU: f64 = 0.25;
pub const MAX_BAND_MU: f64 = 10_000.0;
/// The detail levels.
pub const MAX_OUTLINE_DETAIL: u32 = 8;
/// The most seeded inlets.
pub const MAX_INLETS: u32 = 16;
/// The most river mouths given.
pub const MAX_MOUTHS: usize = 64;
/// How far from the sketch a river mouth may be, in bands.
pub const MOUTH_REACH: f64 = 2.0;
/// How far inland from the sketch an inlet may reach, in bands: an inlet is the one part of the
/// coast that may leave the band.
pub const INLET_REACH: f64 = 3.0;

/// A stretch of coast's character (D64).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shore {
    /// Long smooth arcs.
    Beach,
    /// Jagged runs: headlands and coves with fine detail on them.
    Rocky,
}

impl Shore {
    /// The share of the band this kind of coast may move from the sketch.
    pub fn band_share(self) -> f64 {
        match self {
            Shore::Beach => 0.7,
            Shore::Rocky => 1.0,
        }
    }
}

/// What the coast synthesiser is asked for. Every field is checked by [`OutlineParams::check`]
/// before any work.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineParams {
    /// How far the coast may stray from the sketch, [`MIN_BAND_MU`] to [`MAX_BAND_MU`].
    pub band: Mu,
    /// 0 to 1: the share of the coast that is rocky rather than beach.
    pub rockiness: f64,
    /// 1 to [`MAX_OUTLINE_DETAIL`]: points per band along the coast, and the finest rocky detail.
    pub detail: u32,
    /// 0 to [`MAX_INLETS`]: inlets to open at seeded bays, besides those at `mouths`.
    pub inlets: u32,
    /// River mouths (at most [`MAX_MOUTHS`]), each within [`MOUTH_REACH`] bands of the sketch: an
    /// inlet opens on the coast nearest each.
    pub mouths: Vec<GridPoint>,
}

impl Default for OutlineParams {
    fn default() -> Self {
        Self { band: Mu(12.0), rockiness: 0.4, detail: 4, inlets: 1, mouths: Vec::new() }
    }
}

impl OutlineParams {
    /// `Ok` if every parameter is within its bounds and every mouth within `limits`.
    pub fn check(&self, limits: &Limits) -> Result<(), WorldgenError> {
        number("band", self.band.0, MIN_BAND_MU, MAX_BAND_MU)?;
        number("rockiness", self.rockiness, 0.0, 1.0)?;
        count("detail", self.detail, 1, MAX_OUTLINE_DETAIL)?;
        count("inlets", self.inlets, 0, MAX_INLETS)?;
        if self.mouths.len() > MAX_MOUTHS {
            return Err(WorldgenError::CountOutOfRange { param: "mouths", value: self.mouths.len() as u64, min: 0, max: MAX_MOUTHS as u64 });
        }
        if self.mouths.iter().any(|m| m.check(limits).is_err()) {
            return Err(WorldgenError::OutsideLimits { param: "mouths" });
        }
        Ok(())
    }
}

/// Land made from a sketch.
#[derive(Clone, Debug, PartialEq)]
pub struct Coast {
    pub land: MultiPolygon,
    /// The coast well inside each run that is on the land's coast, in unbroken stretches, in order
    /// along each ring: each point is a vertex of the land, and the land's coast runs straight from
    /// each point to the next.
    pub runs: Vec<CoastRun>,
    /// The inlets whose head is on the land's coast: mouths given first, in their order, then
    /// seeded ones.
    pub inlets: Vec<Inlet>,
    /// The river mouths (indices into [`OutlineParams::mouths`]) whose inlet did not survive: cut
    /// off from the coast, or on land too small to keep. A river there has no inlet to leave by.
    pub lost_mouths: Vec<usize>,
}

/// The coast points well inside one run.
#[derive(Clone, Debug, PartialEq)]
pub struct CoastRun {
    pub shore: Shore,
    pub coast: Vec<GridPoint>,
}

/// An inlet: where it opens on the sketch, and its head, the end of its basin farthest inland and
/// a vertex of the land's coast, where a river would leave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inlet {
    pub mouth: GridPoint,
    pub head: GridPoint,
    /// The index of the river mouth it opens at, in [`OutlineParams::mouths`]; `None` for a
    /// seeded inlet.
    pub river: Option<usize>,
}

pub(crate) type P = (f64, f64);

/// One ring of the sketch at work.
struct Work {
    /// Samples on the sketch, smoothed samples, seaward normals.
    s: Vec<P>,
    b: Vec<P>,
    n: Vec<P>,
    /// Arc length between samples, in quanta.
    step: f64,
    runs: Vec<(usize, usize, Shore)>,
    /// How rocky each sample is, 0 to 1, blended where runs meet.
    rocky: Vec<f64>,
    /// Each sample's rocky character, blended where runs meet.
    rock: Vec<Rock>,
}

/// A rocky run's character, drawn per run.
#[derive(Clone, Copy, Default)]
struct Rock {
    /// The width of its headlands and coves, in bands.
    scale: f64,
    /// Their strength, a share of the band.
    amp: f64,
    /// The strength of the fine jag on them, a share of the band.
    fine: f64,
    /// The run's push seaward (a headland) or landward (a cove), a share of the band.
    lean: f64,
}

impl std::ops::Add for Rock {
    type Output = Rock;
    fn add(self, o: Rock) -> Rock {
        Rock { scale: self.scale + o.scale, amp: self.amp + o.amp, fine: self.fine + o.fine, lean: self.lean + o.lean }
    }
}

impl std::ops::Mul<f64> for Rock {
    type Output = Rock;
    fn mul(self, k: f64) -> Rock {
        Rock { scale: self.scale * k, amp: self.amp * k, fine: self.fine * k, lean: self.lean * k }
    }
}

/// What beach samples carry, so a rocky run's character fades into its neighbours.
const CALM: Rock = Rock { scale: 2.0, amp: 0.5, fine: 0.5, lean: 0.1 };
/// The widest headlands and coves, in bands.
const MAX_SCALE: f64 = 6.0;
/// The fine jag's widest step, in bands.
const FINE: f64 = 1.2;

const SMOOTH: u64 = 1;
const RUNS: u64 = 2;
const RIPPLE: u64 = 3;
const SWELL: u64 = 4;
const ROCK: u64 = 5;
const INLETS: u64 = 6;
const WALLS: u64 = 7;
const FINE_KEY: u64 = 8;

/// The beach bay's deepest point, in bands (reached on beaches of six bands or more).
const BAY: f64 = 0.5;
/// How far seaward of the sketch an inlet's entrance starts, in bands: past the farthest coast.
const ENTRANCE_REACH: f64 = 1.3;
/// Seeded inlets' least spacing along their ring, in bands.
const INLET_APART: f64 = 6.0;

pub(crate) fn at<T: Copy + Default>(v: &[T], j: isize) -> T {
    let n = v.len() as isize;
    if n == 0 {
        return T::default();
    }
    v.get(j.rem_euclid(n) as usize).copied().unwrap_or_default()
}

/// A closed polyline resampled at `count` evenly spaced points, starting at its first point.
pub(crate) fn resample(ring: &[P], count: usize) -> Vec<P> {
    let n = ring.len();
    let edge = |i: usize| (at(ring, i as isize), at(ring, i as isize + 1));
    let length = |(a, b): (P, P)| ((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt();
    let perimeter: f64 = (0..n).map(|i| length(edge(i))).sum();
    let step = perimeter / count as f64;
    let (mut out, mut i, mut walked) = (Vec::with_capacity(count), 0usize, 0.0);
    for j in 0..count {
        let target = j as f64 * step;
        while i + 1 < n && walked + length(edge(i)) < target {
            walked += length(edge(i));
            i += 1;
        }
        let (a, b) = edge(i);
        let l = length((a, b));
        let t = if l > 0.0 { ((target - walked) / l).clamp(0.0, 1.0) } else { 0.0 };
        out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    out
}

/// A circular box filter of half width `h`, `passes` times.
pub(crate) fn smooth<T: Copy + Default + std::ops::Add<Output = T> + std::ops::Mul<f64, Output = T>>(v: &[T], h: usize, passes: u32) -> Vec<T> {
    let mut cur = v.to_vec();
    if h == 0 || v.len() < 2 * h + 1 {
        return cur;
    }
    let w = 1.0 / (2 * h + 1) as f64;
    for _ in 0..passes {
        cur = (0..cur.len() as isize).map(|j| (-(h as isize)..=h as isize).fold(T::default(), |acc, k| acc + at(&cur, j + k) * w)).collect();
    }
    cur
}

#[derive(Clone, Copy, Default)]
pub(crate) struct V(pub(crate) f64, pub(crate) f64);

impl std::ops::Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1)
    }
}

impl std::ops::Mul<f64> for V {
    type Output = V;
    fn mul(self, k: f64) -> V {
        V(self.0 * k, self.1 * k)
    }
}

fn samples(per_band: f64, band: f64, len: f64) -> usize {
    (to_grid(len * band / per_band).unwrap_or(1)).max(1) as usize
}

/// The perimeter of a closed polyline.
pub(crate) fn perimeter(ring: &[P]) -> f64 {
    (0..ring.len() as isize)
        .map(|i| {
            let (a, b) = (at(ring, i), at(ring, i + 1));
            ((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt()
        })
        .sum()
}

/// How many samples a ring of `perimeter` gets at `spacing`.
pub(crate) fn sample_count(perimeter: f64, spacing: f64) -> usize {
    (to_grid((perimeter / spacing).ceil()).unwrap_or(16).max(16)) as usize
}

/// `x` eased towards `limit` (both non-negative) instead of meeting it: unchanged up to seven
/// tenths of the limit, then bending smoothly (with the same slope where it starts) so it never
/// reaches it.
pub(crate) fn ease(x: f64, limit: f64) -> f64 {
    let knee = 0.7 * limit;
    let (m, sign) = (x.abs(), if x < 0.0 { -1.0 } else { 1.0 });
    if m <= knee || limit <= knee {
        return x;
    }
    let room = limit - knee;
    let y = (m - knee) / room;
    sign * (knee + room * y / (1.0 + y * y).sqrt())
}

/// `3t² − 2t³`, from 0 at 0 to 1 at 1, flat at both ends.
pub(crate) fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Work {
    fn new(ring: &[P], spacing: f64, band: f64, rockiness: f64, seed: u64) -> Work {
        let count = sample_count(perimeter(ring), spacing);
        let step = perimeter(ring) / count as f64;
        let s = resample(ring, count);
        let h = |bands: f64| (to_grid(bands * band / step).unwrap_or(0).max(0) as usize).min(count / 8);
        let b: Vec<P> = smooth(&s.iter().map(|&(x, y)| V(x, y)).collect::<Vec<_>>(), h(1.0), 3).into_iter().map(|V(x, y)| (x, y)).collect();
        // The seaward normal: canonical outer rings turn clockwise as `x` right and `y` up see
        // them, holes the other way, so the sea is on the same side of every ring.
        let n: Vec<P> = (0..count as isize)
            .map(|j| {
                let (p, q) = (at(&b, j - 1), at(&b, j + 1));
                let (tx, ty) = (q.0 - p.0, q.1 - p.1);
                let l = (tx * tx + ty * ty).sqrt();
                if l > 0.0 { (-ty / l, tx / l) } else { (0.0, 0.0) }
            })
            .collect();

        // Runs, from a seeded start so the ring's first point is not special.
        let mut stream = Stream::new(derive(seed, RUNS));
        let offset = (stream.unit() * count as f64) as usize % count;
        let reach = h(1.0).max(1) as isize;
        let convex = |j: usize| {
            let j = j as isize;
            let (p, c, q, nn) = (at(&b, j - reach), at(&b, j), at(&b, j + reach), at(&n, j));
            let mid = ((p.0 + q.0) / 2.0 - c.0, (p.1 + q.1) / 2.0 - c.1);
            nn.0 * mid.0 + nn.1 * mid.1 < 0.0
        };
        let mut runs: Vec<(usize, usize, Shore)> = Vec::new();
        let mut pos = 0usize;
        while pos < count {
            let j = (offset + pos) % count;
            let lean = if convex(j) { 1.0 } else { -1.0 };
            let chance = (rockiness + 0.5 * lean * rockiness.min(1.0 - rockiness)).clamp(0.0, 1.0);
            let shore = if stream.unit() < chance { Shore::Rocky } else { Shore::Beach };
            let bands = match shore {
                Shore::Beach => stream.range(4.0, 10.0),
                Shore::Rocky => stream.range(2.0, 7.0),
            };
            let len = samples(step, band, bands).max(2).min(count - pos);
            match runs.last_mut() {
                Some(last) if last.2 == shore => last.1 += len,
                _ => runs.push((j, len, shore)),
            }
            pos += len;
        }
        if runs.len() > 1
            && let (Some(&first), Some(last)) = (runs.first(), runs.last())
            && first.2 == last.2
        {
            runs.remove(0);
            if let Some(last) = runs.last_mut() {
                last.1 += first.1;
            }
        }
        // Each rocky run's character: mostly small scales, now and then a wide one.
        let mut character = Stream::new(derive(seed, ROCK));
        let mut rocky = vec![0.0; count];
        let mut rock = vec![CALM; count];
        for &(start, len, shore) in &runs {
            if shore == Shore::Rocky {
                let u = character.unit();
                let r = Rock {
                    scale: 1.5 + (MAX_SCALE - 1.5) * u * u,
                    amp: character.range(0.3, 0.9),
                    fine: character.range(0.3, 0.75),
                    lean: character.range(-0.25, 0.35),
                };
                for k in 0..len {
                    let j = (start + k) % count;
                    if let (Some(x), Some(c)) = (rocky.get_mut(j), rock.get_mut(j)) {
                        *x = 1.0;
                        *c = r;
                    }
                }
            }
        }
        let rocky = smooth(&rocky, h(0.25), 2);
        let rock = smooth(&rock, h(0.5), 2);
        Work { s, b, n, step, runs, rocky, rock }
    }

    fn len(&self) -> usize {
        self.s.len()
    }

    /// The coast: each sample moved from the sketch, within its band.
    fn coast(&self, band: f64, octaves: u32, seed: u64) -> Vec<P> {
        let count = self.len();
        let perimeter = self.step * count as f64;
        let period = |bands: f64| to_grid(perimeter / (bands * band)).unwrap_or(1).max(1);
        let lattice = |j: usize, period: i64| j as f64 * period as f64 / count as f64;
        let (ripple_p, swell_p, fine_p) = (period(4.0), period(14.0), period(FINE));
        // The headlands' noise's phase advances at each sample's own scale, then is stretched a little
        // so a whole number of its widest steps goes round the ring.
        let pace: Vec<f64> = self.rock.iter().map(|r| self.step / (band * r.scale.max(0.5))).collect();
        let turns: f64 = pace.iter().sum();
        let rock_p = to_grid(turns).unwrap_or(1).max(1);
        let stretch = rock_p as f64 / turns.max(f64::MIN_POSITIVE);
        let mut phase = Vec::with_capacity(count);
        let mut t = 0.0;
        for &p in &pace {
            phase.push(t * stretch);
            t += p;
        }
        let mut bay = vec![0.0; count];
        for &(start, len, shore) in &self.runs {
            if shore == Shore::Beach {
                let depth = band * BAY * (len as f64 * self.step / (6.0 * band)).min(1.0);
                for k in 0..len {
                    let u = (k as f64 + 0.5) / len as f64;
                    if let Some(d) = bay.get_mut((start + k) % count) {
                        *d = -depth * canon_sin_cos(u / 2.0).0;
                    }
                }
            }
        }
        let beach = Shore::Beach.band_share();
        (0..count)
            .map(|j| {
                let r = self.rocky.get(j).copied().unwrap_or(0.0);
                let c = self.rock.get(j).copied().unwrap_or(CALM);
                let calm = bay.get(j).copied().unwrap_or(0.0) + band * 0.05 * fbm1(derive(seed, RIPPLE), lattice(j, ripple_p), ripple_p, 2, 0.5);
                let head = fbm1(derive(seed, ROCK), phase.get(j).copied().unwrap_or(0.0), rock_p, 2, 0.4);
                let fine = fbm1(derive(seed, FINE_KEY), lattice(j, fine_p), fine_p, octaves, 0.62);
                let jag = band * (c.lean + 1.4 * c.amp * head + c.fine * fine);
                let swell = band * 0.12 * fbm1(derive(seed, SWELL), lattice(j, swell_p), swell_p, 1, 0.5);
                let (s, b, n) = (at(&self.s, j as isize), at(&self.b, j as isize), at(&self.n, j as isize));
                let limit = 0.95 * band * (beach + (1.0 - beach) * r);
                let dj = ease((1.0 - r) * calm + r * jag + swell, limit);
                let mut o = (b.0 - s.0 + n.0 * dj, b.1 - s.1 + n.1 * dj);
                let l = (o.0 * o.0 + o.1 * o.1).sqrt();
                if l > limit && l > 0.0 {
                    o = (o.0 * limit / l, o.1 * limit / l);
                }
                (s.0 + o.0, s.1 + o.1)
            })
            .collect()
    }

    /// Moves the coast around sample `c` inland along its normals by `depth` times a bowl of the
    /// distance along the coast: on each side its own `reach` (where the bowl has run out) and its
    /// own mix `flat` of a round and a flat-bottomed bowl. The bowl is flat at both ends, so the
    /// dent meets the coast on either side smoothly. No sample is moved past `most` inland of
    /// its point on the sketch.
    fn dent(&self, coast: &mut [P], c: usize, reach: [f64; 2], flat: [f64; 2], depth: f64, most: f64) {
        let count = self.len();
        for (side, (&reach, &flat)) in reach.iter().zip(&flat).enumerate() {
            let span = (to_grid((reach / self.step).ceil()).unwrap_or(1).max(1) as usize).min(count.saturating_sub(1) / 2);
            for k in usize::from(side == 1)..span {
                let x = k as f64 * self.step / reach;
                let (x2, x4) = (x * x, x * x * x * x);
                let bowl = (1.0 - flat) * (1.0 - x2) * (1.0 - x2) + flat * (1.0 - x4) * (1.0 - x4);
                let j = if side == 0 { c as isize + k as isize } else { c as isize - k as isize };
                let (n, s) = (at(&self.n, j), at(&self.s, j));
                if let Some(p) = coast.get_mut(j.rem_euclid(count as isize) as usize) {
                    let inland = -((p.0 - s.0) * n.0 + (p.1 - s.1) * n.1);
                    let by = (depth * bowl).min(most - inland).max(0.0);
                    *p = (p.0 - n.0 * by, p.1 - n.1 * by);
                }
            }
        }
    }

    /// The water an inlet at sample `c` takes away from land whose coast is `coast`, and its head.
    /// Its frame: the inland normal `u` and the coast's direction `v` at the sketch's point there;
    /// its entrance opens where the coast crosses its centre line, so a coast that lies inland
    /// of the sketch there does not hide the entrance. A river's inlet is most often an estuary,
    /// a seeded one an open bay.
    fn inlet(&self, c: usize, coast: &mut [P], band: f64, spacing: f64, river: bool, stream: &mut Stream) -> (Option<Vec<P>>, P) {
        let (o, nn) = (at(&self.s, c as isize), at(&self.n, c as isize));
        let here = at(coast, c as isize);
        let entry = -((here.0 - o.0) * nn.0 + (here.1 - o.1) * nn.1);
        let rocky = self.rocky.get(c).copied().unwrap_or(0.0);
        let (u_dir, v_dir) = ((-nn.0, -nn.1), (-nn.1, nn.0));
        let point = |u: f64, v: f64| (o.0 + u_dir.0 * u + v_dir.0 * v, o.1 + u_dir.1 * u + v_dir.1 * v);

        // Its kind: an open bay (a smooth concave curve whose mouth is wider than it is deep), an
        // estuary (a long funnel widening to the sea), or now and then a cove (a narrow entrance
        // to a round basin).
        let (bay_share, estuary_share) = if river { (0.2, 0.7) } else { (0.8, 0.05) };
        let kind = stream.unit();
        let kind_rest = kind - bay_share;
        // Where its head may lie, from the sketch: a river's is past the band.
        let (least, most) = (if river { 1.2 } else { 0.6 } * band, 2.8 * band);
        let sea = (entry - band).min(-ENTRANCE_REACH * band);
        let pieces = |len: f64| (to_grid((len / spacing).ceil()).unwrap_or(2).max(2)) as usize;
        let wobble = band * (0.04 + 0.14 * rocky);
        let wall_seed = stream.next_u64();

        if kind < bay_share {
            // An open bay is a dent in the coast itself, so its shores meet the coast's own run
            // smoothly and carry its roughness: each sample moves inland along its normal by the
            // bay's depth times a bowl of its distance along the coast. Each side has its own
            // reach and its own mix of a round and a flat-bottomed bowl, so one side can be longer
            // or straighter; the mouth is wider than the bay is deep.
            let w = band * (1.4 + 2.6 * stream.unit() * stream.unit());
            let mut reach = [w * stream.range(0.65, 1.35), w * stream.range(0.65, 1.35)];
            let flat = [stream.unit(), stream.unit()];
            let depth = reach[0].min(reach[1]) * stream.range(0.35, 0.9);
            let head = (entry + depth).max(entry + 0.5 * band).max(if river { least } else { 0.0 }).min(most);
            let depth = (head - entry).max(0.0);
            for r in &mut reach {
                *r = r.max(1.2 * depth);
            }
            self.dent(coast, c, reach, flat, depth, most);
            return (None, at(coast, c as isize));
        }
        // An estuary or a cove is cut. Each side's wall, from the sea to the head, as (distance
        // inland `u`, half width); both sides have the same count of points, so the shape closes
        // at the head on the centre line.
        let (lines, head, width, bend, sides): ([Vec<P>; 2], f64, f64, f64, [f64; 2]) = if kind_rest < estuary_share {
            // A funnel from its half mouth to a narrow rounded head, widening toward the sea
            // steadily or ever faster (by its own mix of powers 1 and 1.5 on each side), along a
            // curving centre line.
            // Its mouth opens through a shallow dent in the coast, so its banks run out into the
            // coast smoothly.
            let w = band * stream.range(0.5, 0.95);
            let flare = band * stream.range(0.15, 0.4);
            self.dent(coast, c, [w * stream.range(1.8, 2.8), w * stream.range(1.8, 2.8)], [stream.unit(), stream.unit()], flare, most);
            let entry = entry + flare;
            let tip = band * stream.range(0.1, 0.22);
            let length = band * stream.range(1.8, 2.6);
            let head = (entry + length).max(entry + 0.8 * band).max(least).min(most - tip);
            let length = head - entry;
            let curve = [stream.range(0.3, 1.0), stream.range(0.3, 1.0)];
            let sides = [stream.range(0.75, 1.25), stream.range(0.75, 1.25)];
            let bend = band * stream.range(-0.5, 0.5);
            let cap = 2.0 * w + 0.5 * band;
            let (n_sea, n_len, n_tip) = (pieces(entry - sea), pieces(length), 3usize);
            let line = |curve: f64| {
                let half = |s: f64| {
                    let t = 1.0 - s;
                    let g = if t <= 1.0 { (1.0 - curve) * t + curve * t * t.sqrt() } else { 1.0 + (1.0 + 0.5 * curve) * (t - 1.0) };
                    (tip + (w - tip) * g).min(cap)
                };
                let mut line = Vec::with_capacity(n_sea + n_len + n_tip + 1);
                for k in 0..n_sea {
                    let u = sea + (entry - sea) * k as f64 / n_sea as f64;
                    line.push((u, half((u - entry) / length)));
                }
                for k in 0..n_len {
                    let s = k as f64 / n_len as f64;
                    line.push((entry + length * s, half(s)));
                }
                for k in 0..=n_tip {
                    let (sin, cos) = canon_sin_cos(0.25 * k as f64 / n_tip as f64);
                    line.push((head + tip * sin, tip * cos));
                }
                line
            };
            ([line(curve[0]), line(curve[1])], head + tip, w, bend, sides)
        } else {
            // A narrow entrance, a short neck and a round basin.
            let basin = band * stream.range(0.6, 1.2);
            let entrance = band * stream.range(0.25, 0.4);
            let depth = (band * stream.range(1.2, 2.0)).max(entry + 0.8 * band).max(least).min(most);
            let neck = entry + stream.range(0.3, 0.5) * (depth - entry);
            let flare = entrance * stream.range(1.3, 1.8) + 0.3 * band;
            let sides = [stream.range(0.8, 1.2), stream.range(0.8, 1.2)];
            let bend = band * stream.range(-0.3, 0.3);
            let (n_sea, n_neck, n_cap) = (pieces(entry - sea), pieces(neck - entry), pieces(1.6 * (depth - neck + basin)));
            let mut line = Vec::with_capacity(n_sea + n_neck + n_cap + 1);
            for k in 0..n_sea {
                let t = k as f64 / n_sea as f64;
                line.push((sea + (entry - sea) * t, flare + (entrance - flare) * smoothstep(t)));
            }
            for k in 0..n_neck {
                let t = k as f64 / n_neck as f64;
                line.push((entry + (neck - entry) * t, entrance + (basin - entrance) * smoothstep(t)));
            }
            for k in 0..=n_cap {
                let (sin, cos) = canon_sin_cos(0.25 * k as f64 / n_cap as f64);
                line.push((neck + (depth - neck) * sin, basin * cos));
            }
            ([line.clone(), line], depth, basin, bend, sides)
        };

        let centre = |u: f64| {
            let t = ((u - entry) / (head - entry).max(f64::MIN_POSITIVE)).max(0.0);
            bend * t * t
        };
        let shore = |side: usize, k: usize, u: f64, half: f64| {
            let fade = (half / width.max(f64::MIN_POSITIVE)).min(1.0);
            let wob = wobble * fade * fbm1(derive(wall_seed, side as u64), k as f64 * spacing / (0.6 * band), 1 << 20, 4, 0.55);
            (half * sides.get(side).copied().unwrap_or(1.0) + wob).max(0.0) * if side == 0 { 1.0 } else { -1.0 } + centre(u)
        };
        let [left, right] = &lines;
        let last = left.len().saturating_sub(1);
        let mut shape: Vec<P> = left.iter().enumerate().map(|(k, &(u, half))| point(u, if k == last { centre(u) } else { shore(0, k, u, half) })).collect();
        shape.extend(right.iter().enumerate().take(last).rev().map(|(k, &(u, half))| point(u, shore(1, k, u, half))));
        (Some(shape), point(head, centre(head)))
    }
}

pub(crate) fn snap(p: P) -> GridPoint {
    GridPoint::new(to_grid(p.0).unwrap_or(0), to_grid(p.1).unwrap_or(0))
}

/// The most points one inlet's shape has at `detail`.
fn inlet_points(detail: u32) -> f64 {
    // Each side of a cut (an estuary or a cove; an open bay is a dent and adds none) runs from the
    // sea end (at most `ENTRANCE_REACH` bands out, or a band past a coast up to a band out) to the
    // head: at most 2.3 + 3.8 + 1.6 · (3.8 + 2.4) bands (a cove's, the longest), the coast lying
    // within a band of the sketch, at `2 + 2·detail` points a band, and a few more for rounding up.
    2.0 * ((2.3 + 3.8 + 1.6 * 6.2) * f64::from(2 + 2 * detail) + 4.0)
}

/// The most vertices [`along_coast`] walks from one sample to the next.
const WALK: usize = 64;

/// Whether the land's coast runs from vertex `a` to vertex `b` along the straight line between
/// them: along one ring, either way, through no vertex more than a quantum and a half off that
/// line. Vertices the booleans put on an edge keep it whole; a cut between `a` and `b` breaks it.
fn along_coast(rings: &[&[GridPoint]], at_vertex: &BTreeMap<GridPoint, Vec<(usize, usize)>>, a: GridPoint, b: GridPoint) -> bool {
    let (dx, dy) = (i128::from(b.x - a.x), i128::from(b.y - a.y));
    let len2 = dx * dx + dy * dy;
    // Off the line: |cross| / len > 1.5, so 4 · cross² > 9 · len². Along it: strictly between.
    let on_line = |p: GridPoint| {
        let (px, py) = (i128::from(p.x - a.x), i128::from(p.y - a.y));
        let cross = dx * py - dy * px;
        let dot = dx * px + dy * py;
        4 * cross * cross <= 9 * len2 && dot > 0 && dot < len2
    };
    at_vertex.get(&a).into_iter().flatten().any(|&(r, i)| {
        let Some(ring) = rings.get(r) else { return false };
        let n = ring.len();
        [1, n.saturating_sub(1)].into_iter().any(|step| {
            let mut k = i;
            for _ in 0..n.min(WALK) {
                k = (k + step) % n;
                match ring.get(k) {
                    Some(&p) if p == b => return true,
                    Some(&p) if on_line(p) => {}
                    _ => return false,
                }
            }
            false
        })
    })
}

/// Land from `sketch`, a closed polyline in grid points (recipe [`OUTLINE_RECIPE`]). Refused
/// before any work if the sketch has fewer than 3 or more than [`MAX_SKETCH_POINTS`] points, a
/// point or mouth is outside `limits`, a parameter is out of bounds, or the coast would have more
/// than [`MAX_VERTICES`] points; then if the sketch encloses nothing or resolves into more than
/// [`MAX_RINGS`] rings, a mouth is too far from it, no land is left, or the land would have more
/// than [`MAX_VERTICES`] points or [`MAX_RINGS`] rings.
pub fn outline_to_land(sketch: &[GridPoint], params: &OutlineParams, seed: Seed, limits: &Limits) -> Result<Coast, WorldgenError> {
    if !(3..=MAX_SKETCH_POINTS).contains(&sketch.len()) {
        return Err(WorldgenError::SketchPoints { count: sketch.len(), min: 3, max: MAX_SKETCH_POINTS });
    }
    if sketch.iter().any(|p| p.check(limits).is_err()) {
        return Err(WorldgenError::OutsideLimits { param: "sketch" });
    }
    params.check(limits)?;
    let band = params.band.0 * QUANTA_PER_MU as f64;
    let spacing = band / f64::from(2 + 2 * params.detail);
    let length = perimeter(&sketch.iter().map(|p| (p.x as f64, p.y as f64)).collect::<Vec<P>>());
    // The inlets' shapes, then the sketch's length at the spacing (the resolved region's rings
    // are no longer than the sketch; their count is checked once it is resolved).
    let inlets_bound = (params.mouths.len() as f64 + f64::from(params.inlets)) * inlet_points(params.detail);
    if length / spacing + inlets_bound > MAX_VERTICES as f64 {
        return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
    }
    let region = MultiPolygon::from_loops(&[sketch], limits, &BooleanBudget::default())?;
    if region.is_empty() {
        return Err(WorldgenError::SketchEmpty);
    }
    // A sketch that crosses itself can resolve into many rings, each resampled to at least 16
    // points: both are bounded before the work.
    if region.rings().count() > MAX_RINGS {
        return Err(WorldgenError::TooManyRings { cap: MAX_RINGS });
    }
    let resampled: usize =
        region.rings().map(|r| sample_count(perimeter(&r.points().iter().map(|p| (p.x as f64, p.y as f64)).collect::<Vec<P>>()), spacing)).sum();
    if resampled as f64 + inlets_bound > MAX_VERTICES as f64 {
        return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
    }

    let octaves = {
        // The fine jag down to about two samples.
        let mut k = 1u32;
        while k < 12 && FINE * band / f64::from(1u32 << k) >= 2.0 * spacing {
            k += 1;
        }
        k
    };
    let works: Vec<Work> = region
        .rings()
        .enumerate()
        .map(|(i, r)| {
            let ring: Vec<P> = r.points().iter().map(|p| (p.x as f64, p.y as f64)).collect();
            Work::new(&ring, spacing, band, params.rockiness, derive(seed.0, (i as u64) << 8 | SMOOTH))
        })
        .collect();

    // Inlets: at each mouth given, then at seeded beach bays, apart along their ring.
    let apart = INLET_APART * band;
    let mut placed: Vec<(usize, usize, Option<usize>)> = Vec::new();
    let fits = |placed: &[(usize, usize, Option<usize>)], works: &[Work], ring: usize, j: usize| {
        placed.iter().all(|&(r, c, _)| {
            r != ring || {
                let w = works.get(r).map_or(1, Work::len);
                let d = j.abs_diff(c).min(w - j.abs_diff(c));
                d as f64 * works.get(r).map_or(1.0, |w| w.step) >= apart
            }
        })
    };
    for (index, m) in params.mouths.iter().enumerate() {
        let (mx, my) = (m.x as f64, m.y as f64);
        let nearest = works
            .iter()
            .enumerate()
            .flat_map(|(r, w)| w.s.iter().enumerate().map(move |(j, s)| ((s.0 - mx) * (s.0 - mx) + (s.1 - my) * (s.1 - my), r, j)))
            .min_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        match nearest {
            Some((d2, r, j)) if d2.sqrt() <= MOUTH_REACH * band => placed.push((r, j, Some(index))),
            _ => return Err(WorldgenError::MouthOffCoast { index }),
        }
    }
    let mut stream = Stream::new(derive(seed.0, INLETS));
    let mut bays: Vec<(usize, usize)> = works
        .iter()
        .enumerate()
        .flat_map(|(r, w)| {
            w.runs
                .iter()
                .filter(move |&&(_, len, shore)| shore == Shore::Beach && len as f64 * w.step >= 3.0 * band)
                .map(move |&(start, len, _)| (r, (start + len / 2) % w.len()))
        })
        .collect();
    for i in (1..bays.len()).rev() {
        bays.swap(i, (stream.next_u64() % (i as u64 + 1)) as usize);
    }
    let total: usize = works.iter().map(Work::len).sum();
    let mut seeded = 0u32;
    let mut extra = (0..64).map(|_| {
        let mut k = (stream.next_u64() % total.max(1) as u64) as usize;
        let mut r = 0;
        while let Some(w) = works.get(r)
            && k >= w.len()
        {
            k -= w.len();
            r += 1;
        }
        (r, k)
    });
    let mut candidates = bays.into_iter();
    while seeded < params.inlets {
        let Some((r, j)) = candidates.next().or_else(|| extra.next()) else { break };
        if fits(&placed, &works, r, j) {
            placed.push((r, j, None));
            seeded += 1;
        }
    }
    drop(extra);

    // The coasts and the land, less the inlets.
    let mut walls = Stream::new(derive(seed.0, WALLS));
    let mut coasts: Vec<Vec<P>> = works.iter().enumerate().map(|(i, w)| w.coast(band, octaves, derive(seed.0, (i as u64) << 8 | SMOOTH))).collect();
    let mut cuts: Vec<Vec<GridPoint>> = Vec::with_capacity(placed.len());
    let mut heads: Vec<(GridPoint, GridPoint, Option<usize>)> = Vec::with_capacity(placed.len());
    for &(r, c, river) in &placed {
        if let (Some(w), Some(coast)) = (works.get(r), coasts.get_mut(r)) {
            let (shape, head) = w.inlet(c, coast, band, spacing, river.is_some(), &mut walls);
            if let Some(shape) = shape {
                cuts.push(shape.into_iter().map(snap).collect());
            }
            heads.push((snap(at(&w.s, c as isize)), snap(head), river));
        }
    }
    let loops: Vec<Vec<GridPoint>> = coasts.iter().map(|c| c.iter().copied().map(snap).collect()).collect();
    let mut land = MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default())?;
    if !cuts.is_empty() {
        let water = MultiPolygon::from_loops(&cuts, limits, &BooleanBudget::default())?;
        land = boolean(&land, &water, BoolOp::Difference, limits, &BooleanBudget::default())?;
    }
    let speck = 0.5 * band * band;
    let area = |twice: i128| twice as f64 / 2.0;
    let land = MultiPolygon::new(
        land.polygons()
            .iter()
            .filter(|p| area(p.outer().twice_area()) >= speck)
            .map(|p| Polygon::new(p.outer().clone(), p.holes().iter().filter(|h| -area(h.twice_area()) >= speck).cloned())),
    );
    if land.is_empty() {
        return Err(WorldgenError::SketchEmpty);
    }
    if land.rings().count() > MAX_RINGS {
        return Err(WorldgenError::TooManyRings { cap: MAX_RINGS });
    }
    let rings: Vec<&[GridPoint]> = land.rings().map(|r| r.points()).collect();
    if rings.iter().map(|r| r.len()).sum::<usize>() > MAX_VERTICES {
        return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
    }
    let mut at_vertex: BTreeMap<GridPoint, Vec<(usize, usize)>> = BTreeMap::new();
    for (r, ring) in rings.iter().enumerate() {
        for (i, &p) in ring.iter().enumerate() {
            at_vertex.entry(p).or_default().push((r, i));
        }
    }

    // What each run and inlet became: only what is on the land's coast is reported. A run's
    // stretch goes on from one sample to the next only where the land's coast runs straight between
    // them (perhaps through vertices the booleans put on that line); where it does not, as where a
    // cut passes between two samples that both survive, the stretch is split.
    let mut runs = Vec::new();
    for (w, coast) in works.iter().zip(&coasts) {
        let count = w.len();
        for &(start, len, shore) in &w.runs {
            let mut stretch: Vec<GridPoint> = Vec::new();
            for k in 0..=len {
                let j = (start + k) % count;
                let r = w.rocky.get(j).copied().unwrap_or(0.0);
                let p = snap(at(coast, j as isize));
                let inside = k < len && at_vertex.contains_key(&p) && if shore == Shore::Rocky { r >= 0.98 } else { r <= 0.02 };
                let joined = inside && stretch.last().is_some_and(|&q| q == p || along_coast(&rings, &at_vertex, q, p));
                if joined && stretch.last() == Some(&p) {
                    continue;
                }
                if !joined && !stretch.is_empty() {
                    if stretch.len() >= 4 {
                        runs.push(CoastRun { shore, coast: std::mem::take(&mut stretch) });
                    }
                    stretch.clear();
                }
                if inside {
                    stretch.push(p);
                }
            }
        }
    }
    // Mouths given first, in their order (`placed` is in that order), then the seeded inlets.
    let mut inlets = Vec::with_capacity(heads.len());
    let mut lost_mouths = Vec::new();
    for (mouth, head, river) in heads {
        if at_vertex.contains_key(&head) {
            inlets.push(Inlet { mouth, head, river });
        } else if let Some(index) = river {
            lost_mouths.push(index);
        }
    }
    Ok(Coast { land, runs, inlets, lost_mouths })
}
