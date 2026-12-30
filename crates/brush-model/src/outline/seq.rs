//! A shared tree built over pieces of other trees and new items, reading only near where the
//! pieces meet (plan P1b-O4a): what a splice of an outline makes its chunk and ring trees with.
//!
//! **What it gives.** The tree [`super::chunk`]'s cut rules give the whole sequence, node for node
//! (the same keys at every level), without reading the inside of the pieces it keeps. A tree's
//! levels are cut by their keys alone, and a cut at an element depends only on the keys a few
//! places around it: for an element in a stretch, the 6 before it and the 2 after it; for one in
//! a run of equal keys, the run from its start to the element after it. So at each level a kept
//! piece's **interior** (from its first cut at least 7 places from its start to its last cut at
//! least 3 places from its end, neither inside a run that reaches past them) is cut as it was in
//! its own tree, and its parents are kept as they are. Only the elements between interiors, with
//! 7 keys of context before and 3 after, are cut again ([`level_cuts`] over that window) and get
//! new parents (shared from the old ones where they hold exactly the same children). A piece's end
//! that is its own tree's end and the sequence's end needs no margin. The next level is again
//! pieces of the old trees (the interiors' parents) and new nodes, until a level is read whole.
//!
//! **Work.** Per level, a constant number of elements around each place where pieces meet (more
//! inside a long run of equal keys, which only repeated content has), and a step of a cursor per
//! element: `O(seams · height)` for the whole tree, never the length of a piece.
//!
//! **Checked, not assumed.** The window's cuts must fall at both ends of what it recuts (where the
//! interiors around it start and end); if they did not, the tree is built whole from its items
//! instead, and [`TreeWork::fell_back`] says so (tests require that it never does).
//!
//! **Memory** ([`Room`], #402): under a cap, every element read into a level's buffers, every
//! cursor and every whole build is charged before it is allocated, by what it may hold at most:
//! the element, its key and cut, a new node over it with its map entry, and the old nodes on its
//! path remembered. A charge past the cap refuses the build before it allocates.

use std::cell::Cell;
use std::sync::Arc;

use fantasymapcraft_geom::GeomError;

use super::chunk::{ARC_HEADER, Children, Item, MAX_DEPTH, Nodes, Tree, build_up, level_cuts, node, tree};
use crate::BrushModelError;

/// What a build may still allocate, and what it was charged (see the [module](self) docs). A
/// charge is never handed back: a buffer freed and a node kept are counted alike, so what is
/// charged is at least what is held at any time.
pub(crate) struct Room {
    cap: u64,
    used: Cell<u64>,
}

/// The bytes one entry of a [`Nodes`] map may take: its key and list in a B-tree node at a third
/// full, and the list's first buffer (four `Arc`s).
pub(crate) const MAP_ENTRY: u64 = 3 * (size_of::<u64>() + size_of::<Vec<usize>>()) as u64 + 4 * size_of::<usize>() as u64;
/// One step of a cursor's path.
const PATH_STEP: u64 = 2 * size_of::<usize>() as u64;
/// The cursors a range of a level holds at once (its ends, the interior's, and their copies).
const CURSORS: u64 = 8;
/// What a level of a whole build holds per element: its key, cut, run and slot in the level, and
/// its slot in its parent's children.
const LEVEL_ELEMENT: u64 = 6 * size_of::<usize>() as u64;

impl Room {
    /// Room for `cap` bytes; `u64::MAX` charges nothing.
    pub(crate) fn new(cap: u64) -> Room {
        Room { cap, used: Cell::new(0) }
    }

    /// Whether nothing is charged.
    pub(crate) fn unlimited(&self) -> bool {
        self.cap == u64::MAX
    }

    /// `bytes` more, or `geom`'s `TooMuchMemory` with all charged so far and them, against the cap.
    pub(crate) fn charge(&self, bytes: u64) -> Result<(), BrushModelError> {
        if self.unlimited() {
            return Ok(());
        }
        let needed = self.used.get().saturating_add(bytes);
        if needed > self.cap {
            return Err(GeomError::TooMuchMemory { needed, cap: self.cap }.into());
        }
        self.used.set(needed);
        Ok(())
    }

    pub(super) fn used(&self) -> u64 {
        self.used.get()
    }

    /// A new node of a `T` tree: the node, its `Arc` and its map entry (its children are charged
    /// with them).
    pub(crate) fn node_bytes<T: Item>() -> u64 {
        size_of::<Tree<T>>() as u64 + ARC_HEADER + MAP_ENTRY
    }

