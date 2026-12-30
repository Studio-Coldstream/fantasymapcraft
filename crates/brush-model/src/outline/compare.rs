//! Two versions of an outline compared through the nodes they share (P1b-O4c-b1): what a holder
//! of derived state (a carried cell index, `region`'s edge, a delta between history steps) reads to
//! find what changed, without reading what did not.
//!
//! **What is compared.** Two versions share every tree node, ring and chunk an edit did not reach,
//! as one allocation ([`super::Outline::new_sharing`], [`super::Outline::splice`]). The trees of
//! both are compared from the top, height by height, by address: a node or item held by both is
//! **shared**, and is not read below; the others are opened. The rings tree is compared first,
//! then the chunk trees of the rings only one version holds. What is found:
//!
//! - the **shared** nodes and items, the highest of each path ([`Comparison::is_shared`]): what
//!   lies below a shared node is shared too, and is not listed;
//! - the rings and chunks only one version holds ([`Comparison::older_rings`],
//!   [`Comparison::newer_chunks`] and the others), in no particular order;
//! - a changed ring as **runs** in ring order ([`Comparison::runs`]): its shared subtrees and
//!   chunks, and the chunks of its own between them; a ring both hold, as one shared run.
//!
//! Equal content held in two allocations is not shared: the comparison sees addresses, not
//! content. Versions made independently (two loads of one file) share nothing, and every ring is
//! changed. Both versions are borrowed for as long as the comparison lives, so no address it holds
//! can be reused by another allocation meanwhile.
//!
//! **Cost** ([`CompareWork::nodes`], charged as it is read): every node and item of either version
//! that lies above a shared one or on a changed path, counted once per height it is looked at;
//! nothing below a shared node. For an edit of `k` chunks in an outline of trees of height `h`, that
//! is `O(k · h · MAX_FANOUT)`, not the outline's length. A node's height is kept with it, so
//! finding where each tree joins the comparison reads nothing below it. [`Comparison::runs`] reads
//! a changed ring's tree down to its shared subtrees, counted the same way, and a ring both versions
//! hold not at all (one node).
//!
//! **Refused** (`None`): a version that holds one node or item twice (an outline whose content
//! repeats, so that one allocation stands in two places): addresses then do not say where a
//! change is, and a caller reads the versions whole instead.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::Outline;
use super::chunk::{Children, ChunkSum, Item, OutlineChunk, RingNode, Tree};

/// What a comparison read: tree nodes, rings and chunks, each time one is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompareWork {
    pub nodes: u64,
}

fn addr<T: ?Sized>(a: &Arc<T>) -> usize {
    Arc::as_ptr(a).cast::<()>().addr()
}

/// What two families of trees hold apart: the items only the old one holds, those only the new one
/// holds, and the addresses of the highest nodes and items both hold.
struct Apart<'a, T: Item> {
    old: Vec<&'a Arc<T>>,
    new: Vec<&'a Arc<T>>,
    both: BTreeSet<usize>,
}

