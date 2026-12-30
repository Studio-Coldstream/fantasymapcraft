//! Deep edits of a land stroke (P1b-O5b; D66, D124): an entry below the top of a land object's
//! stack deleted, restyled or reshaped, as `region`'s exact ordered replay ([`edit_entry`]).
//!
//! **By kind.** Each entry of the stack becomes its stack operation as [`super::apply_entry`]
//! applies it on append: a ribbon its dry body (its brush from the packs, a mouse or touch
//! ribbon's out-taper) within its brush's boolean budget, a polygon fill its polygon
//! ([`entry_body`]). `region::deep_edit` folds them from the base or the highest valid prefix
//! checkpoint, so the result is the stack rebuilt, bit for bit, owner intervals included.
//!
//! **Restyles that keep the body** (a seed, edge terms, an override the body does not read) are
//! not replayed: the stored outline is kept, the same allocation, and the coast the entry owns is
//! reported as changed (its derived edge changes there). A restyle that changes the body (a size
//! override, another nib) is a geometry edit and is replayed.
//!
//! **Memory** (#271b): what the edit holds is charged against its reservation
//! ([`EntryContext::max_bytes`]); each body's union and each step's boolean is given what is left
//! of it and refused by its bound, by name, before it allocates. In a session the reservation is
//! an estimate, and a replay past it is staged again once with the need it met
//! (`stroke::deep`).
//!
//! **Work** goes through the engine's meter (`derive::Work`, D66): one step per stack operation
//! the replay applies, charged before it is applied, with progress after each and the meter's
//! cancel token honoured at every step. A cancellation, a budget overrun or a refusal changes
//! nothing: the caller's stack and checkpoints are as they were.
//!
//! **Checkpoints.** The caller holds the object's prefix checkpoints ([`Checkpoints`]); the session
//! keeps them per object (`crate::Tx::checkpoints`, `crate::Tx::keep_checkpoints`), fed by each
//! commit that appends a land stroke and by each deep edit, counted by address with its looks and
//! evicted before them. Before the replay, those whose key is not the key of the stack's own prefix
//! (an undo, a redo or another edit since) are dropped, so the replay starts from the highest one
//! that holds.
//!
//! **Keys and bodies** (D146 PR 3, F9 #299). An entry is keyed by what its body is a pure function
//! of, not by its body ([`entry_key`]: its content, its brush recipe, the map's smallest feature
//! and limits, `brush::ALGORITHM_VERSION`), so the stale checkpoints are dropped and the start is
//! chosen with no body made. Only the bodies the replay applies are made: those of the entries
//! from the start up and the replacement's; a restyle that keeps the body makes two, the entry's
//! old body and its new one. Keys live in memory only, with the checkpoints (D138).

use std::sync::Arc;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::BodyBudget;
use fantasymapcraft_brush::hand::MouseOutTaper;
use fantasymapcraft_brush_model::outline::OutlineCells;
use fantasymapcraft_brush_model::{BrushRef, Device, Entry, EntryContent, Outline, Painted, Recipe};
use fantasymapcraft_derive::{DeriveError, Work};
use fantasymapcraft_geom::{GeomError, GridRect, MultiPolygon};
use fantasymapcraft_pack::{Pack, PackKey};
use fantasymapcraft_region::{
    Checkpoints, Flow, KeyedEdit, KeyedOps, OpKey, RegionBudget, ReplayError, ReplayWork, StackKey, StackOp, deep_edit_keyed, prefix_keys, ribbon_entry_body,
};

use super::{brush_error, recipe};
use crate::error::ToolError;

/// What a deep edit does to the entry at its index (D66's three for land; reordering is later).
#[derive(Clone, Debug, PartialEq)]
pub enum EntryEdit {
    /// The entry is taken out of the stack.
    Delete,
    /// The entry is replaced by this one, with the same id and place: a restyle (brush, width,
    /// overrides, seed) or a reshape (its knots edited or part of it drawn again).
    Replace(Entry),
}

