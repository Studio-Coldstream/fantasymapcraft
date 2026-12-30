//! What an operation on the cell index changed, read back as the region's own geometry (plan
//! P1b-O4b): the form [`CellIndex::replace`] takes, so that a caller that keeps the region
//! elsewhere (`brush-model`'s outline) can make the same change there, and so that the change can
//! be taken back.
//!
//! While an operation is traced, every slot that was alive before it records, the first time its
//! outgoing edge changes or it goes, its point and its next slot then; every slot made is noted.
//! A slot is **changed** when it is alive afterwards and was made or recorded: its outgoing edge
//! is new. Every other living slot keeps its edge, and no unchanged slot leads to one that went
//! (the edge into a slot that goes is always one the operation changed). So:
//!
//! - the **new boundary** is the stretches of changed slots, each between the unchanged edge that
//!   leads into it and the unchanged edge it reaches ([`Stretch::Open`]), and the rings of changed
//!   slots alone ([`Stretch::Closed`]);
//! - the **old boundary** it replaced is the same, read along each recorded slot's old next slot:
//!   the stretches between the same unchanged edges, and the old rings whose every slot was
//!   recorded;
//! - the edges that went are the recorded slots' old edges, and the edges that came are the
//!   changed slots' edges.
//!
//! Every walk steps from changed slot to changed slot, each once, so reading a change costs what
//! the operation touched.

use std::collections::{BTreeMap, BTreeSet};

use super::{CellIndex, NONE, Stretch, add, count, visits};
use crate::{GeomError, GridPoint};

/// The slots an operation changed (see the [module](self) docs).
#[derive(Debug, Default)]
pub(crate) struct Trace {
    /// Each slot alive before the operation whose edge changed or that went: its point and next
    /// slot before.
    old: BTreeMap<u32, (GridPoint, u32)>,
    /// The slots made.
    made: BTreeSet<u32>,
}

impl Trace {
    pub(super) fn born(&mut self, slot: u32) {
        self.made.insert(slot);
    }

    /// Records `slot`'s point and next slot, unless it was made or recorded before.
    pub(super) fn before(&mut self, slot: u32, point: GridPoint, next: u32) {
        if !self.made.contains(&slot) {
            self.old.entry(slot).or_insert((point, next));
        }
    }
}

/// A change to a region, as [`CellIndex::replace`] takes it: the edges taken away, by their ends,
/// and the stretches of new boundary. Both lists are sorted and a ring of new boundary is turned
/// to its least rotation, so a change does not depend on how the index numbers its slots.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub removed: Vec<(GridPoint, GridPoint)>,
    pub stretches: Vec<Stretch>,
}

impl Change {
    /// Whether the change leaves the region as it was: the same edges, linked the same way.
    pub fn is_identity(&self, undo: &Change) -> bool {
        self.stretches == undo.stretches
    }
}

/// A closed stretch turned to its least rotation: the one, of those starting at its smallest point,
/// whose points are least in order. A ring that passes its smallest point more than once (it
/// touches itself there) has several such starts, and which one a walk meets first depends on the
/// slot it started from; the least rotation does not (review of #167, P2-1). Compares rotations
/// only from the smallest point's places, each until they differ: work in the ring's length times
/// those places.
fn least_rotation(p: &[GridPoint]) -> Vec<GridPoint> {
    let n = p.len();
    let Some(&low) = p.iter().min() else { return Vec::new() };
    let at = |start: usize| p.iter().cycle().skip(start).take(n);
    let start = (0..n).filter(|&i| p.get(i) == Some(&low)).min_by(|&a, &b| at(a).cmp(at(b)).then(a.cmp(&b))).unwrap_or(0);
    at(start).copied().collect()
}

/// A stretch's points as a sort key: open stretches before closed ones, closed ones turned to
/// their least rotation.
fn sort_key(s: &Stretch) -> (u8, Vec<GridPoint>) {
    match s {
        Stretch::Open(p) => (0, p.clone()),
        Stretch::Closed(p) => (1, least_rotation(p)),
    }
}

/// Sorts stretches by [`sort_key`], closed ones turned to their least rotation; counts in
/// `steps` the points that reads: each closed stretch's length times its smallest point's places,
/// and every stretch's length times the levels of the sort.
fn sorted(mut stretches: Vec<Stretch>, steps: &mut u64) -> Vec<Stretch> {
    let levels = stretches.len().max(1).ilog2() as usize + 1;
    for s in &stretches {
        let reads = match s {
            Stretch::Open(p) => visits(p.len(), levels),
            Stretch::Closed(p) => {
                let low = p.iter().min();
                visits(p.len(), levels + p.iter().filter(|&q| Some(q) == low).count())
            }
        };
        *steps = steps.saturating_add(reads);
    }
    let mut keyed: Vec<((u8, Vec<GridPoint>), Stretch)> = stretches.drain(..).map(|s| (sort_key(&s), s)).collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.into_iter().map(|((kind, points), _)| if kind == 0 { Stretch::Open(points) } else { Stretch::Closed(points) }).collect()
}

/// One way through the slots: where each goes next and what point it has.
trait Side {
    fn next(&self, slot: u32) -> u32;
    fn point(&self, slot: u32) -> GridPoint;
    fn changed(&self, slot: u32) -> bool;
}

