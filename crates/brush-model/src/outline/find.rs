//! Finding a place in an outline by its geometry, and reading near it, without reading the rest
//! (plan P1b-O4b): what turns a change found in a cell index (the region's own points) into the
//! rings and vertex places an [`super::OutlineEdit`] names.
//!
//! **Finding an edge** ([`Outline::find_edge`]). Every tree node keeps the bounding box of what
//! lies below it (`ChunkSum`, `RingSum`), so the rings and chunks that may hold a point are found
//! by going down only through the nodes whose boxes hold it; a chunk that may hold it is read.
//! What that reads depends on how the rings lie, not on their length alone: a node is read when
//! its box holds the point, so a winding coast whose higher nodes' boxes overlap is read more than a
//! straight one, and every ring whose box holds the point is read, as many as the rings nested
//! around it. Every node and vertex read is counted ([`FindWork`]); [`Outline::find_edges`] stops
//! at the cap its caller gives (`region`'s stack in the cells then goes through the whole outline).
//!
//! **Reading near a place**: a vertex or its spans by place (one descent), a polygon's outer ring
//! and the range of its holes (descents of the ring tree by its counts of outer rings), and the
//! sums of a run of a ring (twice its area, its ends) by one descent per end.

use std::sync::Arc;

use fantasymapcraft_geom::{GridPoint, GridRect};

use super::Outline;
use super::chunk::{Children, ChunkSum, Item, OutlineChunk, RingNode, RingSum, Tree};

/// What finding and reading read: tree nodes, and vertices of chunks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindWork {
    pub nodes: u64,
    pub vertices: u64,
}

impl FindWork {
    pub fn total(&self) -> u64 {
        self.nodes.saturating_add(self.vertices)
    }
}

fn one(s: &RingSum) -> usize {
    s.rings
}

fn outers(s: &RingSum) -> usize {
    s.outers
}

fn vertices(s: &ChunkSum) -> usize {
    s.vertices
}

/// The places in `tree`'s chunks of every vertex equal to `p`, from `offset` on, in order.
fn find_in_chunks(tree: &Arc<Tree<OutlineChunk>>, offset: usize, p: GridPoint, out: &mut Vec<usize>, work: &mut FindWork) {
    work.nodes += 1;
    if !tree.sum.may_hold(p) {
        return;
    }
    let mut at = offset;
    match &tree.children {
        Children::Items(v) => {
            for c in v {
                work.nodes += 1;
                if c.sum().may_hold(p) {
                    work.vertices += c.points().len() as u64;
                    out.extend(c.points().iter().enumerate().filter(|&(_, &q)| q == p).map(|(k, _)| at + k));
                }
                at += c.points().len();
            }
        }
        Children::Nodes(v) => {
            for n in v {
                find_in_chunks(n, at, p, out, work);
                at += n.sum.vertices;
            }
        }
    }
}

/// The rings `from..to` of `tree` (from `offset` on) whose boxes meet `rect`, by index.
fn holes_meeting_in(tree: &Tree<RingNode>, offset: usize, from: usize, to: usize, rect: GridRect, out: &mut Vec<usize>, work: &mut FindWork) {
    work.nodes += 1;
    let meets = |s: &RingSum| s.rings > 0 && s.bounds.meets(&rect);
    if offset + tree.len <= from || to <= offset || !meets(&tree.sum) {
        return;
    }
    let mut at = offset;
    match &tree.children {
        Children::Items(v) => {
            for r in v {
                work.nodes += 1;
                if (from..to).contains(&at) && meets(&r.sum()) {
                    out.push(at);
                }
                at += 1;
            }
        }
        Children::Nodes(v) => {
            for n in v {
                holes_meeting_in(n, at, from, to, rect, out, work);
                at += n.len;
            }
        }
    }
}

