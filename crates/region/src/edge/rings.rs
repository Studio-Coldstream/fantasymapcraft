//! The detailed outline's rings and the edge state behind them, in trees that mirror the stored
//! outline's (P1b-O4c-b1; P1b-O4c-a held the rings in shared chunks of their own).
//!
//! **One derived chunk per stored chunk.** A stored ring's chunks are its vertices cut by the stored
//! outline's rule, each with the spans of the edges that start at them (`brush_model::outline::chunk`).
//! Its edge state is a tree of the same shape ([`EdgeNode`]), one node per node of the stored ring's
//! chunk tree and one [`DetailedChunk`] per stored chunk: the displacement before validation of
//! every sample on the chunk's edges (what the next derivation can reuse), and the detailed points
//! those samples gave (what is drawn). Each node and chunk holds the stored node or chunk it
//! mirrors, so the comparison of two outline versions through the nodes they share
//! ([`fantasymapcraft_brush_model::outline::Comparison`]) names the derived nodes that may stand as
//! they are; a derivation keeps one where its stored node is shared and everything below it came out
//! the same, so versions of an edge share all that a change left alone, as the outline's versions
//! do. Derivations, results and looks hold the same allocations, and a holder counts each once
//! (`engine`'s holdings, by address: [`super::Detailed::visit_shared`]).
//!
//! **Which points belong to a chunk.** The detailed ring is `geom`'s canonical ring of the points the
//! last outline emitted (`Ring::new`'s rules: repeated and straight-through points removed, started
//! at its smallest point). Each point is given to the chunk of the first sample that made it, in
//! the stored ring's order (from its first vertex), so the chunks read in order are the canonical
//! ring rotated to start at the stored ring's first sample: the ring starts at `start`, a place in
//! that order. Its smallest point, and how often it occurs, come from the chunks' sums
//! ([`PointSum`]); when it occurs more than once (a ring that passes its smallest point twice, as a
//! pinched coast does), the canonical start is the occurrence whose whole rotation is smallest, and
//! is found by comparing rotations over the whole ring (`Ring::new`'s own rule, P3-4 of the O4c-a
//! review).
//!
//! **Rings given back as stored** (a ring whose detail could not be given, or the whole outline
//! after a failed last check) read the stored ring itself, through its chunks: no copy.
//!
//! **Equality** of rings is of their points, never of how they are held; `Debug` prints the points.

use std::fmt;
use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_brush_model::Outline;
use fantasymapcraft_brush_model::outline::{OutlineChunk, RingNode, Tree, TreeChildren};
use fantasymapcraft_geom::{GridPoint, GridRect, Ring, Winding};

/// `q.x · p.y − p.x · q.y`: the edge `p → q`'s part of a ring's twice signed area, as `geom`'s
/// `Ring::twice_area` sums it.
pub(crate) fn area_term(p: GridPoint, q: GridPoint) -> i128 {
    i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)
}

/// The bytes of an `Arc`'s reference counts, before its value.
pub(crate) const ARC_HEADER: u64 = 2 * size_of::<usize>() as u64;

fn bytes(count: usize, each: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX).saturating_mul(each as u64)
}

/// What a chunk, or the chunks below a node, keep of their samples and detailed points, joined in
/// order: the counts, the first, last and smallest point with how often it occurs, the bounds and
/// the twice signed area of the edges between consecutive points (not the edge from the last
/// point on). The point fields mean nothing when `points` is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointSum {
    pub points: usize,
    pub samples: usize,
    pub first: GridPoint,
    pub last: GridPoint,
    /// The smallest point (`GridPoint`'s order: by `x`, then `y`), and how many points equal it.
    pub low: GridPoint,
    pub lows: usize,
    pub bounds: Option<GridRect>,
    pub area: i128,
}

impl PointSum {
    fn of(points: &[GridPoint], samples: usize) -> PointSum {
        let (Some(&first), Some(&last), Some(low)) = (points.first(), points.last(), points.iter().copied().min()) else {
            return PointSum { samples, ..PointSum::default() };
        };
        PointSum {
            points: points.len(),
            samples,
            first,
            last,
            low,
            lows: points.iter().filter(|&&p| p == low).count(),
            bounds: GridRect::bounding(points.iter().copied()),
            area: points.windows(2).map(|w| w.first().zip(w.get(1)).map_or(0, |(&p, &q)| area_term(p, q))).sum(),
        }
    }

