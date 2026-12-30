//! A new version of an outline made from the one before and what an edit replaced, reading only
//! near the change (plan P1b-O4a): [`Outline::splice`].
//!
//! **What an edit says** ([`OutlineEdit`]): which old rings go, which rings it makes (each as
//! [`Piece`]s: runs of an old ring's vertices with their spans, and new vertices with theirs, in
//! ring order from anywhere), which polygon each new ring belongs to, and which old holes move to
//! another polygon. A ring that `replaces` an old one keeps that ring's polygon: an outer ring its
//! holes, unless they go or move.
//!
//! **What it gives**: the outline [`Outline::new`] gives for the new region and spans (equality,
//! serialized form, semantic hash, `Debug`, and the chunks and trees node for node), or a refusal
//! when the edit does not describe a canonical outline. Each ring is turned to start at its
//! smallest vertex (the canonical start, found from the trees' sums without reading the rest),
//! its chunks are cut again only within [`CHUNK_WINDOW`] of where pieces meet (a chunk cut depends
//! on nothing farther), and its tree is built over the old chunks it keeps and the new ones
//! (`seq.rs`). The rings take their places by the canonical order (polygons by their outer rings,
//! holes within their polygon), found by binary search over the tree of rings.
//!
//! **What it checks**, only where the edit changed the ring: no repeated or straight-through
//! vertex where pieces meet or in new vertices, the spans of every changed edge, the winding
//! against the ring's role (an outer ring counter-clockwise) and a non-zero area (from the trees'
//! sums), and that the rings are distinct and every hole has a polygon. Not checked (as
//! `geom::MultiPolygon` does not check): that rings do not cross and holes lie in their polygon.
//! A refusal names its check ([`EditRefusal`]).
//!
//! **Work** ([`SpliceWork`], every step counted): the vertices within a window of each place pieces
//! meet; the tree nodes on the paths to them, a few per level (`O(log n)`); and per ring placed, a
//! binary search over the rings that stay (`O(log² R)` tree steps, and the vertices each comparison
//! reads, which for distinct rings is the first few: a ring is never compared with one that goes,
//! which it may share a long run with). A replaced polygon's holes move with it as one range of the
//! ring tree, never one by one. So the work grows with what the edit touched and the height of the
//! trees, not with the length of a ring, the number of rings or the holes of the polygon changed.
//! Repeated content is the exception: a long run of equal keys in a tree is read whole.
//!
//! **Memory** ([`Outline::splice_within`], #402): under a cap, what the splice allocates is
//! charged before it is allocated, from counts it reads off the edit and the trees' sums (no copy):
//! the rings and pieces the edit names, each new vertex and span and its copies, each window of a
//! ring cut again (its points, the vertices and spans read with their whole old chunks, the chunks
//! made of them) and each tree's new levels (`seq.rs`). Charges are never handed back, so what is
//! charged is at least what the splice holds at any time; one past the cap refuses the edit before
//! it allocates (`geom`'s `TooMuchMemory`, its need all charged so far and that charge).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_geom::{GeomError, GridPoint};

use super::chunk::{
    ARC_HEADER, CELL_SETTLE, CHUNK_WINDOW, Children, ChunkSum, Item, Nodes, OutlineChunk, OutlineIndex, RingNode, Tree, area_term, chunk_key, chunk_starts_in,
};
use super::seq::{MAP_ENTRY, Room, Seg, TreeWork, build, remember_range};
use super::{Outline, OwnerSpan, cross_dot, strictly_along};
use crate::BrushModelError;
use crate::check::widest_limits;

/// A run of a new ring's vertices.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// `len` vertices of old ring `ring` from its vertex `from` (counted from its first, and on
    /// past its last to its first again), each with the spans of the edge that leaves it. The last
    /// one's spans must fit the edge to the next piece's first vertex.
    Old { ring: usize, from: usize, len: usize },
    /// New vertices, with the spans of the edges that leave them (the last one's to the next
    /// piece's first vertex), in ring order.
    New { points: Vec<GridPoint>, spans: Vec<OwnerSpan> },
}

/// A ring by its index in the old outline ([`Outline::rings`]' order) or in [`OutlineEdit::rings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RingRef {
    Old(usize),
    New(usize),
}

/// The polygon a ring belongs to: its own, as its outer ring, or another's, as a hole. An old
/// outer ring that a new one replaces stands for that ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    Outer,
    HoleOf(RingRef),
}

/// A ring an edit makes.
#[derive(Clone, Debug, PartialEq)]
pub struct RingEdit {
    /// The old ring it takes the place of, of the same role: an outer ring keeps the old one's
    /// holes (those not removed, replaced or moved).
    pub replaces: Option<usize>,
    pub home: Home,
    pub pieces: Vec<Piece>,
}

/// What an edit changed in an outline (see the [module](self) docs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutlineEdit {
    /// Old rings that go, replaced by none.
    pub removed: Vec<usize>,
    pub rings: Vec<RingEdit>,
    /// Old holes kept as they are, in another polygon.
    pub moved: Vec<(usize, Home)>,
}

/// What a splice read and made: the deterministic measure of its work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpliceWork {
    /// Vertices read (from the old chunks near a change) or made.
    pub vertices: u64,
    /// Chunks made (or found again among the old ones read).
    pub chunks: u64,
    /// The chunk and ring trees: nodes read and made.
    pub trees: TreeWork,
    /// Rings read to place rings in order, and tree steps to find them.
    pub rings: u64,
}

impl SpliceWork {
    /// Everything read and made, in one count.
    pub fn total(&self) -> u64 {
        [self.vertices, self.chunks, self.trees.read, self.trees.made, self.rings].into_iter().fold(0, u64::saturating_add)
    }
}

/// Why [`Outline::splice`] refused an edit (beside the outline's own checks: canonical form,
/// spans, caps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EditRefusal {
    /// The edit names a ring the outline does not have.
    UnknownRing,
    /// A piece is longer than its ring, or starts past its end.
    PieceTooLong,
    /// A ring turns the other way from its role (an outer ring clockwise, a hole counter-clockwise).
    WrongWinding,
    /// A ring replaces one of the other role.
    RoleChanged,
    /// An old ring is removed, replaced or moved more than once.
    NamedTwice,
    /// A hole's home is not an outer ring.
    HomeNotOuter,
    /// A hole's home is an old ring that goes.
    HomeGoes,
    /// An outer ring is moved (only holes move), or a moved hole is given no polygon.
    NotAHoleMove,
    /// An outer ring goes and leaves one of its holes without a polygon.
    OrphanHole,
    /// Two rings of the result are the same.
    SameRings,
    /// The result is not consistent with itself (never seen: a guard).
    Inconsistent,
}

const fn refused(reason: EditRefusal) -> BrushModelError {
    BrushModelError::EditRefused { reason }
}

/// How far a chunk cut reads from it (the window, and the cell rule's settling) and a margin.
const REACH: usize = CHUNK_WINDOW + CELL_SETTLE + 2;
/// Rings shorter than this are cut whole: their windows reach across them.
const SMALL: usize = 4 * CHUNK_WINDOW;

/// One entry of a set of positions, in a B-tree node at a third full.
const SET_ENTRY: u64 = 3 * size_of::<usize>() as u64;
/// A boxed reader of a ring's points ([`points_from`]), as comparing two candidate starts holds
/// them: its iterator and allocation.
const BOXED_READER: u64 = 256;
/// What a splice holds per ring or piece the edit names (removed, moved, made, or a piece of a
/// made ring): its entries in the lists and maps of rings named, gone, replaced, holes and places,
/// and a made ring's node (the paths of the ring tree remembered near it are charged with the
/// tree's height).
const NAME_BYTES: u64 = 8 * MAP_ENTRY + size_of::<RingNode>() as u64 + ARC_HEADER;
/// What a ring's build holds per piece: its runs (one more where it wraps past the ring's end) in
/// the pieces, the turned and the joined lists, their sums and starts, the positions checked where
/// runs meet, an interior, the first level's pieces, and the readers comparing starts.
const PIECE_BYTES: u64 = 6 * size_of::<VSeg<'static>>() as u64
    + 2 * size_of::<ChunkSum>() as u64
    + 2 * size_of::<usize>() as u64
    + 4 * SET_ENTRY
    + 2 * size_of::<Interior<'static>>() as u64
    + 4 * size_of::<Seg<'static, OutlineChunk>>() as u64
    + 4 * BOXED_READER;
