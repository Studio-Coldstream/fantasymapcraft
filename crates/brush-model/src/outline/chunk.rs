//! How an outline is held in memory: each ring as shared chunks, runs of its vertices with the
//! owner spans of the edges that start at them, under shared trees (plan P1b O3, the narrowed F1
//! of decision D71: chunks keyed by cell).
//!
//! **Where a chunk ends.** A ring's vertices are cut into runs where the ring moves from one cell
//! (a square of `2^`[`CHUNK_CELL_LOG2`] quanta, aligned to the map origin like `geom`'s cells) to
//! another and stays: before a vertex when the [`CELL_SETTLE`] vertices before it lie in one cell
//! and it and the [`CELL_SETTLE`] − 1 after it in another (so a ring that wanders along a cell's
//! side is not cut at every step). And in every window of [`CHUNK_WINDOW`] consecutive vertices,
//! before the one whose hash is smallest (the leftmost on a tie): so no chunk is longer than the
//! window, whatever the vertices, and on ordinary input a chunk has about half the window. The
//! first chunk starts at the ring's canonical first vertex. Every cut depends only on the vertices
//! within [`CHUNK_WINDOW`] of it, never on a count from an earlier cut, so an edit moves no cut
//! further than that from what it changed: the chunks it touches change, with those within a
//! window on each side.
//!
//! **Trees.** A ring's chunks, and an outline's rings, are the leaves of a [`Tree`], cut level by
//! level up to one root. Every chunk, ring and node has a key, a hash (BLAKE3) of all it holds, so
//! equal content has equal keys, and a build gives equal content one allocation (found by key, then
//! compared, so a key collision never joins two contents). A level is cut by its keys alone
//! ([`level_cuts`]): a run of equal keys (equal content) into pieces of [`NODE_RUN`] from its
//! start, where a shift is harmless because the pieces are equal and shared; a stretch of keys that
//! differ from their neighbours by deterministic coin tossing (four rounds of Cole and Vishkin's
//! colour reduction, then the local maxima of the six colours), which gives nodes of at most
//! [`MAX_FANOUT`] children, each cut depending only on the 5 keys before it and the one after. A
//! node has 2 or more children, except one over a single key between two runs (keys `[a, b, b, c]`
//! give blocks of 1, 2 and 1). No cut counts from another, and a level of `n` ≥ 2 nodes has at most
//! `(2n + 1) / 3` nodes above it, so a tree is at most [`MAX_DEPTH`] deep. An edit makes new only
//! the nodes within a few places of what it changed on each level (with dedup, never a run's equal
//! pieces): `O(log n)` nodes of at most [`MAX_FANOUT`] children, whatever the keys, so what a
//! version retains, and what a walk of a version reads below the nodes it has seen, grows with what
//! changed, not with the length of a ring or the number of rings.
//!
//! **Sharing.** [`super::Outline::new_sharing`] reuses every chunk of an earlier outline whose
//! vertices and spans, bit for bit, are those of a chunk of the new one, every tree node whose
//! children are all reused, and every ring whose tree is, so two versions of a coast share all but
//! what an edit changed. Equal outlines have equal chunks, trees and rings, shared or not:
//! equality, the serialized form, the semantic hash and `Debug` read the rings and spans, never
//! how they are held.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use super::{Owner, OwnerInterval, OwnerSpan, strictly_along};
use crate::check::widest_limits;

/// The side of the cells that key a ring's chunks: `2^18` quanta, 256 map units.
pub const CHUNK_CELL_LOG2: u32 = 18;
/// How many vertices a ring must stay in a cell, before and after a cell change, for the change
/// to cut a chunk.
pub const CELL_SETTLE: usize = 3;
/// Every run of this many consecutive vertices holds a cut: the most vertices one chunk holds.
pub const CHUNK_WINDOW: usize = 256;
/// A run of equal keys (equal content) at one level of a tree is cut into pieces of this many
/// from its start (the last piece takes a lone remainder).
pub const NODE_RUN: usize = 8;
/// The most children a tree node has: a stretch's blocks lie between local maxima of a colouring
/// in six colours, at most 10 apart, plus one at the stretch's ends; a run's pieces have at most
/// [`NODE_RUN`] + 1.
pub const MAX_FANOUT: usize = 12;
/// The deepest a tree can be: a level of `n` ≥ 2 nodes has at most `(2n + 1) / 3` above it (a
/// run's pieces have 2 or more, and a stretch's blocks of one lie between runs), and a tree holds
/// fewer than `2^21` items, so at most 36 levels.
pub const MAX_DEPTH: usize = 40;
/// The bytes of an `Arc`'s reference counts, before its value.
pub(crate) const ARC_HEADER: u64 = 2 * size_of::<usize>() as u64;

/// A run of consecutive vertices of one ring, with the owner spans of the edges that start at
/// them, in ring order; the edge from its last vertex runs to the next chunk's first vertex (or
/// the ring's first). Shared between the outline versions that hold it.
#[derive(Clone, Debug)]
pub struct OutlineChunk {
    points: Vec<GridPoint>,
    spans: Vec<OwnerSpan>,
    /// A hash of all it holds (see the [module](self) docs).
    key: u64,
    /// What a tree keeps of it ([`ChunkSum`]).
    sum: ChunkSum,
}

impl PartialEq for OutlineChunk {
    /// The same points and spans, every span parameter bit for bit (`−0` is not `+0`), as the
    /// serialized form tells them apart: `format`'s patches take `==` for "the same bytes". The
    /// key and the sum follow from them.
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && same_bits(self, &other.points, &other.spans)
    }
}

/// Whether `c` holds `points` and `spans`, every span parameter bit for bit.
fn same_bits(c: &OutlineChunk, points: &[GridPoint], spans: &[OwnerSpan]) -> bool {
    let bits = |s: &OwnerSpan| (s.from, s.interval.owner, s.interval.segment, s.interval.t.map(f64::to_bits));
    c.points == points && c.spans.len() == spans.len() && c.spans.iter().zip(spans).all(|(a, b)| bits(a) == bits(b))
}

/// `q.x · p.y − p.x · q.y`: the edge `p → q`'s part of a ring's twice signed area (positive for a
/// ring that turns counter-clockwise with `y` down, as [`fantasymapcraft_geom::Ring::twice_area`]).
pub(crate) fn area_term(p: GridPoint, q: GridPoint) -> i128 {
    i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)
}

/// What a tree keeps of a run of a ring's vertices (a chunk, or the chunks below a node): how many
/// vertices and spans, the smallest vertex, the first and last, the twice signed area of the
/// edges between them (not the edge from the last back to the first), and the corners of their
/// bounding box. Summed in order ([`Item::join`]), it answers a ring's or a run's vertex count,
/// smallest vertex and area in a descent, without reading the vertices below, and which nodes may
/// hold a point ([`super::Outline::find_edge`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkSum {
    pub vertices: usize,
    pub spans: usize,
    pub low: GridPoint,
    pub first: GridPoint,
    pub last: GridPoint,
    pub area: i128,
    /// The vertices' bounding box (meaningless with no vertex).
    pub bounds: Bounds,
}

/// A bounding box of vertices with its corners in `i32` (16 bytes in every tree node and chunk): a
/// stored coordinate lies within the map's extent (2³⁰), and one beyond `i32` stretches the box to
/// no end on that side, so a box never leaves out a vertex it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

/// A coordinate as an `i32`, saturating (the box's ends then reach no end on that side).
fn narrow(v: i64) -> i32 {
    i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
}

impl Bounds {
    /// The box of the one point `p`.
    pub fn of(p: GridPoint) -> Bounds {
        let (x, y) = (narrow(p.x), narrow(p.y));
        Bounds { x0: x, y0: y, x1: x, y1: y }
    }

