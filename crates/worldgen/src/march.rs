//! Marching squares on a grid of field values (our own, written for this crate; HP-08 §6 "coast
//! extraction"): the area above a level, and the contours around it as closed loops.
//!
//! **The grid.** `nx × ny` nodes, row by row, node `(i, j)` at `(i·dx, j·dy)`. Around them is one
//! ring of pad nodes that are never land, so every contour closes; a crossing between a pad and a
//! border node lies on the border node, so land never reaches past the map.
//!
//! **Orientation.** Each cell is walked `(i, j) → (i+1, j) → (i+1, j+1) → (i, j+1)`. Along that
//! walk a crossing either enters land or leaves it, and each contour segment runs from a crossing
//! that leaves land to one that enters it, so land lies on the same side of every segment in every
//! cell, and a crossing on an edge two cells share is the end of a segment in one and the start
//! of a segment in the other: the segments chain into loops, and the shoelace sum of the segments
//! alone (no chaining needed) is twice the land's area, positive. A saddle (two opposite corners
//! of land) joins through the cell when the mean of its corners is land.
//!
//! **Determinism.** A crossing's position is computed from its edge alone, from the edge's lower
//! node, so both cells agree to the bit; rows are summed in order; loops start at their lowest edge
//! id. Rows may run on any worker ([`fantasymapcraft_base::parallel::map`]).

use fantasymapcraft_base::Parallel;
use fantasymapcraft_base::parallel::map;

/// Node values and the grid's spacing.
pub(crate) struct Grid {
    pub nx: usize,
    pub ny: usize,
    /// Row by row, `nx · ny` values.
    pub values: Vec<f64>,
    /// Node spacing on each axis, in quanta.
    pub dx: f64,
    pub dy: f64,
}

/// A crossing on one grid edge: its id and its position.
type Crossing = (usize, (f64, f64));

impl Grid {
    /// The value at node `(i, j)`, with `i` and `j` from −1 (the pad ring) to `nx` and `ny`;
    /// `None` is a pad.
    fn value(&self, i: isize, j: isize) -> Option<f64> {
        let (i, j) = (usize::try_from(i).ok()?, usize::try_from(j).ok()?);
        if i >= self.nx || j >= self.ny {
            return None;
        }
        self.values.get(j * self.nx + i).copied()
    }

    fn inside(&self, i: isize, j: isize, level: f64) -> bool {
        self.value(i, j).is_some_and(|v| v > level)
    }

    /// A node's position; a pad's is its neighbour's on the border.
    fn position(&self, i: isize, j: isize) -> (f64, f64) {
        let clamp = |k: isize, n: usize| k.clamp(0, isize::try_from(n).unwrap_or(isize::MAX) - 1) as f64;
        (clamp(i, self.nx) * self.dx, clamp(j, self.ny) * self.dy)
    }

    /// Horizontal edges (`(i, j)`–`(i+1, j)`, `i` in −1..nx, `j` in −1..=ny) come first.
    fn horizontal(&self, i: isize, j: isize) -> usize {
        let w = self.nx + 1;
        (j + 1) as usize * w + (i + 1) as usize
    }

    /// Vertical edges (`(i, j)`–`(i, j+1)`, `i` in −1..=nx, `j` in −1..ny).
    fn vertical(&self, i: isize, j: isize) -> usize {
        let base = (self.nx + 1) * (self.ny + 2);
        base + (j + 1) as usize * (self.nx + 2) + (i + 1) as usize
    }

    fn edge_count(&self) -> usize {
        (self.nx + 1) * (self.ny + 2) + (self.nx + 2) * (self.ny + 1)
    }

    /// Where the level crosses the edge from node `a` to node `b` (`a` the lower node), which
    /// differ in being land.
    fn crossing(&self, a: (isize, isize), b: (isize, isize), level: f64) -> (f64, f64) {
        let (pa, pb) = (self.position(a.0, a.1), self.position(b.0, b.1));
        match (self.value(a.0, a.1), self.value(b.0, b.1)) {
            (Some(va), Some(vb)) if va != vb => {
                let t = ((level - va) / (vb - va)).clamp(0.0, 1.0);
                (pa.0 + (pb.0 - pa.0) * t, pa.1 + (pb.1 - pa.1) * t)
            }
            (Some(_), None) => pa,
            (None, Some(_)) => pb,
            _ => pa,
        }
    }

