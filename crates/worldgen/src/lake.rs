//! A lake's ragged bank (`land.outline` with `lake` and a `rockiness`): a sketched outline and a
//! seed become water with a shore of rounded bays and points of many sizes, within a band of the
//! sketch.
//!
//! A coast ([`crate::outline`]) moves in and out along its normal, run by run, which on a small
//! closed shape reads as a cog. A bank is **carried** instead: the sketch is smoothed, which rounds
//! its corners, and each sample is moved by a vector of noise read where it lies on the map. A broad
//! one, a few bands across, bends the sides and shifts the corners; a finer one crinkles them, more
//! in some stretches than in others, so notches differ in size and lean, and none is a spike drawn
//! along a ray. The move from the sketch eases off towards the band and never passes it.
//!
//! `rockiness` is how much: the broad bends grow to their full size by one half, and the share of
//! the bank that is crinkled grows with it all the way.

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::QUANTA_PER_MU;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon, Polygon};

use crate::error::WorldgenError;
use crate::noise::{derive, fbm2};
use crate::outline::{MAX_SKETCH_POINTS, OutlineParams, P, V, at, ease, perimeter, resample, sample_count, smooth, smoothstep, snap};
use crate::{MAX_RINGS, MAX_VERTICES};

/// How wide the broad bends and the crinkles are at most, and what says where it is crinkled, in bands.
const BROAD: f64 = 4.0;
const CRINKLE: f64 = 2.0;
const WHERE: f64 = 5.0;
/// How far the broad bends and the crinkles carry the bank, in bands.
const BEND: f64 = 1.7;
const CRIMP: f64 = 1.8;

const BEND_KEY: u64 = 21;
const CRIMP_KEY: u64 = 23;
const WHERE_KEY: u64 = 25;

/// The water `sketch` makes with a bank as ragged as `params` says (its band, rockiness and detail; it has no inlets
/// and no mouths). Refused as [`crate::outline_to_land`] refuses a sketch, before any work.
pub fn ragged_lake(sketch: &[GridPoint], params: &OutlineParams, seed: Seed, limits: &Limits) -> Result<MultiPolygon, WorldgenError> {
    if !(3..=MAX_SKETCH_POINTS).contains(&sketch.len()) {
        return Err(WorldgenError::SketchPoints { count: sketch.len(), min: 3, max: MAX_SKETCH_POINTS });
    }
    if sketch.iter().any(|p| p.check(limits).is_err()) {
        return Err(WorldgenError::OutsideLimits { param: "sketch" });
    }
    params.check(limits)?;
    let band = params.band.0 * QUANTA_PER_MU as f64;
    let spacing = band / f64::from(2 + 2 * params.detail);
    let floats = |ring: &[GridPoint]| ring.iter().map(|p| (p.x as f64, p.y as f64)).collect::<Vec<P>>();
    if perimeter(&floats(sketch)) / spacing > MAX_VERTICES as f64 {
        return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
    }
    let region = MultiPolygon::from_loops(&[sketch], limits, &BooleanBudget::default())?;
    if region.rings().count() > MAX_RINGS {
        return Err(WorldgenError::TooManyRings { cap: MAX_RINGS });
    }
    let rings: Vec<Vec<P>> = region.rings().map(|r| floats(r.points())).collect();
    if rings.iter().map(|r| sample_count(perimeter(r), spacing)).sum::<usize>() > MAX_VERTICES {
        return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
    }
    let rock = params.rockiness;
    let noise = |key: u64, (x, y): P, wide: f64, octaves: u32| fbm2(derive(seed.0, key), x / (wide * band), y / (wide * band), 0, octaves, octaves, 0.55);
    let loops: Vec<Vec<GridPoint>> = rings
        .iter()
        .map(|ring| {
            let count = sample_count(perimeter(ring), spacing);
            let s = resample(ring, count);
            let half = to_grid(1.3 * band * count as f64 / perimeter(ring)).unwrap_or(0).clamp(0, (count / 8) as i64) as usize;
            let b = smooth(&s.iter().map(|&(x, y)| V(x, y)).collect::<Vec<_>>(), half, 3);
            (0..count as isize)
                .map(|j| {
                    let (s, V(x, y)) = (at(&s, j), at(&b, j));
                    let bend = band * BEND * rock.sqrt();
                    let crinkled = smoothstep(0.5 + 1.6 * noise(WHERE_KEY, (x, y), WHERE, 1) + 1.6 * (rock - 0.55));
                    let crimp = band * CRIMP * rock * (0.25 + 0.75 * crinkled);
                    let by = |axis: u64| bend * noise(BEND_KEY + axis, (x, y), BROAD, 2) + crimp * noise(CRIMP_KEY + axis, (x, y), CRINKLE, 4);
                    let o = (x - s.0 + by(0), y - s.1 + by(1));
                    let far = (o.0 * o.0 + o.1 * o.1).sqrt();
                    let k = if far > 0.0 { ease(far, 0.98 * band) / far } else { 1.0 };
                    let p = snap((s.0 + o.0 * k, s.1 + o.1 * k));
                    let most = limits.max_extent_quanta();
                    GridPoint::new(p.x.clamp(-most, most), p.y.clamp(-most, most))
                })
                .collect()
        })
        .collect();
    let water = MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default())?;
    // Specks a fold of the bank left, of water or of land.
    let speck = |twice: i128| (twice.unsigned_abs() as f64) < band * band;
    let water = MultiPolygon::new(water.polygons().iter().filter(|p| !speck(p.outer().twice_area())).map(|p| {
        let holes = p.holes().iter().filter(|h| !speck(h.twice_area())).cloned();
        Polygon::new(p.outer().clone(), holes)
    }));
    if water.is_empty() {
        return Err(WorldgenError::SketchEmpty);
    }
    if water.rings().count() > MAX_RINGS {
        return Err(WorldgenError::TooManyRings { cap: MAX_RINGS });
    }
    if water.rings().map(|r| r.points().len()).sum::<usize>() > MAX_VERTICES {
        return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
    }
    Ok(water)
}
