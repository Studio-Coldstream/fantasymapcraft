//! The short check of an edited stack (#328, 3c-3): [`Painted::validate_after`] gives
//! [`Painted::validate`]'s verdict on a stack made from a valid one, reading what the edit changed
//! and not the coast.
//!
//! **Why what it skips is valid.** This is the whole argument; the code that rests on it points
//! here. Three things hold where it is called:
//!
//! 1. *The old stack is valid.* The caller answers for it. The one caller is
//!    `doc::Map::with_object_edited`, whose old stack is an object of a `Map`: a map's fields are
//!    private, and each way an object enters one (a new object, one put back, one replaced, a
//!    loaded map) runs `validate` or, from a valid old object, this.
//! 2. *Under the same limits.* A map's limits are set when it is made or loaded and no edit changes
//!    them, so the old object passed under the limits given here.
//! 3. *What is shared is the same thing.* An entry, a base run, a ring, a tree node and a chunk are
//!    immutable behind an `Arc`, and both stacks are borrowed for the whole check, so one address
//!    in both is one content. Nothing is taken as checked because it is equal, or has an equal key.
//!
//! What [`Painted::validate`] asks, and how each part is answered:
//!
//! - *The counts, and that ids are unique*: checked whole, over the handles.
//! - *An entry's or a run's content*: it is a question about that content and the limits alone, so
//!   one the old stack holds under its id, at the same address, passes as it did. Any other is
//!   checked.
//! - *An outline's points and intervals*: about each alone, so those of a shared chunk pass. A chunk
//!   the old outline did not hold is checked.
//! - *That the spans follow the edges*: about each edge, its spans and its two ends. All lie in one
//!   chunk but for a chunk's last edge, which ends at the next chunk's first vertex. Within a shared
//!   run of chunks every next chunk is the old one. At the run's end it may be another, so where the
//!   vertex that follows the run (at the ring's end, the ring's first) is not the one that followed
//!   it in the old outline, the run's last chunk is checked again. A ring both hold has no such end.
//! - *That each span's owner is in the stack and has the segment it names*: about a span and the
//!   whole stack, so sharing the span is not enough. A shared span passes while every entry and run
//!   the old stack held is in the new one, as what it was (an entry or a run), with at least as many
//!   segments to name: then every name that was good is good. Spans of new chunks are looked up.
//!
//! **The whole check** runs whenever that is not shown: an entry or run is gone or has fewer
//! segments (a shared chunk may still name it), an outline holds a node twice, so that addresses do
//! not say what changed ([`Outline::compare`]), or anything checked here fails. Its verdict is the
//! one given, so this check never refuses and errors are `validate`'s own, in its order. Loading and
//! recovery call `validate` itself: their old stack is no reason to trust bytes from a disk.
//!
//! **Cost** ([`CheckWork`]): the new chunks, the last chunk before each place something else follows
//! now, the nodes above them, and one step per entry and run. Not the vertices of the coast, nor of the bodies shared.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, ObjectId};

use super::{BaseRun, Entry, EntryContent, MAX_BASE_RUNS, MAX_ENTRIES, Painted};
use crate::check::count;
use crate::{BrushModelError, Outline, Owner};

/// What [`Painted::validate_after`] read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckWork {
    /// Tree nodes, rings and chunks looked at to find what changed.
    pub nodes: u64,
    /// Vertices and spans of the chunks checked.
    pub vertices: u64,
    pub spans: u64,
    /// Entries and runs whose id and address were read, of both stacks.
    pub stack: u64,
    /// Entries and runs whose content was checked.
    pub contents: u64,
    /// Rings of fill bodies counted, to know how many segments an owner has.
    pub body_rings: u64,
    /// How many times the whole check ran: it reads everything, which the counts above leave out.
    pub whole: u64,
}

