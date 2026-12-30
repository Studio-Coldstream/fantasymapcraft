//! Where an edit changed what an adapting fill reads, and reading it there only (R5 AD1c): the
//! dirty bounds the windowed re-derivation (`scatter::rederive_within`) starts from, and the
//! shapes it reads for each of its windows.
//!
//! **Dirty bounds**, each a bound outside which the old and the new shape are the same point set,
//! boundary and inside, which is all `scatter` reads (windings and distances):
//!
//! - **A painted region's outline, by chunks** ([`painted`]). Two versions of an outline share
//!   every chunk and tree node an edit did not reach (P1b-O3), and a node both hold holds the same
//!   vertices and so the same edges between them, once in each (a version holding one twice is
//!   refused by the comparison, and the region's whole bounds are used). The edges only one
//!   version has are therefore those of its own chunks, and the edges that join two runs (the
//!   last vertex of one, the first of the next). Cut each changed ring at the runs both share:
//!   what lies between two shared runs is a path from the end of the first to the start of the
//!   next (a ring with no shared run is a closed path of its own). The old paths less the new ones
//!   form a cycle (both versions are cycles, and the shared runs cancel), so the paths joined at
//!   their ends (a union of the paths that share an end point) are cycles too, each lying in its
//!   bounding box, and a cycle in a box winds around no point outside it. So outside those boxes
//!   every point is inside the old region exactly when it is inside the new one, and every edge
//!   is in both (here the edges are the same, too). A join of two shared runs that both versions
//!   have, between the same two points, is one edge of each and cancels; it is left out. The paths
//!   and joins become boxes in [`boxes`].
//! - **A route's band, whole, by design.** `lines` builds a band as the union of a rectangle per
//!   segment and a disc per step, in one boolean. Its snap rounding splits edges where they cross
//!   and widens its radius between rounds, so a change at one piece can move the cuts of pieces
//!   whose boxes it never meets, through a chain of others; nothing here bounds that chain. So a
//!   route, like everything below, takes its whole old and new bounds: its steps' box grown by
//!   its width and room for the discs' flattening. That needs only that the boolean's result lies
//!   in its inputs' box (each vertex an input's, or a crossing of their edges rounded to the grid),
//!   not how far its rounding reaches. A bounded interaction closure of the boolean would let a
//!   route be windowed by its segments again (open point for `geom`'s work, #271).
//! - **A Battle map's walls, those near the fill** (`sources::near_of`: its bounds and as far round as a footprint can
//!   be read). The walls near it are united alone, for the whole fill as for a window, so what is farther is no cause at
//!   all: in a dungeon with a fill in each room an edit costs the rooms about it. When one of them changed, the bounds of
//!   all of them, old and new.
//! - **The symbols others placed** ([`super::stands`]), each alone: the old and the new box of the ground of each that came,
//!   went or keeps other ground clear. They are no union, so one changes nothing outside its own boxes. The plan compares
//!   them itself, against the map as it was before the edit, as earlier dependents of the step (a town's houses) move them.
//! - **Everything else**, whole: a route (above), a river (its recipe couples its whole length:
//!   the reach is scaled by the widest bend, the progress to the last step), a realm's intent, a
//!   fill's area, an object added or taken away, and land made of more than one region or cut to
//!   a bound source (the union and the intersection round where edges cross, anywhere along
//!   them): the old bounds and the new. A bounded region lies in its bounding box, so outside both boxes it
//!   is in neither.
//!
//! **Reading for a window** ([`Reader`]): each shape is read as `scatter::Clip` reads it, exact
//! inside the window. A painted region is read by its chunks: rings and nodes whose boxes do not
//! come near the window are passed over, read only for the edges the window's ray crosses
//! (none, for a box the ray misses), so what is read follows the window, not the coast. Land made
//! of one region, with no bound source, is that region as it is: the union of one canonical
//! region is the region itself. Other shapes are built as the whole fill builds them, then read.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Message, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_brush_model::outline::{Item, RingRun, Tree, TreeChildren};
use fantasymapcraft_brush_model::{Outline, outline::OutlineChunk};
use fantasymapcraft_doc::{LineShape, Map, PaintedKind, Payload, SourceRole};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_scatter::{Clip, Shapes, Stand, Stretch};

use super::Clearance;
use super::sources::{Cause, GroundPlan, Meter, Outlined, metered_area};

pub(crate) fn grown(r: GridRect, by: i64) -> GridRect {
    GridRect::new(
        GridPoint::new(r.min().x.saturating_sub(by), r.min().y.saturating_sub(by)),
        GridPoint::new(r.max().x.saturating_add(by), r.max().y.saturating_add(by)),
    )
}

/// The places within a distance of a path, a little more, on squares: what a stroke's symbols may stand on.
#[derive(Debug)]
pub(crate) struct Beside {
    /// The box about them all.
    pub all: GridRect,
    side: i64,
    across: usize,
    marked: Vec<bool>,
}

impl Beside {
    /// Those within `by` quanta of `path`; `None` for a path of no point.
    pub(crate) fn new(path: &[GridPoint], by: i64) -> Option<Beside> {
        /// How many squares the box is parted in at most, each way.
        const PARTS: i64 = 256;
        let all = grown(GridRect::bounding(path.iter().copied())?, by);
        let (w, h) = (all.max().x.saturating_sub(all.min().x), all.max().y.saturating_sub(all.min().y));
        let side = by.max(w / PARTS + 1).max(h / PARTS + 1).max(1);
        let across = usize::try_from(w / side + 1).ok()?;
        let down = usize::try_from(h / side + 1).ok()?;
        let mut out = Beside { all, side, across, marked: vec![false; across.checked_mul(down)?] };
        let mut mark = |a: GridPoint, b: GridPoint| {
            // A long piece in parts no longer than a square, so a slanting one marks what is beside it alone.
            let long = (b.x - a.x).abs().max((b.y - a.y).abs());
            let parts = long / side + 1;
            let at = |k: i64| {
                let part = |a: i64, b: i64| a + (i128::from(b - a) * i128::from(k) / i128::from(parts)) as i64;
                GridPoint::new(part(a.x, b.x), part(a.y, b.y))
            };
            for k in 0..parts {
                let [x0, y0, x1, y1] = out.squares(grown(GridRect::new(at(k), at(k + 1)), by.saturating_add(1)));
                for y in y0..=y1 {
                    let row = y * out.across;
                    out.marked.iter_mut().take(row + x1 + 1).skip(row + x0).for_each(|m| *m = true);
                }
            }
        };
        match path {
            [one] => mark(*one, *one),
            _ => path.windows(2).for_each(|w| mark(w[0], w[1])),
        }
        Some(out)
    }

