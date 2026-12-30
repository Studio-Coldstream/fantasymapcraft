//! Integration tests of `fantasymapcraft-region` (one binary, AGENTS.md rule 30).

mod cells;
mod character;
mod consequence;
mod hostile;
mod local;
mod ownership;
mod region;
mod replay;
mod settle;
mod tail;
mod treatment;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{ObjectId, Seed};
use fantasymapcraft_brush_model::recipe::{
    Body, Budget, Compose, Curve, EdgeTerm, EndTaper, Hand, Input, Kind, Lattice, Length, Map, MouseHand, Nib, Output, RoughStyle, Stabiliser,
};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Knot, Mode, Overrides, Part, RECIPE_FORMAT, Recipe, Ribbon};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};

/// Quanta per map unit.
pub const Q: i64 = 1024;

pub fn curve(points: &[[f64; 2]]) -> Curve {
    Curve { points: points.to_vec() }
}

pub fn map(input: Input, output: Output, points: &[[f64; 2]]) -> Map {
    Map { input, output, curve: curve(points) }
}

fn hand() -> Hand {
    Hand {
        dejitter: Some(0.2),
        stabiliser: Some(Stabiliser::None),
        prediction_ms: Some(8),
        mouse: MouseHand { speed_to_pressure: curve(&[[0.0, 0.2], [1.0, 1.0]]), taper_in: Length::Px(4.0), taper_out: Length::Px(8.0) },
    }
}

/// The three P1 brushes (plan §2.2).
pub fn solid_rough() -> Recipe {
    Recipe {
        format: RECIPE_FORMAT,
        id: BrushId::new("p1.solid-rough").unwrap(),
        version: 1,
        name: "Solid rough".into(),
        kind: Kind::Mark,
        hand: hand(),
        dynamics: vec![map(Input::Pressure, Output::Size, &[[0.0, 0.35], [1.0, 1.0]])],
        body: Body { nib: Nib::Round, size: Length::Px(6.0), min_size_ratio: 0.3, end_taper: EndTaper { length: Length::Px(12.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(0.8), scale: Length::Px(6.0), octaves: 3, style: RoughStyle::Ragged }],
        lattice: Some(Lattice { cells_across: 6 }),
        deposit: None,
        compose: Compose::Layer,
        budget: Budget { max_vertices_per_mu: 65536, max_cells: 1 << 22, max_instances: 0 },
    }
}

pub fn land_rough() -> Recipe {
    Recipe {
        id: BrushId::new("p1.land-rough").unwrap(),
        name: "Land rough".into(),
        kind: Kind::Region,
        dynamics: vec![map(Input::Pressure, Output::Size, &[[0.0, 0.4], [1.0, 1.0]])],
        body: Body { nib: Nib::Round, size: Length::Px(40.0), min_size_ratio: 0.25, end_taper: EndTaper { length: Length::Px(30.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(4.0), scale: Length::Px(28.0), octaves: 4, style: RoughStyle::Rocky }],
        lattice: None,
        compose: Compose::Unite,
        ..solid_rough()
    }
}

/// Knots through `points` (quanta), with `u` the length along them and a pressure per knot.
pub fn knots(points: &[(i64, i64)], pressure: impl Fn(usize) -> u16) -> Vec<Knot> {
    let mut u = 0.0f64;
    let mut prev = None;
    points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            if let Some((px, py)) = prev {
                u += (((x - px) * (x - px) + (y - py) * (y - py)) as f64).sqrt();
            }
            prev = Some((x, y));
            Knot { x, y, u: u.round() as i64, dt_ms: 8, pressure: pressure(i), tilt_x: 0, tilt_y: 0, twist: 0, speed: 400_000 }
        })
        .collect()
}

pub fn ribbon(knots: Vec<Knot>, draw_scale: f64, device: Device) -> Ribbon {
    Ribbon {
        id: ObjectId::from_raw(1).unwrap(),
        brush: BrushRef { id: BrushId::new("p1.any").unwrap(), version: 1 },
        seed: Seed(7),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale,
        lattice_pitch: 0,
        device,
        parts: vec![Part { knots }],
        overrides: Overrides::default(),
    }
}

/// A loop of `n` knots that runs `turns` around a circle of `radius` quanta, crossing itself
/// when `turns > 1`. Positions come from `canon_sin_cos`, so they are the same on every target.
pub fn spiral(n: usize, turns: f64, radius: f64) -> Vec<Knot> {
    let points: Vec<(i64, i64)> = (0..n)
        .map(|i| {
            let f = i as f64 / (n - 1) as f64;
            let (sin, cos) = canon_sin_cos(turns * f);
            let r = radius * (1.0 - 0.25 * f);
            ((r * cos).round_ties_even() as i64, (r * sin).round_ties_even() as i64)
        })
        .collect();
    knots(&points, |i| if i % 3 == 0 { 30_000 } else { 60_000 })
}

/// Whether `p` is inside `region` (even-odd over its canonical rings, exact; a point on the
/// outline may count either way).
pub fn inside(region: &MultiPolygon, p: GridPoint) -> bool {
    let mut crossings = 0;
    for ring in region.rings() {
        for (a, b) in ring.edges() {
            if (a.y > p.y) != (b.y > p.y) {
                let t = i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(b.y - a.y) * i128::from(p.x - a.x);
                if (b.y > a.y) == (t > 0) && t != 0 {
                    crossings += 1;
                }
            }
        }
    }
    crossings % 2 == 1
}
