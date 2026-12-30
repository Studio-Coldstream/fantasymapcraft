//! The roads of the dress pass (recipe 3): trunk roads between the cities and towns of each piece
//! of land, and lanes from its villages to them, along the easiest ground.
//!
//! **The ground's cost.** Each cell of dry land costs as much to cross as it is hard going: open,
//! flat land least; slopes, forest and hills more; mountains many times more, so a road goes round
//! a range where it can and over a pass where it cannot. Cells beside a river (its valley) cost a
//! little less. Entering a river's course costs a crossing ([`CROSSING`]), and more the more water it
//! carries ([`WIDER`]), so a road crosses where the river is still small, once. The sea, and any
//! water painted on the land, are not crossed at all: a step is taken only where the straight
//! piece between the two cells' centres crosses no coast, so a strait narrower than a cell between
//! two dry cells is not stepped over. A seeded roughness of a quarter of a cell at most keeps two seeds' roads
//! apart. A stretch already laid costs far less than any ground, so roads join and share their
//! courses instead of running side by side.
//!
//! **The network.** Settlements are taken piece of land by piece (two cells touching only at a
//! corner across water are not one piece: a road never steps across the sea). The piece's cities
//! and towns (or, with none, its best village) are joined by trunk roads: their shortest spanning
//! tree by distance with few roads, and with many also every pair with no third one in the circle
//! they span (the Gabriel graph), laid shortest first, each the least-cost path (A*, with a bound no
//! step can beat). Each village is then joined by a lane, its least-cost path to the nearest road or
//! settlement already joined; with many, by a second lane to its nearest neighbour too. The roads
//! beyond the fewest find a road already laid less cheap, so they take a way of their own where it
//! is much shorter. Where a trunk road runs along a lane, the stretch is a trunk road.
//!
//! **What comes out.** The stretches between where roads meet, end or change class, and the
//! settlements they pass, each a road with its steps every few cells, lightly smoothed. Its steps
//! and the straight pieces between them lie on the land, exactly ([`Shore`]): a step the
//! smoothing would take off it stays on its cell's centre, and a chord between two steps that
//! would cross the coast keeps every cell between them. Roads meet only at their ends. A road
//! that would close on itself is cut in two.
//!
//! **Bounded.** Every cell a search visits is charged to the caller's meter, and the whole pass to
//! [`MAX_ROAD_WORK`] visits; past that, or past [`MAX_ROADS`] stretches, what was laid is kept and
//! the rest is left out, which the dress says.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use fantasymapcraft_geom::{GridPoint, MultiPolygon};

use super::{Cells, SettlementSize, at, crossed};
use crate::noise::hash;

/// How many roads a dressing lays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Roads {
    /// None.
    None,
    /// The fewest that join every settlement on a piece of land: a tree of trunk roads, lanes to
    /// the villages.
    #[default]
    Few,
    /// More: towns near each other joined directly, with loops, and each village by a second lane
    /// to its nearest neighbour.
    Many,
}

/// What a road is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoadClass {
    /// Between cities and towns.
    Trunk,
    /// To a village.
    Lane,
}

/// One stretch of road, from where it meets others, ends or passes a settlement, to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Road {
    /// At least two, on the map. Its ends are where it meets other roads or a settlement's spot.
    pub steps: Vec<GridPoint>,
    pub class: RoadClass,
}

/// The most stretches one pass lays.
pub const MAX_ROADS: usize = 6 * super::MAX_TOWNS as usize;
/// The most cells all the pass's searches visit together.
pub const MAX_ROAD_WORK: u64 = 1 << 23;
/// Cells charged to the meter at a time.
const CHARGE: u64 = 1 << 12;

/// A cell of open, flat land, crossed straight: the unit of cost.
const PLAIN: u64 = 256;
/// What crossing a river costs whatever its size: as much as sixteen cells of plain ground, so a
/// road does not cross a river and back again to save a few cells.
const CROSSING: u64 = 16 * PLAIN;
/// What crossing it costs more, at the greatest river's size (a smaller one in proportion), so a
/// road crosses where the river is smallest.
const WIDER: u64 = 24 * PLAIN;
/// A cell along a road already laid; and for the more roads asked for beyond the fewest, so that
/// they take a way of their own where it is much shorter.
const LAID: u64 = 96;
const LAID_MORE: u64 = 200;
/// A step's length, straight and diagonal, in 128ths of a cell.
const STRAIGHT: u64 = 128;
const DIAGONAL: u64 = 181;
/// Cells between a road's steps.
const STRIDE: usize = 3;

/// The land's coast, cell by cell: the edges of its rings that pass through each cell, so a road's
/// straight piece is tested against the coast it could cross, exactly, on the grid.
pub(super) struct Shore {
    edges: Vec<(GridPoint, GridPoint)>,
    /// Each cell's edges, by index.
    near: Vec<Vec<u32>>,
}

