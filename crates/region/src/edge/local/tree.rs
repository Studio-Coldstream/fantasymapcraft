//! Reads down a stored ring's trees: a chunk by its place, the chunks near an area, a ray's crossings; cyclic runs of chunks.

use super::*;

/// The chunk at place `j` of `tree` and the spans before it: one descent.
pub(super) fn chunk_at(tree: &Arc<ChunkTree>, mut j: usize, nodes: &mut u64) -> Option<(Arc<OutlineChunk>, usize)> {
    let (mut node, mut spans) = (tree, 0usize);
    loop {
        *nodes += 1;
        match node.children() {
            TreeChildren::Items(items) => {
                spans += items.iter().take(j).map(|c| Item::sum(&**c).spans).sum::<usize>();
                return items.get(j).map(|c| (Arc::clone(c), spans));
            }
            TreeChildren::Nodes(kids) => {
                let mut found = None;
                for k in kids {
                    if j < k.len() {
                        found = Some(k);
                        break;
                    }
                    j -= k.len();
                    spans += k.sum().spans;
                }
                node = found?;
            }
        }
    }
}

pub(super) fn point(p: GridPoint) -> GridRect {
    GridRect::new(p, p)
}

/// Whether an edge of chunk `c` (between its points, and from its last to `next`) has bounds that,
/// grown by `by`, meet `area`: where its samples, and its emitted points within `by` of them, lie.
/// Edge by edge, so a long edge elsewhere in the chunk does not draw it in.
pub(super) fn chunk_meets(c: &OutlineChunk, next: GridPoint, area: GridRect, by: i64) -> bool {
    let pts = c.points();
    let last = pts.last().map(|&p| (p, next));
    pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).chain(last).any(|(a, b)| grow(GridRect::new(a, b), by).intersects(&area))
}

/// The places of the chunks of `tree` with an edge (the last running to the next chunk's first
/// vertex, the ring's after its last chunk) whose bounds grown by `by` meet `area`, in order: nodes
/// by their extent (points and the vertex after them), chunks edge by edge ([`chunk_meets`]).
pub(super) fn chunks_meeting(tree: &Arc<ChunkTree>, first: GridPoint, area: GridRect, by: i64, nodes: &mut u64, out: &mut Vec<usize>) {
    fn go(node: &Arc<ChunkTree>, at: usize, next: GridPoint, area: GridRect, by: i64, nodes: &mut u64, out: &mut Vec<usize>) {
        *nodes += 1;
        match node.children() {
            TreeChildren::Items(items) => {
                for (k, c) in items.iter().enumerate() {
                    let n = items.get(k + 1).and_then(|d| d.points().first().copied()).unwrap_or(next);
                    if grow(Item::sum(&**c).bounds.rect().union(point(n)), by).intersects(&area) && chunk_meets(c, n, area, by) {
                        *nodes += 1;
                        out.push(at + k);
                    }
                }
            }
            TreeChildren::Nodes(kids) => {
                let mut place = at;
                for (k, c) in kids.iter().enumerate() {
                    let n = kids.get(k + 1).map_or(next, |d| d.sum().first);
                    if grow(c.sum().bounds.rect().union(point(n)), by).intersects(&area) {
                        go(c, place, n, area, by, nodes, out);
                    }
                    place += c.len();
                }
            }
        }
    }
    if grow(tree.sum().bounds.rect(), by).intersects(&area) {
        go(tree, 0, first, area, by, nodes, out);
    }
}

/// The most tree nodes and chunks one ray may read down a ring's trees before it gives way to
/// another direction (P1b-O4c-b2, fix round 1): a ray that would cross a coast's distant teeth is
/// stopped and another taken, so the nesting check reads near its point, not along the coast.
pub(super) const RAY_READS: u64 = 4_096;

/// The direction of a ray, read as the quarter turn that takes it to `+x`. Containment does not
/// depend on the direction: the half-open crossing rule ([`toggle`]) counts even-odd containment
/// exactly for a point off the ring, and finds a point on it, from any of the four.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ray {
    East,
    North,
    West,
    South,
}

impl Ray {
    /// `p` turned so that this ray runs along `+x`.
    pub(super) fn turn(self, p: GridPoint) -> GridPoint {
        match self {
            Ray::East => p,
            Ray::North => GridPoint::new(p.y, p.x.saturating_neg()),
            Ray::West => GridPoint::new(p.x.saturating_neg(), p.y.saturating_neg()),
            Ray::South => GridPoint::new(p.y.saturating_neg(), p.x),
        }
    }

    fn rect(self, r: GridRect) -> GridRect {
        GridRect::new(self.turn(r.min()), self.turn(r.max()))
    }

