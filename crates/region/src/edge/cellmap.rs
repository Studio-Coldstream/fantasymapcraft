//! A persistent map from validation cells to a small value (P1b-O4c-b2): the cache's halvings and
//! zeroed cells. A quadtree over cells whose nodes are shared between versions, so that a local
//! derivation that changes the cells of one area makes new only the nodes over that area and the
//! path above them (`O(area + depth)`), and keeps the rest of the map as the same allocations, where
//! a copy of an ordered map would copy every cell of the coast.
//!
//! Read in [`CellId`] order only to print and compare it (both collect and sort); a value is found
//! by one descent.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use fantasymapcraft_geom::{CellId, CellRange};

use super::rings::ARC_HEADER;

/// A leaf covers `2^LEAF × 2^LEAF` cells.
const LEAF: u32 = 3;
/// How many values the counts tell apart (values from 0 to 7).
const CLASSES: usize = 8;

enum Kids {
    /// The cells of a leaf that have a value, sorted.
    Leaf(Vec<(CellId, u8)>),
    Inner([Option<Arc<Node>>; 4]),
}

/// A square of `2^level × 2^level` cells from `(x0, y0)`.
struct Node {
    x0: i64,
    y0: i64,
    level: u32,
    /// How many cells below hold each value.
    counts: [u64; CLASSES],
    /// The bytes of the nodes below, its own included.
    bytes: u64,
    kids: Kids,
}

#[derive(Clone, Copy)]
struct Square {
    x0: i64,
    y0: i64,
    level: u32,
}

impl Square {
    fn side(self) -> i128 {
        1i128 << self.level
    }

    fn holds(self, c: CellId) -> bool {
        let (x, y) = (i128::from(c.x) - i128::from(self.x0), i128::from(c.y) - i128::from(self.y0));
        (0..self.side()).contains(&x) && (0..self.side()).contains(&y)
    }

    fn meets(self, r: &CellRange) -> bool {
        let (x0, y0) = (i128::from(self.x0), i128::from(self.y0));
        x0 <= i128::from(r.max.x) && i128::from(r.min.x) < x0 + self.side() && y0 <= i128::from(r.max.y) && i128::from(r.min.y) < y0 + self.side()
    }

    /// Whether it lies inside `r`.
    fn within(self, r: &CellRange) -> bool {
        let (x0, y0) = (i128::from(self.x0), i128::from(self.y0));
        i128::from(r.min.x) <= x0 && x0 + self.side() - 1 <= i128::from(r.max.x) && i128::from(r.min.y) <= y0 && y0 + self.side() - 1 <= i128::from(r.max.y)
    }

    fn quadrant(self, q: usize) -> Square {
        let half = 1i64 << (self.level - 1);
        Square { x0: self.x0 + if q & 1 == 1 { half } else { 0 }, y0: self.y0 + if q & 2 == 2 { half } else { 0 }, level: self.level - 1 }
    }

    fn quadrant_of(self, c: CellId) -> usize {
        let half = self.level - 1;
        let bit = |v: i64, o: i64| usize::from(((i128::from(v) - i128::from(o)) >> half) & 1 == 1);
        bit(c.x, self.x0) | (bit(c.y, self.y0) << 1)
    }

    /// The square one level up that holds it, grown towards `r`.
    fn parent(self, r: &CellRange) -> Option<Square> {
        let level = self.level.checked_add(1).filter(|&l| l < 62)?;
        let side = 1i64 << self.level;
        let x0 = if r.min.x < self.x0 { self.x0.checked_sub(side)? } else { self.x0 };
        let y0 = if r.min.y < self.y0 { self.y0.checked_sub(side)? } else { self.y0 };
        Some(Square { x0, y0, level })
    }
}

impl Node {
    fn square(&self) -> Square {
        Square { x0: self.x0, y0: self.y0, level: self.level }
    }

    fn leaf(sq: Square, entries: Vec<(CellId, u8)>) -> Node {
        let mut counts = [0u64; CLASSES];
        for &(_, v) in &entries {
            if let Some(c) = counts.get_mut(usize::from(v)) {
                *c += 1;
            }
        }
        let bytes = ARC_HEADER + size_of::<Node>() as u64 + (entries.capacity() * size_of::<(CellId, u8)>()) as u64;
        Node { x0: sq.x0, y0: sq.y0, level: sq.level, counts, bytes, kids: Kids::Leaf(entries) }
    }

    fn inner(sq: Square, kids: [Option<Arc<Node>>; 4]) -> Node {
        let mut counts = [0u64; CLASSES];
        let mut bytes = ARC_HEADER + size_of::<Node>() as u64;
        for k in kids.iter().flatten() {
            counts.iter_mut().zip(k.counts).for_each(|(a, b)| *a += b);
            bytes += k.bytes;
        }
        Node { x0: sq.x0, y0: sq.y0, level: sq.level, counts, bytes, kids: Kids::Inner(kids) }
    }