impl Shore {
    /// `land`'s coast on `cells`. Each edge is listed in every cell a piece of it at most a cell
    /// long can reach, so its cost is the coast's length in cells and its vertex count.
    pub(super) fn new(cells: &Cells, land: &MultiPolygon) -> Shore {
        let mut shore = Shore { edges: Vec::new(), near: vec![Vec::new(); cells.len()] };
        for (a, b) in land.rings().flat_map(|r| r.edges()) {
            let Ok(i) = u32::try_from(shore.edges.len()) else { break };
            shore.edges.push((a, b));
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let pieces = ((bx - ax).abs() / cells.dx).max((by - ay).abs() / cells.dy).ceil().max(1.0) as usize;
            for p in 0..pieces {
                let (t0, t1) = (p as f64 / pieces as f64, (p + 1) as f64 / pieces as f64);
                let (x0, y0, x1, y1) = (ax + (bx - ax) * t0, ay + (by - ay) * t0, ax + (bx - ax) * t1, ay + (by - ay) * t1);
                for k in cells.spanning((x0.min(x1), y0.min(y1)), (x0.max(x1), y0.max(y1))) {
                    if let Some(list) = shore.near.get_mut(k)
                        && list.last() != Some(&i)
                    {
                        list.push(i);
                    }
                }
            }
        }
        shore
    }

    /// Whether the straight piece from `a` to `b` meets no edge of the coast, touching included:
    /// with `a` on the land, the whole piece is on it.
    pub(super) fn clear(&self, cells: &Cells, a: GridPoint, b: GridPoint) -> bool {
        let (low, high) = ((a.x.min(b.x) as f64, a.y.min(b.y) as f64), (a.x.max(b.x) as f64, a.y.max(b.y) as f64));
        cells
            .spanning(low, high)
            .all(|k| self.near.get(k).is_none_or(|list| list.iter().all(|&i| self.edges.get(i as usize).is_none_or(|&(c, d)| !meet(a, b, c, d)))))
    }
}

/// Whether the straight pieces between `path`'s points lie on `land`, exactly: its first point
/// inside, and no piece meeting the coast, touching included. Each piece is tested against the
/// coast's edges within its box; the coast's edges are read once.
pub fn keeps_to(land: &MultiPolygon, path: &[GridPoint]) -> bool {
    let Some(&first) = path.first() else { return true };
    let (mut low, mut high) = (first, first);
    for p in path {
        (low, high) = (GridPoint::new(low.x.min(p.x), low.y.min(p.y)), GridPoint::new(high.x.max(p.x), high.y.max(p.y)));
    }
    let near: Vec<(GridPoint, GridPoint)> = land
        .rings()
        .flat_map(|r| r.edges())
        .filter(|(c, d)| c.x.max(d.x) >= low.x && c.x.min(d.x) <= high.x && c.y.max(d.y) >= low.y && c.y.min(d.y) <= high.y)
        .collect();
    inside(land, first)
        && path.windows(2).all(|w| {
            let [a, b] = [w[0], w[1]];
            near.iter().all(|&(c, d)| {
                let apart = c.x.max(d.x) < a.x.min(b.x) || c.x.min(d.x) > a.x.max(b.x) || c.y.max(d.y) < a.y.min(b.y) || c.y.min(d.y) > a.y.max(b.y);
                apart || !meet(a, b, c, d)
            })
        })
}

/// Whether `p` is inside `land` (even-odd over its rings), exactly.
fn inside(land: &MultiPolygon, p: GridPoint) -> bool {
    let mut odd = false;
    for (a, b) in land.rings().flat_map(|r| r.edges()) {
        if (a.y > p.y) != (b.y > p.y) {
            // Where the edge crosses `p`'s row, against `p.x`, in exact integers.
            let side = (i128::from(b.x) - i128::from(a.x)) * (i128::from(p.y) - i128::from(a.y))
                - (i128::from(p.x) - i128::from(a.x)) * (i128::from(b.y) - i128::from(a.y));
            if (side > 0) == (b.y > a.y) {
                odd = !odd;
            }
        }
    }
    odd
}

/// Whether the segments `a`–`b` and `c`–`d` share a point, exactly.
fn meet(a: GridPoint, b: GridPoint, c: GridPoint, d: GridPoint) -> bool {
    let cross = |o: GridPoint, p: GridPoint, q: GridPoint| {
        (i128::from(p.x) - i128::from(o.x)) * (i128::from(q.y) - i128::from(o.y)) - (i128::from(p.y) - i128::from(o.y)) * (i128::from(q.x) - i128::from(o.x))
    };
    let within = |o: GridPoint, p: GridPoint, q: GridPoint| q.x >= o.x.min(p.x) && q.x <= o.x.max(p.x) && q.y >= o.y.min(p.y) && q.y <= o.y.max(p.y);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0)) {
        return true;
    }
    (d1 == 0 && within(c, d, a)) || (d2 == 0 && within(c, d, b)) || (d3 == 0 && within(a, b, c)) || (d4 == 0 && within(a, b, d))
}

