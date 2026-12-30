//! §5's workload (plan P1b §5 protocol), shared by `m0` (this binary's E12 tests and
//! `examples/undo_memory.rs`) and `examples/p1b_budgets.rs`: the comb coast of `geom`'s locality
//! test (teeth of jagged edges, a vertex every 8 map units, one spine), the generator behind #75's
//! 14.4k case, at any size, as a world session's land; and land strokes of radius 24 map units
//! (`land-rough`, 40 px across at 1.2 map units per pixel), 200 to 600 map units long, across a
//! tooth's edge, from a seeded generator.

use fantasymapcraft_base::{Limits, MapId, Mu, ObjectId, Seed};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::{Session, apply_entry};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};

/// Quanta per map unit.
pub const MU: i64 = 1024;
/// The comb's teeth: 4096 map units long, a vertex every 8; one tooth every 256 map units, 128
/// thick (geom's locality test).
pub const PITCH: i64 = 256;
const STEPS: i64 = 512;
const STEP: i64 = 8;
/// Map units per screen pixel of every stroke: `land-rough` is 40 px across, so its radius is
/// 24 map units (§5).
pub const LAND_SCALE: f64 = 1.2;
/// A small seeded generator (SplitMix64), so every run draws the same strokes.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..hi` (`hi > lo`).
    pub fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn jitter(tooth: i64, i: i64, salt: u64, amplitude: i64) -> i64 {
    Rng::new((tooth as u64) << 40 ^ (i as u64) << 8 ^ salt).int(-amplitude, amplitude + 1)
}

/// The number of teeth of a comb of about `vertices` vertices (at least 1).
pub fn teeth(vertices: usize) -> i64 {
    (vertices as i64 / (2 * STEPS + 2)).max(1)
}

/// The comb's one ring, in quanta: a vertex depends only on its tooth and its place along it, so
/// the first teeth are the same at every size.
fn comb(vertices: usize) -> Vec<GridPoint> {
    let teeth = teeth(vertices);
    let mut points = Vec::new();
    for t in 0..teeth {
        for i in 0..=STEPS {
            points.push(GridPoint::new(i * STEP * MU + jitter(t, i, 1, 2 * MU), t * PITCH * MU + jitter(t, i, 2, 16 * MU)));
        }
        for i in (0..=STEPS).rev() {
            points.push(GridPoint::new(i * STEP * MU + jitter(t, i, 3, 2 * MU), (t * PITCH + PITCH / 2) * MU + jitter(t, i, 4, 16 * MU)));
        }
    }
    points.extend([GridPoint::new(-128 * MU, teeth * PITCH * MU), GridPoint::new(-128 * MU, -64 * MU)]);
    points
}

fn brush(id: &str) -> BrushRef {
    BrushRef { id: BrushId::new(id).unwrap(), version: 1 }
}

/// A world session on the development look and pack whose land is one comb coast of about
/// `vertices` vertices, a polygon fill applied by the stack rule; returns the coast's id.
pub fn world(vertices: usize) -> (Session, ObjectId) {
    world_of(|bk, limits| {
        let body = MultiPolygon::from_loops(&[comb(vertices)], limits, &BooleanBudget::default()).unwrap();
        let fill = Entry::polygon(PolygonEntry { id: bk.ids.allocate().unwrap(), brush: brush("land.fill"), seed: Seed(3), mode: Mode::Add, body, tips: None })
            .unwrap();
        let outline = apply_entry(&Outline::empty(), &fill, None, Mu(0.5), limits).unwrap().outline;
        Painted { base: None, entries: vec![fill], outline }
    })
}

/// A world session on the development look and pack whose land is the stack `land` makes.
pub fn world_of(land: impl FnOnce(&mut Bookkeeping, &Limits) -> Painted) -> (Session, ObjectId) {
    let (map, coast) = map_of(land);
    (session(map), coast)
}

/// A world session on the development look and pack over `map`.
pub fn session(map: Map) -> Session {
    let look = fantasymapcraft_engine::looks::development(MapKind::World).unwrap();
    Session::with_map(map, Some(look)).unwrap().with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()])
}

/// The world map of [`world_of`], whose land is the stack `land` makes, and the land's id.
pub fn map_of(land: impl FnOnce(&mut Bookkeeping, &Limits) -> Painted) -> (Map, ObjectId) {
    let mut bk = Bookkeeping::default();
    let half = 500_000 * MU;
    let meta = MapMeta {
        id: MapId::from_bytes([5; 16]),
        kind: MapKind::World,
        title: "P1b M0".into(),
        extent: GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half)),
        seed: Seed(0x0B0E),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let map = Map::new(meta, &mut bk).unwrap();
    let limits = map.meta().limits;
    let painted = land(&mut bk, &limits);
    let content = ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted });
    map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap()
}

/// Where land strokes fall.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    /// Anywhere on the coast's `teeth` teeth.
    Anywhere { teeth: i64 },
    /// In a window on the first tooth, the same at every coast size (§5's fixed footprint).
    Window,
}

/// A land stroke's path (map units): 200 to 600 long, zigzagging 30 map units either side of a
/// tooth's edge.
pub fn land_path(rng: &mut Rng, place: Place) -> Vec<(f64, f64)> {
    let length = rng.int(200, 601) as f64;
    let (x0, y0) = match place {
        Place::Anywhere { teeth } => {
            let tooth = rng.int(0, teeth);
            let edge = if rng.unit() < 0.5 { 0 } else { PITCH / 2 };
            (rng.int(100, 3400) as f64, (tooth * PITCH + edge) as f64)
        }
        Place::Window => (rng.int(200, 900) as f64, if rng.unit() < 0.5 { 0.0 } else { (PITCH / 2) as f64 }),
    };
    zigzag(rng, length, x0, y0)
}

/// A path `length` map units long from (`x0`, `y0`): 3 to 6 legs zigzagging 30 map units either
/// side of the line `y = y0`.
pub fn zigzag(rng: &mut Rng, length: f64, x0: f64, y0: f64) -> Vec<(f64, f64)> {
    let legs = rng.int(3, 7);
    let leg = length / legs as f64;
    let mut path = vec![(x0, y0 - 30.0)];
    for k in 1..=legs {
        let side = if k % 2 == 0 { -30.0 } else { 30.0 };
        path.push((x0 + leg * k as f64, y0 + side + rng.int(-6, 7) as f64));
    }
    path
}
