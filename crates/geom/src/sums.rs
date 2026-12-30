//! An ordered set of keys, each with a weight, that answers "how many keys, and what sum of
//! weights, come before the first key that fails a test" in one descent, for any test that holds
//! for a prefix of the keys and fails for the rest: an AVL tree whose nodes carry their subtree's
//! height, count and sum. The cell index keeps in one the edges of a block of grid lines that
//! cross its first line in one cell, in their order along the lines ([`crate::index`]); every
//! operation counts the nodes it reads ([`Sums::take_steps`]).
//!
//! **Depth.** An AVL tree keeps the heights of every node's two subtrees within one of each
//! other, so a tree of `n` keys is less than `1.4405 · log2(n + 2)` deep whatever the order of the
//! insertions and removals (Adelson-Velsky and Landis): under 46 for the 2³² keys a `u32` can
//! name. Inserting, removing and a prefix's count and sum each walk one path from the root, and
//! reporting the keys between two tests walks two paths and the keys it reports: `O(log n)`, and
//! `O(log n + k)`. Insertion and removal recurse along their path, so their stack is as deep as
//! the tree; the rest is iterative or recurses no deeper.

use std::cmp::Ordering;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;

use crate::GeomError;
use crate::index::grow::Grow;

const NONE: u32 = u32::MAX;

#[derive(Clone)]
struct Node<K> {
    key: K,
    weight: i32,
    height: u32,
    count: u64,
    sum: i64,
    left: u32,
    right: u32,
}

/// The set: its nodes in an arena, by `u32` slot.
pub(crate) struct Sums<K> {
    nodes: Vec<Node<K>>,
    free: Vec<u32>,
    root: u32,
    /// The nodes the operations since the last [`Sums::take_steps`] have read: an atomic only so
    /// that an index can be moved between threads and shared while it is read (a cell would make it
    /// neither); each count is one thread's.
    steps: AtomicU64,
}

impl<K: Clone> Clone for Sums<K> {
    fn clone(&self) -> Self {
        Self { nodes: self.nodes.clone(), free: self.free.clone(), root: self.root, steps: AtomicU64::new(self.steps.load(Relaxed)) }
    }
}

impl<K> std::fmt::Debug for Sums<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sums({} keys)", self.nodes.len() - self.free.len())
    }
}

impl<K: Ord + Copy> Sums<K> {
    pub(crate) fn new() -> Self {
        Self { nodes: Vec::new(), free: Vec::new(), root: NONE, steps: AtomicU64::new(0) }
    }

    /// The bytes it holds on the heap: its arena and free list, by capacity.
    pub(crate) fn heap_bytes(&self) -> u64 {
        crate::index::bytes(self.nodes.capacity(), size_of::<Node<K>>()).saturating_add(crate::index::bytes(self.free.capacity(), size_of::<u32>()))
    }

    /// The nodes read since the last call (each read once per visit), and starts counting again.
    pub(crate) fn take_steps(&self) -> u64 {
        self.steps.swap(0, Relaxed)
    }

    fn step(&self) {
        let now = self.steps.load(Relaxed);
        self.steps.store(now.saturating_add(1), Relaxed);
    }

    fn node(&self, at: u32) -> Option<&Node<K>> {
        self.nodes.get(at as usize)
    }

    fn height(&self, at: u32) -> u32 {
        self.node(at).map_or(0, |n| n.height)
    }

    fn count(&self, at: u32) -> u64 {
        self.node(at).map_or(0, |n| n.count)
    }

    fn sum(&self, at: u32) -> i64 {
        self.node(at).map_or(0, |n| n.sum)
    }

    fn children(&self, at: u32) -> (u32, u32) {
        self.node(at).map_or((NONE, NONE), |n| (n.left, n.right))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.root == NONE
    }

    /// How many keys there are, and the sum of their weights.
    pub(crate) fn total(&self) -> (u64, i64) {
        (self.count(self.root), self.sum(self.root))
    }

    /// Sets a node's children and recomputes what it carries.
    fn join(&mut self, at: u32, left: u32, right: u32) {
        let height = 1 + self.height(left).max(self.height(right));
        let count = 1 + self.count(left) + self.count(right);
        let sum = self.sum(left) + self.sum(right);
        if let Some(n) = self.nodes.get_mut(at as usize) {
            (n.left, n.right, n.height, n.count, n.sum) = (left, right, height, count, sum + i64::from(n.weight));
        }
    }