/// A new vertex: in the pieces, turned and joined (a joined list may hold twice its length while it
/// grows), with its list of spans, and its entry in the set of positions checked.
const NEW_VERTEX_BYTES: u64 = 4 * (size_of::<GridPoint>() + size_of::<Vec<OwnerSpan>>()) as u64 + SET_ENTRY;
/// A new span, in the same lists.
const NEW_SPAN_BYTES: u64 = 4 * size_of::<OwnerSpan>() as u64;
/// One old chunk's vertices with their spans, read whole ([`chunk_entries`]) where a single vertex
/// is asked for.
const CHUNK_ENTRIES: u64 = CHUNK_WINDOW as u64 * size_of::<(GridPoint, &[OwnerSpan])>() as u64;
/// A position of a window cut again: its point and key read, and its mark and cut.
const WINDOW_POSITION: u64 = (size_of::<GridPoint>() + 2 * size_of::<u64>() + 1) as u64;
/// A vertex read with its spans into a window (twice: the run read and the window's list), and its
/// point in the chunk made (as it is gathered and as the chunk keeps it).
const WINDOW_VERTEX: u64 = 2 * size_of::<(GridPoint, Vec<OwnerSpan>)>() as u64 + 2 * size_of::<GridPoint>() as u64;
/// A span read into a window: its copy with its vertex, gathered for the chunk made (twice, as the
/// list grows), and as the chunk keeps it.
const WINDOW_SPAN: u64 = 4 * size_of::<OwnerSpan>() as u64;
/// An old chunk a window reads: in the lists of chunks seen and found, its entry by key, and the
/// node above it remembered.
const CHUNK_READ: u64 = 2 * size_of::<Arc<OutlineChunk>>() as u64 + 2 * MAP_ENTRY;
/// A chunk made: the chunk and its `Arc`, its place in the first level and its start.
const CHUNK_MADE: u64 = (size_of::<OutlineChunk>() + size_of::<Arc<OutlineChunk>>() + size_of::<usize>()) as u64 + ARC_HEADER;

fn vertices_of(s: &ChunkSum) -> usize {
    s.vertices
}

/// A run of a new ring: old vertices `from..from + len` of `ring` (not past its end), or new ones.
#[derive(Clone)]
enum VSeg<'a> {
    Old { ring: &'a Arc<RingNode>, from: usize, len: usize },
    New { points: Vec<GridPoint>, spans: Vec<Vec<OwnerSpan>> },
}

impl VSeg<'_> {
    fn len(&self) -> usize {
        match self {
            VSeg::Old { len, .. } => *len,
            VSeg::New { points, .. } => points.len(),
        }
    }

    /// Its vertices' sum ([`ChunkSum`]).
    fn sum(&self) -> ChunkSum {
        match self {
            VSeg::Old { ring, from, len } => {
                ring.chunk_tree().range_sum(*from, from + len, &vertices_of, &|c: &OutlineChunk, a, b| ChunkSum::of(c.points().get(a..b).unwrap_or(&[]), 0))
            }
            VSeg::New { points, .. } => ChunkSum::of(points, 0),
        }
    }
}

/// The spans of each vertex of a chunk (those of the edge that leaves it), as the chunk holds
/// them: a vertex's spans end where a span starts at the next vertex.
fn chunk_entries(c: &OutlineChunk) -> Vec<(GridPoint, &[OwnerSpan])> {
    let (points, spans) = (c.points(), c.spans());
    let mut at = 0usize;
    let mut out = Vec::with_capacity(points.len());
    for (k, &p) in points.iter().enumerate() {
        let end = match points.get(k + 1) {
            Some(&b) => spans.iter().skip(at + 1).position(|s| s.from == b).map_or(spans.len(), |q| at + 1 + q),
            None => spans.len(),
        };
        out.push((p, spans.get(at..end).unwrap_or(&[])));
        at = end;
    }
    out
}

/// Vertices `from..from + len` of `ring`, with their spans, the chunks read added to `seen`.
fn old_entries(ring: &RingNode, from: usize, len: usize, seen: &mut Vec<Arc<OutlineChunk>>, work: &mut SpliceWork) -> Vec<(GridPoint, Vec<OwnerSpan>)> {
    let tree = ring.chunk_tree();
    let Some((_, index, start)) = tree.find(from, &vertices_of) else { return Vec::new() };
    let mut out = Vec::with_capacity(len);
    let mut skip = from - start;
    for c in tree.items_from(index) {
        seen.push(Arc::clone(c));
        for (p, s) in chunk_entries(c).into_iter().skip(skip) {
            if out.len() == len {
                break;
            }
            out.push((p, s.to_vec()));
        }
        skip = 0;
        if out.len() == len {
            break;
        }
    }
    work.vertices += out.len() as u64;
    out
}

/// Vertices `from..from + len` of `ring`, points only.
fn old_points(ring: &RingNode, from: usize, len: usize) -> impl Iterator<Item = GridPoint> + '_ {
    let tree = ring.chunk_tree();
    let (index, skip) = tree.find(from, &vertices_of).map_or((tree.len, 0), |(_, i, s)| (i, from - s));
    tree.items_from(index).flat_map(|c| c.points().iter().copied()).skip(skip).take(len)
}

/// The positions in `from..to` of `ring` where its vertex is `m`, the smallest it has there: down
/// the nodes whose smallest vertex is not greater.
fn find_point(tree: &Tree<OutlineChunk>, offset: usize, from: usize, to: usize, m: GridPoint, out: &mut Vec<usize>, work: &mut SpliceWork) {
    let end = offset + tree.sum.vertices;
    // A node whose smallest vertex is greater holds none; one partly in the range may hold a
    // smaller one outside it.
    if to <= offset || end <= from || tree.sum.low > m {
        return;
    }
    work.trees.read += 1;
    let mut at = offset;
    match &tree.children {
        Children::Items(v) => {
            for c in v {
                if c.sum().low <= m {
                    work.vertices += c.points().len() as u64;
                    out.extend(c.points().iter().enumerate().map(|(k, &p)| (k + at, p)).filter(|&(k, p)| p == m && (from..to).contains(&k)).map(|(k, _)| k));
                }
                at += c.points().len();
            }
        }
        Children::Nodes(v) => {
            for n in v {
                find_point(n, at, from, to, m, out, work);
                at += n.sum.vertices;
            }
        }
    }
}

/// The ring's points from run `seg`, offset `off`, cyclically: `n` of them.
fn points_from<'b>(segs: &'b [VSeg<'_>], seg: usize, off: usize) -> impl Iterator<Item = GridPoint> + 'b {
    let piece = |s: &'b VSeg<'_>, skip: usize, take: usize| -> Box<dyn Iterator<Item = GridPoint> + 'b> {
        match s {
            VSeg::Old { ring, from, len } => Box::new(old_points(ring, from + skip, take.min(len.saturating_sub(skip)))),
            VSeg::New { points, .. } => Box::new(points.iter().copied().skip(skip).take(take)),
        }
    };
    let first = segs.get(seg).map(|s| piece(s, off, usize::MAX));
    let rest = segs.iter().skip(seg + 1).chain(segs.iter().take(seg)).map(move |s| piece(s, 0, usize::MAX));
    let back = segs.get(seg).map(|s| piece(s, 0, off));
    first.into_iter().chain(rest).chain(back).flatten()
}