    /// Its own allocation: the `Arc`, itself and a leaf's cells, by capacity.
    fn allocation(&self) -> u64 {
        let cells = match &self.kids {
            Kids::Leaf(v) => (v.capacity() * size_of::<(CellId, u8)>()) as u64,
            Kids::Inner(_) => 0,
        };
        ARC_HEADER + size_of::<Node>() as u64 + cells
    }

    fn visit_nodes(self: &Arc<Self>, visit: &mut dyn FnMut(usize, u64)) {
        visit(Arc::as_ptr(self).addr(), self.allocation());
        if let Kids::Inner(k) = &self.kids {
            k.iter().flatten().for_each(|n| n.visit_nodes(visit));
        }
    }

    fn visit(&self, out: &mut dyn FnMut(CellId, u8)) {
        match &self.kids {
            Kids::Leaf(v) => v.iter().for_each(|&(c, x)| out(c, x)),
            Kids::Inner(k) => k.iter().flatten().for_each(|n| n.visit(out)),
        }
    }
}

/// `old` (the node over `sq`, if any) with every cell of `range` taken out and `new` (cells of
/// `sq`, all inside `range`) put in; nodes that come out the same are the same allocations.
fn rebuild(old: Option<&Arc<Node>>, sq: Square, range: &CellRange, new: Vec<(CellId, u8)>, made: &mut u64) -> Option<Arc<Node>> {
    if new.is_empty() && (old.is_none() || sq.within(range)) {
        return None;
    }
    if !sq.meets(range) {
        return old.cloned();
    }
    *made += 1;
    if sq.level <= LEAF {
        let mut entries: Vec<(CellId, u8)> = match old.map(|n| &n.kids) {
            Some(Kids::Leaf(v)) => v.iter().filter(|(c, _)| !range.contains(*c)).copied().collect(),
            _ => Vec::new(),
        };
        entries.extend(new);
        entries.sort_unstable();
        if entries.is_empty() {
            return None;
        }
        if let Some(o) = old
            && matches!(&o.kids, Kids::Leaf(v) if *v == entries)
        {
            return Some(Arc::clone(o));
        }
        entries.shrink_to_fit();
        return Some(Arc::new(Node::leaf(sq, entries)));
    }
    let mut parts: [Vec<(CellId, u8)>; 4] = Default::default();
    for e in new {
        if let Some(p) = parts.get_mut(sq.quadrant_of(e.0)) {
            p.push(e);
        }
    }
    let olds: [Option<&Arc<Node>>; 4] = match old.map(|n| &n.kids) {
        Some(Kids::Inner(k)) => [k[0].as_ref(), k[1].as_ref(), k[2].as_ref(), k[3].as_ref()],
        _ => [None; 4],
    };
    let mut parts = parts.into_iter();
    let kids: [Option<Arc<Node>>; 4] = std::array::from_fn(|q| rebuild(olds[q], sq.quadrant(q), range, parts.next().unwrap_or_default(), made));
    if kids.iter().all(Option::is_none) {
        return None;
    }
    if let Some(o) = old
        && kids.iter().zip(olds).all(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        })
    {
        return Some(Arc::clone(o));
    }
    Some(Arc::new(Node::inner(sq, kids)))
}

/// A map from cells to values 0 to 7, shared between versions (see the [module](self) docs).
#[derive(Clone, Default)]
pub(crate) struct CellMap {
    root: Option<Arc<Node>>,
}

impl CellMap {
    /// The map of `entries`.
    pub(crate) fn of(entries: &BTreeMap<CellId, u8>) -> CellMap {
        let (Some((&lo, _)), Some((&hi, _))) = (entries.first_key_value(), entries.last_key_value()) else { return CellMap::default() };
        let (min_y, max_y) = entries.keys().fold((lo.y, lo.y), |(a, b), c| (a.min(c.y), b.max(c.y)));
        let range = CellRange { min: CellId { x: lo.x, y: min_y }, max: CellId { x: hi.x, y: max_y } };
        let mut made = 0;
        CellMap::default().replace(range, entries, &mut made)
    }

    /// This map with every cell of `range` taken out and `new` (cells inside `range`) put in,
    /// sharing every node over cells outside `range`; `made` counts the nodes visited.
    pub(crate) fn replace(&self, range: CellRange, new: &BTreeMap<CellId, u8>, made: &mut u64) -> CellMap {
        let new: Vec<(CellId, u8)> = new.iter().filter(|(c, _)| range.contains(**c)).map(|(c, v)| (*c, *v)).collect();
        // A root over the range and the old root.
        let fits = |sq: Square| sq.holds(range.min) && sq.holds(range.max);
        let mut sq = match &self.root {
            Some(r) => r.square(),
            None => {
                if new.is_empty() {
                    return CellMap::default();
                }
                Square { x0: range.min.x, y0: range.min.y, level: LEAF }
            }
        };
        let mut root = self.root.clone();
        let reaches = |sq: Square| sq.meets(&range);
        if !reaches(sq) && new.is_empty() {
            return self.clone();
        }
        while !fits(sq) {
            let Some(up) = sq.parent(&range) else { break };
            if let Some(r) = root.take() {
                let mut kids: [Option<Arc<Node>>; 4] = Default::default();
                if let Some(k) = kids.get_mut(up.quadrant_of(CellId { x: sq.x0, y: sq.y0 })) {
                    *k = Some(r);
                }
                root = Some(Arc::new(Node::inner(up, kids)));
            }
            sq = up;
        }
        CellMap { root: rebuild(root.as_ref(), sq, &range, new, made) }
    }

