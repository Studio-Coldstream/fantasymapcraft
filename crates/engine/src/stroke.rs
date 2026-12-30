//! Strokes as transactions (architecture §3.6; CONCEPT §2.9, §2.11; engine PR 5, P1 PR 7).
//!
//! A brush stroke is **one transaction**: admitted `Open` at pen-down ([`StrokeSession::begin`],
//! with its `TxId`, its ids reserved and its seed resolved, so every later admission queues behind
//! it and commits after it), fed while the pen moves ([`StrokeSession::push`]: the Hand's final,
//! provisional and predicted output and the wet chain, grown by `brush`'s `IncrementalChain`), sealed at pen-up
//! ([`StrokeSession::seal`]: the Hand flushed, the ribbon built and its body evaluated, the stored
//! result staged, `Sealed`), then committed in admission order like any edit. [`StrokeSession::cancel`]
//! withdraws the open stroke only. The CLI and MCP send the whole input through `brush.stroke`,
//! sealed on arrival; both routes condition the same samples with the same Hand and stage the
//! result with the same code ([`stage`]), so they give the same ribbon and the same map.
//!
//! **The ribbon.** Its `draw_scale` is the first sample's scale; its lattice pitch the recipe's at
//! that scale; `hand_version` is `stroke::HAND_VERSION`; its knots are cut into **linked parts**
//! of at most `MAX_KNOTS_PER_PART` (2,048) that stay **one ribbon**, evaluated as one chain.
//!
//! **The per-stroke limit** is [`STROKE_SAMPLE_LIMIT`] distinct sample times, one less than
//! `brush-model`'s `MAX_SAMPLES`: the Hand writes at most one knot per sample time plus one at the
//! flush, so a stroke's knots always fit the ribbon's `MAX_PARTS` × `MAX_KNOTS_PER_PART`. When a
//! gesture reaches it, the session seals the stroke and opens a new one with the same brush on the
//! same object, starting again at the sample where the first was sealed, and says "Long stroke
//! continued as a new stroke". `brush.stroke` accepts at most this many samples, so a complete
//! input is always one stroke. A gesture also continues at [`STROKE_REPORT_LIMIT`] samples (a
//! device may report a time more than once), so every stroke's samples fit one recovery envelope.
//!
//! **The stored result** ([`BrushEvaluator`], P1-8), by the target's kind:
//!
//! - **A mark group** (Solid-rough, Dry): a new painted mark group in a core layer that takes
//!   marks, or the ribbon added on top of an existing group's stack through `format`'s
//!   `StackEdit` patch, which records the new entry only. Its dry body is evaluated and checked
//!   against the recipe's budgets; its dry ink (`brush::ribbon_ink`, composed in stack order) is
//!   derived, not stored ([`crate::schedule`]). A mark group's membership outline is not used
//!   (CONCEPT §2.5): `Painted::outline` stays empty.
//! - **Land** (Land-rough): the new entry applied to the object's stored outline by the stack
//!   rule (`brush::region`), dispatched on the entry's kind ([`apply_entry`]: a ribbon or a
//!   polygon fill today, a `Warp` later, HP-13), with the area its edges changed in
//!   ([`Painting::changed`]) taken from that application, not from an assumed body. The outline
//!   changes, so the object is written by what changed (`format`'s `PaintedEdit`, P1b-D3b: the
//!   entry and the outline's changed chunks, from `patch_of`, the builder `format::diff` uses
//!   too), whole (`ObjectReplace`, in parts past one record, P1b-D3a) only when no such patch is
//!   found; refused when it is staged past the session's edit limit ([`crate::EDIT_LIMIT`],
//!   [`crate::Session::with_edit_limit`]), every object the stroke writes counted together with
//!   the edit's header ([`crate::EditCost`]), as the worker counts it (`record_of`). Its rough
//!   edge and water line are derived ([`crate::schedule`]).
//!
//! A mark brush on land, or a land brush on marks, is refused with the reason.
//!
//! **Evaluated by the scheduler** ([`crate::schedule`]). A stroke sealed at pen-up is staged at
//! once with its ids and an empty placeholder (a new object is inserted empty, so the next stroke
//! can target it), and its stored result is computed by [`crate::Session::work`] on the workers, in
//! admission order, then published if it is still current: tagged by its transaction, its input's
//! revision, and the **object and revision it read** (the target as it stood beneath it, HP-13). A
//! commit waits for its stored result ([`crate::Session::commit_next`] computes it if no worker has
//! yet); [`crate::Session::commit_ready`] commits only what is ready. `brush.stroke` (the CLI and
//! MCP) computes it on arrival.
//!
//! **The worker tail of a land stroke (P1-C2; CONCEPT §2.8, §9 item 2).** Every
//! [`StrokeOutput`] carries its [`StrokeOutput::revision`]. A land stroke's rough edge is
//! computed off the UI thread by `brush::region::tail::TailWorker` from the output's chain (the
//! stable vertices so far and the provisional tail) and the committed outline, and tagged
//! [`TailTag`] `(tx, revision)`. The session runs it first of all work ([`crate::Session::work`])
//! and keeps at most two of the open stroke's results, the one shown and the newest not shown
//! ([`crate::Session::open_tail`]): a result for a revision at or below the one shown is dropped,
//! and each frame draws the newest result at or below its own revision with the smooth tip
//! (`brush::region::tail::Tip`) over it. A result of another transaction (a continuation, a
//! cancelled stroke), or computed over an outline that has changed beneath the stroke since, is
//! dropped, and a change of that outline makes the newest revision due again. Workers are
//! interchangeable: a result depends on the revision's input only, so one worker or many give
//! the same.
//!
//! **Sealed strokes on disk (P1b-D1).** With a recovery folder, a stroke's recovery envelope (its
//! samples and everything its re-application needs, `format::StrokeRecovery`) is journalled at
//! its seal, off the pen's path, and settled by its commit (a patch group like any edit),
//! its withdrawal or its failure; a crash in between loses nothing, and the next recovery offers it
//! (Restore or Discard, [`crate::Session::recovered_strokes`]); a whole `brush.stroke` request is
//! journalled the same way at its admission. An open stroke's input is not journalled: saving
//! leaves it open, and a close waits for its pen-up or "Close anyway".

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use fantasymapcraft_base::{Explain, Limits, Message, Mu, ObjectId, Sample, Seed, TxId};
use fantasymapcraft_brush::hand::{self as adapter, MouseOutTaper};
use fantasymapcraft_brush::{BodyBudget, ChainVertex, Evaluator, IncrementalChain, Spine};
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_brush_model::recipe::Kind;
use fantasymapcraft_brush_model::ribbon::{MAX_KNOTS_PER_PART, MAX_SAMPLES};
use fantasymapcraft_brush_model::{BrushRef, Device, Entry, EntryContent, Knot, Mode, Outline, Overrides, Painted, Part, Recipe, Ribbon};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::{CoreKind, LayerId, LayerNode, Map, Object, PaintedKind, Payload, PayloadKind};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{Pack, PackKey, resolve_brush};
use fantasymapcraft_region::{Applied, RegionBudget, apply_polygon, stack_apply, stack_apply_in};
use fantasymapcraft_stroke::{HAND_VERSION, Hand, Point};
use serde_json::Value;