    /// The box of both.
    pub fn join(self, o: Bounds) -> Bounds {
        Bounds { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }

    /// Its corners as quanta, a saturated side reaching to the end of `i64`.
    fn ends(&self) -> (i64, i64, i64, i64) {
        let lo = |v: i32| if v == i32::MIN { i64::MIN } else { i64::from(v) };
        let hi = |v: i32| if v == i32::MAX { i64::MAX } else { i64::from(v) };
        (lo(self.x0), lo(self.y0), hi(self.x1), hi(self.y1))
    }

    /// Whether it holds `p`.
    pub fn holds(&self, p: GridPoint) -> bool {
        let (x0, y0, x1, y1) = self.ends();
        x0 <= p.x && p.x <= x1 && y0 <= p.y && p.y <= y1
    }

    /// Whether it meets `r`.
    pub fn meets(&self, r: &GridRect) -> bool {
        let (x0, y0, x1, y1) = self.ends();
        x0 <= r.max().x && r.min().x <= x1 && y0 <= r.max().y && r.min().y <= y1
    }

    /// Whether some of it lies at or to the right of `p` and its rows reach `p`'s.
    pub fn reaches_right_of(&self, p: GridPoint) -> bool {
        let (_, y0, x1, y1) = self.ends();
        y0 <= p.y && p.y <= y1 && p.x <= x1
    }

    /// It as a rectangle.
    pub fn rect(&self) -> GridRect {
        let (x0, y0, x1, y1) = self.ends();
        GridRect::new(GridPoint::new(x0, y0), GridPoint::new(x1, y1))
    }
}

impl ChunkSum {
    /// The sum of the run `points` with `spans` spans.
    pub(crate) fn of(points: &[GridPoint], spans: usize) -> ChunkSum {
        let (Some(&first), Some(&last), Some(&low)) = (points.first(), points.last(), points.iter().min()) else { return ChunkSum::default() };
        let area = points.windows(2).filter_map(|w| Some(area_term(*w.first()?, *w.get(1)?))).sum();
        let bounds = points.iter().fold(Bounds::of(first), |b, &p| b.join(Bounds::of(p)));
        ChunkSum { vertices: points.len(), spans, low, first, last, area, bounds }
    }

    /// Whether its bounding box holds `p` (never, with no vertex).
    pub fn may_hold(&self, p: GridPoint) -> bool {
        self.vertices > 0 && self.bounds.holds(p)
    }
}

/// What a tree keeps of a run of rings: how many, how many are outer rings, their vertices and
/// spans, and the corners of their bounding box (meaningless with no ring).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingSum {
    pub rings: usize,
    pub outers: usize,
    pub vertices: usize,
    pub spans: usize,
    pub bounds: Bounds,
}

impl RingSum {
    /// Whether its bounding box holds `p` (never, with no ring).
    pub fn may_hold(&self, p: GridPoint) -> bool {
        self.rings > 0 && self.bounds.holds(p)
    }
}

/// What a [`Tree`] holds: chunks or rings. Each has a key (see the [module](self) docs) and a sum
/// that the tree keeps per node, joined in order.
pub trait Item {
    type Sum: Copy + Default + std::fmt::Debug;
    fn key(&self) -> u64;
    fn sum(&self) -> Self::Sum;
    /// The sum of a run followed by another.
    fn join(a: Self::Sum, b: Self::Sum) -> Self::Sum;
}

impl Item for OutlineChunk {
    type Sum = ChunkSum;

    fn key(&self) -> u64 {
        self.key
    }

    fn sum(&self) -> ChunkSum {
        self.sum
    }

    fn join(a: ChunkSum, b: ChunkSum) -> ChunkSum {
        if a.vertices == 0 {
            return b;
        }
        if b.vertices == 0 {
            return a;
        }
        ChunkSum {
            vertices: a.vertices + b.vertices,
            spans: a.spans + b.spans,
            low: a.low.min(b.low),
            first: a.first,
            last: b.last,
            area: a.area + b.area + area_term(a.last, b.first),
            bounds: a.bounds.join(b.bounds),
        }
    }
}

/// The key of a chunk of `points` and `spans`: a hash of all it would hold.
pub(crate) fn chunk_key(points: &[GridPoint], spans: &[OwnerSpan]) -> u64 {
    let mut h = Hasher::new();
    h.update(b"chunk");
    for p in points {
        h.update(&p.x.to_le_bytes()).update(&p.y.to_le_bytes());
    }
    for s in spans {
        let (kind, id) = match s.interval.owner {
            Owner::Entry(id) => (0u8, id),
            Owner::BaseRun(id) => (1u8, id),
        };
        h.update(&s.from.x.to_le_bytes()).update(&s.from.y.to_le_bytes()).update(&[kind]).update(&id.raw().to_le_bytes());
        h.update(&s.interval.segment.to_le_bytes()).update(&s.interval.t[0].to_bits().to_le_bytes()).update(&s.interval.t[1].to_bits().to_le_bytes());
    }
    key_of(&h)
}

#[cfg(test)]
thread_local! {
    /// How many chunks this thread has compared by content: lets unit tests bound a build's work.
    static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl OutlineChunk {
    /// The chunk of `points` with `spans`, which follow them.
    pub(crate) fn new(points: &[GridPoint], spans: &[OwnerSpan]) -> OutlineChunk {
        OutlineChunk { points: points.to_vec(), spans: spans.to_vec(), key: chunk_key(points, spans), sum: ChunkSum::of(points, spans.len()) }
    }

    pub fn points(&self) -> &[GridPoint] {
        &self.points
    }

    /// The spans of the edges that start at this chunk's vertices.
    pub fn spans(&self) -> &[OwnerSpan] {
        &self.spans
    }

    /// The bytes this chunk owns on the heap: its vertex and span buffers, by capacity. `None`
    /// past `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        bytes_of(self.points.capacity(), size_of::<GridPoint>())?.checked_add(bytes_of(self.spans.capacity(), size_of::<OwnerSpan>())?)
    }

    /// The same vertices and spans, every span parameter bit for bit (`−0` is not `+0`): what may
    /// be shared without changing the serialized form.
    pub(crate) fn same_as(&self, points: &[GridPoint], spans: &[OwnerSpan]) -> bool {
        #[cfg(test)]
        COMPARED.with(|c| c.set(c.get() + 1));
        same_bits(self, points, spans)
    }
}

/// The first 8 bytes of a hash, as a key.
fn key_of(h: &Hasher) -> u64 {
    let out = h.finalize();
    let mut b = [0u8; 8];
    b.copy_from_slice(out.get(..8).unwrap_or(&[0; 8]));
    u64::from_le_bytes(b)
}

/// `count` things of `each` bytes; `None` past `u64::MAX`.
fn bytes_of(count: usize, each: usize) -> Option<u64> {
    u64::try_from(count).ok()?.checked_mul(u64::try_from(each).ok()?)
}

/// A node's children: the items (chunks or rings) of a leaf, or the nodes below.
#[derive(Debug)]
pub(crate) enum Children<T: Item> {
    Items(Vec<Arc<T>>),
    Nodes(Vec<Arc<Tree<T>>>),
}

/// A node of a shared tree over a sequence of items (a ring's chunks, an outline's rings): its
/// children, and how many items lie below it (see the [module](self) docs).
#[derive(Debug)]
pub struct Tree<T: Item> {
    pub(crate) children: Children<T>,
    pub(crate) len: usize,
    /// A hash of its children's keys.
    pub(crate) key: u64,
    /// Its items' sums, joined in order.
    pub(crate) sum: T::Sum,
    /// How many levels it has, 1 for a node over items: kept with the node, so that reading it
    /// reads nothing below ([`Tree::height`]). A tree's levels are fewer than `u32::MAX`, since
    /// each holds at least twice the items of the level above but for its root.
    height: u32,
}

