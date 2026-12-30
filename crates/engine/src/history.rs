//! The map's history: committed steps that undo and redo move between (architecture §3.3, §4.4).
//!
//! **Snapshots with structural sharing.** Each [`Step`] holds the committed map before and after
//! it. A map version shares every `Arc` node an edit did not touch (§3.4), and one step's `after`
//! is the next step's `before`, so a step costs what its edit unshared, which the memory ledger
//! measures ([`crate::memory`]).
//!
//! **No patches kept.** A step names the command that made it (its patch group in the journal)
//! instead of holding that group: a patch carries its own copy of what it writes, which history
//! would retain beside the map nodes. Undo and redo compute their patches from the two snapshots
//! when they happen (`format::diff`, §3.5 `Revert`/`Reapply`).
//!
//! **Order** (§3.3, CONCEPT §2.9): undo targets the newest transaction in admission order. A
//! `Sealed` one is withdrawn (no redo: its input is gone); a `Committing` one is waited for and
//! then undone as a step; with nothing pending, the newest step is undone by a transaction of its
//! own, which commits like any edit. Undo is unavailable while a stroke is `Open`. Redo is offered
//! only with nothing pending, since the next commit of an edit clears it.
//!
//! **Lifetime.** In memory, per session (O-1: history does not persist in v1). It starts with the
//! map: `map.new` clears it and is not itself a step (no patch removes a map). A committed edit
//! that wrote nothing makes no step. Steps are dropped oldest first, each announced, when the
//! ledger says so.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use fantasymapcraft_base::{CommandId, InvocationId, Message, ObjectId};
use fantasymapcraft_doc::Map;

use crate::memory::HistoryLedger;
use crate::tool::Caller;
use crate::tx::{AgentRequest, Keys};

/// Who made a step (§4.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub caller: Caller,
    /// The request of an automation client it was made for ([`AgentRequest`]).
    pub request: Option<Arc<AgentRequest>>,
    /// The run of edits a person makes as one that it belongs to ([`crate::Authority::for_run`]).
    pub run: Option<u64>,
    /// The caller's request id, when it named one.
    pub invocation: Option<InvocationId>,
}

/// One committed step (see the [module](self) docs).
#[derive(Clone, Debug)]
pub struct Step {
    /// The command's title: English, a translation key.
    pub name: &'static str,
    /// The command's id.
    pub tool: &'static str,
    pub origin: Origin,
    /// What the step wrote: the core layers, objects, paper or settings it touched.
    pub touched: Keys,
    /// What the step is about: the objects its command was asked about by id and changed, in its order, or else those it made (a duplicate's
    /// copies). What followed from it (a wood that makes way, say) `touched` has too. None where the command names none, or too many to keep.
    pub named: Box<[ObjectId]>,
    /// The command that made the step: its patch group in the journal.
    pub command: CommandId,
    pub(crate) before: Map,
    pub(crate) after: Map,
}

impl Step {
    /// The committed map before the step.
    pub fn before(&self) -> &Map {
        &self.before
    }

    /// The committed map after the step.
    pub fn after(&self) -> &Map {
        &self.after
    }
}

/// Which way a history transaction goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Undo,
    Redo,
}

impl Direction {
    /// Why a step cannot be gone to.
    pub(crate) fn not_there(self) -> &'static str {
        match self {
            Direction::Undo => "Step {command} is not in History to undo: it was undone, dropped, or never made a step.",
            Direction::Redo => "Step {command} is not among the undone steps.",
        }
    }

    /// The field of the outcome that names the step.
    pub(crate) fn field(self) -> &'static str {
        match self {
            Direction::Undo => "undone",
            Direction::Redo => "redone",
        }
    }
}

/// A committed transaction that was an undo or a redo: the journal writes its patch group as a
/// `Revert` or `Reapply` of command `of` (§3.5, engine PR 4), and of every step between it and the
/// map as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub direction: Direction,
    pub of: CommandId,
}

/// A step the ledger dropped, and why: announced in the outcome of the commit that caused it, or
/// returned by the call that did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub name: &'static str,
    pub command: CommandId,
    /// What dropping it freed, as the last measurement attributed it.
    pub bytes: u64,
    pub reason: DropReason,
}

/// Why a step was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropReason {
    /// The history held more steps than its limit.
    Steps,
    /// The history retained more memory than its cap.
    HistoryCap,
    /// The session's working memory was over its budget with every cache evicted.
    Budget,
}

impl Dropped {
    /// The announcement.
    pub fn message(&self) -> Message {
        let why = match self.reason {
            DropReason::Steps => "Dropped the oldest step, {name}, from History: it holds at most its limit of steps.",
            DropReason::HistoryCap => "Dropped the oldest step, {name}, from History to keep its memory within the limit.",
            DropReason::Budget => "Dropped the oldest step, {name}, from History: the map's working memory is over its budget.",
        };
        Message::new(why).with("name", fantasymapcraft_base::Arg::Text(Message::new(self.name).english()))
    }
}

