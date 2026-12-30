//! Cleaning new vertices and pairing the edges where a region's boundary touches itself: the
//! part of the cell index ([`super`]) that decides which edge follows which.

use std::collections::BTreeSet;

use super::{CellIndex, NONE, add, ceil_div, cell, count, orient, visits};
use crate::pairing::rule;
use crate::{CellId, CellRange, GridPoint, GridRect};

/// At build, to find the edges that pass through a vertex, an edge is listed in the cells it
/// touches at the first level of cells (each twice as wide as the one before) that makes it at most
/// this many cells long: a bounded number of cells however long it is.
const LONG_EDGE: i128 = 4;

/// The cells of side `2^log2` whose closed square the edge `a → b` touches, row by row. The caller
/// takes cells that make the edge at most [`LONG_EDGE`] cells long (or the widest cells there
/// are), so both loops run a bounded number of times.
fn edge_cells(a: GridPoint, b: GridPoint, log2: u32) -> Vec<CellId> {
    let s = 1i128 << log2;
    let ((ax, ay), (bx, by)) = ((i128::from(a.x), i128::from(a.y)), (i128::from(b.x), i128::from(b.y)));
    let (dx, dy) = (bx - ax, by - ay);
    let (ymin, ymax) = (ay.min(by), ay.max(by));
    let mut out = Vec::new();
    for j in ceil_div(ymin, s) - 1..=ymax.div_euclid(s) {
        // The part of the edge in the closed row: its ends' x, as fractions over `den`.
        let (ylo, yhi) = (ymin.max(j * s), ymax.min((j + 1) * s));
        let (lo, hi, den) = if dy == 0 {
            (ax.min(bx), ax.max(bx), 1)
        } else {
            let x_at = |y: i128| (ax * dy + (y - ay) * dx) * dy.signum();
            (x_at(ylo).min(x_at(yhi)), x_at(ylo).max(x_at(yhi)), dy.abs())
        };
        for i in ceil_div(lo, den * s) - 1..=hi.div_euclid(den * s) {
            out.push(cell(i, j));
        }
    }
    out
}

impl CellIndex {
    /// Removes every vertex of `pending` that equals a neighbour or lies on the line through its
    /// neighbours, as canonical rings do ([`crate::ring`]), looking at its neighbours again; a ring
    /// left with no area goes whole. Returns the slots whose edges are to be listed. Every step
    /// removes a vertex, so this ends.
    pub(super) fn clean(&mut self, mut pending: Vec<u32>) -> Vec<u32> {
        let mut unlisted = pending.clone();
        while let Some(slot) = pending.pop() {
            if !self.alive(slot) {
                continue;
            }
            add(&mut self.work.splicing, 1);
            let (before, after) = (self.prev(slot), self.next(slot));
            if orient(self.point(before), self.point(slot), self.point(after)) != 0 {
                continue;
            }
            self.unlist(before);
            self.unlist(slot);
            self.release(slot);
            if before != slot {
                self.link(before, after);
                pending.extend([before, after]);
                unlisted.push(before);
            }
        }
        unlisted.sort_unstable();
        unlisted.dedup();
        unlisted.retain(|&slot| self.alive(slot) && !self.listed.get(slot as usize).copied().unwrap_or(false));
        unlisted
    }

    /// The local pairing rule ([`crate::pairing`], the one `boolean` applies too) at one point:
    /// `slots` are the vertices there. A point where the edges do not alternate between arriving
    /// and leaving (not a well-formed region) is left as it is. Whether it changed which edge
    /// follows which.
    pub(super) fn pair(&mut self, slots: &[u32]) -> bool {
        // The edges at the point are sorted around it: 2n of them, compared about log2(2n) times each.
        let edges = slots.len().saturating_mul(2);
        add(&mut self.work.splicing, visits(edges, edges.max(2).ilog2() as usize + 1));
        let at = self.point(slots.first().copied().unwrap_or(NONE));
        let arriving: Vec<GridPoint> = slots.iter().map(|&s| self.point(self.prev(s))).collect();
        let leaving: Vec<u32> = slots.iter().map(|&s| self.next(s)).collect();
        let ends: Vec<GridPoint> = leaving.iter().map(|&s| self.point(s)).collect();
        let Some(onward) = rule(at, &arriving, &ends) else { return false };
        let relinked = onward.iter().enumerate().any(|(i, &j)| i != j);
        for &slot in slots {
            self.unlist(slot);
        }
        for (&slot, &j) in slots.iter().zip(&onward) {
            if let Some(&to) = leaving.get(j) {
                self.link(slot, to);
            }
        }
        relinked
    }