/// The result of [`edit_entry`].
#[derive(Clone, Debug)]
pub struct EntryEdited {
    /// The edited stack: its base, its entries (one taken out, or one replaced in place) and its
    /// stored outline, sharing every chunk of the outline before that came out the same.
    pub painted: Painted,
    /// Where what is derived must be redone: the areas the stored outline differs in, kept apart,
    /// far ones included (`region::Edited::changed`); for a restyle that keeps the body, the coast
    /// the entry owns. Empty when nothing changed.
    pub changed: Vec<GridRect>,
    /// Whether the stack was replayed (a restyle that keeps the body is not).
    pub replayed: bool,
    /// What the replay did: where it started, the steps, a stale checkpoint, the comparison.
    pub work: ReplayWork,
    /// The most bytes it held of its own at any step: its vectors, its bodies, what its replay
    /// held, final sharing's charged scratch/nodes and the copy of the entries; while a body's union or a step's boolean ran,
    /// the bound set aside for it ([`EntryContext::bounds`], at most what it was given: `geom`
    /// checks the bound without handing it back), so a reported figure, not a count (#271b).
    pub peak_bytes: u64,
    /// The bodies it made (D146 PR 3): those of the entries from the replay's start up and the
    /// replacement's; for a restyle that keeps the body, the entry's old body and its new one; for
    /// a settle, those of the entries settled or folded.
    pub bodies: u64,
}

/// The brush a ribbon names, as `pack::resolve_brush` finds it in `packs` beside the map's
/// `pinned` packs (`derive::pinned_packs`): [`edit_entry`]'s `recipes` for the session's packs.
/// Refused, with why, when no pack has it at its version or the candidate packs define it
/// differently.
pub fn brush_recipe<'p>(packs: &'p [Arc<Pack>], pinned: &[PackKey], brush: &BrushRef) -> Result<&'p Recipe, ToolError> {
    recipe(packs, pinned, brush)
}

/// What an entry's body is made with: its brush (`recipes`, such as [`brush_recipe`] in the
/// session's packs), the map's smallest feature and its limits.
pub struct EntryContext<'a, 'r> {
    pub recipes: &'a dyn Fn(&BrushRef) -> Result<&'r Recipe, ToolError>,
    pub min_feature: Mu,
    pub limits: Limits,
    /// The most bytes the edit may hold of its own as it goes (review of T3): its vectors per
    /// entry, the bodies it makes, what its replay holds (`region::Progress::held`) and the
    /// result's copy of the stack's entries (the vectors, the copy and a polygon fill's body
    /// charged before they are made, a ribbon's body and a step's outline once made:
    /// `charged_bodies`); past it, it stops and is refused ([`REPLAY_PAST_RESERVATION`]). Each
    /// body's union and each step's boolean run capped at what is left of it (#271b), so one whose
    /// bound passes that is refused so before it allocates. `u64::MAX` for no limit, and no cap.
    pub max_bytes: u64,
    /// The part of `max_bytes` set aside for the bound of one body's union or one step's boolean
    /// (the session's estimate, `hold::deep`): `geom` checks a bound against what it is given
    /// without handing it back, so [`EntryEdited::peak_bytes`] counts this, at most what each was
    /// given, while each runs (#271b). 0 for none.
    pub bounds: u64,
}

/// What a deep edit says when its replay would hold more than it was reserved: in a session, only
/// after it was staged again with the need it first met (`stroke::deep`).
pub const REPLAY_PAST_RESERVATION: &str =
    "This edit needs more working memory than was set aside for it ({needed} bytes, past {reserved}); nothing was changed. Split the edit or settle the stack.";

/// Why [`edit_entry`]'s replay gave no result, for the session to stage it again on a need past
/// its reservation.
#[derive(Debug)]
pub(crate) enum EditRefusal {
    Refused(ToolError),
    /// It would have held `needed` bytes in all, past its reservation `reserved`: `op` of them
    /// for the body's union or the step's boolean that was refused (its bound or edge term, with
    /// what the replay held beside it), or the shortfall when what it held after a body or a step
    /// passed the reservation.
    PastReservation {
        needed: u64,
        reserved: u64,
        op: u64,
    },
}

impl From<ToolError> for EditRefusal {
    fn from(e: ToolError) -> Self {
        EditRefusal::Refused(e)
    }
}

impl EditRefusal {
    pub(super) fn past(needed: u64, reserved: u64) -> Self {
        EditRefusal::PastReservation { needed, reserved, op: needed.saturating_sub(reserved) }
    }

    pub(crate) fn into_tool(self) -> ToolError {
        match self {
            EditRefusal::Refused(e) => e,
            EditRefusal::PastReservation { needed, reserved, .. } => past_reservation(needed, reserved),
        }
    }
}

