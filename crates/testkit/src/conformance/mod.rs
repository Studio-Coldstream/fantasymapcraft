//! The conformance harness (P1-G4; CONCEPT §2.8 and Appendix B.3 with coordinator call C5): the
//! corpus replayed headless through the Hand and `brush`, the wet frame drawn offscreen by `gpu`
//! against the CPU dry frame drawn by `derive`'s painted builder and `render` at every handoff, and
//! a report per case. `cargo xtask conformance` runs it (`src/bin/fmc-conformance.rs`) and prints
//! the adapter it ran on.
//!
//! - [`corpus`]: the scenes: the owner's mouse recordings first (D48), then scripted gestures;
//! - [`run`]: one case (a scene, a brush, a zoom) and its handoffs: an ink tile drying or wetting
//!   again, the flush, the seal, the commit and a view change;
//! - [`measure`]: B.3's measures with C5's numbers;
//! - [`draw`]: both sides' frames;
//! - [`reference`]: the exact-area reference frames of the isolation diagnostic;
//! - [`consequence`]: B.3a's water line (and a case's coast treatment) on P1-G3's compositor and
//!   B.3 item 4 (temporal);
//! - [`report`]: the report, as Markdown and JSON;
//! - [`stack`]: the stack a land stroke is painted onto, built step by step through hooks (E13);
//! - [`coverage`]: new coverage (E13): case files, one per case, and their report;
//! - [`regression`]: the corpus against the baseline (P1-X + D80) and its waivers, and its report.
//!
//! **What is a model.** Ink tiles dry and wet again by `brush`'s ink-swap predicate, as P1-G3
//! swaps them; the ink is not drawn through P1-G3's target runs here, so the drying handoffs are
//! those of the predicate's model (see [`run`]); the consequence layer is drawn on P1-G3's
//! compositor. Each tone level's silhouette is measured from that level
//! drawn alone on each side; the composite frame is used for colour only.
//!
//! **What is covered.** B.3 items 1 to 3 (colour, boundary per tone level, error regions and the
//! topology clause) at every handoff the corpus meets, for the three development brushes at the
//! drawing zoom of 1 and of 4 and after a view change; B.3 item 4's `T_min` on the ink tiles of
//! every case but the eraser's; and B.3a's mechanical checks (seam, no spontaneous change, final
//! equality) on each land case's water line (with a new-coverage case's coast treatment), its sets cross-faded on P1-G3's compositor
//! ([`consequence`], [`Contract::Consequence`]), with verdicts of their own. **Not yet** (D76 B,
//! before release with P1-R2 and P1-R3): B.3a's lag and forming review, and item 4's 60 fps capture
//! and blind review. Pen strokes from a real pen are the second pass (D48); the scripted pen
//! gestures stand in until then.
//!
//! **The corpus's provenance.** `testdata/conformance/owner-mouse-1.json` is the project owner's own mouse
//! recording, made with the feel rig (`apps/fantasymapcraft-feelrig`, P1-R1) on 2026-11-21 and
//! copied unchanged (SHA-256 in [`corpus::OWNER_RECORDINGS`]): 39 Solid-rough strokes, samples
//! (times from the rig's clock origin, positions, scales) and the knobs, nothing personal. The
//! scripted gestures ([`corpus::scripted`]) are this module's own work, and so is the one probe
//! recipe, `testdata/conformance/probes/dry-variant.toml` (the look check's Dry variant, from
//! `apps/fantasymapcraft-cli/examples/look_check.rs`), measured with `--probe` and never judged.
//! New-coverage case files (`testdata/conformance/cases/`) are the adding PR's own work; the
//! baseline (`testdata/conformance/baseline-p1x.json`) is this harness's own output at P1-X with
//! D80's brush ends, #94 ([`regression`]).

pub mod consequence;
pub mod corpus;
pub mod coverage;
pub mod draw;
pub mod measure;
pub mod reference;
pub mod regression;
pub mod report;
pub mod run;
pub mod stack;

use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_brush_model::Recipe;
use fantasymapcraft_gpu::Gpu;
use fantasymapcraft_pack::{Pack, PackLimits, read_look};

use corpus::{Scene, Target};
use run::{CaseResult, Context};

/// The contract a case is measured against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contract {
    /// B.3: the stroke's own ink (what runs now).
    Ink,
    /// B.3a: consequences (the water line), measured on every land case drawn from the worker's
    /// results ([`consequence`]), with verdicts of their own.
    Consequence,
}

/// The development brushes, by target.
pub const BRUSHES: [(&str, Target); 3] = [("solid-rough", Target::Marks), ("dry", Target::Marks), ("land-rough", Target::Land)];

/// The zooms every case is painted and viewed at (a stroke at zoom 4 is drawn at a quarter of the
/// scale: the same hand movement, four times smaller on the map).
pub const ZOOMS: [u32; 2] = [1, 4];

/// One case to run.
#[derive(Clone, Debug)]
pub struct Case {
    pub scene: Scene,
    pub recipe: Recipe,
    /// The pack `recipe` is in (the dry side resolves it there).
    pub pack: Arc<Pack>,
    pub zoom: u32,
}

/// The development pack's three brushes, in [`BRUSHES`] order.
pub fn recipes(pack: &Pack) -> Result<Vec<Recipe>, String> {
    BRUSHES.iter().map(|(id, _)| pack.brush(id).cloned().ok_or_else(|| format!("the development pack has no brush {id}"))).collect()
}