    /// The squares `r` reaches, first and last each way.
    fn squares(&self, r: GridRect) -> [usize; 4] {
        let at = |v: i64, from: i64, most: usize| usize::try_from(v.saturating_sub(from).max(0) / self.side).unwrap_or(most).min(most);
        let (o, right, last) = (self.all.min(), self.across.saturating_sub(1), (self.marked.len() / self.across.max(1)).saturating_sub(1));
        [at(r.min().x, o.x, right), at(r.min().y, o.y, last), at(r.max().x, o.x, right), at(r.max().y, o.y, last)]
    }

    /// Whether any of `r` may be among them.
    pub(crate) fn meets(&self, r: GridRect) -> bool {
        if !self.all.intersects(&r) {
            return false;
        }
        let [x0, y0, x1, y1] = self.squares(r);
        (y0..=y1).any(|y| self.marked.iter().take(y * self.across + x1 + 1).skip(y * self.across + x0).any(|m| *m))
    }
}

/// A path between two runs both versions share, or a closed one: its ends and its box.
struct Path {
    ends: Option<(GridPoint, GridPoint)>,
    bounds: GridRect,
}

/// The dirty bounds of a painted outline edited from `old` to `new` (see the [module](self)
/// docs), what was read added to `work`; `None` when the versions cannot be compared.
pub(crate) fn painted(old: &Outline, new: &Outline, work: &mut u64) -> Option<Vec<GridRect>> {
    let mut cw = fantasymapcraft_brush_model::outline::CompareWork::default();
    let cmp = new.compare(old, &mut cw)?;
    let mut sides: [Vec<Vec<Run>>; 2] = [Vec::new(), Vec::new()];
    for (side, rings) in [cmp.older_rings(), cmp.newer_rings()].into_iter().enumerate() {
        for ring in rings {
            let runs = cmp.runs(ring, &mut cw);
            let ring_runs = if runs.iter().any(|r| matches!(r, RingRun::Shared(_))) {
                runs.iter()
                    .map(|r| Run { shared: matches!(r, RingRun::Shared(_)), first: r.sum().first, last: r.sum().last, bounds: r.sum().bounds.rect() })
                    .collect()
            } else {
                // No run both hold: the ring is one closed path.
                let s = ring.sum();
                vec![Run { shared: false, first: GridPoint::default(), last: GridPoint::default(), bounds: s.bounds.rect() }]
            };
            if let Some(v) = sides.get_mut(side) {
                v.push(ring_runs);
            }
        }
    }
    *work = work.saturating_add(cw.nodes);
    Some(boxes(&sides))
}

/// One run of a changed ring, as [`boxes`] reads it: whether both versions hold it, its first and
/// last vertices, and the box of its vertices.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Run {
    pub(crate) shared: bool,
    pub(crate) first: GridPoint,
    pub(crate) last: GridPoint,
    pub(crate) bounds: GridRect,
}

/// The dirty boxes of the changed rings of two versions (`[older, newer]`), each ring as its runs
/// in order (see the [module](self) docs): the paths between shared runs, the joins of two shared
/// runs that only one version has, joined at their ends, each union's box.
pub(crate) fn boxes(sides: &[Vec<Vec<Run>>; 2]) -> Vec<GridRect> {
    let mut paths: Vec<Path> = Vec::new();
    // Joins of two shared runs, by version, to cancel those both have.
    let mut joins: [BTreeMap<(GridPoint, GridPoint), usize>; 2] = [BTreeMap::new(), BTreeMap::new()];
    for (side, rings) in sides.iter().enumerate() {
        for runs in rings {
            let Some(first) = runs.iter().position(|r| r.shared) else {
                let b = runs.iter().skip(1).fold(runs.first().map(|r| r.bounds), |acc, r| acc.map(|a| a.union(r.bounds)));
                paths.extend(b.map(|bounds| Path { ends: None, bounds }));
                continue;
            };
            let n = runs.len();
            // From the first shared run round the ring.
            let at = |i: usize| runs.get((first + i) % n);
            let mut i = 0;
            while i < n {
                let Some(r) = at(i) else { break };
                match at(i + 1) {
                    Some(nx) if nx.shared => {
                        if let Some(j) = joins.get_mut(side) {
                            *j.entry((r.last, nx.first)).or_default() += 1;
                        }
                        i += 1;
                    }
                    _ => {
                        // Own chunks up to the next shared run.
                        let start = r.last;
                        let mut bounds = GridRect::new(start, start);
                        let mut k = i + 1;
                        while let Some(o) = at(k).filter(|o| !o.shared) {
                            bounds = bounds.union(o.bounds);
                            k += 1;
                        }
                        let end = at(k).map_or(start, |s| s.first);
                        bounds = bounds.including(end);
                        paths.push(Path { ends: Some((start, end)), bounds });
                        i = k;
                    }
                }
            }
        }
    }
    // Joins both versions have cancel; the others are paths of one edge.
    let [old_joins, new_joins] = joins;
    let mut all: BTreeMap<(GridPoint, GridPoint), (usize, usize)> = BTreeMap::new();
    for (e, n) in old_joins {
        all.entry(e).or_default().0 += n;
    }
    for (e, n) in new_joins {
        all.entry(e).or_default().1 += n;
    }
    for ((a, b), (o, w)) in all {
        for _ in 0..o.abs_diff(w) {
            paths.push(Path { ends: Some((a, b)), bounds: GridRect::new(a, b) });
        }
    }
    // Paths joined at their ends: a union of those that share an end point.
    let mut parent: Vec<usize> = (0..paths.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while let Some(&p) = parent.get(i) {
            if p == i {
                break;
            }
            let up = parent.get(p).copied().unwrap_or(p);
            if let Some(x) = parent.get_mut(i) {
                *x = up;
            }
            i = p;
        }
        i
    }
    let mut by_end: BTreeMap<GridPoint, usize> = BTreeMap::new();
    for (i, p) in paths.iter().enumerate() {
        let Some((a, b)) = p.ends else { continue };
        for e in [a, b] {
            match by_end.get(&e) {
                Some(&j) => {
                    let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                    if let Some(x) = parent.get_mut(ri) {
                        *x = rj;
                    }
                }
                None => {
                    by_end.insert(e, i);
                }
            }
        }
    }
    let mut boxes: BTreeMap<usize, GridRect> = BTreeMap::new();
    for i in 0..paths.len() {
        let r = root(&mut parent, i);
        if let Some(p) = paths.get(i) {
            boxes.entry(r).and_modify(|b| *b = b.union(p.bounds)).or_insert(p.bounds);
        }
    }
    boxes.into_values().collect()
}

