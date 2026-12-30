//! Fixed-depth binary tries over the index's integer positions (grid lines, rows and columns of
//! cells, cells along a line): the part of the cell index ([`super`]) that finds things by where
//! they are, so that the steps of a lookup do not depend on how much the index holds.
//!
//! A position `p` of cells of `2^log2` quanta lies within `±((2^30 >> log2) + 1)` (the kernel's
//! range, [`crate::KERNEL_MAX`]); it is stored as the key `p + 2^(bits − 1)` of [`bits_for`] bits,
//! and a trie of those keys is `bits` deep. Every walk from the root is charged the levels it can
//! take, whether or not the nodes below exist, so a lookup's charge depends on the trie's depth
//! (fixed by the cell size) and on what it finds, never on what lies elsewhere.

use super::bytes;
use super::grow::Grow;
use crate::sums::Sums;

const NONE: u32 = u32::MAX;

/// The bits of a key for positions of cells of `2^log2` quanta, the sign included: at most 32.
pub(super) fn bits_for(log2: u32) -> u32 {
    let most: u64 = ((1u64 << 30) >> log2.min(40)) + 1;
    64 - most.leading_zeros() + 1
}

/// The key of position `p`, or `None` past the range: nothing is stored there.
pub(super) fn key(p: i128, bits: u32) -> Option<u64> {
    let k = p + (1i128 << (bits - 1));
    (0..1i128 << bits).contains(&k).then(|| u64::try_from(k).unwrap_or(0))
}

/// The child of a node at height `h + 1` towards `key`.
fn side(key: u64, h: u32) -> usize {
    usize::from((key >> h) & 1 == 1)
}

// --- Blocks of grid lines -----------------------------------------------------------------------

#[derive(Clone, Debug)]
struct LineNode {
    child: [u32; 2],
    /// The block whose lines this node's are, if there is one.
    block: u32,
    /// Blocks in this node's subtree, itself included.
    live: u32,
}

/// The blocks of one axis by their lines: a node at height `j` is the block of the `2^j` lines
/// with keys from `i · 2^j` (a segment tree over the lines, built only where blocks are).
#[derive(Clone, Debug)]
pub(super) struct Lines {
    bits: u32,
    nodes: Vec<LineNode>,
    free: Vec<u32>,
}

impl Lines {
    /// An empty set, its root made within `grow`.
    pub(super) fn new(bits: u32, grow: &mut Grow) -> Option<Self> {
        grow.fresh::<LineNode>(1).ok()?;
        Some(Self { bits, nodes: vec![LineNode { child: [NONE; 2], block: NONE, live: 0 }], free: Vec::new() })
    }

    fn node(&self, at: u32) -> Option<&LineNode> {
        self.nodes.get(at as usize)
    }

    fn node_mut(&mut self, at: u32) -> Option<&mut LineNode> {
        self.nodes.get_mut(at as usize)
    }

    /// The nodes from the root to the node of height `j` whose lines start at `start`, made where
    /// missing within `make` when it is given. `bits − j` steps.
    fn path(&mut self, j: u32, start: u64, mut make: Option<&mut Grow>) -> Option<Vec<u32>> {
        let mut path = vec![0u32];
        for h in (j..self.bits).rev() {
            let at = *path.last()?;
            let next = self.node(at)?.child[side(start, h)];
            let next = if next != NONE {
                next
            } else {
                let grow = make.as_deref_mut()?;
                let fresh = LineNode { child: [NONE; 2], block: NONE, live: 0 };
                let made = match self.free.pop() {
                    Some(slot) => {
                        *self.node_mut(slot)? = fresh;
                        slot
                    }
                    None => {
                        grow.push(&mut self.nodes, fresh).ok()?;
                        u32::try_from(self.nodes.len() - 1).ok()?
                    }
                };
                self.node_mut(at)?.child[side(start, h)] = made;
                made
            };
            path.push(next);
        }
        Some(path)
    }

    /// The block of size `j` whose lines start at `start`, if there is one; the steps taken.
    pub(super) fn block(&mut self, j: u32, start: u64) -> (Option<u32>, u64) {
        let steps = u64::from(self.bits - j);
        let found = self.path(j, start, None).and_then(|p| p.last().and_then(|&at| self.node(at))).map(|n| n.block).filter(|&b| b != NONE);
        (found, steps)
    }