use crate::error::ToolError;
use crate::tx::{Authority, core_of_object};

pub(crate) mod deep;
mod edit;
mod pen;
mod settle;
mod staging;

pub use deep::EditProgress;

pub use edit::{EntryContext, EntryEdit, EntryEdited, brush_recipe, edit_entry, edit_entry_in, entry_body, entry_key};
pub(crate) use edit::{keyed, replay_vectors};
pub use settle::{SettleReport, StackSettled, settle_stack};

pub(crate) use staging::stage;

/// Why a stroke through all land is refused on land that is hidden: the land it names is one a person sees.
pub const HIDDEN_LAND: &str = "This land is hidden, so nothing is taken away from it. Show it, or paint on land that is shown.";
/// The most distinct sample times in one stroke (see the [module](self) docs).
pub const STROKE_SAMPLE_LIMIT: u64 = MAX_SAMPLES - 1;
/// The most samples one stroke keeps, repeated times included: a device may report one time more
/// than once, so a gesture that reaches this many before [`STROKE_SAMPLE_LIMIT`] distinct times
/// continues as a new stroke too, and every stroke's samples fit one recovery envelope
/// (`format::StrokeRecovery`).
pub const STROKE_REPORT_LIMIT: usize = fantasymapcraft_format::patch::MAX_RECOVERY_SAMPLES;
/// What a gesture past [`STROKE_SAMPLE_LIMIT`] says.
pub const CONTINUED: &str = "Long stroke continued as a new stroke.";
/// What the last part of a long stroke says that the backlog has no room to continue.
pub const ENDED_EARLY: &str = "The stroke ends here: the disk is not keeping up, and too many strokes wait to be saved.";
/// What a mark group is named when a stroke makes one.
pub const MARKS_NAME: &str = "Marks";
/// What a land object is named when a stroke makes one.
pub const LAND_NAME: &str = "Land";
/// Why a mark brush cannot paint land.
pub const LAND_NEEDS_LAND_BRUSH: &str = "This brush paints marks, not land: paint land with a land brush.";
/// Why a stroke onto a land object at its budget (`brush_model::painted::MAX_ENTRIES`, 4,096) is
/// refused (D22: never silently): the object's settle had not run, or did not fit.
pub const STACK_FULL: &str =
    "This land object holds the most strokes one can (4096), so no stroke is added: settle its older strokes first (`painted.settle`), which keeps their look.";
/// Why a land brush cannot paint marks.
pub const MARKS_NEED_MARK_BRUSH: &str = "This brush paints land, not marks: paint it onto land or a new land object.";

/// Where a stroke goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeTarget {
    /// An existing painted object.
    Object(ObjectId),
    /// An existing painted region (land) and every other of its core layer that the stroke crosses, those locked or hidden left
    /// as they are, which is said: a stroke that takes away (`Mode::Remove`), one undo step. The one named is written only where
    /// the stroke changes it, or nothing at all.
    Through(ObjectId),
    /// As [`StrokeTarget::Through`], of the user layer the one named lies in alone.
    Within(ObjectId),
    /// A new painted object of `kind` in core layer `core`: in user layer `layer`, or the one the
    /// core layer adds to.
    New { kind: PaintedKind, core: CoreKind, layer: Option<LayerId> },
}

impl StrokeTarget {
    /// The existing object it names; `None` for a new one.
    pub fn object(self) -> Option<ObjectId> {
        match self {
            StrokeTarget::Object(id) | StrokeTarget::Through(id) | StrokeTarget::Within(id) => Some(id),
            StrokeTarget::New { .. } => None,
        }
    }

    /// Whether it goes through several pieces of land, of which it is named for one.
    pub(crate) fn is_through(self) -> bool {
        matches!(self, StrokeTarget::Through(_) | StrokeTarget::Within(_))
    }
}

/// What a stroke is begun with: everything but its samples.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStart {
    pub target: StrokeTarget,
    pub brush: BrushRef,
    pub mode: Mode,
    pub device: Device,
    /// The seed; the transaction's seed (from the map seed and the `TxId`) when absent.
    pub seed: Option<Seed>,
    /// How strong the brush's rough edge is, 0 to `MAX_ROUGHNESS`; the brush's own (1) when absent.
    /// Past 1 for a region only.
    pub roughness: Option<f64>,
}

impl StrokeStart {
    /// The settings over its brush's that its ribbon stores: every preview of it is made with them.
    pub(crate) fn overrides(&self) -> Overrides {
        Overrides { roughness: self.roughness, ..Overrides::default() }
    }
}

/// A sealed stroke's conditioned input: what its stored result is computed from, again on every
/// rebase.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SealedInput {
    pub draw_scale: f64,
    pub knots: Arc<Vec<Knot>>,
}

/// How a sealed stroke's stored result is computed (see the [module](self) docs).
#[derive(Clone, Debug)]
pub(crate) enum Eval {
    /// When it is staged: `brush.stroke`'s route, the whole input on arrival.
    Inline,
    /// By the scheduler: the result once it is in, used for as long as the target it read stands.
    Deferred(Option<Arc<Evaluated>>),
}

/// A stored result the scheduler computed, with the target object as it read it.
#[derive(Clone, Debug)]
pub(crate) struct Evaluated {
    pub before: Option<Arc<Object>>,
    pub painting: Painting,
    /// For land, the bytes of the records staging writes for it ([`record_of`]: the chunk patch of
    /// what changed, or the stack whole; counted on the worker, up to just past
    /// [`crate::EDIT_LIMIT`]; checked against the session's limit when staged); 0 for marks, which
    /// append small entries.
    pub record: usize,
    /// The other objects the stroke writes ([`StrokeEvaluator::also`]), in id order, each with
    /// what it read, its stored result and its record's bytes.
    pub others: Vec<OtherPainting>,
    /// What its bodies were made from besides the ribbon (`edit::body_context`: its brush recipe,
    /// the map's smallest feature and limits, `brush`'s algorithm version), from the moment it was
    /// evaluated: staging takes the result only under the same, and keys its checkpoint by it
    /// (review of D146 PR 3, P1).
    pub context: [u8; 32],
}

/// One other object's stored result ([`StrokeEvaluator::also`]).
#[derive(Clone, Debug)]
pub(crate) struct OtherPainting {
    pub before: Arc<Object>,
    pub painting: Painting,
    pub record: usize,
}