/// [`Outline::vertices_meeting`] below `tree`: each ring whose box meets `rect`, the vertices of its
/// chunks whose boxes meet it.
fn vertices_meeting_in(tree: &Tree<RingNode>, rect: GridRect, work: &mut FindWork) -> usize {
    work.nodes += 1;
    if tree.sum.rings == 0 || !tree.sum.bounds.meets(&rect) {
        return 0;
    }
    match &tree.children {
        Children::Items(v) => v.iter().map(|r| chunk_vertices_meeting(r.chunk_tree(), rect, work)).sum(),
        Children::Nodes(v) => v.iter().map(|n| vertices_meeting_in(n, rect, work)).sum(),
    }
}

/// The vertices of the chunks below `tree` whose boxes meet `rect`.
fn chunk_vertices_meeting(tree: &Tree<OutlineChunk>, rect: GridRect, work: &mut FindWork) -> usize {
    work.nodes += 1;
    if tree.sum.vertices == 0 || !tree.sum.bounds.meets(&rect) {
        return 0;
    }
    match &tree.children {
        Children::Items(v) => v
            .iter()
            .map(|c| {
                work.nodes += 1;
                let s = c.sum();
                if s.vertices > 0 && s.bounds.meets(&rect) { s.vertices } else { 0 }
            })
            .sum(),
        Children::Nodes(v) => v.iter().map(|n| chunk_vertices_meeting(n, rect, work)).sum(),
    }
}

/// The rings of `tree` (from `offset` on) whose boxes hold some of `points[which]`; for each, the
/// places `visit` finds in it, collected per point into `found`.
/// What [`rings_holding_many`] does at a ring that may hold some of the points: their places in it.
type RingVisit<'v> = dyn FnMut(&RingNode, &[usize], &mut FindWork) -> Vec<(usize, usize)> + 'v;

fn rings_holding_many(
    tree: &Tree<RingNode>,
    offset: usize,
    (points, limit): (&[GridPoint], u64),
    which: &[usize],
    visit: &mut RingVisit<'_>,
    found: &mut [Vec<(usize, usize)>],
    work: &mut FindWork,
) {
    if work.total() > limit {
        return;
    }
    work.nodes += 1;
    let held: Vec<usize> = which.iter().copied().filter(|&j| points.get(j).is_some_and(|&p| tree.sum.may_hold(p))).collect();
    if held.is_empty() {
        return;
    }
    let mut at = offset;
    match &tree.children {
        Children::Items(v) => {
            for r in v {
                work.nodes += 1;
                let here: Vec<usize> = held.iter().copied().filter(|&j| points.get(j).is_some_and(|&p| r.sum().may_hold(p))).collect();
                if !here.is_empty() {
                    for (j, place) in visit(r, &here, work) {
                        if let Some(list) = found.get_mut(j) {
                            list.push((at, place));
                        }
                    }
                }
                at += 1;
            }
        }
        Children::Nodes(v) => {
            for n in v {
                rings_holding_many(n, at, (points, limit), &held, visit, found, work);
                at += n.len;
            }
        }
    }
}

/// The places in `tree`'s chunks (from `offset` on) of every vertex equal to one of
/// `points[which]`, as (point, place).
fn find_many_in_chunks(
    tree: &Tree<OutlineChunk>,
    offset: usize,
    points: &[GridPoint],
    which: &[usize],
    out: &mut Vec<(usize, usize)>,
    limit: u64,
    work: &mut FindWork,
) {
    if work.total() > limit {
        return;
    }
    work.nodes += 1;
    let held: Vec<usize> = which.iter().copied().filter(|&j| points.get(j).is_some_and(|&p| tree.sum.may_hold(p))).collect();
    if held.is_empty() {
        return;
    }
    let mut at = offset;
    match &tree.children {
        Children::Items(v) => {
            for c in v {
                work.nodes += 1;
                let here: Vec<usize> = held.iter().copied().filter(|&j| points.get(j).is_some_and(|&p| c.sum().may_hold(p))).collect();
                if !here.is_empty() {
                    work.vertices += c.points().len() as u64;
                    for (k, q) in c.points().iter().enumerate() {
                        for &j in &here {
                            if points.get(j) == Some(q) {
                                out.push((j, at + k));
                            }
                        }
                    }
                }
                at += c.points().len();
            }
        }
        Children::Nodes(v) => {
            for n in v {
                find_many_in_chunks(n, at, points, &held, out, limit, work);
                at += n.sum.vertices;
            }
        }
    }
}

