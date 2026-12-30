//! Integration tests of `fantasymapcraft-geom` (one binary, AGENTS.md rule 30).

mod bez;
mod boolean;
mod canonical;
mod carry;
mod cells;
mod flatten;
mod grow;
mod hostile;
mod locality;
mod outline;
mod pairing;
mod refit;
mod restricted;
mod strips;
mod vectorcraft_cases;

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};

/// A small deterministic generator for sweeps (SplitMix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..hi`.
    pub fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next_u64() % (hi - lo) as u64) as i64
    }
}

pub fn pt(x: i64, y: i64) -> GridPoint {
    GridPoint::new(x, y)
}

pub fn ring(points: &[(i64, i64)]) -> Ring {
    Ring::new(points.iter().map(|&(x, y)| pt(x, y)), &Limits::default()).unwrap()
}

pub fn rect(x: i64, y: i64, w: i64, h: i64) -> MultiPolygon {
    MultiPolygon::new([Polygon::new(ring(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]), [])])
}

pub fn region(rings: &[Ring]) -> MultiPolygon {
    MultiPolygon::from_loops(rings, &Limits::default(), &Default::default()).unwrap()
}

/// A random star-shaped ring around `(cx, cy)`: vertices in a fixed table of directions (so no
/// platform maths) at random radii; it never crosses itself.
pub fn star(rng: &mut Rng, cx: i64, cy: i64, r: i64) -> Ring {
    const DIRS: [(i64, i64); 12] =
        [(1000, 0), (866, 500), (500, 866), (0, 1000), (-500, 866), (-866, 500), (-1000, 0), (-866, -500), (-500, -866), (0, -1000), (500, -866), (866, -500)];
    let points: Vec<GridPoint> = DIRS
        .iter()
        .map(|&(dx, dy)| {
            let k = rng.int(r / 4, r);
            pt(cx + dx * k / 1000, cy + dy * k / 1000)
        })
        .collect();
    Ring::new(points, &Limits::default()).unwrap()
}

/// A random rectilinear region, a union of axis-aligned rectangles: every crossing of two such
/// regions lies on the grid, so area identities hold exactly.
pub fn blocky(rng: &mut Rng, span: i64) -> MultiPolygon {
    let rings: Vec<Ring> = (0..rng.int(1, 4))
        .map(|_| {
            let (x, y) = (rng.int(0, span), rng.int(0, span));
            let (w, h) = (rng.int(1, span / 2), rng.int(1, span / 2));
            ring(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])
        })
        .collect();
    region(&rings)
}
