//! Behaviour tests; every area, mask and spine here is generated for these tests.
mod fill;
mod hostile;
mod rederive;
mod spray;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, Mu, Parallel, Seed};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{FillArea, MixItem, RefId, SymbolChoice};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};
use fantasymapcraft_scatter::{Mask, RECIPE_VERSION, ScatterBudget, Scattered, fill};

pub const Q: i64 = 1024;

/// A small deterministic stream for test inputs (SplitMix64).
pub struct Stream(u64);

impl Stream {
    pub fn new(seed: u64) -> Self {
        Stream(seed)
    }
    pub fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number in `[lo, hi)`.
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.word() >> 11) as f64 / (1u64 << 53) as f64)
    }
}

pub fn grid(p: [f64; 2]) -> GridPoint {
    GridPoint::new((p[0] * Q as f64) as i64, (p[1] * Q as f64) as i64)
}

/// A star-shaped blob round `centre` (map units): `n` vertices at radii from `r` to `r · (1 + wobble)`.
pub fn blob(stream: &mut Stream, centre: [f64; 2], r: f64, wobble: f64, n: usize) -> MultiPolygon {
    let pts = (0..n).map(|i| {
        let (sin, cos) = canon_sin_cos(i as f64 / n as f64);
        let rr = r * (1.0 + stream.range(0.0, wobble));
        grid([centre[0] + rr * cos, centre[1] + rr * sin])
    });
    region(pts)
}

pub fn region(points: impl IntoIterator<Item = GridPoint>) -> MultiPolygon {
    let pts: Vec<GridPoint> = points.into_iter().collect();
    MultiPolygon::from_loops(&[pts], &Limits::default(), &BooleanBudget::default()).unwrap()
}

pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> MultiPolygon {
    region([grid([x0, y0]), grid([x1, y0]), grid([x1, y1]), grid([x0, y1])])
}

pub fn slot(name: &str, seed: u64) -> SymbolChoice {
    SymbolChoice::Slot { slot: RefId::new(name).unwrap(), variant_seed: Seed(seed) }
}

pub fn mix(weights: &[u32]) -> Vec<MixItem> {
    weights.iter().enumerate().map(|(i, &w)| MixItem { symbol: slot(&format!("tree.{i}"), i as u64), weight: w, style: Default::default() }).collect()
}

/// A fill area: `shape`, spacing in map units, density and seed; sizes ½ to 1, any rotation.
pub fn area(shape: MultiPolygon, spacing: f64, density: f64, seed: u64) -> FillArea {
    FillArea {
        shape,
        mix: mix(&[1, 1]),
        spacing_mu: spacing,
        density,
        size: [SCALE_ONE / 2, SCALE_ONE],
        rotation: [0, u16::MAX],
        flip: true,
        edge_falloff: 0.0,
        keep_on_land: false,
        seed: Seed(seed),
        recipe_version: RECIPE_VERSION,
        sources: Vec::new(),
        adapts: false,
        hidden: false,
        roads: None,
        water: None,
        bank_mu: None,
        off_places: false,
        settled: None,
    }
}

/// The fill with no mask, one footprint of `fp` map units per mix item, default budget, one thread.
pub fn make(area: &FillArea, fp: f64) -> Scattered {
    fill(area, &vec![Mu(fp); area.mix.len()], &Mask::default(), &Limits::default(), &ScatterBudget::default(), &Threads(1)).unwrap()
}

/// Whether `p` lies inside `region` (non-zero winding), in `f64`: independent of the crate's test.
pub fn inside(region: &MultiPolygon, p: GridPoint) -> bool {
    let (px, py) = (p.x as f64, p.y as f64);
    let mut w = 0i64;
    for ring in region.rings() {
        let pts = ring.points();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let side = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
            if ay <= py {
                if by > py && side > 0.0 {
                    w += 1;
                }
            } else if by <= py && side < 0.0 {
                w -= 1;
            }
        }
    }
    w != 0
}

/// The distance in quanta from `p` to the boundary of `region`.
pub fn to_boundary(region: &MultiPolygon, p: GridPoint) -> f64 {
    let (px, py) = (p.x as f64, p.y as f64);
    let mut best = f64::INFINITY;
    for ring in region.rings() {
        let pts = ring.points();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (ax, ay) = (a.x as f64, a.y as f64);
            let (dx, dy) = (b.x as f64 - ax, b.y as f64 - ay);
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 { (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let (qx, qy) = (ax + dx * t - px, ay + dy * t - py);
            best = best.min((qx * qx + qy * qy).sqrt());
        }
    }
    best
}

/// The distance in quanta from `p` to `region` (0 inside it).
pub fn to_region(region: &MultiPolygon, p: GridPoint) -> f64 {
    if inside(region, p) { 0.0 } else { to_boundary(region, p) }
}

/// The least distance between two of `points`, in quanta (infinite with fewer than two).
pub fn closest_pair(points: &[GridPoint]) -> f64 {
    let mut sorted = points.to_vec();
    sorted.sort_by_key(|p| p.x);
    let mut best = f64::INFINITY;
    for i in 0..sorted.len() {
        for j in i + 1..sorted.len() {
            let dx = (sorted[j].x - sorted[i].x) as f64;
            if dx >= best {
                break;
            }
            let dy = (sorted[j].y - sorted[i].y) as f64;
            best = best.min((dx * dx + dy * dy).sqrt());
        }
    }
    best
}

/// `n` threads taking indices in turn, from the back.
pub struct Threads(pub usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let workers = self.0.max(1);
        std::thread::scope(|s| {
            for w in 0..workers {
                s.spawn(move || {
                    let mut i = w;
                    while i < n {
                        job(n - 1 - i);
                        i += workers;
                    }
                });
            }
        });
    }
}