    /// `count` elements put in a level's buffer, each read through a path of `depth` nodes (0 for
    /// new ones): the element (twice, as a buffer grows), its key, cut and start, its slot among a
    /// new node's children, at most one new node over it, and the nodes on its path remembered.
    fn elements<T: Item>(&self, count: usize, depth: usize) -> Result<(), BrushModelError> {
        let each = 2 * size_of::<Elem<T>>() as u64 + 3 * size_of::<usize>() as u64 + size_of::<Arc<T>>() as u64 + Self::node_bytes::<T>();
        let path = (depth as u64).saturating_mul(MAP_ENTRY + PATH_STEP);
        self.charge((count as u64).saturating_mul(each.saturating_add(path)))
    }

    /// The cursors of one range whose paths are `depth` long.
    fn cursors(&self, depth: usize) -> Result<(), BrushModelError> {
        self.charge(CURSORS.saturating_mul(size_of::<Vec<usize>>() as u64 + (depth as u64).saturating_mul(PATH_STEP)))
    }

    /// Rebuild a canonical stored tree: its topology is unchanged by replacing equal chunks.
    /// Charge the actual node count, and all level elements (items plus non-root nodes),
    /// including growing buffers, keys, cuts, runs and child slots.
    pub(super) fn stored<T: Item>(&self, count: usize, nodes: u64) -> Result<(), BrushModelError> {
        let elements = (count as u64).saturating_add(nodes.saturating_sub(1));
        self.charge(elements.saturating_mul(2 * size_of::<Elem<T>>() as u64 + LEVEL_ELEMENT).saturating_add(nodes.saturating_mul(Self::node_bytes::<T>())))
    }

    /// A whole tree over `count` elements ([`tree`], [`build_up`]): the elements gathered (twice, as
    /// a buffer grows), each level's keys, cuts and runs (the levels above hold at most twice as
    /// many as the first), and at most `2 · count` nodes and [`MAX_DEPTH`] more.
    pub(super) fn whole<T: Item>(&self, count: usize) -> Result<(), BrushModelError> {
        let count = count as u64;
        let elements = count.saturating_mul(2 * size_of::<Elem<T>>() as u64 + 3 * LEVEL_ELEMENT);
        let nodes = count.saturating_mul(2).saturating_add(MAX_DEPTH as u64).saturating_mul(Self::node_bytes::<T>());
        self.charge(elements.saturating_add(nodes))
    }
}

/// A piece of the sequence a tree is built over.
pub(crate) enum Seg<'a, T: Item> {
    /// Items `from..to` of `tree`, in order.
    Range { tree: &'a Arc<Tree<T>>, from: usize, to: usize },
    /// New items.
    Fresh(Vec<Arc<T>>),
}

/// What building a tree read and made: the deterministic measure of its work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeWork {
    /// Elements (items and nodes) read: each step of a cursor, the levels it climbs and descends
    /// included, and the elements walks start on. New elements a level makes are not reads.
    pub read: u64,
    /// Nodes made (or found among the old ones near the seams).
    pub made: u64,
    /// Builds that read their whole sequence because a window's cuts did not fall where they must.
    pub fell_back: u64,
}

impl TreeWork {
    pub fn add(&mut self, other: TreeWork) {
        self.read = self.read.saturating_add(other.read);
        self.made = self.made.saturating_add(other.made);
        self.fell_back = self.fell_back.saturating_add(other.fell_back);
    }
}

/// An element of one level: an item (level 0) or a node.
enum Elem<T: Item> {
    Item(Arc<T>),
    Node(Arc<Tree<T>>),
}

impl<T: Item> Clone for Elem<T> {
    fn clone(&self) -> Self {
        match self {
            Elem::Item(i) => Elem::Item(Arc::clone(i)),
            Elem::Node(n) => Elem::Node(Arc::clone(n)),
        }
    }
}

impl<T: Item> Elem<T> {
    fn key(&self) -> u64 {
        match self {
            Elem::Item(i) => i.key(),
            Elem::Node(n) => n.key,
        }
    }

    fn len(&self) -> usize {
        match self {
            Elem::Item(_) => 1,
            Elem::Node(n) => n.len,
        }
    }
}

/// An element of a tree at one height, by the path from the root to the node above it (each node
/// with the index of the child taken).
struct Cursor<'a, T: Item> {
    path: Vec<(&'a Arc<Tree<T>>, usize)>,
}