    /// The left child becomes the root of the subtree.
    fn rotate_right(&mut self, at: u32) -> u32 {
        let (left, right) = self.children(at);
        let (outer, inner) = self.children(left);
        self.join(at, inner, right);
        self.join(left, outer, at);
        left
    }

    /// The right child becomes the root of the subtree.
    fn rotate_left(&mut self, at: u32) -> u32 {
        let (left, right) = self.children(at);
        let (inner, outer) = self.children(right);
        self.join(at, left, inner);
        self.join(right, at, outer);
        right
    }

    /// The subtree at `at`, whose children are balanced and differ in height by at most two,
    /// balanced again; returns its root.
    fn balance(&mut self, at: u32) -> u32 {
        let (left, right) = self.children(at);
        let (hl, hr) = (self.height(left), self.height(right));
        if hl > hr + 1 {
            let (outer, inner) = self.children(left);
            let left = if self.height(inner) > self.height(outer) { self.rotate_left(left) } else { left };
            self.join(at, left, right);
            self.rotate_right(at)
        } else if hr > hl + 1 {
            let (inner, outer) = self.children(right);
            let right = if self.height(inner) > self.height(outer) { self.rotate_right(right) } else { right };
            self.join(at, left, right);
            self.rotate_left(at)
        } else {
            self.join(at, left, right);
            at
        }
    }

    fn alloc(&mut self, key: K, weight: i32) -> u32 {
        let node = Node { key, weight, height: 1, count: 1, sum: i64::from(weight), left: NONE, right: NONE };
        if let Some(slot) = self.free.pop() {
            if let Some(n) = self.nodes.get_mut(slot as usize) {
                *n = node;
            }
            return slot;
        }
        self.nodes.push(node);
        u32::try_from(self.nodes.len() - 1).unwrap_or(NONE)
    }

    /// Room for one more node within `grow`, before an [`Sums::insert`] of a key not held.
    pub(crate) fn room_to_insert(&mut self, grow: &mut Grow) -> Result<(), GeomError> {
        if self.free.is_empty() { grow.room(&mut self.nodes) } else { Ok(()) }
    }

    /// Room on the free list within `grow`, before a [`Sums::remove`].
    pub(crate) fn room_to_remove(&mut self, grow: &mut Grow) -> Result<(), GeomError> {
        grow.room(&mut self.free)
    }

    /// Adds `key` with `weight`, or gives it that weight if it is there.
    pub(crate) fn insert(&mut self, key: K, weight: i32) {
        self.root = self.insert_at(self.root, key, weight);
    }

    fn insert_at(&mut self, at: u32, key: K, weight: i32) -> u32 {
        self.step();
        let Some(n) = self.node(at) else { return self.alloc(key, weight) };
        let (left, right) = (n.left, n.right);
        match key.cmp(&n.key) {
            Ordering::Less => {
                let left = self.insert_at(left, key, weight);
                self.join(at, left, right);
            }
            Ordering::Greater => {
                let right = self.insert_at(right, key, weight);
                self.join(at, left, right);
            }
            Ordering::Equal => {
                if let Some(n) = self.nodes.get_mut(at as usize) {
                    n.weight = weight;
                }
            }
        }
        self.balance(at)
    }

    /// Removes `key`; whether it was there.
    pub(crate) fn remove(&mut self, key: &K) -> bool {
        let (root, removed) = self.remove_at(self.root, key);
        self.root = root;
        removed
    }

    fn remove_at(&mut self, at: u32, key: &K) -> (u32, bool) {
        self.step();
        let Some(n) = self.node(at) else { return (NONE, false) };
        let (left, right) = (n.left, n.right);
        match key.cmp(&n.key) {
            Ordering::Less => {
                let (left, removed) = self.remove_at(left, key);
                self.join(at, left, right);
                (self.balance(at), removed)
            }
            Ordering::Greater => {
                let (right, removed) = self.remove_at(right, key);
                self.join(at, left, right);
                (self.balance(at), removed)
            }
            Ordering::Equal => {
                self.free.push(at);
                if left == NONE {
                    return (right, true);
                }
                if right == NONE {
                    return (left, true);
                }
                let (rest, first) = self.take_first(right);
                self.join(first, left, rest);
                (self.balance(first), true)
            }
        }
    }