/// The rings of `tree` from `offset` on that may hold `p`, by index.
fn rings_holding<'a>(tree: &'a Arc<Tree<RingNode>>, offset: usize, p: GridPoint, out: &mut Vec<(usize, &'a Arc<RingNode>)>, work: &mut FindWork) {
    work.nodes += 1;
    if !tree.sum.may_hold(p) {
        return;
    }
    let mut at = offset;
    match &tree.children {
        Children::Items(v) => {
            for r in v {
                work.nodes += 1;
                if r.sum().may_hold(p) {
                    out.push((at, r));
                }
                at += 1;
            }
        }
        Children::Nodes(v) => {
            for n in v {
                rings_holding(n, at, p, out, work);
                at += n.len;
            }
        }
    }
}

/// Where each vertex's spans lie among a chunk's spans: the vertex's first span starts at it, and
/// the spans strictly along its edge follow, up to the next vertex's first (the last vertex's run
/// to the chunk's end). `None` when the spans do not follow the vertices so.
fn span_groups(c: &OutlineChunk) -> Option<Vec<std::ops::Range<usize>>> {
    let (points, spans) = (c.points(), c.spans());
    let mut out = Vec::with_capacity(points.len());
    let mut at = 0usize;
    for (i, &p) in points.iter().enumerate() {
        if spans.get(at).map(|s| s.from) != Some(p) {
            return None;
        }
        let begin = at;
        at += 1;
        match points.get(i + 1) {
            Some(&next) => {
                while spans.get(at).is_some_and(|s| s.from != next) {
                    at += 1;
                }
            }
            None => at = spans.len(),
        }
        out.push(begin..at);
    }
    Some(out)
}

/// Where the edge `a → b` crosses the ray from `p⁺` (`p` moved by `(ε, ε²)`) towards `+x`: `Some(1)`
/// when it does, `Some(0)` when it does not, `None` when it passes through `p` itself (the ray then
/// says nothing of the rings that touch there). Exact.
pub fn ray_crossing(a: GridPoint, b: GridPoint, p: GridPoint) -> Option<i64> {
    let ((ax, ay), (bx, by), (px, py)) = ((i128::from(a.x), i128::from(a.y)), (i128::from(b.x), i128::from(b.y)), (i128::from(p.x), i128::from(p.y)));
    if (ay <= py) == (by <= py) {
        // Along the row through `p`: through `p` itself when `p` lies on it.
        return if ay == py && by == py && ax.min(bx) <= px && px <= ax.max(bx) { None } else { Some(0) };
    }
    let dy = by - ay;
    // Where it crosses the row, against `px`, both times `|dy|`.
    let x = (ax * dy + (py - ay) * (bx - ax)) * dy.signum();
    match x.cmp(&(px * dy.abs())) {
        std::cmp::Ordering::Greater => Some(1),
        std::cmp::Ordering::Less => Some(0),
        std::cmp::Ordering::Equal => None,
    }
}

/// Whether a run with sums `s` may hold an edge that the ray from `p⁺` crosses: some vertex at or
/// above the row and some below it, and some to the right of `p`.
fn may_cross(s: &ChunkSum, p: GridPoint) -> bool {
    s.vertices > 0 && s.bounds.reaches_right_of(p)
}