/// Another object a stroke writes besides its target (one gesture over several objects, HP-13
/// F4): the object as the stroke reads it, and the ribbon it is painted with there (the stroke's,
/// under an entry id of its own, derived from the stroke's).
#[derive(Clone, Debug)]
pub(crate) struct Other {
    pub kind: PaintedKind,
    pub before: Arc<Object>,
    pub ribbon: Ribbon,
}

/// Whether results that read `read` (each object's state, in id order) still hold for the objects
/// as they stand `now` ([`same_target`] for each, the same objects).
pub(crate) fn same_others(read: &[Arc<Object>], now: &[Arc<Object>]) -> bool {
    read.len() == now.len() && read.iter().zip(now).all(|(a, b)| a.id() == b.id() && same_target(Some(a), Some(b)))
}

/// Whether a result that read target `read` still holds for the target as it stands, `now`: the
/// same object revision, or the same content (a rebase that applied the same patches again).
pub(crate) fn same_target(read: Option<&Arc<Object>>, now: Option<&Arc<Object>>) -> bool {
    match (read, now) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.generation() == b.generation() || a.content() == b.content(),
        _ => false,
    }
}

/// A stroke transaction's input, as the session keeps it.
#[derive(Clone, Debug)]
pub(crate) struct StrokeJob {
    pub start: StrokeStart,
    /// `None` while the stroke is open.
    pub sealed: Option<SealedInput>,
    /// Said with its outcome (a continued stroke).
    pub notices: Vec<Message>,
    pub eval: Eval,
}

impl StrokeJob {
    pub(crate) fn is_open(&self) -> bool {
        self.sealed.is_none()
    }
}

/// A sealed stroke waiting for its stored result: everything its evaluation reads, the
/// scheduler's job ([`crate::schedule`]).
#[derive(Clone, Debug)]
pub(crate) struct Awaiting {
    /// The object it paints (for a new one, the id it was given).
    pub object: ObjectId,
    pub kind: PaintedKind,
    /// The target as the stroke reads it: `None` for a new object.
    pub before: Option<Arc<Object>>,
    pub ribbon: Ribbon,
    pub recipe: Recipe,
    pub limits: Limits,
    pub min_feature: Mu,
    /// The other objects it writes, in id order ([`StrokeEvaluator::also`], [`StrokeTarget::Through`]).
    pub others: Vec<Other>,
}

impl Awaiting {
    /// Every object it paints: its target, then the others.
    pub(crate) fn objects(&self) -> impl Iterator<Item = ObjectId> + '_ {
        std::iter::once(self.object).chain(self.others.iter().map(|o| o.before.id()))
    }

    /// Whether a result computed from `read` holds for this: the same target and other objects,
    /// each as it read them.
    pub(crate) fn same_reads(&self, read: &Awaiting) -> bool {
        let objects = |a: &Awaiting| a.others.iter().map(|o| Arc::clone(&o.before)).collect::<Vec<_>>();
        same_target(self.before.as_ref(), read.before.as_ref()) && same_others(&objects(self), &objects(read))
    }

    /// The stored result: a pure function of what this holds, so any worker gives the same.
    /// `cells`, a cell index of a version of the target's outline, is used for the target and then
    /// describes its result's outline ([`StrokeEvaluator::paint_in`]); it is the same result.
    pub(crate) fn evaluate(&self, evaluator: &dyn StrokeEvaluator, cells: &mut Option<OutlineCells>) -> Result<Evaluated, ToolError> {
        let cx = StrokeContext {
            recipe: &self.recipe,
            device: self.ribbon.device,
            draw_scale: self.ribbon.draw_scale,
            limits: self.limits,
            min_feature: self.min_feature,
            overrides: self.ribbon.overrides.clone(),
        };
        let before = self.before.as_deref().and_then(painted_of);
        let painting = evaluator.paint_in(self.kind, before, self.ribbon.clone(), &cx, cells)?;
        let record = record_of(self.kind, self.before.as_deref(), &painting);
        let others = self
            .others
            .iter()
            .map(|o| {
                let before = painted_of(&o.before).ok_or(ToolError::internal("A stroke read another object that is not painted."))?;
                let painting = evaluator.paint_also(o.kind, before, o.ribbon.clone(), &cx)?;
                Ok(OtherPainting { before: Arc::clone(&o.before), record: record_of(o.kind, Some(&o.before), &painting), painting })
            })
            .collect::<Result<Vec<_>, ToolError>>()?;
        let context = edit::body_context(Some(&self.recipe), self.min_feature, &self.limits)?;
        Ok(Evaluated { before: self.before.clone(), painting, record, others, context })
    }
}

/// What a pending edit waits for before it can commit: a sealed stroke's stored result, or a deep
/// edit's replay ([`deep`], P1b-T3). The scheduler computes either in admission order, and the
/// commit itself when no worker has.
#[derive(Clone, Debug)]
pub(crate) enum Waiting {
    Stroke(Box<Awaiting>),
    Deep(Box<deep::DeepAwaiting>),
}

/// What a waiting edit's computation gave.
#[derive(Clone, Debug)]
pub(crate) enum Evaluation {
    Stroke(Box<Evaluated>),
    Deep(Box<deep::DeepDone>),
    /// A deep edit past its estimate, to wait again with this reservation (`deep`).
    Restage {
        max_bytes: u64,
        bounds: u64,
        needed: u64,
    },
}

impl Waiting {
    /// Every object it writes.
    pub(crate) fn objects(&self) -> Vec<ObjectId> {
        match self {
            Waiting::Stroke(a) => a.objects().collect(),
            Waiting::Deep(d) => vec![d.object],
        }
    }

    /// Whether a result computed from `read` holds for this.
    pub(crate) fn same_reads(&self, read: &Waiting) -> bool {
        match (self, read) {
            (Waiting::Stroke(a), Waiting::Stroke(b)) => a.same_reads(b),
            (Waiting::Deep(a), Waiting::Deep(b)) => a.same_reads(b),
            _ => false,
        }
    }

    /// Its computation: a pure function of what it holds; `cells` as [`Awaiting::evaluate`] or
    /// [`deep::DeepAwaiting::evaluate`] takes them, a deep edit's replay also stopped by `stop`
    /// (its engine batch's cancel; a stroke's has no step to stop at).
    pub(crate) fn evaluate(&self, evaluator: &dyn StrokeEvaluator, cells: &mut Option<OutlineCells>, stop: &CancelToken) -> Result<Evaluation, ToolError> {
        match self {
            Waiting::Stroke(a) => a.evaluate(evaluator, cells).map(|e| Evaluation::Stroke(Box::new(e))),
            Waiting::Deep(d) => d.evaluate(cells, stop).map(|e| match e {
                deep::DeepOutcome::Done(done) => Evaluation::Deep(done),
                deep::DeepOutcome::Restage { max_bytes, bounds, needed } => Evaluation::Restage { max_bytes, bounds, needed },
            }),
        }
    }

