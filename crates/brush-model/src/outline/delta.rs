//! The edit between two versions of an outline, found only near what differs (P1b-D3b): what a
//! journal writes for a changed painted object in place of the object whole ([`Outline::delta`]).
//!
//! **What it finds.** The two versions are compared through the nodes they share
//! ([`Outline::compare`]). Each tree over rings is then read in ring order down to what both hold:
//! runs of rings both versions hold (a shared subtree, or one ring), and the rings only one holds.
//! The edit ([`OutlineEdit`], applied by [`Outline::splice`]) is made of those:
//!
//! - each ring only the newer version holds, as [`Piece`]s in its own order: the runs of its chunk
//!   tree both versions hold ([`super::Comparison::runs`]), as places in the old ring that holds
//!   them (found by the same read of the old rings that changed), and its own chunks, as vertices
//!   with their spans;
//! - its polygon: an outer ring is a polygon of its own; a hole's outer ring is found by one
//!   descent of the newer ring tree ([`Outline::outer_of`]), and named as a ring of the edit or,
//!   when both versions hold it, by its place in the older version (the place of the shared run
//!   that holds it there);
//! - each old outer ring that changed either is replaced by the new outer ring most of its
//!   unchanged holes belong to, or goes; its unchanged holes that belong elsewhere move
//!   ([`OutlineEdit::moved`]), found run by run, not hole by hole, but each one listed;
//! - the old holes that changed go.
//!
//! So the polygons and the order of the rings follow from the edit: the splice places each ring in
//! the canonical order, and a polygon is its outer ring and the holes that name it.
//!
//! **Checked.** The edit passes [`Outline::preflight`], is applied to the older version, and the result's tree key, ring, vertex
//! and polygon counts compared with the newer version's (keys are hashes of everything below them,
//! so equal keys say equal content). Anything else gives `None`, and the caller writes the object
//! whole: a comparison refused (repeated content), a run of rings neither version's walk explains,
//! or an edit this reading does not find. The known one is an unchanged hole that moved between two
//! polygons whose outer rings did not change: no geometric edit makes it today (a hole lies inside
//! its outer ring, which did not change), and finding it would mean reading every hole of every
//! unchanged polygon, so it is written whole, by decision. What it reads and makes is counted in [`DeltaWork`]: the comparison,
//! the descents and the splice, each local.
//!
//! **Before an edit is applied** ([`Outline::preflight`], what a reader of an edit from bytes runs
//! before [`Outline::splice`]): every ring it names exists; old pieces come only from rings the
//! edit removes or replaces (what a delta writes), each within its ring, and no two overlap, so an
//! old vertex is carried at most once; and the outline it gives, counted from the trees' sums
//! before anything is built (retained rings, old pieces, new vertices, with checked arithmetic), is
//! within the outline caps. So a small edit cannot describe a vast outline (a thousand references to
//! one long ring), and the splice's work is bounded by an outline within the caps.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::chunk::{ChunkSum, OutlineChunk, RingNode, Tree, TreeChildren};
use super::compare::{CompareWork, Comparison, RingRun, SharedRun};
use super::find::FindWork;
use super::splice::{EditRefusal, Home, OutlineEdit, Piece, RingEdit, RingRef, SpliceWork};
use super::{MAX_OUTLINE_SPANS, MAX_OUTLINE_VERTICES, Outline};
use crate::BrushModelError;
use crate::check::count;

/// What finding a delta read and made: the comparison and the walks of the ring trees, the
/// descents that find polygons, and the splice that checks the edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeltaWork {
    pub compare: CompareWork,
    pub find: FindWork,
    pub splice: SpliceWork,
}

impl DeltaWork {
    /// Everything read and made, in one count.
    pub fn total(&self) -> u64 {
        self.compare.nodes.saturating_add(self.find.total()).saturating_add(self.splice.total())
    }
}

fn addr<T: ?Sized>(a: &Arc<T>) -> usize {
    Arc::as_ptr(a).cast::<()>().addr()
}