pub(super) fn past_reservation(needed: u64, reserved: u64) -> ToolError {
    ToolError::Failed(
        fantasymapcraft_base::Message::new(REPLAY_PAST_RESERVATION)
            .with("needed", fantasymapcraft_base::Arg::Literal(needed.to_string()))
            .with("reserved", fantasymapcraft_base::Arg::Literal(reserved.to_string())),
    )
}

/// The body a stack entry applies, as [`super::apply_entry`] applies it, with the budget of its
/// stack boolean: a ribbon's dry body (its brush from `cx.recipes`, its union within
/// `cx.max_bytes`), a polygon fill's polygon.
pub fn entry_body(entry: &Entry, cx: &EntryContext<'_, '_>) -> Result<(MultiPolygon, RegionBudget), ToolError> {
    entry_body_within(entry, cx, cx.max_bytes).map_err(EditRefusal::into_tool)
}

/// [`entry_body`], a ribbon's union capped at `room` bytes (`u64::MAX`: no cap; #271b). The budget
/// given back is the brush's, uncapped, as the append's was.
fn entry_body_within(entry: &Entry, cx: &EntryContext<'_, '_>, room: u64) -> Result<(MultiPolygon, RegionBudget), EditRefusal> {
    match &**entry {
        EntryContent::Ribbon(r) => {
            ribbon_body_in(r, (cx.recipes)(&r.brush)?, cx.min_feature, &cx.limits, room).map_err(|e| reservation_refusal(&e, cx.max_bytes))
        }
        EntryContent::Polygon(p) => Ok((p.body.clone(), RegionBudget::default())),
    }
}

/// A ribbon's body with `recipe`, as [`super::apply_entry`] applies it, its union capped at
/// `max_bytes` (`u64::MAX`: no cap, as a commit makes it); with its stack boolean's budget, the
/// brush's, uncapped.
pub(crate) fn ribbon_body_of(
    r: &fantasymapcraft_brush_model::Ribbon,
    recipe: &Recipe,
    min_feature: Mu,
    limits: &Limits,
    max_bytes: u64,
) -> Result<(MultiPolygon, RegionBudget), ToolError> {
    ribbon_body_in(r, recipe, min_feature, limits, max_bytes).map_err(|e| brush_error(&e))
}

fn ribbon_body_in(
    r: &fantasymapcraft_brush_model::Ribbon,
    recipe: &Recipe,
    min_feature: Mu,
    limits: &Limits,
    max_bytes: u64,
) -> Result<(MultiPolygon, RegionBudget), fantasymapcraft_brush::BrushError> {
    let taper = matches!(r.device, Device::Mouse | Device::Touch).then(|| MouseOutTaper::of_ribbon(recipe, r)).flatten();
    let out = taper.as_ref().map(MouseOutTaper::as_out_taper);
    let budget = BodyBudget::of(&recipe.budget);
    let mut capped = budget;
    capped.boolean.max_bytes = capped.boolean.max_bytes.min(max_bytes);
    let body = ribbon_entry_body(r, recipe, min_feature, out.as_ref(), limits, &capped)?;
    Ok((body, RegionBudget { boolean: budget.boolean }))
}

/// A body or a step refused by `geom` past the cap it was given (what was left of the reservation
/// of `max_bytes`; for a step, `region` states it against the step's operation, its need with what
/// the replay held before it) as this edit's refusal past its reservation, with what it would have
/// held in all; any other refusal as itself.
pub(super) fn reservation_refusal(e: &fantasymapcraft_brush::BrushError, max_bytes: u64) -> EditRefusal {
    match e {
        fantasymapcraft_brush::BrushError::Geom(GeomError::TooMuchMemory { needed, cap }) if max_bytes != u64::MAX => {
            EditRefusal::PastReservation { needed: max_bytes.saturating_sub(*cap).saturating_add(*needed), reserved: max_bytes, op: *needed }
        }
        e => EditRefusal::Refused(brush_error(e)),
    }
}

/// The deep edit `edit` of the entry at index `k` (0 is the oldest) of the land stack `painted`
/// (see the [module](self) docs): its entries by kind, their bodies made with `cx`, replayed with
/// `checkpoints` (the object's; brought up to the edited stack on success, as they were on any
/// error), charging `work` one step per operation applied before it is applied.
///
/// Refused: no entry at `k`, or a replacement with another id (`BadParams`); a brush no pack has, a
/// brush that is not a land brush, or a body or boolean past its budget (the entry's or a later
/// one's, with the reason); the meter's cancel token ([`ToolError::Cancelled`]) or its budget.
pub fn edit_entry(
    painted: &Painted,
    k: usize,
    edit: EntryEdit,
    cx: &EntryContext<'_, '_>,
    checkpoints: &mut Checkpoints,
    work: &mut Work<'_>,
) -> Result<EntryEdited, ToolError> {
    edit_entry_within(painted, k, edit, cx, checkpoints, work, &mut None).map_err(EditRefusal::into_tool)
}

