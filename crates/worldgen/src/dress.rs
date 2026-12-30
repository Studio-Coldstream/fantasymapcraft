//! The dress pass (HP-08 requirement 8, N-W-24; recipe [`DRESS_RECIPE`]): land to the courses of
//! its rivers and the areas of its mountains, hills and forests, for a command to draw as
//! ordinary rivers and fills.
//!
//! **How.** The dry land is sampled on a grid of [`LONG_CELLS`] cells along the map's long side,
//! with a ring of sea around it, so land that meets the map's edge drains over it. The land has no
//! relief of its own, so one is inferred (HP-08 D-d), which is why hand-painted land can be
//! dressed as generated land is: ridged noise and the distance from the coast, falling to nothing
//! at the shore.
//!
//! - **Mountains** are the highest cells, as many as asked; **hills** lie round them (on the
//!   highest ground when there are no mountains); **forests** take the wettest of the rest (a slow
//!   noise, wetter toward the coast), pines in the map's north and broadleaves in its south, along
//!   a wavering line. Each area is tidied (gaps closed, specks dropped) and drawn round.
//! - **Rivers** follow the drainage: pits are filled from the sea inward (a priority flood), so
//!   every cell has a way down to the sea; the rain is added up along it; the greatest courses
//!   that reach the sea well away from each greater one's course are the rivers, and the greatest streams that
//!   run into them their tributaries. Two links of the drainage never cross, so neither do two
//!   courses before they are smoothed.
//!
//! - **Settlements** stand where people would live: on open land (not under mountains, hills or
//!   forest, nor on a river's course), by the sea or a river more often than not, on flat ground,
//!   all at least a spacing apart that follows the land's area and how many were asked for. They
//!   are ranked by how well each place suits; the best are the few cities, the next the towns, the
//!   rest villages. A seeded share of chance in the ranking keeps two seeds' towns apart.
//! - **Names** ([`crate::names`]) are given, when asked, to the settlements, the greatest rivers to
//!   the sea, the largest mountain ranges and forests, the open sea (once or twice, where it is
//!   widest) and the largest enclosed waters, a few of each, each with the place it is named at;
//!   no two alike.
//!
//! **Canonical** like the rest of the crate: choices are made on ranks and integer heights with
//! ties broken by cell, so the same land, parameters and seed give the same dress on every target.
//!
//! **What is reported** ([`Dress::notes`]): rivers short of the number asked, and patches left out
//! because one fill takes no more. An area with no room comes out smaller than asked, or empty.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::{Mu, QUANTA_PER_MU};
use fantasymapcraft_base::{Limits, Message, Parallel};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};

use crate::Recipe;
use crate::error::{WorldgenError, count, number};
use crate::land::{MAX_ASPECT, MIN_SIDE_MU, keep_largest};
use crate::march::Grid;
use crate::names::Namer;
pub use crate::names::{Language, NameForms, NameKind, NameLength, NameStyle};
use crate::noise::{derive, fbm2, hash};

mod roads;
pub use roads::{MAX_ROAD_WORK, MAX_ROADS, Road, RoadClass, Roads, keeps_to};

/// The dress pass's recipe. Its version changes whenever its output for some input does.
pub const DRESS_RECIPE: Recipe = Recipe { id: "worldgen.dress", version: 3 };

/// Cells along the map's long side.
pub const LONG_CELLS: u32 = 256;
/// The most rivers to the sea one pass asks for.
pub const MAX_RIVERS: u32 = 32;
/// The most settlements one pass places.
pub const MAX_TOWNS: u32 = 60;
/// The most rings and points of one area: what `scatter.fill` takes.
pub const MAX_AREA_RINGS: usize = 64;
pub const MAX_AREA_POINTS: usize = 16_384;

/// What the dress pass is asked for. Every field is checked by [`DressParams::check`] first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DressParams {
    /// The map's width and height; the land lies in `[0, width] × [0, height]`.
    pub width: Mu,
    pub height: Mu,
    /// 0 to [`MAX_RIVERS`]: the most rivers that reach the sea; up to as many tributaries join them.
    pub rivers: u32,
    /// The share of the land under mountains, 0 to 1; likewise the next two.
    pub mountains: f64,
    pub hills: f64,
    pub forests: f64,
    /// 0 to [`MAX_TOWNS`]: the most settlements.
    pub towns: u32,
    /// How wide a city's, a town's and a village's symbol is drawn, 0 or more: two settlements stand
    /// at least as far apart, centre to centre, as their widths' mean and a tenth more. A size whose
    /// symbol is wider than the land's longest side is not placed ([`Dress::too_wide`]).
    pub settlement_widths: [Mu; 3],
    /// The language and settings names are made with; no names when `None`.
    pub names: Option<NameStyle>,
    /// How many roads join the settlements.
    pub roads: Roads,
}

impl Default for DressParams {
    fn default() -> Self {
        Self {
            width: Mu(1000.0),
            height: Mu(700.0),
            rivers: 7,
            mountains: 0.1,
            hills: 0.1,
            forests: 0.22,
            towns: 12,
            settlement_widths: [Mu(0.0); 3],
            names: Some(NameStyle::default()),
            roads: Roads::Few,
        }
    }
}

impl DressParams {
    /// `Ok` if every parameter is within its bounds and the extent within `limits`.
    pub fn check(&self, limits: &Limits) -> Result<(), WorldgenError> {
        let max_side = limits.max_extent_mu() as f64;
        number("width", self.width.0, MIN_SIDE_MU, max_side)?;
        number("height", self.height.0, MIN_SIDE_MU, max_side)?;
        number("aspect", self.width.0.max(self.height.0) / self.width.0.min(self.height.0), 1.0, MAX_ASPECT)?;
        count("rivers", self.rivers, 0, MAX_RIVERS)?;
        number("mountains", self.mountains, 0.0, 1.0)?;
        number("hills", self.hills, 0.0, 1.0)?;
        number("forests", self.forests, 0.0, 1.0)?;
        count("towns", self.towns, 0, MAX_TOWNS)?;
        // Any width: a settlement too wide for the map is one that cannot be placed, not a refusal.
        for width in self.settlement_widths {
            number("settlement_widths", width.0, 0.0, f64::MAX)?;
        }
        Ok(())
    }
}