    /// Makes `block` the block of size `j` whose lines start at `start`, within `grow`; the steps
    /// taken.
    pub(super) fn attach(&mut self, j: u32, start: u64, block: u32, grow: &mut Grow) -> u64 {
        if let Some(path) = self.path(j, start, Some(grow)) {
            for &at in &path {
                if let Some(n) = self.node_mut(at) {
                    n.live += 1;
                }
            }
            if let Some(n) = path.last().and_then(|&at| self.node_mut(at)) {
                n.block = block;
            }
        }
        u64::from(self.bits - j)
    }

    /// Takes away the block of size `j` whose lines start at `start`, and the nodes left with
    /// nothing below them (their free list grown within `grow`); the steps taken.
    pub(super) fn detach(&mut self, j: u32, start: u64, grow: &mut Grow) -> u64 {
        let Some(path) = self.path(j, start, None) else { return u64::from(self.bits - j) };
        if let Some(n) = path.last().and_then(|&at| self.node_mut(at)) {
            n.block = NONE;
        }
        for &at in &path {
            if let Some(n) = self.node_mut(at) {
                n.live = n.live.saturating_sub(1);
            }
        }
        // From the deepest up, a node with nothing below goes (the root stays).
        for (depth, pair) in path.windows(2).enumerate().rev() {
            let [parent, at] = [pair[0], pair[1]];
            if self.node(at).is_some_and(|n| n.live == 0) {
                let h = self.bits - 1 - u32::try_from(depth).unwrap_or(0);
                if let Some(p) = self.node_mut(parent) {
                    p.child[side(start, h)] = NONE;
                }
                if grow.push(&mut self.free, at).is_err() {
                    break;
                }
            }
        }
        u64::from(self.bits - j)
    }

    /// The bytes it holds on the heap, by capacity.
    pub(super) fn heap_bytes(&self) -> u64 {
        bytes(self.nodes.capacity(), size_of::<LineNode>()).saturating_add(bytes(self.free.capacity(), size_of::<u32>()))
    }

    /// The blocks whose lines include the line with key `line`, as `(size, block)`, largest
    /// first: the nodes on that line's path that are blocks. Charged the trie's depth.
    pub(super) fn along(&self, line: u64) -> (Vec<(u32, u32)>, u64) {
        let (mut out, mut at, mut h) = (Vec::new(), 0u32, self.bits);
        while let Some(n) = self.node(at) {
            if n.block != NONE {
                out.push((h, n.block));
            }
            let Some(below) = h.checked_sub(1) else { break };
            at = n.child[side(line, below)];
            h = below;
        }
        (out, u64::from(self.bits) + 1)
    }
}

// --- An ordered set by place along a line -------------------------------------------------------

#[derive(Clone, Debug)]
struct PlaceNode {
    child: [u32; 2],
    /// At height 0, the leaf.
    leaf: u32,
    count: u64,
    sum: i64,
    /// The leftmost and rightmost leaves with keys in this subtree.
    first: u32,
    last: u32,
}

#[derive(Clone, Debug)]
struct Leaf<K> {
    set: Sums<K>,
    /// The leaf's first and last keys, kept so that a lookup reads them in one step.
    ends: Option<(K, K)>,
}

/// An ordered set of keys with weights, ordered first by a place (a bucket of positions along a
/// line, given with each key) and then by the keys' own order within a place. A trie over the
/// places, `bits` deep, carries each subtree's count and sum and its first and last leaf; each
/// leaf, the keys of one place, is an AVL tree ([`Sums`]). The caller's order must agree with
/// the places: a key in a lower place is before every key in a higher one.
#[derive(Debug)]
pub(super) struct Places<K> {
    bits: u32,
    nodes: Vec<PlaceNode>,
    free: Vec<u32>,
    leaves: Vec<Leaf<K>>,
    free_leaves: Vec<u32>,
    /// What the leaves' sets hold on the heap, kept as they change ([`Places::heap_bytes`]).
    nested: u64,
}

impl<K: Ord + Copy> Clone for Places<K> {
    /// A copy, its heap counted again: a cloned buffer's capacity need not be the original's.
    fn clone(&self) -> Self {
        let leaves = self.leaves.clone();
        let nested = leaves.iter().map(|l| l.set.heap_bytes()).fold(0, u64::saturating_add);
        Self { bits: self.bits, nodes: self.nodes.clone(), free: self.free.clone(), leaves, free_leaves: self.free_leaves.clone(), nested }
    }
}