impl<T: Item> Clone for Cursor<'_, T> {
    fn clone(&self) -> Self {
        Cursor { path: self.path.clone() }
    }
}

/// How many children a node has.
fn width<T: Item>(n: &Tree<T>) -> usize {
    match &n.children {
        Children::Items(v) => v.len(),
        Children::Nodes(v) => v.len(),
    }
}

impl<'a, T: Item> Cursor<'a, T> {
    /// The item at `index` of `root` (which has more than `index` items).
    fn at_item(root: &'a Arc<Tree<T>>, mut index: usize, work: &mut TreeWork) -> Option<Self> {
        let mut path = Vec::new();
        let mut at = root;
        loop {
            work.read += 1;
            match &at.children {
                Children::Items(v) => {
                    if index >= v.len() {
                        return None;
                    }
                    path.push((at, index));
                    return Some(Cursor { path });
                }
                Children::Nodes(v) => {
                    let mut i = 0;
                    loop {
                        let child = v.get(i)?;
                        if index < child.len {
                            break;
                        }
                        index -= child.len;
                        i += 1;
                    }
                    path.push((at, i));
                    at = v.get(i)?;
                }
            }
        }
    }

    fn elem(&self) -> Option<Elem<T>> {
        let &(n, i) = self.path.last()?;
        match &n.children {
            Children::Items(v) => v.get(i).map(|x| Elem::Item(Arc::clone(x))),
            Children::Nodes(v) => v.get(i).map(|x| Elem::Node(Arc::clone(x))),
        }
    }

    fn key(&self) -> u64 {
        self.elem().map_or(0, |e| e.key())
    }

    /// Whether the element is its parent's first child: a cut of its level.
    fn first_child(&self) -> bool {
        self.path.last().is_none_or(|&(_, i)| i == 0)
    }

    /// The child `i` of the node `n`, which has node children.
    fn child(n: &'a Arc<Tree<T>>, i: usize) -> Option<&'a Arc<Tree<T>>> {
        match &n.children {
            Children::Nodes(v) => v.get(i),
            Children::Items(_) => None,
        }
    }

    /// To the next element at this height; `false` (and unmoved) at the tree's last.
    fn next(&mut self, work: &mut TreeWork) -> bool {
        let Some(d) = (0..self.path.len()).rev().find(|&d| self.path.get(d).is_some_and(|&(n, i)| i + 1 < width(n))) else { return false };
        if let Some(step) = self.path.get_mut(d) {
            step.1 += 1;
        }
        for k in d + 1..self.path.len() {
            let Some(child) = self.path.get(k - 1).and_then(|&(n, i)| Self::child(n, i)) else { return false };
            if let Some(step) = self.path.get_mut(k) {
                *step = (child, 0);
            }
            work.read += 1;
        }
        work.read += 1;
        true
    }

    /// To the element before at this height; `false` (and unmoved) at the tree's first.
    fn prev(&mut self, work: &mut TreeWork) -> bool {
        let Some(d) = (0..self.path.len()).rev().find(|&d| self.path.get(d).is_some_and(|&(_, i)| i > 0)) else { return false };
        if let Some(step) = self.path.get_mut(d) {
            step.1 -= 1;
        }
        for k in d + 1..self.path.len() {
            let Some(child) = self.path.get(k - 1).and_then(|&(n, i)| Self::child(n, i)) else { return false };
            if let Some(step) = self.path.get_mut(k) {
                *step = (child, width(child).saturating_sub(1));
            }
            work.read += 1;
        }
        work.read += 1;
        true
    }

    /// Whether both are the same element of one tree.
    fn same(&self, other: &Self) -> bool {
        self.path.len() == other.path.len() && self.path.iter().zip(&other.path).all(|(a, b)| Arc::ptr_eq(a.0, b.0) && a.1 == b.1)
    }

    /// The cursor at the element's parent, one height up.
    fn parent(&self) -> Self {
        Cursor { path: self.path.get(..self.path.len().saturating_sub(1)).unwrap_or(&[]).to_vec() }
    }
}

/// A piece of one level: elements of an old tree from `first` to `last`, or new elements.
enum LSeg<'a, T: Item> {
    Range { first: Cursor<'a, T>, last: Cursor<'a, T> },
    Fresh(Vec<Elem<T>>),
}

/// One level as interiors (old elements cut as they were, from `first` to `last`) and buffers
/// (elements to cut again) between them.
enum Part<'a, T: Item> {
    Interior { first: Cursor<'a, T>, last: Cursor<'a, T> },
    Buffer(Vec<Elem<T>>),
}