/// The crossings of the ray from `p⁺` with the edges between the vertices of `tree`'s items
/// `from..to` (not the edge from the last back to the first): down through the nodes that may hold
/// one, the edges between two children from their sums. `None` when an edge passes through `p` or
/// a vertex is `p`.
fn crossings_in(tree: &Tree<OutlineChunk>, offset: usize, from: usize, to: usize, p: GridPoint, work: &mut FindWork) -> Option<i64> {
    work.nodes += 1;
    let end = offset + tree.sum.vertices;
    if to <= offset || end <= from {
        return Some(0);
    }
    let whole = from <= offset && end <= to;
    if whole && !may_cross(&tree.sum, p) {
        return Some(0);
    }
    let mut total = 0;
    let mut at = offset;
    // The last vertex before the child now read, if it lies in the range.
    let mut last: Option<GridPoint> = None;
    match &tree.children {
        Children::Items(v) => {
            for c in v {
                let n = c.points().len();
                let (a, b) = (from.max(at), to.min(at + n));
                if a < b {
                    let points = c.points().get(a - at..b - at)?;
                    if let (Some(l), Some(&f)) = (last, points.first()) {
                        total += ray_crossing(l, f, p)?;
                    }
                    let s = ChunkSum::of(points, 0);
                    if may_cross(&s, p) {
                        work.vertices += points.len() as u64;
                        if points.contains(&p) {
                            return None;
                        }
                        for w in points.windows(2) {
                            total += ray_crossing(*w.first()?, *w.get(1)?, p)?;
                        }
                    }
                    last = points.last().copied();
                } else {
                    last = None;
                }
                at += n;
            }
        }
        Children::Nodes(v) => {
            for n in v {
                let len = n.sum.vertices;
                let (a, b) = (from.max(at), to.min(at + len));
                if a < b {
                    let first = if a == at { Some(n.sum.first) } else { None };
                    if let (Some(l), Some(f)) = (last, first) {
                        total += ray_crossing(l, f, p)?;
                    }
                    total += crossings_in(n, at, from, to, p, work)?;
                    last = if b == at + len { Some(n.sum.last) } else { None };
                } else {
                    last = None;
                }
                at += len;
            }
        }
    }
    Some(total)
}

impl Outline {
    fn ring_node(&self, ring: usize, work: &mut FindWork) -> Option<&RingNode> {
        let tree = self.shared_index().ring_tree();
        work.nodes += tree.height() as u64;
        tree.find(ring, &one).map(|(r, ..)| &**r)
    }

    /// The ring (its index in [`Outline::rings`]' order) and the place in it of the vertex `a`
    /// from which the edge `a → b` leaves; `None` when the outline has no such edge. Reads only
    /// the nodes whose boxes hold `a` (see the [module](self) docs).
    pub fn find_edge(&self, a: GridPoint, b: GridPoint, work: &mut FindWork) -> Option<(usize, usize)> {
        let mut rings = Vec::new();
        rings_holding(self.shared_index().ring_tree(), 0, a, &mut rings, work);
        for (index, ring) in rings {
            let mut places = Vec::new();
            find_in_chunks(ring.chunk_tree(), 0, a, &mut places, work);
            for place in places {
                if self.vertex_in(ring, (place + 1) % ring.len().max(1), work) == Some(b) {
                    return Some((index, place));
                }
            }
        }
        None
    }

    /// [`Outline::find_edge`] for many edges at once, in one descent: a node is read once
    /// whatever number of the edges' first vertices its box holds, so the levels above where their
    /// paths part are read once. Each edge's ring and place, `None` for one the outline does not
    /// have; `None` for all of them once the reads pass `cap` (nodes and vertices, [`FindWork`]):
    /// rings whose boxes all hold the points (rings nested around them) are each read.
    pub fn find_edges(&self, edges: &[(GridPoint, GridPoint)], cap: u64, work: &mut FindWork) -> Option<Vec<Option<(usize, usize)>>> {
        let points: Vec<GridPoint> = edges.iter().map(|e| e.0).collect();
        let mut found: Vec<Vec<(usize, usize)>> = vec![Vec::new(); edges.len()];
        let all: Vec<usize> = (0..edges.len()).collect();
        let limit = work.total().saturating_add(cap);
        rings_holding_many(
            self.shared_index().ring_tree(),
            0,
            (&points, limit),
            &all,
            &mut |ring, which, work| {
                let mut places: Vec<(usize, usize)> = Vec::new();
                find_many_in_chunks(ring.chunk_tree(), 0, &points, which, &mut places, limit, work);
                places
            },
            &mut found,
            work,
        );
        if work.total() > limit {
            return None;
        }
        let mut out = Vec::with_capacity(edges.len());
        for (j, list) in found.into_iter().enumerate() {
            let b = edges.get(j).map(|e| e.1);
            out.push(match list.as_slice() {
                [] => None,
                // One place with this first vertex: the caller reads the run there and checks it.
                [one] => Some(*one),
                _ => list.into_iter().find(|&(ring, place)| {
                    let next = self.ring_node(ring, work).and_then(|r| self.vertex_in(r, (place + 1) % r.len().max(1), work));
                    next.is_some() && next == b
                }),
            });
        }
        Some(out)
    }