/// Every case of `scenes`: each scene with each brush of its targets (a mark brush paints marks, a
/// region brush land), at each zoom; the brushes are `pack`'s.
pub fn cases(scenes: &[Scene], pack: &Arc<Pack>, recipes: &[Recipe], zooms: &[u32]) -> Vec<Case> {
    let mut out = Vec::new();
    for scene in scenes {
        for recipe in recipes {
            let target = if recipe.kind == fantasymapcraft_brush_model::recipe::Kind::Region { Target::Land } else { Target::Marks };
            if !scene.targets.contains(&target) {
                continue;
            }
            for &zoom in zooms {
                out.push(Case { scene: scene.clone(), recipe: recipe.clone(), pack: Arc::clone(pack), zoom });
            }
        }
    }
    out
}

/// A probe: one mark brush of `toml` (a recipe file, as a pack holds it) in a pack of its own,
/// so a tuning can be measured without changing the development pack.
pub fn probe(name: &str, toml: &[u8]) -> Result<(Arc<Pack>, Recipe), String> {
    const MANIFEST: &str =
        "format = 1\nid = \"conformance-probe\"\nversion = 1\nname = \"Conformance probes\"\nlicence = \"MIT OR Apache-2.0\"\nmodes = [\"world\"]\n";
    let recipe = fantasymapcraft_pack::read_recipe(toml, &PackLimits::default())
        .map_err(|e| format!("{name}: {}", fantasymapcraft_base::Explain::message(&e).english()))?;
    let path = format!("brushes/{}.toml", recipe.id.as_str());
    let pack = Pack::load(&[("pack.toml", MANIFEST.as_bytes()), (path.as_str(), toml)], &PackLimits::default())
        .map_err(|e| format!("{name}: {}", fantasymapcraft_base::Explain::message(&e).english()))?;
    Ok((Arc::new(pack), recipe))
}

/// Runs `cases` on `gpu`, calling `done` after each; with `pictures`, each case keeps its worst
/// failing handoff's frames.
pub fn run_all(gpu: Gpu, cases: &[Case], pictures: bool, done: impl FnMut(&CaseResult)) -> Result<Vec<CaseResult>, String> {
    run_all_with(gpu, cases, pictures, run::LandWet::default(), done)
}

/// [`run_all`] with land drawn wet as `land` says.
pub fn run_all_with(gpu: Gpu, cases: &[Case], pictures: bool, land: run::LandWet, done: impl FnMut(&CaseResult)) -> Result<Vec<CaseResult>, String> {
    run_all_capped(gpu, cases, pictures, land, fantasymapcraft_gpu::region::MAX_FACTOR_CORNERS, done)
}

/// [`run_all_with`] with a land result's factors capped at `factor_cap` corners on the GPU (lower
/// than `gpu::region::MAX_FACTOR_CORNERS` to measure the unfactored fallback).
pub fn run_all_capped(
    gpu: Gpu,
    cases: &[Case],
    pictures: bool,
    land: run::LandWet,
    factor_cap: usize,
    done: impl FnMut(&CaseResult),
) -> Result<Vec<CaseResult>, String> {
    run_all_inner(gpu, cases, pictures, land, factor_cap, stack::Hooks::default(), done)
}

/// [`run_all_with`] with each case's stack built by `hooks` (a test's in place of this crate's).
pub fn run_all_hooked(
    gpu: Gpu,
    cases: &[Case],
    pictures: bool,
    land: run::LandWet,
    hooks: stack::Hooks,
    done: impl FnMut(&CaseResult),
) -> Result<Vec<CaseResult>, String> {
    run_all_inner(gpu, cases, pictures, land, fantasymapcraft_gpu::region::MAX_FACTOR_CORNERS, hooks, done)
}

fn run_all_inner(
    gpu: Gpu,
    cases: &[Case],
    pictures: bool,
    land: run::LandWet,
    factor_cap: usize,
    hooks: stack::Hooks,
    mut done: impl FnMut(&CaseResult),
) -> Result<Vec<CaseResult>, String> {
    let look = read_look(draw::LOOK.as_bytes(), &PackLimits::default()).map_err(|e| fantasymapcraft_base::Explain::message(&e).english())?;
    let colours = draw::Colours::of(&look)?;
    let water_look = read_look(draw::water_look().as_bytes(), &PackLimits::default()).map_err(|e| fantasymapcraft_base::Explain::message(&e).english())?;
    // Refused here, before any case, if the look has no water line to judge.
    consequence::water_style(&water_look)?;
    let mut wet = draw::Wet::new(gpu)?;
    let Some(first) = cases.first() else { return Ok(Vec::new()) };
    let mut ctx = Context {
        wet: &mut wet,
        pack: Arc::clone(&first.pack),
        look: &look,
        colours,
        limits: Limits::default(),
        pictures,
        land,
        factor_cap,
        water: &water_look,
        hooks,
    };
    let mut out = Vec::new();
    for case in cases {
        ctx.pack = Arc::clone(&case.pack);
        let r = run::run_case(&mut ctx, &case.scene, &case.recipe, case.zoom);
        done(&r);
        out.push(r);
    }
    Ok(out)
}