/// What the roads are laid over, cell by cell.
pub(super) struct Ground<'a> {
    pub cells: &'a Cells,
    pub dry: &'a [bool],
    /// The land's coast, to test a road's pieces against.
    pub shore: &'a Shore,
    pub height: &'a [f64],
    pub mountains: &'a [bool],
    pub hills: &'a [bool],
    pub forests: &'a [bool],
    /// The water passing each cell of a river's course beside the greatest river's, above 0; 0 off them.
    pub river: &'a [f64],
    /// Each cell's distance from a river's course, in cells.
    pub from_river: &'a [f64],
    /// The drainage's links: where each cell drains to.
    pub drains_to: &'a [usize],
}

/// What the pass made: the roads, the rivers they cross, and whether some were left out.
pub(super) struct Laid {
    pub roads: Vec<Road>,
    pub crossings: u32,
    pub cut: bool,
}

/// The caller stopped the pass.
pub(super) struct Stopped;

/// The searches' state, kept between them so each costs only the cells it visits.
struct Search {
    /// Cost so far, and the cell before, of each cell visited; `u64::MAX` unvisited.
    best: Vec<u64>,
    before: Vec<usize>,
    done: Vec<bool>,
    touched: Vec<usize>,
    /// Cells visited since the meter was last charged, and in all.
    owed: u64,
    spent: u64,
}

impl Search {
    fn new(len: usize) -> Self {
        Self { best: vec![u64::MAX; len], before: vec![usize::MAX; len], done: vec![false; len], touched: Vec::new(), owed: 0, spent: 0 }
    }

    fn reset(&mut self) {
        for &k in &self.touched {
            if let (Some(b), Some(d)) = (self.best.get_mut(k), self.done.get_mut(k)) {
                (*b, *d) = (u64::MAX, false);
            }
        }
        self.touched.clear();
    }

    /// Sets `k`'s cost and the cell before it.
    fn reach(&mut self, k: usize, cost: u64, from: usize) {
        if let (Some(b), Some(p)) = (self.best.get_mut(k), self.before.get_mut(k)) {
            (*b, *p) = (cost, from);
        }
        self.touched.push(k);
    }
}

/// The network: its edges between neighbouring cells, each with its class, and the cells it covers.
#[derive(Default)]
struct Net {
    edges: BTreeMap<(usize, usize), RoadClass>,
    on: BTreeSet<usize>,
}

impl Net {
    fn key(a: usize, b: usize) -> (usize, usize) {
        (a.min(b), a.max(b))
    }

    fn has(&self, a: usize, b: usize) -> bool {
        self.edges.contains_key(&Self::key(a, b))
    }

    fn lay(&mut self, path: &[usize], class: RoadClass) {
        for w in path.windows(2) {
            if let [a, b] = *w {
                let slot = self.edges.entry(Self::key(a, b)).or_insert(class);
                if class == RoadClass::Trunk {
                    *slot = RoadClass::Trunk;
                }
                self.on.extend([a, b]);
            }
        }
    }
}

/// Where a search may end.
enum Goal<'a> {
    /// At this cell.
    Cell(usize),
    /// On the network, or at one of these cells.
    Joined(&'a BTreeSet<usize>),
}

/// One pass's roads being laid: the ground and its costs, the network so far, the search, and
/// the caller's meter.
struct Laying<'g, 'm> {
    ground: &'g Ground<'g>,
    costs: Vec<u64>,
    net: Net,
    search: Search,
    meter: &'m mut dyn FnMut(u64) -> bool,
}

impl Laying<'_, '_> {
    /// What the step from `k` to its neighbour `n`, `length` long, costs; `None` across a road
    /// laid diagonally the other way (roads meet only at cells).
    fn step(&self, k: usize, n: usize, length: u64, laid: u64) -> Option<u64> {
        let (ground, nx) = (self.ground, self.ground.cells.nx);
        let diagonal = length == DIAGONAL;
        let (one, other) = (k / nx * nx + n % nx, n / nx * nx + k % nx);
        if self.net.has(k, n) {
            Some(laid * length / STRAIGHT)
        } else if diagonal && self.net.has(one, other) {
            None
        } else {
            let beside = if diagonal { ground.crosses_diagonally(k, n).map_or(0, |c| ground.crossing(c)) } else { 0 };
            Some(at(&self.costs, k).saturating_add(at(&self.costs, n)).saturating_mul(length) / (2 * STRAIGHT) + ground.crossing(n).max(beside))
        }
    }

