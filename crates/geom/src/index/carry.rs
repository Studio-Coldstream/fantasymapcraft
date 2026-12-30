//! Changing a cell index with the region it holds, by the edges that changed (plan P1b-O4a): what
//! carries one index from a version of a region to the next without building it again.
//!
//! The change is given as the region's own geometry, never as the index's slots: the edges taken
//! away, and [`Stretch`]es of the new boundary, each between two edges the index holds and keeps
//! (or a whole new ring). An edge is found by its first vertex's cell and its far end, so a change
//! reads the cells of the edges it names and nothing else. Edges a stretch runs along that the
//! index already holds keep their slots (only which edge follows them changes), so an edit that
//! re-cuts a stretch without moving it costs lookups, not insertions.
//!
//! What a change leaves is checked before anything is changed: every edge it names is held, no
//! edge is named twice, and every held edge that lost a neighbour gets one from a stretch.
//! Otherwise it is refused ([`GeomError::Mismatch`]) with the index as it was. The index's
//! contents after a change are those of a fresh index of the new region, when the new region is
//! well formed and its rings pair at touching points as [`crate::boolean()`] pairs them
//! (`tests/it/carry.rs`).

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::Limits;

use super::{CellIndex, NONE, Work, add, count};
use crate::{GeomError, GridPoint};

/// A stretch of a region's new boundary, for [`CellIndex::replace`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stretch {
    /// Points `p0, p1, …, pm` (at least three): the edges `p0 → p1` and `p(m−1) → pm` are held
    /// and stay, and the boundary runs from `p1` through the points between to `p(m−1)`. Each
    /// edge along it is one the index holds (and keeps), or a new one.
    Open(Vec<GridPoint>),
    /// A ring whose every edge, its closing edge included, is held or new.
    Closed(Vec<GridPoint>),
}

/// An edge of a stretch: held (by its slot) or new (by its first vertex).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Held(u32),
    New(usize),
}

impl CellIndex {
    /// The slot of a held edge `a → b` that is not in `taken`, the lowest if several are (a
    /// region that is not well formed): its first vertex's own cell, one lookup.
    fn find_edge(&mut self, a: GridPoint, b: GridPoint, taken: &BTreeSet<u32>) -> Option<u32> {
        let log2 = self.size.log2();
        let (row, column) = (a.y >> log2, a.x >> log2);
        let mut entries = Vec::new();
        let steps = self.vertices.row(row, column, column, &mut entries);
        add(&mut self.work.lookups, 1 + count(entries.len()));
        add(&mut self.work.depth, steps);
        entries
            .into_iter()
            .filter(|&(p, slot)| p == a && !taken.contains(&slot) && self.alive(slot) && self.point(self.next(slot)) == b)
            .map(|(_, slot)| slot)
            .min()
    }

    /// Changes the index with its region: takes away the held edges `removed` and runs the
    /// boundary along `stretches` (see [`Stretch`]), every vertex within `limits`. Refused with the
    /// index as it was when an edge named is not held (or is named twice), a stretch is too short,
    /// or a held edge that loses a neighbour gets no new one ([`GeomError::Mismatch`]), and as
    /// [`CellIndex::build`] refuses past 2³⁰ vertices. Under the index's byte cap
    /// ([`CellIndex::set_cap`]), a change that would grow the index past it is refused with
    /// [`GeomError::TooMuchMemory`] before that growth, and leaves the index spoiled
    /// ([`CellIndex::is_spoiled`]). The work: one lookup per edge named, and an insertion or
    /// removal per edge that is new or goes.
    pub fn replace(&mut self, removed: &[(GridPoint, GridPoint)], stretches: &[Stretch], limits: &Limits) -> Result<Work, GeomError> {
        self.replace_inner(removed, stretches, limits, false).map(|(work, _)| work)
    }

    /// [`CellIndex::replace`], and whether the region is as the pairing rule ([`crate::pairing`])
    /// leaves it at every point the change touched: the stretches' points and the vertices that
    /// lie inside their new edges. Where the change did not reach, the region is as it was, so
    /// for an index whose region was as the rule leaves it (built and told so,
    /// [`CellIndex::build_telling`], or told so by every replace since) this says whether it
    /// still is. Work: the points' cells read, in the returned work.
    pub fn replace_telling(&mut self, removed: &[(GridPoint, GridPoint)], stretches: &[Stretch], limits: &Limits) -> Result<(Work, bool), GeomError> {
        self.replace_inner(removed, stretches, limits, true)
    }

