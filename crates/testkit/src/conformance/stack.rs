//! The stack a land stroke is painted onto (P1b-C0, E13): the scene's strokes before it, then the
//! scene's [`Step`]s, each built by a hook. A case judges its stroke painted onto that stack at every
//! handoff ([`super::run`]); the hash of the stack it was painted onto goes into its result
//! ([`StackReport::hash`]).
//!
//! **Hooks.** Each step kind is built by one function below: [`append`] (strokes laid on top, as
//! `region::apply_ribbon` lays them today; a synthetic [`Coast`] is appended the same way),
//! [`deep_edit`] (an entry below the top deleted, restyled or reshaped, D66) and [`settle`] (B.5).
//! A hook that today's code cannot fill returns [`Hook::NotYet`]: the case is reported "not yet",
//! its stroke is not painted, and it never counts as a pass (rule 15). P1b-O5b filled [`deep_edit`]
//! and P1b-O6 filled [`settle`]; a PR that changes how a step is built changes its hook only.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, Mu, Seed};
use fantasymapcraft_brush::BodyBudget;
use fantasymapcraft_brush::hand::MouseOutTaper;
use fantasymapcraft_brush_model::{Base, BrushRef, Entry, EntryContent, Mode, Outline, Owner, Painted, Recipe};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
use fantasymapcraft_engine::{EntryContext, EntryEdit, edit_entry, entry_body};
use fantasymapcraft_region::{Checkpoints, EdgeStyle, Flow, StackOp, apply_ribbon, settle as region_settle};
use fantasymapcraft_stroke::Device;
use serde::Deserialize;

use super::corpus::{Gesture, HandKnobs, Scene, ease, gesture};
use super::draw::MIN_FEATURE_MU;
use super::run::{id, knots_of, ribbon_of};

/// The most strokes a synthetic coast or one append may have, and the most entries a stack may
/// reach (the measured stroke's id stays above them).
pub const MAX_STROKES: usize = 256;
pub const MAX_ENTRIES: usize = 1024;

/// One step of building a stack, as a case file writes it (`{"coast": {…}}`, `{"append": […]}`,
/// `{"deep_edit": {…}}`, `{"settle": {…}}`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// A synthetic coast appended stroke by stroke.
    Coast(Coast),
    /// Strokes appended on top, in order.
    Append(Vec<Stroke>),
    /// An entry below the top edited (D66).
    DeepEdit(DeepEdit),
    /// The stack settled (B.5).
    Settle(Settle),
}

impl Step {
    /// The step in words, for the reports.
    pub fn describe(&self) -> String {
        match self {
            Step::Coast(c) => format!("a synthetic coast: {} strokes round a ring of radius {} about {:?}", c.strokes, c.radius, c.centre),
            Step::Append(s) => format!("{} strokes appended", s.len()),
            Step::DeepEdit(d) => format!("entry {} {}", d.entry, d.edit.name()),
            Step::Settle(s) => format!("settled but the latest {}", s.keep),
        }
    }
}

/// A ring of land: `strokes` pen strokes at full pressure, each an arc of the ring (overlapping the
/// next by a tenth of its own), its radius wobbling by `wobble` five times round; map units at the
/// drawing zoom.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coast {
    pub centre: [f64; 2],
    pub radius: f64,
    pub strokes: usize,
    #[serde(default)]
    pub wobble: f64,
}

/// A stroke of a case file: through `path` (map units at the drawing zoom), at an eased hand speed
/// over `ms` milliseconds, sampled every 4 ms.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub path: Vec<[f64; 2]>,
    pub ms: f64,
    #[serde(default)]
    pub device: Pointer,
    /// An eraser (`Remove`) instead of paint.
    #[serde(default)]
    pub erase: bool,
    /// A pen's pressure, 0 to 1.
    #[serde(default = "full")]
    pub pressure: f64,
}

fn full() -> f64 {
    1.0
}

/// The device of a case file's stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pointer {
    #[default]
    Pen,
    Mouse,
}

/// A deep edit (D66): entry `entry` of the stack (0 is the first), under later ones.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeepEdit {
    pub entry: usize,
    pub edit: Edit,
}

/// What a deep edit does (D66's three for land).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    Delete,
    Restyle,
    Reshape,
}