/// A run of one version's rings, in ring order.
#[derive(Clone, Copy)]
enum Span<'a> {
    /// Rings both versions hold: a shared node of the tree over rings, or one ring.
    Shared { addr: usize, start: usize, len: usize },
    /// A ring only this version holds, at `index`.
    Own { index: usize, ring: &'a Arc<RingNode> },
}

impl Span<'_> {
    fn start(&self) -> usize {
        match self {
            Span::Shared { start, .. } => *start,
            Span::Own { index, .. } => *index,
        }
    }

    fn end(&self) -> usize {
        match self {
            Span::Shared { start, len, .. } => start + len,
            Span::Own { index, .. } => index + 1,
        }
    }
}

/// The rings of `tree` from `at` on, as runs: down the tree only through the nodes neither both
/// versions hold. `None` for a ring that is neither shared nor one the comparison found changed.
fn spans<'a>(
    tree: &'a Arc<Tree<RingNode>>,
    cmp: &Comparison<'a>,
    changed: &BTreeSet<usize>,
    at: &mut usize,
    out: &mut Vec<Span<'a>>,
    work: &mut CompareWork,
) -> Option<()> {
    work.nodes += 1;
    if tree.is_empty() {
        return Some(());
    }
    if cmp.is_shared(tree) {
        out.push(Span::Shared { addr: addr(tree), start: *at, len: tree.len() });
        *at += tree.len();
        return Some(());
    }
    match tree.children() {
        TreeChildren::Nodes(v) => {
            for n in v {
                spans(n, cmp, changed, at, out, work)?;
            }
        }
        TreeChildren::Items(v) => {
            for r in v {
                work.nodes += 1;
                if cmp.is_shared(r) {
                    out.push(Span::Shared { addr: addr(r), start: *at, len: 1 });
                } else if changed.contains(&addr(r)) {
                    out.push(Span::Own { index: *at, ring: r });
                } else {
                    return None;
                }
                *at += 1;
            }
        }
    }
    Some(())
}

/// The run of `list` (in ring order) that holds ring `i`.
fn span_at<'s, 'a>(list: &'s [Span<'a>], i: usize) -> Option<&'s Span<'a>> {
    let k = list.partition_point(|s| s.end() <= i);
    list.get(k).filter(|s| s.start() <= i)
}

/// Where ring `i` of one version is in the other: through the shared run that holds it, at the
/// same offset (`None` for a ring only this version holds).
fn across(list: &[Span<'_>], other_at: &BTreeMap<usize, usize>, i: usize) -> Option<usize> {
    match span_at(list, i)? {
        Span::Shared { addr, start, .. } => Some(other_at.get(addr)? + (i - start)),
        Span::Own { .. } => None,
    }
}

/// `chunk`'s vertices and spans added to the pieces, joined to a new piece before them.
fn push_new(pieces: &mut Vec<Piece>, chunk: &OutlineChunk) {
    if let Some(Piece::New { points, spans }) = pieces.last_mut() {
        points.extend_from_slice(chunk.points());
        spans.extend_from_slice(chunk.spans());
    } else {
        pieces.push(Piece::New { points: chunk.points().to_vec(), spans: chunk.spans().to_vec() });
    }
}

/// Old vertices `from..from + len` of ring `ring` added to the pieces, joined to an old piece
/// before them that they continue.
fn push_old(pieces: &mut Vec<Piece>, ring: usize, from: usize, len: usize) {
    if let Some(Piece::Old { ring: r, from: f, len: l }) = pieces.last_mut()
        && *r == ring
        && *f + *l == from
    {
        *l += len;
        return;
    }
    pieces.push(Piece::Old { ring, from, len });
}

/// Where an unchanged hole goes in the newer version: the polygon of a ring of the edit, or of an
/// outer ring both versions hold (by its place in the older one).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dest {
    New(usize),
    Old(usize),
}