/// [`edit_entry`] handed `cells`, a cell index of a version of the stack's outline, as the scheduler
/// hands a deep job the index it keeps (D146 PR 4; [`edit_entry_within`]): for tests that prove the
/// handed path's reservation under a hard allocator limit.
#[doc(hidden)]
pub fn edit_entry_in(
    painted: &Painted,
    k: usize,
    edit: EntryEdit,
    cx: &EntryContext<'_, '_>,
    checkpoints: &mut Checkpoints,
    work: &mut Work<'_>,
    cells: &mut Option<OutlineCells>,
) -> Result<EntryEdited, ToolError> {
    edit_entry_within(painted, k, edit, cx, checkpoints, work, cells).map_err(EditRefusal::into_tool)
}

/// [`edit_entry`], a refusal past the reservation told apart, with the need it met. `cells`, a cell
/// index of a version of the stack's outline or `None` (D146 PR 4, `region::KeyedOps::cells`), is
/// charged from the start, beside every body made, and replayed in; on success it is the index the
/// replay held at its end (that one, or one it built, #341), describing the stack given (`None`
/// when the replay could not keep one through the final sharing), and on any refusal it is `None`.
pub(crate) fn edit_entry_within(
    painted: &Painted,
    k: usize,
    edit: EntryEdit,
    cx: &EntryContext<'_, '_>,
    checkpoints: &mut Checkpoints,
    work: &mut Work<'_>,
    cells: &mut Option<OutlineCells>,
) -> Result<EntryEdited, EditRefusal> {
    let handed = cells.take();
    // A cancellation before anything is made, and again before any success is given back (a
    // restyle that keeps the body replays nothing, so no step checks it there).
    work.check().map_err(|e| derive_error(&e))?;
    let old = painted.entries.get(k).ok_or(crate::invalid!("entry", "names no entry of the stack"))?;
    if let EntryEdit::Replace(e) = &edit
        && e.id() != old.id()
    {
        return Err(crate::invalid!("entry", "is replaced by an entry with another id").into());
    }
    // The replay's vectors per entry, charged against what the edit may hold; the index handed
    // over, held from the start (the replay counts it itself once it runs); and the result's copy
    // of the stack's entries, made after the replay beside the index it hands back and charged
    // from the start, as the reservation holds it beside every phase (`hold::deep`'s `own`), so
    // that the replay keeps an index through the final sharing only where the copy fits too (#341).
    let n = painted.entries.len();
    let index = handed.as_ref().map_or(0, OutlineCells::heap_bytes);
    let copy = crate::session::schedule::stack_own_bytes(painted);
    let mut charged = replay_vectors(n).saturating_add(index).saturating_add(copy);
    if charged > cx.max_bytes {
        return Err(EditRefusal::past(charged, cx.max_bytes));
    }
    let mut peak = charged;
    // Every entry keyed by what its body is made from, no body made (D146 PR 3): the stale
    // checkpoints are dropped and the start chosen by the keys alone.
    let mut keyer = Keyer::new(cx);
    let keys = painted.entries.iter().map(|e| keyer.key(e)).collect::<Result<Vec<OpKey>, ToolError>>()?;
    let base = painted.base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone());
    // The caller's checkpoints change only on success: pruned and replayed on a copy (review of
    // O5b, P2; a copy shares their outlines).
    let mut set = checkpoints.clone();
    let prefix = prefix_keys(set.key_of(&base), &keys);
    set.keep_prefixes(&prefix);
    // The bodies the replay applies, each charged against what the edit may hold as it is made; a
    // body's union is given what is left of it (#271b), so one past it is refused before it
    // allocates. A replacement first, with the entry's old body: a restyle that keeps the body
    // needs no other.
    let mut bodies: Vec<Option<(MultiPolygon, RegionBudget)>> = (0..n).map(|_| None).collect();
    let mut made = 0u64;
    let replacement = match &edit {
        EntryEdit::Replace(e) => {
            if let Some(slot) = bodies.get_mut(k) {
                *slot = Some(charged_body(old, cx, &mut charged, &mut peak)?);
            }
            made += 2;
            Some((e, keyer.key(e)?, charged_body(e, cx, &mut charged, &mut peak)?))
        }
        EntryEdit::Delete => None,
    };
    // A restyle that keeps the body is not replayed, so nothing more is made or charged for it.
    let keeps_body = matches!((&replacement, bodies.get(k)), (Some((e, _, (a, _))), Some(Some((b, _)))) if a == b && e.mode() == old.mode());
    let from = if keeps_body { k } else { set.start(&prefix, k) };
    if !keeps_body {
        for (e, slot) in painted.entries.iter().zip(bodies.iter_mut()).skip(from) {
            if slot.is_none() {
                *slot = Some(charged_body(e, cx, &mut charged, &mut peak)?);
                made += 1;
            }
        }
    }
    let applied = if keeps_body { k..k + 1 } else { from..n };
    // The replay counts the index in what it holds (`region::Progress::held`) from here.
    charged = charged.saturating_sub(index);
    // Each step of the replay may hold what is left of the reservation (#271b): its boolean is
    // given that, less what the replay holds before it, and checks its bound against it.
    let left = room(cx.max_bytes, charged);
    let capped = |budget: &RegionBudget| capped_at(budget, left);
    let ops: Vec<StackOp<'_>> = painted
        .entries
        .get(applied.clone())
        .unwrap_or_default()
        .iter()
        .zip(bodies.get(applied).unwrap_or_default())
        .filter_map(|(e, b)| b.as_ref().map(|(body, budget)| StackOp::Body { body, mode: e.mode(), owner: e.id(), budget: capped(budget) }))
        .collect();
    peak = peak.max(charged);
    let mut over: Option<u64> = None;
    let replace_op = replacement.as_ref().map(|(e, key, (body, budget))| (StackOp::Body { body, mode: e.mode(), owner: e.id(), budget: capped(budget) }, *key));
    let mut stopped: Option<DeriveError> = None;
    if !keeps_body {
        work.spend(1).map_err(|e| derive_error(&e))?;
    }
    let mut last = 0u64;
    let mut progress = |p: fantasymapcraft_region::Progress| {
        work.report(p.done as u64, p.total as u64);
        // While the step's boolean ran, beside what the replay held before it: the bound set aside
        // for it, at most what it was given.
        peak = peak.max(charged.saturating_add(last.saturating_add(cx.bounds).min(left)));
        last = p.held;
        let held = charged.saturating_add(p.held);
        peak = peak.max(held);
        if held > cx.max_bytes {
            over = Some(held);
            return Flow::Cancel;
        }
        if p.done < p.total
            && let Err(e) = work.spend(1)
        {
            stopped = Some(e);
            return Flow::Cancel;
        }
        if work.check().is_err() {
            stopped = Some(DeriveError::Cancelled);
            return Flow::Cancel;
        }
        Flow::Continue
    };
    let deep = match replace_op {
        Some((op, key)) => KeyedEdit::Replace(op, key),
        None => KeyedEdit::Delete,
    };
    let stack = KeyedOps { base: &base, keys: &keys, from, ops: &ops, cells: handed };
    let edited = deep_edit_keyed(stack, k, deep, &painted.outline, &mut set, &cx.limits, &mut progress);
    let edited = match edited {
        Ok(e) => e,
        Err(ReplayError::NoEntry { .. }) => return Err(crate::invalid!("entry", "names no entry of the stack").into()),
        Err(ReplayError::NoStart { .. }) => return Err(ToolError::internal("A deep edit's replay was not given the checkpoint it starts from.").into()),
        Err(ReplayError::Refused { error, .. }) => return Err(reservation_refusal(&error, cx.max_bytes)),
        Err(ReplayError::Cancelled { .. }) if over.is_some() => return Err(EditRefusal::past(over.unwrap_or(u64::MAX), cx.max_bytes)),
        Err(ReplayError::Cancelled { .. }) => return Err(stopped.map_or(ToolError::Cancelled, |e| derive_error(&e)).into()),
    };
    work.check().map_err(|e| derive_error(&e))?;
    // The result's copy of the stack's entries (charged from the start), with what the replay held
    // at its last step or during final sharing (whose scratch is charged before allocation).
    let held = charged.saturating_add(last.max(edited.sharing_bytes));
    peak = peak.max(held);
    if held > cx.max_bytes {
        return Err(EditRefusal::past(held, cx.max_bytes));
    }
    *checkpoints = set;
    *cells = edited.cells;
    let mut entries = painted.entries.clone();
    match edit {
        EntryEdit::Delete => {
            entries.remove(k);
        }
        EntryEdit::Replace(e) => {
            if let Some(slot) = entries.get_mut(k) {
                *slot = e;
            }
        }
    }
    // The set is brought up to the edited stack: its handles recorded (D146 PR 2).
    checkpoints.set_stack(&base, &entries);
    Ok(EntryEdited {
        painted: Painted { base: painted.base.clone(), entries, outline: edited.outline },
        changed: edited.changed,
        replayed: edited.replayed,
        work: edited.work,
        peak_bytes: peak,
        bodies: made,
    })
}