    /// Charges what is owed to the meter.
    fn charge(&mut self) -> Result<(), Stopped> {
        let owed = std::mem::take(&mut self.search.owed);
        if owed > 0 && !(self.meter)(owed) { Err(Stopped) } else { Ok(()) }
    }

    /// The least-cost path from `from` to the nearest cell `goal` accepts, both ends included,
    /// guided toward a goal cell by a bound no path can beat. `None` when none is found within
    /// the pass's work.
    fn path(&mut self, from: usize, goal: &Goal<'_>, laid: u64) -> Result<Option<Vec<usize>>, Stopped> {
        let ground = self.ground;
        let nx = ground.cells.nx;
        // The cheapest a step can be, straight and diagonal, rounded as a step's cost is: along a
        // road already laid.
        let (straight, diagonal) = (laid * STRAIGHT / STRAIGHT, laid * DIAGONAL / STRAIGHT);
        let bound = |k: usize| match *goal {
            Goal::Cell(t) => {
                let (dx, dy) = ((k % nx).abs_diff(t % nx) as u64, (k / nx).abs_diff(t / nx) as u64);
                straight * (dx.max(dy) - dx.min(dy)) + diagonal * dx.min(dy)
            }
            Goal::Joined(_) => 0,
        };
        let reached = |net: &Net, k: usize| match *goal {
            Goal::Cell(t) => k == t,
            Goal::Joined(joined) => k != from && (net.on.contains(&k) || joined.contains(&k)),
        };
        self.search.reset();
        let mut open: BinaryHeap<Reverse<(u64, usize)>> = BinaryHeap::new();
        self.search.reach(from, 0, usize::MAX);
        open.push(Reverse((bound(from), from)));
        while let Some(Reverse((_, k))) = open.pop() {
            match self.search.done.get_mut(k) {
                Some(d) if !*d => *d = true,
                _ => continue,
            }
            if reached(&self.net, k) {
                let mut path = vec![k];
                let mut c = k;
                while let Some(&b) = self.search.before.get(c).filter(|&&b| b != usize::MAX) {
                    path.push(b);
                    c = b;
                }
                path.reverse();
                return Ok(Some(path));
            }
            self.search.owed += 1;
            self.search.spent += 1;
            if self.search.owed >= CHARGE {
                self.charge()?;
            }
            if self.search.spent > MAX_ROAD_WORK {
                return Ok(None);
            }
            let here = at(&self.search.best, k);
            for (n, length) in ground.moves(k) {
                let Some(step) = self.step(k, n, length, laid) else { continue };
                let cost = here.saturating_add(step);
                if cost < at(&self.search.best, n) && !at(&self.search.done, n) {
                    self.search.reach(n, cost, k);
                    open.push(Reverse((cost.saturating_add(bound(n)), n)));
                }
            }
        }
        Ok(None)
    }
}