impl Edit {
    pub fn name(self) -> &'static str {
        match self {
            Edit::Delete => "deleted",
            Edit::Restyle => "restyled",
            Edit::Reshape => "reshaped",
        }
    }
}

/// Settling (B.5): every entry but the latest `keep` into the base.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settle {
    pub keep: usize,
}

impl Stroke {
    /// The stroke as a gesture at scale 1.
    pub fn gesture(&self) -> Result<Gesture, String> {
        if self.path.len() < 2 || self.path.iter().flatten().any(|v| !v.is_finite() || v.abs() > 1e6) {
            return Err("a stroke needs two or more finite points within a million map units".into());
        }
        if !(self.ms.is_finite() && self.ms >= 16.0 && self.ms <= 60_000.0) {
            return Err("a stroke lasts 16 ms to a minute".into());
        }
        if !(0.0..=1.0).contains(&self.pressure) {
            return Err("a pressure is 0 to 1".into());
        }
        let path = self.path.clone();
        let mut at = vec![0.0];
        for w in path.windows(2) {
            let d = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
            at.push(at.last().copied().unwrap_or(0.0) + d);
        }
        let total = at.last().copied().unwrap_or(0.0);
        if total <= 0.0 {
            return Err("a stroke must move".into());
        }
        let along = move |t: f64| {
            let s = ease(t) * total;
            let i = at.partition_point(|&a| a <= s).clamp(1, path.len() - 1);
            let (a, b, (l0, l1)) = (path[i - 1], path[i], (at[i - 1], at[i]));
            let k = if l1 > l0 { ((s - l0) / (l1 - l0)).clamp(0.0, 1.0) } else { 0.0 };
            [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
        };
        let device = match self.device {
            Pointer::Pen => Device::Pen,
            Pointer::Mouse => Device::Mouse,
        };
        let mode = if self.erase { Mode::Remove } else { Mode::Add };
        let p = self.pressure as f32;
        Ok(gesture(device, mode, self.ms, 4.0, along, move |_| p))
    }
}

impl Coast {
    /// The coast's strokes, in order round the ring.
    pub fn strokes(&self) -> Result<Vec<Stroke>, String> {
        let ok = |v: f64| v.is_finite() && v.abs() <= 1e6;
        if !(self.centre.iter().all(|v| ok(*v)) && ok(self.radius) && self.radius >= 50.0 && ok(self.wobble) && self.wobble.abs() < self.radius / 2.0) {
            return Err("a coast's radius is 50 map units or more, its wobble under half of it".into());
        }
        if !(3..=MAX_STROKES).contains(&self.strokes) {
            return Err(format!("a coast has 3 to {MAX_STROKES} strokes"));
        }
        let tau = std::f64::consts::TAU;
        let n = self.strokes as f64;
        let [cx, cy] = self.centre;
        Ok((0..self.strokes)
            .map(|k| {
                let (a0, a1) = (tau * k as f64 / n, tau * (k as f64 + 1.1) / n);
                let path: Vec<[f64; 2]> = (0..=16)
                    .map(|j| {
                        let a = a0 + (a1 - a0) * f64::from(j) / 16.0;
                        let r = self.radius + self.wobble * (5.0 * a).sin();
                        [cx + r * a.cos(), cy + r * a.sin()]
                    })
                    .collect();
                // A hand's pace: about a map unit per 2 ms.
                let ms = (2.0 * self.radius * (a1 - a0)).clamp(200.0, 4000.0);
                Stroke { path, ms, device: Pointer::Pen, erase: false, pressure: 1.0 }
            })
            .collect())
    }
}

/// A land stack: its settled base (once settled), its entries (oldest first), the outline they make
/// and each owner's edge style (the base's runs' among them).
#[derive(Clone, Debug)]
pub struct Stack {
    pub base: Option<Base>,
    pub entries: Vec<Entry>,
    pub outline: Outline,
    pub styles: BTreeMap<Owner, EdgeStyle>,
}

impl Stack {
    /// The hash of the stack's entries and outline (BLAKE3 of their `Debug` text, as the
    /// determinism replay hashes outputs), and of its base once settled.
    pub fn hash(&self) -> String {
        let hashed = match &self.base {
            None => crate::determinism::hash_of(&(&self.entries, &self.outline)),
            Some(base) => crate::determinism::hash_of(&(base, &self.entries, &self.outline)),
        };
        hashed.unwrap_or_else(|e| format!("unhashable: {e}"))
    }
}

/// How a step came out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Built,
    /// Its hook cannot build it with today's code: why, and which PR fills it.
    NotYet(String),
    /// Not run: a step before it was not built.
    NotRun,
}

