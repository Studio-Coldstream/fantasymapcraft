//! Seeded towns for the tests and the `edit_timing` example, made here: no pack is read. The house sizes are round
//! figures in the range of a market town's cottages, houses and short rows.

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_city::{BackStyle, HouseKind, Line, Quarter, Row, RowStyle, Side, Step, StepKey, Street, Town, TreeStyle, Yards};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, flatten_cubic};

pub const Q: f64 = 1024.0;

/// A small deterministic stream for inputs (SplitMix64).
pub struct Stream(pub u64);

impl Stream {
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
    pub fn below(&mut self, n: usize) -> usize {
        (self.word() % n as u64) as usize
    }
}

pub fn grid(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * Q) as i64, (y * Q) as i64)
}

pub fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).expect("not zero")
}

pub fn shape(points: &[[f64; 2]]) -> MultiPolygon {
    let ring = Ring::new(points.iter().map(|p| grid(p[0], p[1])), &Limits::default()).expect("a ring");
    MultiPolygon::new([Polygon::new(ring, [])])
}

/// A kind of house `w` along the street and `d` deep, its anchor near its middle.
pub fn kind(id: u32, w: f64, d: f64, weight: u32) -> HouseKind {
    HouseKind { id, footprint: GridRect::new(grid(-w * 0.45, -d * 0.55), grid(w * 0.55, d * 0.45)), weight }
}

/// The sizes of an old town's houses: mostly narrow with the gable to the street, some broad, a few rows.
pub fn kinds() -> Vec<HouseKind> {
    vec![
        kind(1, 0.7, 1.0, 5),
        kind(2, 0.7, 0.6, 2),
        kind(3, 0.9, 1.3, 8),
        kind(4, 1.0, 1.5, 7),
        kind(5, 1.1, 0.9, 5),
        kind(6, 1.4, 1.1, 5),
        kind(7, 1.2, 1.8, 4),
        kind(8, 1.9, 1.2, 2),
        kind(9, 2.6, 1.3, 1),
    ]
}

pub fn style(density: f64, seed: u64) -> RowStyle {
    let yards = Yards { share: 0.3, depth: [Mu(0.55), Mu(1.45)] };
    RowStyle { kinds: kinds(), set_back: Mu(0.1), stagger: Mu(0.12), yards, gap: [Mu(0.02), Mu(0.9)], density, variety: 1.0, seed: Seed(seed) }
}

/// Workshops, barns and sheds for the yards.
pub fn sheds() -> Vec<HouseKind> {
    vec![kind(50, 0.5, 0.6, 2), kind(51, 0.5, 1.1, 4), kind(52, 0.6, 1.7, 5), kind(53, 0.8, 1.6, 3), kind(54, 1.4, 0.9, 2)]
}