/// A node's children as a reader sees them ([`Tree::children`]).
#[derive(Debug)]
pub enum TreeChildren<'a, T: Item> {
    /// The items of a node at the lowest level.
    Items(&'a [Arc<T>]),
    /// The nodes below.
    Nodes(&'a [Arc<Tree<T>>]),
}

impl<T: Item> Clone for TreeChildren<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Item> Copy for TreeChildren<'_, T> {}

impl<T: Item> Tree<T> {
    /// Its children, read without copying: constant time. Each node and item is an `Arc`, shared
    /// between the versions that hold it, so its address says which versions hold it
    /// ([`super::Comparison`]).
    pub fn children(&self) -> TreeChildren<'_, T> {
        match &self.children {
            Children::Items(v) => TreeChildren::Items(v),
            Children::Nodes(v) => TreeChildren::Nodes(v),
        }
    }

    /// A hash of its children's keys (and so of everything below it): equal content has equal
    /// keys, and two keys that differ say the content differs.
    pub fn key(&self) -> u64 {
        self.key
    }

    pub(crate) fn empty() -> Self {
        Tree { children: Children::Items(Vec::new()), len: 0, key: 0, sum: T::Sum::default(), height: 1 }
    }

    /// Its items' sums, joined in order.
    pub fn sum(&self) -> T::Sum {
        self.sum
    }

    /// How many items lie below this node.
    pub fn len(&self) -> usize {
        self.len
    }

    fn node_count(&self) -> u64 {
        1u64.saturating_add(match &self.children {
            Children::Items(_) => 0,
            Children::Nodes(nodes) => nodes.iter().map(|n| n.node_count()).fold(0, u64::saturating_add),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The bytes this node owns on the heap: its list of children, by capacity (saturating at
    /// `u64::MAX`), not the children.
    pub fn heap_bytes(&self) -> u64 {
        match &self.children {
            Children::Items(v) => bytes_of(v.capacity(), size_of::<Arc<T>>()),
            Children::Nodes(v) => bytes_of(v.capacity(), size_of::<Arc<Tree<T>>>()),
        }
        .unwrap_or(u64::MAX)
    }

    /// The items below, in order.
    pub fn items(&self) -> Items<'_, T> {
        Items::new(self)
    }

    /// The items below from the one at `index` on, in order: found by one descent, not by
    /// reading the items before it.
    pub fn items_from(&self, index: usize) -> Items<'_, T> {
        Items::from_index(self, index)
    }

    /// The children's sums, joined in order, of the items `from..to` below this node, and what
    /// `partial` gives for an item only part of whose own run falls in the range, given the item,
    /// where that part starts in it and where it ends (in the item's own units of `weight`). Items
    /// are measured by `weight` (a chunk's vertices); one descent per end of the range.
    pub(crate) fn range_sum(&self, from: usize, to: usize, weight: &dyn Fn(&T::Sum) -> usize, partial: &dyn Fn(&T, usize, usize) -> T::Sum) -> T::Sum {
        let mut out = T::Sum::default();
        self.range_sum_at(0, from, to, weight, partial, &mut out);
        out
    }

    fn range_sum_at(
        &self,
        offset: usize,
        from: usize,
        to: usize,
        weight: &dyn Fn(&T::Sum) -> usize,
        partial: &dyn Fn(&T, usize, usize) -> T::Sum,
        out: &mut T::Sum,
    ) {
        let end = offset + weight(&self.sum);
        if to <= offset || end <= from {
            return;
        }
        if from <= offset && end <= to {
            *out = T::join(*out, self.sum);
            return;
        }
        let mut at = offset;
        match &self.children {
            Children::Items(v) => {
                for item in v {
                    let w = weight(&item.sum());
                    let (a, b) = (from.max(at), to.min(at + w));
                    if a < b {
                        *out = T::join(*out, if a == at && b == at + w { item.sum() } else { partial(item, a - at, b - at) });
                    }
                    at += w;
                }
            }
            Children::Nodes(v) => {
                for n in v {
                    n.range_sum_at(at, from, to, weight, partial, out);
                    at += weight(&n.sum);
                }
            }
        }
    }

    /// The item holding unit `at` of `weight` (a chunk holding vertex `at`), its index among the
    /// items and where its units start: one descent.
    pub(crate) fn find(&self, mut at: usize, weight: &dyn Fn(&T::Sum) -> usize) -> Option<(&Arc<T>, usize, usize)> {
        let (mut node, mut index, mut start) = (self, 0usize, 0usize);
        loop {
            match &node.children {
                Children::Items(v) => {
                    for item in v {
                        let w = weight(&item.sum());
                        if at < w {
                            return Some((item, index, start));
                        }
                        (at, index, start) = (at - w, index + 1, start + w);
                    }
                    return None;
                }
                Children::Nodes(v) => {
                    let mut next = None;
                    for n in v {
                        let w = weight(&n.sum);
                        if at < w {
                            next = Some(n);
                            break;
                        }
                        (at, index, start) = (at - w, index + n.len, start + w);
                    }
                    node = next?;
                }
            }
        }
    }

    /// How many levels it has, 1 for a node over items: constant time, kept with the node.
    pub fn height(&self) -> usize {
        self.height as usize
    }

    /// How many children it has.
    pub fn width(&self) -> usize {
        match &self.children {
            Children::Items(v) => v.len(),
            Children::Nodes(v) => v.len(),
        }
    }

    /// The same children, each the same allocation.
    fn holds_exactly(&self, children: &Children<T>) -> bool {
        match (&self.children, children) {
            (Children::Items(a), Children::Items(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b)),
            (Children::Nodes(a), Children::Nodes(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b)),
            _ => false,
        }
    }

    /// Visits this node and, where `visit` says so, the nodes and items below it; `false` if it
    /// said stop.
    fn visit<'a>(
        node: &'a Arc<Tree<T>>,
        as_node: &dyn Fn(&'a Arc<Tree<T>>) -> OutlineNode<'a>,
        item: &mut ItemVisit<'_, 'a, T>,
        visit: &mut Visit<'_, 'a>,
    ) -> bool {
        match visit(as_node(node)) {
            NodeVisit::Stop => return false,
            NodeVisit::Skip => return true,
            NodeVisit::Descend => {}
        }
        match &node.children {
            Children::Items(v) => v.iter().all(|i| item(i, visit)),
            Children::Nodes(v) => v.iter().all(|n| Self::visit(n, as_node, item, visit)),
        }
    }

    /// Every node below and including this one, by key, for sharing.
    fn collect(node: &Arc<Tree<T>>, into: &mut Nodes<T>) {
        into.entry(node.key).or_default().push(Arc::clone(node));
        if let Children::Nodes(v) = &node.children {
            v.iter().for_each(|n| Self::collect(n, into));
        }
    }
}

/// A walk's visitor ([`super::Outline::visit_nodes`]).
type Visit<'v, 'a> = dyn FnMut(OutlineNode<'a>) -> NodeVisit + 'v;
/// What a walk does at one item of a tree, given the visitor; `false` to stop.
type ItemVisit<'f, 'a, T> = dyn FnMut(&'a Arc<T>, &mut Visit<'_, 'a>) -> bool + 'f;

/// The items below a [`Tree`] node, in order.
pub struct Items<'a, T: Item> {
    /// The children still to read at each level above the current leaf.
    stack: [std::slice::Iter<'a, Arc<Tree<T>>>; MAX_DEPTH],
    depth: usize,
    leaf: std::slice::Iter<'a, Arc<T>>,
    left: usize,
}

impl<T: Item> Clone for Items<'_, T> {
    fn clone(&self) -> Self {
        Items { stack: self.stack.clone(), depth: self.depth, leaf: self.leaf.clone(), left: self.left }
    }
}

impl<'a, T: Item> Items<'a, T> {
    fn new(root: &'a Tree<T>) -> Self {
        let mut items = Items { stack: std::array::from_fn(|_| [].iter()), depth: 0, leaf: [].iter(), left: root.len };
        items.descend(root);
        items
    }

    /// From the item at `index` on: down the path to it, keeping the rest of each level.
    fn from_index(root: &'a Tree<T>, mut index: usize) -> Self {
        let mut items = Items { stack: std::array::from_fn(|_| [].iter()), depth: 0, leaf: [].iter(), left: root.len.saturating_sub(index) };
        let mut node = root;
        loop {
            match &node.children {
                Children::Items(v) => {
                    items.leaf = v.get(index.min(v.len())..).unwrap_or(&[]).iter();
                    return items;
                }
                Children::Nodes(v) => {
                    let mut k = 0;
                    while let Some(child) = v.get(k).filter(|c| index >= c.len) {
                        index -= child.len;
                        k += 1;
                    }
                    let (Some(child), Some(slot)) = (v.get(k), items.stack.get_mut(items.depth)) else {
                        items.left = 0;
                        return items;
                    };
                    *slot = v.get(k + 1..).unwrap_or(&[]).iter();
                    items.depth += 1;
                    node = child;
                }
            }
        }
    }

    /// Down the first children from `node` to a leaf, keeping the rest of each level.
    fn descend(&mut self, mut node: &'a Tree<T>) {
        loop {
            match &node.children {
                Children::Items(v) => {
                    self.leaf = v.iter();
                    return;
                }
                Children::Nodes(v) => {
                    let mut rest = v.iter();
                    let (Some(first), Some(slot)) = (rest.next(), self.stack.get_mut(self.depth)) else {
                        self.leaf = [].iter();
                        return;
                    };
                    *slot = rest;
                    self.depth += 1;
                    node = first;
                }
            }
        }
    }
}

impl<'a, T: Item> Iterator for Items<'a, T> {
    type Item = &'a Arc<T>;

    fn next(&mut self) -> Option<&'a Arc<T>> {
        loop {
            if let Some(item) = self.leaf.next() {
                self.left = self.left.saturating_sub(1);
                return Some(item);
            }
            loop {
                let next = self.stack.get_mut(self.depth.checked_sub(1)?)?.next();
                match next {
                    Some(node) => {
                        self.descend(node);
                        break;
                    }
                    None => self.depth -= 1,
                }
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl<T: Item> ExactSizeIterator for Items<'_, T> {}

/// One ring: its chunks under a tree, its vertex and span counts, and whether it is a polygon's
/// outer ring (its winding says so, so it is part of what the ring is). Shared between the
/// outline versions that hold it (see the [module](self) docs).
#[derive(Debug)]
pub struct RingNode {
    chunks: Arc<Tree<OutlineChunk>>,
    vertices: usize,
    spans: usize,
    outer: bool,
    /// Its chunk tree's key, with whether it is an outer ring.
    key: u64,
}

impl Item for RingNode {
    type Sum = RingSum;

    fn key(&self) -> u64 {
        self.key
    }

    fn sum(&self) -> RingSum {
        RingSum { rings: 1, outers: usize::from(self.outer), vertices: self.vertices, spans: self.spans, bounds: self.chunks.sum.bounds }
    }

    fn join(a: RingSum, b: RingSum) -> RingSum {
        if a.rings == 0 {
            return b;
        }
        if b.rings == 0 {
            return a;
        }
        RingSum {
            rings: a.rings + b.rings,
            outers: a.outers + b.outers,
            vertices: a.vertices + b.vertices,
            spans: a.spans + b.spans,
            bounds: a.bounds.join(b.bounds),
        }
    }
}

impl RingNode {
    /// The ring, read through its chunks.
    pub fn view(&self) -> OutlineRing<'_> {
        OutlineRing { ring: self }
    }

    /// The ring over `chunks`, an outer ring or a hole.
    pub(crate) fn over(chunks: Arc<Tree<OutlineChunk>>, outer: bool) -> RingNode {
        let mut h = Hasher::new();
        h.update(b"ring").update(&chunks.key.to_le_bytes()).update(&[u8::from(outer)]);
        let key = key_of(&h);
        let ChunkSum { vertices, spans, .. } = chunks.sum;
        RingNode { chunks, vertices, spans, outer, key }
    }

    /// Its chunks' tree.
    pub fn chunk_tree(&self) -> &Arc<Tree<OutlineChunk>> {
        &self.chunks
    }

    pub fn is_outer(&self) -> bool {
        self.outer
    }

    pub fn len(&self) -> usize {
        self.vertices
    }

    pub fn is_empty(&self) -> bool {
        self.vertices == 0
    }
}

impl PartialEq for RingNode {
    fn eq(&self, other: &Self) -> bool {
        self.vertices == other.vertices
            && self.outer == other.outer
            && (Arc::ptr_eq(&self.chunks, &other.chunks) || self.chunks.items().zip(other.chunks.items()).all(|(a, b)| Arc::ptr_eq(a, b) || a == b))
    }
}

/// What a version of an outline owns alone: the root of its rings' tree (in
/// `geom::MultiPolygon::rings` order) and its counts, below which everything is shared.
#[derive(Debug)]
pub struct OutlineIndex {
    rings: Arc<Tree<RingNode>>,
    polygons: usize,
    vertices: usize,
    spans: usize,
}

impl Default for OutlineIndex {
    fn default() -> Self {
        OutlineIndex { rings: Arc::new(Tree::empty()), polygons: 0, vertices: 0, spans: 0 }
    }
}

impl PartialEq for OutlineIndex {
    fn eq(&self, other: &Self) -> bool {
        self.polygons == other.polygons
            && self.rings.len == other.rings.len
            && (Arc::ptr_eq(&self.rings, &other.rings) || self.rings.items().zip(other.rings.items()).all(|(a, b)| Arc::ptr_eq(a, b) || a == b))
    }
}

/// One node an outline holds, as a memory walk meets it ([`super::Outline::visit_nodes`]).
#[derive(Clone, Copy, Debug)]
pub enum OutlineNode<'a> {
    /// The node a version owns alone.
    Index(&'a Arc<OutlineIndex>),
    /// A node of the tree over the rings.
    Rings(&'a Arc<Tree<RingNode>>),
    Ring(&'a Arc<RingNode>),
    /// A node of a ring's tree over its chunks.
    Chunks(&'a Arc<Tree<OutlineChunk>>),
    Chunk(&'a Arc<OutlineChunk>),
}

/// What a walk wants after a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeVisit {
    /// Go below it.
    Descend,
    /// Not below it (seen before), but on to the next.
    Skip,
    /// End the walk now.
    Stop,
}

impl OutlineNode<'_> {
    /// The node's identity: its address, the same for every version that shares it.
    pub fn addr(self) -> usize {
        match self {
            OutlineNode::Index(a) => Arc::as_ptr(a).addr(),
            OutlineNode::Rings(a) => Arc::as_ptr(a).addr(),
            OutlineNode::Ring(a) => Arc::as_ptr(a).addr(),
            OutlineNode::Chunks(a) => Arc::as_ptr(a).addr(),
            OutlineNode::Chunk(a) => Arc::as_ptr(a).addr(),
        }
    }

    /// The bytes the node owns, not counting the nodes below it: its `Arc`'s counts, its inline
    /// size and its buffers by capacity (saturating at `u64::MAX`). Constant time.
    pub fn bytes(self) -> u64 {
        let own = match self {
            OutlineNode::Index(_) => Some(size_of::<OutlineIndex>() as u64),
            OutlineNode::Rings(t) => (size_of::<Tree<RingNode>>() as u64).checked_add(t.heap_bytes()),
            OutlineNode::Ring(_) => Some(size_of::<RingNode>() as u64),
            OutlineNode::Chunks(t) => (size_of::<Tree<OutlineChunk>>() as u64).checked_add(t.heap_bytes()),
            OutlineNode::Chunk(c) => c.heap_bytes().and_then(|h| h.checked_add(size_of::<OutlineChunk>() as u64)),
        };
        own.and_then(|b| b.checked_add(ARC_HEADER)).unwrap_or(u64::MAX)
    }

    /// The part of [`OutlineNode::bytes`] that is a chunk's span buffer (0 for any other node).
    pub fn span_bytes(self) -> u64 {
        match self {
            OutlineNode::Chunk(c) => bytes_of(c.spans.capacity(), size_of::<OwnerSpan>()).unwrap_or(u64::MAX),
            _ => 0,
        }
    }
}

impl OutlineIndex {
    /// The index over the rings of `rings`, `polygons` of them outer rings.
    pub(crate) fn from_parts(rings: Arc<Tree<RingNode>>, polygons: usize) -> OutlineIndex {
        let RingSum { vertices, spans, .. } = rings.sum;
        OutlineIndex { rings, polygons, vertices, spans }
    }

    /// Its rings' tree.
    pub fn ring_tree(&self) -> &Arc<Tree<RingNode>> {
        &self.rings
    }

    pub(super) fn polygon_count(&self) -> usize {
        self.polygons
    }

    pub(super) fn vertices(&self) -> usize {
        self.vertices
    }

    pub(super) fn spans(&self) -> usize {
        self.spans
    }

    pub(super) fn ring_count(&self) -> usize {
        self.rings.len
    }

    pub(super) fn rings(&self) -> Items<'_, RingNode> {
        self.rings.items()
    }

    /// Each polygon's rings: its outer ring, then its holes.
    pub(super) fn polygons(&self) -> Polygons<'_> {
        Polygons { rings: self.rings.items(), left: self.polygons }
    }

    /// Visits `index` and the nodes below it, top down (see [`super::Outline::visit_nodes`]).
    pub(super) fn visit<'a>(index: &'a Arc<OutlineIndex>, visit: &mut Visit<'_, 'a>) -> bool {
        match visit(OutlineNode::Index(index)) {
            NodeVisit::Stop => return false,
            NodeVisit::Skip => return true,
            NodeVisit::Descend => {}
        }
        let mut ring = |r: &'a Arc<RingNode>, visit: &mut Visit<'_, 'a>| match visit(OutlineNode::Ring(r)) {
            NodeVisit::Stop => false,
            NodeVisit::Skip => true,
            NodeVisit::Descend => {
                let mut chunk = |c: &'a Arc<OutlineChunk>, visit: &mut Visit<'_, 'a>| visit(OutlineNode::Chunk(c)) != NodeVisit::Stop;
                Tree::visit(&r.chunks, &OutlineNode::Chunks, &mut chunk, visit)
            }
        };
        Tree::visit(&index.rings, &OutlineNode::Rings, &mut ring, visit)
    }

    /// The index of `region` with `spans[i]` owning ring `i`, which must follow the rings (as
    /// `Outline::check_spans` checks), reusing every chunk, tree node and ring of `like` it can.
    pub(super) fn build(region: &MultiPolygon, spans: &[Vec<OwnerSpan>], like: Option<&OutlineIndex>) -> OutlineIndex {
        let mut shared = Shared::of(like);
        let mut rings = Vec::new();
        let mut spans = spans.iter();
        for polygon in region.polygons() {
            for (k, ring) in polygon.rings().enumerate() {
                rings.push(store_ring(ring, spans.next().map_or(&[], Vec::as_slice), k == 0, &mut shared));
            }
        }
        Self::of(rings, region.polygons().len(), &mut shared)
    }

    /// The sharing build charged before each phase, including only chunks that are new.
    pub(super) fn build_within(region: &MultiPolygon, spans: &[Vec<OwnerSpan>], like: &OutlineIndex, cap: u64) -> Result<OutlineIndex, crate::BrushModelError> {
        use super::seq::Room;
        let room = Room::new(cap);
        // Each existing chunk, ring and tree node has one map entry and one Arc slot.
        let mut nodes = 0u64;
        nodes = nodes.saturating_add(like.rings.node_count());
        for r in like.rings.items() {
            nodes = nodes.saturating_add(1);
            nodes = nodes.saturating_add(r.chunks.node_count());
            nodes = nodes.saturating_add(r.chunks.len() as u64);
        }
        room.charge(nodes.saturating_mul(256))?;
        let mut shared = Shared::of(Some(like));
        let mut rings = Vec::new();
        let mut spans = spans.iter();
        for polygon in region.polygons() {
            for (k, ring) in polygon.rings().enumerate() {
                let spans: &[OwnerSpan] = spans.next().map_or(&[], Vec::as_slice);
                // Edge offsets, vertex hashes, cuts, window deque and tree-level scratch.
                room.charge((ring.points().len() as u64).saturating_mul(96).saturating_add(2048))?;
                let mut offsets = Vec::with_capacity(ring.points().len() + 1);
                let mut at = 0;
                for (a, b) in ring.edges() {
                    offsets.push(at);
                    at += 1;
                    let mut from = a;
                    while let Some(s) = spans.get(at).filter(|s| strictly_along(a, b, from, s.from)) {
                        from = s.from;
                        at += 1;
                    }
                }
                offsets.push(at.min(spans.len()));
                let cuts = chunk_starts(ring.points());
                for (a, b) in cuts.iter().copied().zip(cuts.iter().copied().skip(1).chain([ring.points().len()])) {
                    let points = ring.points().get(a..b).ok_or(crate::BrushModelError::SpansMisaligned)?;
                    let first = *offsets.get(a).ok_or(crate::BrushModelError::SpansMisaligned)?;
                    let last = *offsets.get(b).ok_or(crate::BrushModelError::SpansMisaligned)?;
                    let part = spans.get(first..last).ok_or(crate::BrushModelError::SpansMisaligned)?;
                    let key = chunk_key(points, part);
                    let reused = shared.chunks.get(&key).is_some_and(|cs| cs.iter().any(|c| c.same_as(points, part)));
                    // Tree nodes, map entries and Arc slots: all levels, even if none share.
                    room.charge(4 * (Room::node_bytes::<OutlineChunk>() + 6 * size_of::<usize>() as u64))?;
                    if !reused {
                        room.charge(
                            (points.len() as u64)
                                .saturating_mul(size_of::<GridPoint>() as u64)
                                .saturating_add((part.len() as u64).saturating_mul(size_of::<OwnerSpan>() as u64))
                                .saturating_add(size_of::<OutlineChunk>() as u64 + ARC_HEADER),
                        )?;
                    }
                }
                drop(cuts);
                drop(offsets);
                rings.push(store_ring(ring, spans, k == 0, &mut shared));
            }
        }
        Ok(Self::of(rings, region.polygons().len(), &mut shared))
    }

    /// Reuse stored chunks directly, without copying their points or owner spans. The charge
    /// covers the sharing maps, ring handles and every level's construction scratch and nodes.
    pub(super) fn reshare_charge(&self, like: &OutlineIndex, cap: u64) -> Result<u64, crate::BrushModelError> {
        use super::seq::{MAP_ENTRY, Room};
        let room = Room::new(cap.min(u64::MAX - 1));
        let mut nodes = like.rings.node_count();
        for r in like.rings.items() {
            nodes = nodes.saturating_add(1).saturating_add(r.chunks.node_count()).saturating_add(r.chunks.len() as u64);
        }
        room.charge(nodes.saturating_mul(MAP_ENTRY))?;
        room.stored::<RingNode>(self.rings.len(), self.rings.node_count())?;
        for r in self.rings.items() {
            // One map entry per chunk (including collisions' growing Arc lists), and one ring.
            room.charge((r.chunks.len() as u64).saturating_mul(MAP_ENTRY))?;
            room.charge(size_of::<RingNode>() as u64 + ARC_HEADER + MAP_ENTRY)?;
            room.stored::<OutlineChunk>(r.chunks.len(), r.chunks.node_count())?;
        }
        room.charge(size_of::<OutlineIndex>() as u64 + ARC_HEADER)?;
        Ok(room.used())
    }

    pub(super) fn reshare_within(&self, like: &OutlineIndex, cap: u64) -> Result<(OutlineIndex, u64), crate::BrushModelError> {
        let bytes = self.reshare_charge(like, cap)?;
        let mut shared = Shared::of(Some(like));
        let mut rings = Vec::new();
        for r in self.rings.items() {
            let chunks = r
                .chunks
                .items()
                .map(|c| {
                    let found = shared.chunks.get(&c.key).and_then(|cs| cs.iter().find(|old| old.same_as(&c.points, &c.spans)));
                    if let Some(old) = found {
                        Arc::clone(old)
                    } else {
                        shared.chunks.entry(c.key).or_default().push(Arc::clone(c));
                        Arc::clone(c)
                    }
                })
                .collect();
            let chunks = tree(chunks, &mut shared.chunk_nodes);
            rings.push(shared.ring(chunks, r.vertices, r.spans, r.outer));
        }
        Ok((Self::of(rings, self.polygons, &mut shared), bytes))
    }

    /// The index over `rings`, its tree shared from `shared` where it can be.
    fn of(rings: Vec<Arc<RingNode>>, polygons: usize, shared: &mut Shared) -> OutlineIndex {
        let vertices = rings.iter().map(|r| r.vertices).sum();
        let spans = rings.iter().map(|r| r.spans).sum();
        let rings = tree(rings, &mut shared.ring_nodes);
        OutlineIndex { rings, polygons, vertices, spans }
    }

    /// This index with every span's owner renamed by `rename`; a chunk none of whose owners
    /// changes is shared, and so is every node and ring of such chunks.
    pub(super) fn with_owners(&self, rename: &dyn Fn(Owner) -> Owner) -> OutlineIndex {
        let mut shared = Shared::of(Some(self));
        let mut rings = Vec::with_capacity(self.rings.len);
        for r in self.rings.items() {
            let chunks: Vec<Arc<OutlineChunk>> = r
                .chunks
                .items()
                .map(|c| {
                    if c.spans.iter().all(|s| rename(s.interval.owner) == s.interval.owner) {
                        return Arc::clone(c);
                    }
                    let spans: Vec<OwnerSpan> =
                        c.spans.iter().map(|s| OwnerSpan { interval: OwnerInterval { owner: rename(s.interval.owner), ..s.interval }, ..*s }).collect();
                    shared.chunk(&c.points, &spans)
                })
                .collect();
            let chunks = tree(chunks, &mut shared.chunk_nodes);
            rings.push(shared.ring(chunks, r.vertices, r.spans, r.outer));
        }
        Self::of(rings, self.polygons, &mut shared)
    }
}

/// Tree nodes by key, to be shared.
pub(crate) type Nodes<T> = BTreeMap<u64, Vec<Arc<Tree<T>>>>;

/// What a build can share: an earlier outline's chunks, rings and tree nodes, and everything the
/// build has made so far, so equal content gets one allocation. All are found by key, so a lookup
/// compares content only with what has the same key: equal content, or a key collision.
struct Shared {
    chunks: BTreeMap<u64, Vec<Arc<OutlineChunk>>>,
    rings: BTreeMap<u64, Vec<Arc<RingNode>>>,
    chunk_nodes: Nodes<OutlineChunk>,
    ring_nodes: Nodes<RingNode>,
}

impl Shared {
    fn of(like: Option<&OutlineIndex>) -> Self {
        let mut shared = Shared { chunks: BTreeMap::new(), rings: BTreeMap::new(), chunk_nodes: BTreeMap::new(), ring_nodes: BTreeMap::new() };
        let Some(like) = like else { return shared };
        Tree::collect(&like.rings, &mut shared.ring_nodes);
        for r in like.rings.items() {
            shared.rings.entry(r.key).or_default().push(Arc::clone(r));
            Tree::collect(&r.chunks, &mut shared.chunk_nodes);
            for c in r.chunks.items() {
                shared.chunks.entry(c.key).or_default().push(Arc::clone(c));
            }
        }
        shared
    }

    /// A chunk of `points` and `spans`: one equal to it bit for bit, or a new one.
    fn chunk(&mut self, points: &[GridPoint], spans: &[OwnerSpan]) -> Arc<OutlineChunk> {
        let key = chunk_key(points, spans);
        let found = self.chunks.get(&key).and_then(|cs| cs.iter().find(|c| c.same_as(points, spans)));
        if let Some(c) = found {
            return Arc::clone(c);
        }
        let c = Arc::new(OutlineChunk { points: points.to_vec(), spans: spans.to_vec(), key, sum: ChunkSum::of(points, spans.len()) });
        self.chunks.entry(key).or_default().push(Arc::clone(&c));
        c
    }

    /// A ring over `chunks`: one over the same tree, or a new one.
    fn ring(&mut self, chunks: Arc<Tree<OutlineChunk>>, vertices: usize, spans: usize, outer: bool) -> Arc<RingNode> {
        let mut h = Hasher::new();
        h.update(b"ring").update(&chunks.key.to_le_bytes()).update(&[u8::from(outer)]);
        let key = key_of(&h);
        let found = self.rings.get(&key).and_then(|rs| rs.iter().find(|r| Arc::ptr_eq(&r.chunks, &chunks) && r.outer == outer));
        if let Some(r) = found {
            return Arc::clone(r);
        }
        let r = Arc::new(RingNode { chunks, vertices, spans, outer, key });
        self.rings.entry(key).or_default().push(Arc::clone(&r));
        r
    }
}

/// A node over `children` (whose keys are `keys`): one holding exactly them, or a new one.
pub(crate) fn node<T: Item>(children: Children<T>, keys: &[u64], len: usize, nodes: &mut Nodes<T>) -> Arc<Tree<T>> {
    let mut h = Hasher::new();
    h.update(b"node");
    for k in keys {
        h.update(&k.to_le_bytes());
    }
    let key = key_of(&h);
    if let Some(n) = nodes.get(&key).and_then(|ns| ns.iter().find(|n| n.holds_exactly(&children))) {
        return Arc::clone(n);
    }
    let sum = match &children {
        Children::Items(v) => v.iter().fold(T::Sum::default(), |s, i| T::join(s, i.sum())),
        Children::Nodes(v) => v.iter().fold(T::Sum::default(), |s, n| T::join(s, n.sum)),
    };
    let height = match &children {
        Children::Items(_) => 1,
        Children::Nodes(v) => v.first().map_or(0, |n| n.height).saturating_add(1),
    };
    let n = Arc::new(Tree { children, len, key, sum, height });
    nodes.entry(key).or_default().push(Arc::clone(&n));
    n
}

/// The salt of the hash that cuts a ring's vertices into chunks.
const VERTEX_SALT: u64 = 0x9E37_79B9_7F4A_7C15;

/// The shared tree over `items` (see the [module](self) docs), its nodes reused from `nodes` where
/// they hold exactly the same children.
pub(crate) fn tree<T: Item>(items: Vec<Arc<T>>, nodes: &mut Nodes<T>) -> Arc<Tree<T>> {
    if items.is_empty() {
        return Arc::new(Tree::empty());
    }
    let keys: Vec<u64> = items.iter().map(|i| i.key()).collect();
    let level: Vec<Arc<Tree<T>>> = runs(&level_cuts(&keys), keys.len())
        .into_iter()
        .filter_map(|r| {
            let run = items.get(r.clone())?.to_vec();
            Some(node(Children::Items(run), keys.get(r.clone())?, r.len(), nodes))
        })
        .collect();
    build_up(level, nodes)
}

/// The tree whose level of nodes `level` is (in order), its upper levels cut and shared from
/// `nodes` as [`tree`] cuts them.
pub(crate) fn build_up<T: Item>(mut level: Vec<Arc<Tree<T>>>, nodes: &mut Nodes<T>) -> Arc<Tree<T>> {
    while level.len() > 1 {
        let keys: Vec<u64> = level.iter().map(|n| n.key).collect();
        level = runs(&level_cuts(&keys), keys.len())
            .into_iter()
            .filter_map(|r| {
                let run: Vec<Arc<Tree<T>>> = level.get(r.clone())?.to_vec();
                let len = run.iter().map(|n| n.len).sum();
                Some(node(Children::Nodes(run), keys.get(r)?, len, nodes))
            })
            .collect();
    }
    level.pop().unwrap_or_else(|| Arc::new(Tree::empty()))
}

/// Where one level of a tree is cut, from its keys alone (see the [module](self) docs): 0; each
/// run of two or more equal keys in pieces of [`NODE_RUN`] from its start (a lone remainder joins
/// the piece before it), the run's end cut too; and each stretch between runs at its start and at
/// the local maxima of its colouring ([`stretch_cuts`]).
pub fn level_cuts(keys: &[u64]) -> Vec<usize> {
    let n = keys.len();
    let key = |i: usize| keys.get(i).copied();
    let mut cuts = Vec::new();
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && key(j) == key(i) {
            j += 1;
        }
        if j - i >= 2 {
            let mut s = i;
            while s < j {
                cuts.push(s);
                let e = (s + NODE_RUN).min(j);
                s = if j - e == 1 { j } else { e };
            }
            i = j;
            continue;
        }
        // A stretch: up to the next run's start.
        let mut k = i + 1;
        while k < n && key(k) != key(k - 1) && !(k + 1 < n && key(k + 1) == key(k)) {
            k += 1;
        }
        cuts.extend(stretch_cuts(keys.get(i..k).unwrap_or(&[])).into_iter().map(|c| c + i));
        i = k;
    }
    cuts
}

/// Where a stretch of keys, no two neighbours equal, is cut: 0, and its local maxima after four
/// rounds of Cole and Vishkin's colour reduction (a key's colour from its own bits and its
/// predecessor's: twice the lowest bit where they differ, plus its bit there), which leaves a
/// proper colouring in six colours. Local maxima are never neighbours; one second in the stretch
/// or last in it is not cut, so every block has 2 or more keys (one, for a stretch of one: a
/// single key between two runs), and they are at most 10 apart, so a block has at most [`MAX_FANOUT`].
fn stretch_cuts(keys: &[u64]) -> Vec<usize> {
    let n = keys.len();
    let mut colour = keys.to_vec();
    for _ in 0..4 {
        let prev = colour.clone();
        for (i, c) in colour.iter_mut().enumerate() {
            let own = prev.get(i).copied().unwrap_or(0);
            // The first has no predecessor: as if one differed from it in bit 0.
            let before = if i == 0 { own ^ 1 } else { prev.get(i - 1).copied().unwrap_or(own ^ 1) };
            let k = u64::from((own ^ before).trailing_zeros().min(63));
            *c = 2 * k + ((own >> k) & 1);
        }
    }
    let at = |i: usize| colour.get(i).copied().unwrap_or(0);
    let mut cuts = vec![0];
    cuts.extend((2..n.saturating_sub(1)).filter(|&i| at(i) > at(i - 1) && at(i) > at(i + 1)));
    cuts
}

/// Ranges from sorted starts (the first 0) to `n`.
pub(crate) fn runs(starts: &[usize], n: usize) -> Vec<std::ops::Range<usize>> {
    starts.iter().zip(starts.iter().skip(1).copied().chain([n])).map(|(&s, e)| s..e).collect()
}

/// Where the window rule cuts `keys`: 0, and in every run of `window` consecutive keys the index
/// of the smallest (the leftmost on a tie), ascending. A cut depends only on the keys within
/// `window` of it.
fn window_cuts(keys: &[u64], window: usize) -> Vec<usize> {
    let n = keys.len();
    let window = window.max(1);
    let mut cut = vec![false; n];
    if let Some(c) = cut.first_mut() {
        *c = true;
    }
    // A sliding minimum: the deque holds indexes whose keys increase strictly.
    let mut deque: VecDeque<usize> = VecDeque::new();
    let key = |i: usize| keys.get(i).copied().unwrap_or(u64::MAX);
    for i in 0..n {
        while deque.back().is_some_and(|&b| key(b) > key(i)) {
            deque.pop_back();
        }
        deque.push_back(i);
        if deque.front().is_some_and(|&f| f + window <= i) {
            deque.pop_front();
        }
        // The window ending at `i` is whole, or the whole sequence is shorter than one.
        if (i + 1 >= window || i + 1 == n)
            && let Some(c) = deque.front().and_then(|&f| cut.get_mut(f))
        {
            *c = true;
        }
    }
    (0..n).filter(|&i| cut.get(i).copied().unwrap_or(false)).collect()
}

/// SplitMix64's finaliser: a fixed, platform-independent mix of 64 bits.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A vertex's hash, salted.
fn hash(p: GridPoint, salt: u64) -> u64 {
    mix(mix(p.x.cast_unsigned().wrapping_add(salt)) ^ p.y.cast_unsigned())
}

/// Where a ring's chunks start (see the [module](self) docs): indexes into `points`, the first 0.
pub fn chunk_starts(points: &[GridPoint]) -> Vec<usize> {
    let n = points.len();
    let cell = |i: usize| points.get(i % n.max(1)).map(|p| (p.x >> CHUNK_CELL_LOG2, p.y >> CHUNK_CELL_LOG2));
    // The ring moves from one cell to another before vertex `i` and stays (read cyclically).
    let settled = |i: usize| {
        let (before, after) = (cell(i + n - 1), cell(i));
        before != after && (1..CELL_SETTLE).all(|k| cell(i + n - 1 - k) == before && cell(i + k) == after)
    };
    let keys: Vec<u64> = points.iter().map(|&p| hash(p, VERTEX_SALT)).collect();
    let mut cut = vec![false; n];
    for i in window_cuts(&keys, CHUNK_WINDOW) {
        if let Some(c) = cut.get_mut(i) {
            *c = true;
        }
    }
    if n > 2 * CELL_SETTLE {
        for (i, c) in cut.iter_mut().enumerate().skip(1) {
            *c |= settled(i);
        }
    }
    (0..n).filter(|&i| cut.get(i).copied().unwrap_or(false)).collect()
}

/// The starts of a ring's chunks among its positions `x..=y` (the ring's end, `n`, is not a
/// start), as [`chunk_starts`] gives them over the whole ring, reading only the points within
/// [`CHUNK_WINDOW`] of them, and the first and last [`CELL_SETTLE`] (which the cell rule reads
/// across the ring's seam): `at(i)` is point `i` of a ring of `n` points. `None` when `at` has no
/// point it is asked for.
pub(crate) fn chunk_starts_in(at: &dyn Fn(usize) -> Option<GridPoint>, n: usize, x: usize, y: usize) -> Option<Vec<usize>> {
    let last = y.min(n.checked_sub(1)?);
    if x > last {
        return Some(Vec::new());
    }
    let mut cut = vec![false; last - x + 1];
    let mut mark = |i: usize| {
        if let Some(c) = i.checked_sub(x).and_then(|k| cut.get_mut(k)) {
            *c = true;
        }
    };
    if x == 0 {
        mark(0);
    }
    // Every window of `CHUNK_WINDOW` (the whole ring when it is shorter) that holds a position
    // here cuts at its smallest hash.
    let window = CHUNK_WINDOW.min(n);
    let (lo, hi) = ((x + 1).saturating_sub(window), last.min(n - window) + window);
    let keys: Vec<u64> = (lo..hi).map(|i| at(i).map(|p| hash(p, VERTEX_SALT))).collect::<Option<_>>()?;
    for k in window_cuts(&keys, window).into_iter().map(|k| k + lo) {
        // `window_cuts` also cuts at its own first key, which is no cut of the ring unless it is
        // the smallest of a window or the ring's start.
        if k > lo || lo == 0 {
            mark(k);
        }
    }
    if lo > 0 {
        // The first window's own smallest, which `window_cuts` reports with its forced first cut.
        let first = keys.get(..window).and_then(|w| w.iter().enumerate().min_by_key(|&(i, &k)| (k, i))).map(|(i, _)| i + lo);
        if let Some(f) = first {
            mark(f);
        }
    }
    if n > 2 * CELL_SETTLE {
        let cell = |i: usize| at(i % n).map(|p| (p.x >> CHUNK_CELL_LOG2, p.y >> CHUNK_CELL_LOG2));
        for i in x.max(1)..=last {
            let (before, after) = (cell(i + n - 1)?, cell(i)?);
            let mut settled = before != after;
            for k in 1..CELL_SETTLE {
                settled = settled && cell(i + n - 1 - k)? == before && cell(i + k)? == after;
            }
            if settled {
                mark(i);
            }
        }
    }
    Some((x..=last).filter(|&i| cut.get(i - x).copied().unwrap_or(false)).collect())
}

/// `ring` with its `spans` (which follow it) as chunks under a tree, each shared from `shared`
/// where it can be.
fn store_ring(ring: &Ring, spans: &[OwnerSpan], outer: bool, shared: &mut Shared) -> Arc<RingNode> {
    let points = ring.points();
    let n = points.len();
    // Where each edge's spans start: its first span is at its first vertex, the others strictly
    // along it.
    let mut edge_start = Vec::with_capacity(n + 1);
    let mut at = 0usize;
    for (a, b) in ring.edges() {
        edge_start.push(at);
        at += 1;
        let mut from = a;
        while let Some(s) = spans.get(at).filter(|s| strictly_along(a, b, from, s.from)) {
            from = s.from;
            at += 1;
        }
    }
    edge_start.push(at.min(spans.len()));
    let chunks = runs(&chunk_starts(points), n)
        .into_iter()
        .map(|r| {
            let span_range = edge_start.get(r.start).copied().unwrap_or(0)..edge_start.get(r.end).copied().unwrap_or(spans.len());
            shared.chunk(points.get(r).unwrap_or(&[]), spans.get(span_range).unwrap_or(&[]))
        })
        .collect();
    let chunks = tree(chunks, &mut shared.chunk_nodes);
    shared.ring(chunks, n, spans.len(), outer)
}

/// One ring of an outline, read through its chunks.
#[derive(Clone, Copy, Debug)]
pub struct OutlineRing<'a> {
    ring: &'a RingNode,
}

impl<'a> OutlineRing<'a> {
    /// The number of vertices.
    pub fn len(self) -> usize {
        self.ring.vertices
    }

    pub fn is_empty(self) -> bool {
        self.ring.vertices == 0
    }

    /// The vertices, starting at the canonical first one; the ring closes from the last back to it.
    pub fn points(self) -> impl Iterator<Item = GridPoint> + Clone + 'a {
        self.ring.chunks.items().flat_map(|c| c.points.iter().copied())
    }

    pub fn first(self) -> Option<GridPoint> {
        self.ring.chunks.items().next().and_then(|c| c.points.first()).copied()
    }

    /// The directed edges `(from, to)`, closing edge included.
    pub fn edges(self) -> impl Iterator<Item = (GridPoint, GridPoint)> + Clone + 'a {
        self.points().zip(self.points().skip(1).chain(self.first()))
    }

    /// The owner spans, in ring order.
    pub fn spans(self) -> impl Iterator<Item = &'a OwnerSpan> + Clone + 'a {
        self.ring.chunks.items().flat_map(|c| c.spans.iter())
    }

    pub fn span_count(self) -> usize {
        self.ring.spans
    }

    /// Each edge `(from, to)` with the spans that start on it (its first at `from`), closing edge
    /// included.
    pub fn edge_spans(self) -> impl Iterator<Item = (GridPoint, GridPoint, &'a [OwnerSpan])> + 'a {
        // Each chunk with the vertex after its last: the next chunk's first, or the ring's.
        let nexts = self.ring.chunks.items().skip(1).map(|c| c.points.first().copied()).chain([self.first()]);
        self.ring.chunks.items().zip(nexts).flat_map(move |(chunk, next)| {
            let mut at = 0usize;
            chunk.points.iter().enumerate().filter_map(move |(k, &a)| {
                let b = chunk.points.get(k + 1).copied().or(next)?;
                // The next edge's first span starts at its first vertex; none of this edge's spans
                // can (they lie strictly before it).
                let end = match chunk.points.get(k + 1) {
                    Some(_) => chunk.spans.iter().skip(at + 1).position(|s| s.from == b).map_or(chunk.spans.len(), |p| at + 1 + p),
                    None => chunk.spans.len(),
                };
                let spans = chunk.spans.get(at..end).unwrap_or(&[]);
                at = end;
                Some((a, b, spans))
            })
        })
    }

    /// The chunks, in ring order.
    pub fn chunks(self) -> Items<'a, OutlineChunk> {
        self.ring.chunks.items()
    }

    pub fn bounds(self) -> Option<GridRect> {
        GridRect::bounding(self.points())
    }

    /// The ring as `geom` holds it, a copy. `None` only for a ring no outline holds (every stored
    /// ring was canonical within the widest limits when it was stored).
    pub fn to_ring(self) -> Option<Ring> {
        Ring::new(self.points(), &widest_limits()).ok()
    }
}