impl Dest {
    fn home(self) -> Home {
        match self {
            Dest::New(k) => Home::HoleOf(RingRef::New(k)),
            Dest::Old(i) => Home::HoleOf(RingRef::Old(i)),
        }
    }
}

impl Outline {
    /// The edit that makes this version of `older` ([`Outline::splice`] of `older` gives it),
    /// found by reading only near what differs and checked (see [`delta`](self)); what it read and
    /// made is added to `work`. `None` when it cannot be found that way: the caller writes the
    /// outline whole. Two versions that share nothing give every ring of this one as new vertices.
    pub fn delta(&self, older: &Outline, work: &mut DeltaWork) -> Option<OutlineEdit> {
        let cmp = self.compare(older, &mut work.compare)?;
        // The same rings in the same order (an outline compared with itself or a copy of it): no
        // edit. The same rings in another order (a hole moved between polygons that did not
        // change) is not found here; the general path below gives the empty edit, refused by its
        // check.
        if cmp.same() && self.ring_tree().key() == older.ring_tree().key() && self.polygons().len() == older.polygons().len() {
            return Some(OutlineEdit::default());
        }
        let changed: BTreeSet<usize> = cmp.older_rings().iter().chain(cmp.newer_rings()).map(|r| addr(r)).collect();
        let (mut olds, mut news) = (Vec::new(), Vec::new());
        spans(older.ring_tree(), &cmp, &changed, &mut 0, &mut olds, &mut work.compare)?;
        spans(self.ring_tree(), &cmp, &changed, &mut 0, &mut news, &mut work.compare)?;
        let shared_at = |list: &[Span<'_>]| -> BTreeMap<usize, usize> {
            list.iter().filter_map(|s| if let Span::Shared { addr, start, .. } = s { Some((*addr, *start)) } else { None }).collect()
        };
        let (old_at, new_at) = (shared_at(&olds), shared_at(&news));

        // Where the old rings that changed hold the runs they share with the new ones.
        let mut old_runs: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for s in &olds {
            if let Span::Own { index, ring } = *s {
                let mut from = 0;
                for run in cmp.runs(ring, &mut work.compare) {
                    let n = run.sum().vertices;
                    if let RingRun::Shared(_) = run {
                        old_runs.entry(run.addr()).or_insert((index, from));
                    }
                    from += n;
                }
            }
        }

        // The rings only the newer version holds, by their index in it.
        let mut rings: Vec<RingEdit> = Vec::new();
        let mut made: BTreeMap<usize, usize> = BTreeMap::new();
        for s in &news {
            let Span::Own { index, ring } = *s else { continue };
            let mut pieces = Vec::new();
            for run in cmp.runs(ring, &mut work.compare) {
                match (run, old_runs.get(&run.addr())) {
                    (RingRun::Shared(_), Some(&(old, from))) => push_old(&mut pieces, old, from, run.sum().vertices),
                    (RingRun::Shared(SharedRun::Node(t)), None) => t.items().for_each(|c| push_new(&mut pieces, c)),
                    (RingRun::Shared(SharedRun::Chunk(c)) | RingRun::Own(c), _) => push_new(&mut pieces, c),
                }
            }
            made.insert(index, rings.len());
            rings.push(RingEdit { replaces: None, home: Home::Outer, pieces });
        }
        // The polygon of a ring of the newer version, by its outer ring.
        let dest = |ring: usize, work: &mut DeltaWork| -> Option<Dest> {
            let outer = self.outer_of(ring, &mut work.find)?;
            match made.get(&outer) {
                Some(&k) => Some(Dest::New(k)),
                None => across(&news, &old_at, outer).map(Dest::Old),
            }
        };
        for s in &news {
            if let Span::Own { index, ring } = *s
                && !ring.is_outer()
            {
                let home = dest(index, work)?.home();
                if let Some(r) = made.get(&index).and_then(|&k| rings.get_mut(k)) {
                    r.home = home;
                }
            }
        }

        // The old rings that changed: holes go; an outer ring is replaced by the new outer ring
        // most of its unchanged holes belong to, or goes, and the rest of them move.
        let mut removed = Vec::new();
        let mut moved = Vec::new();
        let mut replacing: BTreeSet<usize> = BTreeSet::new();
        for s in &olds {
            let Span::Own { index: o, ring } = *s else { continue };
            if !ring.is_outer() {
                removed.push(o);
                continue;
            }
            let holes = older.holes_of(o, &mut work.find);
            let mut groups: Vec<(std::ops::Range<usize>, Dest)> = Vec::new();
            let first = olds.partition_point(|s| s.end() <= holes.start);
            for s in olds.get(first..).unwrap_or_default().iter().take_while(|s| s.start() < holes.end) {
                if let Span::Shared { addr, start, len } = *s {
                    let (a, b) = (start.max(holes.start), (start + len).min(holes.end));
                    if a < b {
                        let at = new_at.get(&addr)? + (a - start);
                        groups.push((a..b, dest(at, work)?));
                    }
                }
            }
            let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
            for (r, d) in &groups {
                if let Dest::New(k) = d {
                    *counts.entry(*k).or_default() += r.len();
                }
            }
            let outer_ring = |k: usize| rings.get(k).is_some_and(|r| r.home == Home::Outer);
            let best =
                counts.iter().filter(|(k, _)| outer_ring(**k) && !replacing.contains(*k)).max_by_key(|(k, n)| (**n, std::cmp::Reverse(**k))).map(|(k, _)| *k);
            match best.and_then(|k| rings.get_mut(k).map(|r| (k, r))) {
                Some((k, r)) => {
                    r.replaces = Some(o);
                    replacing.insert(k);
                }
                None => removed.push(o),
            }
            for (r, d) in groups {
                if best.is_none_or(|k| d != Dest::New(k)) {
                    moved.extend(r.map(|h| (h, d.home())));
                }
            }
        }

        let edit = OutlineEdit { removed, rings, moved };
        // What a reader checks before it applies the edit holds for it, then the splice gives this.
        older.preflight(&edit, &mut work.find).ok()?;
        let (spliced, splice) = older.splice(&edit).ok()?;
        work.splice = splice;
        let same = spliced.ring_tree().key() == self.ring_tree().key()
            && spliced.ring_count() == self.ring_count()
            && spliced.vertex_count() == self.vertex_count()
            && spliced.span_count() == self.span_count()
            && spliced.polygons().len() == self.polygons().len();
        same.then_some(edit)
    }
}

