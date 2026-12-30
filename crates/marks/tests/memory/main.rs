//! Drying a whole stored ribbon ([`ribbon_ink`]) keeps what it lists to a bounded batch: a long
//! stroke spread over far more lattice points than its page budget allows is refused for its
//! pages, under a hard allocation limit, before its points are all listed (review of #61,
//! finding 1). Every allocation is counted by a global allocator with a limit; past it an
//! allocation fails and the process aborts.
//!
//! A binary of its own, not a module of `tests/it` (AGENTS.md rule 30): a global allocator counts
//! every allocation of its process, so it must not run beside other tests.

use cap::Cap;
use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush::BrushError;
use fantasymapcraft_brush_model::recipe::{Body, Budget, Compose, Curve, EndTaper, Hand, Input, Kind, Lattice, Length, Map, MouseHand, Nib, Output};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Knot, Mode, Overrides, Part, RECIPE_FORMAT, Recipe, Ribbon};
use fantasymapcraft_marks::{RibbonBudget, ribbon_ink};

#[global_allocator]
static ALLOC: Cap<std::alloc::System> = Cap::new(std::alloc::System, usize::MAX);

const Q: i64 = 1024;
/// What drying may allocate above what was allocated before.
const LIMIT: usize = 96 << 20;

/// A plain 14 px mark brush with a fine lattice: many points per map unit of stroke.
fn fine() -> Recipe {
    let curve = |points: &[[f64; 2]]| Curve { points: points.to_vec() };
    Recipe {
        format: RECIPE_FORMAT,
        id: BrushId::new("memory.fine").unwrap(),
        version: 1,
        name: "Fine".into(),
        kind: Kind::Mark,
        hand: Hand {
            dejitter: None,
            stabiliser: None,
            prediction_ms: None,
            mouse: MouseHand { speed_to_pressure: curve(&[[0.0, 1.0], [1.0, 0.5]]), taper_in: Length::Px(4.0), taper_out: Length::Px(4.0) },
        },
        dynamics: vec![Map { input: Input::Pressure, output: Output::Size, curve: curve(&[[0.0, 1.0], [1.0, 1.0]]) }],
        body: Body { nib: Nib::Round, size: Length::Px(14.0), min_size_ratio: 1.0, end_taper: EndTaper { length: Length::Px(1.0) } },
        edge: Vec::new(),
        lattice: Some(Lattice { cells_across: 48 }),
        deposit: None,
        compose: Compose::Layer,
        budget: Budget { max_vertices_per_mu: 65536, max_cells: 1 << 22, max_instances: 0 },
    }
}

fn knot(x: i64, y: i64, u: i64) -> Knot {
    Knot { x, y, u, dt_ms: 8, pressure: 65535, tilt_x: 0, tilt_y: 0, twist: 0, speed: 0 }
}

/// Knots through `points` (quanta), `u` the length along them.
fn through(points: impl IntoIterator<Item = (i64, i64)>) -> Vec<Knot> {
    let mut knots: Vec<Knot> = Vec::new();
    for (x, y) in points {
        let u = knots.last().map_or(0, |last| {
            let (dx, dy) = ((x - last.x) as f64, (y - last.y) as f64);
            last.u + (dx * dx + dy * dy).sqrt() as i64
        });
        knots.push(knot(x, y, u));
    }
    knots
}

fn ribbon(recipe: &Recipe, knots: Vec<Knot>) -> Ribbon {
    Ribbon {
        id: ObjectId::from_raw(1).unwrap(),
        brush: BrushRef { id: recipe.id.clone(), version: 1 },
        seed: Seed(1),
        hand_version: 1,
        mode: Mode::Add,
        draw_scale: 1.0,
        lattice_pitch: recipe.lattice_pitch(1.0).unwrap(),
        device: Device::Pen,
        parts: vec![Part { knots }],
        overrides: Overrides::default(),
    }
}

/// `ribbon` dried under the hard limit; an allocation past it aborts the process.
fn dried_within_the_limit(name: &str, recipe: &Recipe, ribbon: &Ribbon, budget: &RibbonBudget) -> Result<(), BrushError> {
    let before = ALLOC.allocated();
    let high = ALLOC.max_allocated();
    ALLOC.set_limit(before + LIMIT).unwrap();
    let got = ribbon_ink(ribbon, recipe, Seed(11), Mu(0.0), &Limits::default(), budget);
    ALLOC.set_limit(usize::MAX).unwrap();
    let peak = ALLOC.max_allocated();
    if peak > high {
        println!("{name}: a peak of {} MiB above the start", (peak - before) >> 20);
    }
    got.map(|_| ())
}

/// Two ribbons whose whole samples or whole index would pass the limit many times over are
/// refused within it: one spread over far more lattice points than its pages allow (review of
/// #61, finding 1), and one that goes over the same long line again and again, each pass within
/// the per-segment bound, so its index of segments grows with every pass (verification of #61,
/// finding 1).
#[test]
fn ribbons_past_their_budgets_are_refused_within_a_bounded_allocation() {
    let recipe = fine();
    // Rows 40 mu apart, 2,000 mu long, back and forth: each 100 mu segment reaches about 17,000
    // lattice points, none shared with another row, about 30 million in all.
    let rows = (0..90i64).flat_map(|row| (0..=20i64).map(move |k| ((if row % 2 == 0 { k * 100 } else { (20 - k) * 100 }) * Q, row * 40 * Q)));
    let spread = ribbon(&recipe, through(rows));
    let budget = RibbonBudget { max_pages: 64, ..RibbonBudget::of(&recipe) };
    assert_eq!(dried_within_the_limit("spread", &recipe, &spread, &budget), Err(BrushError::TooManyPages { cap: 64 }));

    // A 60,000 mu line, 1,000 times there and back: each pass is listed in about 20,000 index
    // cells, about 20 million entries in all, over the same ground.
    let passes = (0..500i64).map(|n| (if n % 2 == 0 { 0 } else { 60_000 * Q }, 0));
    let repeated = ribbon(&recipe, through(passes));
    let budget = RibbonBudget::of(&recipe);
    assert_eq!(dried_within_the_limit("repeated", &recipe, &repeated, &budget), Err(BrushError::TooManyIndexEntries { cap: budget.max_index_entries }));
}