/// The runs turned to start at the canonical first vertex: the smallest, and of several equal
/// ones the one whose rotation is smallest ([`fantasymapcraft_geom::Ring`]).
fn rotate_canonical<'a>(segs: Vec<VSeg<'a>>, sums: &[ChunkSum], work: &mut SpliceWork) -> Vec<VSeg<'a>> {
    let Some(m) = sums.iter().filter(|s| s.vertices > 0).map(|s| s.low).min() else { return segs };
    // Every place the smallest vertex is: (run, offset).
    let mut at: Vec<(usize, usize)> = Vec::new();
    for (i, (seg, sum)) in segs.iter().zip(sums).enumerate() {
        if sum.vertices == 0 || sum.low != m {
            continue;
        }
        match seg {
            VSeg::Old { ring, from, len } => {
                let mut found = Vec::new();
                find_point(ring.chunk_tree(), 0, *from, from + len, m, &mut found, work);
                at.extend(found.into_iter().map(|k| (i, k - from)));
            }
            VSeg::New { points, .. } => at.extend(points.iter().enumerate().filter(|&(_, &p)| p == m).map(|(k, _)| (i, k))),
        }
    }
    let n: usize = segs.iter().map(VSeg::len).sum();
    let mut best = at.first().copied().unwrap_or((0, 0));
    for &cand in at.iter().skip(1) {
        let ord = cmp_counted(points_from(&segs, cand.0, cand.1).take(n), points_from(&segs, best.0, best.1).take(n), &mut work.vertices);
        if ord == Ordering::Less {
            best = cand;
        }
    }
    let (seg, off) = best;
    if seg == 0 && off == 0 {
        return segs;
    }
    let split = |s: &VSeg<'a>, a: usize, b: usize| -> VSeg<'a> {
        match s {
            VSeg::Old { ring, from, .. } => VSeg::Old { ring, from: from + a, len: b - a },
            VSeg::New { points, spans } => VSeg::New { points: points.get(a..b).unwrap_or(&[]).to_vec(), spans: spans.get(a..b).unwrap_or(&[]).to_vec() },
        }
    };
    let mut out = Vec::with_capacity(segs.len() + 1);
    if let Some(s) = segs.get(seg) {
        out.push(split(s, off, s.len()));
    }
    out.extend(segs.iter().skip(seg + 1).cloned());
    out.extend(segs.iter().take(seg).cloned());
    if let Some(s) = segs.get(seg).filter(|_| off > 0) {
        out.push(split(s, 0, off));
    }
    out.retain(|s| s.len() > 0);
    out
}

/// Neighbouring old runs that continue each other in one ring, joined.
fn join_runs(segs: Vec<VSeg<'_>>) -> Vec<VSeg<'_>> {
    let mut out: Vec<VSeg<'_>> = Vec::with_capacity(segs.len());
    for s in segs {
        if let (Some(VSeg::Old { ring: r0, from: f0, len: l0 }), VSeg::Old { ring, from, len }) = (out.last_mut(), &s)
            && Arc::ptr_eq(r0, ring)
            && *f0 + *l0 == *from
        {
            *l0 += len;
            continue;
        }
        if let (Some(VSeg::New { points: p0, spans: s0 }), VSeg::New { points, spans }) = (out.last_mut(), &s) {
            p0.extend(points);
            s0.extend(spans.iter().cloned());
            continue;
        }
        out.push(s);
    }
    out
}

/// Whether the run after `a` is the one that follows it in its own ring, so the edge between them
/// is an old edge, with its spans.
fn continues(a: &VSeg<'_>, b: &VSeg<'_>) -> bool {
    match (a, b) {
        (VSeg::Old { ring: r0, from: f0, len: l0 }, VSeg::Old { ring, from, .. }) => Arc::ptr_eq(r0, ring) && (f0 + l0) % ring.len().max(1) == *from,
        _ => false,
    }
}

/// Reads of a new ring's points by position, through its runs.
struct Reader<'s, 'a> {
    segs: &'s [VSeg<'a>],
    starts: Vec<usize>,
    n: usize,
}

impl<'s, 'a> Reader<'s, 'a> {
    fn new(segs: &'s [VSeg<'a>]) -> Self {
        let mut starts = Vec::with_capacity(segs.len());
        let mut n = 0;
        for s in segs {
            starts.push(n);
            n += s.len();
        }
        Reader { segs, starts, n }
    }

    /// The run holding position `i` (taken cyclically), and the offset in it.
    fn locate(&self, i: usize) -> Option<(usize, usize)> {
        let i = i % self.n.max(1);
        let k = self.starts.partition_point(|&s| s <= i).checked_sub(1)?;
        Some((k, i - self.starts.get(k)?))
    }

    /// Point `i` (cyclically).
    fn point(&self, i: usize, work: &mut SpliceWork) -> Option<GridPoint> {
        let (k, off) = self.locate(i)?;
        work.vertices += 1;
        match self.segs.get(k)? {
            VSeg::Old { ring, from, .. } => old_points(ring, from + off, 1).next(),
            VSeg::New { points, .. } => points.get(off).copied(),
        }
    }

    /// Points `a..b` (not past the end), and the old chunks read.
    fn points(&self, a: usize, b: usize, work: &mut SpliceWork) -> Vec<GridPoint> {
        let mut out = Vec::with_capacity(b.saturating_sub(a));
        let mut i = a;
        while i < b {
            let Some((k, off)) = self.locate(i) else { break };
            let Some(seg) = self.segs.get(k) else { break };
            let take = (seg.len() - off).min(b - i);
            match seg {
                VSeg::Old { ring, from, .. } => out.extend(old_points(ring, from + off, take)),
                VSeg::New { points, .. } => out.extend(points.get(off..off + take).unwrap_or(&[])),
            }
            i += take;
        }
        work.vertices += out.len() as u64;
        out
    }

    /// Points `a..b` with their spans, the old chunks read added to `seen`.
    fn entries(&self, a: usize, b: usize, seen: &mut Vec<Arc<OutlineChunk>>, work: &mut SpliceWork) -> Vec<(GridPoint, Vec<OwnerSpan>)> {
        let mut out = Vec::with_capacity(b.saturating_sub(a));
        let mut i = a;
        while i < b {
            let Some((k, off)) = self.locate(i) else { break };
            let Some(seg) = self.segs.get(k) else { break };
            let take = (seg.len() - off).min(b - i);
            match seg {
                VSeg::Old { ring, from, .. } => out.extend(old_entries(ring, from + off, take, seen, work)),
                VSeg::New { points, spans } => {
                    out.extend(points.iter().zip(spans).skip(off).take(take).map(|(&p, s)| (p, s.clone())));
                    work.vertices += take as u64;
                }
            }
            i += take;
        }
        out
    }
}

/// `Ok` if the vertex `v` between `u` and `w` keeps a ring canonical: not repeated by the next and
/// not straight through.
fn canonical_at(u: GridPoint, v: GridPoint, w: GridPoint) -> Result<(), BrushModelError> {
    let (cross, _) = cross_dot(u, v, w);
    if v == w || cross == 0 { Err(BrushModelError::NotCanonical) } else { Ok(()) }
}

/// `Ok` if `spans` own the edge `a → b`: the first from `a`, the others strictly along it in
/// order, each interval valid.
fn spans_fit(a: GridPoint, b: GridPoint, spans: &[OwnerSpan]) -> Result<(), BrushModelError> {
    let mut it = spans.iter();
    let first = it.next().ok_or(BrushModelError::SpansMisaligned)?;
    if first.from != a {
        return Err(BrushModelError::SpansMisaligned);
    }
    first.interval.validate()?;
    let mut at = a;
    for s in it {
        if !strictly_along(a, b, at, s.from) {
            return Err(BrushModelError::SpansMisaligned);
        }
        s.interval.validate()?;
        at = s.from;
    }
    Ok(())
}

/// A new piece's spans split by vertex, the last vertex's edge running to `next`; `None` unless
/// they follow the piece's edges exactly.
fn split_spans(points: &[GridPoint], spans: &[OwnerSpan], next: GridPoint) -> Option<Vec<Vec<OwnerSpan>>> {
    let mut out = Vec::with_capacity(points.len());
    let mut at = 0usize;
    for (k, &a) in points.iter().enumerate() {
        let b = points.get(k + 1).copied().unwrap_or(next);
        if spans.get(at)?.from != a {
            return None;
        }
        let start = at;
        let mut from = a;
        at += 1;
        while let Some(s) = spans.get(at).filter(|s| strictly_along(a, b, from, s.from)) {
            from = s.from;
            at += 1;
        }
        out.push(spans.get(start..at)?.to_vec());
    }
    (at == spans.len()).then_some(out)
}

/// Old chunks kept as they are in a new ring: where they start and end in it, the old ring's
/// chunk tree, and their indexes there, from and to.
type Interior<'t> = (usize, usize, &'t Arc<Tree<OutlineChunk>>, usize, usize);