/// The vertices and nodes a chunked read looked at.
fn charge(meter: &mut dyn Meter, units: usize) -> Result<(), ToolError> {
    meter.charge(units)
}

/// The crossings of the ray with the edges between the vertices below `tree` (not the edge
/// leaving its last vertex), reading only what may cross it.
fn crossings(tree: &Tree<OutlineChunk>, clip: &Clip, meter: &mut dyn Meter, read: &mut u64) -> Result<i64, ToolError> {
    charge(meter, 1)?;
    if tree.is_empty() || !clip.ray_meets(tree.sum().bounds.rect()) {
        return Ok(0);
    }
    let mut total = 0;
    match tree.children() {
        TreeChildren::Nodes(nodes) => {
            for (i, n) in nodes.iter().enumerate() {
                total += crossings(n, clip, meter, read)?;
                if let Some(next) = nodes.get(i + 1) {
                    total += clip.crossing(n.sum().last, next.sum().first);
                }
            }
        }
        TreeChildren::Items(chunks) => {
            for (i, c) in chunks.iter().enumerate() {
                total += chunk_crossings(c, clip, meter, read)?;
                if let Some(next) = chunks.get(i + 1) {
                    total += clip.crossing(c.sum().last, next.sum().first);
                }
            }
        }
    }
    Ok(total)
}

fn chunk_crossings(c: &OutlineChunk, clip: &Clip, meter: &mut dyn Meter, read: &mut u64) -> Result<i64, ToolError> {
    if !clip.ray_meets(c.sum().bounds.rect()) {
        return Ok(0);
    }
    let p = c.points();
    charge(meter, p.len())?;
    *read = read.saturating_add(p.len() as u64);
    Ok(p.windows(2).map(|w| clip.crossing(w[0], w[1])).sum())
}

/// Adds an away run from `first` to `last` with `inside` crossings to `out`, joined to an away
/// stretch before it when the edge between them does not meet the window.
fn away(out: &mut Vec<Stretch>, clip: &Clip, first: GridPoint, last: GridPoint, inside: i64) {
    if let Some(Stretch::Away { last: prev, crossings, .. }) = out.last_mut()
        && !clip.keeps_edge(*prev, first)
    {
        *crossings += clip.crossing(*prev, first) + inside;
        *prev = last;
        return;
    }
    out.push(Stretch::Away { first, last, crossings: inside });
}

/// `tree`'s vertices as stretches for `clip`, in order.
fn stretches(tree: &Tree<OutlineChunk>, clip: &Clip, out: &mut Vec<Stretch>, meter: &mut dyn Meter, read: &mut u64) -> Result<(), ToolError> {
    charge(meter, 1)?;
    let sum = tree.sum();
    if sum.vertices == 0 {
        return Ok(());
    }
    if !clip.keeps(sum.bounds.rect()) {
        let inside = crossings(tree, clip, meter, read)?;
        away(out, clip, sum.first, sum.last, inside);
        return Ok(());
    }
    match tree.children() {
        TreeChildren::Nodes(nodes) => {
            for n in nodes {
                stretches(n, clip, out, meter, read)?;
            }
        }
        TreeChildren::Items(chunks) => {
            for c in chunks {
                let s = c.sum();
                if clip.keeps(s.bounds.rect()) {
                    charge(meter, c.points().len())?;
                    *read = read.saturating_add(c.points().len() as u64);
                    match out.last_mut() {
                        Some(Stretch::Kept(p)) => p.extend_from_slice(c.points()),
                        _ => out.push(Stretch::Kept(c.points().to_vec())),
                    }
                } else {
                    let inside = chunk_crossings(c, clip, meter, read)?;
                    away(out, clip, s.first, s.last, inside);
                }
            }
        }
    }
    Ok(())
}

/// `outline`'s region read for `clip` by its chunks: its loops (see the [module](self) docs),
/// the vertices read added to `read`.
pub(crate) fn outline(outline: &Outline, clip: &Clip, meter: &mut dyn Meter, read: &mut u64) -> Result<Vec<Vec<GridPoint>>, ToolError> {
    let mut out = Vec::new();
    let mut nodes = vec![outline.ring_tree()];
    while let Some(t) = nodes.pop() {
        charge(meter, 1)?;
        let b = t.sum().bounds.rect();
        if t.is_empty() || !(clip.keeps(b) || clip.ray_meets(b)) {
            continue;
        }
        match t.children() {
            TreeChildren::Nodes(n) => nodes.extend(n.iter().rev()),
            TreeChildren::Items(rings) => {
                for ring in rings {
                    let tree = ring.chunk_tree();
                    let s = tree.sum();
                    if s.vertices == 0 {
                        continue;
                    }
                    if !clip.keeps(s.bounds.rect()) {
                        // Wholly away: it winds around the whole window, or not at all.
                        if clip.ray_meets(s.bounds.rect()) {
                            let w = crossings(tree, clip, meter, read)? + clip.crossing(s.last, s.first);
                            out.extend(clip.around(w));
                        }
                        continue;
                    }
                    let mut parts = Vec::new();
                    stretches(tree, clip, &mut parts, meter, read)?;
                    out.extend(clip.ring(&parts));
                }
            }
        }
    }
    Ok(out)
}

/// What a thing kept off is in a window: closed loops, and its edges swept.
type Read = (Vec<Vec<GridPoint>>, Vec<Vec<GridPoint>>);

fn comes_into(hull: &[GridPoint], window: GridRect) -> bool {
    GridRect::bounding(hull.iter().copied()).is_some_and(|b| b.intersects(&window))
}

/// A shape built whole, read for `clip`.
fn whole(shape: &MultiPolygon, clip: &Clip, meter: &mut dyn Meter, read: &mut u64) -> Result<Vec<Vec<GridPoint>>, ToolError> {
    let n: usize = shape.rings().map(|r| r.points().len()).sum();
    charge(meter, n)?;
    *read = read.saturating_add(n as u64);
    Ok(shape.rings().filter_map(|r| clip.points(r.points())).collect())
}

