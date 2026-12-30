//! Stains (recipe 2; D239, N-W-26): tide stains and cup rings, ported from the R3.3a spike
//! (`plan/spikes/vector-paper`, our own code) and made canonical.
//!
//! - A **tide stain** is a noisy blob: a faint body, darker towards its rim, and a tide line that is
//!   sharp outside and fades inwards: four bands of growing width inside the rim, each fainter,
//!   with two fainter inner rings where the water stood for a while.
//! - A **cup ring** is a ring of varying width with gaps, sometimes only part of a ring, sometimes
//!   a second ring beside the first, with a faint halo outside and a faint wash inside.
//!
//! Each stain is a candidate drawn from the stains' own stream, in a fixed order, with a rank;
//! a stain is drawn when its rank is below the `stains` share (the spike's rank discipline). So
//! raising the share only adds stains, each where it was: none moves or changes. The shapes are
//! grouped by how strongly they are inked, one region per group, drawn in the [`Mark`] order.
//!
//! **Canonical**: only `+ − × ÷ √`, `floor`, `base::canon`'s sine and cosine and this crate's
//! noise.

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_geom::{BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Colour;

use crate::noise::{Stream, derive, fbm1};

/// A group's loops, joined by non-zero winding.
type Loops = Vec<Vec<GridPoint>>;

const STAINS: u64 = 20;
const STAIN_SHAPE: u64 = 21;
const RINGS: u64 = 22;

/// The stains' ink: a warm amber (brown at low opacity reads olive on cream).
pub const STAIN_INK: [u8; 3] = [150, 84, 18];

/// Tide stain candidates, and cup ring candidates.
pub const TIDE_CANDIDATES: u32 = 7;
pub const RING_CANDIDATES: u32 = 4;

/// How far a tide stain's rim wanders from its circle, as a share of its radius: this crate's
/// noise spans about twice the spike's, so half the spike's 0.6.
const RIM_WOBBLE: f64 = 0.3;

/// Points around a tide stain's rim and a cup ring's.
const TIDE_POINTS: u32 = 220;
const RING_POINTS: u32 = 200;

/// A translucent region of the stains, in its colour, drawn over the sheet in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub region: MultiPolygon,
    pub colour: Colour,
}