impl<K: Ord + Copy> Places<K> {
    /// An empty set, its root made within `grow`.
    pub(super) fn new(bits: u32, grow: &mut Grow) -> Option<Self> {
        grow.fresh::<PlaceNode>(1).ok()?;
        Some(Self {
            bits,
            nodes: vec![PlaceNode { child: [NONE; 2], leaf: NONE, count: 0, sum: 0, first: NONE, last: NONE }],
            free: Vec::new(),
            leaves: Vec::new(),
            free_leaves: Vec::new(),
            nested: 0,
        })
    }

    /// The bytes it holds on the heap: its arenas and free lists, and its leaves' sets, by
    /// capacity. Constant time: the leaves' part is kept as they change.
    pub(super) fn heap_bytes(&self) -> u64 {
        [
            bytes(self.nodes.capacity(), size_of::<PlaceNode>()),
            bytes(self.free.capacity(), size_of::<u32>()),
            bytes(self.leaves.capacity(), size_of::<Leaf<K>>()),
            bytes(self.free_leaves.capacity(), size_of::<u32>()),
            self.nested,
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    /// [`Places::heap_bytes`] counted again from every leaf: what the kept count must equal.
    #[cfg(test)]
    pub(super) fn recount(&self) -> u64 {
        self.heap_bytes() - self.nested + self.leaves.iter().map(|l| l.set.heap_bytes()).sum::<u64>()
    }

    fn node(&self, at: u32) -> Option<&PlaceNode> {
        self.nodes.get(at as usize)
    }

    fn leaf(&self, id: u32) -> Option<&Leaf<K>> {
        self.leaves.get(id as usize)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.node(0).is_none_or(|n| n.count == 0)
    }

    /// How many keys, and the sum of their weights.
    pub(super) fn total(&self) -> (u64, i64) {
        self.node(0).map_or((0, 0), |n| (n.count, n.sum))
    }

    fn first_key(&self, at: u32) -> Option<K> {
        self.node(at).and_then(|n| self.leaf(n.first)).and_then(|l| l.ends).map(|e| e.0)
    }

    fn last_key(&self, at: u32) -> Option<K> {
        self.node(at).and_then(|n| self.leaf(n.last)).and_then(|l| l.ends).map(|e| e.1)
    }

    /// The nodes from the root to the leaf node of `place`, made where missing within `make` when
    /// it is given.
    fn path(&mut self, place: u64, mut make: Option<&mut Grow>) -> Option<Vec<u32>> {
        let mut path = vec![0u32];
        for h in (0..self.bits).rev() {
            let at = *path.last()?;
            let next = self.node(at)?.child[side(place, h)];
            let next = if next != NONE {
                next
            } else {
                let grow = make.as_deref_mut()?;
                let fresh = PlaceNode { child: [NONE; 2], leaf: NONE, count: 0, sum: 0, first: NONE, last: NONE };
                let made = match self.free.pop() {
                    Some(slot) => {
                        *self.nodes.get_mut(slot as usize)? = fresh;
                        slot
                    }
                    None => {
                        grow.push(&mut self.nodes, fresh).ok()?;
                        u32::try_from(self.nodes.len() - 1).ok()?
                    }
                };
                self.nodes.get_mut(at as usize)?.child[side(place, h)] = made;
                made
            };
            path.push(next);
        }
        Some(path)
    }

    /// The counts, sums and ends of the nodes on `path` again, from the leaf up; nodes left empty
    /// are taken away (the root stays), their free lists grown within `grow`.
    fn refresh(&mut self, path: &[u32], place: u64, grow: &mut Grow) {
        for (depth, &at) in path.iter().enumerate().rev() {
            let Some(n) = self.node(at).cloned() else { continue };
            let (count, sum, first, last) = if n.leaf != NONE {
                let leaf = self.leaf(n.leaf);
                let (count, sum) = leaf.map_or((0, 0), |l| l.set.total());
                (count, sum, if count > 0 { n.leaf } else { NONE }, if count > 0 { n.leaf } else { NONE })
            } else {
                let [l, r] = n.child.map(|c| self.node(c).cloned());
                let part = |c: &Option<PlaceNode>| c.as_ref().map_or((0, 0, NONE, NONE), |c| (c.count, c.sum, c.first, c.last));
                let ((lc, ls, lf, ll), (rc, rs, rf, rl)) = (part(&l), part(&r));
                (lc + rc, ls + rs, if lc > 0 { lf } else { rf }, if rc > 0 { rl } else { ll })
            };
            if let Some(m) = self.nodes.get_mut(at as usize) {
                (m.count, m.sum, m.first, m.last) = (count, sum, first, last);
            }
            if count == 0 && depth > 0 {
                if n.leaf != NONE && grow.push(&mut self.free_leaves, n.leaf).is_err() {
                    return;
                }
                if let Some(parent) = path.get(depth - 1).and_then(|&p| self.nodes.get_mut(p as usize)) {
                    parent.child[side(place, self.bits - u32::try_from(depth).unwrap_or(0))] = NONE;
                }
                if grow.push(&mut self.free, at).is_err() {
                    return;
                }
            }
        }
    }

    /// Adds `key` at `place` with `weight`, growing within `grow`; the steps taken (the trie's
    /// depth, and the leaf's).
    pub(super) fn insert(&mut self, place: u64, key: K, weight: i32, grow: &mut Grow) -> u64 {
        let Some(path) = self.path(place, Some(grow)) else { return u64::from(self.bits) };
        let Some(&bottom) = path.last() else { return u64::from(self.bits) };
        let mut leaf = self.node(bottom).map_or(NONE, |n| n.leaf);
        if leaf == NONE {
            let fresh = Leaf { set: Sums::new(), ends: None };
            leaf = match self.free_leaves.pop() {
                Some(id) => {
                    if let Some(l) = self.leaves.get_mut(id as usize) {
                        self.nested = self.nested.saturating_sub(l.set.heap_bytes());
                        *l = fresh;
                    }
                    id
                }
                None => {
                    if grow.push(&mut self.leaves, fresh).is_err() {
                        return u64::from(self.bits);
                    }
                    u32::try_from(self.leaves.len() - 1).unwrap_or(NONE)
                }
            };
            if let Some(n) = self.nodes.get_mut(bottom as usize) {
                n.leaf = leaf;
            }
        }
        let mut steps = u64::from(self.bits);
        if let Some(l) = self.leaves.get_mut(leaf as usize) {
            // Its bytes before any growth, so that the room made for the insert is counted too.
            let held = l.set.heap_bytes();
            if l.set.room_to_insert(grow).is_err() {
                self.nested = self.nested.saturating_sub(held).saturating_add(l.set.heap_bytes());
                return steps;
            }
            l.set.insert(key, weight);
            l.ends = l.set.end(false).zip(l.set.end(true));
            steps += l.set.take_steps();
            self.nested = self.nested.saturating_sub(held).saturating_add(l.set.heap_bytes());
        }
        self.refresh(&path, place, grow);
        steps
    }

    /// Removes `key` from `place`, its free lists grown within `grow`; the steps taken.
    pub(super) fn remove(&mut self, place: u64, key: &K, grow: &mut Grow) -> u64 {
        let Some(path) = self.path(place, None) else { return u64::from(self.bits) };
        let leaf = path.last().and_then(|&at| self.node(at)).map_or(NONE, |n| n.leaf);
        let mut steps = u64::from(self.bits);
        if let Some(l) = self.leaves.get_mut(leaf as usize) {
            // Its bytes before any growth, so that the room made for the removal is counted too.
            let held = l.set.heap_bytes();
            if l.set.room_to_remove(grow).is_err() {
                self.nested = self.nested.saturating_sub(held).saturating_add(l.set.heap_bytes());
                return steps;
            }
            l.set.remove(key);
            l.ends = l.set.end(false).zip(l.set.end(true));
            steps += l.set.take_steps();
            self.nested = self.nested.saturating_sub(held).saturating_add(l.set.heap_bytes());
        }
        if let Some(n) = path.last().and_then(|&at| self.nodes.get_mut(at as usize))
            && self.leaves.get(leaf as usize).is_some_and(|l| l.set.is_empty())
        {
            n.leaf = NONE;
            if grow.push(&mut self.free_leaves, leaf).is_err() {
                return steps;
            }
        }
        self.refresh(&path, place, grow);
        steps
    }

    /// How many keys pass `test`, and the sum of their weights, for a `test` that the keys pass up
    /// to some key and fail from there on; the steps, charged two per level (the node and the
    /// first key of the subtree on its right) and the leaf's.
    pub(super) fn prefix(&self, test: &dyn Fn(&K) -> bool) -> (u64, i64, u64) {
        let (mut at, mut count, mut sum) = (0u32, 0u64, 0i64);
        let mut steps = 2 * u64::from(self.bits);
        while let Some(n) = self.node(at) {
            if let Some(l) = self.leaf(n.leaf) {
                let (c, s) = l.set.prefix(test);
                steps += l.set.take_steps();
                return (count + c, sum + s, steps);
            }
            let [left, right] = n.child;
            if self.first_key(right).is_some_and(|k| test(&k)) {
                if let Some(l) = self.node(left) {
                    count += l.count;
                    sum += l.sum;
                }
                at = right;
            } else {
                at = left;
            }
        }
        (count, sum, steps)
    }

    /// The first key that fails `test` (a test as for [`Places::prefix`]); the steps, charged as
    /// [`Places::prefix`] charges them.
    pub(super) fn first_failing(&self, test: &dyn Fn(&K) -> bool) -> (Option<K>, u64) {
        let (mut at, mut found) = (0u32, None);
        let mut steps = 2 * u64::from(self.bits);
        while let Some(n) = self.node(at) {
            if let Some(l) = self.leaf(n.leaf) {
                let first = l.set.first_failing(test);
                steps += l.set.take_steps();
                return (first.or(found), steps);
            }
            let [left, right] = n.child;
            match self.first_key(right) {
                Some(k) if test(&k) => at = right,
                Some(k) => {
                    found = Some(k);
                    at = left;
                }
                None => at = left,
            }
        }
        (found, steps)
    }

    /// The keys that fail `before` and pass `upto` (two tests as for [`Places::prefix`],
    /// `before` failing no later than `upto`), in order, added to `out`; the steps, charged two
    /// paths of the trie's depth and the trie's depth for each key found, and the leaves'.
    pub(super) fn between(&self, before: &dyn Fn(&K) -> bool, upto: &dyn Fn(&K) -> bool, out: &mut Vec<K>) -> u64 {
        let found = out.len();
        let mut steps = self.between_at(0, before, upto, out);
        steps += 2 * 2 * u64::from(self.bits) + 2 * u64::from(self.bits) * u64::try_from(out.len() - found).unwrap_or(0);
        steps
    }

    /// The leaves' steps; the trie's are charged by the caller.
    fn between_at(&self, at: u32, before: &dyn Fn(&K) -> bool, upto: &dyn Fn(&K) -> bool, out: &mut Vec<K>) -> u64 {
        let Some(n) = self.node(at) else { return 0 };
        if n.count == 0 || self.last_key(at).is_none_or(|k| before(&k)) || self.first_key(at).is_none_or(|k| !upto(&k)) {
            return 0;
        }
        if let Some(l) = self.leaf(n.leaf) {
            l.set.between(before, upto, out);
            return l.set.take_steps();
        }
        let [left, right] = n.child;
        self.between_at(left, before, upto, out) + self.between_at(right, before, upto, out)
    }

    /// Every key with its weight, in order.
    pub(super) fn entries(&self) -> Vec<(K, i32)> {
        let (mut out, mut stack) = (Vec::new(), vec![0u32]);
        // Each node is pushed once; right before left, so leaves come out in order.
        while let Some(at) = stack.pop() {
            let Some(n) = self.node(at) else { continue };
            if let Some(l) = self.leaf(n.leaf) {
                out.extend(l.set.entries());
            }
            stack.extend([n.child[1], n.child[0]].into_iter().filter(|&c| c != NONE));
        }
        out
    }
}

// --- Vertices by cell ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct CellNode {
    child: [u32; 2],
    /// At the bottom, the bucket of the cell.
    bucket: u32,
}

/// Entries by cell: a trie over the cell's row and then its column, `2 · bits` deep, whose leaves
/// are the entries of one cell.
#[derive(Debug)]
pub(super) struct Cells<T> {
    bits: u32,
    nodes: Vec<CellNode>,
    free: Vec<u32>,
    buckets: Vec<Vec<T>>,
    free_buckets: Vec<u32>,
    /// What the buckets hold on the heap, kept as they change ([`Cells::heap_bytes`]).
    nested: u64,
}

impl<T: Clone> Clone for Cells<T> {
    /// A copy, its heap counted again: a cloned buffer's capacity need not be the original's.
    fn clone(&self) -> Self {
        let buckets = self.buckets.clone();
        let nested = buckets.iter().map(|b| bytes(b.capacity(), size_of::<T>())).fold(0, u64::saturating_add);
        Self { bits: self.bits, nodes: self.nodes.clone(), free: self.free.clone(), buckets, free_buckets: self.free_buckets.clone(), nested }
    }
}

impl<T: PartialEq + Copy> Cells<T> {
    /// An empty set, its root made within `grow`.
    pub(super) fn new(bits: u32, grow: &mut Grow) -> Option<Self> {
        grow.fresh::<CellNode>(1).ok()?;
        Some(Self {
            bits,
            nodes: vec![CellNode { child: [NONE; 2], bucket: NONE }],
            free: Vec::new(),
            buckets: Vec::new(),
            free_buckets: Vec::new(),
            nested: 0,
        })
    }