/// The fewest elements an interior with buffers on both sides has, so that their contexts lie in
/// it.
const MIN_INTERIOR: usize = 10;
/// The context a window reads before what it cuts again, and after: a cut at `i` reads the keys
/// from `i − 6` to `i + 2` (and whether `i − 6` continues a run, which the window's own start
/// may get wrong, so one more before), and the window's last cut checked is where it ends.
const BEFORE: usize = 7;
const AFTER: usize = 3;

/// Where a kept range's interior starts: from `first`, the first element at least 7 places on
/// that is its parent's first child and not in a run of equal keys that began before one place
/// on; the elements before it are added to `head`. `None` (all of the range added to `head`) when
/// there is none up to `last`.
fn interior_start<'a, T: Item>(
    first: &Cursor<'a, T>,
    last: &Cursor<'a, T>,
    head: &mut Vec<Elem<T>>,
    nodes: &mut Nodes<T>,
    work: &mut TreeWork,
    room: &Room,
) -> Result<Option<Cursor<'a, T>>, BrushModelError> {
    let mut c = first.clone();
    let (mut rel, mut run_start, mut key) = (0usize, 0usize, c.key());
    loop {
        if rel >= 7 && run_start >= 1 && c.first_child() {
            return Ok(Some(c));
        }
        room.elements::<T>(1, c.path.len())?;
        remember(&c, nodes);
        head.extend(c.elem());
        if c.same(last) || !c.next(work) {
            return Ok(None);
        }
        rel += 1;
        let k = c.key();
        if k != key {
            run_start = rel;
            key = k;
        }
    }
}

/// Where a kept range's interior ends: from `last` back, the first element at least 3 places
/// before its end that is its parent's first child and has a key other than the one before it,
/// strictly after `start`; it and the elements after it are added to `tail` (in reverse order).
/// `None` when there is none.
fn interior_end<'a, T: Item>(
    start: &Cursor<'a, T>,
    last: &Cursor<'a, T>,
    tail: &mut Vec<Elem<T>>,
    nodes: &mut Nodes<T>,
    work: &mut TreeWork,
    room: &Room,
) -> Result<Option<Cursor<'a, T>>, BrushModelError> {
    let mut c = last.clone();
    let mut back = 1usize;
    loop {
        if c.same(start) {
            return Ok(None);
        }
        room.elements::<T>(1, c.path.len())?;
        remember(&c, nodes);
        tail.extend(c.elem());
        let mut before = c.clone();
        if !before.prev(work) {
            return Ok(None);
        }
        if back >= 3 && c.first_child() && before.key() != c.key() {
            return Ok(Some(c));
        }
        c = before;
        back += 1;
    }
}

/// The elements from `first` to `last` of one tree, appended to `out`.
fn read_range<T: Item>(
    first: &Cursor<'_, T>,
    last: &Cursor<'_, T>,
    out: &mut Vec<Elem<T>>,
    nodes: &mut Nodes<T>,
    work: &mut TreeWork,
    room: &Room,
) -> Result<(), BrushModelError> {
    let mut c = first.clone();
    loop {
        room.elements::<T>(1, c.path.len())?;
        remember(&c, nodes);
        out.extend(c.elem());
        if c.same(last) || !c.next(work) {
            return Ok(());
        }
    }
}

/// Whether an interior from `first` to `last` has at least [`MIN_INTERIOR`] elements.
fn long_enough<T: Item>(first: &Cursor<'_, T>, last: &Cursor<'_, T>, work: &mut TreeWork) -> bool {
    let mut c = first.clone();
    for _ in 1..MIN_INTERIOR {
        if c.same(last) || !c.next(work) {
            return false;
        }
    }
    true
}

/// A node over `elems`, which are all of one height.
fn node_over<T: Item>(elems: &[Elem<T>], nodes: &mut Nodes<T>) -> Arc<Tree<T>> {
    let keys: Vec<u64> = elems.iter().map(Elem::key).collect();
    let len = elems.iter().map(Elem::len).sum();
    let children = if elems.iter().all(|e| matches!(e, Elem::Item(_))) {
        Children::Items(elems.iter().filter_map(|e| if let Elem::Item(i) = e { Some(Arc::clone(i)) } else { None }).collect())
    } else {
        Children::Nodes(elems.iter().filter_map(|e| if let Elem::Node(n) = e { Some(Arc::clone(n)) } else { None }).collect())
    };
    node(children, &keys, len, nodes)
}