/// One river's course.
#[derive(Clone, Debug, PartialEq)]
pub struct River {
    /// Its steps from the mouth inland, at least two. The first lies in the sea, or on the river
    /// it joins before that river was smoothed (so beside it, within a few cells).
    pub steps: Vec<GridPoint>,
    /// Its water at the mouth beside the greatest river's, above 0 and at most 1.
    pub size: f64,
    /// The river it runs into, as an index into [`Dress::rivers`] (an earlier one); `None` at the sea.
    pub joins: Option<usize>,
}

/// How large a settlement is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettlementSize {
    City,
    Town,
    Village,
}

/// One settlement.
#[derive(Clone, Debug, PartialEq)]
pub struct Settlement {
    pub at: GridPoint,
    pub size: SettlementSize,
    /// Within a few cells of the sea, or of a river's course.
    pub by_sea: bool,
    pub by_river: bool,
}

/// What a name names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Named {
    /// An index into [`Dress::settlements`].
    Settlement(usize),
    /// An index into [`Dress::rivers`].
    River(usize),
    Range,
    Forest,
    Sea,
    Lake,
}

/// A name and where it belongs: on the place it names (a settlement's spot, a river's middle step, a range's or a
/// forest's middle, the sea where it is widest).
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceName {
    pub text: String,
    pub named: Named,
    pub at: GridPoint,
}

/// What to draw on the land. The areas do not share a cell of the grid, though their rounded
/// edges may overlap by less than one.
#[derive(Clone, Debug, PartialEq)]
pub struct Dress {
    /// Rivers to the sea, then tributaries; the greatest first in each.
    pub rivers: Vec<River>,
    pub mountains: MultiPolygon,
    pub hills: MultiPolygon,
    pub pines: MultiPolygon,
    pub broadleaves: MultiPolygon,
    /// Rivers to the sea that were asked for.
    pub asked_rivers: u32,
    /// The smallest patches of the areas, left out to keep each within what one fill takes.
    pub left_out: u32,
    /// The best placed first: cities, then towns, then villages.
    pub settlements: Vec<Settlement>,
    pub asked_towns: u32,
    /// The sizes of settlement whose symbols are drawn wider than the map's longer side, so none of
    /// them were placed.
    pub too_wide: Vec<SettlementSize>,
    /// Names, when asked for: the settlements' first, in their order.
    pub names: Vec<PlaceName>,
    /// The roads between the settlements, trunk roads and lanes, as stretches that meet only at
    /// their ends.
    pub roads: Vec<Road>,
    /// How many times the roads cross a river (each drawn as a bridge or a ford, which the map works
    /// out from the road and the river as drawn: `derive`'s).
    pub crossings: u32,
    /// Whether some roads were left out: laying them took more than the pass's work allows.
    pub roads_cut: bool,
}

impl Dress {
    /// What the person should be told: fewer rivers than they asked for, and patches left out.
    pub fn notes(&self) -> Vec<Message> {
        let made = self.rivers.iter().filter(|r| r.joins.is_none()).count();
        let rivers = (made < self.asked_rivers as usize).then(|| {
            Message::new("Made {made} of the {asked} rivers asked for: no other course is long enough and far enough from these.")
                .with("made", i64::try_from(made).unwrap_or(i64::MAX))
                .with("asked", i64::from(self.asked_rivers))
        });
        let left_out = (self.left_out > 0).then(|| {
            Message::plural(
                "{n} small patch of mountains, hills or forest was left out: one fill holds no more.",
                "{n} small patches of mountains, hills or forest were left out: one fill holds no more.",
                self.left_out.into(),
            )
        });
        let towns = (self.settlements.len() < self.asked_towns as usize).then(|| {
            Message::new(if self.too_wide.is_empty() {
                "Placed {made} of the {asked} settlements asked for: the open land has no room for more that far apart."
            } else {
                "Placed {made} of the {asked} settlements asked for."
            })
            .with("made", i64::try_from(self.settlements.len()).unwrap_or(i64::MAX))
            .with("asked", i64::from(self.asked_towns))
        });
        let wide = self.too_wide.iter().map(|size| {
            Message::new(match size {
                SettlementSize::City => "A city's symbol is drawn wider than the map, so no cities were placed: make the Places layer's symbols smaller.",
                SettlementSize::Town => "A town's symbol is drawn wider than the map, so no towns were placed: make the Places layer's symbols smaller.",
                SettlementSize::Village => {
                    "A village's symbol is drawn wider than the map, so no villages were placed: make the Places layer's symbols smaller."
                }
            })
        });
        let cut = self
            .roads_cut
            .then(|| Message::new("Some roads were left out: laying them all took more work than one decoration allows, so some settlements are not joined."));
        rivers.into_iter().chain(left_out).chain(towns).chain(wide).chain(cut).collect()
    }
}

/// `v[k]`, or the type's default outside it.
fn at<T: Copy + Default>(v: &[T], k: usize) -> T {
    v.get(k).copied().unwrap_or_default()
}

/// The sampled map: `nx × ny` cells, the outermost ring of them outside the map.
struct Cells {
    nx: usize,
    ny: usize,
    /// A cell's sides in quanta.
    dx: f64,
    dy: f64,
    /// The map's sides in quanta.
    size: (i64, i64),
}

impl Cells {
    fn len(&self) -> usize {
        self.nx * self.ny
    }