/// A quarter over the box from its first two numbers to its last, its rows in the first style.
pub fn quarter(n: u64, [x0, y0, x1, y1]: [f64; 4], full: f64) -> Quarter {
    let area = shape(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
    Quarter { id: id(n), area, style: 0, backs: BackStyle { kinds: sheds(), yard: [Mu(0.1), Mu(0.7)], full }, trees: TreeStyle::default() }
}

/// The curve through `steps`, one polyline per stretch, with the handles `lines` gives a smooth road:
/// along the bisector of the two chords, a sixth of the shorter one.
pub fn smooth(steps: &[Step]) -> Line {
    let p: Vec<[f64; 2]> = steps.iter().map(|s| [s.at.x as f64, s.at.y as f64]).collect();
    let sub = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    let len = |a: [f64; 2]| (a[0] * a[0] + a[1] * a[1]).sqrt();
    let handle = |i: usize| {
        let before = i.checked_sub(1).map(|j| sub(p[i], p[j]));
        let after = p.get(i + 1).map(|&q| sub(q, p[i]));
        match (before, after) {
            (Some(a), Some(b)) => {
                let (la, lb) = (len(a).max(1.0), len(b).max(1.0));
                let k = la.min(lb) / 12.0;
                [(a[0] / la + b[0] / lb) * k, (a[1] / la + b[1] / lb) * k]
            }
            (a, b) => a.or(b).map_or([0.0, 0.0], |v| [v[0] / 6.0, v[1] / 6.0]),
        }
    };
    let at = |q: [f64; 2]| GridPoint::new(q[0] as i64, q[1] as i64);
    Line::Curved(
        (0..steps.len() - 1)
            .map(|i| {
                let (a, b) = (handle(i), handle(i + 1));
                let c = [steps[i].at, at([p[i][0] + a[0], p[i][1] + a[1]]), at([p[i + 1][0] - b[0], p[i + 1][1] - b[1]]), steps[i + 1].at];
                flatten_cubic(c, Mu(0.05), 256, &Limits::default()).expect("a curve")
            })
            .collect(),
    )
}

/// Both sides of every street, in one style.
pub fn both_sides(streets: &[Street], style: usize) -> Vec<Row> {
    streets.iter().flat_map(|s| [Side::Left, Side::Right].map(|side| Row { street: s.id, side, between: None, style })).collect()
}

/// A town of `across` by `down` blocks: streets through shaken crossings about `block` apart, each with
/// steps at its crossings and one shaken step between them; curved or straight; a river corner and a
/// square as obstacles. Ids and step keys are scattered, as a map's are.
pub fn blocks(across: usize, down: usize, block: f64, curved: bool, seed: u64) -> Town {
    let mut s = Stream(seed);
    let cross: Vec<Vec<[f64; 2]>> =
        (0..=down).map(|j| (0..=across).map(|i| [i as f64 * block + s.range(-2.0, 2.0), j as f64 * block + s.range(-2.0, 2.0)]).collect()).collect();
    let mut key = 0u32;
    let mut streets = Vec::new();
    let lines = (0..=down).map(|j| cross[j].clone()).chain((0..=across).map(|i| cross.iter().map(|r| r[i]).collect()));
    for (n, line) in lines.enumerate() {
        let mut steps = Vec::new();
        for (i, &p) in line.iter().enumerate() {
            key += 1;
            steps.push(Step { key: StepKey(key), at: grid(p[0], p[1]) });
            if let Some(q) = line.get(i + 1) {
                key += 1;
                let mid = |k: usize, s: &mut Stream| (p[k] + q[k]) / 2.0 + s.range(-0.9, 0.9);
                steps.push(Step { key: StepKey(key), at: grid(mid(0, &mut s), mid(1, &mut s)) });
            }
        }
        let width = Mu([1.4, 1.8, 2.6][s.below(3)]);
        let line = if curved { smooth(&steps) } else { Line::Straight };
        streets.push(Street { id: id(n as u64 * 7 + 3), steps, width, line });
    }
    let rows = both_sides(&streets, 0);
    let b = block;
    let obstacles = vec![
        shape(&[[-20.0, b * 1.4], [b * 0.6, b * 1.5], [b * 1.5, b * 2.4], [b * 1.3, b * 2.6], [b * 0.4, b * 1.8], [-20.0, b * 1.7]]),
        shape(&[[b * 2.15, b * 1.15], [b * 2.85, b * 1.15], [b * 2.85, b * 1.85], [b * 2.15, b * 1.85]]),
    ];
    Town { streets, rows, styles: vec![style(0.92, seed ^ 0xC17)], obstacles }
}

/// The street through `steps` with one step moved, its curve drawn again.
pub fn move_step(street: &mut Street, i: usize, by: [f64; 2]) {
    let at = &mut street.steps[i].at;
    *at = GridPoint::new(at.x + (by[0] * Q) as i64, at.y + (by[1] * Q) as i64);
    redraw(street);
}

pub fn redraw(street: &mut Street) {
    if matches!(street.line, Line::Curved(_)) {
        street.line = smooth(&street.steps);
    }
}