/// What a fill reads, read window by window ([`Reader::read`]), with what each window held, to say
/// why a symbol kept by hand stands where the fill places none.
pub(crate) struct Reader<'a> {
    map: &'a Map,
    plan: &'a GroundPlan,
    /// The land, built whole once, when it is a union or cut to a bound source.
    land: Option<Option<MultiPolygon>>,
    /// Rivers, routes and other shapes built whole, once each.
    built: BTreeMap<ObjectId, MultiPolygon>,
    /// How far the fill's symbols are drawn, and the routes it keeps off swept by it, once each.
    clear: Clearance,
    swept: BTreeMap<ObjectId, MultiPolygon>,
    /// For a fill whose symbols keep off by their outlines, what it keeps off but painted regions, and their edges swept, once each.
    outlined: BTreeMap<ObjectId, (Vec<MultiPolygon>, Vec<Vec<GridPoint>>)>,
    /// The ground of the symbols it keeps off, each with its box.
    stands: Vec<(GridRect, Stand)>,
    /// The closed ground it keeps off, once it is made.
    closed: Option<Vec<(Cause, MultiPolygon)>>,
    /// Vertices read.
    pub(crate) read: u64,
    /// Each window read, with its shapes and what each shape kept off is.
    pub(crate) windows: Vec<(GridRect, Shapes, Vec<Cause>)>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(map: &'a Map, plan: &'a GroundPlan, clear: Clearance, stands: Vec<super::stands::Stand>) -> Self {
        let stands = stands.into_iter().filter_map(|s| Some((s.takes.bounds()?, s.takes))).collect();
        Reader {
            map,
            plan,
            land: None,
            built: BTreeMap::new(),
            clear,
            swept: BTreeMap::new(),
            outlined: BTreeMap::new(),
            stands,
            closed: None,
            read: 0,
            windows: Vec::new(),
        }
    }

    /// What `id`, kept off by symbols' outlines (`way`), is in `clip`, and those of its edges that come into `window`, swept.
    fn outlined(&mut self, id: ObjectId, way: &Outlined, (window, clip): (GridRect, &Clip), meter: &mut dyn Meter) -> Result<Read, ToolError> {
        let rooms = self.plan.rooms;
        if self.painted(id).is_some() {
            // By its chunks alone, each edge as it is whichever window it is read for.
            let by = rooms.sweep(self.map, id, &way.by);
            let loops = self.object(id, &Clip::new(grown(window, by.far())), meter)?;
            let swept = way.edges(&loops, &by, window, meter)?;
            return Ok((loops, swept));
        }
        if !self.outlined.contains_key(&id) {
            let kept = way.area(self.map, id, (self.plan.near, rooms), meter)?;
            self.outlined.insert(id, kept);
        }
        let Some((areas, swept)) = self.outlined.get(&id) else { return Ok((Vec::new(), Vec::new())) };
        let mut loops = Vec::new();
        for area in areas {
            loops.extend(whole(area, clip, meter, &mut self.read)?);
        }
        charge(meter, swept.len())?;
        Ok((loops, swept.iter().filter(|hull| comes_into(hull, window)).cloned().collect()))
    }

    /// What `id`, kept off, is in `clip`: a route, or water, swept as [`super::sources::avoided_area`] sweeps
    /// it, anything else as [`Self::object`] reads it.
    fn avoided(&mut self, id: ObjectId, clip: &Clip, meter: &mut dyn Meter) -> Result<Vec<Vec<GridPoint>>, ToolError> {
        if self.painted(id).is_some() && !self.plan.rooms.sweeps(self.map, id) {
            return self.object(id, clip, meter);
        }
        if !self.swept.contains_key(&id) {
            let a = super::sources::avoided_area(self.map, id, (self.clear, self.plan.rooms), self.plan.near, meter)?;
            self.swept.insert(id, a);
        }
        let Some(shape) = self.swept.get(&id) else { return Ok(Vec::new()) };
        whole(shape, clip, meter, &mut self.read)
    }

    fn painted(&self, id: ObjectId) -> Option<&'a Outline> {
        match self.map.object(id).map(|o| o.payload()) {
            Some(Payload::Painted { kind: PaintedKind::Region, painted }) => Some(&painted.outline),
            _ => None,
        }
    }

    fn object(&mut self, id: ObjectId, clip: &Clip, meter: &mut dyn Meter) -> Result<Vec<Vec<GridPoint>>, ToolError> {
        if let Some(o) = self.painted(id) {
            return outline(o, clip, meter, &mut self.read);
        }
        if !self.built.contains_key(&id) {
            let a = metered_area(self.map, id, meter)?;
            self.built.insert(id, a);
        }
        let Some(shape) = self.built.get(&id) else { return Ok(Vec::new()) };
        whole(shape, clip, meter, &mut self.read)
    }

    /// The mask for window `window` (see the [module](self) docs).
    pub(crate) fn read(&mut self, window: GridRect, meter: &mut dyn Meter) -> Result<Shapes, ToolError> {
        let clip = Clip::new(window);
        let plan = self.plan;
        let bound = plan.read.iter().any(|(role, _, _)| *role == SourceRole::Bound);
        let land = if !plan.keep_on_land && !bound {
            None
        } else if plan.keep_on_land && !bound && plan.land_ids.len() == 1 && plan.land_ids.first().and_then(|&i| self.painted(i)).is_some() {
            let id = plan.land_ids.first().copied().ok_or_else(|| ToolError::Failed(Message::new("No land to read.")))?;
            Some(self.object(id, &clip, meter)?)
        } else {
            if self.land.is_none() {
                self.land = Some(plan.land(self.map, meter)?);
            }
            match self.land.as_ref().and_then(Option::as_ref) {
                Some(l) => Some(whole(l, &clip, meter, &mut self.read)?),
                None => None,
            }
        };
        let mut avoid = Vec::new();
        let mut causes = Vec::new();
        let mut hulls = Vec::new();
        let way = plan.outlined.as_ref();
        if let Some(way) = way.filter(|_| land.is_some()) {
            let by = way.feet();
            let lines = match (self.land.as_ref(), plan.land_ids.first()) {
                (Some(whole), _) => whole.iter().flat_map(MultiPolygon::rings).map(|r| r.points().to_vec()).collect(),
                (None, Some(&id)) => self.object(id, &Clip::new(grown(window, by.far())), meter)?,
                (None, None) => Vec::new(),
            };
            hulls.extend(way.edges(&lines, by, window, meter)?);
        }
        if plan.keep_on_land {
            for &id in &plan.water_ids {
                avoid.push(match way {
                    Some(way) => {
                        let (own, swept) = self.outlined(id, way, (window, &clip), meter)?;
                        hulls.extend(swept);
                        own
                    }
                    None => self.avoided(id, &clip, meter)?,
                });
                causes.push(Cause::Water);
            }
        }
        for (role, members, _) in &plan.read {
            if *role != SourceRole::Avoid {
                continue;
            }
            for &id in members {
                avoid.push(match way {
                    Some(way) => {
                        let (own, swept) = self.outlined(id, way, (window, &clip), meter)?;
                        hulls.extend(swept);
                        own
                    }
                    None => self.avoided(id, &clip, meter)?,
                });
                causes.push(super::sources::cause_of(self.map, id));
            }
        }
        if let Some(ids) = &plan.open {
            if self.closed.is_none() {
                self.closed = Some(super::open::closed(self.map, ids, plan.near, meter)?);
            }
            for (cause, area) in self.closed.iter().flatten() {
                avoid.push(whole(area, &clip, meter, &mut self.read)?);
                causes.push(*cause);
                if let Some(way) = way {
                    let lines: Vec<_> = area.rings().map(|r| r.points().to_vec()).collect();
                    hulls.extend(way.edges(&lines, way.feet(), window, meter)?);
                }
            }
        }
        let mut stands = Vec::new();
        if !self.stands.is_empty() {
            charge(meter, self.stands.len().div_ceil(8))?;
            for (_, s) in self.stands.iter().filter(|(b, _)| clip.keeps(*b) || clip.ray_meets(*b)) {
                match s {
                    Stand::Ground(points) => {
                        charge(meter, points.len())?;
                        self.read = self.read.saturating_add(points.len() as u64);
                        stands.extend(clip.points(points).map(Stand::Ground));
                    }
                    Stand::Among { .. } => stands.push(s.clone()),
                }
            }
        }
        let shapes = Shapes { land, avoid, stands, hulls };
        self.windows.push((window, shapes.clone(), causes));
        Ok(shapes)
    }
}