    /// `a` followed by `b`.
    pub fn join(a: PointSum, b: PointSum) -> PointSum {
        let samples = a.samples.saturating_add(b.samples);
        if a.points == 0 {
            return PointSum { samples, ..b };
        }
        if b.points == 0 {
            return PointSum { samples, ..a };
        }
        let (low, lows) = match a.low.cmp(&b.low) {
            std::cmp::Ordering::Less => (a.low, a.lows),
            std::cmp::Ordering::Greater => (b.low, b.lows),
            std::cmp::Ordering::Equal => (a.low, a.lows + b.lows),
        };
        PointSum {
            points: a.points + b.points,
            samples,
            first: a.first,
            last: b.last,
            low,
            lows,
            bounds: a.bounds.zip(b.bounds).map(|(x, y)| x.union(y)).or(a.bounds).or(b.bounds),
            area: a.area + b.area + area_term(a.last, b.first),
        }
    }
}

/// The derived edge of one stored chunk (see the [module](self) docs): its samples'
/// displacements before validation and the detailed points they gave. Shared by every derivation,
/// result and look that holds it.
pub struct DetailedChunk {
    stored: Arc<OutlineChunk>,
    /// The vertex after its last: where its last edge ends.
    next: GridPoint,
    /// Every sample's displacement before validation and before any calm, as bits, edge by edge.
    disp: Vec<[u64; 2]>,
    points: Vec<GridPoint>,
    sum: PointSum,
}

impl DetailedChunk {
    pub(crate) fn new(stored: Arc<OutlineChunk>, next: GridPoint, disp: Vec<[u64; 2]>, points: Vec<GridPoint>) -> DetailedChunk {
        let sum = PointSum::of(&points, disp.len());
        DetailedChunk { stored, next, disp, points, sum }
    }

    /// Its detailed points, in ring order (none when every one of its samples' points was another
    /// chunk's first, or when its ring is given back as stored).
    pub fn points(&self) -> &[GridPoint] {
        &self.points
    }

    /// What it keeps of its points and samples.
    pub fn sum(&self) -> PointSum {
        self.sum
    }

    /// The stored chunk it is the edge of.
    pub fn stored(&self) -> &Arc<OutlineChunk> {
        &self.stored
    }

    pub(crate) fn next(&self) -> GridPoint {
        self.next
    }

    pub(crate) fn disp(&self) -> &[[u64; 2]] {
        &self.disp
    }

    /// The same derived content (points and displacements, bit for bit) of the same stored chunk,
    /// the same allocation: what a derivation may keep in place of the chunk it made.
    pub(crate) fn same_as(&self, other: &DetailedChunk) -> bool {
        Arc::ptr_eq(&self.stored, &other.stored) && self.same_derived(other)
    }

    /// The same content, of a stored chunk with the same content (not necessarily the same
    /// allocation): what equality of two derivations' caches asks.
    fn same_content(&self, other: &DetailedChunk) -> bool {
        (Arc::ptr_eq(&self.stored, &other.stored) || *self.stored == *other.stored) && self.same_derived(other)
    }

    fn same_derived(&self, other: &DetailedChunk) -> bool {
        self.next == other.next && self.points == other.points && self.disp == other.disp
    }

    /// The bytes it holds on the heap beside itself: its buffers, by capacity.
    pub fn heap_bytes(&self) -> u64 {
        bytes(self.points.capacity(), size_of::<GridPoint>()).saturating_add(bytes(self.disp.capacity(), size_of::<[u64; 2]>()))
    }

    /// Its whole allocation: the `Arc`, itself and its buffers.
    fn allocation(&self) -> u64 {
        ARC_HEADER.saturating_add(size_of::<DetailedChunk>() as u64).saturating_add(self.heap_bytes())
    }
}

impl fmt::Debug for DetailedChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.points).finish()
    }
}

/// A node of a ring's edge state, the mirror of a node of the stored ring's chunk tree.
pub(crate) struct EdgeNode {
    stored: Arc<Tree<OutlineChunk>>,
    /// How many chunks lie below it.
    chunks: usize,
    sum: PointSum,
    /// The bytes of everything below it, its own allocation included (shared parts counted whole).
    heap: u64,
    children: EdgeChildren,
}

pub(crate) enum EdgeChildren {
    Chunks(Vec<Arc<DetailedChunk>>),
    Nodes(Vec<Arc<EdgeNode>>),
}