/// Remembers the old nodes above a read element, so that a node made with exactly the children of
/// one of them is that node: its path from the bottom up, until a node remembered before (whose
/// own path was remembered with it).
fn remember<T: Item>(c: &Cursor<'_, T>, nodes: &mut Nodes<T>) {
    for &(n, _) in c.path.iter().rev() {
        let list = nodes.entry(n.key).or_default();
        if list.iter().any(|m| Arc::ptr_eq(m, n)) {
            return;
        }
        list.push(Arc::clone(n));
    }
}

/// Remembers every node of `tree` over any of its items `from..to` (the paths down to them), so
/// that a build over those items again finds them: one descent per end, and the nodes between.
pub(crate) fn remember_range<T: Item>(tree: &Arc<Tree<T>>, from: usize, to: usize, nodes: &mut Nodes<T>, work: &mut TreeWork) {
    if from >= to || to == 0 || from >= tree.len {
        return;
    }
    work.read += 1;
    let list = nodes.entry(tree.key).or_default();
    if !list.iter().any(|m| Arc::ptr_eq(m, tree)) {
        list.push(Arc::clone(tree));
    }
    if let Children::Nodes(v) = &tree.children {
        let mut at = 0;
        for n in v {
            let end = at + n.len;
            if at < to && from < end {
                remember_range(n, from.saturating_sub(at), (to - at).min(n.len), nodes, work);
            }
            at = end;
        }
    }
}

/// One level: its parts, or `None` when a window's cuts do not fall where they must; then the
/// level above as pieces, or the finished tree when this level was read whole.
enum Step<'a, T: Item> {
    Up(Vec<LSeg<'a, T>>),
    Done(Arc<Tree<T>>),
}

fn level<'a, T: Item>(
    segs: Vec<LSeg<'a, T>>,
    height: usize,
    nodes: &mut Nodes<T>,
    work: &mut TreeWork,
    room: &Room,
) -> Result<Option<Step<'a, T>>, BrushModelError> {
    let count = segs.len();
    let mut parts: Vec<Part<'a, T>> = Vec::new();
    let mut buffer: Vec<Elem<T>> = Vec::new();
    for (k, seg) in segs.into_iter().enumerate() {
        match seg {
            LSeg::Fresh(v) => {
                room.elements::<T>(v.len(), 0)?;
                buffer.extend(v);
            }
            LSeg::Range { first, last } => {
                room.cursors(first.path.len())?;
                // The elements the walks start on (the rest are counted as cursor steps).
                work.read += 2;
                let aligned_start = k == 0 && !first.clone().prev(&mut TreeWork::default());
                let aligned_end = k + 1 == count && !last.clone().next(&mut TreeWork::default());
                let mut head = Vec::new();
                let start = if aligned_start { Some(first.clone()) } else { interior_start(&first, &last, &mut head, nodes, work, room)? };
                let Some(start) = start else {
                    buffer.extend(head);
                    continue;
                };
                let mut tail = Vec::new();
                let end = if aligned_end { Some(None) } else { interior_end(&start, &last, &mut tail, nodes, work, room)?.map(Some) };
                let interior = match end {
                    // To the range's end.
                    Some(None) => Some(last.clone()),
                    // To the element before the interior's end.
                    Some(Some(end)) => {
                        let mut before = end.clone();
                        before.prev(work).then_some(before)
                    }
                    None => None,
                };
                let keep = interior.filter(|i| aligned_start || aligned_end || long_enough(&start, i, work));
                match keep {
                    Some(interior_last) => {
                        buffer.extend(head);
                        if !buffer.is_empty() || !parts.is_empty() {
                            parts.push(Part::Buffer(std::mem::take(&mut buffer)));
                        }
                        parts.push(Part::Interior { first: start, last: interior_last });
                        tail.reverse();
                        buffer = tail;
                    }
                    None => {
                        buffer.extend(head);
                        read_range(&start, &last, &mut buffer, nodes, work, room)?;
                    }
                }
            }
        }
    }
    if !buffer.is_empty() {
        parts.push(Part::Buffer(buffer));
    }

    // A level read whole: built up from here.
    if !parts.iter().any(|p| matches!(p, Part::Interior { .. })) {
        room.whole::<T>(parts.iter().map(|p| if let Part::Buffer(b) = p { b.len() } else { 0 }).sum())?;
        let all: Vec<Elem<T>> = parts.into_iter().flat_map(|p| if let Part::Buffer(b) = p { b } else { Vec::new() }).collect();
        return Ok(Some(Step::Done(finish(all, height, nodes, work))));
    }

    // The buffers cut again, each with its context; the interiors' parents kept.
    let mut up: Vec<LSeg<'a, T>> = Vec::new();
    let n = parts.len();
    for k in 0..n {
        match parts.get(k) {
            Some(Part::Interior { first, last }) => up.push(LSeg::Range { first: first.parent(), last: last.parent() }),
            Some(Part::Buffer(buf)) => {
                // The contexts read on both sides.
                room.elements::<T>(BEFORE + AFTER, 0)?;
                let mut before: Vec<Elem<T>> = Vec::new();
                if let Some(Part::Interior { first, last }) = k.checked_sub(1).and_then(|j| parts.get(j)) {
                    let mut c = last.clone();
                    before.extend(c.elem());
                    while before.len() < BEFORE && !c.same(first) && c.prev(work) {
                        before.extend(c.elem());
                    }
                    before.reverse();
                }
                let mut after: Vec<Elem<T>> = Vec::new();
                if let Some(Part::Interior { first, last }) = parts.get(k + 1) {
                    let mut c = first.clone();
                    after.extend(c.elem());
                    while after.len() < AFTER && !c.same(last) && c.next(work) {
                        after.extend(c.elem());
                    }
                }
                // The elements the contexts start on (the rest are counted as cursor steps).
                work.read += 2;
                let keys: Vec<u64> = before.iter().chain(buf).chain(&after).map(Elem::key).collect();
                let cuts = level_cuts(&keys);
                let (lo, hi) = (before.len(), before.len() + buf.len());
                // The window's cuts must fall where the interiors around it end and start.
                if (k > 0 && cuts.binary_search(&lo).is_err()) || (k + 1 < n && cuts.binary_search(&hi).is_err()) {
                    return Ok(None);
                }
                let mut starts: Vec<usize> = cuts.into_iter().filter(|&c| (lo..hi).contains(&c)).collect();
                if starts.first() != Some(&lo) {
                    starts.insert(0, lo);
                }
                let mut made = Vec::with_capacity(starts.len());
                for (i, &s) in starts.iter().enumerate() {
                    let e = starts.get(i + 1).copied().unwrap_or(hi);
                    made.push(Elem::Node(node_over(buf.get(s - lo..e - lo).unwrap_or(&[]), nodes)));
                }
                work.made += made.len() as u64;
                up.push(LSeg::Fresh(made));
            }
            None => {}
        }
    }
    Ok(Some(Step::Up(up)))
}