impl Ground<'_> {
    /// Each cell's cost to cross, `u64::MAX` off the dry land.
    fn costs(&self, seed: u64) -> Vec<u64> {
        let cells = self.cells;
        (0..cells.len())
            .map(|k| {
                if !at(self.dry, k) {
                    return u64::MAX;
                }
                let h = at(self.height, k);
                let steep = cells.around(k).map(|n| (at(self.height, n) - h).abs()).fold(0.0, f64::max);
                let mut cost = PLAIN as f64 * (1.0 + 2.0 * (steep * 20.0).min(1.0));
                if at(self.mountains, k) {
                    cost += 8.0 * PLAIN as f64;
                } else if at(self.hills, k) {
                    cost += PLAIN as f64;
                }
                if at(self.forests, k) {
                    cost += 0.5 * PLAIN as f64;
                }
                let valley = at(self.from_river, k);
                if valley > 0.5 && valley < 2.5 {
                    cost *= 0.85;
                }
                cost as u64 + hash(seed, k as i64, 3) % (PLAIN / 4)
            })
            .collect()
    }

    /// What entering `k` costs besides its ground: a crossing, when it is on a river's course.
    fn crossing(&self, k: usize) -> u64 {
        let water = at(self.river, k);
        if water > 0.0 { CROSSING + (WIDER as f64 * water.min(1.0)) as u64 } else { 0 }
    }

    /// The river cell the diagonal step from `a` to `b` passes, when it passes between two cells
    /// of a river's course that drain one into the other.
    fn crosses_diagonally(&self, a: usize, b: usize) -> Option<usize> {
        let nx = self.cells.nx;
        let (one, other) = (a / nx * nx + b % nx, b / nx * nx + a % nx);
        (at(self.river, one) > 0.0 && at(self.river, other) > 0.0 && crossed(self.cells, self.drains_to, a, b))
            .then(|| if at(self.river, one) >= at(self.river, other) { one } else { other })
    }

    /// A cell's centre on the grid: where a road through it passes.
    fn spot(&self, k: usize) -> GridPoint {
        self.cells.point(self.cells.centre(k))
    }

    /// The steps a road may take from `k`, with their lengths: to dry cells, and diagonally only
    /// past at least one dry cell (never across a corner of water); each only where the straight
    /// piece between their centres crosses no coast (a channel narrower than a cell between two
    /// dry cells is not stepped over).
    fn moves(&self, k: usize) -> impl Iterator<Item = (usize, u64)> + '_ {
        let nx = self.cells.nx;
        self.cells
            .around(k)
            .filter(|&n| at(self.dry, n))
            .filter_map(move |n| {
                if n % nx == k % nx || n / nx == k / nx {
                    return Some((n, STRAIGHT));
                }
                let (one, other) = (k / nx * nx + n % nx, n / nx * nx + k % nx);
                (at(self.dry, one) || at(self.dry, other)).then_some((n, DIAGONAL))
            })
            .filter(move |&(n, _)| self.shore.clear(self.cells, self.spot(k), self.spot(n)))
    }

    /// Each dry cell's piece of land as roads go, counted from 1; 0 off the land.
    fn pieces(&self) -> Vec<usize> {
        let mut piece = vec![0; self.cells.len()];
        let mut count = 0;
        let mut open = Vec::new();
        for start in 0..self.cells.len() {
            if !at(self.dry, start) || at(&piece, start) != 0 {
                continue;
            }
            count += 1;
            open.push(start);
            while let Some(k) = open.pop() {
                match piece.get_mut(k) {
                    Some(p) if *p == 0 => *p = count,
                    _ => continue,
                }
                open.extend(self.moves(k).map(|(n, _)| n).filter(|&n| at(&piece, n) == 0));
            }
        }
        piece
    }

    /// The roads between `places` (each a cell and its size, the best placed first), as `roads` asks.
    pub(super) fn lay(&self, places: &[(usize, SettlementSize)], roads: Roads, seed: u64, meter: &mut dyn FnMut(u64) -> bool) -> Result<Laid, Stopped> {
        let mut laid = Laid { roads: Vec::new(), crossings: 0, cut: false };
        if roads == Roads::None || places.len() < 2 {
            return Ok(laid);
        }
        let cells = self.cells;
        let piece = self.pieces();
        let mut work = Laying { ground: self, costs: self.costs(seed), net: Net::default(), search: Search::new(cells.len()), meter };
        let mut by_piece: BTreeMap<usize, Vec<(usize, SettlementSize)>> = BTreeMap::new();
        for &(k, size) in places {
            by_piece.entry(at(&piece, k)).or_default().push((k, size));
        }
        let d2 = |a: usize, b: usize| ((a % cells.nx).abs_diff(b % cells.nx).pow(2) + (a / cells.nx).abs_diff(b / cells.nx).pow(2)) as u64;
        'pieces: for (_, here) in by_piece.into_iter().filter(|(p, h)| *p != 0 && h.len() > 1) {
            let mut hubs: Vec<usize> = here.iter().filter(|(_, s)| *s != SettlementSize::Village).map(|&(k, _)| k).collect();
            if hubs.is_empty() {
                hubs.extend(here.first().map(|&(k, _)| k));
            }
            for (a, b, more) in trunks(&hubs, roads, d2) {
                let Some(path) = work.path(a, &Goal::Cell(b), if more { LAID_MORE } else { LAID })? else {
                    laid.cut = true;
                    break 'pieces;
                };
                work.net.lay(&path, RoadClass::Trunk);
            }
            let mut joined: BTreeSet<usize> = hubs.iter().copied().collect();
            for &(k, _) in &here {
                if joined.contains(&k) {
                    continue;
                }
                let Some(path) = work.path(k, &Goal::Joined(&joined), LAID)? else {
                    laid.cut = true;
                    break 'pieces;
                };
                let reached = path.last().copied();
                work.net.lay(&path, RoadClass::Lane);
                joined.insert(k);
                // With many roads, a second lane to the nearest other settlement, unless the first went there.
                let nearest = here.iter().map(|&(c, _)| c).filter(|&c| c != k).min_by_key(|&c| (d2(k, c), c));
                if let Some(c) = nearest.filter(|&c| roads == Roads::Many && Some(c) != reached) {
                    let Some(path) = work.path(k, &Goal::Cell(c), LAID_MORE)? else {
                        laid.cut = true;
                        break 'pieces;
                    };
                    work.net.lay(&path, RoadClass::Lane);
                }
            }
        }
        work.charge()?;
        let spots: BTreeSet<usize> = places.iter().map(|&(k, _)| k).collect();
        let chains = chains(&work.net, &spots);
        laid.cut |= chains.len() > MAX_ROADS;
        for (chain, class) in chains.into_iter().take(MAX_ROADS) {
            laid.crossings += self.crossings(&chain);
            laid.roads.push(Road { steps: self.steps(&chain), class });
        }
        Ok(laid)
    }

    /// The rivers a stretch crosses: each time it enters a river's course, or passes diagonally
    /// between two of its cells.
    fn crossings(&self, chain: &[usize]) -> u32 {
        let on = |k: usize| at(self.river, k) > 0.0;
        let mut n = 0;
        for w in chain.windows(2) {
            if let [a, b] = *w {
                let diagonal = a % self.cells.nx != b % self.cells.nx && a / self.cells.nx != b / self.cells.nx;
                if (on(b) && !on(a)) || (diagonal && !on(a) && !on(b) && self.crosses_diagonally(a, b).is_some()) {
                    n += 1;
                }
            }
        }
        n
    }

    /// A stretch's steps: its ends, and every [`STRIDE`] cells between them averaged with their
    /// neighbours along it where the piece from its own centre there crosses no coast; where the
    /// straight piece from the last step to the next would cross one, every cell's centre between
    /// them instead (each piece between neighbouring centres is clear, as a road's moves are). So
    /// the steps' straight pieces lie on the land, exactly.
    fn steps(&self, chain: &[usize]) -> Vec<GridPoint> {
        let cells = self.cells;
        let last = chain.len().saturating_sub(1);
        let own = |m: usize| self.spot(at(chain, m));
        let point = |m: usize| -> GridPoint {
            if m == 0 || m == last {
                return own(m);
            }
            let reach = m.min(last - m).min(2);
            let window = chain.get(m - reach..=m + reach).unwrap_or_default();
            let sum = window.iter().map(|&k| cells.centre(k)).fold((0.0, 0.0), |s, c| (s.0 + c.0, s.1 + c.1));
            let mean = cells.point((sum.0 / window.len().max(1) as f64, sum.1 / window.len().max(1) as f64));
            if self.shore.clear(cells, own(m), mean) { mean } else { own(m) }
        };
        let mut kept: Vec<usize> = (0..last).step_by(STRIDE).collect();
        if last - kept.last().copied().unwrap_or(0) < 2 && kept.len() > 1 {
            kept.pop();
        }
        kept.push(last);
        let mut out = vec![point(0)];
        for w in kept.windows(2) {
            if let [a, b] = *w {
                let (from, to) = (out.last().copied().unwrap_or_else(|| own(a)), point(b));
                if self.shore.clear(cells, from, to) {
                    out.push(to);
                } else {
                    // Back to this cell's own centre (clear of the step on it, as it was chosen),
                    // then cell by cell.
                    if from != own(a) {
                        out.push(own(a));
                    }
                    out.extend((a + 1..=b).map(own));
                }
            }
        }
        out.dedup();
        out
    }
}