impl EdgeNode {
    /// The node mirroring `stored`, over `children` (its children's mirrors, in order).
    fn over(stored: Arc<Tree<OutlineChunk>>, children: EdgeChildren) -> EdgeNode {
        let (chunks, sum, below, list) = match &children {
            EdgeChildren::Chunks(v) => (
                v.len(),
                v.iter().fold(PointSum::default(), |s, c| PointSum::join(s, c.sum)),
                v.iter().map(|c| c.allocation()).fold(0u64, u64::saturating_add),
                bytes(v.capacity(), size_of::<Arc<DetailedChunk>>()),
            ),
            EdgeChildren::Nodes(v) => (
                v.iter().map(|n| n.chunks).sum(),
                v.iter().fold(PointSum::default(), |s, n| PointSum::join(s, n.sum)),
                v.iter().map(|n| n.heap).fold(0u64, u64::saturating_add),
                bytes(v.capacity(), size_of::<Arc<EdgeNode>>()),
            ),
        };
        let heap = below.saturating_add(list).saturating_add(ARC_HEADER).saturating_add(size_of::<EdgeNode>() as u64);
        EdgeNode { stored, chunks, sum, heap, children }
    }

    pub(crate) fn stored(&self) -> &Arc<Tree<OutlineChunk>> {
        &self.stored
    }

    pub(crate) fn children(&self) -> &EdgeChildren {
        &self.children
    }

    /// The chunks below, in order.
    pub(crate) fn chunks(&self) -> Chunks<'_> {
        Chunks::from(self, 0)
    }

    /// The chunks below from the one at `index` on, found by one descent.
    pub(crate) fn chunks_from(&self, index: usize) -> Chunks<'_> {
        Chunks::from(self, index)
    }

    pub(crate) fn sum(&self) -> PointSum {
        self.sum
    }

    /// Its own allocation: the `Arc`, itself and its list of children (not the children).
    fn allocation(&self) -> u64 {
        let list = match &self.children {
            EdgeChildren::Chunks(v) => bytes(v.capacity(), size_of::<Arc<DetailedChunk>>()),
            EdgeChildren::Nodes(v) => bytes(v.capacity(), size_of::<Arc<EdgeNode>>()),
        };
        ARC_HEADER.saturating_add(size_of::<EdgeNode>() as u64).saturating_add(list)
    }

    /// Visits it and everything below it: `(address, bytes)` of each allocation.
    fn visit(self: &Arc<Self>, visit: &mut dyn FnMut(usize, u64)) {
        visit(Arc::as_ptr(self).addr(), self.allocation());
        match &self.children {
            EdgeChildren::Chunks(v) => v.iter().for_each(|c| visit(Arc::as_ptr(c).addr(), c.allocation())),
            EdgeChildren::Nodes(v) => v.iter().for_each(|n| n.visit(visit)),
        }
    }

    /// The same content below it, chunk by chunk (tests and the cache's equality).
    fn same_content(&self, other: &EdgeNode) -> bool {
        self.chunks == other.chunks && self.chunks().zip(other.chunks()).all(|(a, b)| a.same_content(b))
    }
}

/// The chunks below an [`EdgeNode`], in order, from one of them on.
#[derive(Clone)]
pub(crate) struct Chunks<'a> {
    stack: Vec<std::slice::Iter<'a, Arc<EdgeNode>>>,
    leaf: std::slice::Iter<'a, Arc<DetailedChunk>>,
}

impl<'a> Chunks<'a> {
    /// From chunk `index` on: down the path to it, keeping the rest of each level.
    fn from(root: &'a EdgeNode, mut index: usize) -> Chunks<'a> {
        let mut out = Chunks { stack: Vec::new(), leaf: [].iter() };
        let mut node = root;
        loop {
            match &node.children {
                EdgeChildren::Chunks(v) => {
                    out.leaf = v.get(index.min(v.len())..).unwrap_or(&[]).iter();
                    return out;
                }
                EdgeChildren::Nodes(v) => {
                    let mut k = 0;
                    while let Some(child) = v.get(k).filter(|c| index >= c.chunks) {
                        index -= child.chunks;
                        k += 1;
                    }
                    let Some(child) = v.get(k) else { return out };
                    out.stack.push(v.get(k + 1..).unwrap_or(&[]).iter());
                    node = child;
                }
            }
        }
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = &'a Arc<DetailedChunk>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(c) = self.leaf.next() {
                return Some(c);
            }
            // Up to the nearest level with a node left, then down its first children.
            let mut node = loop {
                let level = self.stack.last_mut()?;
                match level.next() {
                    Some(n) => break n,
                    None => {
                        self.stack.pop();
                    }
                }
            };
            loop {
                match &node.children {
                    EdgeChildren::Chunks(v) => {
                        self.leaf = v.iter();
                        break;
                    }
                    EdgeChildren::Nodes(v) => {
                        let mut it = v.iter();
                        let Some(first) = it.next() else { break };
                        self.stack.push(it);
                        node = first;
                    }
                }
            }
        }
    }
}

/// What finds the derived node that mirrored a stored node in the derivation before.
pub(crate) type OldOf<'a> = dyn Fn(&Arc<Tree<OutlineChunk>>) -> Option<Arc<EdgeNode>> + 'a;