    /// The bytes it holds on the heap: its arena, buckets and free lists, by capacity. Constant
    /// time: the buckets' part is kept as they change.
    pub(super) fn heap_bytes(&self) -> u64 {
        [
            bytes(self.nodes.capacity(), size_of::<CellNode>()),
            bytes(self.free.capacity(), size_of::<u32>()),
            bytes(self.buckets.capacity(), size_of::<Vec<T>>()),
            bytes(self.free_buckets.capacity(), size_of::<u32>()),
            self.nested,
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    /// [`Cells::heap_bytes`] counted again from every bucket: what the kept count must equal.
    #[cfg(test)]
    pub(super) fn recount(&self) -> u64 {
        self.heap_bytes() - self.nested + self.buckets.iter().map(|b| bytes(b.capacity(), size_of::<T>())).sum::<u64>()
    }

    fn node(&self, at: u32) -> Option<&CellNode> {
        self.nodes.get(at as usize)
    }

    /// The key of a cell: its row's key, then its column's.
    fn cell_key(&self, row: i64, column: i64) -> Option<u64> {
        Some((key(i128::from(row), self.bits)? << self.bits) | key(i128::from(column), self.bits)?)
    }

    /// The nodes from the root to the cell's, made where missing within `make` when it is given.
    fn path(&mut self, cell: u64, mut make: Option<&mut Grow>) -> Option<Vec<u32>> {
        let mut path = vec![0u32];
        for h in (0..2 * self.bits).rev() {
            let at = *path.last()?;
            let next = self.node(at)?.child[side(cell, h)];
            let next = if next != NONE {
                next
            } else {
                let grow = make.as_deref_mut()?;
                let fresh = CellNode { child: [NONE; 2], bucket: NONE };
                let made = match self.free.pop() {
                    Some(slot) => {
                        *self.nodes.get_mut(slot as usize)? = fresh;
                        slot
                    }
                    None => {
                        grow.push(&mut self.nodes, fresh).ok()?;
                        u32::try_from(self.nodes.len() - 1).ok()?
                    }
                };
                self.nodes.get_mut(at as usize)?.child[side(cell, h)] = made;
                made
            };
            path.push(next);
        }
        Some(path)
    }

    /// Adds `entry` to the cell, growing within `grow`; the steps taken (the trie's depth and the
    /// cell's entries).
    pub(super) fn insert(&mut self, row: i64, column: i64, entry: T, grow: &mut Grow) -> u64 {
        let steps = 2 * u64::from(self.bits);
        let Some(path) = self.cell_key(row, column).and_then(|cell| self.path(cell, Some(grow))) else { return steps };
        let Some(&bottom) = path.last() else { return steps };
        let mut bucket = self.node(bottom).map_or(NONE, |n| n.bucket);
        if bucket == NONE {
            bucket = match self.free_buckets.pop() {
                Some(id) => id,
                None => {
                    if grow.push(&mut self.buckets, Vec::new()).is_err() {
                        return steps;
                    }
                    u32::try_from(self.buckets.len() - 1).unwrap_or(NONE)
                }
            };
            if let Some(n) = self.nodes.get_mut(bottom as usize) {
                n.bucket = bucket;
            }
        }
        match self.buckets.get_mut(bucket as usize) {
            Some(b) => {
                // Its capacity before any growth, so that the room made for the push is counted too.
                let held = b.capacity();
                if grow.room(b).is_err() {
                    self.nested = self.nested.saturating_add(bytes(b.capacity() - held, size_of::<T>()));
                    return steps;
                }
                b.push(entry);
                self.nested = self.nested.saturating_add(bytes(b.capacity() - held, size_of::<T>()));
                steps + 1
            }
            None => steps,
        }
    }

    /// Removes `entry` from the cell, and the nodes left with nothing below (the free lists grown
    /// within `grow`); the steps taken.
    pub(super) fn remove(&mut self, row: i64, column: i64, entry: T, grow: &mut Grow) -> u64 {
        let mut steps = 2 * u64::from(self.bits);
        let Some(cell) = self.cell_key(row, column) else { return steps };
        let Some(path) = self.path(cell, None) else { return steps };
        let bucket = path.last().and_then(|&at| self.node(at)).map_or(NONE, |n| n.bucket);
        let Some(b) = self.buckets.get_mut(bucket as usize) else { return steps };
        steps += u64::try_from(b.len()).unwrap_or(u64::MAX);
        if let Some(at) = b.iter().position(|&e| e == entry) {
            b.swap_remove(at);
        }
        if !b.is_empty() {
            return steps;
        }
        if grow.push(&mut self.free_buckets, bucket).is_err() {
            return steps;
        }
        if let Some(n) = path.last().and_then(|&at| self.nodes.get_mut(at as usize)) {
            n.bucket = NONE;
        }
        // From the bottom up, a node with no child and no bucket goes (the root stays).
        for (depth, pair) in path.windows(2).enumerate().rev() {
            let [parent, at] = [pair[0], pair[1]];
            if self.node(at).is_some_and(|n| n.bucket == NONE && n.child == [NONE; 2]) {
                let h = 2 * self.bits - 1 - u32::try_from(depth).unwrap_or(0);
                if let Some(p) = self.nodes.get_mut(parent as usize) {
                    p.child[side(cell, h)] = NONE;
                }
                if grow.push(&mut self.free, at).is_err() {
                    break;
                }
            } else {
                break;
            }
        }
        steps
    }

    /// The entries of the cells of `row` from column `from` to `to`, added to `out`; the steps,
    /// charged two paths of the trie's depth, the depth again for each cell found, and the
    /// entries.
    pub(super) fn row(&self, row: i64, from: i64, to: i64, out: &mut Vec<T>) -> u64 {
        let charge = 2 * 2 * u64::from(self.bits);
        // The columns that have keys: no entry lies past them.
        let half = 1i64 << (self.bits - 1);
        let (from, to) = (from.max(-half), to.min(half - 1));
        let (Some(lo), Some(hi)) = (self.cell_key(row, from), self.cell_key(row, to)) else { return charge };
        if from > to {
            return charge;
        }
        let mut cells = 0u64;
        let before = out.len();
        self.collect(0, 2 * self.bits, 0, (lo, hi), out, &mut cells);
        charge + 2 * u64::from(self.bits) * cells + u64::try_from(out.len() - before).unwrap_or(0)
    }

    /// The buckets under `at` (of height `h`, whose keys start at `start`) with keys in
    /// `range`, both ends included.
    fn collect(&self, at: u32, h: u32, start: u64, range: (u64, u64), out: &mut Vec<T>, cells: &mut u64) {
        let (lo, hi) = range;
        let Some(n) = self.node(at) else { return };
        // The subtree's keys run from `start` for `2^h` keys (`h` is at most 64).
        let end = u128::from(start) + (1u128 << h) - 1;
        if end < u128::from(lo) || start > hi {
            return;
        }
        if let Some(b) = self.buckets.get(n.bucket as usize) {
            *cells += 1;
            out.extend_from_slice(b);
            return;
        }
        let Some(below) = h.checked_sub(1) else { return };
        for (i, &c) in n.child.iter().enumerate() {
            if c != NONE {
                self.collect(c, below, start + (u64::try_from(i).unwrap_or(0) << below), range, out, cells);
            }
        }
    }

    /// Every entry with its cell's row and column, cell by cell in key order.
    pub(super) fn entries(&self) -> Vec<(i64, i64, T)> {
        let mut out = Vec::new();
        let mut stack = vec![(0u32, 2 * self.bits, 0u64)];
        let offset = 1i128 << (self.bits - 1);
        while let Some((at, h, start)) = stack.pop() {
            let Some(n) = self.node(at) else { continue };
            if let Some(b) = self.buckets.get(n.bucket as usize) {
                let mask = (1u64 << self.bits) - 1;
                let unkey = |k: u64| i64::try_from(i128::from(k) - offset).unwrap_or(0);
                out.extend(b.iter().map(|&e| (unkey(start >> self.bits), unkey(start & mask), e)));
                continue;
            }
            let Some(below) = h.checked_sub(1) else { continue };
            for i in [1u64, 0] {
                if let Some(&c) = n.child.get(i as usize).filter(|&&c| c != NONE) {
                    stack.push((c, below, start + (i << below)));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(state: &mut u64, n: u64) -> u64 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*state >> 33) % n
    }

    /// The ordered set by place gives the counts, sums and runs of keys of a plain sorted list,
    /// through insertions and removals, with places on both sides of zero.
    #[test]
    fn places_answer_as_a_plain_list() {
        let bits = bits_for(20);
        let grow = &mut Grow::unlimited();
        let mut places: Places<i64> = Places::new(bits, grow).unwrap();
        let mut plain: std::collections::BTreeMap<i64, i32> = std::collections::BTreeMap::new();
        let mut state = 11u64;
        // A key's place is its value over 16, so lower places hold lower keys.
        let place = |k: i64| key(i128::from(k.div_euclid(16)), bits).unwrap();
        for _ in 0..3000 {
            let k = next(&mut state, 400) as i64 - 200;
            if plain.contains_key(&k) && next(&mut state, 2) == 0 {
                places.remove(place(k), &k, grow);
                plain.remove(&k);
            } else {
                let w = next(&mut state, 5) as i32 - 2;
                places.remove(place(k), &k, grow);
                places.insert(place(k), k, w, grow);
                plain.insert(k, w);
            }
            let (a, b) = (next(&mut state, 440) as i64 - 220, next(&mut state, 440) as i64 - 220);
            let (lo, hi) = (a.min(b), a.max(b));
            let (count, sum, _) = places.prefix(&|&k| k < lo);
            assert_eq!((count, sum), (plain.range(..lo).count() as u64, plain.range(..lo).map(|(_, &w)| i64::from(w)).sum::<i64>()));
            let mut found = Vec::new();
            places.between(&|&k| k < lo, &|&k| k <= hi, &mut found);
            assert_eq!(found, plain.range(lo..=hi).map(|(&k, _)| k).collect::<Vec<_>>());
            assert_eq!(places.total(), (plain.len() as u64, plain.values().map(|&w| i64::from(w)).sum::<i64>()));
        }
        assert_eq!(places.entries(), plain.into_iter().collect::<Vec<_>>());
    }

    /// Entries by cell come back by row and column range as a plain filter gives them, with
    /// cells on both sides of zero and keys of 64 bits (cells of one quantum).
    #[test]
    fn cells_answer_as_a_plain_filter() {
        let bits = bits_for(0);
        let grow = &mut Grow::unlimited();
        let mut cells: Cells<u32> = Cells::new(bits, grow).unwrap();
        let mut plain: Vec<(i64, i64, u32)> = Vec::new();
        let mut state = 5u64;
        let far = 1i64 << 30;
        for id in 0..2000u32 {
            let spread = if id % 3 == 0 { far } else { 40 };
            let (row, column) = (next(&mut state, 2 * spread as u64) as i64 - spread, next(&mut state, 80) as i64 - 40);
            cells.insert(row, column, id, grow);
            plain.push((row, column, id));
            if id % 4 == 0 {
                let (r, c, gone) = plain.swap_remove(next(&mut state, plain.len() as u64) as usize);
                cells.remove(r, c, gone, grow);
            }
            let (row, a, b) = (next(&mut state, 80) as i64 - 40, next(&mut state, 90) as i64 - 45, next(&mut state, 90) as i64 - 45);
            let mut found = Vec::new();
            cells.row(row, a.min(b), a.max(b), &mut found);
            found.sort_unstable();
            let mut expected: Vec<u32> = plain.iter().filter(|&&(r, c, _)| r == row && (a.min(b)..=a.max(b)).contains(&c)).map(|e| e.2).collect();
            expected.sort_unstable();
            assert_eq!(found, expected);
        }
        let mut all = cells.entries();
        all.sort_unstable();
        plain.sort_unstable();
        assert_eq!(all, plain);
    }
}