    /// Whether `result`, computed from this, was stopped by its engine batch's cancel (`stop`), not
    /// by a deep edit's own Cancel ([`deep::DeepAwaiting::stopped_by`]); never for a stroke.
    pub(crate) fn stopped_by(&self, result: &Result<Evaluation, ToolError>, stop: bool) -> bool {
        match self {
            Waiting::Stroke(_) => false,
            Waiting::Deep(d) => d.stopped_by(result, stop),
        }
    }

    /// A deep edit's progress and Cancel; `None` for a stroke.
    pub(crate) fn progress(&self) -> Option<&Arc<EditProgress>> {
        match self {
            Waiting::Stroke(_) => None,
            Waiting::Deep(d) => Some(&d.progress),
        }
    }
}

/// The bytes of a painted object's record (see [`Evaluated::record`]): the patch staging writes
/// for it ([`patch_of`], the same builder), or its stack whole, with room for the patch around it,
/// for a new object or one written whole.
pub(crate) fn record_of(kind: PaintedKind, before: Option<&Object>, painting: &Painting) -> usize {
    match kind {
        PaintedKind::Region => match before.and_then(|o| patch_of(o, &painting.painted)) {
            Some(patch) => record_bytes(&patch, crate::EDIT_LIMIT),
            None => record_bytes(&painting.painted, crate::EDIT_LIMIT).saturating_add(RECORD_ENVELOPE),
        },
        PaintedKind::MarkGroup => 0,
    }
}

/// The patch that changes painted object `before`'s stack to `painted` in place, by what changed
/// (`format::painted_patch`, the one builder of staging, the worker's count and undo); `None` when
/// `before` is not painted or no such patch is found, and the object is written whole.
pub(crate) fn patch_of(before: &Object, painted: &Painted) -> Option<Patch> {
    let old = painted_of(before)?;
    fantasymapcraft_format::painted_patch(before.id(), old, painted, &mut fantasymapcraft_brush_model::outline::DeltaWork::default())
}

/// The painted stack of `object`, if it is painted.
pub(crate) fn painted_of(object: &Object) -> Option<&Painted> {
    match object.payload() {
        Payload::Painted { painted, .. } => Some(painted),
        _ => None,
    }
}

/// What an evaluator is given besides the knots.
pub struct StrokeContext<'a> {
    pub recipe: &'a Recipe,
    pub device: Device,
    /// Map units per screen pixel at the first sample.
    pub draw_scale: f64,
    pub limits: Limits,
    /// The map's smallest feature size.
    pub min_feature: Mu,
    /// The stroke's own settings over its brush's, as its ribbon stores them.
    pub overrides: Overrides,
}

impl StrokeContext<'_> {
    /// The Hand's out-taper of a mouse or touch ribbon, from the recipe and the ribbon alone.
    pub fn out_taper(&self) -> Option<MouseOutTaper> {
        let device = adapter::device(self.device);
        let params = adapter::hand_params(&self.recipe.hand, device, self.draw_scale, |_| {});
        MouseOutTaper::new(&params, device, self.draw_scale)
    }
}

/// A stroke's stored result: the painted stack with the ribbon added, where it lies, and where
/// the stored outline's edges changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Painting {
    pub painted: Painted,
    /// Where the stroke lies: its body's bounds (for land, grown by the stack rule's snap
    /// tolerance: `brush::region::Applied::dirty`).
    pub bounds: Option<GridRect>,
    /// Where what is derived from the object must be redone: for land, the bounds of every
    /// outline edge the entry added, removed or gave other owners (`Applied::changed`, from the
    /// entry's own application, HP-13); for marks, the body's bounds. `None` when nothing changed.
    pub changed: Option<GridRect>,
    /// For land, the body the new entry applied, with the budget of its boolean: the session's
    /// prefix checkpoints take the committed outline as the top one with it (P1b-O5b,
    /// `region::Checkpoints::appended`). `None` for marks.
    pub body: Option<(Arc<MultiPolygon>, RegionBudget)>,
}