/// The mirror of `stored` (a stored ring's chunk tree or a node of it) over the derived chunks
/// `fresh` gives in order, one per stored chunk. A node of `old` (the mirror of the same stored
/// node in the derivation before, if there was one) is kept when every child came out the same
/// allocation.
pub(crate) fn mirror(
    stored: &Arc<Tree<OutlineChunk>>,
    fresh: &mut dyn Iterator<Item = Arc<DetailedChunk>>,
    old: Option<&Arc<EdgeNode>>,
    old_of: &OldOf<'_>,
) -> Arc<EdgeNode> {
    let old = old.filter(|o| Arc::ptr_eq(&o.stored, stored)).cloned().or_else(|| old_of(stored));
    let children = match stored.children() {
        TreeChildren::Items(items) => EdgeChildren::Chunks(items.iter().filter_map(|_| fresh.next()).collect()),
        TreeChildren::Nodes(nodes) => {
            let olds: Vec<Option<&Arc<EdgeNode>>> = match old.as_ref().map(|o| &o.children) {
                Some(EdgeChildren::Nodes(v)) if v.len() == nodes.len() => v.iter().map(Some).collect(),
                _ => vec![None; nodes.len()],
            };
            EdgeChildren::Nodes(nodes.iter().zip(olds).map(|(n, o)| mirror(n, fresh, o, old_of)).collect())
        }
    };
    if let Some(o) = old {
        let same = match (&children, &o.children) {
            (EdgeChildren::Chunks(a), EdgeChildren::Chunks(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| Arc::ptr_eq(x, y)),
            (EdgeChildren::Nodes(a), EdgeChildren::Nodes(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| Arc::ptr_eq(x, y)),
            _ => false,
        };
        if same {
            return o;
        }
    }
    Arc::new(EdgeNode::over(Arc::clone(stored), children))
}

/// What a local derivation keeps of a ring's edge state before it (P1b-O4c-b2): the derived node
/// that mirrored a stored node, found by the stored node (`node`, with its first chunk's place in
/// the ring), and the derived chunk of the chunk at a place (`chunk`).
pub(crate) struct Before<'a> {
    pub(crate) node: &'a OldOf<'a>,
    pub(crate) chunk: &'a dyn Fn(usize) -> Option<Arc<DetailedChunk>>,
}

/// The mirror of a stored ring's chunk tree `stored` (whose first chunk is at place `at`), with
/// the derived chunks `made` at their places and the derivation before's elsewhere: every node
/// below which nothing was made is the node before (`old`, the mirror at the same place of a ring
/// both outlines hold, when it mirrors the same stored node; else found by `before`), and a node
/// is new only on the paths to what was made (`O(made · height · MAX_FANOUT)`). `None` when a
/// chunk has no derived chunk before it and none was made; `count` counts the nodes and chunks
/// looked at.
pub(crate) fn mirror_local(
    stored: &Arc<Tree<OutlineChunk>>,
    at: usize,
    old: Option<&Arc<EdgeNode>>,
    made: &std::collections::BTreeMap<usize, Arc<DetailedChunk>>,
    before: &Before<'_>,
    count: &mut u64,
) -> Option<Arc<EdgeNode>> {
    *count += 1;
    let old = old.filter(|o| Arc::ptr_eq(&o.stored, stored)).cloned().or_else(|| (before.node)(stored));
    if made.range(at..at + stored.len()).next().is_none()
        && let Some(o) = old
    {
        return Some(o);
    }
    let children = match stored.children() {
        TreeChildren::Items(items) => {
            let olds = match old.as_ref().map(|o| &o.children) {
                Some(EdgeChildren::Chunks(v)) if v.len() == items.len() => Some(v),
                _ => None,
            };
            let mut v = Vec::with_capacity(items.len());
            for k in 0..items.len() {
                *count += 1;
                v.push(match (made.get(&(at + k)), olds.and_then(|o| o.get(k))) {
                    (Some(c), _) => Arc::clone(c),
                    (None, Some(o)) => Arc::clone(o),
                    (None, None) => (before.chunk)(at + k)?,
                });
            }
            EdgeChildren::Chunks(v)
        }
        TreeChildren::Nodes(nodes) => {
            let olds: Vec<Option<&Arc<EdgeNode>>> = match old.as_ref().map(|o| &o.children) {
                Some(EdgeChildren::Nodes(v)) if v.len() == nodes.len() => v.iter().map(Some).collect(),
                _ => vec![None; nodes.len()],
            };
            let mut v = Vec::with_capacity(nodes.len());
            let mut place = at;
            for (n, o) in nodes.iter().zip(olds) {
                v.push(mirror_local(n, place, o, made, before, count)?);
                place += n.len();
            }
            EdgeChildren::Nodes(v)
        }
    };
    if let Some(o) = old {
        let same = match (&children, &o.children) {
            (EdgeChildren::Chunks(a), EdgeChildren::Chunks(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| Arc::ptr_eq(x, y)),
            (EdgeChildren::Nodes(a), EdgeChildren::Nodes(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| Arc::ptr_eq(x, y)),
            _ => false,
        };
        if same {
            return Some(o);
        }
    }
    Some(Arc::new(EdgeNode::over(Arc::clone(stored), children)))
}

/// How a ring is given back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// Its detailed points, from place `start` of its chunks' points in stored order.
    Detailed { start: usize },
    /// The stored ring, unchanged: its emission stood for the whole ring, or the whole outline was
    /// given back.
    Stored,
    /// The stored ring, because its detail was not a ring turned the stored way
    /// ([`super::EdgeStats::rings_kept`]).
    Kept,
}

/// One ring of a derivation: where it stands in the stored outline, the stored ring, its edge
/// state (none when nothing is displaced) and how it is given back.
#[derive(Clone)]
pub(crate) struct RingEntry {
    pub(crate) polygon: usize,
    pub(crate) ring: usize,
    pub(crate) stored: Arc<RingNode>,
    pub(crate) edge: Option<Arc<EdgeNode>>,
    pub(crate) form: Form,
}

impl RingEntry {
    fn same_content(&self, other: &RingEntry) -> bool {
        let edges = match (&self.edge, &other.edge) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.same_content(b),
            (None, None) => true,
            _ => false,
        };
        self.polygon == other.polygon && self.ring == other.ring && self.form == other.form && *self.stored == *other.stored && edges
    }
}

/// What a derivation keeps of its rings: the stored outline it derived (whose nodes the edge state
/// mirrors) and each ring's entry, in the outline's order.
#[derive(Default)]
pub(crate) struct EdgeState {
    pub(crate) outline: Outline,
    pub(crate) rings: Vec<RingEntry>,
}

impl EdgeState {
    /// The bytes of its own allocation: the `Arc`, itself and its list of rings.
    fn allocation(&self) -> u64 {
        ARC_HEADER.saturating_add(size_of::<EdgeState>() as u64).saturating_add(bytes(self.rings.capacity(), size_of::<RingEntry>()))
    }

    /// Every allocation it holds of its own (itself, its rings' edge nodes and chunks), each
    /// `(address, bytes)`; the stored outline's nodes are not among them ([`EdgeState::outline`]).
    pub(crate) fn visit(self: &Arc<Self>, visit: &mut dyn FnMut(usize, u64)) {
        visit(Arc::as_ptr(self).addr(), self.allocation());
        for r in &self.rings {
            if let Some(e) = &r.edge {
                e.visit(visit);
            }
        }
    }

    /// Everything it holds, its edge nodes and chunks counted whole: from the trees' sums.
    pub(crate) fn heap_bytes(&self) -> u64 {
        self.rings.iter().filter_map(|r| r.edge.as_ref()).map(|e| e.heap).fold(self.allocation(), u64::saturating_add)
    }

    /// The same rings, forms and edge content (not the same allocations).
    pub(crate) fn same_content(&self, other: &EdgeState) -> bool {
        self.rings.len() == other.rings.len() && self.rings.iter().zip(&other.rings).all(|(a, b)| a.same_content(b))
    }
}

/// Each ring as it reads (its points) and every displacement its derived chunks hold, chunk by
/// chunk, as bits: all a later derivation reuses, so that a hash of it (`testkit`'s determinism
/// replay hashes the cache by `Debug`) sees a displacement that differs even where no point moved.
impl fmt::Debug for EdgeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Disp<'b>(&'b RingEntry);
        impl fmt::Debug for Disp<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_list().entries(self.0.edge.iter().flat_map(|e| e.chunks()).map(|c| c.disp())).finish()
            }
        }
        f.debug_list().entries(self.rings.iter().map(|e| (DetailedRing { polygon: e.polygon, ring: e.ring, entry: e }, Disp(e)))).finish()
    }
}

