//! Foxing (recipe 3; D239, N-W-26): small rust-brown spots, ported from the R3.3a spike
//! (`plan/spikes/vector-paper`, our own code) and made canonical.
//!
//! - A **cluster** is a few to a couple of dozen spots scattered about a centre, most clusters
//!   near one of the sheet's edges, where damp gets in. Each spot is a faint halo, a body and,
//!   in the larger ones, a darker core.
//! - **Specks** are single small spots anywhere on the sheet.
//!
//! As with the stains, each cluster and speck is a candidate drawn from its own stream in a fixed
//! order with a rank, drawn when its rank is below the `foxing` share: raising the share only
//! adds spots, each where it was. The spike's log-uniform and Gaussian draws become a power of a
//! uniform draw and a sum of four, so only `+ − × ÷ √` are used.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::Colour;

use crate::noise::{Stream, derive, fbm1};
use crate::stain::{At, Mark, around};

/// A group's loops, joined by non-zero winding.
type Loops = Vec<Vec<GridPoint>>;

const CLUSTERS: u64 = 23;
const SPOT_SHAPE: u64 = 24;
const SPECKS: u64 = 25;

/// The spots' ink, and their cores' darker one.
pub const FOX_INK: [u8; 3] = [142, 82, 36];
pub const FOX_CORE: [u8; 3] = [105, 56, 24];

/// Cluster candidates, the most spots in one, and speck candidates.
pub const CLUSTER_CANDIDATES: u32 = 36;
pub const MAX_CLUSTER_SPOTS: u32 = 25;
pub const SPECK_CANDIDATES: u32 = 160;

/// Points around one spot.
const SPOT_POINTS: u32 = 12;

/// The most points foxing is built from (every candidate drawn, every spot with a core), for a
/// caller's budget.
pub const MAX_FOX_POINTS: u64 = (CLUSTER_CANDIDATES as u64 * MAX_CLUSTER_SPOTS as u64 * 3 + SPECK_CANDIDATES as u64) * SPOT_POINTS as u64;

/// The groups' opacities at full foxing, before `0.5 + 0.5 × foxing` scales them: halo, body, core.
const HALO: f64 = 0.045;
const BODY: f64 = 0.26;
const CORE: f64 = 0.3;

/// `lo` to `hi`, most draws near `lo`: `t` (0 to 1) raised to `power` (the spike drew these
/// log-uniformly).
fn towards_low(lo: f64, hi: f64, t: f64, power: u32) -> f64 {
    let mut p = 1.0;
    for _ in 0..power {
        p *= t;
    }
    lo + (hi - lo) * p
}

/// A draw of mean 0 and spread 1: the sum of four uniform draws, centred and scaled.
fn spread(s: &mut Stream) -> f64 {
    let sum = s.unit() + s.unit() + s.unit() + s.unit();
    (sum - 2.0) * 3.0f64.sqrt()
}

/// The foxing of a sheet on `page` at `share` (0 to 1), seeded by `seed`: none at 0.
/// Crate-private: [`crate::sheet`] checks the share and the page against the limits first.
pub(crate) fn foxing(share: f64, page: GridRect, seed: u64, limits: &Limits) -> Result<Vec<Mark>, GeomError> {
    if share <= 0.0 {
        return Ok(Vec::new());
    }
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    let u = w.min(h) / 1000.0;
    let at = At { origin: page.min(), w, h };
    let shape = derive(seed, SPOT_SHAPE);
    let spot = |key: u64, x: f64, y: f64, rad: f64| -> Result<Vec<GridPoint>, GeomError> {
        let s = derive(shape, key);
        around(&at, x, y, SPOT_POINTS, |i| {
            let t = f64::from(i) / f64::from(SPOT_POINTS) * 7.0;
            (rad * (1.0 + 0.35 * fbm1(s, t, 7, 2))).max(rad * 0.3)
        })
    };
    let (mut halo, mut body, mut core): (Loops, Loops, Loops) = Default::default();
    let mut draw = Stream::new(derive(seed, CLUSTERS));
    for k in 0..CLUSTER_CANDIDATES {
        // Every candidate draws the same values, drawn or not, so the others keep their places.
        let (rank, near, side, along) = (draw.unit(), draw.unit() < 0.6, draw.unit(), draw.unit());
        let dist = towards_low(5.0, 160.0, draw.unit(), 3) * u;
        let (fx, fy) = (draw.unit(), draw.unit());
        let (cx, cy) = if near {
            match (side * 4.0).floor() as u32 {
                0 => (along * w, dist),
                1 => (w - dist, along * h),
                2 => (along * w, h - dist),
                _ => (dist, along * h),
            }
        } else {
            (fx * w, fy * h)
        };
        let count = draw.range(3.0, f64::from(MAX_CLUSTER_SPOTS) + 1.0).floor().min(f64::from(MAX_CLUSTER_SPOTS)) as u32;
        let (scatter, scale) = (draw.range(8.0, 45.0) * u, draw.range(0.6, 1.4));
        let spots: Vec<(f64, f64, f64)> = (0..count)
            .map(|_| {
                let (dx, dy) = (spread(&mut draw), spread(&mut draw));
                (cx + dx * scatter, cy + dy * scatter, towards_low(0.35, 3.2, draw.unit(), 2) * u * scale)
            })
            .collect();
        if rank >= share {
            continue;
        }
        for (j, (x, y, rad)) in spots.into_iter().enumerate() {
            let key = u64::from(k) * 64 + j as u64;
            halo.push(spot(key, x, y, rad * 2.3)?);
            body.push(spot(key, x, y, rad)?);
            if rad > 1.4 * u {
                core.push(spot(key, x, y, rad * 0.45)?);
            }
        }
    }
    let mut specks = Stream::new(derive(seed, SPECKS));
    for k in 0..SPECK_CANDIDATES {
        let (rank, fx, fy, t) = (specks.unit(), specks.unit(), specks.unit(), specks.unit());
        if rank < share {
            body.push(spot(1 << 20 | u64::from(k), fx * w, fy * h, towards_low(0.3, 1.2, t, 2) * u)?);
        }
    }
    let strength = 0.5 + 0.5 * share;
    let budget = BooleanBudget::default();
    let mut marks = Vec::new();
    for (alpha, ink, loops) in [(HALO, FOX_INK, halo), (BODY, FOX_INK, body), (CORE, FOX_CORE, core)] {
        if loops.is_empty() {
            continue;
        }
        let region = MultiPolygon::from_loops(&loops, limits, &budget)?;
        if region.is_empty() {
            continue;
        }
        let [r, g, b] = ink;
        let a = (alpha * strength * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
        marks.push(Mark { region, colour: Colour([r, g, b, a]) });
    }
    Ok(marks)
}
