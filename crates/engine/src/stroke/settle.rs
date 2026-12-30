//! Settling a land stack through the engine (P1b-T4; CONCEPT B.5, D22): the oldest entries
//! folded into the base by `region`'s [`settle`], their bodies made as a deep edit makes them, the
//! fold charged as it goes against the job's reservation, with progress and Cancel.
//!
//! **What it gives** ([`settle_stack`]): the settled stack (the new base with its runs, the
//! entries above it, the stored outline with the settled owners renamed, every vertex kept), the
//! checkpoints brought over to the new base (a new set: none of the old stack's is valid over it),
//! and how many entries were settled. `region::settle` may settle a smaller prefix than asked when
//! its settle-time check refuses a sliver (B.5.3): [`SettleReport`] says how many, and the
//! refusals.
//!
//! **Work and memory.** One meter step per operation folded (the fold from the best checkpoint at
//! or below the lowest candidate), charged before it is applied, as [`super::edit_entry`]'s; the
//! replay's vectors and the bodies are charged as `edit_entry`'s (a polygon fill's before its copy,
//! a ribbon's once made: at most one ribbon body past the reservation, bounded by its brush's
//! budget), each step's outline nodes as the fold reports them (`region::Progress::held`), and the
//! copy of the entries kept above (which `region::settle` makes as it builds the result) before the
//! fold starts, at the largest any candidate's can be. Each body's union and each step's boolean
//! run capped at what is left, as a deep edit's do (#271b), refused by their bounds before they
//! allocate. Past what the job may hold it stops and is refused, nothing changed; in a session a
//! fold past its estimate is staged again once, as a deep edit is (`stroke::deep`). The settle-time check's index and the renaming are not charged: they
//! run after the fold's last step (as a deep edit's final sharing does), within the reservation's
//! terms for them (`hold::settle`).

use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_brush_model::{BrushRef, Painted};
use fantasymapcraft_derive::{DeriveError, Work};
use fantasymapcraft_region::{Checkpoints, Flow, ReplayError, SETTLE_TRIES, SettleError, SettleOps, SettleRefusal, StackOp, settle_keyed};

use super::edit::{EditRefusal, EntryContext, EntryEdited, capped_at, charged_bodies, derive_error, entry_keys, reservation_refusal, room};
use crate::error::ToolError;

/// How many of the entries asked for were settled, and why fewer.
#[derive(Clone, Debug, PartialEq)]
pub struct SettleReport {
    /// The prefix asked for.
    pub asked: usize,
    /// The prefix settled: `asked`, or smaller when the settle-time check refused the larger ones.
    pub settled: usize,
    /// The larger prefixes refused, largest first (B.5.3).
    pub refused: Vec<SettleRefusal>,
    /// What the settle-time check read (`region::Settled::checked`).
    pub checked: u64,
}

impl SettleReport {
    /// What a person is told: how many strokes of `object` (its name and id) were settled, and,
    /// when fewer than asked, why.
    pub fn notices(&self, object: &str) -> Vec<Message> {
        let mut out = vec![
            Message::plural(
                "{n} old stroke of {object} was settled into its coast: its edge keeps its look, but it can no longer be edited on its own. Undo brings it back.",
                "{n} old strokes of {object} were settled into its coast: their edges keep their look, but they can no longer be edited one by one. Undo brings them back.",
                self.settled as u64,
            )
            .with("object", Arg::Literal(object.to_owned())),
        ];
        if self.settled < self.asked {
            out.push(FEWER.with("asked", Arg::Literal(self.asked.to_string())).with("settled", Arg::Literal(self.settled.to_string())));
        }
        out
    }
}

/// Said when fewer entries were settled than asked.
const FEWER: Message = Message::new(
    "Only {settled} of the {asked} strokes asked for were settled: where the older strokes own the coast it is not quite where they would put it, so settling them would change the coast.",
);

/// The result of [`settle_stack`].
#[derive(Clone, Debug)]
pub struct StackSettled {
    /// The settled stack, as a deep edit's result: `changed` empty (settling changes no geometry),
    /// the fold's work and the most it held.
    pub edited: EntryEdited,
    pub report: SettleReport,
}