/// The chunk holding point `place` of the chunks below `root` (points in stored order), and the
/// point's place in it: one descent by the sums' point counts (`O(height · MAX_FANOUT)`). Past
/// the last point, the chunk after the last.
pub(crate) fn point_place(root: &EdgeNode, mut place: usize) -> (usize, usize) {
    let (mut node, mut index) = (root, 0usize);
    loop {
        match &node.children {
            EdgeChildren::Chunks(v) => {
                for c in v {
                    if place < c.sum.points {
                        return (index, place);
                    }
                    place -= c.sum.points;
                    index += 1;
                }
                return (index, place);
            }
            EdgeChildren::Nodes(v) => {
                let mut next = None;
                for n in v {
                    if place < n.sum.points {
                        next = Some(n);
                        break;
                    }
                    place -= n.sum.points;
                    index += n.chunks;
                }
                let Some(n) = next else { return (index, place) };
                node = n;
            }
        }
    }
}

/// Where the canonical ring starts among the points of `root`'s chunks in stored order: at the
/// smallest point, from the sums when it occurs once; else at the occurrence whose rotation is
/// smallest, compared over the whole ring (`geom`'s rule).
pub(crate) fn canonical_start(root: &EdgeNode) -> usize {
    let sum = root.sum;
    if sum.points == 0 {
        return 0;
    }
    if sum.lows == 1 {
        // One descent: the child holding the smallest point, counting the points before it.
        let (mut node, mut before) = (root, 0usize);
        loop {
            match &node.children {
                EdgeChildren::Chunks(v) => {
                    for c in v {
                        if c.sum.points > 0 && c.sum.low == sum.low {
                            return before + c.points.iter().position(|&p| p == sum.low).unwrap_or(0);
                        }
                        before += c.sum.points;
                    }
                    return 0;
                }
                EdgeChildren::Nodes(v) => {
                    let Some(child) = v.iter().find(|n| n.sum.points > 0 && n.sum.low == sum.low && n.sum.lows > 0) else { return 0 };
                    before += v.iter().take_while(|n| !Arc::ptr_eq(n, child)).map(|n| n.sum.points).sum::<usize>();
                    node = child;
                }
            }
        }
    }
    let points: Vec<GridPoint> = root.chunks().flat_map(|c| c.points.iter().copied()).collect();
    let rotation = |k: usize| points.iter().skip(k).chain(points.iter().take(k));
    (0..points.len()).filter(|&k| points.get(k) == Some(&sum.low)).min_by(|&a, &b| rotation(a).cmp(rotation(b))).unwrap_or(0)
}