/// `rect` grown by how far a fill's symbols are drawn (`clear`), as a road is swept by it: where
/// a symbol's drawing could reach into `rect` from.
pub(crate) fn swept_rect(rect: GridRect, clear: Clearance) -> GridRect {
    let q = QUANTA_PER_MU as f64;
    let at = |v: f64| if v.is_finite() { (v * q).ceil().clamp(0.0, 1e15) as i64 } else { 0 };
    let (side, above, below) = (at(clear.side), at(clear.down), at(clear.up));
    let (lo, hi) = (rect.min(), rect.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(side), lo.y.saturating_sub(above)), GridPoint::new(hi.x.saturating_add(side), hi.y.saturating_add(below)))
}

/// A box around object `id`'s area in `map`, a little large, without building it; none for one that only building tells.
pub(crate) fn rough_bounds(map: &Map, id: ObjectId) -> Option<GridRect> {
    match map.object(id)?.payload() {
        Payload::Line(l) if let LineShape::River { preset, .. } = &l.shape => {
            // Its bank as wide as none is: only its water counts.
            let reach = (fantasymapcraft_derive::build::river_reach(preset, 0.0) * QUANTA_PER_MU as f64).ceil().clamp(0.0, 1e15) as i64;
            let by = reach.saturating_add(fantasymapcraft_derive::build::route_curve_reach(l));
            GridRect::bounding(l.steps.iter().copied()).map(|b| grown(b, by))
        }
        Payload::WallPlan(_) => None,
        _ => bounds_of(map, id, &mut super::sources::Free).ok()?,
    }
}

/// A box about each step of the route `line` that its band there lies in; nothing for another line.
pub(crate) fn stretch_boxes(line: &fantasymapcraft_doc::Line) -> Option<impl Iterator<Item = GridRect> + '_> {
    let LineShape::Route { style, .. } = &line.shape else { return None };
    let by = band_width(style).saturating_add(fantasymapcraft_derive::build::route_curve_reach(line)).saturating_add(4);
    Some(line.steps.windows(2).filter_map(move |w| GridRect::bounding(w.iter().copied()).map(|b| grown(b, by))))
}

/// The bounds of object `id`'s area in `map`: its region's, its band's from its steps, or built.
pub(crate) fn bounds_of(map: &Map, id: ObjectId, meter: &mut dyn Meter) -> Result<Option<GridRect>, ToolError> {
    let Some(o) = map.object(id) else { return Ok(None) };
    Ok(match o.payload() {
        Payload::Painted { painted, .. } => painted.outline.bounds(),
        Payload::Realm(r) => r.intent.bounds(),
        Payload::Biome(b) => b.area.bounds(),
        Payload::Surface(s) => s.area.bounds(),
        Payload::FillArea(f) => f.shape.bounds(),
        Payload::Line(l) => match &l.shape {
            LineShape::Route { style, .. } => {
                meter.charge(l.steps.len())?;
                let reach = fantasymapcraft_derive::build::route_curve_reach(l);
                GridRect::bounding(l.steps.iter().copied()).map(|b| grown(b, band_width(style).saturating_add(reach).saturating_add(4)))
            }
            // With its bank, which whole symbols are kept off too.
            LineShape::River { .. } => {
                let bank = (super::sources::Rooms::default().bank_of(map, id) * QUANTA_PER_MU as f64).ceil().clamp(0.0, 1e15) as i64;
                metered_area(map, id, meter)?.bounds().map(|b| grown(b, bank))
            }
        },
        Payload::WallPlan(_) => metered_area(map, id, meter)?.bounds(),
        _ => None,
    })
}

/// The width of the band a route is kept off by, in quanta: its casing's, or its fill's, or its dashes' when it has neither.
pub(crate) fn band_width(style: &fantasymapcraft_doc::RouteStyle) -> i64 {
    let band = if style.casing_mu > 0.0 { style.casing_mu } else { style.fill_mu };
    let w = if band > 0.0 { band } else { style.dash.map_or(0.0, |d| d.width_mu) };
    (w * fantasymapcraft_base::units::QUANTA_PER_MU as f64).ceil() as i64
}

/// Whether `p` lies inside the shape `loops` (non-zero winding), as scatter tests it.
pub(crate) fn inside(loops: &[Vec<GridPoint>], p: GridPoint) -> bool {
    fantasymapcraft_scatter::winding(loops, p) != 0
}