/// What reading positions `a..b` of a new ring (its runs `segs`, starting at `starts`) copies
/// ([`Reader::entries`]): the spans, counted from the old trees' sums with an old run's chunks at
/// its ends whole; the old chunks read; and the old runs read. Counts, not copies: two descents
/// and a range sum per old run, a new run's span lists.
fn tally(segs: &[VSeg<'_>], starts: &[usize], a: usize, b: usize) -> (u64, u64, u64) {
    let (mut spans, mut chunks, mut olds) = (0u64, 0u64, 0u64);
    for (k, seg) in segs.iter().enumerate() {
        let o = starts.get(k).copied().unwrap_or(0);
        let (x, y) = (a.max(o), b.min(o + seg.len()));
        if x >= y {
            continue;
        }
        match seg {
            VSeg::Old { ring, from, .. } => {
                let tree = ring.chunk_tree();
                let (p, q) = (from + x - o, from + y - o);
                if let (Some((_, i, _)), Some((_, j, _))) = (tree.find(p, &vertices_of), tree.find(q - 1, &vertices_of)) {
                    chunks = chunks.saturating_add((j + 1).saturating_sub(i) as u64);
                }
                spans = spans.saturating_add(tree.range_sum(p, q, &vertices_of, &|c: &OutlineChunk, _, _| c.sum()).spans as u64);
                olds += 1;
            }
            VSeg::New { spans: lists, .. } => {
                let here = lists.get(x - o..y - o).unwrap_or(&[]).iter().map(Vec::len).fold(0usize, usize::saturating_add);
                spans = spans.saturating_add(here as u64);
            }
        }
    }
    (spans, chunks, olds)
}

/// A ring of an edit, built: its pieces resolved against the old rings, turned to its canonical
/// start, checked where it changed, and its chunks cut again near the changes; refused for memory
/// before it allocates past `room` (see the [module](self) docs).
fn build_ring(
    pieces: &[Piece],
    old: &BTreeMap<usize, Arc<RingNode>>,
    outer: bool,
    work: &mut SpliceWork,
    room: &Room,
) -> Result<Arc<RingNode>, BrushModelError> {
    // The pieces, the new vertices and spans with their copies, and one old chunk read whole.
    let (mut points, mut spans) = (0u64, 0u64);
    for piece in pieces {
        if let Piece::New { points: p, spans: s } = piece {
            points = points.saturating_add(p.len() as u64);
            spans = spans.saturating_add(s.len() as u64);
        }
    }
    room.charge(
        (pieces.len() as u64)
            .saturating_mul(PIECE_BYTES)
            .saturating_add(points.saturating_mul(NEW_VERTEX_BYTES))
            .saturating_add(spans.saturating_mul(NEW_SPAN_BYTES))
            .saturating_add(CHUNK_ENTRIES),
    )?;
    // The pieces' first points, for the spans of the edge that leaves each piece's last vertex.
    let first_of = |p: &Piece| -> Option<GridPoint> {
        match p {
            Piece::Old { ring, from, .. } => old.get(ring).and_then(|r| old_points(r, *from % r.len().max(1), 1).next()),
            Piece::New { points, .. } => points.first().copied(),
        }
    };
    let mut segs: Vec<VSeg<'_>> = Vec::new();
    for (k, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Old { ring, from, len } => {
                let r = old.get(ring).ok_or(refused(EditRefusal::UnknownRing))?;
                let n = r.len();
                if *len == 0 || *len > n || *from >= n {
                    return Err(refused(EditRefusal::PieceTooLong));
                }
                segs.push(VSeg::Old { ring: r, from: *from, len: (*len).min(n - from) });
                if from + len > n {
                    segs.push(VSeg::Old { ring: r, from: 0, len: from + len - n });
                }
            }
            Piece::New { points, spans } => {
                if points.is_empty() {
                    continue;
                }
                let next = (1..=pieces.len()).find_map(|d| pieces.get((k + d) % pieces.len()).and_then(first_of)).ok_or(BrushModelError::SpansMisaligned)?;
                let limits = widest_limits();
                for p in points {
                    p.check(&limits)?;
                }
                let split = split_spans(points, spans, next).ok_or(BrushModelError::SpansMisaligned)?;
                for s in spans {
                    s.interval.validate()?;
                }
                segs.push(VSeg::New { points: points.clone(), spans: split });
            }
        }
    }
    let n: usize = segs.iter().map(VSeg::len).sum();
    if n < 3 {
        return Err(GeomError::TooFewVertices.into());
    }
    let sums: Vec<ChunkSum> = segs.iter().map(VSeg::sum).collect();
    work.trees.read += 2 * segs.len() as u64;
    let total = sums.iter().fold(ChunkSum::default(), |a, &b| OutlineChunk::join(a, b));
    let area = total.area + area_term(total.last, total.first);
    if area == 0 {
        return Err(GeomError::ZeroArea.into());
    }
    if (area > 0) != outer {
        return Err(refused(EditRefusal::WrongWinding));
    }
    let segs = join_runs(rotate_canonical(segs, &sums, work));
    // One whole old ring, as it was: that ring.
    if let [VSeg::Old { ring, from: 0, len }] = segs.as_slice()
        && *len == ring.len()
        && ring.is_outer() == outer
    {
        return Ok(Arc::clone(ring));
    }
    let reader = Reader::new(&segs);
    // Checks where the ring changed: every new vertex, and the vertices on both sides of each
    // place where runs meet otherwise than in their own ring.
    let mut check: BTreeSet<usize> = BTreeSet::new();
    let m = segs.len();
    for (k, seg) in segs.iter().enumerate() {
        let start = reader.starts.get(k).copied().unwrap_or(0);
        if let VSeg::New { .. } = seg {
            check.extend(start..start + seg.len());
        }
        let next = segs.get((k + 1) % m);
        if next.is_none_or(|b| !continues(seg, b)) {
            check.extend([start + seg.len() - 1, (start + seg.len()) % n]);
        }
    }
    // Old vertices whose next vertex is another than in their own ring: their spans own a new edge.
    let mut new_edge: BTreeSet<usize> = BTreeSet::new();
    for (k, seg) in segs.iter().enumerate() {
        let start = reader.starts.get(k).copied().unwrap_or(0);
        if let VSeg::Old { .. } = seg
            && segs.get((k + 1) % m).is_none_or(|b| !continues(seg, b))
        {
            new_edge.insert(start + seg.len() - 1);
        }
    }
    let mut seen: Vec<Arc<OutlineChunk>> = Vec::new();
    for &i in &check {
        let (u, v, w) = (reader.point(i + n - 1, work), reader.point(i, work), reader.point(i + 1, work));
        let (Some(u), Some(v), Some(w)) = (u, v, w) else { return Err(BrushModelError::NotCanonical) };
        canonical_at(u, v, w)?;
        if new_edge.contains(&i)
            && let Some((k, off)) = reader.locate(i)
            && let Some(VSeg::Old { ring, from, .. }) = segs.get(k)
        {
            // The vertex with its spans (at most its chunk's), and the chunk seen; with no cap,
            // nothing is charged and its chunk not found for it.
            if !room.unlimited() {
                let held = ring.chunk_tree().find(from + off, &vertices_of).map_or(0, |(c, ..)| c.spans().len() as u64);
                room.charge(held.saturating_mul(size_of::<OwnerSpan>() as u64).saturating_add(WINDOW_VERTEX).saturating_add(CHUNK_READ))?;
            }
            let entry = old_entries(ring, from + off, 1, &mut seen, work);
            spans_fit(v, w, entry.first().map_or(&[][..], |e| e.1.as_slice()))?;
        }
    }

    // Interiors: old chunks whose cuts no change reaches, kept as they are.
    let wrap_free = n >= SMALL
        && match (segs.first(), segs.last()) {
            (Some(VSeg::Old { ring: r0, from: 0, len: l0 }), Some(VSeg::Old { ring: r1, from: f1, len: l1 })) => {
                Arc::ptr_eq(r0, r1) && f1 + l1 == r1.len() && *l0 >= CELL_SETTLE && *l1 >= CELL_SETTLE && m > 1
            }
            _ => false,
        };
    let mut interiors: Vec<Interior<'_>> = Vec::new();
    for (k, seg) in segs.iter().enumerate() {
        let VSeg::Old { ring, from, len } = seg else { continue };
        if n < SMALL || ring.len() < SMALL {
            continue;
        }
        let o = reader.starts.get(k).copied().unwrap_or(0);
        let (left_free, right_free) = (k == 0 && wrap_free, k + 1 == m && wrap_free);
        let lo = from + if left_free { 0 } else { REACH };
        let Some(hi) = (from + len).checked_sub(if right_free { 0 } else { REACH }) else { continue };
        if lo >= hi {
            continue;
        }
        let tree = ring.chunk_tree();
        let Some((c, ci, cs)) = tree.find(lo, &vertices_of) else { continue };
        let (q_index, q_at) = if cs < lo { (ci + 1, cs + c.points().len()) } else { (ci, cs) };
        let (p_index, p_at) = if right_free {
            (tree.len, ring.len())
        } else {
            let Some((_, cj, sj)) = tree.find(hi - 1, &vertices_of) else { continue };
            (cj, sj)
        };
        work.trees.read += 2 * tree.height() as u64;
        if q_at < p_at && q_index < p_index {
            interiors.push((o + q_at - from, o + p_at - from, tree, q_index, p_index));
        }
    }

    // The buffers between interiors, cut again.
    let mut chunks_seen: Nodes<OutlineChunk> = Nodes::new();
    let mut found: BTreeMap<u64, Vec<Arc<OutlineChunk>>> = BTreeMap::new();
    let mut level0: Vec<Seg<'_, OutlineChunk>> = Vec::new();
    let mut at = 0usize;
    let head = reader.points(0, CELL_SETTLE.min(n), work);
    let tail_from = n.saturating_sub(CELL_SETTLE);
    let tail = reader.points(tail_from, n, work);
    let ends = interiors.iter().map(|&(s, e, ..)| (s, e)).chain([(n, n)]);
    for (k, (start, end)) in ends.enumerate() {
        if at < start {
            // Buffer `at..start`: its points and keys within a window on each side, and its cuts.
            room.charge(((start - at) as u64).saturating_add(2 * CHUNK_WINDOW as u64 + 1).saturating_mul(WINDOW_POSITION))?;
            let (lo, hi) = (at.saturating_sub(CHUNK_WINDOW), (start + CHUNK_WINDOW).min(n));
            let near = reader.points(lo, hi, work);
            let point = |i: usize| -> Option<GridPoint> {
                if (lo..hi).contains(&i) {
                    near.get(i - lo).copied()
                } else if i < CELL_SETTLE {
                    head.get(i).copied()
                } else {
                    i.checked_sub(tail_from).and_then(|j| tail.get(j)).copied()
                }
            };
            let cuts = chunk_starts_in(&point, n, at, start).ok_or(refused(EditRefusal::Inconsistent))?;
            // Both ends of a buffer are cuts: the ring's ends, or an interior's.
            let ok_start = cuts.first() == Some(&at);
            let ok_end = start == n || cuts.last() == Some(&start);
            if !ok_start || !ok_end {
                return Err(refused(EditRefusal::Inconsistent));
            }
            // Its vertices and spans read, the old chunks read and the paths above them
            // remembered, and the chunks made.
            if !room.unlimited() {
                let (spans, chunks, olds) = tally(&segs, &reader.starts, at, start);
                let height = segs.iter().map(|s| if let VSeg::Old { ring, .. } = s { ring.chunk_tree().height() } else { 0 }).max().unwrap_or(0);
                room.charge(
                    ((start - at) as u64)
                        .saturating_mul(WINDOW_VERTEX)
                        .saturating_add(spans.saturating_mul(WINDOW_SPAN))
                        .saturating_add(chunks.saturating_mul(CHUNK_READ))
                        .saturating_add(olds.saturating_mul(2 * height as u64 + 2).saturating_mul(MAP_ENTRY))
                        .saturating_add(CHUNK_ENTRIES)
                        .saturating_add((cuts.len() as u64).saturating_mul(CHUNK_MADE)),
                )?;
            }
            let mut seen: Vec<Arc<OutlineChunk>> = Vec::new();
            let entries = reader.entries(at, start, &mut seen, work);
            // The old trees' nodes over the chunks read, so that a node over the same chunks is
            // that node.
            for (k, seg) in segs.iter().enumerate() {
                let VSeg::Old { ring, from, len } = seg else { continue };
                let o = reader.starts.get(k).copied().unwrap_or(0);
                let (a, b) = (at.max(o), start.min(o + len));
                if a < b {
                    let tree = ring.chunk_tree();
                    if let (Some((_, ca, _)), Some((_, cb, _))) = (tree.find(from + a - o, &vertices_of), tree.find(from + b - o - 1, &vertices_of)) {
                        remember_range(tree, ca, cb + 1, &mut chunks_seen, &mut work.trees);
                    }
                }
            }
            for c in seen {
                found.entry(c.key()).or_default().push(c);
            }
            let mut fresh: Vec<Arc<OutlineChunk>> = Vec::new();
            let starts: Vec<usize> = cuts.into_iter().filter(|&c| c < start).collect();
            for (j, &s) in starts.iter().enumerate() {
                let e = starts.get(j + 1).copied().unwrap_or(start);
                let run = entries.get(s - at..e - at).unwrap_or(&[]);
                let points: Vec<GridPoint> = run.iter().map(|e| e.0).collect();
                let spans: Vec<OwnerSpan> = run.iter().flat_map(|e| e.1.iter().copied()).collect();
                let key = chunk_key(&points, &spans);
                let same = found.get(&key).and_then(|cs| cs.iter().find(|c| c.same_as(&points, &spans))).cloned();
                fresh.push(same.unwrap_or_else(|| Arc::new(OutlineChunk::new(&points, &spans))));
            }
            work.chunks += fresh.len() as u64;
            level0.push(Seg::Fresh(fresh));
        }
        if let Some(&(_, _, tree, from, to)) = interiors.get(k) {
            level0.push(Seg::Range { tree, from, to });
        }
        at = end;
    }
    let (chunks, tree_work) = build(level0, &mut chunks_seen, room)?;
    work.trees.add(tree_work);
    Ok(Arc::new(RingNode::over(chunks, outer)))
}