/// One of two iterators.
#[derive(Clone)]
enum Either<A, B> {
    A(A),
    B(B),
}

impl<T, A: Iterator<Item = T>, B: Iterator<Item = T>> Iterator for Either<A, B> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        match self {
            Either::A(a) => a.next(),
            Either::B(b) => b.next(),
        }
    }
}

/// One ring of the detailed outline, read where it is held (see the [module](self) docs): ring
/// `ring` (0 the outer ring, then the holes in order) of polygon `polygon` of the stored outline.
#[derive(Clone, Copy)]
pub struct DetailedRing<'a> {
    pub polygon: usize,
    pub ring: usize,
    entry: &'a RingEntry,
}

impl<'a> DetailedRing<'a> {
    pub(crate) fn of(entry: &'a RingEntry) -> DetailedRing<'a> {
        DetailedRing { polygon: entry.polygon, ring: entry.ring, entry }
    }

    /// The edge state and start of a ring given back with its detail.
    fn detailed(self) -> Option<(&'a Arc<EdgeNode>, usize)> {
        match (self.entry.form, &self.entry.edge) {
            (Form::Detailed { start }, Some(e)) => Some((e, start)),
            _ => None,
        }
    }

    /// Whether the ring is given back as stored (its detail could not be given, or the whole
    /// outline was given back).
    pub fn is_stored(self) -> bool {
        self.detailed().is_none()
    }

    /// The points, from the canonical first one; the ring closes from the last back to it.
    pub fn points(self) -> impl Iterator<Item = GridPoint> + Clone + 'a {
        match self.detailed() {
            Some((root, start)) => {
                // The chunk holding place `start`, and where in it: one descent by the sums.
                let (index, off) = point_place(root, start);
                let at = Chunks::from(root, index).next();
                let head = at.map_or(&[][..], |c| c.points.get(off..).unwrap_or(&[]));
                let tail = at.map_or(&[][..], |c| c.points.get(..off).unwrap_or(&[]));
                let middle = Chunks::from(root, index + 1).chain(Chunks::from(root, 0).take(index)).flat_map(|c| c.points.iter());
                Either::A(head.iter().chain(middle).chain(tail.iter()).copied())
            }
            None => Either::B(self.entry.stored.view().points()),
        }
    }