/// The polygons of an outline, in order ([`super::Outline::polygons`]).
pub struct Polygons<'a> {
    rings: Items<'a, RingNode>,
    left: usize,
}

impl Clone for Polygons<'_> {
    fn clone(&self) -> Self {
        Polygons { rings: self.rings.clone(), left: self.left }
    }
}

impl<'a> Iterator for Polygons<'a> {
    type Item = OutlinePolygon<'a>;

    fn next(&mut self) -> Option<OutlinePolygon<'a>> {
        let outer = self.rings.next()?;
        let holes = self.rings.clone();
        let mut count = 0;
        loop {
            let mut probe = self.rings.clone();
            match probe.next() {
                Some(r) if !r.outer => {
                    self.rings = probe;
                    count += 1;
                }
                _ => break,
            }
        }
        self.left = self.left.saturating_sub(1);
        Some(OutlinePolygon { outer, holes, count })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl ExactSizeIterator for Polygons<'_> {}

/// One polygon of an outline: its outer ring, then its holes.
pub struct OutlinePolygon<'a> {
    outer: &'a RingNode,
    /// The rings from its first hole on, of which `count` are its holes.
    holes: Items<'a, RingNode>,
    count: usize,
}

impl Clone for OutlinePolygon<'_> {
    fn clone(&self) -> Self {
        OutlinePolygon { outer: self.outer, holes: self.holes.clone(), count: self.count }
    }
}