/// What building a case's stack did: each step in words with its outcome, the hash of the stack
/// the stroke was painted onto when every step was built, and the land painted at commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StackReport {
    pub steps: Vec<(String, Outcome)>,
    pub hash: Option<String>,
    /// The land of the committed scene (the stack's entries and the stroke's) as the painted
    /// builder draws it dry at commit, in the case's view: its coverage summed over the pixels
    /// (255 a whole pixel). Set by the run ([`super::run`]); `None` when nothing was committed.
    pub painted: Option<u64>,
}

impl StackReport {
    /// Why the stack is not built yet, one line per step whose hook is not filled.
    pub fn not_yet(&self) -> Vec<String> {
        self.steps.iter().filter_map(|(what, o)| if let Outcome::NotYet(why) = o { Some(format!("{what}: {why}")) } else { None }).collect()
    }

    pub fn built(&self) -> bool {
        self.steps.iter().all(|(_, o)| *o == Outcome::Built)
    }
}

/// Why a hook did not build its step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hook {
    /// Today's code cannot build it (rule 15): reported, never passed.
    NotYet(String),
    /// It could not be built: the case is not measured.
    Failed(String),
}

/// What every hook is given: the brush, the zoom, the Hand's tuning, limits, and the next entry's
/// number (ids follow the scene's strokes before, as the corpus numbers them).
pub struct Env<'a> {
    pub recipe: &'a Recipe,
    pub zoom: f64,
    pub hand: &'a HandKnobs,
    pub limits: Limits,
    pub next: u64,
}

fn say(e: impl fantasymapcraft_base::Explain) -> Hook {
    Hook::Failed(e.message().english())
}

/// The hook of appends: each gesture (at scale 1) laid on top at the case's zoom.
pub fn append(stack: &mut Stack, gestures: &[Gesture], env: &mut Env<'_>) -> Result<(), Hook> {
    let failed = |e: String| Hook::Failed(e);
    let body = BodyBudget::of(&env.recipe.budget);
    for g in gestures {
        if stack.entries.len() >= MAX_ENTRIES {
            return Err(Hook::Failed(format!("a stack holds at most {MAX_ENTRIES} entries")));
        }
        let g = g.at_zoom(env.zoom);
        let k = knots_of(env.recipe, &g, env.hand, &env.limits).map_err(failed)?;
        let ribbon = ribbon_of(env.recipe, &g, id(10 + env.next).map_err(failed)?, k).map_err(failed)?;
        env.next += 1;
        let taper = MouseOutTaper::of_ribbon(env.recipe, &ribbon);
        stack.outline =
            apply_ribbon(&stack.outline, &ribbon, env.recipe, Mu(MIN_FEATURE_MU), taper.as_ref().map(MouseOutTaper::as_out_taper).as_ref(), &env.limits, &body)
                .map_err(say)?
                .outline;
        let style = EdgeStyle::of(env.recipe, ribbon.seed, ribbon.draw_scale, &ribbon.overrides).map_err(say)?;
        stack.styles.insert(Owner::Entry(ribbon.id), style);
        stack.entries.push(Entry::ribbon(ribbon).map_err(say)?);
    }
    Ok(())
}

/// How far a reshape moves an entry's knots, in map units at the drawing zoom (to the right).
pub const RESHAPE_MU: f64 = 4.0;