/// How strokes are evaluated: the wet chain while the pen is down and the stored result at seal.
/// One trait, so the evaluators can be replaced without touching the session.
pub trait StrokeEvaluator: fmt::Debug + Send + Sync {
    /// The algorithm versions a result depends on, by name (the Hand's and `brush`'s).
    fn versions(&self) -> Vec<(&'static str, u32)>;
    /// A growing stroke's chain for the wet pass, fed final knots as they come (`brush`'s
    /// [`IncrementalChain`]: the cost of a call follows the new knots).
    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError>;
    /// The stack `before` (none for a new object) of a painted object of `kind` with `ribbon`
    /// added: the stored result. A pure function of its arguments (the scheduler runs it on any
    /// worker).
    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError>;
    /// [`StrokeEvaluator::paint`] with `cells`, a cell index of some version of the target's
    /// outline (P1b-M1c): a land stroke may then be applied in the cells it touches, giving the
    /// same result, and leave `cells` describing the result's outline (or `None`, when it could not
    /// use them). By default, `paint`, with `cells` left as they are.
    fn paint_in(
        &self,
        kind: PaintedKind,
        before: Option<&Painted>,
        ribbon: Ribbon,
        cx: &StrokeContext<'_>,
        cells: &mut Option<OutlineCells>,
    ) -> Result<Painting, ToolError> {
        let _ = cells;
        self.paint(kind, before, ribbon, cx)
    }
    /// The painted objects besides its target that a stroke with `ribbon` on `target` (`None`: a
    /// new object) also reads and writes, chosen from `map`, the view beneath it: one gesture over
    /// several objects (a group shove, HP-13 F4). A pure function of its arguments, so a stroke
    /// restored from its recovery envelope writes the same objects.
    ///
    /// `None` (the default; every brush today): it paints its target alone, whatever the map
    /// holds. `Some`, even empty: the choice was made from `map`, so the stroke **reads the whole
    /// map** (conservatively, until a discovery reports finer reads): any change beneath it makes
    /// a rebase stage it again and choose afresh, never re-apply the objects it chose before.
    fn also(&self, _target: Option<ObjectId>, _ribbon: &Ribbon, _map: &Map) -> Option<Vec<ObjectId>> {
        None
    }
    /// The stack `before` of another object of `kind` the stroke writes ([`StrokeEvaluator::also`])
    /// after the stroke; `ribbon` is the stroke's under that object's own entry id. By default as
    /// [`StrokeEvaluator::paint`] paints a target.
    fn paint_also(&self, kind: PaintedKind, before: &Painted, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        self.paint(kind, Some(before), ribbon, cx)
    }
}

/// The evaluator (P1-8): marks with their dry body checked, land through the region stack (see
/// the [module](self) docs).
#[derive(Clone, Copy, Debug, Default)]
pub struct BrushEvaluator;

/// The bounds of the body of `r` painted with `recipe`, made where it was drawn and moved with it
/// ([`fantasymapcraft_brush::ribbon_body`]) without making the body: its discs', of which the body
/// is the hull, to a quantum. `None` where no body can be made.
pub(crate) fn body_bounds(r: &Ribbon, recipe: &Recipe, min_feature: Mu) -> Option<GridRect> {
    bounds_of(&discs(r, recipe, min_feature)?)
}

/// The discs `r`'s body is the hull of, each to the next, as [`body_bounds`] takes them: where each lies and its radius, in quanta.
pub(super) fn discs(r: &Ribbon, recipe: &Recipe, min_feature: Mu) -> Option<Vec<(GridPoint, i64)>> {
    let evaluator = Evaluator::new(recipe, r.draw_scale, &r.overrides, min_feature).ok()?;
    let spine = Spine::of_ribbon(r, evaluator.tolerance(), BodyBudget::of(&recipe.budget).max_chain_vertices, &Limits::widest()).ok()?;
    let [dx, dy] = r.overrides.moved;
    // Without the Hand's end taper, which only narrows.
    let disc = |v: &ChainVertex| (GridPoint::new(v.pos.x + dx, v.pos.y + dy), v.radius.ceil() as i64 + 1);
    Some(evaluator.chain(&spine, None).ok()?.vertices.iter().map(disc).collect())
}

/// The bounds of `discs`.
pub(super) fn bounds_of(discs: &[(GridPoint, i64)]) -> Option<GridRect> {
    let at = |p: GridPoint, by: i64| GridPoint::new(p.x + by, p.y + by);
    discs.iter().map(|&(p, r)| GridRect::new(at(p, -r), at(p, r))).reduce(GridRect::union)
}

/// [`crate::Tx::painted_extent`], on a map of `limit` quanta each way, with each stroke's bounds
/// as `bounds_of` gives them.
pub(crate) fn extent(painted: &Painted, limit: i64, bounds_of: impl Fn(&Ribbon) -> Option<GridRect>) -> Option<GridRect> {
    // Its body was made on this map, so what the bounds round up past the edge is not there.
    let on_map = |p: GridPoint| GridPoint::new(p.x.clamp(-limit, limit), p.y.clamp(-limit, limit));
    let body = |e: &Entry| if let EntryContent::Ribbon(r) = e.content() { bounds_of(r).map(|b| GridRect::new(on_map(b.min()), on_map(b.max()))) } else { None };
    painted.extent().into_iter().chain(painted.entries.iter().filter_map(body)).reduce(GridRect::union)
}

fn brush_error(e: &fantasymapcraft_brush::BrushError) -> ToolError {
    ToolError::from_explain(e)
}

impl StrokeEvaluator for BrushEvaluator {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        vec![("hand", HAND_VERSION), ("brush", fantasymapcraft_brush::ALGORITHM_VERSION)]
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        let evaluator = Evaluator::new(cx.recipe, cx.draw_scale, &cx.overrides, cx.min_feature).map_err(|e| brush_error(&e))?;
        let budget = BodyBudget::of(&cx.recipe.budget);
        let spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &cx.limits).map_err(|e| brush_error(&e))?;
        Ok(IncrementalChain::new(evaluator, spine))
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        self.paint_in(kind, before, ribbon, cx, &mut None)
    }

    /// A land stroke with `cells` is applied in the cells its body touches
    /// (`region::stack_apply_in`, the whole ring's result since #263), after the index is carried to
    /// the outline beneath the stroke (what differs); without them, over the whole ring
    /// (`region::stack_apply`). An index that cannot be carried or used is dropped.
    fn paint_in(
        &self,
        kind: PaintedKind,
        before: Option<&Painted>,
        ribbon: Ribbon,
        cx: &StrokeContext<'_>,
        cells: &mut Option<OutlineCells>,
    ) -> Result<Painting, ToolError> {
        check_brush(kind, cx.recipe)?;
        let mut painted = before.cloned().unwrap_or(Painted { base: None, entries: Vec::new(), outline: Outline::empty() });
        match kind {
            PaintedKind::MarkGroup => {
                let taper = cx.out_taper();
                let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
                let body = fantasymapcraft_brush::ribbon_body(&ribbon, cx.recipe, cx.min_feature, out.as_ref(), &cx.limits, &BodyBudget::of(&cx.recipe.budget))
                    .map_err(|e| brush_error(&e))?;
                painted.entries.push(Entry::ribbon(ribbon).map_err(|e| ToolError::from_explain(&e))?);
                let bounds = body.bounds();
                Ok(Painting { painted, bounds, changed: bounds, body: None })
            }
            PaintedKind::Region => {
                let entry = Entry::ribbon(ribbon).map_err(|e| ToolError::from_explain(&e))?;
                let (body, budget) = entry_body_with(&entry, Some(cx.recipe), cx.min_feature, &cx.limits)?;
                if cells.as_mut().is_some_and(|c| c.carry(&painted.outline).is_err()) {
                    *cells = None;
                }
                let applied = match cells.as_mut() {
                    Some(c) => stack_apply_in(c, &body, entry.mode(), entry.id(), &cx.limits, &budget).map(|(a, _)| a),
                    None => stack_apply(&painted.outline, &body, entry.mode(), entry.id(), &cx.limits, &budget),
                };
                let applied = applied.map_err(|e| {
                    *cells = None;
                    brush_error(&e)
                })?;
                painted.entries.push(entry);
                painted.outline = applied.outline;
                Ok(Painting { painted, bounds: applied.dirty, changed: applied.changed, body: Some((Arc::new(body), budget)) })
            }
        }
    }
}

/// One stack entry applied on top of a land object's stored `outline` by the stack rule,
/// dispatched on the entry's kind: a ribbon with its dry body (`recipe` is its brush), a polygon
/// fill with its polygon. A new kind of entry (a `Warp`, HP-13) adds an arm here, with its dirty
/// area from its own application, not from an assumed body. A mouse or touch ribbon has its
/// recipe's out-taper, as `derive` draws it.
pub fn apply_entry(outline: &Outline, entry: &Entry, recipe: Option<&Recipe>, min_feature: Mu, limits: &Limits) -> Result<Applied, ToolError> {
    match &**entry {
        EntryContent::Ribbon(_) => {
            let (body, budget) = entry_body_with(entry, recipe, min_feature, limits)?;
            stack_apply(outline, &body, entry.mode(), entry.id(), limits, &budget).map_err(|e| brush_error(&e))
        }
        EntryContent::Polygon(p) => apply_polygon(outline, p, limits, &RegionBudget::default()).map_err(|e| brush_error(&e)),
    }
}