/// The old outline's rings, read through the tree of rings.
struct Rings<'a> {
    tree: &'a Arc<Tree<RingNode>>,
}

fn outers_of(s: &super::chunk::RingSum) -> usize {
    s.outers
}

fn one(s: &super::chunk::RingSum) -> usize {
    s.rings
}

impl Rings<'_> {
    fn count(&self) -> usize {
        self.tree.len
    }

    fn outers(&self) -> usize {
        self.tree.sum.outers
    }

    fn at(&self, i: usize, work: &mut SpliceWork) -> Option<&Arc<RingNode>> {
        work.rings += self.tree.height() as u64;
        self.tree.find(i, &one).map(|(r, ..)| r)
    }

    /// The position of the outer ring of rank `k`, or the ring count past the last.
    fn outer_at(&self, k: usize, work: &mut SpliceWork) -> usize {
        work.rings += self.tree.height() as u64;
        self.tree.find(k, &outers_of).map_or(self.count(), |(_, i, _)| i)
    }

    /// The outer ring of rank `k`: one descent.
    fn outer(&self, k: usize, work: &mut SpliceWork) -> Option<&Arc<RingNode>> {
        work.rings += self.tree.height() as u64;
        self.tree.find(k, &outers_of).map(|(r, ..)| r)
    }

    /// How many outer rings lie before position `i`.
    fn rank(&self, i: usize, work: &mut SpliceWork) -> usize {
        work.rings += self.tree.height() as u64;
        self.tree.range_sum(0, i, &one, &|r: &RingNode, _, _| r.sum()).outers
    }
}

/// Two sequences of points in lexicographic order, each pair read counted.
fn cmp_counted(a: impl Iterator<Item = GridPoint>, b: impl Iterator<Item = GridPoint>, read: &mut u64) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        *read += 1;
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => match x.cmp(&y) {
                Ordering::Equal => {}
                other => return other,
            },
        }
    }
}

/// The two rings in the canonical order: as their vertex lists, counting the vertices read.
fn ring_order(a: &RingNode, b: &RingNode, work: &mut SpliceWork) -> Ordering {
    cmp_counted(a.view().points(), b.view().points(), &mut work.rings)
}

/// The `k`th of the numbers from `base` on that are not in `skip` (sorted, distinct, none below
/// `base`), less `base`: a binary search over `skip`, its steps counted in `steps`. The numbers
/// skipped before the answer are those `skip[i]` with `skip[i] − base − i ≤ k` (the numbers not
/// skipped below `skip[i]` are `skip[i] − base − i`, which never falls as `i` grows).
fn skipping(k: usize, skip: &[usize], base: usize, steps: &mut u64) -> usize {
    skipping_in(k, skip.len(), &|i| skip.get(i).copied(), base, steps)
}