/// The tree whose level `height` is `all`, in order.
fn finish<T: Item>(all: Vec<Elem<T>>, height: usize, nodes: &mut Nodes<T>, work: &mut TreeWork) -> Arc<Tree<T>> {
    if height == 0 {
        let items: Vec<Arc<T>> = all.into_iter().filter_map(|e| if let Elem::Item(i) = e { Some(i) } else { None }).collect();
        work.made += items.len().div_ceil(2) as u64;
        return tree(items, nodes);
    }
    let level: Vec<Arc<Tree<T>>> = all.into_iter().filter_map(|e| if let Elem::Node(n) = e { Some(n) } else { None }).collect();
    work.made += level.len().div_ceil(2) as u64;
    build_up(level, nodes)
}

/// The tree over the concatenation of `segs` ([`tree`]'s, node for node; see the
/// [module](self) docs), its new nodes shared from `nodes` where they hold exactly the same
/// children, and what it read and made; refused for memory before it allocates past `room`.
pub(crate) fn build<T: Item>(segs: Vec<Seg<'_, T>>, nodes: &mut Nodes<T>, room: &Room) -> Result<(Arc<Tree<T>>, TreeWork), BrushModelError> {
    // The pieces of the first level (a range's two cursors, a new item's element) and the lists
    // that join them.
    for seg in &segs {
        match seg {
            Seg::Range { tree, .. } => room.cursors(tree.height())?,
            Seg::Fresh(v) => room.charge((v.len() as u64).saturating_mul(2 * size_of::<Elem<T>>() as u64))?,
        }
    }
    room.charge((segs.len() as u64).saturating_mul(size_of::<LSeg<'_, T>>() as u64 + 4 * size_of::<usize>() as u64))?;
    let mut work = TreeWork::default();
    // Empty pieces go, neighbouring new items join, and so do neighbouring ranges that continue
    // each other in one tree.
    let mut level0: Vec<LSeg<'_, T>> = Vec::new();
    let mut whole: Option<&Arc<Tree<T>>> = None;
    let mut joined: Vec<(&Arc<Tree<T>>, usize, usize)> = Vec::new();
    let mut order: Vec<Option<usize>> = Vec::new();
    for seg in &segs {
        match seg {
            Seg::Range { tree, from, to } if from < to && *to <= tree.len => match (order.last(), joined.last_mut()) {
                (Some(Some(_)), Some(last)) if Arc::ptr_eq(last.0, tree) && last.2 == *from => last.2 = *to,
                _ => {
                    joined.push((tree, *from, *to));
                    order.push(Some(joined.len() - 1));
                }
            },
            Seg::Range { .. } => {}
            Seg::Fresh(v) if v.is_empty() => {}
            Seg::Fresh(_) => order.push(None),
        }
    }
    let mut fresh = segs.iter().filter_map(|s| match s {
        Seg::Fresh(v) if !v.is_empty() => Some(v),
        _ => None,
    });
    for slot in &order {
        match slot {
            Some(k) => {
                let Some(&(tree, from, to)) = joined.get(*k) else { continue };
                whole = (from == 0 && to == tree.len).then_some(tree);
                let (Some(first), Some(last)) = (Cursor::at_item(tree, from, &mut work), Cursor::at_item(tree, to - 1, &mut work)) else { continue };
                level0.push(LSeg::Range { first, last });
            }
            None => {
                let Some(v) = fresh.next() else { continue };
                match level0.last_mut() {
                    Some(LSeg::Fresh(f)) => f.extend(v.iter().map(|i| Elem::Item(Arc::clone(i)))),
                    _ => level0.push(LSeg::Fresh(v.iter().map(|i| Elem::Item(Arc::clone(i))).collect())),
                }
            }
        }
    }
    if level0.is_empty() {
        return Ok((Arc::new(Tree::empty()), work));
    }
    // One whole tree: itself.
    if level0.len() == 1
        && let Some(t) = whole
    {
        return Ok((Arc::clone(t), work));
    }
    let mut segs_at = level0;
    let mut height = 0;
    loop {
        match level(segs_at, height, nodes, &mut work, room)? {
            Some(Step::Done(t)) => return Ok((t, work)),
            Some(Step::Up(up)) => {
                segs_at = up;
                height += 1;
            }
            None => break,
        }
    }
    // A window's cuts did not fall where they must: the tree built whole.
    work.fell_back += 1;
    let count = segs
        .iter()
        .map(|s| match s {
            Seg::Range { from, to, .. } => to.saturating_sub(*from),
            Seg::Fresh(v) => v.len(),
        })
        .fold(0usize, usize::saturating_add);
    room.whole::<T>(count)?;
    let mut items: Vec<Arc<T>> = Vec::new();
    for seg in segs {
        match seg {
            Seg::Range { tree, from, to } => items.extend(tree.items().skip(from).take(to.saturating_sub(from)).cloned()),
            Seg::Fresh(v) => items.extend(v),
        }
    }
    work.read += items.len() as u64;
    Ok((tree(items, nodes), work))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An item that is its key.
    #[derive(Debug)]
    struct K(u64);

    impl Item for K {
        type Sum = ();

        fn key(&self) -> u64 {
            self.0
        }

        fn sum(&self) {}

        fn join(_: (), _: ()) {}
    }

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)) % n.max(1)
        }
    }

    /// Keys from an alphabet of `letters` (a small one makes runs of equal keys), each a fresh
    /// item unless it repeats the one before (equal content is one allocation, as in an outline).
    fn items(rng: &mut Rng, n: usize, letters: u64) -> Vec<Arc<K>> {
        let mut out: Vec<Arc<K>> = Vec::with_capacity(n);
        for _ in 0..n {
            let key = rng.below(letters).wrapping_mul(0x2545_F491_4F6C_DD1D) | 1;
            match out.last() {
                Some(last) if last.0 == key => out.push(Arc::clone(last)),
                _ => out.push(Arc::new(K(key))),
            }
        }
        out
    }

    /// Pieces to build a tree over, and all their items in order.
    type Case<'a> = (Vec<Seg<'a, K>>, Vec<Arc<K>>);

    /// Whether two trees are the same node for node: the same keys at every node, the same
    /// children (by key) below each.
    fn same_shape(a: &Tree<K>, b: &Tree<K>) -> bool {
        a.key == b.key
            && a.len == b.len
            && match (&a.children, &b.children) {
                (Children::Items(x), Children::Items(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.0 == q.0),
                (Children::Nodes(x), Children::Nodes(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_shape(p, q)),
                _ => false,
            }
    }

    /// Built from pieces of old trees and new items, the tree is the one built from all its items
    /// at once, node for node, and no build reads its sequence whole; the pieces: a range replaced
    /// (an edit), ranges taken away, two trees joined, a tree turned to start elsewhere, a few new
    /// items between pieces of several trees; on keys of every kind (all different, a few letters
    /// with runs, one letter), at lengths from 1 to thousands.
    #[test]
    fn a_tree_built_from_pieces_is_the_one_built_whole() {
        let mut rng = Rng(5);
        let mut cases = 0;
        for round in 0..400u64 {
            let letters = [u64::MAX, 3, 2, 1, 50][(round % 5) as usize];
            let (na, nb) = (1 + rng.below(if round % 3 == 0 { 3000 } else { 300 }) as usize, 1 + rng.below(400) as usize);
            let (xa, xb) = (items(&mut rng, na, letters), items(&mut rng, nb, letters));
            let (mut nodes_a, mut nodes_b) = (Nodes::new(), Nodes::new());
            let (ta, tb) = (tree(xa.clone(), &mut nodes_a), tree(xb.clone(), &mut nodes_b));
            let m = rng.below(12) as usize;
            let fresh = items(&mut rng, m, letters);
            let (i, j) = {
                let (p, q) = (rng.below(na as u64 + 1) as usize, rng.below(na as u64 + 1) as usize);
                (p.min(q), p.max(q))
            };
            let k = rng.below(nb as u64 + 1) as usize;
            let segs: Vec<Case<'_>> = vec![
                (
                    vec![Seg::Range { tree: &ta, from: 0, to: i }, Seg::Fresh(fresh.clone()), Seg::Range { tree: &ta, from: j, to: na }],
                    [&xa[..i], &fresh, &xa[j..]].concat(),
                ),
                (vec![Seg::Range { tree: &ta, from: i, to: j }], xa[i..j].to_vec()),
                (vec![Seg::Range { tree: &ta, from: 0, to: na }, Seg::Range { tree: &tb, from: 0, to: nb }], [&xa[..], &xb[..]].concat()),
                (vec![Seg::Range { tree: &ta, from: i, to: na }, Seg::Range { tree: &ta, from: 0, to: i }], [&xa[i..], &xa[..i]].concat()),
                (
                    vec![
                        Seg::Range { tree: &tb, from: k, to: nb },
                        Seg::Fresh(fresh.clone()),
                        Seg::Range { tree: &ta, from: i, to: j },
                        Seg::Range { tree: &tb, from: 0, to: k },
                    ],
                    [&xb[k..], &fresh, &xa[i..j], &xb[..k]].concat(),
                ),
            ];
            for (n, (segs, all)) in segs.into_iter().enumerate() {
                let mut nodes = Nodes::new();
                let (built, work) = build(segs, &mut nodes, &Room::new(u64::MAX)).unwrap();
                let whole = tree(all, &mut Nodes::new());
                assert!(same_shape(&built, &whole), "round {round}, case {n}: the trees differ");
                assert_eq!(work.fell_back, 0, "round {round}, case {n}: read whole");
                cases += 1;
            }
        }
        assert_eq!(cases, 2000);
    }

    /// An edit of a few items reads and makes a number of elements that does not grow with the
    /// length of the tree, beyond a few per level of its height.
    #[test]
    fn an_edit_reads_what_lies_near_it() {
        let mut rng = Rng(9);
        let mut reads = Vec::new();
        for n in [1_000usize, 10_000, 100_000] {
            let all = items(&mut rng, n, u64::MAX);
            let t = tree(all.clone(), &mut Nodes::new());
            let fresh = items(&mut rng, 3, u64::MAX);
            let at = n / 2;
            let (_, work) = build(
                vec![Seg::Range { tree: &t, from: 0, to: at }, Seg::Fresh(fresh), Seg::Range { tree: &t, from: at + 2, to: n }],
                &mut Nodes::new(),
                &Room::new(u64::MAX),
            )
            .unwrap();
            reads.push((work.read + work.made, t.height()));
        }
        for &(work, height) in &reads {
            assert!(work <= 120 * height as u64, "{reads:?}");
        }
    }
}
