//! Integration tests of `fantasymapcraft-paper` (one binary, AGENTS.md rule 30).

mod burn;
mod containment;
mod fibre;
mod fold;
mod fox;
mod grain;
mod hostile;
mod mottle;
mod roll;
mod sheet;
mod stain;
mod tone;

use std::sync::atomic::{AtomicUsize, Ordering};

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, ObjectId, Parallel, QUANTA_PER_MU, Seed, blake3};
use fantasymapcraft_doc::{PackItemRef, PaperParams, PaperSheet, RefId};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};
use fantasymapcraft_paper::Sheet;

/// Jobs in index order on this thread.
pub struct InOrder;

impl Parallel for InOrder {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(job);
    }
}

/// Jobs in reverse order on this thread.
pub struct Reversed;

impl Parallel for Reversed {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).rev().for_each(job);
    }
}

/// Worker threads taking the next index from a shared counter: the order changes run to run.
pub struct Threads(pub usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..self.0 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        job(i);
                    }
                });
            }
        });
    }
}

/// A sheet of version 1 with these parameters and seed.
/// The recipe [`paper`] makes: the last before the mottle (recipe 7), which follows the age, so
/// a test of one mark sees only that mark's; the mottle's tests (`mottle.rs`) take the newest.
pub const BEFORE_MOTTLE: u32 = fantasymapcraft_paper::MOTTLE_FROM - 1;

pub fn paper(params: PaperParams, seed: u64) -> PaperSheet {
    PaperSheet {
        id: ObjectId::from_raw(1).unwrap(),
        preset: PackItemRef { pack: RefId::new("test").unwrap(), id: RefId::new("sheet").unwrap() },
        recipe_version: BEFORE_MOTTLE,
        params,
        seed: Seed(seed),
        surface: None,
    }
}

/// A page `w` × `h` map units with its top left corner at (`x`, `y`) map units.
pub fn page(x: i64, y: i64, w: i64, h: i64) -> GridRect {
    let q = QUANTA_PER_MU;
    GridRect::new(GridPoint::new(x * q, y * q), GridPoint::new((x + w) * q, (y + h) * q))
}

/// The sheet of `paper` on `page`, on one thread.
pub fn make(paper: &PaperSheet, page: GridRect) -> Sheet {
    fantasymapcraft_paper::sheet(paper, page, &Limits::default(), &InOrder).unwrap()
}

/// Half the region's twice-area: its area in square quanta.
pub fn area(region: &MultiPolygon) -> f64 {
    region.twice_area() as f64 / 2.0
}