/// The hook of deep edits (D66; P1b-O5b): the entry deleted, restyled (a new seed: the body is
/// kept, so its coast's edge changes and the stored outline does not) or reshaped (its knots moved
/// [`RESHAPE_MU`] to the right), as the engine edits an entry under later ones
/// (`engine::edit_entry`, an exact ordered replay of the edited stack from the base).
pub fn deep_edit(stack: &mut Stack, edit: &DeepEdit, env: &mut Env<'_>) -> Result<(), Hook> {
    // `entry` is a case file's number, any `usize`: compared, never added to (a case of entry
    // `usize::MAX` would overflow).
    if edit.entry >= stack.entries.len().saturating_sub(1) {
        return Err(Hook::Failed(format!("entry {} is not under a later one (the stack has {})", edit.entry, stack.entries.len())));
    }
    let old = stack.entries.get(edit.entry).cloned().ok_or_else(|| Hook::Failed("no such entry".into()))?;
    let what = match (edit.edit, old.to_content()) {
        (Edit::Delete, _) => EntryEdit::Delete,
        (Edit::Restyle, EntryContent::Ribbon(mut r)) => {
            r.seed = Seed(r.seed.0 ^ 0x5EED);
            EntryEdit::Replace(Entry::ribbon(r).map_err(say)?)
        }
        (Edit::Reshape, EntryContent::Ribbon(mut r)) => {
            let by = (RESHAPE_MU * 1024.0 / env.zoom).round() as i64;
            for k in r.parts.iter_mut().flat_map(|p| p.knots.iter_mut()) {
                k.x = k.x.saturating_add(by);
            }
            EntryEdit::Replace(Entry::ribbon(r).map_err(say)?)
        }
        (_, EntryContent::Polygon(_)) => return Err(Hook::Failed("a polygon fill is restyled or reshaped by no deep edit".into())),
    };
    let recipe = env.recipe;
    let recipes = |b: &BrushRef| {
        if b.id == recipe.id && b.version == recipe.version { Ok(recipe) } else { Err(fantasymapcraft_engine::invalid!("brush", "is not the case's brush")) }
    };
    let cx = EntryContext { recipes: &recipes, min_feature: Mu(MIN_FEATURE_MU), limits: env.limits, max_bytes: u64::MAX, bounds: 0 };
    let painted = Painted { base: stack.base.clone(), entries: stack.entries.clone(), outline: stack.outline.clone() };
    let mut checkpoints = Checkpoints::new(stack.base.as_ref().map_or(&Outline::empty(), |b| &b.outline));
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let edited = edit_entry(&painted, edit.entry, what.clone(), &cx, &mut checkpoints, &mut work).map_err(say)?;
    match &what {
        EntryEdit::Delete => {
            if let Some(e) = stack.entries.get(edit.entry) {
                stack.styles.remove(&Owner::Entry(e.id()));
            }
        }
        EntryEdit::Replace(e) if let EntryContent::Ribbon(r) = &**e => {
            let style = EdgeStyle::of(recipe, r.seed, r.draw_scale, &r.overrides).map_err(say)?;
            stack.styles.insert(Owner::Entry(r.id), style);
        }
        EntryEdit::Replace(_) => {}
    }
    stack.entries = edited.painted.entries;
    stack.outline = edited.painted.outline;
    Ok(())
}

/// The hook of settling (B.5; P1b-O6): every entry but the latest `keep` settled into the base as
/// `region::settle` settles them (the prefix folded from the base, the settled owners renamed to
/// base runs that keep their style), each entry's body made as the engine makes it
/// (`engine::entry_body`). The runs' edge styles are the entries' own, as `region::edge_styles`
/// gives a settled run its entry's edge. A prefix the settle-time check refuses fails the case.
pub fn settle(stack: &mut Stack, settle: &Settle, env: &mut Env<'_>) -> Result<(), Hook> {
    if settle.keep >= stack.entries.len() {
        return Err(Hook::Failed(format!("settling all but {} of {} entries settles nothing", settle.keep, stack.entries.len())));
    }
    let len = stack.entries.len() - settle.keep;
    let recipe = env.recipe;
    let recipes = |b: &BrushRef| {
        if b.id == recipe.id && b.version == recipe.version { Ok(recipe) } else { Err(fantasymapcraft_engine::invalid!("brush", "is not the case's brush")) }
    };
    let cx = EntryContext { recipes: &recipes, min_feature: Mu(MIN_FEATURE_MU), limits: env.limits, max_bytes: u64::MAX, bounds: 0 };
    let bodies = stack.entries.iter().map(|e| entry_body(e, &cx)).collect::<Result<Vec<_>, _>>().map_err(say)?;
    let ops: Vec<StackOp<'_>> =
        stack.entries.iter().zip(&bodies).map(|(e, (body, budget))| StackOp::Body { body, mode: e.mode(), owner: e.id(), budget: *budget }).collect();
    let painted = Painted { base: stack.base.clone(), entries: stack.entries.clone(), outline: stack.outline.clone() };
    let checkpoints = Checkpoints::new(stack.base.as_ref().map_or(&Outline::empty(), |b| &b.outline));
    let found = |b: &BrushRef| (b.id == recipe.id && b.version == recipe.version).then_some(recipe);
    let settled = region_settle(&painted, &ops, len, &checkpoints, found, &env.limits, &mut |_| Flow::Continue).map_err(say)?;
    if !settled.refused.is_empty() || settled.settled != len {
        return Err(Hook::Failed(format!("settling {len} entries settled {}: the settle-time check refused {:?}", settled.settled, settled.refused)));
    }
    for e in stack.entries.iter().take(len) {
        if let Some(style) = stack.styles.remove(&Owner::Entry(e.id())) {
            stack.styles.insert(Owner::BaseRun(e.id()), style);
        }
    }
    let runs: std::collections::BTreeSet<Owner> = settled.painted.base.iter().flat_map(|b| &b.runs).map(|r| Owner::BaseRun(r.id)).collect();
    stack.styles.retain(|o, _| !matches!(o, Owner::BaseRun(_)) || runs.contains(o));
    stack.base = settled.painted.base;
    stack.entries = settled.painted.entries;
    stack.outline = settled.painted.outline;
    Ok(())
}