    /// Takes the first node out of the subtree at `at`: the subtree left, and the node.
    fn take_first(&mut self, at: u32) -> (u32, u32) {
        self.step();
        let (left, right) = self.children(at);
        if left == NONE {
            return (right, at);
        }
        let (left, first) = self.take_first(left);
        self.join(at, left, right);
        (self.balance(at), first)
    }

    /// How many keys pass `test`, and the sum of their weights, for a `test` that the keys pass up
    /// to some key and fail from there on. One step down the tree each time.
    pub(crate) fn prefix(&self, test: impl Fn(&K) -> bool) -> (u64, i64) {
        let (mut at, mut count, mut sum) = (self.root, 0, 0);
        while let Some(n) = self.node(at) {
            self.step();
            if test(&n.key) {
                count += self.count(n.left) + 1;
                sum += self.sum(n.left) + i64::from(n.weight);
                at = n.right;
            } else {
                at = n.left;
            }
        }
        (count, sum)
    }

    /// The first key that fails `test`, for a `test` that the keys pass up to some key and fail
    /// from there on. One step down the tree each time.
    pub(crate) fn first_failing(&self, test: &dyn Fn(&K) -> bool) -> Option<K> {
        let (mut at, mut found) = (self.root, None);
        while let Some(n) = self.node(at) {
            self.step();
            if test(&n.key) {
                at = n.right;
            } else {
                found = Some(n.key);
                at = n.left;
            }
        }
        found
    }

    /// The keys that fail `before` and pass `upto`, in order, added to `out`, for two tests that
    /// the keys pass up to some key and fail from there on (`before` failing no later than
    /// `upto`). Visits the two paths to the ends of that run of keys, and the keys in it.
    pub(crate) fn between(&self, before: &dyn Fn(&K) -> bool, upto: &dyn Fn(&K) -> bool, out: &mut Vec<K>) {
        self.between_at(self.root, before, upto, out);
    }

    fn between_at(&self, at: u32, before: &dyn Fn(&K) -> bool, upto: &dyn Fn(&K) -> bool, out: &mut Vec<K>) {
        let Some(n) = self.node(at) else { return };
        self.step();
        if before(&n.key) {
            self.between_at(n.right, before, upto, out);
        } else if !upto(&n.key) {
            self.between_at(n.left, before, upto, out);
        } else {
            self.between_at(n.left, before, upto, out);
            out.push(n.key);
            self.between_at(n.right, before, upto, out);
        }
    }

    /// The first key, or the last: one step per node down the tree's side.
    pub(crate) fn end(&self, last: bool) -> Option<K> {
        let (mut at, mut found) = (self.root, None);
        while let Some(n) = self.node(at) {
            self.step();
            found = Some(n.key);
            at = if last { n.right } else { n.left };
        }
        found
    }