/// The pairs of `hubs` joined by trunk roads, shortest first, each with whether it is one more
/// than the fewest: the shortest spanning tree, and with many roads every other pair with no third
/// hub in the circle they are the diameter of (the Gabriel graph).
fn trunks(hubs: &[usize], roads: Roads, d2: impl Fn(usize, usize) -> u64) -> Vec<(usize, usize, bool)> {
    let mut pairs: Vec<(u64, usize, usize)> = Vec::new();
    for (i, &a) in hubs.iter().enumerate() {
        for &b in hubs.iter().skip(i + 1) {
            pairs.push((d2(a, b), a, b));
        }
    }
    pairs.sort_unstable();
    // Kruskal's, over the hubs' cells.
    let mut group: BTreeMap<usize, usize> = hubs.iter().map(|&h| (h, h)).collect();
    let root = |group: &BTreeMap<usize, usize>, mut k: usize| {
        while let Some(&up) = group.get(&k).filter(|&&up| up != k) {
            k = up;
        }
        k
    };
    let mut chosen = Vec::new();
    for &(d, a, b) in &pairs {
        let (ra, rb) = (root(&group, a), root(&group, b));
        if ra != rb {
            group.insert(ra.max(rb), ra.min(rb));
            chosen.push((d, a, b, false));
        } else if roads == Roads::Many && !hubs.iter().any(|&c| c != a && c != b && d2(a, c) + d2(b, c) <= d) {
            chosen.push((d, a, b, true));
        }
    }
    chosen.into_iter().map(|(_, a, b, more)| (a, b, more)).collect()
}