    fn vertex_in(&self, ring: &RingNode, place: usize, work: &mut FindWork) -> Option<GridPoint> {
        RingAt { node: ring }.vertex(place, work)
    }

    /// Ring `ring`, found once (one descent of the ring tree) and read through the handle as often
    /// as needed.
    pub fn ring_at(&self, ring: usize, work: &mut FindWork) -> Option<RingAt<'_>> {
        self.ring_node(ring, work).map(|node| RingAt { node })
    }

    /// The rings of `holes` (a polygon's, [`Outline::holes_of`]) whose boxes meet `rect`: down the
    /// ring tree through the nodes over them whose boxes meet it.
    pub fn holes_meeting(&self, holes: std::ops::Range<usize>, rect: GridRect, work: &mut FindWork) -> Vec<usize> {
        let mut out = Vec::new();
        holes_meeting_in(self.shared_index().ring_tree(), 0, holes.start, holes.end, rect, &mut out, work);
        out
    }

    /// The vertices of the chunks whose boxes meet `rect`, over every ring: down the ring tree and
    /// each ring's chunk tree through the nodes whose boxes meet it, so O(log n + chunks met) for a
    /// small `rect`. Boxes over-count (a chunk meets `rect` when its box does), never under-count:
    /// every vertex in `rect` is in a chunk counted. What a change in `rect` may read and rewrite
    /// (a deep edit's reservation, D146).
    pub fn vertices_meeting(&self, rect: GridRect, work: &mut FindWork) -> usize {
        vertices_meeting_in(self.shared_index().ring_tree(), rect, work)
    }

    /// The outer ring of the polygon ring `ring` belongs to (itself for an outer ring).
    pub fn outer_of(&self, ring: usize, work: &mut FindWork) -> Option<usize> {
        let tree = self.shared_index().ring_tree();
        work.nodes += 2 * tree.height() as u64;
        let before = tree.range_sum(0, ring + 1, &one, &|r: &RingNode, _, _| r.sum()).outers;
        tree.find(before.checked_sub(1)?, &outers).map(|(_, i, _)| i)
    }

    /// How many levels its tree over its rings has, and the tallest of its rings' trees over their
    /// chunks: what a descent costs (reads every ring: for reports and tests).
    pub fn tree_heights(&self) -> (usize, usize) {
        let rings = self.shared_index().ring_tree();
        (rings.height(), rings.items().map(|r| r.chunk_tree().height()).max().unwrap_or(0))
    }

    /// The holes of the polygon whose outer ring is `outer`: the rings after it up to the next
    /// outer ring.
    pub fn holes_of(&self, outer: usize, work: &mut FindWork) -> std::ops::Range<usize> {
        let tree = self.shared_index().ring_tree();
        work.nodes += 2 * tree.height() as u64;
        let rank = tree.range_sum(0, outer, &one, &|r: &RingNode, _, _| r.sum()).outers;
        let end = tree.find(rank + 1, &outers).map_or(tree.len, |(_, i, _)| i);
        outer + 1..end.max(outer + 1)
    }
}

/// One ring of an outline, found ([`Outline::ring_at`]): its vertices, runs and sums read by
/// descents of its own chunk tree, each counted.
#[derive(Clone, Copy)]
pub struct RingAt<'a> {
    node: &'a RingNode,
}