    /// A cell's centre in quanta.
    fn centre(&self, k: usize) -> (f64, f64) {
        (((k % self.nx) as f64 - 0.5) * self.dx, ((k / self.nx) as f64 - 0.5) * self.dy)
    }

    /// The cell holding a point in quanta.
    fn holding(&self, (x, y): (f64, f64)) -> usize {
        let cell = |v: f64, d: f64, n: usize| ((v / d + 1.0).max(0.0) as usize).min(n - 1);
        cell(y, self.dy, self.ny) * self.nx + cell(x, self.dx, self.nx)
    }

    /// The cells meeting the box from `low` to `high` in quanta (a side on a cell's border in both).
    fn spanning(&self, low: (f64, f64), high: (f64, f64)) -> impl Iterator<Item = usize> + '_ {
        let (first, last) = (self.holding(low), self.holding(high));
        // A point on a border is held by the cell after it: the cell before it meets it too.
        let (i0, j0) = ((first % self.nx).saturating_sub(1), (first / self.nx).saturating_sub(1));
        let (i1, j1) = (last % self.nx, last / self.nx);
        (j0..=j1).flat_map(move |j| (i0..=i1).map(move |i| j * self.nx + i))
    }

    /// On the grid, inside the map.
    fn point(&self, (x, y): (f64, f64)) -> GridPoint {
        GridPoint::new(to_grid(x).unwrap_or(0).clamp(0, self.size.0), to_grid(y).unwrap_or(0).clamp(0, self.size.1))
    }

    /// The cells around `k`, sides before corners.
    fn around(&self, k: usize) -> impl Iterator<Item = usize> + '_ {
        let (i, j) = (k % self.nx, k / self.nx);
        [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)].into_iter().filter_map(move |(di, dj)| {
            let (i, j) = (i.checked_add_signed(di)?, j.checked_add_signed(dj)?);
            (i < self.nx && j < self.ny).then_some(j * self.nx + i)
        })
    }

    /// Which cells' centres lie in `land` (even-odd over its rings, row by row).
    fn sample(&self, land: &MultiPolygon) -> Vec<bool> {
        let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); self.ny];
        for ring in land.rings() {
            for (a, b) in ring.edges() {
                let ((ax, ay), (bx, by)) = ((a.x as f64, a.y as f64), (b.x as f64, b.y as f64));
                let (low, high) = (ay.min(by), ay.max(by));
                let first = (low / self.dy).max(0.0) as usize;
                for (j, row) in crossings.iter_mut().enumerate().skip(first) {
                    let y = (j as f64 - 0.5) * self.dy;
                    if y >= high {
                        break;
                    }
                    if y >= low && j > 0 && j + 1 < self.ny {
                        row.push(ax + (y - ay) * (bx - ax) / (by - ay));
                    }
                }
            }
        }
        let mut inside = Vec::with_capacity(self.len());
        for mut row in crossings {
            row.sort_by(f64::total_cmp);
            let mut passed = 0;
            for i in 0..self.nx {
                let x = (i as f64 - 0.5) * self.dx;
                while row.get(passed).is_some_and(|&c| c <= x) {
                    passed += 1;
                }
                inside.push(passed % 2 == 1 && i > 0 && i + 1 < self.nx);
            }
        }
        inside
    }

    /// Each cell's distance in cells to the nearest cell where `to` holds, at most `nx + ny`.
    fn distance(&self, to: &[bool]) -> Vec<f64> {
        let far = self.nx + self.ny;
        // Along each column first, then the least over the row.
        let mut along = vec![far; self.len()];
        for down in [true, false] {
            for n in 0..self.len() {
                let k = if down { n } else { self.len() - 1 - n };
                let before = if down { k.checked_sub(self.nx) } else { Some(k + self.nx) };
                let carried = before.and_then(|b| along.get(b)).map_or(far, |d| (d + 1).min(far));
                if let Some(slot) = along.get_mut(k) {
                    *slot = if at(to, k) { 0 } else { carried.min(*slot) };
                }
            }
        }
        let square = |k: usize| along.get(k).map_or(far * far, |d| d * d);
        (0..self.len())
            .map(|k| {
                let (i, row) = (k % self.nx, k - k % self.nx);
                let mut best = square(k).min(far * far);
                let mut step = 1;
                while step < self.nx && step * step < best {
                    for side in [i.checked_sub(step), Some(i + step).filter(|&s| s < self.nx)].into_iter().flatten() {
                        best = best.min(step * step + square(row + side));
                    }
                    step += 1;
                }
                (best as f64).sqrt()
            })
            .collect()
    }

    /// Each cell's connected piece of `of` (0 outside it), and each piece's cell count.
    fn pieces(&self, of: &[bool]) -> (Vec<usize>, Vec<usize>) {
        let (mut piece, mut sizes) = (vec![0; self.len()], vec![0]);
        let mut open = Vec::new();
        for start in 0..self.len() {
            if !at(of, start) || at(&piece, start) != 0 {
                continue;
            }
            let (name, mut size) = (sizes.len(), 0);
            open.push(start);
            while let Some(k) = open.pop() {
                match piece.get_mut(k) {
                    Some(p) if *p == 0 && at(of, k) => *p = name,
                    _ => continue,
                }
                size += 1;
                open.extend(self.around(k));
            }
            sizes.push(size);
        }
        (piece, sizes)
    }

    /// `of` grown by a cell all round, or worn by one.
    fn grown(&self, of: &[bool], grow: bool) -> Vec<bool> {
        (0..self.len()).map(|k| at(of, k) == grow || self.around(k).any(|n| at(of, n) == grow)).map(|found| found == grow).collect()
    }

    /// `of` with narrow gaps closed and thin spurs taken off, kept to `within`, without pieces of
    /// fewer than `least` cells.
    fn tidied(&self, of: &[bool], within: &[bool], least: usize) -> Vec<bool> {
        let mut made = of.to_vec();
        for grow in [true, true, false, false, false, true] {
            made = self.grown(&made, grow);
        }
        for (cell, &allowed) in made.iter_mut().zip(within) {
            *cell &= allowed;
        }
        let (piece, sizes) = self.pieces(&made);
        piece.iter().map(|&p| p != 0 && at(&sizes, p) >= least).collect()
    }

    /// The area of `of` as canonical polygons with rounded corners, the largest first, within what
    /// one fill takes; and how many patches did not fit.
    fn outlined(&self, of: &[bool], limits: &Limits, parallel: &(impl Parallel + ?Sized)) -> Result<(MultiPolygon, u32), WorldgenError> {
        if !of.contains(&true) {
            return Ok((MultiPolygon::empty(), 0));
        }
        // Each cell with its neighbours, weighted 4 : 2 : 1.
        let values = (0..self.len())
            .map(|k| {
                let weight = |n: usize| if n % self.nx == k % self.nx || n / self.nx == k / self.nx { 2.0 } else { 1.0 };
                let own = if at(of, k) { 4.0 } else { 0.0 };
                self.around(k).filter(|&n| at(of, n)).map(weight).fold(own, |sum, w| sum + w) / 16.0
            })
            .collect();
        let grid = Grid { nx: self.nx, ny: self.ny, dx: self.dx, dy: self.dy, values };
        let loops: Vec<Vec<GridPoint>> = grid
            .contours(0.5, parallel)
            .into_iter()
            .map(|ring| ring.into_iter().map(|(x, y)| self.point((x - 0.5 * self.dx, y - 0.5 * self.dy))).collect())
            .collect();
        let region = MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default())?;
        let (kept, left_out) = keep_largest(&region, [8.0 * self.dx * self.dy; 2], MAX_AREA_RINGS, MAX_AREA_POINTS);
        Ok((MultiPolygon::new(kept.into_iter().map(|(_, p)| p)), left_out))
    }
}