/// What an id in a stack names.
#[derive(Clone, Copy)]
enum Named<'a> {
    Entry(&'a Entry),
    Run(&'a BaseRun),
}

/// A stack's entries and runs by id, and the segments a run without a count of its own may name in
/// the object's outline: the base outline's edges.
struct Stack<'a> {
    by_id: Vec<(ObjectId, Named<'a>)>,
    base_edges: u64,
}

impl<'a> Stack<'a> {
    /// `None` when two share an id.
    fn of(p: &'a Painted, work: &mut CheckWork) -> Option<Stack<'a>> {
        let runs = p.base.iter().flat_map(|b| &b.runs);
        let mut by_id: Vec<(ObjectId, Named<'a>)> = p.entries.iter().map(|e| (e.id(), Named::Entry(e))).chain(runs.map(|r| (r.id, Named::Run(r)))).collect();
        work.stack = work.stack.saturating_add(by_id.len() as u64);
        by_id.sort_unstable_by_key(|&(id, _)| id);
        let unique = by_id.windows(2).all(|w| matches!(w, [(a, _), (b, _)] if a != b));
        let base_edges = p.base.as_ref().map_or(0, |b| u64::try_from(b.outline.vertex_count()).unwrap_or(u64::MAX));
        unique.then_some(Stack { by_id, base_edges })
    }

    fn get(&self, id: ObjectId) -> Option<Named<'a>> {
        let at = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        self.by_id.get(at).map(|&(_, named)| named)
    }

    /// The segments `run` has in the object's outline.
    fn run_segments(&self, run: &BaseRun) -> u64 {
        run.settled.as_ref().map_or(self.base_edges, |s| s.segments)
    }

    /// The segments `owner` has in the object's outline, `Some(None)` where that is not known;
    /// `None` when the stack has no such owner.
    fn segments(&self, owner: Owner, work: &mut CheckWork) -> Option<Option<u64>> {
        match (owner, self.get(owner.id())?) {
            (Owner::Entry(_), Named::Entry(e)) => Some(entry_segments(e, work)),
            (Owner::BaseRun(_), Named::Run(r)) => Some(Some(self.run_segments(r))),
            _ => None,
        }
    }
}

/// [`EntryContent::source_segments`], counting the rings it reads.
fn entry_segments(e: &Entry, work: &mut CheckWork) -> Option<u64> {
    if let EntryContent::Polygon(p) = e.content() {
        work.body_rings = work.body_rings.saturating_add(p.body.rings().count() as u64);
    }
    e.source_segments()
}

/// The segments `run` has in its base's own outline, where that is known.
fn own_segments(run: &BaseRun) -> Option<u64> {
    run.settled.as_ref().map(|s| s.segments)
}

/// Whether every segment an owner with `old` segments has, one with `new` has too (`None`: not
/// known, so any may be named).
fn covers(old: Option<u64>, new: Option<u64>) -> bool {
    match (old, new) {
        (_, None) => true,
        (Some(old), Some(new)) => new >= old,
        (None, Some(_)) => false,
    }
}

impl Painted {
    /// [`Painted::validate`]'s verdict, where `old`, the stack this was made from, is known to be
    /// valid under these same `limits` (see `src/painted/after.rs`: the caller answers for that):
    /// what both hold at one address is not checked again. What it read is added to `work`.
    pub fn validate_after(&self, old: &Painted, limits: &Limits, work: &mut CheckWork) -> Result<(), BrushModelError> {
        if self.changes_only_validly(old, limits, work) {
            return Ok(());
        }
        work.whole = work.whole.saturating_add(1);
        self.validate(limits)
    }

    /// Whether this is shown valid by what differs from `old` alone (see the module docs).
    fn changes_only_validly(&self, old: &Painted, limits: &Limits, work: &mut CheckWork) -> bool {
        if count("entries", self.entries.len(), 0, MAX_ENTRIES).is_err()
            || self.base.as_ref().is_some_and(|b| count("base.runs", b.runs.len(), 0, MAX_BASE_RUNS).is_err())
        {
            return false;
        }
        let (Some(before), Some(after)) = (Stack::of(old, work), Stack::of(self, work)) else { return false };
        // Every name that was good still is.
        let names_kept = before.by_id.iter().all(|&(id, held)| match (held, after.get(id)) {
            (Named::Entry(a), Some(Named::Entry(b))) => Entry::ptr_eq(a, b) || covers(entry_segments(a, work), entry_segments(b, work)),
            (Named::Run(a), Some(Named::Run(b))) => {
                covers(own_segments(a), own_segments(b)) && covers(Some(before.run_segments(a)), Some(after.run_segments(b)))
            }
            _ => false,
        });
        if !names_kept {
            return false;
        }
        // Every content the old stack did not hold passes its own checks.
        let contents = after.by_id.iter().all(|&(id, held)| {
            let shared = match (held, before.get(id)) {
                (Named::Entry(b), Some(Named::Entry(a))) => Entry::ptr_eq(a, b),
                (Named::Run(b), Some(Named::Run(a))) => BaseRun::ptr_eq(a, b),
                _ => false,
            };
            work.contents = work.contents.saturating_add(u64::from(!shared));
            shared
                || match held {
                    Named::Entry(e) => e.validate(limits).is_ok(),
                    Named::Run(r) => r.validate().is_ok(),
                }
        });
        if !contents {
            return false;
        }
        // The base's outline, owned by its runs alone.
        let empty = Outline::empty();
        let base = self.base.as_ref().is_none_or(|b| {
            let mut owned = |i: &crate::OwnerInterval, _: &mut CheckWork| match (i.owner, after.get(i.owner.id())) {
                (Owner::BaseRun(_), Some(Named::Run(r))) => own_segments(r).is_none_or(|n| u64::from(i.segment) < n),
                _ => false,
            };
            b.outline.adds_only_valid(old.base.as_ref().map_or(&empty, |b| &b.outline), limits, &mut owned, work)
        });
        if !base {
            return false;
        }
        // The object's, each owner's segments counted once.
        let mut known: BTreeMap<Owner, Option<Option<u64>>> = BTreeMap::new();
        let mut owned = |i: &crate::OwnerInterval, work: &mut CheckWork| {
            let segments = *known.entry(i.owner).or_insert_with(|| after.segments(i.owner, work));
            segments.is_some_and(|known| known.is_none_or(|n| u64::from(i.segment) < n))
        };
        self.outline.adds_only_valid(&old.outline, limits, &mut owned, work)
    }
}