impl RingAt<'_> {
    pub fn len(&self) -> usize {
        self.node.len()
    }

    pub fn is_empty(&self) -> bool {
        self.node.is_empty()
    }

    pub fn is_outer(&self) -> bool {
        self.node.is_outer()
    }

    /// The sum of all its vertices (no descent): their ends, box, and twice the area of the edges
    /// between them (not the closing edge).
    pub fn sum(&self) -> ChunkSum {
        self.node.chunk_tree().sum
    }

    /// Vertex `place`: one descent.
    pub fn vertex(&self, place: usize, work: &mut FindWork) -> Option<GridPoint> {
        let tree = self.node.chunk_tree();
        work.nodes += tree.height() as u64;
        let (c, _, start) = tree.find(place, &vertices)?;
        c.points().get(place - start).copied()
    }

    /// The vertices `from .. from + len` (on past its last vertex to its first), each with the
    /// spans of the edge that leaves it: one descent, then the chunks in order.
    pub fn run(&self, from: usize, len: usize, work: &mut FindWork) -> Option<Vec<(GridPoint, Vec<super::OwnerSpan>)>> {
        let n = self.len();
        if len > n || from >= n {
            return None;
        }
        let tree = self.node.chunk_tree();
        work.nodes += tree.height() as u64;
        let (_, index, start) = tree.find(from, &vertices)?;
        let mut out = Vec::with_capacity(len);
        let mut skip = from - start;
        let mut items = tree.items_from(index);
        let mut wrapped = false;
        while out.len() < len {
            let Some(c) = items.next() else {
                if wrapped {
                    return None;
                }
                wrapped = true;
                items = tree.items();
                continue;
            };
            work.nodes += 1;
            work.vertices += c.points().len() as u64;
            let groups = span_groups(c)?;
            for (p, range) in c.points().iter().zip(groups).skip(skip) {
                if out.len() == len {
                    break;
                }
                out.push((*p, c.spans().get(range)?.to_vec()));
            }
            skip = 0;
        }
        Some(out)
    }

    /// How many edges between the vertices `from .. from + len` (on past its last vertex to its
    /// first) the ray from `p⁺` towards `+x` crosses: reads only the tree nodes whose boxes reach
    /// the ray's row to the right of `p`, and the edges between their children by their sums.
    /// `None` when an edge passes through `p` or a vertex is `p`.
    pub fn crossings(&self, from: usize, len: usize, p: GridPoint, work: &mut FindWork) -> Option<i64> {
        let n = self.len();
        if len > n || from >= n.max(1) {
            return None;
        }
        let tree = self.node.chunk_tree();
        if from + len <= n {
            return crossings_in(tree, 0, from, from + len, p, work);
        }
        // On past the last vertex: the two parts, and the edge from the last vertex to the first.
        let head = crossings_in(tree, 0, from, n, p, work)?;
        let tail = crossings_in(tree, 0, 0, from + len - n, p, work)?;
        Some(head + tail + ray_crossing(tree.sum.last, tree.sum.first, p)?)
    }

    /// The sum of the vertices `from .. from + len` (on past its last vertex to its first): their
    /// count, ends, twice the area of the edges between them, and their box. One descent per end of
    /// each part.
    pub fn run_sum(&self, from: usize, len: usize, work: &mut FindWork) -> Option<ChunkSum> {
        let n = self.len();
        if len > n || from >= n.max(1) {
            return None;
        }
        let tree = self.node.chunk_tree();
        let read = std::cell::Cell::new(0u64);
        let part = |a: usize, b: usize, work: &mut FindWork| {
            work.nodes += 2 * tree.height() as u64;
            tree.range_sum(a, b, &vertices, &|c: &OutlineChunk, x, y| {
                read.set(read.get() + (y - x) as u64);
                ChunkSum::of(c.points().get(x..y).unwrap_or(&[]), 0)
            })
        };
        let head = part(from, (from + len).min(n), work);
        let tail = if from + len > n { part(0, from + len - n, work) } else { ChunkSum::default() };
        work.vertices += read.get();
        Some(OutlineChunk::join(head, tail))
    }
}