/// The `share` of `land` cells where `value` is highest among the cells `allowed` gives a value.
fn highest(land: usize, share: f64, allowed: impl Iterator<Item = (usize, f64)>, len: usize) -> Vec<bool> {
    let mut ranked: Vec<(usize, f64)> = allowed.collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.truncate((share * land as f64) as usize);
    let mut chosen = vec![false; len];
    for (k, _) in ranked {
        if let Some(c) = chosen.get_mut(k) {
            *c = true;
        }
    }
    chosen
}

/// Where each cell of land drains to, and how much water passes it.
struct Drainage {
    /// The next cell down; `NONE` for the sea.
    to: Vec<usize>,
    flow: Vec<f64>,
    /// The cell with the most water of those that drain here; `NONE` for a spring.
    feeder: Vec<usize>,
}

const NONE: usize = usize::MAX;

impl Drainage {
    /// The priority flood from the sea inward over `height`, then the rain added down the links.
    fn new(cells: &Cells, land: &[bool], height: &[f64], rain: impl Fn(usize) -> f64, seed: u64) -> Self {
        // Heights in integer steps with a little seeded roughness, so flats drain in varied ways.
        let level = |k: usize| to_grid(at(height, k) * 1e9).unwrap_or(0).saturating_add_unsigned(hash(seed, k as i64, 0) % 200_000);
        let mut to = vec![NONE; cells.len()];
        let mut seen: Vec<bool> = land.iter().map(|l| !l).collect();
        let mut open: BinaryHeap<Reverse<(i64, usize)>> =
            (0..cells.len()).filter(|&k| !at(land, k) && cells.around(k).any(|n| at(land, n))).map(|k| Reverse((i64::MIN, k))).collect();
        let mut order = Vec::new();
        while let Some(Reverse((h, k))) = open.pop() {
            order.push(k);
            for n in cells.around(k) {
                if at(&seen, n) || crossed(cells, &to, k, n) {
                    continue;
                }
                if let (Some(s), Some(t)) = (seen.get_mut(n), to.get_mut(n)) {
                    (*s, *t) = (true, k);
                }
                open.push(Reverse((level(n).max(h.saturating_add(10_000)), n)));
            }
        }
        let mut flow: Vec<f64> = (0..cells.len()).map(|k| if at(land, k) { rain(k) } else { 0.0 }).collect();
        let mut feeder = vec![NONE; cells.len()];
        for &k in order.iter().rev() {
            let water = at(&flow, k);
            let Some(&down) = to.get(k).filter(|&&t| t != NONE) else { continue };
            if let Some(f) = flow.get_mut(down) {
                *f += water;
            }
            let held = feeder.get(down).and_then(|&f| flow.get(f)).copied().unwrap_or(0.0);
            if let Some(f) = feeder.get_mut(down).filter(|_| water > held) {
                *f = k;
            }
        }
        Self { to, flow, feeder }
    }

    /// The greatest course above `mouth`, from it inland, as long as it carries `least` water.
    fn course(&self, mouth: usize, least: f64) -> Vec<usize> {
        let mut path = vec![mouth];
        let mut k = mouth;
        while let Some(&up) = self.feeder.get(k).filter(|&&up| up != NONE && at(&self.flow, up) >= least) {
            path.push(up);
            k = up;
        }
        path
    }
}

/// Whether the diagonal step between cells `a` and `b` would cross a drainage link.
fn crossed(cells: &Cells, to: &[usize], a: usize, b: usize) -> bool {
    let (one, other) = (a / cells.nx * cells.nx + b % cells.nx, b / cells.nx * cells.nx + a % cells.nx);
    one != a && one != b && (to.get(one) == Some(&other) || to.get(other) == Some(&one))
}