    pub(crate) fn get(&self, c: CellId) -> Option<u8> {
        let mut node = self.root.as_ref()?;
        if !node.square().holds(c) {
            return None;
        }
        loop {
            match &node.kids {
                Kids::Leaf(v) => return v.binary_search_by_key(&c, |e| e.0).ok().and_then(|i| v.get(i)).map(|e| e.1),
                Kids::Inner(k) => node = k.get(node.square().quadrant_of(c))?.as_ref()?,
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// How many cells hold `value`.
    pub(crate) fn count(&self, value: u8) -> u64 {
        self.root.as_ref().and_then(|r| r.counts.get(usize::from(value)).copied()).unwrap_or(0)
    }

    pub(crate) fn len(&self) -> u64 {
        self.root.as_ref().map_or(0, |r| r.counts.iter().sum())
    }

    /// Every cell with its value, in no particular order.
    pub(crate) fn visit(&self, out: &mut dyn FnMut(CellId, u8)) {
        if let Some(r) = &self.root {
            r.visit(out);
        }
    }

    /// Every cell with its value, in [`CellId`] order: a copy.
    pub(crate) fn sorted(&self) -> Vec<(CellId, u8)> {
        let mut out = Vec::new();
        self.visit(&mut |c, v| out.push((c, v)));
        out.sort_unstable();
        out
    }

    /// Each of its nodes, `(address, bytes)` of its allocation: maps that share nodes report the
    /// same addresses, so a holder that counts each once counts each once.
    pub(crate) fn visit_nodes(&self, visit: &mut dyn FnMut(usize, u64)) {
        if let Some(r) = &self.root {
            r.visit_nodes(visit);
        }
    }

    /// The bytes of its nodes, each counted whole (what it shares with another map too).
    pub(crate) fn heap_bytes(&self) -> u64 {
        self.root.as_ref().map_or(0, |r| r.bytes)
    }
}

impl PartialEq for CellMap {
    fn eq(&self, other: &Self) -> bool {
        match (&self.root, &other.root) {
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => true,
            _ => self.sorted() == other.sorted(),
        }
    }
}

impl Eq for CellMap {}

/// As an ordered map of its cells prints.
impl fmt::Debug for CellMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.sorted()).finish()
    }
}

/// A [`CellMap`] read as a set of its cells (every value 0).
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct CellSet(pub(crate) CellMap);

/// As an ordered set of its cells prints.
impl fmt::Debug for CellSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.sorted().into_iter().map(|e| e.0)).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map changed in one area is the map built afresh, shares every node away from the area,
    /// and reads what an ordered map reads.
    #[test]
    fn a_cell_map_replaced_in_an_area_is_the_map_built_afresh() {
        let mut seed = 7u64;
        let mut next = |m: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % m
        };
        let mut truth: BTreeMap<CellId, u8> = BTreeMap::new();
        for _ in 0..3_000 {
            truth.insert(CellId { x: next(2_000) as i64 - 1_000, y: next(400) as i64 - 9_000 }, next(6) as u8);
        }
        let mut map = CellMap::of(&truth);
        for round in 0..40 {
            let (x, y) = (next(2_400) as i64 - 1_200, next(500) as i64 - 9_050);
            let range = CellRange { min: CellId { x, y }, max: CellId { x: x + next(30) as i64, y: y + next(30) as i64 } };
            let mut new: BTreeMap<CellId, u8> = BTreeMap::new();
            for c in range.iter() {
                if next(3) == 0 {
                    new.insert(c, next(6) as u8);
                }
            }
            truth.retain(|c, _| !range.contains(*c));
            truth.extend(new.iter().map(|(c, v)| (*c, *v)));
            let mut made = 0;
            let next_map = map.replace(range, &new, &mut made);
            assert_eq!(next_map.sorted(), truth.iter().map(|(c, v)| (*c, *v)).collect::<Vec<_>>(), "round {round}");
            assert!(truth.keys().take(50).all(|c| next_map.get(*c) == truth.get(c).copied()));
            assert!((0..6).all(|v| next_map.count(v) == truth.values().filter(|&&x| x == v).count() as u64));
            assert!(made < 200, "round {round}: {made} nodes made for a change of {} cells", range.count().unwrap_or(0));
            assert_eq!(format!("{next_map:?}"), format!("{truth:?}"));
            map = next_map;
        }
        // A far cell is added and taken away again: the map grows its root and gives the same.
        let far = CellId { x: 1 << 40, y: -(1 << 41) };
        let mut made = 0;
        let grown = map.replace(CellRange { min: far, max: far }, &BTreeMap::from([(far, 2)]), &mut made);
        assert_eq!(grown.get(far), Some(2));
        assert_eq!(grown.replace(CellRange { min: far, max: far }, &BTreeMap::new(), &mut made).sorted(), map.sorted());
    }
}
