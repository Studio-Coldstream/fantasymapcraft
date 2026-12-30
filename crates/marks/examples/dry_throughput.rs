//! Dry throughput (H6, logged, not asserted): a seeded 10 s scribble like spike S5's, and a burst
//! of 20 short strokes, replayed through the sampler and the per-tile dry path frame by frame at
//! 60 Hz. Each frame samples the new final segments, then recomputes the tiles that read a dirty
//! page. Printed per brush: per-tile and per-frame dry time (p50, p95, max) and vertices per tile.
//!
//! `cargo run --release -p fantasymapcraft-brush --example dry_throughput`

use std::time::Duration;

use fantasymapcraft_base::{Clock, Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::{Evaluator, Spine};
use fantasymapcraft_brush_model::recipe::{
    Body, Budget, Compose, Curve, Deposit, DepositTerm, EdgeTerm, EndTaper, Hand, Input, Kind, Lattice, Length, Level, Map, MouseHand, Nib, Output, RoughStyle,
};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Knot, Mode, Overrides, Part, RECIPE_FORMAT, Recipe, Ribbon};
use fantasymapcraft_marks::{DryBudget, Look, SampleBudget, Sampler, ink_shapes, tiles_reading};
use fantasymapcraft_platform::SystemClock;

const Q: f64 = 1024.0;

fn curve(points: &[[f64; 2]]) -> Curve {
    Curve { points: points.to_vec() }
}

fn solid_rough(id: BrushId) -> Recipe {
    Recipe {
        format: RECIPE_FORMAT,
        id,
        version: 1,
        name: "Solid rough".into(),
        kind: Kind::Mark,
        hand: Hand {
            dejitter: None,
            stabiliser: None,
            prediction_ms: None,
            mouse: MouseHand { speed_to_pressure: curve(&[[0.0, 0.2], [1.0, 1.0]]), taper_in: Length::Px(24.0), taper_out: Length::Px(24.0) },
        },
        dynamics: vec![Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.35], [1.0, 1.0]]) }],
        body: Body { nib: Nib::Round, size: Length::Px(6.0), min_size_ratio: 0.3, end_taper: EndTaper { length: Length::Px(12.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(0.8), scale: Length::Px(6.0), octaves: 3, style: RoughStyle::Ragged }],
        lattice: Some(Lattice { cells_across: 6 }),
        deposit: None,
        compose: Compose::Layer,
        budget: Budget { max_vertices_per_mu: 65536, max_cells: 1 << 22, max_instances: 0 },
    }
}

fn dry(cells_across: u16, id: BrushId, solid: BrushId) -> Recipe {
    Recipe {
        id,
        name: "Dry".into(),
        dynamics: vec![
            Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 0.5], [1.0, 1.0]]) },
            Map { input: Input::Pressure, output: Output::Load, curve: curve(&[[0.0, 0.4], [1.0, 1.0]]) },
        ],
        body: Body { nib: Nib::Round, size: Length::Px(14.0), min_size_ratio: 0.4, end_taper: EndTaper { length: Length::Px(20.0) } },
        edge: vec![EdgeTerm::Rough { amp: Length::Px(0.5), scale: Length::Px(4.0), octaves: 2, style: RoughStyle::Smooth }],
        lattice: Some(Lattice { cells_across }),
        deposit: Some(Deposit {
            terms: vec![
                DepositTerm::Tooth { strength: 0.6, scale: Length::Px(3.0) },
                DepositTerm::RunDry { length: Length::Px(600.0) },
                DepositTerm::Bristles { count: 12, wander: 0.3 },
            ],
            levels: vec![Level { threshold: 0.25, tone: 0.35 }, Level { threshold: 0.55, tone: 0.7 }],
        }),
        ..solid_rough(solid)
    }
}

/// A small seeded generator (LCG), so every run replays the same strokes.
struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A scribble of `seconds` at 120 Hz in a 1200 × 800 px area: speed 40 to 2200 px/s, turns,
/// double-backs and pauses, pressure drifting. Knots in quanta at a draw scale of 1.
fn scribble(rng: &mut Rng, seconds: f64, origin: [f64; 2]) -> Vec<Knot> {
    let (mut x, mut y) = (origin[0], origin[1]);
    // The heading in turns.
    let (mut heading, mut speed, mut pressure, mut u) = (rng.unit(), 400.0, 0.6, 0.0f64);
    let mut knots = Vec::new();
    let steps = (seconds * 120.0) as usize;
    for k in 0..steps {
        if rng.unit() < 0.02 {
            heading += 0.5; // double back
        }
        heading += (rng.unit() - 0.5) * 0.08;
        speed = (speed + (rng.unit() - 0.5) * 300.0).clamp(40.0, 2200.0);
        let pause = rng.unit() < 0.01;
        let step = if pause { 0.0 } else { speed / 120.0 };
        let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(heading.rem_euclid(1.0));
        let (nx, ny) = ((x + c * step).clamp(0.0, 1200.0), (y + s * step).clamp(0.0, 800.0));
        u += ((nx - x) * (nx - x) + (ny - y) * (ny - y)).sqrt();
        (x, y) = (nx, ny);
        pressure = (pressure + (rng.unit() - 0.5) * 0.1).clamp(0.1, 1.0);
        if k > 0 && pause {
            continue;
        }
        knots.push(Knot {
            x: (x * Q) as i64,
            y: (y * Q) as i64,
            u: (u * Q) as i64,
            dt_ms: 8,
            pressure: (pressure * 65535.0) as u16,
            tilt_x: 0,
            tilt_y: 0,
            twist: 0,
            speed: (speed * Q) as u32,
        });
    }
    knots.dedup_by_key(|k| k.u);
    knots
}