/// The area of `a` that is not in `b`.
pub fn outside(a: &MultiPolygon, b: &MultiPolygon) -> f64 {
    area(&boolean(a, b, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap())
}

/// A field's `bands`, in drawing order: each is stronger than the one before it, and no two cover
/// the same paper, so every point is inked by the field once (D247).
pub fn deepen(bands: &[&fantasymapcraft_paper::stain::Mark], name: &str) {
    for (k, band) in bands.iter().enumerate() {
        for before in &bands[..k] {
            assert!(band.colour.0[3] > before.colour.0[3], "{name}: each band is stronger than the one outside it");
            let shared = area(&band.region) - outside(&band.region, &before.region);
            assert!(shared < 0.01 * area(&band.region), "{name}: no two bands cover the same paper: {shared}");
        }
    }
}

/// How far outside the old outline grid rounding alone can put a new one, in quanta. Each vertex
/// is its exact point rounded to the nearest quantum, at most √½ away, and the exact new outline
/// lies inside the exact old one (each sample moves further along its own ray, and between two
/// neighbouring rays, which never cross within the margin, the new chord lies beyond the old):
/// so the new outline lies within √½ + √½ = √2 of the old one, under 2.
pub const ROUNDING: f64 = 2.0;

/// How finely [`assert_inside`] draws its tolerance band: in sixteenths of a quantum.
const BAND_SCALE: i64 = 16;

/// The convex hull of `points`, anticlockwise (monotone chain).
fn hull(mut points: Vec<GridPoint>) -> Vec<GridPoint> {
    points.sort_by_key(|p| (p.x, p.y));
    points.dedup();
    let cross = |o: GridPoint, a: GridPoint, b: GridPoint| i128::from(a.x - o.x) * i128::from(b.y - o.y) - i128::from(a.y - o.y) * i128::from(b.x - o.x);
    let mut chain: Vec<GridPoint> = Vec::new();
    for pass in [points.clone(), points.into_iter().rev().collect()] {
        let floor = chain.len();
        for p in pass {
            while chain.len() >= floor + 2 && cross(chain[chain.len() - 2], chain[chain.len() - 1], p) <= 0 {
                chain.pop();
            }
            chain.push(p);
        }
        chain.pop();
    }
    chain
}

/// `inner` lies inside `outer` within `tolerance` quanta: every point of it, edges and interior
/// alike, is in `outer` or within `tolerance` of `outer`'s edge.
///
/// What `inner` has outside `outer` must lie in a band round `outer`'s edges, drawn conservatively
/// on a grid [`BAND_SCALE`] times finer: each edge's piece of the band is the hull of a 16-gon of
/// radius `tolerance` less one fine quantum round each end, its corners rounded by at most √½ of a
/// fine quantum, so the band lies within `tolerance` of the edge and covers at least
/// `0.98 · tolerance − 2` fine quanta of it (29.7 of 32 for [`ROUNDING`], more than the √2 · 16 =
/// 22.6 that rounding needs). Only the edges near what `inner` gains are banded.
pub fn assert_inside(inner: &MultiPolygon, outer: &MultiPolygon, tolerance: f64, name: &str) {
    let limits = Limits::default();
    let gained = boolean(inner, outer, BoolOp::Difference, &limits, &BooleanBudget::default()).unwrap();
    if gained.is_empty() {
        return;
    }
    let radius = tolerance * BAND_SCALE as f64 - 1.0;
    assert!(radius > 0.0, "a tolerance of at least a sixteenth of a quantum");
    let fan: Vec<(i64, i64)> = (0..16)
        .map(|k| {
            let (sin, cos) = canon_sin_cos(f64::from(k) / 16.0);
            ((radius * cos).round() as i64, (radius * sin).round() as i64)
        })
        .collect();
    let fine = |p: GridPoint| GridPoint::new(p.x * BAND_SCALE, p.y * BAND_SCALE);
    // The edges of `outer` whose bounds come within the tolerance of a piece of the gain.
    let reach = tolerance.ceil() as i64 + 1;
    let near: Vec<(GridPoint, GridPoint)> =
        gained.polygons().iter().map(|p| p.outer().bounds()).fold(Vec::new(), |mut near, b| {
            let (lo, hi) = (b.min(), b.max());
            for ring in outer.rings() {
                near.extend(ring.edges().filter(|(a, c)| {
                    a.x.min(c.x) <= hi.x + reach && a.x.max(c.x) >= lo.x - reach && a.y.min(c.y) <= hi.y + reach && a.y.max(c.y) >= lo.y - reach
                }));
            }
            near
        });
    let band: Vec<Vec<GridPoint>> = near
        .iter()
        .map(|&(a, b)| hull([fine(a), fine(b)].iter().flat_map(|c| fan.iter().map(move |&(dx, dy)| GridPoint::new(c.x + dx, c.y + dy))).collect()))
        .collect();
    let roomy = BooleanBudget { max_vertices: usize::MAX, max_segment_pairs: usize::MAX, ..BooleanBudget::default() };
    let band = MultiPolygon::from_loops(&band, &limits, &roomy).unwrap();
    let gained: Vec<Vec<GridPoint>> = gained.rings().map(|r| r.points().iter().map(|&p| fine(p)).collect()).collect();
    let gained = MultiPolygon::from_loops(&gained, &limits, &roomy).unwrap();
    let beyond = boolean(&gained, &band, BoolOp::Difference, &limits, &roomy).unwrap();
    if let Some(b) = beyond.bounds() {
        let at = GridPoint::new(b.min().x / BAND_SCALE, b.min().y / BAND_SCALE);
        panic!(
            "{name}: the new outline lies further than {tolerance} quanta outside the old outline near {at:?}, {} square quanta of it",
            area(&beyond) / (BAND_SCALE * BAND_SCALE) as f64
        );
    }
}

/// Every edge of the sheet's outline, whole and not only its ends, lies inside `page` and within
/// the sheet's margin of its edge: both ends are within the margin of one side. The band along
/// one side is convex, so the whole edge between them is too.
pub fn assert_edges_within_margin(sheet: &Sheet, page: GridRect, name: &str) {
    let (a, b) = (page.min(), page.max());
    let m = sheet.margin.0;
    // How far `p` is from each side, inward.
    let from = |p: GridPoint| [p.y - a.y, b.x - p.x, b.y - p.y, p.x - a.x];
    for ring in sheet.outline.rings() {
        for (p, q) in ring.edges() {
            let (fp, fq) = (from(p), from(q));
            assert!(fp.iter().chain(&fq).all(|&d| d >= 0), "{name}: the edge {p:?} to {q:?} leaves the page");
            assert!((0..4).any(|k| fp[k] <= m && fq[k] <= m), "{name}: the edge {p:?} to {q:?} cuts across the page, further in than the margin {m}");
        }
    }
}

/// BLAKE3 of every ring's points and the colour, hex.
pub fn digest(sheet: &Sheet) -> String {
    let mut bytes = Vec::new();
    for polygon in sheet.outline.polygons() {
        bytes.extend_from_slice(b"P");
        for ring in polygon.rings() {
            bytes.extend_from_slice(b"R");
            for p in ring.points() {
                bytes.extend_from_slice(&p.x.to_le_bytes());
                bytes.extend_from_slice(&p.y.to_le_bytes());
            }
        }
    }
    bytes.extend_from_slice(&sheet.colour.0);
    blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}