/// The stretches of `side`'s changed slots: from each unchanged slot that leads into a changed
/// one (`starts`), and the rings of changed slots left (`all`). `None` when a walk does not end
/// within the changed slots (a region that is not linked as a region is).
fn stretches(side: &dyn Side, starts: &[u32], all: &[u32], steps: &mut u64) -> Option<Vec<Stretch>> {
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    let mut out = Vec::new();
    let bound = all.len() + 2;
    for &a in starts {
        let mut points = vec![side.point(a)];
        let mut s = side.next(a);
        let mut walked = 0;
        while side.changed(s) {
            walked += 1;
            if walked > bound || !seen.insert(s) {
                return None;
            }
            points.push(side.point(s));
            s = side.next(s);
        }
        *steps += walked as u64 + 2;
        points.extend([side.point(s), side.point(side.next(s))]);
        out.push(Stretch::Open(points));
    }
    for &c in all {
        if seen.contains(&c) {
            continue;
        }
        let mut points = Vec::new();
        let mut s = c;
        loop {
            if points.len() > bound || !seen.insert(s) || !side.changed(s) {
                return None;
            }
            points.push(side.point(s));
            s = side.next(s);
            if s == c {
                break;
            }
        }
        *steps += points.len() as u64;
        out.push(Stretch::Closed(points));
    }
    Some(out)
}

struct After<'a> {
    index: &'a CellIndex,
    trace: &'a Trace,
}

impl Side for After<'_> {
    fn next(&self, slot: u32) -> u32 {
        self.index.next(slot)
    }

    fn point(&self, slot: u32) -> GridPoint {
        self.index.point(slot)
    }

    fn changed(&self, slot: u32) -> bool {
        self.index.alive(slot) && (self.trace.made.contains(&slot) || self.trace.old.contains_key(&slot))
    }
}

struct Before<'a> {
    index: &'a CellIndex,
    trace: &'a Trace,
}

impl Side for Before<'_> {
    fn next(&self, slot: u32) -> u32 {
        self.trace.old.get(&slot).map_or_else(|| self.index.next(slot), |o| o.1)
    }

    fn point(&self, slot: u32) -> GridPoint {
        self.trace.old.get(&slot).map_or_else(|| self.index.point(slot), |o| o.0)
    }

    fn changed(&self, slot: u32) -> bool {
        self.trace.old.contains_key(&slot)
    }
}

impl CellIndex {
    /// Starts tracing what the index's next operations change.
    pub(crate) fn start_trace(&mut self) {
        self.trace = Some(Box::default());
    }

    /// Stops tracing, and gives what changed since [`CellIndex::start_trace`] (old to new) and
    /// the change that takes it back (new to old); the steps are charged to `splicing`. Refused
    /// ([`GeomError::Mismatch`]) when the slots are not linked as a region's are; the index is
    /// then as the operation left it.
    pub(crate) fn finish_trace(&mut self) -> Result<(Change, Change), GeomError> {
        let Some(trace) = self.trace.take() else { return Ok((Change::default(), Change::default())) };
        let mut steps = 0u64;
        let after = After { index: self, trace: &trace };
        let changed_now: Vec<u32> =
            trace.made.iter().chain(trace.old.keys()).copied().filter(|&s| after.changed(s)).collect::<BTreeSet<u32>>().into_iter().collect();
        // An unchanged slot leading into a changed one starts a stretch, before and after: it
        // leads into the same slot both times, which (being changed) points back to it now
        // unless its own predecessor changed.
        let starts_now: Vec<u32> = changed_now.iter().map(|&c| self.prev(c)).filter(|&a| a != NONE && self.alive(a) && !after.changed(a)).collect();
        let new = stretches(&after, &starts_now, &changed_now, &mut steps).ok_or(GeomError::Mismatch)?;
        let before = Before { index: self, trace: &trace };
        let changed_then: Vec<u32> = trace.old.keys().copied().collect();
        let starts_then: Vec<u32> = changed_then
            .iter()
            .filter(|&&c| self.alive(c))
            .map(|&c| (self.prev(c), c))
            .filter(|&(a, c)| a != NONE && self.alive(a) && !before.changed(a) && !trace.made.contains(&a) && self.next(a) == c)
            .map(|(a, _)| a)
            .collect::<BTreeSet<u32>>()
            .into_iter()
            .collect();
        let old = stretches(&before, &starts_then, &changed_then, &mut steps).ok_or(GeomError::Mismatch)?;
        let went: Vec<(GridPoint, GridPoint)> = changed_then.iter().map(|&s| (before.point(s), before.point(before.next(s)))).collect();
        let came: Vec<(GridPoint, GridPoint)> = changed_now.iter().map(|&s| (self.point(s), self.point(self.next(s)))).collect();
        let (mut went, mut came) = (went, came);
        went.sort_unstable();
        came.sort_unstable();
        let (new, old) = (sorted(new, &mut steps), sorted(old, &mut steps));
        add(&mut self.work.splicing, steps.saturating_add(count(went.len() + came.len())));
        Ok((Change { removed: went, stretches: new }, Change { removed: came, stretches: old }))
    }
}