/// [`skipping`] over a list read through `at` (its `len` items): what a test counts the reads of,
/// apart from `steps`.
fn skipping_in(k: usize, len: usize, at: &dyn Fn(usize) -> Option<usize>, base: usize, steps: &mut u64) -> usize {
    let (mut lo, mut hi) = (0usize, len);
    while lo < hi {
        *steps += 1;
        let mid = lo + (hi - lo) / 2;
        let below = at(mid).map_or(usize::MAX, |e| e.saturating_sub(base).saturating_sub(mid));
        if below <= k {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    *steps += 1;
    k + lo
}

/// The part of `sorted` within `from..to`: two binary searches, their steps counted in `steps`.
fn within<'s>(sorted: &'s [usize], from: usize, to: usize, steps: &mut u64) -> &'s [usize] {
    *steps += 2 * u64::from(usize::BITS - sorted.len().leading_zeros()) + 2;
    let (a, b) = (sorted.partition_point(|&e| e < from), sorted.partition_point(|&e| e < to));
    sorted.get(a..b.max(a)).unwrap_or(&[])
}

/// Disjoint ranges of the old sequence, by start: what does not stay in its place.
type Skips = BTreeMap<usize, usize>;

/// `ranges` joined where they overlap or touch, as [`Skips`].
fn skips(ranges: impl IntoIterator<Item = (usize, usize)>) -> Skips {
    let mut sorted: Vec<(usize, usize)> = ranges.into_iter().filter(|&(a, b)| a < b).collect();
    sorted.sort_unstable();
    let mut out: Skips = BTreeMap::new();
    let mut last: Option<(usize, usize)> = None;
    for (a, b) in sorted {
        match last {
            Some((s, e)) if a <= e => last = Some((s, e.max(b))),
            Some((s, e)) => {
                out.insert(s, e);
                last = Some((a, b));
            }
            None => last = Some((a, b)),
        }
    }
    if let Some((s, e)) = last {
        out.insert(s, e);
    }
    out
}

/// Old rings `from..to` of `tree`, but those in the ranges `skip`, as pieces of the new sequence:
/// a step per range met, never per ring skipped.
fn push_old<'t>(segs: &mut Vec<Seg<'t, RingNode>>, tree: &'t Arc<Tree<RingNode>>, from: usize, to: usize, skip: &Skips) {
    if from >= to {
        return;
    }
    let mut at = from;
    let before = skip.range(..=from).next_back().filter(|&(_, &e)| e > from);
    for (&a, &b) in before.into_iter().chain(skip.range(from + 1..to)) {
        if at < a {
            segs.push(Seg::Range { tree, from: at, to: a });
        }
        at = at.max(b);
    }
    if at < to {
        segs.push(Seg::Range { tree, from: at, to });
    }
}

/// What goes into the new sequence of rings at one place of the old one.
enum Put {
    /// Old rings `from..to`, except those in the deleted set.
    Old(usize, usize),
    Ring(Arc<RingNode>),
}

impl Outline {
    /// The outline `edit` makes of this one (see [`splice`](self)), and what it read and made.
    /// Equal to [`Outline::new`] of the new region and spans in every way it can be read, and
    /// sharing every chunk and tree node the edit did not reach.
    pub fn splice(&self, edit: &OutlineEdit) -> Result<(Outline, SpliceWork), BrushModelError> {
        self.splice_within(edit, u64::MAX)
    }