    /// The four rays from `p`, the shortest way out of `bounds` first.
    pub(super) fn order(p: GridPoint, bounds: GridRect) -> [Ray; 4] {
        let away = |r: Ray| match r {
            Ray::East => i128::from(bounds.max().x) - i128::from(p.x),
            Ray::North => i128::from(bounds.max().y) - i128::from(p.y),
            Ray::West => i128::from(p.x) - i128::from(bounds.min().x),
            Ray::South => i128::from(p.y) - i128::from(bounds.min().y),
        };
        let mut all = [Ray::East, Ray::North, Ray::West, Ray::South];
        all.sort_by_key(|&r| away(r));
        all
    }
}

/// A ray that read more than its cap.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct TooFar;

/// What `parity` gives for the first of the four rays from `p` (the shortest way out of `bounds`
/// first) that reads within its cap; `None` when all four read too far.
pub(super) fn by_first_ray<T>(p: GridPoint, bounds: GridRect, mut parity: impl FnMut(Ray) -> Result<T, TooFar>) -> Option<T> {
    Ray::order(p, bounds).into_iter().find_map(|ray| parity(ray).ok())
}

/// Whether `ray` from `p` crosses the stored ring `tree` an odd number of times, counting the
/// edges `skip` leaves (`skip(c)`: leave all of chunk `c`'s edges, or its last only); `None` when
/// `p` lies on one. Reads the nodes and chunks whose extent meets the ray, at most `cap` of them
/// together ([`RAY_READS`]), each checked before it is read (#206).
pub(super) fn ray_parity(
    tree: &Arc<ChunkTree>,
    first: GridPoint,
    p: GridPoint,
    ray: Ray,
    skip: &dyn Fn(usize) -> (bool, bool),
    cap: u64,
    nodes: &mut u64,
) -> Result<Option<bool>, TooFar> {
    struct Walk<'s> {
        p: GridPoint,
        ray: Ray,
        skip: &'s dyn Fn(usize) -> (bool, bool),
        read: u64,
        cap: u64,
    }
    impl Walk<'_> {
        /// One more node or chunk read, within the cap.
        fn take(&mut self) -> Result<(), TooFar> {
            if self.read >= self.cap {
                return Err(TooFar);
            }
            self.read += 1;
            Ok(())
        }

        fn misses(&self, r: GridRect) -> bool {
            let r = self.ray.rect(r);
            r.max().y < self.p.y || r.min().y > self.p.y || r.max().x < self.p.x
        }

        fn toggle(&self, a: GridPoint, b: GridPoint) -> Option<bool> {
            toggle(self.ray.turn(a), self.ray.turn(b), self.p)
        }

        fn go(&mut self, node: &Arc<ChunkTree>, at: usize, next: GridPoint) -> Result<Option<bool>, TooFar> {
            self.take()?;
            let mut odd = false;
            match node.children() {
                TreeChildren::Items(items) => {
                    for (k, c) in items.iter().enumerate() {
                        let n = items.get(k + 1).and_then(|d| d.points().first().copied()).unwrap_or(next);
                        let (all, last) = (self.skip)(at + k);
                        if all || self.misses(Item::sum(&**c).bounds.rect().union(point(n))) {
                            continue;
                        }
                        self.take()?;
                        let pts = c.points();
                        for w in pts.windows(2) {
                            if let (Some(&a), Some(&b)) = (w.first(), w.get(1)) {
                                let Some(t) = self.toggle(a, b) else { return Ok(None) };
                                odd ^= t;
                            }
                        }
                        if !last && let Some(&a) = pts.last() {
                            let Some(t) = self.toggle(a, n) else { return Ok(None) };
                            odd ^= t;
                        }
                    }
                }
                TreeChildren::Nodes(kids) => {
                    let mut place = at;
                    for (k, c) in kids.iter().enumerate() {
                        let n = kids.get(k + 1).map_or(next, |d| d.sum().first);
                        if !self.misses(c.sum().bounds.rect().union(point(n))) {
                            match self.go(c, place, n)? {
                                Some(t) => odd ^= t,
                                None => return Ok(None),
                            }
                        }
                        place += c.len();
                    }
                }
            }
            Ok(Some(odd))
        }
    }
    let mut walk = Walk { p: ray.turn(p), ray, skip, read: 0, cap };
    let out = walk.go(tree, 0, first);
    *nodes += walk.read;
    out
}

/// A cyclic run of a ring's chunks: from `lo`, `len` of them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub(super) lo: usize,
    pub(super) len: usize,
}

impl Span {
    pub(super) fn holds(&self, j: usize, n: usize) -> bool {
        n > 0 && (j + n - self.lo) % n < self.len
    }
}

/// The maximal cyclic runs of the marked places of a ring of `n` chunks, in order of their start.
pub(super) fn spans_of(marked: &BTreeSet<usize>, n: usize) -> Vec<Span> {
    if marked.len() >= n {
        return vec![Span { lo: 0, len: n }];
    }
    let mut out: Vec<Span> = Vec::new();
    for &j in marked {
        match out.last_mut() {
            Some(s) if s.lo + s.len == j => s.len += 1,
            _ => out.push(Span { lo: j, len: 1 }),
        }
    }
    // A run through the ring's end joins the one at its start.
    if out.len() > 1
        && let (Some(first), Some(last)) = (out.first().copied(), out.last().copied())
        && first.lo == 0
        && last.lo + last.len == n
    {
        out.remove(0);
        if let Some(l) = out.last_mut() {
            l.len += first.len;
        }
    }
    out
}