    /// The directed edges `(from, to)`, closing edge included.
    pub fn edges(self) -> impl Iterator<Item = (GridPoint, GridPoint)> + Clone + 'a {
        self.points().zip(self.points().skip(1).chain(self.first()))
    }

    /// The first point: the smallest.
    pub fn first(self) -> Option<GridPoint> {
        match self.detailed() {
            Some((root, _)) => (root.sum.points > 0).then_some(root.sum.low),
            None => self.entry.stored.view().first(),
        }
    }

    /// How many points.
    pub fn len(self) -> usize {
        match self.detailed() {
            Some((root, _)) => root.sum.points,
            None => self.entry.stored.len(),
        }
    }

    /// Never true for a ring a derivation gives.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// The derived chunks holding its detailed points, in the stored ring's order (none for a ring
    /// given back as stored, whose points are the stored ring's chunks).
    pub fn chunks(self) -> impl Iterator<Item = &'a Arc<DetailedChunk>> + Clone + 'a {
        self.detailed().map(|(root, _)| root.chunks()).into_iter().flatten()
    }

    /// The bounding box of its points.
    pub fn bounds(self) -> GridRect {
        let b = match self.detailed() {
            Some((root, _)) => root.sum.bounds,
            None => self.entry.stored.view().bounds(),
        };
        b.unwrap_or(GridRect::new(GridPoint::default(), GridPoint::default()))
    }

    /// Twice the signed area in quanta², exact: positive when the ring turns counter-clockwise.
    /// Folded from the chunks' sums and the closing edge.
    pub fn twice_area(self) -> i128 {
        match self.detailed() {
            Some((root, _)) => root.sum.area + area_term(root.sum.last, root.sum.first),
            None => {
                let s = self.entry.stored.chunk_tree().sum();
                s.area + area_term(s.last, s.first)
            }
        }
    }

    pub fn winding(self) -> Winding {
        if self.twice_area() > 0 { Winding::CounterClockwise } else { Winding::Clockwise }
    }

    /// The ring as `geom` holds it, a copy (the same points: they are canonical already).
    pub fn to_ring(self) -> Option<Ring> {
        // Every point a derivation gives is within the limits it was given, which are never wider.
        let widest = Limits::default().with_max_extent_mu(fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING).unwrap_or_default();
        Ring::new(self.points(), &widest).ok()
    }

    /// Whether its points are the canonical ring they stand for: [`DetailedRing::to_ring`] gives
    /// them back unchanged.
    pub(crate) fn is_canonical(self) -> bool {
        self.to_ring().is_some_and(|r| self.points().eq(r.points().iter().copied()))
    }

    /// Whether `other` has the same points (whatever its place in the outline, and however either
    /// is held).
    pub fn same_points(self, other: DetailedRing<'_>) -> bool {
        let same_edge = matches!((self.detailed(), other.detailed()), (Some((a, s)), Some((b, t))) if Arc::ptr_eq(a, b) && s == t);
        let same_stored = self.is_stored() && other.is_stored() && Arc::ptr_eq(&self.entry.stored, &other.entry.stored);
        same_edge || same_stored || self.points().eq(other.points())
    }
}

impl PartialEq for DetailedRing<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.polygon == other.polygon && self.ring == other.ring && self.same_points(*other)
    }
}

impl Eq for DetailedRing<'_> {}