/// Every entry's body and its stack boolean's budget, in stack order.
pub(super) type Bodies = Vec<(MultiPolygon, RegionBudget)>;

/// The replay's vectors per entry, then the body of each of `entries` ([`entry_body`]; a settle's,
/// the entries it folds), each charged against what the edit may hold (`cx.max_bytes`): the bodies,
/// what is charged so far, and the most held (with the bound set aside while each union ran,
/// [`EntryContext::bounds`]).
///
/// A polygon fill's body is charged before it is copied, by its source's bytes (a copy allocates
/// no more: both are by capacity), so a body past what is left is refused before its copy is
/// allocated (review of T4, verify). A ribbon's body is charged once made; its union runs capped
/// at what is left (#271b: refused by its edge term, then by its bound, before it allocates). The
/// overshoot: at most one ribbon body, bounded by its brush's `BodyBudget`, with its chain and
/// hulls, and the work of making it.
pub(super) fn charged_bodies(entries: &[Entry], cx: &EntryContext<'_, '_>) -> Result<(Bodies, u64, u64), EditRefusal> {
    let mut charged = replay_vectors(entries.len());
    if charged > cx.max_bytes {
        return Err(EditRefusal::past(charged, cx.max_bytes));
    }
    let mut peak = charged;
    let mut bodies = Vec::with_capacity(entries.len());
    for e in entries {
        bodies.push(charged_body(e, cx, &mut charged, &mut peak)?);
    }
    Ok((bodies, charged, peak))
}