/// Water a course needs to go on inland, and a tributary needs where it joins, in cells of rain.
const SPRING: f64 = 14.0;
const TRIBUTARY: f64 = 70.0;
/// The shortest river and tributary, in cells.
const SHORTEST: (usize, usize) = (16, 14);
/// How far from every greater river's course a river reaches the sea, in cells.
const APART: usize = 26;
/// Cells between a course's steps.
const STRIDE: usize = 9;

/// The courses drawn: the greatest to the sea, then the greatest into those; with the cells each runs through.
fn rivers(cells: &Cells, land: &[bool], drains: &Drainage, most: usize) -> (Vec<River>, Vec<Vec<usize>>) {
    let drained: Vec<(usize, usize)> = drains.to.iter().enumerate().filter(|&(_, &t)| t != NONE).map(|(k, &t)| (k, t)).collect();
    let ranked = |mut found: Vec<(usize, usize)>| {
        found.sort_by(|a, b| at(&drains.flow, b.0).total_cmp(&at(&drains.flow, a.0)).then(a.0.cmp(&b.0)));
        found
    };
    // Which river runs through each cell, counted from 1.
    let mut holder = vec![0usize; cells.len()];
    let mut made: Vec<(Vec<usize>, Option<usize>)> = Vec::new();
    let take = |path: &[usize], joins: Option<usize>, made: &mut Vec<(Vec<usize>, Option<usize>)>, holder: &mut [usize]| {
        made.push((path.to_vec(), joins));
        for &k in path.iter().skip(1) {
            if let Some(h) = holder.get_mut(k) {
                *h = made.len();
            }
        }
    };
    let with_mouth = |mouth: usize, to: usize| std::iter::once(to).chain(drains.course(mouth, SPRING)).collect::<Vec<_>>();
    for (k, sea) in ranked(drained.iter().copied().filter(|&(_, t)| !at(land, t)).collect()) {
        if made.len() >= most || at(&drains.flow, k) < SPRING {
            break;
        }
        let path = with_mouth(k, sea);
        let (i, j) = (k % cells.nx, k / cells.nx);
        let near = |&t: &usize| (t % cells.nx).abs_diff(i).pow(2) + (t / cells.nx).abs_diff(j).pow(2) < APART * APART;
        if path.len() > SHORTEST.0 && !made.iter().any(|(p, _)| p.iter().any(near)) {
            take(&path, None, &mut made, &mut holder);
        }
    }
    let to_sea = made.len();
    for (k, down) in ranked(drained.iter().copied().filter(|&(k, t)| at(&holder, k) == 0 && at(&holder, t) != 0).collect()) {
        if made.len() >= to_sea + most || at(&drains.flow, k) < TRIBUTARY {
            break;
        }
        let path = with_mouth(k, down);
        if path.len() > SHORTEST.1 {
            let joins = at(&holder, down).checked_sub(1);
            take(&path, joins, &mut made, &mut holder);
        }
    }
    let water = |path: &[usize]| path.get(1).map_or(0.0, |&k| at(&drains.flow, k));
    let greatest = made.iter().map(|(p, _)| water(p)).fold(f64::MIN_POSITIVE, f64::max);
    let drawn = made.iter().map(|(path, joins)| River { steps: smoothed(cells, land, path), size: water(path) / greatest, joins: *joins }).collect();
    (drawn, made.into_iter().map(|(path, _)| path.into_iter().skip(1).collect()).collect())
}

/// A course's steps: its cells averaged with their neighbours along it, every [`STRIDE`] or so,
/// its ends kept. A step the averaging took off the land stays at its cell.
fn smoothed(cells: &Cells, land: &[bool], path: &[usize]) -> Vec<GridPoint> {
    let last = path.len().saturating_sub(1);
    let pieces = (last / STRIDE).max(1);
    (0..=pieces)
        .filter_map(|n| {
            let m = n * last / pieces;
            let own = cells.centre(*path.get(m)?);
            let reach = m.min(last - m).min(3);
            let window = path.get(m - reach..=m + reach)?;
            let sum = window.iter().map(|&k| cells.centre(k)).fold((0.0, 0.0), |s, c| (s.0 + c.0, s.1 + c.1));
            let mean = (sum.0 / window.len() as f64, sum.1 / window.len() as f64);
            Some(cells.point(if at(land, cells.holding(mean)) { mean } else { own }))
        })
        .collect()
}