/// The hooks a stack's steps are built with: this crate's ([`Hooks::default`]), or a test's in
/// their place, to show what a hook not filled does to a case end to end (it is reported, its stack
/// and hash are not given, its stroke is not painted).
#[derive(Clone, Copy)]
pub struct Hooks {
    pub deep_edit: fn(&mut Stack, &DeepEdit, &mut Env<'_>) -> Result<(), Hook>,
    pub settle: fn(&mut Stack, &Settle, &mut Env<'_>) -> Result<(), Hook>,
}

impl Default for Hooks {
    fn default() -> Self {
        Self { deep_edit, settle }
    }
}

/// Builds the stack of `scene` for `recipe` at `zoom`: its strokes before, then its steps, each by
/// its hook. `Ok` with no stack when a hook is not yet filled (the report says which); `Err` when a
/// step could not be built.
pub fn build(scene: &Scene, recipe: &Recipe, zoom: f64, limits: &Limits) -> Result<(Option<Stack>, StackReport), String> {
    build_with(scene, recipe, zoom, limits, &Hooks::default())
}

/// [`build`] with `hooks` in place of this crate's.
pub fn build_with(scene: &Scene, recipe: &Recipe, zoom: f64, limits: &Limits, hooks: &Hooks) -> Result<(Option<Stack>, StackReport), String> {
    let mut stack = Stack { base: None, entries: Vec::new(), outline: Outline::empty(), styles: BTreeMap::new() };
    let mut env = Env { recipe, zoom, hand: &scene.hand, limits: *limits, next: 0 };
    let mut report = StackReport::default();
    let hook = |r: Result<(), Hook>| match r {
        Ok(()) => Ok(Outcome::Built),
        Err(Hook::NotYet(why)) => Ok(Outcome::NotYet(why)),
        Err(Hook::Failed(e)) => Err(e),
    };
    if !scene.before.is_empty() {
        let o = hook(append(&mut stack, &scene.before, &mut env))?;
        report.steps.push((format!("the scene's {} strokes before", scene.before.len()), o));
    }
    for step in &scene.stack {
        let what = step.describe();
        if !report.built() {
            report.steps.push((what, Outcome::NotRun));
            continue;
        }
        let r = match step {
            Step::Coast(c) => c.strokes()?.iter().map(Stroke::gesture).collect::<Result<Vec<_>, _>>().map(|g| append(&mut stack, &g, &mut env)),
            Step::Append(s) => s.iter().map(Stroke::gesture).collect::<Result<Vec<_>, _>>().map(|g| append(&mut stack, &g, &mut env)),
            Step::DeepEdit(d) => Ok((hooks.deep_edit)(&mut stack, d, &mut env)),
            Step::Settle(s) => Ok((hooks.settle)(&mut stack, s, &mut env)),
        };
        let o = hook(r.map_err(|e| format!("{what}: {e}"))?).map_err(|e| format!("{what}: {e}"))?;
        report.steps.push((what, o));
    }
    if !report.built() {
        return Ok((None, report));
    }
    report.hash = Some(stack.hash());
    Ok((Some(stack), report))
}