impl<'a> OutlinePolygon<'a> {
    pub fn outer(&self) -> OutlineRing<'a> {
        self.outer.view()
    }

    pub fn holes(&self) -> impl ExactSizeIterator<Item = OutlineRing<'a>> + Clone + 'a {
        self.holes.clone().take(self.count).map(|r| r.view())
    }

    /// The outer ring, then the holes.
    pub fn rings(&self) -> impl Iterator<Item = OutlineRing<'a>> + Clone + 'a {
        std::iter::once(self.outer()).chain(self.holes())
    }

    /// The polygon as `geom` holds it, a copy (see [`OutlineRing::to_ring`]).
    pub fn to_polygon(&self) -> Option<Polygon> {
        Some(Polygon::new(self.outer().to_ring()?, self.holes().filter_map(OutlineRing::to_ring)))
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::{Limits, ObjectId};

    use super::*;

    /// `n` triangles `(0, 0), (2i, 1), (2i, 2)` (Codex's fan: every ring, so its first chunk,
    /// starts at the same vertex), each edge owned by entry 1.
    fn fan(n: i64) -> (MultiPolygon, Vec<Vec<OwnerSpan>>) {
        let pt = GridPoint::new;
        let limits = Limits::default();
        let region = MultiPolygon::new((1..=n).map(|i| Polygon::new(Ring::new([pt(0, 0), pt(2 * i, 1), pt(2 * i, 2)], &limits).unwrap(), [])));
        let owner = Owner::Entry(ObjectId::from_raw(1).unwrap());
        let spans = region
            .rings()
            .map(|r| r.points().iter().map(|&from| OwnerSpan { from, interval: OwnerInterval { owner, segment: 0, t: [0.0, 1.0] } }).collect())
            .collect();
        (region, spans)
    }

    /// Where a ring's chunks start among some of its positions, read near them only, is where they
    /// start in the whole ring: on rings of every length (shorter than a window, a few windows,
    /// many), wandering across cell lines and staying in cells, for ranges at its start, at its end
    /// and anywhere between.
    #[test]
    fn chunk_starts_near_some_positions_are_those_of_the_whole_ring() {
        let mut z = 3u64;
        let mut next = |m: i64| {
            z = mix(z.wrapping_add(0x9E37_79B9_7F4A_7C15));
            (z % m.max(1) as u64) as i64
        };
        for round in 0..300 {
            let n = [5usize, 7, 100, 255, 256, 257, 600, 3000][round % 8];
            let step = [1i64 << 10, 1 << 16, 1 << 19][round % 3];
            let mut p = GridPoint::new(0, 0);
            let points: Vec<GridPoint> = (0..n)
                .map(|_| {
                    p = GridPoint::new(p.x + next(step) + 1, p.y + next(2 * step) - step);
                    p
                })
                .collect();
            let whole = chunk_starts(&points);
            for _ in 0..8 {
                let x = next(n as i64) as usize;
                let y = x + next((n - x) as i64 + 1) as usize;
                let at = |i: usize| points.get(i).copied();
                let near = chunk_starts_in(&at, n, x, y).unwrap();
                let expected: Vec<usize> = whole.iter().copied().filter(|&c| (x..=y.min(n - 1)).contains(&c)).collect();
                assert_eq!(near, expected, "round {round}: {n} points, positions {x}..={y}");
            }
        }
    }

    /// How many chunks `index` holds, counting each place one is held.
    fn chunks(index: &OutlineIndex) -> usize {
        index.rings().map(|r| r.chunks.len()).sum()
    }

    /// The chunk comparisons `f` makes on this thread, and what it returns.
    fn counted<R>(f: impl FnOnce() -> R) -> (usize, R) {
        let before = COMPARED.with(std::cell::Cell::get);
        let out = f();
        (COMPARED.with(std::cell::Cell::get) - before, out)
    }

    /// Fix round 3 (#145): a build looks a chunk up by its content key, so it compares each chunk
    /// it stores with at most one other (an equal one), however many chunks start at the same
    /// vertex: building the fan, building it again with one more ring from the first (as
    /// `new_sharing` and loading a file do), and renaming its owners compare no more chunks than
    /// they store (keyed by first vertex, each compared with every chunk before it).
    #[test]
    fn a_build_compares_each_chunk_with_at_most_one_other_however_many_share_a_first_vertex() {
        let (region, spans) = fan(2_000);
        let (compared, first) = counted(|| OutlineIndex::build(&region, &spans, None));
        assert!(compared <= chunks(&first), "a new build: {compared} comparisons for {} chunks", chunks(&first));
        let (region, spans) = fan(2_001);
        let (compared, next) = counted(|| OutlineIndex::build(&region, &spans, Some(&first)));
        assert!(compared <= chunks(&next), "a sharing build: {compared} comparisons for {} chunks", chunks(&next));
        let other = Owner::Entry(ObjectId::from_raw(2).unwrap());
        let (compared, renamed) = counted(|| first.with_owners(&|_| other));
        assert!(compared <= chunks(&renamed), "renamed owners: {compared} comparisons for {} chunks", chunks(&renamed));
    }
}