/// Dresses `land` (canonical, the map's corner at the origin; its dry land, without the lakes and
/// rivers on it) for `params` and `seed`, by recipe [`DRESS_RECIPE`]. Refused before any work if a
/// parameter is out of bounds. The result does not depend on `parallel`'s workers.
///
/// The roads' searches charge `meter` with the cells they visit, a few thousand at a time, before
/// going on; when it answers `false` the pass stops with [`WorldgenError::Stopped`].
pub fn dress_land(
    land: &MultiPolygon,
    params: &DressParams,
    seed: Seed,
    limits: &Limits,
    parallel: &(impl Parallel + ?Sized),
    meter: &mut dyn FnMut(u64) -> bool,
) -> Result<Dress, WorldgenError> {
    params.check(limits)?;
    let (w, h) = (params.width.0 * QUANTA_PER_MU as f64, params.height.0 * QUANTA_PER_MU as f64);
    let size = (to_grid(w).unwrap_or(0), to_grid(h).unwrap_or(0));
    if size.0.max(size.1) > limits.max_extent_quanta() {
        return Err(WorldgenError::OutsideLimits { param: "extent" });
    }
    let cell = w.max(h) / f64::from(LONG_CELLS);
    let along = |side: f64| to_grid(side / cell).unwrap_or(1).max(1) as usize;
    let (nx, ny) = (along(w), along(h));
    let cells = Cells { nx: nx + 2, ny: ny + 2, dx: w / nx as f64, dy: h / ny as f64, size };
    let dry = cells.sample(land);
    let area = dry.iter().filter(|&&d| d).count();

    // `waves` of gradient noise along the long side, about −1 to 1.
    let noise = |stage: u64, waves: f64, octaves: u32, k: usize| {
        let per_cell = waves / f64::from(LONG_CELLS);
        fbm2(derive(seed.0, stage), (k % cells.nx) as f64 * per_cell, (k / cells.nx) as f64 * per_cell, 0, octaves, octaves, 0.5)
    };
    let sea: Vec<bool> = dry.iter().map(|d| !d).collect();
    let coast = cells.distance(&sea);
    let (piece, sizes) = cells.pieces(&dry);
    let mut deepest = vec![1.0f64; sizes.len()];
    for (k, &p) in piece.iter().enumerate() {
        if let Some(d) = deepest.get_mut(p).filter(|_| p != 0) {
            *d = d.max(at(&coast, k));
        }
    }
    // How far inland each cell is on its own landmass, 0 to 1.
    let inland: Vec<f64> = piece.iter().zip(&coast).map(|(&p, &c)| if p == 0 { 0.0 } else { c / at(&deepest, p).max(1.0) }).collect();
    let height: Vec<f64> = (0..cells.len())
        .map(|k| {
            if !at(&dry, k) {
                return 0.0;
            }
            let rise = (at(&coast, k) / 18.0).min(1.0);
            let ridge = (1.0 - 2.2 * noise(1, 3.2, 3, k).abs()).clamp(0.0, 1.0);
            rise * rise * (3.0 - 2.0 * rise) * (0.35 * at(&inland, k) + 0.65 * ridge * ridge + 0.05 * noise(2, 12.0, 3, k))
        })
        .collect();
    let ground = |least: f64| (0..cells.len()).filter(|&k| at(&coast, k) > least).collect::<Vec<usize>>();

    let mountains = highest(area, params.mountains, ground(5.0).into_iter().map(|k| (k, at(&height, k))), cells.len());
    let mountains = cells.tidied(&mountains, &dry, 45);
    let from_mountains = cells.distance(&mountains);
    let any_mountain = mountains.contains(&true);
    let hilly = |k: usize| match (any_mountain, at(&from_mountains, k)) {
        (false, _) => Some(at(&height, k)),
        (true, d) if d > 0.0 && d < 12.0 => Some(noise(3, 9.0, 2, k) - d / 16.0),
        _ => None,
    };
    let hills = highest(area, params.hills, ground(3.0).into_iter().filter_map(|k| Some((k, hilly(k)?))), cells.len());
    let open: Vec<bool> = dry.iter().zip(&mountains).map(|(&d, &m)| d && !m).collect();
    let hills = cells.tidied(&hills, &open, 25);
    let open: Vec<bool> = open.iter().zip(&hills).map(|(&o, &h)| o && !h).collect();
    let wet = |k: usize| noise(4, 5.0, 3, k) + 0.35 * (1.0 - at(&inland, k));
    let forests = highest(area, params.forests, ground(3.0).into_iter().filter(|&k| at(&open, k)).map(|k| (k, wet(k))), cells.len());
    let forests = cells.tidied(&forests, &open, 40);
    let north = |k: usize| (k / cells.nx) as f64 / cells.ny as f64 + 0.15 * noise(5, 3.0, 2, k) < 0.4;
    let wooded = |cold: bool| forests.iter().enumerate().map(|(k, &f)| f && north(k) == cold).collect::<Vec<bool>>();

    // The land between the ridges still falls toward its own coast.
    let fall: Vec<f64> = height.iter().zip(&inland).map(|(h, i)| h + 0.12 * i).collect();
    let drains = Drainage::new(&cells, &dry, &fall, |k| 1.0 + 1.5 * at(&height, k).clamp(0.0, 1.0), derive(seed.0, 6));
    let mut left_out = 0u32;
    let mut outlined = |of: &[bool]| {
        cells.outlined(of, limits, parallel).map(|(area, left)| {
            left_out = left_out.saturating_add(left);
            area
        })
    };
    let (river_list, courses) = rivers(&cells, &dry, &drains, params.rivers as usize);
    let mut on_river = vec![false; cells.len()];
    for &k in courses.iter().flatten() {
        if let Some(c) = on_river.get_mut(k) {
            *c = true;
        }
    }
    let covered: Vec<bool> = (0..cells.len()).map(|k| at(&mountains, k) || at(&hills, k) || at(&forests, k)).collect();
    let from_river = cells.distance(&on_river);
    let site = Site { cells: &cells, dry: &dry, coast: &coast, river: &from_river, covered: &cells.grown(&covered, true), height: &height };
    let widths = params.settlement_widths.map(|w| w.0 * QUANTA_PER_MU as f64 / cells.dx.max(cells.dy));
    let (settlements, too_wide) = site.settle(area, params.towns, widths, derive(seed.0, 8));
    let names = match params.names {
        Some(style) => {
            // The land counts too, so the same seed on other land gives other names.
            let mut namer = Namer::styled(derive(seed.0, area as u64), style);
            named(&cells, &mut namer, &settlements, &river_list, [(&mountains, Named::Range), (&forests, Named::Forest)], &dry)
        }
        None => Vec::new(),
    };
    // The roads last, from their own seed, so they move nothing else.
    let greatest = courses.iter().flatten().map(|&k| at(&drains.flow, k)).fold(f64::MIN_POSITIVE, f64::max);
    let river: Vec<f64> = (0..cells.len()).map(|k| if at(&on_river, k) { at(&drains.flow, k) / greatest } else { 0.0 }).collect();
    let shore = roads::Shore::new(&cells, land);
    let ground = roads::Ground {
        cells: &cells,
        dry: &dry,
        shore: &shore,
        height: &height,
        mountains: &mountains,
        hills: &hills,
        forests: &forests,
        river: &river,
        from_river: &from_river,
        drains_to: &drains.to,
    };
    let places: Vec<(usize, SettlementSize)> = settlements.iter().map(|s| (cells.holding((s.at.x as f64, s.at.y as f64)), s.size)).collect();
    let laid = ground.lay(&places, params.roads, derive(seed.0, 9), meter).map_err(|_| WorldgenError::Stopped)?;
    let (mountains, hills) = (outlined(&mountains)?, outlined(&hills)?);
    let (pines, broadleaves) = (outlined(&wooded(true))?, outlined(&wooded(false))?);
    Ok(Dress {
        rivers: river_list,
        mountains,
        hills,
        pines,
        broadleaves,
        asked_rivers: params.rivers,
        left_out,
        settlements,
        asked_towns: params.towns,
        too_wide,
        names,
        roads: laid.roads,
        crossings: laid.crossings,
        roads_cut: laid.cut,
    })
}