    fn replace_inner(&mut self, removed: &[(GridPoint, GridPoint)], stretches: &[Stretch], limits: &Limits, tell: bool) -> Result<(Work, bool), GeomError> {
        self.begin()?;
        let before = self.work;
        // 1. Every edge named, found before anything changes.
        let mut taken: BTreeSet<u32> = BTreeSet::new();
        let mut gone: Vec<u32> = Vec::with_capacity(removed.len());
        for &(a, b) in removed {
            let slot = self.find_edge(a, b, &taken).ok_or(GeomError::Mismatch)?;
            taken.insert(slot);
            gone.push(slot);
        }
        let gone_set: BTreeSet<u32> = gone.iter().copied().collect();
        // The new points, and the links: which edge follows which.
        let mut fresh: Vec<GridPoint> = Vec::new();
        let mut follows: Vec<(Slot, Slot)> = Vec::new();
        let mut held_in_stretches: BTreeSet<u32> = BTreeSet::new();
        for stretch in stretches {
            let (points, closed) = match stretch {
                Stretch::Open(p) if p.len() >= 3 => (p.as_slice(), false),
                Stretch::Closed(p) if p.len() >= 3 => (p.as_slice(), true),
                _ => return Err(GeomError::Mismatch),
            };
            for p in points {
                p.check(limits)?;
            }
            let n = points.len();
            // The edges in order: for an open stretch the held edge in, those along it, the held
            // edge out; for a closed one every edge of the ring.
            let edges: Vec<(GridPoint, GridPoint)> = if closed {
                (0..n).filter_map(|i| Some((*points.get(i)?, *points.get((i + 1) % n)?))).collect()
            } else {
                points.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).collect()
            };
            let mut slots = Vec::with_capacity(edges.len());
            for (k, &(a, b)) in edges.iter().enumerate() {
                let anchor = !closed && (k == 0 || k + 1 == edges.len());
                // An anchor is held and stays; it may anchor another stretch too.
                let found = if anchor { self.find_edge(a, b, &gone_set) } else { self.find_edge(a, b, &taken) };
                let slot = match found {
                    Some(slot) => {
                        if !anchor {
                            taken.insert(slot);
                        }
                        held_in_stretches.insert(slot);
                        Slot::Held(slot)
                    }
                    None if anchor => return Err(GeomError::Mismatch),
                    None => {
                        fresh.push(a);
                        Slot::New(fresh.len() - 1)
                    }
                };
                slots.push(slot);
            }
            let pairs = if closed { slots.len() } else { slots.len() - 1 };
            for k in 0..pairs {
                if let (Some(&from), Some(&to)) = (slots.get(k), slots.get((k + 1) % slots.len())) {
                    follows.push((from, to));
                }
            }
        }
        add(&mut self.work.splicing, count(follows.len()));

        // 2. Checks: each edge gets at most one next and one previous edge, and a held edge that
        //    loses one gets another.
        let (mut has_next, mut has_prev): (BTreeMap<Slot, Slot>, BTreeMap<Slot, Slot>) = (BTreeMap::new(), BTreeMap::new());
        for &(from, to) in &follows {
            if has_next.insert(from, to).is_some() || has_prev.insert(to, from).is_some() {
                return Err(GeomError::Mismatch);
            }
        }
        // A held edge that loses its old neighbour on one side (it goes, or a stretch links it
        // to another) leaves that neighbour without one, unless the neighbour goes too or a
        // stretch links it again.
        let relinked = |slot: u32, map: &BTreeMap<Slot, Slot>| slot == NONE || gone_set.contains(&slot) || map.contains_key(&Slot::Held(slot));
        for &slot in &gone {
            if !relinked(self.prev(slot), &has_next) || !relinked(self.next(slot), &has_prev) {
                return Err(GeomError::Mismatch);
            }
        }
        for &slot in &held_in_stretches {
            let (prev, next) = (self.prev(slot), self.next(slot));
            let next_moves = has_next.get(&Slot::Held(slot)).is_some_and(|&to| to != Slot::Held(next));
            let prev_moves = has_prev.get(&Slot::Held(slot)).is_some_and(|&from| from != Slot::Held(prev));
            if (next_moves && !relinked(next, &has_prev)) || (prev_moves && !relinked(prev, &has_next)) {
                return Err(GeomError::Mismatch);
            }
        }
        if self.points.len().saturating_add(fresh.len()) >= NONE as usize / 2 {
            return Err(GeomError::TooManyVertices { cap: NONE as usize / 2 });
        }