fn sampler(recipe: &Recipe) -> Option<Sampler> {
    let mut ribbon = Ribbon {
        id: ObjectId::from_raw(1)?,
        brush: BrushRef { id: recipe.id.clone(), version: 1 },
        seed: Seed(7),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale: 1.0,
        lattice_pitch: 0,
        device: Device::Pen,
        parts: vec![Part { knots: Vec::new() }],
        overrides: Overrides::default(),
    };
    ribbon.lattice_pitch = recipe.lattice_pitch(1.0).ok()?;
    let evaluator = Evaluator::new(recipe, 1.0, &ribbon.overrides, Mu(0.0)).ok()?;
    let spine = Spine::new(evaluator.tolerance(), 1 << 18, &Limits::default()).ok()?;
    let look = Look::new(recipe, &ribbon, Seed(11)).ok()?;
    Some(Sampler::new(
        evaluator,
        spine,
        look,
        SampleBudget { max_pages: 8192, max_scratch_pages: 256, max_points_per_call: u32::MAX, max_index_entries: 1 << 24 },
    ))
}

#[derive(Default)]
struct Log {
    tile_ms: Vec<f64>,
    frame_ms: Vec<f64>,
    vertices: Vec<f64>,
    refused: u64,
}

/// Replays `strokes` frame by frame (two knots a frame), drying the tiles each frame dirtied.
fn replay(recipe: &Recipe, strokes: &[Vec<Knot>], clock: &SystemClock, log: &mut Log) {
    let budget = DryBudget::of(&recipe.budget);
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    for knots in strokes {
        let Some(mut s) = sampler(recipe) else { return };
        let frames = knots.chunks(2).count() + 1;
        for f in 0..frames {
            let at = (f * 2).min(knots.len());
            let now = knots.get(at..(at + 2).min(knots.len())).unwrap_or(&[]);
            let ahead = knots.get(at + 2..(at + 4).min(knots.len())).unwrap_or(&[]);
            let ok = if f + 1 == frames { s.finish(None).is_ok() } else { s.push(now, ahead, None).is_ok() };
            if !ok {
                log.refused += 1;
                continue;
            }
            let dirty = s.store_mut().drain_dirty();
            let start = clock.now();
            for tile in tiles_reading(dirty, s.look().pitch()) {
                let t0 = clock.now();
                match ink_shapes(s.store(), s.look(), tile, &Limits::default(), &budget) {
                    Ok(ink) => {
                        log.tile_ms.push(ms(clock.now().saturating_sub(t0)));
                        log.vertices.push(ink.stats.vertices as f64);
                    }
                    Err(_) => log.refused += 1,
                }
            }
            log.frame_ms.push(ms(clock.now().saturating_sub(start)));
        }
    }
}

fn stats(v: &mut [f64]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
    format!("{:>8.2} {:>8.2} {:>8.2}", at(0.5), at(0.95), v[v.len() - 1])
}

fn main() {
    let clock = SystemClock::new();
    let mut rng = Rng(0x5eed);
    let scribbles = vec![scribble(&mut rng, 10.0, [600.0, 400.0])];
    let burst: Vec<Vec<Knot>> = (0..20)
        .map(|_| {
            let at = [100.0 + rng.unit() * 1000.0, 100.0 + rng.unit() * 600.0];
            scribble(&mut rng, 0.5, at)
        })
        .collect();
    println!(
        "{:<44} {:>26} {:>26} {:>26} {:>6} {:>7}",
        "brush, input", "tile ms p50 p95 max", "frame ms p50 p95 max", "vertices/tile p50 p95 max", "tiles", "refused"
    );
    let (Ok(solid), Ok(dry_id)) = (BrushId::new("p1.solid-rough"), BrushId::new("p1.dry")) else { return };
    let brushes = [
        ("Solid-rough (6 across)", solid_rough(solid.clone())),
        ("Dry as tabled (10 across)", dry(10, dry_id.clone(), solid.clone())),
        ("Dry at 48 across", dry(48, dry_id, solid)),
    ];
    for (name, recipe) in brushes {
        for (input, strokes) in [("10 s scribble", &scribbles), ("20-stroke burst", &burst)] {
            let mut log = Log::default();
            replay(&recipe, strokes, &clock, &mut log);
            let tiles = log.tile_ms.len();
            println!(
                "{:<44} {:>26} {:>26} {:>26} {:>6} {:>7}",
                format!("{name}, {input}"),
                stats(&mut log.tile_ms),
                stats(&mut log.frame_ms),
                stats(&mut log.vertices),
                tiles,
                log.refused
            );
        }
    }
}