    /// [`Outline::splice`] allocating at most `max_bytes` (`u64::MAX`: no cap), by what it is
    /// charged before it allocates (see the [module](self) docs): past it, refused with `geom`'s
    /// `TooMuchMemory` (all it was charged, that charge included, against `max_bytes`), before
    /// the allocation. Within it, the same outline as [`Outline::splice`], bit for bit. The
    /// charges are counted from the edit and the trees' sums near the changes: a few descents per
    /// piece and window, not a copy.
    pub fn splice_within(&self, edit: &OutlineEdit, max_bytes: u64) -> Result<(Outline, SpliceWork), BrushModelError> {
        let room = Room::new(max_bytes);
        let names = edit
            .rings
            .iter()
            .map(|e| e.pieces.len())
            .fold(edit.removed.len().saturating_add(edit.moved.len()).saturating_add(edit.rings.len()), usize::saturating_add);
        let height = self.shared_index().ring_tree().height() as u64;
        // Four places in the ring tree per name at most (where it goes in or out, and the ends of
        // the ranges deleted), each two paths remembered.
        let paths = height.saturating_mul(8 * MAP_ENTRY);
        room.charge((names as u64).saturating_mul(NAME_BYTES.saturating_add(paths)).saturating_add(size_of::<OutlineIndex>() as u64 + ARC_HEADER))?;
        let mut work = SpliceWork::default();
        let rings = Rings { tree: self.shared_index().ring_tree() };
        let count = rings.count();
        // The old rings the edit names, found once.
        let mut named: BTreeSet<usize> = BTreeSet::new();
        for e in &edit.rings {
            named.extend(e.pieces.iter().filter_map(|p| if let Piece::Old { ring, .. } = p { Some(*ring) } else { None }));
            named.extend(e.replaces);
        }
        named.extend(edit.removed.iter().copied());
        named.extend(edit.moved.iter().map(|m| m.0));
        if named.iter().any(|&i| i >= count) {
            return Err(refused(EditRefusal::UnknownRing));
        }
        // The old rings named, by index.
        let lookup: BTreeMap<usize, Arc<RingNode>> = named.iter().filter_map(|&i| rings.at(i, &mut work).map(|r| (i, Arc::clone(r)))).collect();
        let is_outer = |i: usize| lookup.get(&i).map(|r| r.is_outer());

        // Each old ring goes at most once: removed, replaced or moved.
        let mut gone: BTreeSet<usize> = BTreeSet::new();
        for &i in edit.removed.iter().chain(edit.rings.iter().filter_map(|e| e.replaces.as_ref())).chain(edit.moved.iter().map(|m| &m.0)) {
            if !gone.insert(i) {
                return Err(refused(EditRefusal::NamedTwice));
            }
        }
        // The new rings.
        let mut made: Vec<Arc<RingNode>> = Vec::with_capacity(edit.rings.len());
        for e in &edit.rings {
            let outer = e.home == Home::Outer;
            if let Some(r) = e.replaces
                && is_outer(r) != Some(outer)
            {
                return Err(refused(EditRefusal::RoleChanged));
            }
            made.push(build_ring(&e.pieces, &lookup, outer, &mut work, &room)?);
        }
        // Old outer rings replaced, by the new ring that replaces them.
        let replaced: BTreeMap<usize, usize> =
            edit.rings.iter().enumerate().filter_map(|(k, e)| e.replaces.filter(|&r| is_outer(r) == Some(true)).map(|r| (r, k))).collect();
        // A home, as a new ring or an old outer ring that stays.
        let resolve = |home: &Home| -> Result<Option<RingRef>, BrushModelError> {
            match home {
                Home::Outer => Ok(None),
                Home::HoleOf(RingRef::New(k)) => match edit.rings.get(*k) {
                    Some(e) if e.home == Home::Outer => Ok(Some(RingRef::New(*k))),
                    _ => Err(refused(EditRefusal::HomeNotOuter)),
                },
                Home::HoleOf(RingRef::Old(o)) => match replaced.get(o) {
                    Some(&k) => Ok(Some(RingRef::New(k))),
                    None if gone.contains(o) => Err(refused(EditRefusal::HomeGoes)),
                    None if *o < count => Ok(Some(RingRef::Old(*o))),
                    None => Err(refused(EditRefusal::UnknownRing)),
                },
            }
        };
        // Holes going in, by home: (the hole, whether it is new).
        let mut holes: BTreeMap<RingRef, Vec<Arc<RingNode>>> = BTreeMap::new();
        for (k, e) in edit.rings.iter().enumerate() {
            if let Some(home) = resolve(&e.home)? {
                holes.entry(home).or_default().push(Arc::clone(made.get(k).ok_or(refused(EditRefusal::Inconsistent))?));
            }
        }
        for (h, home) in &edit.moved {
            if is_outer(*h) != Some(false) {
                return Err(refused(EditRefusal::NotAHoleMove));
            }
            let home = resolve(home)?.ok_or(refused(EditRefusal::NotAHoleMove))?;
            holes.entry(home).or_default().push(Arc::clone(lookup.get(h).ok_or(refused(EditRefusal::Inconsistent))?));
        }
        // An old home must be an outer ring.
        for home in holes.keys() {
            if let RingRef::Old(o) = home {
                let outer = match is_outer(*o) {
                    Some(v) => v,
                    None => rings.at(*o, &mut work).is_some_and(|r| r.is_outer()),
                };
                if !outer {
                    return Err(refused(EditRefusal::HomeNotOuter));
                }
            }
        }

        // Where each polygon's holes run in the old sequence: `o + 1 .. end`.
        let holes_end = |o: usize, work: &mut SpliceWork| -> usize {
            let r = rings.rank(o, work);
            rings.outer_at(r + 1, work)
        };
        // Every hole of an outer ring that goes without a replacement goes, is replaced or moves.
        for &o in &edit.removed {
            if is_outer(o) == Some(true) {
                let end = holes_end(o, &mut work);
                if (o + 1..end).any(|h| !gone.contains(&h)) {
                    return Err(refused(EditRefusal::OrphanHole));
                }
            }
        }

        // Deleted runs of the old sequence: every ring that goes, and a replaced outer ring's
        // whole polygon (its holes go with its new outer ring), as ranges.
        let mut moved_polygons: Vec<(usize, usize)> = Vec::new();
        let mut blocks: BTreeMap<usize, Vec<Vec<Put>>> = BTreeMap::new();
        let mut insert_holes: BTreeMap<usize, Vec<Arc<RingNode>>> = BTreeMap::new();
        // Places a hole among the holes `from..to` of the old sequence that stay: before the
        // first greater (or at `to`). Rings that go are not compared: a ring replacing one can
        // share a long run with it, which a comparison would read. The rings that go, sorted once.
        let gone_sorted: Vec<usize> = gone.iter().copied().collect();
        let hole_gap = |h: &RingNode, from: usize, to: usize, work: &mut SpliceWork| -> Result<usize, BrushModelError> {
            let skip = within(&gone_sorted, from, to, &mut work.rings);
            let (mut lo, mut hi) = (0usize, (to - from).saturating_sub(skip.len()));
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let at = from + skipping(mid, skip, from, &mut work.rings);
                let r = rings.at(at, work).ok_or(refused(EditRefusal::Inconsistent))?;
                match ring_order(r, h, work) {
                    Ordering::Less => lo = mid + 1,
                    Ordering::Greater => hi = mid,
                    Ordering::Equal => return Err(refused(EditRefusal::SameRings)),
                }
            }
            Ok(if lo < (to - from).saturating_sub(skip.len()) { from + skipping(lo, skip, from, &mut work.rings) } else { to })
        };
        // The holes of one polygon in order: its old ones `from..to` that stay and `new` ones.
        let polygon_holes = |from: usize, to: usize, mut new: Vec<Arc<RingNode>>, work: &mut SpliceWork| -> Result<Vec<Put>, BrushModelError> {
            let mut placed: Vec<(usize, Arc<RingNode>)> = Vec::with_capacity(new.len());
            new.sort_by(|a, b| ring_order(a, b, work));
            for h in new {
                placed.push((hole_gap(&h, from, to, work)?, h));
            }
            let mut out = Vec::new();
            let mut at = from;
            for (gap, h) in placed {
                if at < gap {
                    out.push(Put::Old(at, gap));
                }
                out.push(Put::Ring(h));
                at = gap;
            }
            if at < to {
                out.push(Put::Old(at, to));
            }
            Ok(out)
        };
        // New polygons: an outer ring (new or replacing) and its holes, at the gap before the
        // first old outer ring greater than it.
        let outers = rings.outers();
        // The ranks of the old outer rings that go, which no new one is compared with.
        let mut gone_ranks: Vec<usize> = gone.iter().filter(|&&i| is_outer(i) == Some(true)).map(|&i| rings.rank(i, &mut work)).collect();
        gone_ranks.sort_unstable();
        let kept_outers = outers.saturating_sub(gone_ranks.len());
        for (k, e) in edit.rings.iter().enumerate() {
            if e.home != Home::Outer {
                continue;
            }
            let x = made.get(k).ok_or(refused(EditRefusal::Inconsistent))?;
            // Against the old outer rings that stay, so that all new polygons are placed by one
            // order, and none is compared with a ring it may share a long run with.
            let (mut lo, mut hi) = (0usize, kept_outers);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let rank = skipping(mid, &gone_ranks, 0, &mut work.rings);
                let r = rings.outer(rank, &mut work).ok_or(refused(EditRefusal::Inconsistent))?;
                match ring_order(r, x, &mut work) {
                    Ordering::Less => lo = mid + 1,
                    Ordering::Greater => hi = mid,
                    Ordering::Equal => return Err(refused(EditRefusal::SameRings)),
                }
            }
            let gap = if lo < kept_outers {
                let rank = skipping(lo, &gone_ranks, 0, &mut work.rings);
                rings.outer_at(rank, &mut work)
            } else {
                count
            };
            let new_holes = holes.remove(&RingRef::New(k)).unwrap_or_default();
            let mut block = vec![Put::Ring(Arc::clone(x))];
            match e.replaces {
                Some(o) => {
                    let end = holes_end(o, &mut work);
                    moved_polygons.push((o, end));
                    block.extend(polygon_holes(o + 1, end, new_holes, &mut work)?);
                }
                None => {
                    let mut new_holes = new_holes;
                    new_holes.sort_by(|a, b| ring_order(a, b, &mut work));
                    block.extend(new_holes.into_iter().map(Put::Ring));
                }
            }
            blocks.entry(gap).or_default().push(block);
        }
        // Holes into old polygons that stay.
        for (home, new) in holes {
            let RingRef::Old(o) = home else { return Err(refused(EditRefusal::HomeNotOuter)) };
            let end = holes_end(o, &mut work);
            let mut new = new;
            new.sort_by(|a, b| ring_order(a, b, &mut work));
            for h in new {
                let gap = hole_gap(&h, o + 1, end, &mut work)?;
                insert_holes.entry(gap).or_default().push(h);
            }
        }
        // Several polygons at one gap, in the order of their outer rings.
        for list in blocks.values_mut() {
            list.sort_by(|a, b| match (a.first(), b.first()) {
                (Some(Put::Ring(x)), Some(Put::Ring(y))) => ring_order(x, y, &mut work),
                _ => Ordering::Equal,
            });
        }

        // The new sequence: old runs between the places where something goes in or out.
        let gone_ranges = skips(gone.iter().map(|&i| (i, i + 1)));
        let deleted = skips(gone.iter().map(|&i| (i, i + 1)).chain(moved_polygons.iter().copied()));
        let tree = rings.tree;
        let mut segs: Vec<Seg<'_, RingNode>> = Vec::new();
        let mut gaps: BTreeSet<usize> = blocks.keys().copied().collect();
        gaps.extend(insert_holes.keys().copied());
        let gaps_seen: Vec<usize> = gaps.iter().copied().collect();
        let mut at = 0usize;
        for gap in gaps {
            push_old(&mut segs, tree, at, gap, &deleted);
            at = gap;
            for h in insert_holes.remove(&gap).unwrap_or_default() {
                segs.push(Seg::Fresh(vec![h]));
            }
            for block in blocks.remove(&gap).unwrap_or_default() {
                for put in block {
                    match put {
                        Put::Ring(r) => segs.push(Seg::Fresh(vec![r])),
                        // A polygon's holes moved with it: all but those that go.
                        Put::Old(a, b) => push_old(&mut segs, tree, a, b, &gone_ranges),
                    }
                }
            }
        }
        push_old(&mut segs, tree, at, count, &deleted);
        let removed_outers = edit.removed.iter().filter(|&&o| is_outer(o) == Some(true)).count();
        let new_outers = edit.rings.iter().filter(|e| e.home == Home::Outer && e.replaces.is_none()).count();
        let polygons = (self.shared_index().polygon_count() + new_outers).checked_sub(removed_outers).ok_or(refused(EditRefusal::Inconsistent))?;
        // The old tree's nodes near every place a ring goes in or out.
        let mut nodes = Nodes::new();
        for g in deleted.iter().flat_map(|(&a, &b)| [a, b]).chain(gone.iter().copied()).chain(gaps_seen.iter().copied()) {
            remember_range(tree, g.saturating_sub(1), g + 1, &mut nodes, &mut work.trees);
        }
        let (ring_tree, tree_work) = build(segs, &mut nodes, &room)?;
        work.trees.add(tree_work);
        if ring_tree.sum.outers != polygons {
            return Err(refused(EditRefusal::Inconsistent));
        }
        // The caps `Outline::new` holds an outline to.
        crate::check::count("outline vertices", ring_tree.sum.vertices, 0, super::MAX_OUTLINE_VERTICES)?;
        crate::check::count("outline spans", ring_tree.sum.spans, 0, super::MAX_OUTLINE_SPANS)?;
        Ok((Outline { index: Arc::new(OutlineIndex::from_parts(ring_tree, polygons)) }, work))
    }
}

