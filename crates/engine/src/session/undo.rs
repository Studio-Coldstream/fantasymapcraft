//! Undo and redo as transactions, and committed edits recorded as history steps.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Arg, CommandId, Message, ObjectId};
use fantasymapcraft_doc::Map;
use fantasymapcraft_format::Patch;
use serde_json::{Value, json};

use super::{HistoryAdmission, Move, NOT_SAVED, Pending, Request, Session, Staged, UNDO_NOT_SAVED};
use crate::error::ToolError;
use crate::history::{Direction, Origin, Step as HistoryStep};
use crate::tool::{Outcome, ToolSpec, parse_params};
use crate::tools::history::{REDO_TO, ToStep, UNDO_TO};
use crate::tx::{Key, TxState};

/// Where an undo or redo request goes.
enum Next {
    /// Boxed: a move carries its target map's settings.
    Move(Box<Move>),
    /// An undo that withdrew a pending transaction.
    Done(Box<Outcome>),
}

/// The most objects a step is said to be about; a command takes no more by id.
const MAX_NAMED: usize = 1024;

/// The objects `params` name by id that the step `changed`, or else those the command `reported` it made, likewise ([`HistoryStep::named`]): a
/// duplicate is about its copies, a fill of a lake about the fill.
fn named(params: &Value, reported: &[(&'static str, ObjectId)], changed: impl Fn(ObjectId) -> bool) -> Box<[ObjectId]> {
    /// The parameters that hold an object's id, or a list of them.
    const FIELDS: [&str; 5] = ["ids", "id", "object", "fill", "fills"];
    let given = FIELDS.iter().filter_map(|field| params.get(field)).flat_map(|v| v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice));
    let mut seen = BTreeSet::new();
    let mut take =
        |ids: &mut dyn Iterator<Item = ObjectId>| -> Vec<ObjectId> { ids.filter(|id| changed(*id) && seen.insert(*id)).take(MAX_NAMED + 1).collect() };
    let mut named = take(&mut given.filter_map(Value::as_u64).filter_map(ObjectId::from_raw));
    if named.is_empty() {
        named = take(&mut reported.iter().map(|(_, id)| *id));
    }
    // Some of them would be told as if they were all.
    if named.len() > MAX_NAMED { Box::default() } else { named.into() }
}

impl Session {
    /// Undo or redo (§3.3; see [`crate::history`]). Undo withdraws the newest pending
    /// transaction if there is one, or else admits a transaction back to the newest step's
    /// `before`; redo admits one forward to the next step's `after`, only with nothing pending.
    pub(crate) fn admit_history(&mut self, spec: &ToolSpec, direction: Direction, params: Value, request: Request<'_>) -> Result<HistoryAdmission, ToolError> {
        match self.history_move(spec, direction, &params, &request) {
            Ok(Next::Move(mv)) => self.admit(spec, params, Some(*mv), None, request).map(HistoryAdmission::Pending),
            Ok(Next::Done(outcome)) => Ok(HistoryAdmission::Done(outcome)),
            Err(e) => {
                // Final like every refusal of a named invocation: a retry says it again.
                // But "not now" (a write is out) is no answer: the retry asks again.
                if !matches!(e, ToolError::StillSaving)
                    && let Some(k) = &request.invocation
                    && self.ledger.check_room().is_ok()
                {
                    self.ledger.failed(k, &e);
                }
                Err(e)
            }
        }
    }

    /// What an undo or redo moves to, or the outcome of an undo that withdrew a pending
    /// transaction, or why there is nothing to do.
    fn history_move(&mut self, spec: &ToolSpec, direction: Direction, params: &Value, request: &Request<'_>) -> Result<Next, ToolError> {
        self.check_writable()?;
        // Several steps at once: the one named, and those between it and the map as it is.
        if matches!(spec.id, UNDO_TO | REDO_TO) {
            return self.history_move_to(direction, parse_params::<ToStep>(params)?.command).map(|mv| Next::Move(Box::new(mv)));
        }
        let invocation = &request.invocation;
        let step = match direction {
            Direction::Undo => {
                // While the pen is down nothing is undone, not even an edit queued behind it.
                if self.pending.iter().any(|p| p.state == TxState::Open) {
                    return Err(ToolError::StrokeOpen);
                }
                if let Some(back) = self.pending.back() {
                    let tx = back.input.tx;
                    match back.state {
                        TxState::Open => return Err(ToolError::StrokeOpen),
                        TxState::Sealed => {
                            // The tombstone this withdrawal owes, resolved before it ends (a
                            // restored stroke's is keyed by the transaction it was sealed as).
                            let sealed_as = self.sealed_as(tx);
                            self.withdraw(tx)?;
                            let attached = self.journal.is_attached();
                            let owed = sealed_as.is_some_and(|sealed| self.ending_owed(sealed));
                            // With writes apart it waits for the next write: not saved yet, but
                            // refused by nobody (`save_state` says Saving).
                            let waits = sealed_as.is_some_and(|sealed| self.ending_waits(sealed));
                            let value =
                                json!({ "undone": "withdrawn", "withdrawn": tx.get(), "state": TxState::Cancelled.id(), "saved": attached && !owed && !waits });
                            let notices = if !attached {
                                vec![Message::new(NOT_SAVED)]
                            } else if owed {
                                vec![Message::new(UNDO_NOT_SAVED)]
                            } else {
                                Vec::new()
                            };
                            let outcome = Outcome { value, image: None, notices, status: spec.status };
                            if let Some(k) = invocation {
                                // Final, like every recorded answer: a retry repeats it verbatim,
                                // `saved: false` included, even once the tombstone is written
                                // later; `save_state` says the later truth.
                                self.ledger.done(k, &outcome);
                            }
                            return Ok(Next::Done(Box::new(outcome)));
                        }
                        // Not withdrawable: wait for its outcome (queued for `settle` to report),
                        // then undo it as a step (§3.2). A transaction stays `Committing` from
                        // `Session::begin_commit` until its group is written.
                        TxState::Committing => {
                            if self.writes_apart() {
                                return Err(ToolError::StillSaving);
                            }
                            if let Some(settled) = self.settle_until(tx) {
                                self.failures.push_back(settled);
                            }
                        }
                        _ => return Err(ToolError::internal("A settled transaction was left pending.")),
                    }
                }
                self.history.next_undo().map(|s| (s.command, s.name, s.before.clone())).ok_or(ToolError::NothingToUndo)?
            }
            Direction::Redo => {
                if !self.pending.is_empty() {
                    return Err(ToolError::RedoWaits);
                }
                self.history.next_redo().map(|s| (s.command, s.name, s.after.clone())).ok_or(ToolError::NothingToRedo)?
            }
        };
        let (of, name, target) = step;
        Ok(Next::Move(Box::new(Move { direction, of, name, target, steps: 1 })))
    }

    /// An undo back to before step `to`, or a redo up to and with it: one transaction, whose map
    /// is the one the step itself kept. Only with nothing pending, so the steps are those the
    /// caller saw.
    fn history_move_to(&self, direction: Direction, to: u64) -> Result<Move, ToolError> {
        if self.pending.iter().any(|p| p.state == TxState::Open) {
            return Err(ToolError::StrokeOpen);
        }
        if !self.pending.is_empty() {
            return Err(ToolError::StillSaving);
        }
        let (step, steps) = CommandId::new(to)
            .and_then(|to| match direction {
                Direction::Undo => self.history.undo_back_to(to),
                Direction::Redo => self.history.redo_up_to(to),
            })
            .ok_or_else(|| ToolError::Failed(Message::new(direction.not_there()).with("command", Arg::Literal(to.to_string()))))?;
        let target = match direction {
            Direction::Undo => step.before.clone(),
            Direction::Redo => step.after.clone(),
        };
        Ok(Move { direction, of: step.command, name: step.name, target, steps })
    }

    /// Makes committed transaction `p` a history step, from `before` to the committed map: none
    /// when it wrote nothing; `map.new` starts the history afresh instead.
    pub(super) fn record_step(&mut self, p: &Pending, before: Option<Map>, staged: &Staged, command: CommandId) {
        if staged.patches.iter().any(|q| matches!(q, Patch::CreateMap { .. })) {
            self.history.clear();
            return;
        }
        let (Some(before), Some(after)) = (before, staged.map.clone()) else { return };
        if staged.patches.is_empty() {
            return;
        }
        let authority = &p.input.authority;
        let origin = Origin {
            caller: authority.caller(),
            request: authority.request().cloned(),
            run: authority.run(),
            invocation: p.invocation.as_ref().map(|k| k.id.clone()),
        };
        let spec = &p.input.spec;
        self.history.push(HistoryStep {
            name: staged.step.unwrap_or(spec.title),
            tool: spec.id,
            origin,
            touched: staged.writes.clone(),
            named: named(&p.input.params, &staged.reported, |id| before.object(id) != after.object(id) || staged.writes.contains(Key::Object(id))),
            command,
            before,
            after,
        });
    }
}