impl fmt::Debug for DetailedRing<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Points<'b>(DetailedRing<'b>);
        impl fmt::Debug for Points<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_list().entries(self.0.points()).finish()
            }
        }
        f.debug_struct("DetailedRing").field("polygon", &self.polygon).field("ring", &self.ring).field("points", &Points(*self)).finish()
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_brush_model::{OwnerInterval, OwnerSpan};
    use fantasymapcraft_geom::{BooleanBudget, MultiPolygon};

    use super::*;

    fn pt(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// A stored ring of `n` vertices, in many chunks and a tree more than one level high.
    fn stored(n: i64) -> Option<Outline> {
        let mut ring: Vec<GridPoint> = (0..n).map(|i| pt(i * 8 * 1024, (i % 7) * 900)).collect();
        ring.extend([pt(n * 8 * 1024, -100_000), pt(0, -100_000)]);
        let region = MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).ok()?;
        let owner = fantasymapcraft_brush_model::Owner::Entry(fantasymapcraft_base::ObjectId::from_raw(1)?);
        let spans = region
            .rings()
            .map(|r| r.points().iter().map(|&from| OwnerSpan { from, interval: OwnerInterval { owner, segment: 0, t: [0.0, 1.0] } }).collect())
            .collect();
        Outline::new(region, spans).ok()
    }

    /// The edge state of `outline`'s ring with `points` spread over its first chunks (`split` of
    /// them each), the rest empty, read as a ring.
    fn read(outline: &Outline, points: &[GridPoint], split: usize) -> Option<(Vec<GridPoint>, usize)> {
        let node = outline.ring_tree().items().next()?;
        let tree = node.chunk_tree();
        let mut left = points.chunks(split.max(1));
        let chunks: Vec<Arc<DetailedChunk>> =
            tree.items().map(|c| Arc::new(DetailedChunk::new(Arc::clone(c), pt(0, 0), Vec::new(), left.next().map_or(Vec::new(), <[_]>::to_vec)))).collect();
        let root = mirror(tree, &mut chunks.into_iter(), None, &|_| None);
        let start = canonical_start(&root);
        let entry = RingEntry { polygon: 0, ring: 0, stored: Arc::clone(node), edge: Some(root), form: Form::Detailed { start } };
        let view = DetailedRing::of(&entry);
        Some((view.points().collect(), view.len()))
    }

    /// An edge state's `Debug`, which `testkit`'s determinism replay hashes, tells apart two states
    /// whose displacements differ in one bit where every point is the same (P3-5 of the O4c-b1
    /// review): a drift in what a later derivation reuses is seen at the step it happens.
    #[test]
    fn an_edge_states_debug_shows_a_displacement_no_point_shows() {
        let Some(outline) = stored(300) else { panic!("the stored ring is refused") };
        let Some(node) = outline.ring_tree().items().next() else { panic!("no ring") };
        let state = |flip: u64| {
            let chunks: Vec<Arc<DetailedChunk>> = node
                .chunk_tree()
                .items()
                .enumerate()
                .map(|(k, c)| {
                    let disp = vec![[0.5f64.to_bits() ^ if k == 1 { flip } else { 0 }, 0.25f64.to_bits()]];
                    Arc::new(DetailedChunk::new(Arc::clone(c), pt(0, 0), disp, c.points().to_vec()))
                })
                .collect();
            let root = mirror(node.chunk_tree(), &mut chunks.into_iter(), None, &|_| None);
            let start = canonical_start(&root);
            let entry = RingEntry { polygon: 0, ring: 0, stored: Arc::clone(node), edge: Some(root), form: Form::Detailed { start } };
            EdgeState { outline: outline.clone(), rings: vec![entry] }
        };
        let (a, b) = (state(0), state(1));
        let points = |s: &EdgeState| s.rings.iter().map(|e| DetailedRing::of(e).points().collect::<Vec<_>>()).collect::<Vec<_>>();
        assert!(node.chunk_tree().len() > 1 && points(&a) == points(&b));
        assert_ne!(format!("{a:?}"), format!("{b:?}"));
        assert_eq!(format!("{a:?}"), format!("{:?}", state(0)));
    }

    /// The canonical start comes from the chunks' sums when the smallest point occurs once (one
    /// descent, through a tree more than a level high), and from comparing whole rotations when it
    /// occurs twice (a ring that passes its smallest point twice, P3-4 of the O4c-a review): both
    /// give the points `geom`'s `Ring::new` gives, whichever occurrence wins and however the points
    /// fall in chunks.
    #[test]
    fn the_canonical_start_is_geoms_with_a_pinched_smallest_point_too() {
        let Some(outline) = stored(3_000) else { panic!("the stored ring is refused") };
        let tree = outline.ring_tree().items().next().map(|r| Arc::clone(r.chunk_tree()));
        assert!(tree.is_some_and(|t| t.height() >= 2 && t.len() > 12), "the stored ring is in one level of chunks");
        let limits = Limits::default();
        let once: Vec<GridPoint> = (0..40).map(|i| pt(1_000 + (i * 37) % 50, 2_000 + i * 11 + (i % 3) * 5)).collect();
        // The smallest point twice: the rotation from the occurrence before (2, −5) is the smaller.
        let pinched = [pt(0, 0), pt(6, 9), pt(9, 2), pt(0, 0), pt(2, -5), pt(9, -9), pt(12, 4)];
        for points in [&once[..], &pinched[..]] {
            // Cleaned as a derivation gives them, rotated so the smallest point does not stand first,
            // and spread over chunks.
            let Ok(want) = Ring::new(points.iter().copied(), &limits) else { panic!("not a ring") };
            assert!(want.points().iter().filter(|&&p| Some(p) == want.points().first().copied()).count() == if points.len() == 7 { 2 } else { 1 });
            // Turned so that the winning occurrence comes second in stored order, then first.
            for turn in [2, 5] {
                let mut given = want.points().to_vec();
                given.rotate_left(turn);
                for split in [1, 2, 3, 100] {
                    let got = read(&outline, &given, split);
                    assert_eq!(got.as_ref().map(|g| g.0.as_slice()), Some(want.points()), "turn {turn}, split {split}");
                    assert_eq!(got.map(|g| g.1), Some(want.points().len()));
                }
            }
        }
    }
}