/// Whether [`cells_along`]`(size, p, q, ..)` holds a cell of `block`: its recursion, leaving the
/// halves whose cells cannot meet the block (logarithmic in a long edge's length).
pub(super) fn cells_along_meets(size: CellSize, p: GridPoint, q: GridPoint, block: &CellRange) -> bool {
    let range = size.cells_of(grow(GridRect::new(p, q), 1));
    let meets = range.min.x <= block.max.x && block.min.x <= range.max.x && range.min.y <= block.max.y && block.min.y <= range.max.y;
    if !meets {
        return false;
    }
    let (wide, high) = (range.max.x.abs_diff(range.min.x), range.max.y.abs_diff(range.min.y));
    if wide.min(high) <= 1 || p.x.abs_diff(q.x).max(p.y.abs_diff(q.y)) <= 2 {
        return true;
    }
    let mid = |a: i64, b: i64| i64::try_from((i128::from(a) + i128::from(b)).div_euclid(2)).unwrap_or(a);
    let m = GridPoint::new(mid(p.x, q.x), mid(p.y, q.y));
    cells_along_meets(size, p, m, block) || cells_along_meets(size, m, q, block)
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_base::{Limits, ObjectId};
    use fantasymapcraft_brush_model::{Mode, Outline};
    use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};

    use super::{Ray, TooFar, by_first_ray, ray_parity};
    use crate::{RegionBudget, stack_apply};

    /// #206: a ray's cap counts the chunks it reads with the nodes, each checked before it is read.
    /// For each of the four rays from a point inside a ring of many chunks: the reads it takes
    /// uncapped (ending on a chunk), enough at exactly that cap, one short past it; and with every
    /// ray one short the nesting check finds none (all four exhausted), with the shortest the first.
    #[test]
    fn a_rays_cap_counts_its_chunks_and_all_four_rays_can_run_out() {
        // A square of 2,048 by 2,048 map units (32 cells a side) with zigzag sides, a vertex every
        // two units.
        let (side, step) = (2048 << 10, 2048);
        let zig = |i: i64| if i % 2 == 0 { 0 } else { 96 };
        let mut ring = Vec::new();
        ring.extend((0..side / step).map(|i| GridPoint::new(i * step, zig(i))));
        ring.extend((0..side / step).map(|i| GridPoint::new(side - zig(i), i * step)));
        ring.extend((0..side / step).map(|i| GridPoint::new(side - i * step, side - zig(i))));
        ring.extend((0..side / step).map(|i| GridPoint::new(zig(i), side - i * step)));
        let limits = Limits::default();
        let land = MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
        let outline = stack_apply(&Outline::empty(), &land, Mode::Add, ObjectId::from_raw(1).unwrap(), &limits, &RegionBudget::default()).unwrap().outline;
        let node = outline.ring_tree().items().next().unwrap();
        let (tree, first) = (node.chunk_tree(), node.view().first().unwrap());
        assert!(tree.len() > 16, "the ring is {} chunks", tree.len());
        // Off centre, so the four rays read differently far.
        let p = GridPoint::new(side / 3, side / 5);
        let bounds = GridRect::new(GridPoint::new(0, 0), GridPoint::new(side, side));
        let none = |_: usize| (false, false);
        let read = |ray: Ray, cap: u64| {
            let mut n = 0;
            (ray_parity(tree, first, p, ray, &none, cap, &mut n), n)
        };
        let mut needs = Vec::new();
        for ray in [Ray::East, Ray::North, Ray::West, Ray::South] {
            let (inside, n) = read(ray, u64::MAX);
            assert_eq!(inside, Ok(Some(true)), "{ray:?}");
            assert!(n >= 2, "{ray:?} read {n}");
            // Its last read a chunk: without that chunk, as many nodes are read.
            assert_eq!(read(ray, n), (Ok(Some(true)), n), "{ray:?} at its cap");
            assert_eq!(read(ray, n - 1).0, Err(TooFar), "{ray:?} one short");
            needs.push((ray, n));
        }
        let least = needs.iter().map(|&(_, n)| n).min().unwrap();
        let most = needs.iter().map(|&(_, n)| n).max().unwrap();
        let first_within = |cap: u64| by_first_ray(p, bounds, |ray| read(ray, cap).0.map(|_| ray));
        assert_eq!(first_within(least - 1), None, "all four rays one short still found");
        // Within every ray's needs, the shortest way out first; within the least, the first ray in
        // that order that needs no more.
        let order = Ray::order(p, bounds);
        assert_eq!(first_within(most), Some(order[0]));
        assert_eq!(first_within(least), order.into_iter().find(|r| needs.contains(&(*r, least))));
    }
}