/// A ribbon entry's body with its brush `recipe`, or a polygon fill's polygon, and its boolean's
/// budget: what [`apply_entry`] applies (and a deep edit's replay, [`edit_entry`]).
fn entry_body_with(entry: &Entry, recipe: Option<&Recipe>, min_feature: Mu, limits: &Limits) -> Result<(MultiPolygon, RegionBudget), ToolError> {
    match &**entry {
        EntryContent::Ribbon(r) => {
            edit::ribbon_body_of(r, recipe.ok_or(ToolError::internal("A ribbon was applied without its brush."))?, min_feature, limits, u64::MAX)
        }
        EntryContent::Polygon(p) => Ok((p.body.clone(), RegionBudget::default())),
    }
}

/// Refuses a brush that does not paint `kind`.
fn check_brush(kind: PaintedKind, recipe: &Recipe) -> Result<(), ToolError> {
    match (kind, recipe.kind) {
        (PaintedKind::MarkGroup, Kind::Mark) | (PaintedKind::Region, Kind::Region) => Ok(()),
        (PaintedKind::Region, _) => Err(refused(LAND_NEEDS_LAND_BRUSH)),
        (PaintedKind::MarkGroup, Kind::Region) => Err(refused(MARKS_NEED_MARK_BRUSH)),
        (PaintedKind::MarkGroup, _) => Err(refused("This brush paints neither marks nor land, and only those can be painted with a brush yet.")),
    }
}

fn refused(what: &'static str) -> ToolError {
    ToolError::Failed(Message::new(what))
}

/// The recipe `brush` names, as `pack::resolve_brush` finds it in `packs` beside the map's
/// `pinned` packs (`derive::pinned_packs`): every consumer finds a brush this way (CO2 plan
/// §2.1). Refused, with why, when no pack has it at its version or the candidate packs define it
/// differently.
pub(crate) fn recipe<'a>(packs: &'a [Arc<Pack>], pinned: &[PackKey], brush: &BrushRef) -> Result<&'a Recipe, ToolError> {
    resolve_brush(pinned, packs, brush).map_err(|why| ToolError::Failed(why.message()))
}

/// As [`recipe`], for a new stroke on `map`: refused where only a pack it takes nothing more from has the brush
/// ([`crate::looks::left_behind`]).
pub(crate) fn new_recipe<'a>(map: &Map, packs: &'a [Arc<Pack>], brush: &BrushRef) -> Result<&'a Recipe, ToolError> {
    let (recipe, pack) =
        fantasymapcraft_pack::resolve_brush_source(&fantasymapcraft_derive::pinned_packs(map), packs, brush).map_err(|why| ToolError::Failed(why.message()))?;
    if crate::looks::left_behind(map, pack.manifest().id.as_str()) {
        return Err(crate::looks::brush_left_behind(map, packs, brush.id.as_str()));
    }
    Ok(recipe)
}

/// The painted kind a stroke paints, and the object's stack before it: refused for a target that
/// is missing or not painted, for a core layer that does not take the kind, and for a brush that
/// does not paint it.
fn resolve<'a>(map: &'a Map, start: &StrokeStart, recipe: &Recipe) -> Result<(PaintedKind, Option<&'a Painted>), ToolError> {
    let (kind, before) = match start.target {
        StrokeTarget::Object(id) | StrokeTarget::Through(id) | StrokeTarget::Within(id) => {
            let object = map.object(id).ok_or(crate::invalid!("target", "is not an object of this map"))?;
            match object.payload() {
                Payload::Painted { kind: PaintedKind::Region, painted }
                    if u64::try_from(painted.entries.len()).is_ok_and(|n| n >= fantasymapcraft_brush_model::painted::MAX_ENTRIES) =>
                {
                    return Err(refused(STACK_FULL));
                }
                Payload::Painted { kind, painted } => (*kind, Some(painted)),
                _ => return Err(crate::invalid!("target", "is not a painted object")),
            }
        }
        StrokeTarget::New { kind, core, .. } => {
            if map.layer(core).is_none() {
                return Err(crate::invalid!("new.core", "is not a core layer of this map"));
            }
            match kind {
                PaintedKind::MarkGroup if !core.accepts(PayloadKind::PaintedMarks) => {
                    return Err(crate::invalid!("new.core", "does not take painted marks"));
                }
                PaintedKind::Region if !core.accepts(PayloadKind::PaintedRegion) => {
                    return Err(crate::invalid!("new.core", "does not take painted regions"));
                }
                _ => {}
            }
            (kind, None)
        }
    };
    check_brush(kind, recipe)?;
    if start.target.is_through() && (kind != PaintedKind::Region || start.mode != Mode::Remove) {
        return Err(crate::invalid!("through", "is for a stroke that takes away (`mode` remove) from land"));
    }
    let strongest = if kind == PaintedKind::Region { fantasymapcraft_brush_model::ribbon::MAX_ROUGHNESS } else { 1.0 };
    if let StrokeTarget::Through(id) | StrokeTarget::Within(id) = start.target
        && core_of_object(map, id).is_some_and(|core| !crate::tx::shown(map, core, id))
    {
        return Err(refused(HIDDEN_LAND));
    }
    if start.roughness.is_some_and(|r| !(0.0..=strongest).contains(&r)) {
        return Err(crate::invalid!("roughness", "must be a finite number from 0 to 4, or to 1 for a brush that does not paint land"));
    }
    Ok((kind, before))
}

/// The painted regions of core layer `core` of `map`, with their stacks, in layer order.
pub(crate) fn regions(map: &Map, core: CoreKind) -> impl Iterator<Item = (&Arc<Object>, &Painted)> {
    regions_in(map, core).map(|(_, o, painted)| (o, painted))
}

/// [`regions`], each with the node that holds it.
pub(crate) fn regions_in(map: &Map, core: CoreKind) -> impl Iterator<Item = (&LayerNode, &Arc<Object>, &Painted)> {
    let held = map.layer(core).into_iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects().iter().map(move |id| (n, id)));
    held.filter_map(|(n, &id)| match map.object(id).map(|o| (o, o.payload())) {
        Some((o, Payload::Painted { kind: PaintedKind::Region, painted })) => Some((n, o, painted)),
        _ => None,
    })
}

/// The most pairs of an edge and a piece of the stroke [`meets`] looks at.
const MEETS_PAIRS: u64 = 1 << 22;