    /// Whether the region is as the pairing rule leaves it at `points` and at every vertex lying
    /// inside the edges that start at `new` (slots whose edges are new): at each, the edges there
    /// (those that start or end at it, and those that pass through it) go on as the rule says.
    /// Reads, per point, the edges in its cell and the ring of cells around it, and per new edge
    /// the vertices in the cells it touches.
    pub(super) fn paired_at_change(&mut self, points: &[GridPoint], new: &[u32]) -> bool {
        let base = self.size.log2();
        let mut at: BTreeSet<GridPoint> = points.iter().copied().collect();
        for &slot in new {
            if !self.alive(slot) {
                continue;
            }
            let (a, b) = self.edge(slot);
            for c in edge_cells(a, b, base) {
                let mut entries: Vec<(GridPoint, u32)> = Vec::new();
                let steps = self.vertices.row(c.y, c.x, c.x, &mut entries);
                add(&mut self.work.lookups, 1 + count(entries.len()));
                add(&mut self.work.depth, steps);
                at.extend(entries.into_iter().map(|(p, _)| p).filter(|&p| p != a && p != b && orient(a, b, p) == 0 && GridRect::new(a, b).contains(p)));
            }
        }
        at.into_iter().all(|p| self.paired_at(p))
    }

    /// Whether the edges at `p` go on as the pairing rule says (see [`CellIndex::paired_at_change`]):
    /// an edge through `p` counts as one arriving there and going straight on.
    fn paired_at(&mut self, p: GridPoint) -> bool {
        let base = self.size.log2();
        let c = cell(i128::from(p.x) >> base, i128::from(p.y) >> base);
        // The cell and those around it: an edge through `p` has a vertex in them or crosses
        // their outer sides.
        let range = CellRange {
            min: CellId { x: c.x.saturating_sub(1), y: c.y.saturating_sub(1) },
            max: CellId { x: c.x.saturating_add(1), y: c.y.saturating_add(1) },
        };
        let Ok(edges) = self.edges_in(range) else { return false };
        let (mut arriving, mut leaving) = (Vec::new(), Vec::new());
        for slot in edges {
            if !self.alive(slot) {
                continue;
            }
            let (a, b) = self.edge(slot);
            if a == p {
                arriving.push(self.point(self.prev(slot)));
                leaving.push(b);
            } else if b != p && orient(a, b, p) == 0 && GridRect::new(a, b).contains(p) {
                arriving.push(a);
                leaving.push(b);
            }
        }
        if arriving.len() < 2 {
            return true;
        }
        let edges = arriving.len().saturating_mul(2);
        add(&mut self.work.splicing, visits(edges, edges.max(2).ilog2() as usize + 1));
        // Not alternating (not a well-formed region): left as it is, as `pair` leaves it.
        rule(p, &arriving, &leaving).is_none_or(|onward| onward.iter().enumerate().all(|(i, &j)| i == j))
    }