/// A point at `(x, y)` quanta from the page's origin, held inside the page (`w` × `h`): what lies
/// past it is past the sheet, which is inside the page, so it is never drawn, and a stain never
/// reaches past the map's limits where the page does not.
pub(crate) struct At {
    pub(crate) origin: GridPoint,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

impl At {
    pub(crate) fn point(&self, x: f64, y: f64) -> Result<GridPoint, GeomError> {
        match (to_grid(x.clamp(0.0, self.w)), to_grid(y.clamp(0.0, self.h))) {
            (Some(x), Some(y)) => Ok(GridPoint::new(self.origin.x.saturating_add(x), self.origin.y.saturating_add(y))),
            _ => Err(GeomError::NotOnGrid),
        }
    }
}

/// A closed curve around `(cx, cy)` by its radius at each of `n` even turns.
pub(crate) fn around(at: &At, cx: f64, cy: f64, n: u32, radius: impl Fn(u32) -> f64) -> Result<Vec<GridPoint>, GeomError> {
    (0..n)
        .map(|i| {
            let (s, c) = canon_sin_cos(f64::from(i) / f64::from(n));
            let r = radius(i);
            at.point(cx + c * r, cy + s * r)
        })
        .collect()
}

/// The groups' opacities at full stains, before `0.5 + 0.5 × stains` scales them: the tide lines'
/// four bands, the inner rings, the body and its two rims, the cup rings' wash, halo and ring.
const TIDE_BANDS: [f64; 4] = [0.12, 0.06, 0.035, 0.025];
const TIDE_INNER: f64 = 0.04;
const BODY: [f64; 3] = [0.012, 0.014, 0.016];
const RING_WASH: f64 = 0.025;
const RING_HALO: f64 = 0.05;
const RING_INK: f64 = 0.2;

/// The most points the stains are built from (every candidate drawn, each cup ring doubled), for a
/// caller's budget: a tide stain's 17 loops of [`TIDE_POINTS`] and a cup ring's 5 loops of
/// [`RING_POINTS`] for each of its two rings.
pub const MAX_STAIN_POINTS: u64 = TIDE_CANDIDATES as u64 * 17 * TIDE_POINTS as u64 + RING_CANDIDATES as u64 * 2 * 5 * RING_POINTS as u64;

/// The stains of a sheet on `page` at `share` (0 to 1) of stains, seeded by `seed`: none at 0.
/// Crate-private: [`crate::sheet`] checks the share and the page against the limits first.
pub(crate) fn stains(share: f64, page: GridRect, seed: u64, limits: &Limits) -> Result<Vec<Mark>, GeomError> {
    if share <= 0.0 {
        return Ok(Vec::new());
    }
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    // The spike's unit: a thousandth of the sheet's shorter side.
    let u = w.min(h) / 1000.0;
    let at = At { origin: page.min(), w, h };
    let strength = 0.5 + 0.5 * share;
    let shape = derive(seed, STAIN_SHAPE);
    let mut draw = Stream::new(derive(seed, STAINS));
    // One list of loops per group, in drawing order.
    let mut body: [Loops; 3] = Default::default();
    let mut tide: [Loops; 4] = Default::default();
    let mut inner: Loops = Vec::new();
    for k in 0..TIDE_CANDIDATES {
        // Every candidate draws the same values, drawn or not, so the others keep their places.
        let (rank, fx, fy) = (draw.unit(), draw.range(0.05, 0.95), draw.range(0.05, 0.95));
        // From 45 u to 230 u, most of them small (the square of a uniform draw).
        let small = draw.unit();
        let rad = (45.0 + 185.0 * small * small) * u;
        if rank >= share {
            continue;
        }
        let (cx, cy) = (fx * w, fy * h);
        let rim_seed = derive(shape, u64::from(k));
        // The rim: the radius varied by noise around the turn, at least 15 % of it.
        let rim = |i: u32| {
            let t = f64::from(i) / f64::from(TIDE_POINTS) * 8.0;
            (rad * (1.0 + RIM_WOBBLE * fbm1(rim_seed, t, 8, 3))).max(rad * 0.15)
        };
        let outer = around(&at, cx, cy, TIDE_POINTS, rim)?;
        // The body: the whole blob, and two rims, so it darkens towards its edge.
        if let Some(whole) = body.first_mut() {
            whole.push(outer.clone());
        }
        for (j, from) in [(1usize, 0.65), (2, 0.9)] {
            let ring = around(&at, cx, cy, TIDE_POINTS, |i| rim(i) * from)?;
            if let Some(group) = body.get_mut(j) {
                band(group, &outer, ring);
            }
        }
        // The tide line: inward bands of growing width, each varied along the rim.
        for (j, width) in [1.0, 2.6, 6.0, 13.0].into_iter().enumerate() {
            let vary = derive(rim_seed, 100 + j as u64);
            let inward = around(&at, cx, cy, TIDE_POINTS, |i| {
                let t = f64::from(i) / f64::from(TIDE_POINTS) * 12.0;
                let wv = width * (0.7 + 0.6 * fbm1(vary, t, 12, 2).abs());
                (rim(i) - wv * u).max(0.0)
            })?;
            if let Some(group) = tide.get_mut(j) {
                band(group, &outer, inward);
            }
        }
        // Two fainter rings inside, where the water stood a while.
        for (j, scale) in [(0u64, 0.78), (1, 0.55)] {
            let ring_seed = derive(rim_seed, 200 + j);
            let r = |i: u32| {
                let t = f64::from(i) / f64::from(TIDE_POINTS) * 8.0;
                (rad * scale * (1.0 + RIM_WOBBLE * fbm1(ring_seed, t, 8, 3))).max(rad * scale * 0.15)
            };
            let o = around(&at, cx, cy, TIDE_POINTS, r)?;
            let i2 = around(&at, cx, cy, TIDE_POINTS, |i| (r(i) - 0.9 * u).max(0.0))?;
            band(&mut inner, &o, i2);
        }
    }
    let mut rings = Stream::new(derive(seed, RINGS));
    let (mut wash, mut halo, mut ink): (Loops, Loops, Loops) = Default::default();
    for k in 0..RING_CANDIDATES {
        let (rank, fx, fy, rad) = (rings.unit(), rings.range(0.1, 0.9), rings.range(0.1, 0.9), rings.range(32.0, 62.0) * u);
        let (partial, gap_at, double, beside) = (rings.unit(), rings.unit(), rings.unit(), rings.unit());
        if rank >= share * 0.85 {
            continue;
        }
        let (cx, cy) = (fx * w, fy * h);
        let mut centres = vec![(cx, cy)];
        if double < 0.4 {
            let (s, c) = canon_sin_cos(beside);
            centres.push((cx + c * rad * 0.4, cy + s * rad * 0.4));
        }
        for (ci, (x, y)) in centres.into_iter().enumerate() {
            let ring_seed = derive(derive(seed, RINGS), u64::from(k) * 8 + ci as u64);
            let r = |i: u32| rad * (1.0 + 0.03 * fbm1(ring_seed, f64::from(i) / f64::from(RING_POINTS) * 4.0, 4, 3));
            let outer = around(&at, x, y, RING_POINTS, r)?;
            let width_seed = derive(ring_seed, 1);
            let inward = around(&at, x, y, RING_POINTS, |i| {
                let turn = f64::from(i) / f64::from(RING_POINTS);
                let mut wv = (0.45 + 1.4 * fbm1(width_seed, turn * 6.0, 6, 3)).clamp(0.0, 1.6);
                if partial < 0.5 {
                    // Only part of a ring: it fades out away from where it was set down hardest.
                    let (_, c) = canon_sin_cos(turn - gap_at);
                    wv *= (c + 0.2).clamp(0.0, 0.5) * 2.0;
                }
                (r(i) - wv * 3.6 * u).max(0.0)
            })?;
            let outside = around(&at, x, y, RING_POINTS, |i| r(i) + 2.5 * u)?;
            band(&mut ink, &outer, inward);
            wash.push(outer.clone());
            band(&mut halo, &outside, outer);
        }
    }
    let groups: Vec<(f64, Loops)> = body
        .into_iter()
        .zip(BODY)
        .map(|(loops, a)| (a, loops))
        .chain(tide.into_iter().zip(TIDE_BANDS).map(|(loops, a)| (a, loops)))
        .chain([(TIDE_INNER, inner), (RING_WASH, wash), (RING_HALO, halo), (RING_INK, ink)])
        .collect();
    let budget = BooleanBudget::default();
    let mut marks = Vec::new();
    for (alpha, loops) in groups {
        if loops.is_empty() {
            continue;
        }
        let region = MultiPolygon::from_loops(&loops, limits, &budget)?;
        if region.is_empty() {
            continue;
        }
        let [r, g, b] = STAIN_INK;
        let a = (alpha * strength * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
        marks.push(Mark { region, colour: Colour([r, g, b, a]) });
    }
    Ok(marks)
}

/// The ring between `outer` and `inner`, added to `group` as two loops: `outer`, and `inner`
/// reversed, so non-zero winding leaves the ring, and overlapping rings join.
fn band(group: &mut Loops, outer: &[GridPoint], mut inner: Vec<GridPoint>) {
    inner.reverse();
    group.push(outer.to_vec());
    group.push(inner);
}