/// Whether the body `discs` sweep (each to the next) meets the land in `outline`: an edge of it lies within the stroke's reach, or the
/// whole stroke lies inside. Past [`MEETS_PAIRS`] it is taken to, for its bounds do.
fn meets(outline: &Outline, discs: &[(GridPoint, i64)]) -> bool {
    let Some(&(first, _)) = discs.first() else { return false };
    if inside(outline, first) {
        return true;
    }
    // Stretches of the stroke with their bounds, and then the edges that come near one of them.
    const STRETCH: usize = 16;
    let stretches: Vec<_> =
        (0..discs.len()).step_by(STRETCH).filter_map(|i| discs.get(i..discs.len().min(i + STRETCH + 1)).and_then(|s| bounds_of(s).map(|b| (s, b)))).collect();
    let mut pairs = 0u64;
    for (a, b) in outline.rings().flat_map(|r| r.edges()) {
        let edge = GridRect::new(GridPoint::new(a.x.min(b.x), a.y.min(b.y)), GridPoint::new(a.x.max(b.x), a.y.max(b.y)));
        pairs = pairs.saturating_add(stretches.len() as u64);
        for (s, _) in stretches.iter().filter(|(_, bounds)| bounds.intersects(&edge)) {
            pairs = pairs.saturating_add(s.len() as u64);
            let near = |(p, r): (GridPoint, i64), (q, t): (GridPoint, i64)| segment_distance(a, b, p, q) <= r.max(t) as f64;
            // The last disc stands alone too: a stroke of one place is a dot.
            if s.windows(2).any(|w| matches!(w, &[c, d] if near(c, d))) || s.last().is_some_and(|&d| near(d, d)) {
                return true;
            }
        }
        if pairs > MEETS_PAIRS {
            return true;
        }
    }
    false
}

/// The distance between the segments `a → b` and `p → q`, in quanta.
fn segment_distance(a: GridPoint, b: GridPoint, p: GridPoint, q: GridPoint) -> f64 {
    let side =
        |o: GridPoint, u: GridPoint, v: GridPoint| (i128::from(u.x - o.x) * i128::from(v.y - o.y) - i128::from(u.y - o.y) * i128::from(v.x - o.x)).signum();
    if side(p, q, a) * side(p, q, b) < 0 && side(a, b, p) * side(a, b, q) < 0 {
        return 0.0;
    }
    let to = |x: GridPoint, u: GridPoint, v: GridPoint| {
        let (ex, ey) = ((v.x - u.x) as f64, (v.y - u.y) as f64);
        let (px, py) = ((x.x - u.x) as f64, (x.y - u.y) as f64);
        let long = ex * ex + ey * ey;
        let t = if long > 0.0 { ((px * ex + py * ey) / long).clamp(0.0, 1.0) } else { 0.0 };
        let (dx, dy) = (px - t * ex, py - t * ey);
        (dx * dx + dy * dy).sqrt()
    };
    to(a, p, q).min(to(b, p, q)).min(to(p, a, b)).min(to(q, a, b))
}

/// Whether `p` lies inside `outline`: a ray to its right crosses its edges an odd number of times (rings do not cross).
fn inside(outline: &Outline, p: GridPoint) -> bool {
    let cross = |a: GridPoint, b: GridPoint| (i128::from(b.x - a.x) * i128::from(p.y - a.y)) - (i128::from(p.x - a.x) * i128::from(b.y - a.y));
    let mut odd = false;
    for (a, b) in outline.rings().flat_map(|r| r.edges()) {
        if (a.y > p.y) != (b.y > p.y) && (cross(a, b) > 0) == (b.y > a.y) {
            odd = !odd;
        }
    }
    odd
}

/// The knots as linked parts of at most `MAX_KNOTS_PER_PART`: one ribbon.
pub(crate) fn parts(knots: &[Knot]) -> Vec<Part> {
    knots.chunks(usize::try_from(MAX_KNOTS_PER_PART).unwrap_or(usize::MAX)).map(|c| Part { knots: c.to_vec() }).collect()
}

fn name_of(kind: PaintedKind) -> &'static str {
    match kind {
        PaintedKind::MarkGroup => MARKS_NAME,
        PaintedKind::Region => LAND_NAME,
    }
}

/// What a land object's record holds besides its painted stack, at most (its name, layer and ids
/// in the patch's text), counted with the stack on the worker.
const RECORD_ENVELOPE: usize = 4096;

/// The 8 bytes before a patch's text in its record (`format`'s magic and version).
const PATCH_HEADER: usize = 8;

/// Counts what is written, and stops the writer once past `limit`.
struct Counter {
    bytes: usize,
    limit: usize,
}

impl std::io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes = self.bytes.saturating_add(buf.len());
        if self.bytes > self.limit { Err(std::io::Error::other("over the record limit")) } else { Ok(buf.len()) }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The bytes of `value`'s records as `format` writes them (the patch's header included, and the
/// headers of its parts when it is past one record), counted without being kept; the count stops
/// just past `limit`.
pub(crate) fn record_bytes(value: &impl serde::Serialize, limit: usize) -> usize {
    let mut counter = Counter { bytes: PATCH_HEADER, limit };
    // A refused write is the counter stopping past the limit; any other failure counts as past
    // it too, so nothing unwritable is let through.
    let text = match serde_json::to_writer(&mut counter, value) {
        Ok(()) => counter.bytes,
        Err(_) => counter.bytes.max(limit.saturating_add(1)),
    };
    fantasymapcraft_format::parts::stored_len(text, fantasymapcraft_format::patch::MAX_PATCH_BYTES)
}

/// Refuses a stroke whose edit costs `bytes` bytes ([`crate::EditCost`]) past `limit` (see
/// [`crate::EDIT_LIMIT`]), with the reason.
pub(crate) fn check_record(bytes: usize, limit: usize) -> Result<(), ToolError> {
    if bytes <= limit {
        return Ok(());
    }
    let mib = fantasymapcraft_base::Arg::Number(((limit as f64) / f64::from(1u32 << 20) * 10.0).round() / 10.0);
    Err(ToolError::Failed(
        Message::new(
            "This object is too large to store in one edit: writing it would take more than {limit} MiB, the most one edit holds. Paint further land as a separate land object.",
        )
        .with("limit", mib),
    ))
}

/// The Hand of a stroke drawn with `recipe` on `device`, at the first sample's scale.
fn hand_for(recipe: &Recipe, device: Device, first: &Sample, limits: Limits) -> Result<Hand, ToolError> {
    let d = adapter::device(device);
    let params = adapter::hand_params(&recipe.hand, d, first.scale, |_| {});
    adapter::new_hand(&recipe.hand, params, d, limits).map_err(|e| ToolError::from_explain(&e))
}

/// An open stroke's Hand and wet chain, made at its first sample (the draw scale is that
/// sample's scale).
struct Conditioner {
    hand: Hand,
    first: Sample,
    chain: IncrementalChain,
    taper: Option<MouseOutTaper>,
}