/// Whether `p` lies on the ground of one of `stands`.
pub(crate) fn on_stand(stands: &[Stand], p: GridPoint) -> bool {
    stands.iter().any(|s| matches!(s, Stand::Ground(points) if inside(std::slice::from_ref(points), p)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::Limits;
    use fantasymapcraft_brush_model::{Owner, OwnerInterval, OwnerSpan};
    use fantasymapcraft_geom::BooleanBudget;
    use std::collections::BTreeSet;

    struct Stream(u64);
    impl Stream {
        fn next(&mut self, m: i64) -> i64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % (m.max(1) as u64)) as i64
        }
    }

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// The edges of `region` that meet no box of `dirty`, and whether points away from them are
    /// inside: what the bound promises is the same before and after.
    fn agree_outside(what: &str, old: &MultiPolygon, new: &MultiPolygon, dirty: &[GridRect], s: &mut Stream, fixed: &[GridPoint]) {
        // Every edge only one of them has lies in a box of the bound.
        let edges = |m: &MultiPolygon| -> BTreeSet<(GridPoint, GridPoint)> { m.rings().flat_map(|r| r.edges()).collect() };
        let (eo, en) = (edges(old), edges(new));
        for &(a, b) in eo.symmetric_difference(&en) {
            assert!(dirty.iter().any(|d| d.contains(a) && d.contains(b)), "{what}: edge {a:?}–{b:?} changed outside the dirty bounds");
        }
        agree_outside_inside(what, old, new, dirty, s, fixed);
    }

    /// Points outside `dirty` (and `fixed` ones) are inside both or neither.
    fn agree_outside_inside(what: &str, old: &MultiPolygon, new: &MultiPolygon, dirty: &[GridRect], s: &mut Stream, fixed: &[GridPoint]) {
        let loops = |m: &MultiPolygon| -> Vec<Vec<GridPoint>> { m.rings().map(|r| r.points().to_vec()).collect() };
        let (lo, ln) = (loops(old), loops(new));
        let all = old.bounds().into_iter().chain(new.bounds()).reduce(GridRect::union).unwrap();
        let (w, h) = (all.max().x - all.min().x + 1, all.max().y - all.min().y + 1);
        let samples: Vec<GridPoint> = fixed.iter().copied().chain((0..2000).map(|_| p(all.min().x + s.next(w), all.min().y + s.next(h)))).collect();
        for q in samples {
            if dirty.iter().any(|d| d.contains(q)) {
                continue;
            }
            let on = |m: &MultiPolygon| {
                m.rings().flat_map(|r| r.edges()).any(|(a, b)| {
                    let c = (i128::from(b.x - a.x)) * i128::from(q.y - a.y) - i128::from(b.y - a.y) * i128::from(q.x - a.x);
                    c == 0 && GridRect::new(a, b).contains(q)
                })
            };
            if on(old) || on(new) {
                continue;
            }
            assert_eq!(
                fantasymapcraft_scatter::winding(&lo, q) != 0,
                fantasymapcraft_scatter::winding(&ln, q) != 0,
                "{what}: {q:?} changed sides outside the dirty bounds"
            );
        }
    }

    fn outline_of(region: MultiPolygon, like: Option<&Outline>) -> Outline {
        let owner = Owner::Entry(ObjectId::from_raw(7).unwrap());
        let mut segment = 0u32;
        let spans: Vec<Vec<OwnerSpan>> = region
            .rings()
            .map(|r| {
                r.points()
                    .iter()
                    .map(|&from| {
                        segment += 1;
                        OwnerSpan { from, interval: OwnerInterval { owner, segment: 0, t: [0.0, 1.0] } }
                    })
                    .collect()
            })
            .collect();
        match like {
            Some(l) => Outline::new_sharing(region, spans, l).unwrap(),
            None => Outline::new(region, spans).unwrap(),
        }
    }

    /// A star of `n` vertices round the origin with seeded radii, and holes.
    fn coast(radii: &[i64], holes: &[(i64, i64, i64)]) -> MultiPolygon {
        let n = radii.len();
        let ring: Vec<GridPoint> = radii
            .iter()
            .enumerate()
            .map(|(i, &r)| {
                let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
                p((r as f64 * cos) as i64, (r as f64 * sin) as i64)
            })
            .collect();
        let mut loops = vec![ring];
        for &(x, y, r) in holes {
            loops.push(vec![p(x - r, y - r), p(x - r, y + r), p(x + r, y + r), p(x + r, y - r)]);
        }
        let mut region = MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap();
        if !holes.is_empty() {
            let cut: Vec<Vec<GridPoint>> = holes.iter().map(|&(x, y, r)| vec![p(x - r, y - r), p(x + r, y - r), p(x + r, y + r), p(x - r, y + r)]).collect();
            let cut = MultiPolygon::from_loops(&cut, &Limits::default(), &BooleanBudget::default()).unwrap();
            region =
                fantasymapcraft_geom::boolean(&region, &cut, fantasymapcraft_geom::BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
        }
        region
    }

    /// A painted region's chunk bounds: outside them the old and new outlines have the same edges
    /// and the same inside, for vertices moved, runs replaced, holes made and filled, and the
    /// whole coast moved, over seeded coasts of a few thousand vertices.
    #[test]
    fn outside_its_chunk_bounds_a_coast_is_what_it_was() {
        let mut s = Stream(0x5eed_c0a5);
        for case in 0..24 {
            let n = 1500 + s.next(2500) as usize;
            let radii: Vec<i64> = (0..n).map(|_| 400_000 + s.next(60_000)).collect();
            let holes = vec![(s.next(100_000), s.next(100_000), 20_000), (-150_000, -50_000, 15_000)];
            let old_region = coast(&radii, &holes);
            let old = outline_of(old_region.clone(), None);
            let mut r2 = radii.clone();
            let mut h2 = holes.clone();
            match case % 4 {
                0 => {
                    let k = s.next(n as i64) as usize;
                    r2[k] += 20_000;
                }
                1 => {
                    let k = s.next(n as i64 - 300) as usize;
                    for r in r2.iter_mut().skip(k).take(200) {
                        *r -= 30_000;
                    }
                }
                2 => {
                    h2.remove(0);
                    h2.push((60_000, -120_000, 10_000));
                }
                _ => r2.iter_mut().for_each(|r| *r += 5),
            }
            let (old_region, old, new_region) = if case % 8 == 7 {
                // A long straight shore, densely sampled, a stretch of it moved far out: the
                // land between the old shore and the new lies in neither path's own box.
                let shore = |lift: i64| -> MultiPolygon {
                    let mut ring: Vec<GridPoint> = (0..=3000).map(|i| p(i * 300, (i % 2) * 50 - if (1000..2000).contains(&i) { lift } else { 0 })).collect();
                    ring.extend([p(900_000, 400_000), p(0, 400_000)]);
                    MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap()
                };
                let o = outline_of(shore(0), None);
                (shore(0), o, shore(150_000))
            } else {
                (old_region, old, coast(&r2, &h2))
            };
            let new = outline_of(new_region.clone(), Some(&old));
            let mut work = 0;
            let dirty = painted(&old, &new, &mut work).expect("comparable");
            agree_outside(&format!("case {case}"), &old.to_region(), &new.to_region(), &dirty, &mut s, &[]);
            if case % 4 == 0 {
                let all = old_region.bounds().unwrap();
                let area = |r: &GridRect| (r.max().x - r.min().x) as f64 * (r.max().y - r.min().y) as f64;
                let covered: f64 = dirty.iter().map(area).sum();
                assert!(covered < area(&all) / 8.0, "case {case}: one vertex moved dirties {covered} of {}", area(&all));
            }
        }
    }

    /// `outline` read by chunks for each window of `windows`: every point of the window inside
    /// exactly when it is inside the whole region, and every edge that comes within a quantum of
    /// the window kept as it is.
    fn reads_as_whole(what: &str, outline: &Outline, windows: &[GridRect], s: &mut Stream) {
        let region = outline.to_region();
        let rings: Vec<Vec<GridPoint>> = region.rings().map(|r| r.points().to_vec()).collect();
        for &w in windows {
            let clip = Clip::new(w);
            let mut read = 0;
            let loops = super::outline(outline, &clip, &mut super::super::sources::Free, &mut read).unwrap();
            let kept: BTreeSet<(GridPoint, GridPoint)> = loops.iter().flat_map(|l| (0..l.len()).map(move |i| (l[i], l[(i + 1) % l.len()]))).collect();
            for (a, b) in region.rings().flat_map(|r| r.edges()) {
                if clip.keeps_edge(a, b) {
                    assert!(kept.contains(&(a, b)), "{what}: window {w:?} lost edge {a:?}–{b:?}");
                }
            }
            let (x0, y0) = (w.min().x, w.min().y);
            let (dx, dy) = (w.max().x - x0 + 1, w.max().y - y0 + 1);
            for _ in 0..400 {
                let q = p(x0 + s.next(dx), y0 + s.next(dy));
                let on = region.rings().flat_map(|r| r.edges()).any(|(a, b)| {
                    let c = i128::from(b.x - a.x) * i128::from(q.y - a.y) - i128::from(b.y - a.y) * i128::from(q.x - a.x);
                    c == 0 && GridRect::new(a, b).contains(q)
                });
                if on {
                    continue;
                }
                assert_eq!(
                    fantasymapcraft_scatter::winding(&loops, q) != 0,
                    fantasymapcraft_scatter::winding(&rings, q) != 0,
                    "{what}: window {w:?} reads {q:?} on the wrong side"
                );
            }
        }
    }

    /// A ring of clusters (at least three vertices each, so each settles in a cell of its own and
    /// is a chunk) joined by long straight edges.
    fn clustered(centres: &[(i64, i64)], r: i64) -> Vec<GridPoint> {
        centres
            .iter()
            .flat_map(|&(cx, cy)| {
                (0..8).map(move |k| {
                    let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(k) / 32.0);
                    p(cx + (r as f64 * cos) as i64 - r, cy + (r as f64 * sin) as i64)
                })
            })
            .collect()
    }

    /// Review finding 1: a painted region whose detail sits in a few far chunks, joined by long
    /// straight edges, read by chunks for windows on those edges: a rounded square island with a
    /// rounded square lake in it, windows on the middle of every side of both, and seeded rings of
    /// clustered vertices with seeded windows. No chunk's box comes near those windows, so only the
    /// edges between chunks cross them.
    #[test]
    fn a_coast_of_far_chunks_joined_by_long_edges_reads_as_the_whole_coast() {
        let mu = |v: f64| (v * 1024.0) as i64;
        // Corners of 8 vertices, each in its own 256-mu cell; the sides one edge each.
        let square = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<GridPoint> {
            let r = mu(40.0);
            let corner = |cx: i64, cy: i64, start: f64| -> Vec<GridPoint> {
                (0..8)
                    .map(|k| {
                        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(start + f64::from(k) / 28.0);
                        p(cx + (r as f64 * cos) as i64, cy + (r as f64 * sin) as i64)
                    })
                    .collect()
            };
            let (a, b, c, d) = (mu(x0 + 60.0), mu(y0 + 60.0), mu(x1 - 60.0), mu(y1 - 60.0));
            [corner(c, b, 0.75), corner(c, d, 0.0), corner(a, d, 0.25), corner(a, b, 0.5)].concat()
        };
        let island = square(0.0, 0.0, 1792.0, 1792.0);
        let lake = square(512.0, 512.0, 1280.0, 1280.0);
        let island_region = MultiPolygon::from_loops(&[island], &Limits::default(), &BooleanBudget::default()).unwrap();
        let lake_region = MultiPolygon::from_loops(&[lake], &Limits::default(), &BooleanBudget::default()).unwrap();
        let region = fantasymapcraft_geom::boolean(
            &island_region,
            &lake_region,
            fantasymapcraft_geom::BoolOp::Difference,
            &Limits::default(),
            &BooleanBudget::default(),
        )
        .unwrap();
        let o = outline_of(region, None);
        let mut windows = Vec::new();
        for (lo, hi) in [(0.0, 1792.0), (512.0, 1280.0)] {
            let mid = (lo + hi) / 2.0;
            let shore = [(mid, lo + 20.0), (mid, hi - 20.0), (lo + 20.0, mid), (hi - 20.0, mid)];
            for (x, y) in shore {
                windows.push(GridRect::new(p(mu(x - 80.0), mu(y - 80.0)), p(mu(x + 80.0), mu(y + 80.0))));
            }
        }
        let mut s = Stream(0x00c1_0a57);
        reads_as_whole("the rounded square", &o, &windows, &mut s);
        for case in 0..40 {
            let n = 4 + s.next(6) as usize;
            let centres: Vec<(i64, i64)> = (0..n)
                .map(|i| {
                    let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(i as f64 / n as f64);
                    let r = mu(600.0 + s.next(600) as f64);
                    ((r as f64 * cos) as i64, (r as f64 * sin) as i64)
                })
                .collect();
            let Ok(region) = MultiPolygon::from_loops(&[clustered(&centres, mu(15.0))], &Limits::default(), &BooleanBudget::default()) else { continue };
            if region.is_empty() {
                continue;
            }
            let o = outline_of(region.clone(), None);
            let b = region.bounds().unwrap();
            let windows: Vec<GridRect> = (0..8)
                .map(|_| {
                    let (x, y) = (b.min().x + s.next(b.max().x - b.min().x), b.min().y + s.next(b.max().y - b.min().y));
                    let side = mu(20.0 + s.next(150) as f64);
                    GridRect::new(p(x, y), p(x + side, y + side))
                })
                .collect();
            reads_as_whole(&format!("clusters {case}"), &o, &windows, &mut s);
        }
    }

    /// The chunks of `o`'s first ring, in order.
    fn chunks_of(o: &Outline) -> Vec<Vec<GridPoint>> {
        fn walk(t: &Tree<OutlineChunk>, out: &mut Vec<Vec<GridPoint>>) {
            match t.children() {
                TreeChildren::Nodes(n) => n.iter().for_each(|c| walk(c, out)),
                TreeChildren::Items(c) => out.extend(c.iter().map(|c| c.points().to_vec())),
            }
        }
        let mut out = Vec::new();
        let mut rings = Vec::new();
        fn rings_of<'a>(t: &'a Tree<fantasymapcraft_brush_model::outline::RingNode>, out: &mut Vec<&'a fantasymapcraft_brush_model::outline::RingNode>) {
            match t.children() {
                TreeChildren::Nodes(n) => n.iter().for_each(|c| rings_of(c, out)),
                TreeChildren::Items(r) => out.extend(r.iter().map(|r| r.as_ref())),
            }
        }
        rings_of(o.ring_tree(), &mut rings);
        if let Some(r) = rings.first() {
            walk(r.chunk_tree(), &mut out);
        }
        out
    }

    /// Review finding 5, the bracket edges: the first or the last vertex of a chunk moved alone
    /// changes the edge between it and the next run both versions share, whose far end the path's
    /// box must hold.
    #[test]
    fn a_chunk_end_moved_alone_is_in_its_bounds() {
        let mut s = Stream(0xc4_0e5d);
        let radii: Vec<i64> = (0..3000).map(|_| 400_000 + s.next(60_000)).collect();
        let old = outline_of(coast(&radii, &[]), None);
        let chunks = chunks_of(&old);
        assert!(chunks.len() > 8, "{} chunks", chunks.len());
        let ring: Vec<GridPoint> = old.to_region().rings().next().unwrap().points().to_vec();
        for k in [2usize, 5, 7] {
            for end in [chunks[k].first().copied().unwrap(), chunks[k].last().copied().unwrap()] {
                let moved: Vec<GridPoint> = ring
                    .iter()
                    .map(|&q| {
                        if q != end {
                            return q;
                        }
                        let r = ((q.x as f64) * (q.x as f64) + (q.y as f64) * (q.y as f64)).sqrt();
                        p(q.x + (q.x as f64 * 20_000.0 / r) as i64, q.y + (q.y as f64 * 20_000.0 / r) as i64)
                    })
                    .collect();
                let region = MultiPolygon::from_loops(&[moved], &Limits::default(), &BooleanBudget::default()).unwrap();
                let new = outline_of(region, Some(&old));
                let mut work = 0;
                let dirty = painted(&old, &new, &mut work).unwrap();
                agree_outside(&format!("chunk {k} end {end:?}"), &old.to_region(), &new.to_region(), &dirty, &mut s, &[]);
            }
        }
    }

    /// Review finding 5, components: an island cut in two by a straight channel. The old shore's
    /// two crossings of the channel and the new shores down its sides are four thin paths, none
    /// of whose boxes holds the channel's middle, which was land and is water: only their union
    /// (the paths joined at their ends) does.
    #[test]
    fn an_island_cut_in_two_by_a_channel_is_in_its_bounds() {
        let mu = |v: f64| (v * 1024.0) as i64;
        let side = |from: (f64, f64), to: (f64, f64), n: usize| -> Vec<GridPoint> {
            (0..n)
                .map(|i| {
                    let t = i as f64 / n as f64;
                    let wiggle = if i % 2 == 0 { 0.0 } else { 1.0 };
                    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                    let len = (dx * dx + dy * dy).sqrt();
                    p(mu(from.0 + dx * t - dy / len * wiggle), mu(from.1 + dy * t + dx / len * wiggle))
                })
                .collect()
        };
        let ring = |x0: f64, x1: f64| -> Vec<GridPoint> {
            [side((x0, 0.0), (x1, 0.0), 600), side((x1, 0.0), (x1, 2000.0), 600), side((x1, 2000.0), (x0, 2000.0), 600), side((x0, 2000.0), (x0, 0.0), 600)]
                .concat()
        };
        let one = MultiPolygon::from_loops(&[ring(0.0, 2000.0)], &Limits::default(), &BooleanBudget::default()).unwrap();
        let halves = MultiPolygon::from_loops(&[ring(0.0, 900.0), ring(1100.0, 2000.0)], &Limits::default(), &BooleanBudget::default()).unwrap();
        let old = outline_of(one.clone(), None);
        let new = outline_of(halves.clone(), Some(&old));
        let mut work = 0;
        let dirty = painted(&old, &new, &mut work).unwrap();
        let mut s = Stream(0xc4a7);
        agree_outside("the channel", &old.to_region(), &new.to_region(), &dirty, &mut s, &[p(mu(1000.0), mu(1000.0))]);
    }

    /// Review finding 5, joins: whole runs paired anew, with no chunk of either version's own (one
    /// ring of four shared runs becomes two rings of two). The chunker cuts a short ring at its
    /// least-hashed vertex too, so no outline built from points re-pairs its chunks this cleanly;
    /// [`boxes`] is given the runs directly. Only the joins changed, and the land between them:
    /// both lie in the bounds.
    #[test]
    fn runs_paired_anew_are_in_their_bounds() {
        let run = |a: (i64, i64), b: (i64, i64)| Run { shared: true, first: p(a.0, a.1), last: p(b.0, b.1), bounds: GridRect::new(p(a.0, a.1), p(b.0, b.1)) };
        let (s1, s2, s3, s4) = (run((0, 0), (0, 100)), run((0, 1000), (100, 1100)), run((1000, 1100), (1100, 1000)), run((1100, 100), (1000, 0)));
        let got = boxes(&[vec![vec![s1, s2, s3, s4]], vec![vec![s1, s2], vec![s3, s4]]]);
        let held = |a: GridPoint, b: GridPoint| got.iter().any(|r| r.contains(a) && r.contains(b));
        for (a, b) in [(s2.last, s3.first), (s4.last, s1.first), (s2.last, s1.first), (s4.last, s3.first)] {
            assert!(held(a, b), "join {a:?}–{b:?} is outside {got:?}");
        }
        // The middle was inside the one ring and is outside both new ones.
        assert!(got.iter().any(|r| r.contains(p(550, 550))), "the land between the joins: {got:?}");
    }
}