/// What the spans of vertices `x..y` of `c` number: the spans of the edges that leave them.
fn spans_of(c: &OutlineChunk, x: usize, y: usize) -> usize {
    let (points, spans) = (c.points(), c.spans());
    // Where each vertex's spans start: its first span starts at it.
    let mut starts = Vec::with_capacity(points.len() + 1);
    starts.push(0usize);
    let mut at = 0usize;
    for p in points.iter().skip(1) {
        at = spans.iter().skip(at + 1).position(|s| s.from == *p).map_or(spans.len(), |q| at + 1 + q);
        starts.push(at);
    }
    starts.push(spans.len());
    starts.get(y).copied().unwrap_or(spans.len()).saturating_sub(starts.get(x).copied().unwrap_or(0))
}

impl Outline {
    /// Checks `edit` against this outline before it is applied (see [`delta`](self)): the rings it
    /// names exist; old pieces come from rings it removes or replaces, within them, and do not
    /// overlap; and the vertices and spans of the outline it gives, counted from the trees' sums,
    /// are within [`MAX_OUTLINE_VERTICES`] and [`MAX_OUTLINE_SPANS`]. Each read is added to `work`
    /// (a descent per ring named, two per old piece), so the check costs what the edit names, not
    /// what it describes. The counts it found.
    pub fn preflight(&self, edit: &OutlineEdit, work: &mut FindWork) -> Result<(usize, usize), BrushModelError> {
        let refused = |reason| BrushModelError::EditRefused { reason };
        let overlap = BrushModelError::OutOfRange { field: "outline edit pieces" };
        let tree = self.ring_tree();
        let height = tree.height() as u64;
        let rings = self.ring_count();
        let ring = |i: usize, work: &mut FindWork| -> Result<&RingNode, BrushModelError> {
            work.nodes += height;
            tree.find(i, &|s| s.rings).map(|(r, ..)| &**r).ok_or(refused(EditRefusal::UnknownRing))
        };
        let going: BTreeSet<usize> = edit.removed.iter().copied().chain(edit.rings.iter().filter_map(|r| r.replaces)).collect();
        if going.iter().chain(edit.moved.iter().map(|m| &m.0)).any(|&i| i >= rings) {
            return Err(refused(EditRefusal::UnknownRing));
        }
        let too_many = |field: &'static str, max: u64| BrushModelError::TooMany { field, max };
        let (mut vertices, mut spans) = (self.vertex_count(), self.span_count());
        for &i in &going {
            let r = ring(i, work)?;
            vertices = vertices.checked_sub(r.len()).ok_or(refused(EditRefusal::Inconsistent))?;
            spans = spans.checked_sub(r.chunk_tree().sum().spans).ok_or(refused(EditRefusal::Inconsistent))?;
        }
        // Old pieces by ring, as ranges of its vertices (a piece past its last vertex in two).
        let mut pieces: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
        for p in edit.rings.iter().flat_map(|r| &r.pieces) {
            match p {
                Piece::Old { ring, from, len } => {
                    if !going.contains(ring) {
                        return Err(overlap);
                    }
                    pieces.entry(*ring).or_default().push((*from, *len));
                }
                Piece::New { points, spans: s } => {
                    vertices = vertices.checked_add(points.len()).ok_or(too_many("outline vertices", MAX_OUTLINE_VERTICES))?;
                    spans = spans.checked_add(s.len()).ok_or(too_many("outline spans", MAX_OUTLINE_SPANS))?;
                }
            }
        }
        // The expanded count first: how much the old pieces describe, before any is read.
        for (&i, list) in &pieces {
            let n = ring(i, work)?.len();
            for &(from, len) in list {
                if len == 0 || len > n || from >= n {
                    return Err(refused(EditRefusal::PieceTooLong));
                }
                vertices = vertices.checked_add(len).ok_or(too_many("outline vertices", MAX_OUTLINE_VERTICES))?;
            }
        }
        count("outline vertices", vertices, 0, MAX_OUTLINE_VERTICES)?;
        for (&i, list) in &pieces {
            let r = ring(i, work)?;
            let n = r.len();
            let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(list.len() + 1);
            for &(from, len) in list {
                ranges.push((from, (from + len).min(n)));
                if from + len > n {
                    ranges.push((0, from + len - n));
                }
            }
            ranges.sort_unstable();
            if ranges.windows(2).any(|w| matches!(w, [(_, end), (next, _)] if next < end)) {
                return Err(overlap);
            }
            for (a, b) in ranges {
                work.nodes += 2 * r.chunk_tree().height() as u64;
                // A chunk the range only partly covers is read: at most two per range.
                let read = std::cell::Cell::new(0u64);
                let partial = |c: &OutlineChunk, x: usize, y: usize| {
                    read.set(read.get() + c.points().len() as u64);
                    ChunkSum::of(c.points().get(x..y).unwrap_or(&[]), spans_of(c, x, y))
                };
                let sum = r.chunk_tree().range_sum(a, b, &|s: &ChunkSum| s.vertices, &partial);
                work.vertices += read.get();
                spans = spans.checked_add(sum.spans).ok_or(too_many("outline spans", MAX_OUTLINE_SPANS))?;
            }
        }
        count("outline spans", spans, 0, MAX_OUTLINE_SPANS)?;
        Ok((vertices, spans))
    }
}