/// Conditions a complete input (the CLI's and MCP's route): the same Hand the session runs, fed
/// in one batch, flushed. At most [`STROKE_SAMPLE_LIMIT`] distinct sample times.
pub(crate) fn condition(recipe: &Recipe, device: Device, samples: &[Sample], limits: Limits) -> Result<SealedInput, ToolError> {
    let first = samples.first().ok_or(crate::invalid!("input.samples", "must hold at least one sample"))?;
    let mut hand = hand_for(recipe, device, first, limits)?;
    let tail = hand.push(samples).map_err(|e| ToolError::from_explain(&e))?;
    let mut knots: Vec<Knot> = tail.final_knots.into_iter().map(adapter::knot).collect();
    knots.extend(hand.flush().into_iter().map(adapter::knot));
    Ok(SealedInput { draw_scale: first.scale, knots: Arc::new(knots) })
}

/// What one [`StrokeSession::push`] gives back: what happened, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeTail {
    /// The open stroke's transaction after the call (a new one after a continuation).
    pub tx: TxId,
    /// In order: the open stroke's output, or, for a batch that reached [`STROKE_SAMPLE_LIMIT`],
    /// each stroke's output followed by its [`StrokeEvent::Continued`], then the continuation's
    /// output (repeated for every limit the batch reached). The last event is always the open
    /// stroke's [`StrokeEvent::Grew`], or a [`StrokeEvent::Ended`]: then no stroke is open.
    pub events: Vec<StrokeEvent>,
}

impl StrokeTail {
    /// The open stroke's output in this call: the last event (`None` once the gesture ended).
    pub fn open(&self) -> Option<&StrokeOutput> {
        match self.events.last() {
            Some(StrokeEvent::Grew(o)) => Some(o),
            _ => None,
        }
    }

    /// The strokes sealed in this call because the gesture reached the limit, in order.
    pub fn continued(&self) -> impl Iterator<Item = (TxId, TxId, &Message)> {
        self.events.iter().filter_map(|e| match e {
            StrokeEvent::Continued { sealed, next, message, .. } => Some((*sealed, *next, message)),
            StrokeEvent::Grew(_) | StrokeEvent::Ended { .. } => None,
        })
    }
}

/// One step of a [`StrokeTail`].
#[derive(Clone, Debug, PartialEq)]
pub enum StrokeEvent {
    /// A stroke grew.
    Grew(StrokeOutput),
    /// Stroke `sealed` reached [`STROKE_SAMPLE_LIMIT`] and was sealed (waiting to commit, not
    /// success); `next` continues it from the sample it was sealed at. `chain` is `sealed`'s whole
    /// final wet chain, which its outputs' `stable` ranges index ([`StrokeSession::chain`] holds
    /// `next`'s from here on).
    Continued { sealed: TxId, next: TxId, message: Message, chain: Vec<ChainVertex> },
    /// Stroke `sealed` was sealed at the limit and nothing continues it: too many strokes wait for
    /// the disk ([`crate::Session::set_writes_apart`]). The gesture is over, the rest of the batch
    /// not drawn; `notices` say why. `chain` as for [`StrokeEvent::Continued`].
    Ended { sealed: TxId, notices: Vec<Message>, chain: Vec<ChainVertex> },
}

/// What a stroke's Hand and wet chain gave in one call.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeOutput {
    pub tx: TxId,
    /// The revision of the stroke's wet input this output is: 1 for the stroke's first call,
    /// raised by one with every call that feeds it (a continuation starts again at 1). A worker
    /// that computes from this output (the rough tail of a land stroke, `brush::region::tail`)
    /// tags its result with it, and the UI draws the newest result at or below the revision it
    /// displays ([`TailTag`]).
    pub revision: u64,
    /// Knots that became final in this call (for a stroke sealed in it, the flush's too).
    pub final_knots: Vec<Knot>,
    /// The knots after the final ones as they stand now (drawn wet, replaced by the next call's);
    /// none for a sealed stroke.
    pub provisional: Vec<Knot>,
    /// The predicted tip, in map units: none or one point, never stored.
    pub predicted: Vec<Point>,
    /// The chain's segments that became stable in this call ([`StrokeSession::chain`] holds every
    /// stable vertex of the open stroke; [`StrokeEvent::Continued`] a sealed one's): segment `i`
    /// joins stable vertices `i` and `i + 1`.
    pub stable: Range<usize>,
    /// The provisional tail of the chain, from the last stable vertex on, with the provisional
    /// knots: drawn wet, replaced by the next call's; none for a sealed stroke.
    pub tail: Vec<ChainVertex>,
}

/// What a worker's result for an open stroke is for (see the [module](self) docs): its
/// transaction and the [`StrokeOutput::revision`] of the input it was computed from. A result
/// whose transaction is not the open stroke's is dropped; one at or below the revision shown is
/// dropped too, never drawn over newer geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TailTag {
    pub tx: TxId,
    pub revision: u64,
}

/// A sealed stroke, staged and waiting to commit in admission order (not success).
#[derive(Clone, Debug, PartialEq)]
pub struct SealedStroke {
    pub tx: TxId,
    /// Its speculative result, with `"state": "sealed"`.
    pub value: Value,
    /// Its whole final wet chain (the Hand flushed and the chain finished, as
    /// [`StrokeEvent::Continued`] carries it), for the wet pass until its tiles dry.
    pub chain: Vec<ChainVertex>,
    /// The flattening tolerance τ of that chain, in map units.
    pub tolerance: Mu,
}

/// A stroke while the pen is down: the open transaction and its Hand (see the [module](self)
/// docs). It holds no borrow of the session, so the session admits other edits meanwhile; they
/// queue behind the stroke. Dropping it without [`StrokeSession::seal`] or
/// [`StrokeSession::cancel`] leaves the transaction open until the session is closed anyway.
pub struct StrokeSession {
    tx: TxId,
    start: StrokeStart,
    authority: Authority,
    recipe: Recipe,
    limits: Limits,
    min_feature: Mu,
    evaluator: Arc<dyn StrokeEvaluator>,
    conditioner: Option<Conditioner>,
    knots: Vec<Knot>,
    /// The samples the Hand has been fed so far, as they came: the recovery envelope's
    /// (`format::StrokeRecovery`), journalled at the seal.
    samples: Vec<Sample>,
    /// Distinct sample times so far, and the newest sample.
    times: u64,
    last: Option<Sample>,
    /// The calls that fed this stroke ([`StrokeOutput::revision`]).
    revision: u64,
    /// The stable chain vertices a land stroke's worker tail has been fed.
    fed: usize,
}

impl fmt::Debug for StrokeSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StrokeSession").field("tx", &self.tx).field("start", &self.start).field("knots", &self.knots.len()).finish_non_exhaustive()
    }
}