    /// The local pairing rule at every point of the region where vertices meet, or where a vertex
    /// lies inside another edge (the edge gets a vertex there, which cleaning removes again where
    /// the pairing leaves it straight). Reads the whole region; for [`CellIndex::build`]. Whether
    /// it changed which edge follows which anywhere: the region was not as the rule leaves it.
    pub(super) fn pair_everywhere(&mut self) -> bool {
        let slots = u32::try_from(self.points.len()).unwrap_or(NONE);
        // Every edge in the cells it touches at its level, then the edges that pass through a
        // vertex: listed in the vertex's cell, at their level. The edges by cell are one buffer of
        // (level, cell, edge), sorted, counted first so that it is taken within the cap.
        let base = self.size.log2();
        let log2 = |level: u32| (base + level).min(62);
        let level_of = |a: GridPoint, b: GridPoint| {
            let long = (i128::from(b.x) - i128::from(a.x)).abs().max((i128::from(b.y) - i128::from(a.y)).abs());
            let top = 62 - base;
            (0..top).find(|&level| long <= LONG_EDGE << log2(level)).unwrap_or(top)
        };
        let (mut listed, mut levels) = (0usize, 0);
        for slot in (0..slots).filter(|&slot| self.alive(slot)) {
            let (a, b) = self.edge(slot);
            let level = level_of(a, b);
            levels = levels.max(level + 1);
            listed = listed.saturating_add(edge_cells(a, b, log2(level)).len());
        }
        let Ok(mut cells) = self.grow.take::<((u32, CellId), u32)>(listed) else { return false };
        for slot in (0..slots).filter(|&slot| self.alive(slot)) {
            let (a, b) = self.edge(slot);
            let level = level_of(a, b);
            cells.extend(edge_cells(a, b, log2(level)).into_iter().map(|c| ((level, c), slot)));
        }
        cells.sort_unstable();
        let mut through: Vec<(u32, GridPoint)> = Vec::new();
        for slot in 0..slots {
            if !self.alive(slot) {
                continue;
            }
            let p = self.point(slot);
            for level in 0..levels {
                let key = (level, cell(i128::from(p.x) >> log2(level), i128::from(p.y) >> log2(level)));
                let from = cells.partition_point(|e| e.0 < key);
                for &(_, edge) in cells.get(from..).unwrap_or_default().iter().take_while(|e| e.0 == key) {
                    let (a, b) = self.edge(edge);
                    if p != a && p != b && orient(a, b, p) == 0 && crate::GridRect::new(a, b).contains(p) && self.grow.push(&mut through, (edge, p)).is_err() {
                        return false;
                    }
                }
            }
        }
        self.grow.give(cells);
        through.sort_unstable();
        through.dedup();
        let mut changed: Vec<u32> = Vec::new();
        for (edge, p) in through {
            // The edge may have been cut already: the piece that holds `p` follows it.
            let mut piece = edge;
            for _ in 0..=changed.len() {
                let (a, b) = self.edge(piece);
                if p == b {
                    break;
                }
                if orient(a, b, p) == 0 && crate::GridRect::new(a, b).contains(p) {
                    let after = self.next(piece);
                    self.unlist(piece);
                    let cut = self.alloc(p);
                    self.link(piece, cut);
                    self.link(cut, after);
                    changed.extend([piece, cut]);
                    break;
                }
                piece = self.next(piece);
            }
        }
        // The vertices by point (one buffer, sorted), and each point where several meet, in the
        // order of its vertices (disjoint, so by its first).
        let Ok(mut meeting) = self.grow.take::<(GridPoint, u32)>(self.live) else { return false };
        meeting.extend((0..u32::try_from(self.points.len()).unwrap_or(NONE)).filter(|&slot| self.alive(slot)).map(|slot| (self.point(slot), slot)));
        meeting.sort_unstable();
        let mut groups: Vec<(u32, usize, usize)> = Vec::new();
        let mut at = 0;
        while let Some(&(p, first)) = meeting.get(at) {
            let end = at + meeting.get(at..).unwrap_or_default().iter().take_while(|e| e.0 == p).count();
            if end - at > 1 && self.grow.push(&mut groups, (first, at, end)).is_err() {
                return false;
            }
            at = end;
        }
        groups.sort_unstable();
        let mut relinked = false;
        for &(_, from, to) in &groups {
            let group: Vec<u32> = meeting.get(from..to).unwrap_or_default().iter().map(|e| e.1).collect();
            relinked |= self.pair(&group);
            changed.extend(group);
        }
        self.grow.give(meeting);
        for slot in self.clean(changed) {
            self.list(slot);
        }
        relinked
    }
}