    /// The contour segments of cell `(i, j)` (`i` in −1..nx, `j` in −1..ny), each as its start and
    /// end crossing.
    fn segments(&self, i: isize, j: isize, level: f64, out: &mut Vec<(Crossing, Crossing)>) {
        let corners = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
        let land = corners.map(|(a, b)| self.inside(a, b, level));
        if land.iter().all(|&l| l) || land.iter().all(|&l| !l) {
            return;
        }
        // The four edges in walking order, each with its id and its nodes in canonical order.
        let edges = [
            (self.horizontal(i, j), (i, j), (i + 1, j)),
            (self.vertical(i + 1, j), (i + 1, j), (i + 1, j + 1)),
            (self.horizontal(i, j + 1), (i, j + 1), (i + 1, j + 1)),
            (self.vertical(i, j), (i, j), (i, j + 1)),
        ];
        // (crossing, enters land)
        let mut found: Vec<(Crossing, bool)> = Vec::with_capacity(4);
        for (k, &(id, a, b)) in edges.iter().enumerate() {
            let (from, to) = (land.get(k).copied().unwrap_or(false), land.get((k + 1) % 4).copied().unwrap_or(false));
            if from != to {
                found.push(((id, self.crossing(a, b, level)), to));
            }
        }
        // Start at a crossing that enters land.
        let first = found.iter().position(|&(_, enters)| enters).unwrap_or(0);
        found.rotate_left(first);
        match found[..] {
            [(e, _), (l, _)] => out.push((l, e)),
            [(e1, _), (l1, _), (e2, _), (l2, _)] => {
                let centre = corners.iter().map(|&(a, b)| self.value(a, b).unwrap_or(f64::NEG_INFINITY)).sum::<f64>() / 4.0;
                if centre > level {
                    out.push((l1, e2));
                    out.push((l2, e1));
                } else {
                    out.push((l1, e1));
                    out.push((l2, e2));
                }
            }
            _ => {}
        }
    }

    fn row(&self, j: isize, level: f64) -> Vec<(Crossing, Crossing)> {
        let mut out = Vec::new();
        for i in -1..self.nx as isize {
            self.segments(i, j, level, &mut out);
        }
        out
    }

    fn rows(&self) -> Vec<isize> {
        (-1..self.ny as isize).collect()
    }

    /// The area of land (values above `level`), in square quanta.
    pub(crate) fn area_above(&self, level: f64, parallel: &(impl Parallel + ?Sized)) -> f64 {
        let twice: Vec<f64> = map(parallel, &self.rows(), |&j| self.row(j, level).iter().map(|&((_, a), (_, b))| a.0 * b.1 - b.0 * a.1).sum::<f64>());
        twice.iter().sum::<f64>() / 2.0
    }

    /// The contours at `level` as closed loops (each without a repeated first point), land on the
    /// same side of each; in order of their lowest edge id.
    pub(crate) fn contours(&self, level: f64, parallel: &(impl Parallel + ?Sized)) -> Vec<Vec<(f64, f64)>> {
        let rows = map(parallel, &self.rows(), |&j| self.row(j, level));
        let mut next = vec![usize::MAX; self.edge_count()];
        let mut at = vec![(0.0, 0.0); self.edge_count()];
        for ((start, p), (end, _)) in rows.into_iter().flatten() {
            if let (Some(n), Some(slot)) = (next.get_mut(start), at.get_mut(start)) {
                *n = end;
                *slot = p;
            }
        }
        let mut loops = Vec::new();
        for first in 0..next.len() {
            if next.get(first).is_none_or(|&n| n == usize::MAX) {
                continue;
            }
            let mut ring = Vec::new();
            let mut e = first;
            // Each edge is visited once; the bound only guards against a malformed chain.
            for _ in 0..next.len() {
                let Some(n) = next.get_mut(e) else { break };
                if *n == usize::MAX {
                    break;
                }
                ring.push(at.get(e).copied().unwrap_or_default());
                e = std::mem::replace(n, usize::MAX);
                if e == first {
                    break;
                }
            }
            if ring.len() >= 3 {
                loops.push(ring);
            }
        }
        loops
    }
}