/// One entry's body ([`entry_body`]) charged to `charged` as [`charged_bodies`] charges it: a
/// polygon fill's before its copy, a ribbon's once made, its union capped at what is left.
fn charged_body(e: &Entry, cx: &EntryContext<'_, '_>, charged: &mut u64, peak: &mut u64) -> Result<(MultiPolygon, RegionBudget), EditRefusal> {
    let charge = |charged: &mut u64, bytes: Option<u64>| {
        *charged = charged.saturating_add(bytes.unwrap_or(u64::MAX));
        if *charged > cx.max_bytes { Err(EditRefusal::past(*charged, cx.max_bytes)) } else { Ok(()) }
    };
    if let EntryContent::Polygon(p) = &**e {
        charge(charged, p.body.heap_bytes())?;
    }
    let room = room(cx.max_bytes, *charged);
    let made = entry_body_within(e, cx, room)?;
    if let EntryContent::Ribbon(_) = &**e {
        *peak = (*peak).max(charged.saturating_add(cx.bounds.min(room)));
        charge(charged, made.0.heap_bytes())?;
    }
    Ok(made)
}

/// `budget` with its boolean capped at `left` bytes (`u64::MAX`: no cap), for a replay's step
/// (#271b; the step is given that less what the replay holds before it).
pub(super) fn capped_at(budget: &RegionBudget, left: u64) -> RegionBudget {
    let mut budget = *budget;
    budget.boolean.max_bytes = budget.boolean.max_bytes.min(left);
    budget
}

/// What is left of a reservation of `max_bytes` with `charged` of it charged (`u64::MAX`: no
/// reservation, so no cap).
pub(super) fn room(max_bytes: u64, charged: u64) -> u64 {
    if max_bytes == u64::MAX { u64::MAX } else { max_bytes.saturating_sub(charged) }
}