/// A span's value bit for bit (`−0` is not `+0`).
fn span_bits(s: &OwnerSpan) -> (GridPoint, super::Owner, u32, [u64; 2]) {
    (s.from, s.interval.owner, s.interval.segment, s.interval.t.map(f64::to_bits))
}

impl OutlineEdit {
    /// The edit that makes `new` of `old`, read from both outlines whole: the reference a splice
    /// is checked against (tests), and what a caller without its own record of an edit can use.
    /// Rings equal in both stay; each other ring of `new` is made of runs of `old`'s rings whose
    /// edges and spans it keeps and new vertices, and replaces the old ring of its role it keeps
    /// most of; old holes that stay but belong to another polygon move.
    pub fn between(old: &Outline, new: &Outline) -> OutlineEdit {
        let ring_list = |o: &Outline| -> Vec<Arc<RingNode>> { o.shared_index().rings().cloned().collect() };
        let (olds, news) = (ring_list(old), ring_list(new));
        // Each ring's polygon: the index of its outer ring.
        let polygon_of = |rings: &[Arc<RingNode>]| -> Vec<usize> {
            let mut at = 0;
            rings
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    if r.is_outer() {
                        at = i;
                    }
                    at
                })
                .collect()
        };
        let (old_polygon, new_polygon) = (polygon_of(&olds), polygon_of(&news));
        let entries = |r: &RingNode| -> Vec<(GridPoint, Vec<OwnerSpan>)> {
            r.view().chunks().flat_map(|c| chunk_entries(c).into_iter().map(|(p, s)| (p, s.to_vec())).collect::<Vec<_>>()).collect()
        };
        let same = |a: &RingNode, b: &RingNode| {
            a.is_outer() == b.is_outer()
                && a.len() == b.len()
                && entries(a).iter().zip(entries(b).iter()).all(|(x, y)| x.0 == y.0 && x.1.iter().map(span_bits).eq(y.1.iter().map(span_bits)))
        };
        // Rings that stay: equal content, matched in order.
        let mut by_key: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (i, r) in olds.iter().enumerate() {
            by_key.entry(r.key()).or_default().push(i);
        }
        let mut stays: BTreeMap<usize, usize> = BTreeMap::new(); // new → old
        let mut kept_old: BTreeSet<usize> = BTreeSet::new();
        for (j, r) in news.iter().enumerate() {
            if let Some(i) = by_key.get(&r.key()).and_then(|is| is.iter().copied().find(|&i| !kept_old.contains(&i) && olds.get(i).is_some_and(|o| same(o, r))))
            {
                stays.insert(j, i);
                kept_old.insert(i);
            }
        }
        // The old rings that change, by edge: (ring, position) of each edge with its spans.
        let mut edges: BTreeMap<(GridPoint, GridPoint), (usize, usize, Vec<OwnerSpan>)> = BTreeMap::new();
        for (i, r) in olds.iter().enumerate().filter(|(i, _)| !kept_old.contains(i)) {
            let e = entries(r);
            for (k, (p, s)) in e.iter().enumerate() {
                let next = e.get((k + 1) % e.len()).map_or(*p, |x| x.0);
                edges.insert((*p, next), (i, k, s.clone()));
            }
        }
        let changed: Vec<usize> = (0..news.len()).filter(|j| !stays.contains_key(j)).collect();
        let index_of: BTreeMap<usize, usize> = changed.iter().enumerate().map(|(k, &j)| (j, k)).collect();
        let mut rings: Vec<RingEdit> = Vec::new();
        let mut claimed: BTreeSet<usize> = BTreeSet::new();
        for &j in &changed {
            let Some(r) = news.get(j) else { continue };
            let e = entries(r);
            let n = e.len();
            let mut pieces: Vec<Piece> = Vec::new();
            let mut votes: BTreeMap<usize, usize> = BTreeMap::new();
            for (k, (p, s)) in e.iter().enumerate() {
                let next = e.get((k + 1) % n).map_or(*p, |x| x.0);
                let kept = edges.get(&(*p, next)).filter(|(_, _, old)| old.iter().map(span_bits).eq(s.iter().map(span_bits)));
                match (kept, pieces.last_mut()) {
                    (Some(&(i, pos, _)), Some(Piece::Old { ring, from, len }))
                        if *ring == i && (*from + *len) % olds.get(i).map_or(1, |o| o.len()).max(1) == pos && *len < olds.get(i).map_or(0, |o| o.len()) =>
                    {
                        *len += 1;
                        *votes.entry(i).or_default() += 1;
                    }
                    (Some(&(i, pos, _)), _) => {
                        pieces.push(Piece::Old { ring: i, from: pos, len: 1 });
                        *votes.entry(i).or_default() += 1;
                    }
                    (None, Some(Piece::New { points, spans })) => {
                        points.push(*p);
                        spans.extend(s.iter().copied());
                    }
                    (None, _) => pieces.push(Piece::New { points: vec![*p], spans: s.clone() }),
                }
            }
            let replaces = votes
                .iter()
                .filter(|&(i, _)| !claimed.contains(i) && olds.get(*i).is_some_and(|o| o.is_outer() == r.is_outer()))
                .max_by_key(|&(i, &v)| (v, std::cmp::Reverse(*i)))
                .map(|(&i, _)| i);
            claimed.extend(replaces);
            let home = if r.is_outer() {
                Home::Outer
            } else {
                let o = new_polygon.get(j).copied().unwrap_or(0);
                match stays.get(&o) {
                    Some(&i) => Home::HoleOf(RingRef::Old(i)),
                    None => Home::HoleOf(RingRef::New(index_of.get(&o).copied().unwrap_or(0))),
                }
            };
            rings.push(RingEdit { replaces, home, pieces });
        }
        let removed: Vec<usize> = (0..olds.len()).filter(|i| !kept_old.contains(i) && !claimed.contains(i)).collect();
        // Holes that stay, in another polygon than before.
        let replaced_by: BTreeMap<usize, usize> = rings.iter().enumerate().filter_map(|(k, e)| e.replaces.map(|i| (i, k))).collect();
        let mut moved = Vec::new();
        for (&j, &i) in &stays {
            if news.get(j).is_none_or(|r| r.is_outer()) {
                continue;
            }
            let (o_new, o_old) = (new_polygon.get(j).copied().unwrap_or(0), old_polygon.get(i).copied().unwrap_or(0));
            let home = match stays.get(&o_new) {
                Some(&oi) if oi == o_old => continue,
                Some(&oi) => RingRef::Old(oi),
                None => {
                    let k = index_of.get(&o_new).copied().unwrap_or(0);
                    if replaced_by.get(&o_old) == Some(&k) {
                        continue;
                    }
                    RingRef::New(k)
                }
            };
            moved.push((i, Home::HoleOf(home)));
        }
        OutlineEdit { removed, rings, moved }
    }
}

#[cfg(test)]
mod tests {
    use super::skipping_in;

    /// Issue #161: finding the `k`th number not skipped reads a logarithm of the skipped list,
    /// counted here by the reads themselves (not by the function's own count), and gives what a
    /// walk along the whole list gives.
    #[test]
    fn skipping_reads_a_logarithm_of_the_rings_that_go() {
        let skip: Vec<usize> = (0..4096).map(|i| 100 + 3 * i).collect();
        for k in [0usize, 1, 99, 100, 101, 5000, 12_000, 20_000] {
            let reads = std::cell::Cell::new(0u64);
            let at = |i: usize| {
                reads.set(reads.get() + 1);
                skip.get(i).copied()
            };
            let mut steps = 0;
            let got = skipping_in(k, skip.len(), &at, 100, &mut steps);
            let mut walk = k;
            for &e in &skip {
                if e - 100 <= walk {
                    walk += 1;
                } else {
                    break;
                }
            }
            assert_eq!(got, walk, "the {k}th number not skipped");
            assert!(reads.get() <= 14 && steps >= reads.get(), "{k}: {} reads of 4,096 ({steps} counted)", reads.get());
        }
    }
}