    /// Every key with its weight, in order.
    pub(crate) fn entries(&self) -> Vec<(K, i32)> {
        let (mut out, mut path, mut at) = (Vec::new(), Vec::new(), self.root);
        // Each node is pushed and popped once.
        loop {
            while let Some(n) = self.node(at) {
                path.push(at);
                at = n.left;
            }
            let Some(n) = path.pop().and_then(|top| self.node(top)) else { return out };
            out.push((n.key, n.weight));
            at = n.right;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl<K: Ord + Copy> Sums<K> {
        /// The number of nodes on the longest path from the root, counted from the links (not from
        /// the heights the nodes carry).
        fn depth(&self) -> usize {
            let (mut stack, mut deepest) = (vec![(self.root, 1usize)], 0);
            while let Some((at, depth)) = stack.pop() {
                if let Some(n) = self.node(at) {
                    deepest = deepest.max(depth);
                    stack.extend([(n.left, depth + 1), (n.right, depth + 1)]);
                }
            }
            deepest
        }

        /// The sum of the weights of the keys from `first` to `last`, both included.
        fn range_sum(&self, first: K, last: K) -> i64 {
            self.prefix(|k| *k <= last).1 - self.prefix(|k| *k < first).1
        }
    }

    /// AVL's bound, exactly: a tree `d` deep holds at least `F(d)` keys, where `F(1) = 1`,
    /// `F(2) = 2` and `F(d) = F(d − 1) + F(d − 2) + 1` (so `d < 1.4405 · log2(n + 2)`).
    fn assert_shallow<K: Ord + Copy>(sums: &Sums<K>, what: &str) {
        let (depth, keys) = (sums.depth(), sums.total().0);
        let (mut fewest, mut before) = (u64::from(depth > 0), 0u64);
        for _ in 1..depth {
            (fewest, before) = (fewest + before + 1, fewest);
        }
        assert!(keys >= fewest, "{what}: {keys} keys {depth} deep");
    }

    /// Range sums are those of a plain list, through insertions, changes and removals, and the
    /// keys between two tests are those of the list.
    #[test]
    fn range_sums_are_those_of_a_plain_list() {
        let mut sums = Sums::new();
        let mut plain = std::collections::BTreeMap::new();
        let mut state = 7u64;
        let mut next = |n: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        for _ in 0..4000 {
            let (key, value) = ((next(5) as i64, next(40) as i64 - 20), next(5) as i32 - 2);
            if value == 0 {
                assert_eq!(sums.remove(&key), plain.remove(&key).is_some());
            } else {
                sums.insert(key, value);
                plain.insert(key, value);
            }
            let (a, b) = ((next(5) as i64, next(44) as i64 - 22), (next(5) as i64, next(44) as i64 - 22));
            let (first, last) = (a.min(b), a.max(b));
            assert_eq!(sums.range_sum(first, last), plain.range(first..=last).map(|(_, &v)| i64::from(v)).sum::<i64>());
            let mut found = Vec::new();
            sums.between(&|k| *k < first, &|k| *k <= last, &mut found);
            assert_eq!(found, plain.range(first..=last).map(|(&k, _)| k).collect::<Vec<_>>());
        }
        assert_eq!(sums.entries(), plain.into_iter().collect::<Vec<_>>());
        assert_shallow(&sums, "random");
    }

    /// The depth stays logarithmic whatever the order of the keys. The first order is the one
    /// Codex found against the treap this replaced (plan/jobs/codex/verify-pr83.md): its
    /// priorities were a fixed public sequence, so inserting at step `i` the key whose rank is
    /// that of the `i`-th priority made every priority grow with its key, and the treap a chain
    /// as long as the keys (4,096 deep here, measured on the treap). Then keys in order, in
    /// reverse, and removals of every other key.
    #[test]
    fn the_depth_stays_logarithmic_whatever_the_order() {
        const N: u64 = 4096;
        // The treap's priorities: SplitMix64 of a counter.
        let mut drawn = 0u64;
        let priorities: Vec<u64> = (0..N)
            .map(|_| {
                drawn = drawn.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = drawn;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^ (z >> 31)
            })
            .collect();
        let mut sorted = priorities.clone();
        sorted.sort_unstable();
        let ranked: Vec<i64> = priorities.iter().map(|p| sorted.partition_point(|q| q < p) as i64).collect();
        let ascending: Vec<i64> = (0..N as i64).collect();
        let descending: Vec<i64> = (0..N as i64).rev().collect();
        for (what, order) in [("priority ranks", ranked), ("ascending", ascending), ("descending", descending)] {
            let mut sums = Sums::new();
            for (i, &rank) in order.iter().enumerate() {
                sums.insert((0u32, 0i64, rank), 1);
                if i % 16 == 0 {
                    assert_shallow(&sums, what);
                }
            }
            assert_eq!(sums.total(), (N, N as i64));
            for (i, &rank) in order.iter().step_by(2).enumerate() {
                assert!(sums.remove(&(0, 0, rank)));
                if i % 16 == 0 {
                    assert_shallow(&sums, what);
                }
            }
            assert_shallow(&sums, what);
            assert_eq!(sums.total(), (N / 2, (N / 2) as i64));
            let kept_below = order.iter().skip(1).step_by(2).filter(|&&rank| rank < N as i64 / 2).count() as u64;
            assert_eq!(sums.prefix(|k| k.2 < N as i64 / 2).0, kept_below);
        }
    }
}