        // 3. The change: the edges that go, the new vertices, the links, the new edges listed.
        for &slot in &gone {
            self.unlist(slot);
        }
        for &slot in &gone {
            self.release(slot);
        }
        add(&mut self.work.splicing, count(gone.len()));
        let made: Vec<u32> = fresh.iter().map(|&p| self.alloc(p)).collect();
        let resolve = |s: Slot| match s {
            Slot::Held(slot) => slot,
            Slot::New(k) => made.get(k).copied().unwrap_or(NONE),
        };
        for &(from, to) in &follows {
            self.link(resolve(from), resolve(to));
        }
        add(&mut self.work.splicing, count(made.len()));
        add(&mut self.work.emitted, count(made.len()));
        for &slot in &made {
            self.list(slot);
        }
        let paired = !tell || {
            let points: Vec<GridPoint> = stretches
                .iter()
                .flat_map(|s| match s {
                    Stretch::Open(p) | Stretch::Closed(p) => p.iter().copied(),
                })
                .collect();
            self.paired_at_change(&points, &made)
        };
        self.grown()?;
        Ok((self.work.since(&before), paired))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoolOp, BooleanBudget, CellSize, MultiPolygon, Polygon, Ring, restricted_boolean};

    fn comb(teeth: i64, at: i64) -> MultiPolygon {
        let mut points = Vec::new();
        for t in 0..teeth {
            points.extend([GridPoint::new(at + t * 40, 0), GridPoint::new(at + t * 40 + 20, 300 + t % 7), GridPoint::new(at + t * 40 + 30, 0)]);
        }
        points.extend([GridPoint::new(at + teeth * 40, -50), GridPoint::new(at, -50)]);
        let limits = Limits::default();
        MultiPolygon::new([Polygon::new(Ring::new(points, &limits).unwrap(), [])])
    }

    /// The bytes an index holds are kept as its blocks and cells change, so reading them costs
    /// nothing: after a build, restricted edits, a change by `replace` and a copy, the kept count
    /// is what counting every block and cell again gives, and a larger region holds more.
    #[test]
    fn the_kept_heap_bytes_are_what_a_recount_gives() {
        let limits = Limits::default();
        let size = CellSize::new(6).unwrap();
        let mut index = CellIndex::build(&comb(200, 0), size, &limits).unwrap();
        assert_eq!(index.heap_bytes(), index.recount_heap_bytes(), "after a build");
        for k in 0..20 {
            let body = comb(3, k * 400 + 7);
            let op = if k % 2 == 0 { BoolOp::Union } else { BoolOp::Difference };
            let _ = restricted_boolean(&mut index, &body, op, 1, &limits, &BooleanBudget::default());
            assert_eq!(index.heap_bytes(), index.recount_heap_bytes(), "after edit {k}");
        }
        // A whole new ring far away, by `replace`.
        let island = [GridPoint::new(50_000, 0), GridPoint::new(50_100, 0), GridPoint::new(50_000, 100)];
        index.replace(&[], &[Stretch::Closed(island.to_vec())], &limits).unwrap();
        assert_eq!(index.heap_bytes(), index.recount_heap_bytes(), "after a change");
        let copy = index.clone();
        assert_eq!(copy.heap_bytes(), copy.recount_heap_bytes(), "a copy");
        let small = CellIndex::build(&comb(20, 0), size, &limits).unwrap();
        assert!(small.heap_bytes() < index.heap_bytes(), "a smaller region holds less");
    }

    /// Codex's review of deep edits PR 1, P1: under a byte cap the arenas grow through `Grow`,
    /// which reserves before the push, and the kept count must take in that growth too (a count
    /// read after the reservation would miss it, and the next operation's allowance would start
    /// from too little). After a capped build, restricted edits that add and take away, a change by
    /// `replace`, and a growth refused past the cap, the kept count is what counting every block
    /// and cell again gives, and the capped index holds what the uncapped one does.
    #[test]
    fn a_capped_index_keeps_its_heap_bytes_through_growth_and_refusal() {
        let limits = Limits::default();
        let size = CellSize::new(6).unwrap();
        let (mut index, _) = CellIndex::build_capped(&comb(200, 0), size, &limits, Some(u64::MAX / 2)).unwrap();
        let mut open = CellIndex::build(&comb(200, 0), size, &limits).unwrap();
        assert_eq!(index.heap_bytes(), index.recount_heap_bytes(), "after a capped build");
        for k in 0..20 {
            let body = comb(3, k * 400 + 7);
            let op = if k % 2 == 0 { BoolOp::Union } else { BoolOp::Difference };
            let capped = restricted_boolean(&mut index, &body, op, 1, &limits, &BooleanBudget::default()).is_ok();
            let uncapped = restricted_boolean(&mut open, &body, op, 1, &limits, &BooleanBudget::default()).is_ok();
            assert_eq!(capped, uncapped, "edit {k}");
            assert_eq!(index.heap_bytes(), index.recount_heap_bytes(), "after capped edit {k}");
            assert_eq!(index.heap_bytes(), open.heap_bytes(), "edit {k}: the capped index holds what the uncapped one does");
        }
        let island = [GridPoint::new(50_000, 0), GridPoint::new(50_100, 0), GridPoint::new(50_000, 100)];
        index.replace(&[], &[Stretch::Closed(island.to_vec())], &limits).unwrap();
        assert_eq!(index.heap_bytes(), index.recount_heap_bytes(), "after a capped change");
        // Nothing beyond what it holds: the next growth is refused, and the count still holds.
        index.set_cap(Some(index.heap_bytes()));
        let far = [GridPoint::new(90_000, 0), GridPoint::new(90_100, 0), GridPoint::new(90_000, 100)];
        assert!(matches!(index.replace(&[], &[Stretch::Closed(far.to_vec())], &limits), Err(GeomError::TooMuchMemory { .. })));
        assert!(index.is_spoiled());
        assert_eq!(index.heap_bytes(), index.recount_heap_bytes(), "after a refused growth");
    }
}