/// Settles the oldest `len` entries of land stack `painted` into its base (see the
/// [module](self) docs): its entries' bodies made with `cx`, folded from `checkpoints` (the
/// object's; replaced by a set over the new base on success, as they were on any error), `work`
/// charged one step per operation folded before it is applied.
///
/// Refused, changing nothing: a prefix of no entry or past the stack, a brush no pack has or a body
/// past its budget, every candidate refused by the settle-time check, a settled object that does
/// not read back, past what the job may hold, the meter's cancel token ([`ToolError::Cancelled`])
/// or its budget.
pub fn settle_stack(
    painted: &Painted,
    len: usize,
    cx: &EntryContext<'_, '_>,
    checkpoints: &mut Checkpoints,
    work: &mut Work<'_>,
) -> Result<StackSettled, ToolError> {
    settle_stack_within(painted, len, cx, checkpoints, work).map_err(EditRefusal::into_tool)
}

/// [`settle_stack`], a refusal past the reservation told apart, with the need it met.
pub(crate) fn settle_stack_within(
    painted: &Painted,
    len: usize,
    cx: &EntryContext<'_, '_>,
    checkpoints: &mut Checkpoints,
    work: &mut Work<'_>,
) -> Result<StackSettled, EditRefusal> {
    work.check().map_err(|e| derive_error(&e))?;
    if len == 0 || len > painted.entries.len() {
        return Err(crate::invalid!("keep_latest", "leaves no older stroke to settle").into());
    }
    // Only the entries the fold may apply and settle have a body made (D146 PR 3): those above the
    // prefix are kept as they are. Each keyed as a deep edit keys it, so the fold starts from the
    // checkpoints a deep edit or an append left.
    let prefix = painted.entries.get(..len).unwrap_or_default();
    let keys = entry_keys(prefix, cx)?;
    let (bodies, mut charged, mut peak) = charged_bodies(prefix, cx)?;
    // The copy of the entries kept above the prefix, which `region::settle` makes as it builds the
    // result: bounded before the fold by the largest it can be, that of the smallest candidate
    // (review of T4, P2), so no candidate's copy is allocated past what the job may hold.
    let lo = len.saturating_sub(SETTLE_TRIES - 1).max(1);
    charged = charged.saturating_add(crate::session::schedule::entries_own_bytes(painted.entries.get(lo..).unwrap_or_default()));
    if charged > cx.max_bytes {
        return Err(EditRefusal::past(charged, cx.max_bytes));
    }
    // Each step of the fold may hold what is left (#271b), as a deep edit's replay.
    let left = room(cx.max_bytes, charged);
    let ops: Vec<StackOp<'_>> =
        prefix.iter().zip(&bodies).map(|(e, (body, budget))| StackOp::Body { body, mode: e.mode(), owner: e.id(), budget: capped_at(budget, left) }).collect();
    peak = peak.max(charged);
    let mut over: Option<u64> = None;
    let mut stopped: Option<DeriveError> = None;
    let mut last = 0u64;
    work.spend(1).map_err(|e| derive_error(&e))?;
    let mut progress = |p: fantasymapcraft_region::Progress| {
        work.report(p.done as u64, p.total as u64);
        // While the step's boolean ran: the bound set aside for it, at most what it was given.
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
    let recipe = |b: &BrushRef| (cx.recipes)(b).ok();
    let settled = settle_keyed(painted, SettleOps { keys: &keys, ops: &ops }, len, checkpoints, recipe, &cx.limits, &mut progress);
    let settled = match settled {
        Ok(s) => s,
        Err(SettleError::Replay(ReplayError::Cancelled { .. })) if over.is_some() => return Err(EditRefusal::past(over.unwrap_or(u64::MAX), cx.max_bytes)),
        Err(SettleError::Replay(ReplayError::Cancelled { .. })) => return Err(stopped.map_or(ToolError::Cancelled, |e| derive_error(&e)).into()),
        Err(SettleError::Replay(ReplayError::Refused { error, .. })) => return Err(reservation_refusal(&error, cx.max_bytes)),
        Err(e) => return Err(ToolError::from_explain(&e).into()),
    };
    work.check().map_err(|e| derive_error(&e))?;
    // The result's copy of the entries left is within the bound charged before the fold.
    let held = charged.saturating_add(last);
    peak = peak.max(held);
    if held > cx.max_bytes {
        return Err(EditRefusal::past(held, cx.max_bytes));
    }
    *checkpoints = settled.checkpoints.clone();
    let report = SettleReport { asked: len, settled: settled.settled, refused: settled.refused.clone(), checked: settled.checked };
    let edited = EntryEdited { painted: settled.painted, changed: Vec::new(), replayed: true, work: settled.work, peak_bytes: peak, bodies: len as u64 };
    Ok(StackSettled { edited, report })
}