/// The items of each side that the other does not hold, found by comparing trees from the top: a
/// node held by both is not read below. Each root joins the comparison at its own height, its
/// height read once from the node ([`Tree::height`], constant time). `None` when one side holds a
/// node or item twice.
fn differ<'a, T: Item>(old: &[&'a Arc<Tree<T>>], new: &[&'a Arc<Tree<T>>], work: &mut CompareWork) -> Option<Apart<'a, T>> {
    let highest_first = |side: &[&'a Arc<Tree<T>>]| {
        let mut v: Vec<&'a Arc<Tree<T>>> = side.iter().copied().filter(|t| t.len > 0).collect();
        v.sort_by_key(|t| std::cmp::Reverse(t.height()));
        v
    };
    let (old_roots, new_roots) = (highest_first(old), highest_first(new));
    let top = old_roots.first().into_iter().chain(new_roots.first()).map(|t| t.height()).max().unwrap_or(0);
    let (mut old_roots, mut new_roots) = (old_roots.into_iter().peekable(), new_roots.into_iter().peekable());
    let mut olds: Vec<&Arc<Tree<T>>> = Vec::new();
    let mut news: Vec<&Arc<Tree<T>>> = Vec::new();
    let (mut old_items, mut new_items): (Vec<&Arc<T>>, Vec<&Arc<T>>) = (Vec::new(), Vec::new());
    let mut kept: BTreeSet<usize> = BTreeSet::new();
    for h in (1..=top).rev() {
        olds.extend(std::iter::from_fn(|| old_roots.next_if(|t| t.height() == h)));
        news.extend(std::iter::from_fn(|| new_roots.next_if(|t| t.height() == h)));
        work.nodes += (olds.len() + news.len()) as u64;
        let (a, b): (BTreeSet<usize>, BTreeSet<usize>) = (olds.iter().map(|t| addr(t)).collect(), news.iter().map(|t| addr(t)).collect());
        if a.len() != olds.len() || b.len() != news.len() {
            return None;
        }
        kept.extend(a.intersection(&b).copied());
        let open = |side: &[&'a Arc<Tree<T>>], next_nodes: &mut Vec<&'a Arc<Tree<T>>>, items: &mut Vec<&'a Arc<T>>| {
            for t in side.iter().filter(|t| !kept.contains(&addr(t))) {
                match &t.children {
                    Children::Nodes(v) => next_nodes.extend(v.iter()),
                    Children::Items(v) => items.extend(v.iter()),
                }
            }
        };
        let (mut next_old, mut next_new) = (Vec::new(), Vec::new());
        open(&olds, &mut next_old, &mut old_items);
        open(&news, &mut next_new, &mut new_items);
        (olds, news) = (next_old, next_new);
    }
    work.nodes += (old_items.len() + new_items.len()) as u64;
    let (a, b): (BTreeSet<usize>, BTreeSet<usize>) = (old_items.iter().map(|i| addr(i)).collect(), new_items.iter().map(|i| addr(i)).collect());
    if a.len() != old_items.len() || b.len() != new_items.len() {
        return None;
    }
    let both: BTreeSet<usize> = a.intersection(&b).copied().collect();
    kept.extend(both.iter().copied());
    old_items.retain(|i| !both.contains(&addr(i)));
    new_items.retain(|i| !both.contains(&addr(i)));
    Some(Apart { old: old_items, new: new_items, both: kept })
}

/// Part of a changed ring both versions hold, read no further: a subtree of its chunk tree, or a
/// chunk.
#[derive(Clone, Copy, Debug)]
pub enum SharedRun<'a> {
    Node(&'a Arc<Tree<OutlineChunk>>),
    Chunk(&'a Arc<OutlineChunk>),
}

/// A run of a changed ring, in ring order ([`Comparison::runs`]).
#[derive(Clone, Copy, Debug)]
pub enum RingRun<'a> {
    /// What both versions hold.
    Shared(SharedRun<'a>),
    /// A chunk only this version holds.
    Own(&'a Arc<OutlineChunk>),
}

impl RingRun<'_> {
    /// The address of the subtree or chunk: the same in both versions for a shared run.
    pub fn addr(&self) -> usize {
        match self {
            RingRun::Shared(SharedRun::Node(t)) => addr(t),
            RingRun::Shared(SharedRun::Chunk(c)) | RingRun::Own(c) => addr(c),
        }
    }

    /// What its chunks keep of their vertices, joined in order.
    pub fn sum(&self) -> ChunkSum {
        match self {
            RingRun::Shared(SharedRun::Node(t)) => t.sum,
            RingRun::Shared(SharedRun::Chunk(c)) | RingRun::Own(c) => c.sum(),
        }
    }

    /// How many chunks it holds.
    pub fn chunks(&self) -> usize {
        match self {
            RingRun::Shared(SharedRun::Node(t)) => t.len,
            _ => 1,
        }
    }
}

/// Two versions of an outline compared through the nodes they share (see the [module](self)
/// docs).
pub struct Comparison<'a> {
    older_rings: Vec<&'a Arc<RingNode>>,
    newer_rings: Vec<&'a Arc<RingNode>>,
    older_chunks: Vec<&'a Arc<OutlineChunk>>,
    newer_chunks: Vec<&'a Arc<OutlineChunk>>,
    /// The highest nodes, rings and chunks both versions hold, by address.
    shared: BTreeSet<usize>,
    /// The rings only one version holds, by address: any other ring of either version is held by
    /// both, whether or not it is one of the highest shared nodes.
    changed: BTreeSet<usize>,
}

impl Outline {
    /// This version compared with `older` through the nodes they share (see [`Comparison`]); what
    /// it read is added to `work`. `None` when either version holds one node or item twice.
    pub fn compare<'a>(&'a self, older: &'a Outline, work: &mut CompareWork) -> Option<Comparison<'a>> {
        let rings = differ(&[older.index.ring_tree()], &[self.index.ring_tree()], work)?;
        let old_trees: Vec<&Arc<Tree<OutlineChunk>>> = rings.old.iter().map(|r| r.chunk_tree()).collect();
        let new_trees: Vec<&Arc<Tree<OutlineChunk>>> = rings.new.iter().map(|r| r.chunk_tree()).collect();
        let chunks = differ(&old_trees, &new_trees, work)?;
        let mut shared = rings.both;
        shared.extend(chunks.both);
        let changed = rings.old.iter().chain(&rings.new).map(|r| addr(r)).collect();
        Some(Comparison { older_rings: rings.old, newer_rings: rings.new, older_chunks: chunks.old, newer_chunks: chunks.new, shared, changed })
    }
}

impl<'a> Comparison<'a> {
    /// Whether `node` (a tree node, a ring or a chunk of either version) is one of the highest
    /// both versions hold. What lies below a shared node is shared but answers `false`.
    pub fn is_shared<T: ?Sized>(&self, node: &Arc<T>) -> bool {
        self.shared.contains(&addr(node))
    }

    /// Whether no ring differs: each ring of either version is held by both (their trees over
    /// rings may still be distinct allocations over the same rings).
    pub fn same(&self) -> bool {
        self.older_rings.is_empty() && self.newer_rings.is_empty()
    }

    /// The rings only the older version holds.
    pub fn older_rings(&self) -> &[&'a Arc<RingNode>] {
        &self.older_rings
    }

    /// The rings only the newer version holds.
    pub fn newer_rings(&self) -> &[&'a Arc<RingNode>] {
        &self.newer_rings
    }

    /// The chunks only the older version holds (of its rings the newer one does not hold).
    pub fn older_chunks(&self) -> &[&'a Arc<OutlineChunk>] {
        &self.older_chunks
    }

    /// The chunks only the newer version holds.
    pub fn newer_chunks(&self) -> &[&'a Arc<OutlineChunk>] {
        &self.newer_chunks
    }

    /// The runs of `ring` (a ring of either version) in ring order: down its chunk tree, stopping at
    /// what both versions hold. A ring both versions hold (one not among [`Self::older_rings`] and
    /// [`Self::newer_rings`]) is one shared run, its whole chunk tree, read no further. Each node and
    /// chunk looked at is added to `work`.
    pub fn runs(&self, ring: &'a RingNode, work: &mut CompareWork) -> Vec<RingRun<'a>> {
        fn walk<'a>(t: &'a Arc<Tree<OutlineChunk>>, shared: &BTreeSet<usize>, out: &mut Vec<RingRun<'a>>, work: &mut CompareWork) {
            work.nodes += 1;
            if shared.contains(&addr(t)) {
                out.push(RingRun::Shared(SharedRun::Node(t)));
                return;
            }
            match &t.children {
                Children::Nodes(v) => v.iter().for_each(|n| walk(n, shared, out, work)),
                Children::Items(v) => {
                    for c in v {
                        work.nodes += 1;
                        out.push(if shared.contains(&addr(c)) { RingRun::Shared(SharedRun::Chunk(c)) } else { RingRun::Own(c) });
                    }
                }
            }
        }
        if !self.changed.contains(&std::ptr::from_ref(ring).cast::<()>().addr()) {
            work.nodes += 1;
            return vec![RingRun::Shared(SharedRun::Node(ring.chunk_tree()))];
        }
        let mut out = Vec::new();
        walk(ring.chunk_tree(), &self.shared, &mut out, work);
        out
    }
}