/// What a settlement's place is judged by, cell by cell.
struct Site<'a> {
    cells: &'a Cells,
    dry: &'a [bool],
    /// Distances in cells to the sea and to a river's course.
    coast: &'a [f64],
    river: &'a [f64],
    /// Under mountains, hills or forest, or beside them.
    covered: &'a [bool],
    height: &'a [f64],
}

/// Cells from the sea or a river within which a settlement is by it.
const BY_WATER: f64 = 3.0;
/// The fewest cells between two settlements.
const NEAREST_TOWNS: f64 = 5.0;

impl Site<'_> {
    /// How steep the ground is at `k`: the greatest rise to a neighbour.
    fn steep(&self, k: usize) -> f64 {
        let h = at(self.height, k);
        self.cells.around(k).map(|n| (at(self.height, n) - h).abs()).fold(0.0, f64::max)
    }

    /// Up to `most` settlements on `land` cells of dry land, the best placed first, sized by rank: the first
    /// eighth cities, the next third towns, the rest villages, each drawn `widths` cells wide. A size
    /// drawn wider than the map's longer side is not placed: its ranks are passed over, and it is
    /// listed second.
    fn settle(&self, land: usize, most: u32, widths: [f64; 3], seed: u64) -> (Vec<Settlement>, Vec<SettlementSize>) {
        if most == 0 {
            return (Vec::new(), Vec::new());
        }
        let mut ranked: Vec<(usize, f64)> = (0..self.cells.len())
            .filter(|&k| at(self.dry, k) && at(self.coast, k) >= 2.0 && at(self.river, k) >= 1.0 && !at(self.covered, k))
            .map(|k| {
                let water = at(self.coast, k).min(at(self.river, k));
                let near = if water <= BY_WATER { 1.0 } else { BY_WATER / water };
                let flat = 1.0 - (self.steep(k) * 20.0).min(1.0);
                let chance = (hash(seed, k as i64, 1) % 1024) as f64 / 1024.0;
                (k, 2.0 * near + 0.8 * flat + 0.9 * chance)
            })
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        // Apart enough that as many as asked would share the land about evenly.
        let apart = (land as f64 / (f64::from(most) * 3.0)).sqrt().max(NEAREST_TOWNS);
        let n = most as usize;
        let (cities, towns) = ((n / 8).max(1), (n + 1) / 3);
        let size_of = |rank: usize| {
            if rank < cities {
                SettlementSize::City
            } else if rank < cities + towns {
                SettlementSize::Town
            } else {
                SettlementSize::Village
            }
        };
        let width = |size: SettlementSize| match size {
            SettlementSize::City => widths[0],
            SettlementSize::Town => widths[1],
            SettlementSize::Village => widths[2],
        };
        let longest = (self.cells.nx.max(self.cells.ny) - 2) as f64;
        let too_wide: Vec<SettlementSize> =
            [SettlementSize::City, SettlementSize::Town, SettlementSize::Village].into_iter().filter(|&s| width(s) > longest).collect();
        let mut chosen: Vec<(usize, SettlementSize)> = Vec::new();
        // The rank the next settlement takes, past the sizes too wide to place.
        let mut rank = 0;
        for (k, _) in ranked {
            while rank < n && too_wide.contains(&size_of(rank)) {
                rank += 1;
            }
            if rank >= n {
                break;
            }
            let size = size_of(rank);
            let (i, j) = ((k % self.cells.nx) as f64, (k / self.cells.nx) as f64);
            let far = |&(c, other): &(usize, SettlementSize)| {
                let (x, y) = ((c % self.cells.nx) as f64 - i, (c / self.cells.nx) as f64 - j);
                let least = apart.max(0.55 * (width(size) + width(other)));
                x * x + y * y >= least * least
            };
            if chosen.iter().all(far) {
                chosen.push((k, size));
                rank += 1;
            }
        }
        let placed = chosen
            .into_iter()
            .map(|(k, size)| Settlement {
                at: self.cells.point(self.cells.centre(k)),
                size,
                by_sea: at(self.coast, k) <= BY_WATER,
                by_river: at(self.river, k) <= BY_WATER,
            })
            .collect();
        (placed, too_wide)
    }
}

/// The most rivers, ranges, forests, enclosed waters and seas named, each kind: a map of names is hard to read.
const MOST_NAMED: [usize; 5] = [3, 2, 2, 2, 2];
/// The most names one pass gives.
pub const MAX_NAMES: usize = MAX_TOWNS as usize + 3 + 2 + 2 + 2 + 2;
/// The fewest cells a named range or forest has, and the least share of the land; the fewest an enclosed water has.
const NAMED_AREA: (usize, usize) = (40, 40);
const NAMED_LAKE: usize = 60;
/// A river is named when it carries this share of the greatest's water.
const NAMED_RIVER: f64 = 0.3;
/// The open sea is named where it is at least this many cells from land and, besides [`EDGE`], from the map's edge.
const OPEN_SEA: f64 = 6.0;
const EDGE: f64 = 12.0;