/// The steps that can be undone and redone.
#[derive(Clone, Debug, Default)]
pub struct History {
    /// Oldest first; the newest is undone next.
    undo: VecDeque<Step>,
    /// The next to redo last.
    redo: Vec<Step>,
    /// Incremental node-reference ledger over every step in `undo` and `redo`.
    ledger: HistoryLedger,
    /// Moved on by every change of the two.
    version: u64,
}

impl History {
    /// The steps undo can take back, oldest first.
    pub fn undo_steps(&self) -> impl DoubleEndedIterator<Item = &Step> {
        self.undo.iter()
    }

    /// The steps redo can bring back, the next one first.
    pub fn redo_steps(&self) -> impl Iterator<Item = &Step> {
        self.redo.iter().rev()
    }

    /// Another number after every change of the steps, so what was made of them is made again only then. Of this session's History alone.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn len(&self) -> usize {
        self.undo.len().saturating_add(self.redo.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn next_undo(&self) -> Option<&Step> {
        self.undo.back()
    }

    pub(crate) fn next_redo(&self) -> Option<&Step> {
        self.redo.last()
    }

    /// Step `to` of those that can be undone, and how many an undo of it and all after it moves.
    pub(crate) fn undo_back_to(&self, to: CommandId) -> Option<(&Step, usize)> {
        let at = self.undo.iter().rposition(|s| s.command == to)?;
        self.undo.get(at).map(|s| (s, self.undo.len().saturating_sub(at)))
    }

    /// Step `to` of those that can be redone, and how many a redo up to it moves.
    pub(crate) fn redo_up_to(&self, to: CommandId) -> Option<(&Step, usize)> {
        let at = self.redo.iter().rposition(|s| s.command == to)?;
        self.redo.get(at).map(|s| (s, self.redo.len().saturating_sub(at)))
    }

    pub(crate) fn ledger(&self) -> &HistoryLedger {
        &self.ledger
    }

    /// A new step: redo is cleared.
    pub(crate) fn push(&mut self, step: Step) {
        self.version = self.version.wrapping_add(1);
        // Retain the new step before releasing redo so nodes shared with redo stay at count >= 1
        // and releasing redo skips their subtrees.
        self.ledger.retain_step(&step);
        for old in self.redo.drain(..) {
            self.ledger.release_step(&old);
        }
        self.undo.push_back(step);
    }

    pub(crate) fn clear(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.undo.clear();
        self.redo.clear();
        self.ledger.clear();
    }

    /// Moves step `of`, and those before it on its stack, to the other after its undo or redo
    /// committed; `false` if it is no longer there. Steps are dropped furthest first, so if it was
    /// dropped meanwhile, every step left was among those moved over. The multiset of steps in
    /// History is unchanged, so the incremental ledger needs no update.
    pub(crate) fn moved(&mut self, m: Moved) -> bool {
        let there = match m.direction {
            Direction::Undo => self.undo.iter().rposition(|s| s.command == m.of),
            Direction::Redo => self.redo.iter().rposition(|s| s.command == m.of),
        };
        let keep = there.unwrap_or(0);
        self.version = self.version.wrapping_add(1);
        match m.direction {
            Direction::Undo => self.redo.extend(self.undo.drain(keep..).rev()),
            Direction::Redo => self.undo.extend(self.redo.drain(keep..).rev()),
        }
        there.is_some()
    }

    /// Every step in the order the ledger drops them: undo steps oldest first, then redo steps
    /// furthest first.
    #[cfg(test)]
    pub(crate) fn in_drop_order(&self) -> impl Iterator<Item = &Step> {
        self.undo.iter().chain(self.redo.iter())
    }

    fn pop_first(&mut self) -> Option<Step> {
        self.version = self.version.wrapping_add(1);
        if self.undo.is_empty() { if self.redo.is_empty() { None } else { Some(self.redo.remove(0)) } } else { self.undo.pop_front() }
    }

    /// Drops the first step in drop order and releases it from the incremental ledger.
    pub(crate) fn drop_first(&mut self) -> Option<Step> {
        let step = self.pop_first()?;
        self.ledger.release_step(&step);
        Some(step)
    }

    /// Drops the first step in drop order, releasing it from the incremental ledger and returning
    /// the bytes of nodes that left History and are not in `foreground`.
    pub(crate) fn drop_first_beyond(&mut self, foreground: &BTreeSet<usize>) -> Option<(Step, u64)> {
        let step = self.pop_first()?;
        let bytes = self.ledger.release_step_beyond(&step, foreground);
        Some((step, bytes))
    }
}