/// What a replay of a stack of `n` entries allocates per entry besides the bodies, charged before
/// it starts: the bodies' slots, the stack's operations and keys ([`edit_entry`]), the edited
/// stack's operations and keys and the prefix keys (`region::deep_edit_keyed`, and the stale
/// check's and a kept body's rekeying beside them).
pub(crate) fn replay_vectors(n: usize) -> u64 {
    let each = 2 * std::mem::size_of::<StackOp<'_>>() + 6 * std::mem::size_of::<StackKey>() + std::mem::size_of::<Option<(MultiPolygon, RegionBudget)>>();
    (n as u64).saturating_add(1).saturating_mul(each as u64)
}

pub(super) fn derive_error(e: &DeriveError) -> ToolError {
    match e {
        DeriveError::Cancelled => ToolError::Cancelled,
        e => ToolError::from_explain(e),
    }
}

/// What a stack entry's body is made from besides the entry itself, keyed (D146 PR 3): its brush
/// `recipe` (`None` for a polygon fill), the map's smallest feature and limits, and the brush
/// crate's algorithm version. With the entry ([`entry_key`]), all that its body is a pure function
/// of.
pub(crate) fn body_context(recipe: Option<&Recipe>, min_feature: Mu, limits: &Limits) -> Result<[u8; 32], ToolError> {
    let mut h = Hasher::new();
    h.update(b"fantasymapcraft engine stack body context v1");
    h.update(&fantasymapcraft_brush::ALGORITHM_VERSION.to_le_bytes());
    h.update(&min_feature.0.to_bits().to_le_bytes()).update(&limits.max_extent_mu().to_le_bytes());
    match recipe {
        Some(r) => {
            h.update(&[1]);
            serde_json::to_writer(Hashing(&mut h), r).map_err(|_| ToolError::internal("A brush could not be keyed."))?;
        }
        None => {
            h.update(&[0]);
        }
    }
    Ok(h.finalize())
}

/// A stack entry's part of its stack's key ([`fantasymapcraft_region::OpKey`], D146 PR 3): its
/// content (every field, its id and mode among them) and what its body is made from besides
/// (`context`, [`body_context`]). Equal keys mean equal operations, since a body is a pure function
/// of them. Held in memory only, with the checkpoints. Linear in the entry, never in its body.
pub(crate) fn keyed(entry: &Entry, context: &[u8; 32]) -> Result<OpKey, ToolError> {
    let mut h = Hasher::new();
    h.update(b"fantasymapcraft engine stack entry v1").update(context);
    serde_json::to_writer(Hashing(&mut h), &**entry).map_err(|_| ToolError::internal("A stroke could not be keyed."))?;
    Ok(h.finalize())
}

/// An entry's part of its stack's key as a deep edit keys it ([`keyed`], its brush from
/// `cx.recipes`): refused with the brush when no pack has it, as making its body would be.
pub fn entry_key(entry: &Entry, cx: &EntryContext<'_, '_>) -> Result<OpKey, ToolError> {
    Keyer::new(cx).key(entry)
}

/// Every entry of `entries` keyed as [`entry_key`] keys it, each brush's context made once.
pub(super) fn entry_keys(entries: &[Entry], cx: &EntryContext<'_, '_>) -> Result<Vec<OpKey>, ToolError> {
    let mut keyer = Keyer::new(cx);
    entries.iter().map(|e| keyer.key(e)).collect()
}

/// Keys entries ([`keyed`]), each brush's context made once.
struct Keyer<'c, 'a, 'r> {
    cx: &'c EntryContext<'a, 'r>,
    /// By the recipe's address (0: a polygon fill's).
    contexts: Vec<(usize, [u8; 32])>,
}

impl<'c, 'a, 'r> Keyer<'c, 'a, 'r> {
    fn new(cx: &'c EntryContext<'a, 'r>) -> Self {
        Keyer { cx, contexts: Vec::new() }
    }

    fn key(&mut self, e: &Entry) -> Result<OpKey, ToolError> {
        let recipe = match &**e {
            EntryContent::Ribbon(r) => Some((self.cx.recipes)(&r.brush)?),
            EntryContent::Polygon(_) => None,
        };
        let at = recipe.map_or(0, |r| std::ptr::from_ref(r).addr());
        let context = match self.contexts.iter().find(|c| c.0 == at) {
            Some(c) => c.1,
            None => {
                let c = body_context(recipe, self.cx.min_feature, &self.cx.limits)?;
                self.contexts.push((at, c));
                c
            }
        };
        keyed(e, &context)
    }
}

/// Writes into a hasher, never buffered.
struct Hashing<'h>(&'h mut Hasher);

impl std::io::Write for Hashing<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