/// The names of the settlements, the greater rivers, the larger `areas` and the waters, each at its place.
fn named(cells: &Cells, namer: &mut Namer, settlements: &[Settlement], rivers: &[River], areas: [(&Vec<bool>, Named); 2], dry: &[bool]) -> Vec<PlaceName> {
    let mut out = Vec::new();
    for (n, s) in settlements.iter().enumerate() {
        let kind = match s.size {
            SettlementSize::City => NameKind::City,
            _ if s.by_sea => NameKind::Harbour,
            _ if s.by_river => NameKind::Ford,
            SettlementSize::Town => NameKind::Town,
            SettlementSize::Village => NameKind::Village,
        };
        out.push(PlaceName { text: namer.name(kind), named: Named::Settlement(n), at: s.at });
    }
    let [most_rivers, most_areas, _, most_lakes, most_seas] = MOST_NAMED;
    let mut great: Vec<(usize, &River)> = rivers.iter().enumerate().filter(|(_, r)| r.joins.is_none() && r.size >= NAMED_RIVER).collect();
    great.truncate(most_rivers);
    for (n, river) in great {
        if let Some(&at_) = river.steps.get(river.steps.len() / 2) {
            out.push(PlaceName { text: namer.name(NameKind::River), named: Named::River(n), at: at_ });
        }
    }
    for (of, named) in areas {
        let kind = if named == Named::Range { NameKind::Range } else { NameKind::Forest };
        let land = dry.iter().filter(|&&d| d).count();
        for (k, _) in middles(cells, of, NAMED_AREA.0.max(land / NAMED_AREA.1), most_areas) {
            out.push(PlaceName { text: namer.name(kind), named, at: cells.point(cells.centre(k)) });
        }
    }
    // The waters: the open sea (the water that reaches the map's edge) where it is widest, and enclosed ones.
    let water: Vec<bool> = (0..cells.len()).map(|k| !at(dry, k)).collect();
    let from_land = cells.distance(dry);
    let (piece, sizes) = cells.pieces(&water);
    let open = at(&piece, 0);
    let inside = |k: usize| {
        let (i, j) = (k % cells.nx, k / cells.nx);
        i > 1 && j > 1 && i + 2 < cells.nx && j + 2 < cells.ny
    };
    // Where the water is widest, but not out at the map's edge, where a name would be cut.
    let from_edge = |k: usize| {
        let (i, j) = (k % cells.nx, k / cells.nx);
        i.min(j).min(cells.nx - 1 - i).min(cells.ny - 1 - j) as f64
    };
    let open_at = |k: usize| at(&from_land, k).min(from_edge(k) - EDGE);
    let mut widest: Vec<usize> = (0..cells.len()).filter(|&k| at(&piece, k) == open && inside(k) && open_at(k) >= OPEN_SEA).collect();
    widest.sort_by(|&a, &b| open_at(b).total_cmp(&open_at(a)).then(a.cmp(&b)));
    let mut seas: Vec<usize> = Vec::new();
    let apart = (cells.nx.max(cells.ny) / 3) as f64;
    for k in widest {
        if seas.len() >= most_seas {
            break;
        }
        let far = |&c: &usize| {
            let (x, y) = ((c % cells.nx) as f64 - (k % cells.nx) as f64, (c / cells.nx) as f64 - (k / cells.nx) as f64);
            x * x + y * y >= apart * apart
        };
        if seas.iter().all(far) {
            seas.push(k);
        }
    }
    for k in seas {
        out.push(PlaceName { text: namer.name(NameKind::Sea), named: Named::Sea, at: cells.point(cells.centre(k)) });
    }
    let mut lakes: Vec<(usize, usize)> = (1..sizes.len()).filter(|&p| p != open && at(&sizes, p) >= NAMED_LAKE).map(|p| (p, at(&sizes, p))).collect();
    lakes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    lakes.truncate(most_lakes);
    for (p, _) in lakes {
        let deepest = (0..cells.len()).filter(|&k| at(&piece, k) == p).max_by(|&a, &b| at(&from_land, a).total_cmp(&at(&from_land, b)).then(b.cmp(&a)));
        if let Some(k) = deepest {
            out.push(PlaceName { text: namer.name(NameKind::Lake), named: Named::Lake, at: cells.point(cells.centre(k)) });
        }
    }
    out
}

/// The cell nearest the middle of each of the `most` largest pieces of `of` with at least `least` cells, the
/// largest first; with each piece's size.
fn middles(cells: &Cells, of: &[bool], least: usize, most: usize) -> Vec<(usize, usize)> {
    let (piece, sizes) = cells.pieces(of);
    let mut large: Vec<(usize, usize)> = (1..sizes.len()).filter(|&p| at(&sizes, p) >= least).map(|p| (p, at(&sizes, p))).collect();
    large.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    large.truncate(most);
    large
        .into_iter()
        .filter_map(|(p, size)| {
            let members: Vec<usize> = (0..cells.len()).filter(|&k| at(&piece, k) == p).collect();
            let n = members.len() as f64;
            let (sx, sy) = members.iter().fold((0.0, 0.0), |s, &k| (s.0 + (k % cells.nx) as f64, s.1 + (k / cells.nx) as f64));
            let (mx, my) = (sx / n, sy / n);
            let off = |k: usize| {
                let (x, y) = ((k % cells.nx) as f64 - mx, (k / cells.nx) as f64 - my);
                x * x + y * y
            };
            members.into_iter().min_by(|&a, &b| off(a).total_cmp(&off(b)).then(a.cmp(&b))).map(|k| (k, size))
        })
        .collect()
}