/// The network as stretches of cells between where roads meet, end, change class or pass a
/// settlement (`spots`), with each one's class; a stretch that would close on itself cut in two.
fn chains(net: &Net, spots: &BTreeSet<usize>) -> Vec<(Vec<usize>, RoadClass)> {
    let mut next: BTreeMap<usize, Vec<(usize, RoadClass)>> = BTreeMap::new();
    for (&(a, b), &class) in &net.edges {
        next.entry(a).or_default().push((b, class));
        next.entry(b).or_default().push((a, class));
    }
    let mixed = |n: &[(usize, RoadClass)]| n.windows(2).any(|w| matches!(w, [a, b] if a.1 != b.1));
    let mut stops: BTreeSet<usize> = next.iter().filter(|(k, n)| n.len() != 2 || spots.contains(k) || mixed(n)).map(|(&k, _)| k).collect();
    let mut used: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut out = Vec::new();
    loop {
        for &start in &stops {
            for &(first, class) in next.get(&start).map_or(&[][..], Vec::as_slice) {
                if !used.insert(Net::key(start, first)) {
                    continue;
                }
                let mut chain = vec![start, first];
                let mut here = first;
                while !stops.contains(&here) {
                    let Some(&(on, _)) = next.get(&here).and_then(|n| n.iter().find(|(m, _)| !used.contains(&Net::key(here, *m)))) else { break };
                    used.insert(Net::key(here, on));
                    chain.push(on);
                    here = on;
                }
                if chain.first() == chain.last() {
                    let middle = chain.len() / 2;
                    out.push((chain.get(..=middle).unwrap_or_default().to_vec(), class));
                    out.push((chain.get(middle..).unwrap_or_default().to_vec(), class));
                } else {
                    out.push((chain, class));
                }
            }
        }
        // What is left are loops with no stop on them: each one's lowest cell becomes one.
        match net.edges.keys().find(|k| !used.contains(k)) {
            Some(&(a, _)) => {
                stops.insert(a);
            }
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::Limits;
    use fantasymapcraft_geom::{Polygon, Ring};

    /// #890's review: the search's bound never passes what is left to pay, so on ground with roads
    /// already laid diagonally (each diagonal step on one rounded on its own) the guided search finds
    /// a path that costs what the least-cost path does, found here by searching every cell (Dijkstra).
    #[test]
    fn the_guided_search_finds_the_least_cost_path_along_diagonal_roads() {
        let n = 24usize;
        let side = 1024.0 * 10.0;
        let cells = Cells { nx: n + 2, ny: n + 2, dx: side, dy: side, size: ((n as f64 * side) as i64, (n as f64 * side) as i64) };
        let p = |x: f64, y: f64| GridPoint::new((x * side) as i64, (y * side) as i64);
        let land = MultiPolygon::new([Polygon::new(
            Ring::new(vec![p(0.0, 0.0), p(n as f64, 0.0), p(n as f64, n as f64), p(0.0, n as f64)], &Limits::default()).unwrap(),
            [],
        )]);
        let dry: Vec<bool> = (0..cells.len()).map(|k| (1..=n).contains(&(k % cells.nx)) && (1..=n).contains(&(k / cells.nx))).collect();
        let height: Vec<f64> = (0..cells.len()).map(|k| f64::from((hash(7, k as i64, 1) % 40) as u32) / 1000.0).collect();
        let flat = vec![false; cells.len()];
        let none = vec![0.0; cells.len()];
        let far = vec![9.0; cells.len()];
        let drains: Vec<usize> = (0..cells.len()).collect();
        let shore = Shore::new(&cells, &land);
        let ground = Ground {
            cells: &cells,
            dry: &dry,
            shore: &shore,
            height: &height,
            mountains: &flat,
            hills: &flat,
            forests: &flat,
            river: &none,
            from_river: &far,
            drains_to: &drains,
        };
        let mut meter = |_| true;
        let mut work = Laying { ground: &ground, costs: ground.costs(3), net: Net::default(), search: Search::new(cells.len()), meter: &mut meter };
        let at_ = |i: usize, j: usize| j * cells.nx + i;
        // Two roads laid diagonally, each step of them diagonal.
        work.net.lay(&(2..20).map(|i| at_(i, i + 2)).collect::<Vec<_>>(), RoadClass::Trunk);
        work.net.lay(&(3..22).map(|i| at_(i, 24 - i)).collect::<Vec<_>>(), RoadClass::Lane);
        let cost_of = |work: &Laying<'_, '_>, path: &[usize], laid: u64| -> u64 {
            path.windows(2)
                .map(|w| {
                    work.step(w[0], w[1], if w[0] % cells.nx != w[1] % cells.nx && w[0] / cells.nx != w[1] / cells.nx { DIAGONAL } else { STRAIGHT }, laid)
                        .unwrap()
                })
                .sum()
        };
        let least = |work: &Laying<'_, '_>, from: usize, to: usize, laid: u64| -> u64 {
            let mut best = vec![u64::MAX; cells.len()];
            let mut open = BinaryHeap::new();
            best[from] = 0;
            open.push(Reverse((0u64, from)));
            while let Some(Reverse((c, k))) = open.pop() {
                if c > best[k] {
                    continue;
                }
                for (m, length) in ground.moves(k) {
                    let Some(step) = work.step(k, m, length, laid) else { continue };
                    if c + step < best[m] {
                        best[m] = c + step;
                        open.push(Reverse((c + step, m)));
                    }
                }
            }
            best[to]
        };
        // Ground a little dearer than a road already laid (as all ground is: `PLAIN` less a valley's
        // share passes `LAID_MORE`), so that paths along the roads and off them often come within a
        // few units of each other, where a bound too high picks the dearer.
        let pairs = [(at_(1, 3), at_(22, 24)), (at_(2, 23), at_(23, 2)), (at_(1, 1), at_(24, 24)), (at_(4, 6), at_(20, 21)), (at_(24, 1), at_(1, 24))];
        for round in 0..40u64 {
            for laid in [LAID, LAID_MORE] {
                work.costs = (0..cells.len()).map(|k| if at(&dry, k) { laid + hash(round, k as i64, 5) % 64 } else { u64::MAX }).collect();
                for (from, to) in pairs {
                    let path = work.path(from, &Goal::Cell(to), laid).ok().flatten().unwrap();
                    assert_eq!(cost_of(&work, &path, laid), least(&work, from, to, laid), "round {round}: {from} to {to}, a laid step {laid}");
                }
            }
        }
    }

    /// A road crosses a river where it is narrower, and not twice where going round costs less
    /// than the two crossings: on plain ground (each cell `PLAIN`), a river down the middle that
    /// widens downstream, with a loop bulging to the west between two places on its west bank.
    #[test]
    fn a_road_crosses_a_river_where_it_is_narrow_and_not_twice_for_nothing() {
        let n = 40usize;
        let side = 1024.0 * 10.0;
        let cells = Cells { nx: n + 2, ny: n + 2, dx: side, dy: side, size: ((n as f64 * side) as i64, (n as f64 * side) as i64) };
        let p = |x: f64, y: f64| GridPoint::new((x * side) as i64, (y * side) as i64);
        let land = MultiPolygon::new([Polygon::new(
            Ring::new(vec![p(0.0, 0.0), p(n as f64, 0.0), p(n as f64, n as f64), p(0.0, n as f64)], &Limits::default()).unwrap(),
            [],
        )]);
        let at_ = |i: usize, j: usize| j * cells.nx + i;
        let dry: Vec<bool> = (0..cells.len()).map(|k| (1..=n).contains(&(k % cells.nx)) && (1..=n).contains(&(k / cells.nx))).collect();
        // Down column 26, a brook to row 20 and wide below, but for a loop west to column 6 from
        // row 6 to row 12.
        let mut river = vec![0.0; cells.len()];
        for j in 1..=n {
            let water = if j <= 20 { 0.1 } else { 1.0 };
            if (6..=12).contains(&j) {
                if j == 6 || j == 12 {
                    (6..=26).for_each(|i| river[at_(i, j)] = water);
                } else {
                    river[at_(6, j)] = water;
                }
            } else {
                river[at_(26, j)] = water;
            }
        }
        let (zero, flat, far) = (vec![0.0; cells.len()], vec![false; cells.len()], vec![9.0; cells.len()]);
        let drains: Vec<usize> = (0..cells.len()).collect();
        let shore = Shore::new(&cells, &land);
        let ground = Ground {
            cells: &cells,
            dry: &dry,
            shore: &shore,
            height: &zero,
            mountains: &flat,
            hills: &flat,
            forests: &flat,
            river: &river,
            from_river: &far,
            drains_to: &drains,
        };
        let mut meter = |_| true;
        let costs = (0..cells.len()).map(|k| if at(&dry, k) { PLAIN } else { u64::MAX }).collect();
        let mut work = Laying { ground: &ground, costs, net: Net::default(), search: Search::new(cells.len()), meter: &mut meter };
        // West to east across the river, low down where it is wide: it crosses once, upstream,
        // where it is a brook.
        let across = work.path(at_(10, 32), &Goal::Cell(at_(38, 32)), LAID).ok().flatten().unwrap();
        assert_eq!(ground.crossings(&across), 1);
        let crossed = across.iter().map(|&k| at(&river, k)).fold(0.0, f64::max);
        assert!(crossed < at(&river, at_(26, 32)), "crossed where the river is narrower than straight across");
        // Between two places on the west bank, above and below the loop: round it, not across it
        // twice, which a crossing's cost makes dearer than the way round.
        let along = work.path(at_(20, 3), &Goal::Cell(at_(20, 16)), LAID).ok().flatten().unwrap();
        assert_eq!(ground.crossings(&along), 0, "round the loop");
    }
}
