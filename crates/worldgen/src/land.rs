//! The land generator (HP-08, recipe [`LAND_RECIPE`]): parameters and a seed to land on a map
//! of a given extent, as one canonical region.
//!
//! **How.** A field over a regular grid (HP-08 D-f) is the highest of one shape per landmass
//! (seeded centres spread apart and kept off the border, sizes from the size spread, each a few
//! lobes melted together with gulfs between them, sunk towards its neighbours' ground so a strait
//! stays open), its domain warped by low noise, plus gradient noise in two bands (broad shape, and fine coast detail scaled
//! by roughness and by a slow "ruggedness" field so some coasts run smooth and others jagged),
//! minus a fall near the map's border, its width varied by noise. Land is where the field is above a level, and the level is
//! found by bisection on the land's exact area (HP-08 D-q), so the land share is met; the land is
//! the contour at that level (marching squares), put on the grid and made canonical by `geom`.
//! Cleanup (below) can move the share by more than its tolerance, so the share is measured after
//! it and the level fitted again against the cleaned land when it is off by more than half a point.
//!
//! **Continuity.** The field depends on the seed, the extent, the landmass count, the detail and
//! (smoothly) the other parameters; the noise frequencies do not depend on the share, so moving the
//! share moves only the level and the cones' sizes a little, and the coast with them
//! (HP-08 requirement 3). Changing the landmass count or the detail redraws.
//!
//! **What is reported** ([`LandReport`]): the share made against the share asked (past
//! [`SHARE_TOLERANCE`], when many landmasses are too small to keep at the detail, it says so), the landmasses made against those asked
//! (merged or missing ones are reported, never hidden), islets, and islets left out to stay within
//! [`MAX_RINGS`]. Specks below a few grid cells, of land or of water, are not kept (HP-08 edge
//! case 10); that rule is stated here and in the card.

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::seed::Seed;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::units::QUANTA_PER_MU;
use fantasymapcraft_base::{Limits, Message, Parallel, parallel};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, boolean};

use crate::error::{WorldgenError, count, number};
use crate::ground::Ground;
use crate::march::Grid;
use crate::noise::{Stream, derive, fbm2};
use crate::{MAX_RINGS, MAX_VERTICES, Recipe};

/// The land generator's recipe. Its version changes whenever its output for some input does.
pub const LAND_RECIPE: Recipe = Recipe { id: "worldgen.land", version: 3 };

/// The smallest side of the map, in map units.
pub const MIN_SIDE_MU: f64 = 16.0;
/// The most landmasses one generation asks for.
pub const MAX_LANDMASSES: u32 = 64;
/// The detail levels: the grid's long side has `64 · detail` cells.
pub const MAX_DETAIL: u32 = 10;
/// The longest side over the shortest.
pub const MAX_ASPECT: f64 = 16.0;
/// How far the share made may be from the share asked (E7.2): two points of the map. Past it,
/// [`LandReport::note`] says so.
pub const SHARE_TOLERANCE: f64 = 0.02;

/// What the land generator is asked for (HP-08 §2). Every field is checked by
/// [`LandParams::check`] before any work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandParams {
    /// The map's width and height; land lies in `[0, width] × [0, height]`. From
    /// [`MIN_SIDE_MU`] to the map's limits, at most [`MAX_ASPECT`] to one.
    pub width: Mu,
    pub height: Mu,
    /// The share of the map that is land, 0 to 1 (lakes count as water).
    pub land_share: f64,
    /// 0 to 1: how broken the coast is, from smooth to jagged with many islets.
    pub roughness: f64,
    /// 1 to [`MAX_LANDMASSES`]: how many landmasses to make.
    pub landmasses: u32,
    /// 0 to 1: 0 makes the landmasses alike in size, 1 makes one large and the rest smaller.
    pub size_spread: f64,
    /// 1 to [`MAX_DETAIL`]: the field's resolution, and with it the coast's finest detail.
    pub detail: u32,
}

impl Default for LandParams {
    fn default() -> Self {
        Self { width: Mu(1000.0), height: Mu(700.0), land_share: 0.4, roughness: 0.5, landmasses: 3, size_spread: 0.5, detail: 4 }
    }
}

impl LandParams {
    /// `Ok` if every parameter is within its bounds and the extent within `limits`.
    pub fn check(&self, limits: &Limits) -> Result<(), WorldgenError> {
        let max_side = limits.max_extent_mu() as f64;
        number("width", self.width.0, MIN_SIDE_MU, max_side)?;
        number("height", self.height.0, MIN_SIDE_MU, max_side)?;
        let aspect = self.width.0.max(self.height.0) / self.width.0.min(self.height.0);
        number("aspect", aspect, 1.0, MAX_ASPECT)?;
        number("land_share", self.land_share, 0.0, 1.0)?;
        number("roughness", self.roughness, 0.0, 1.0)?;
        count("landmasses", self.landmasses, 1, MAX_LANDMASSES)?;
        number("size_spread", self.size_spread, 0.0, 1.0)?;
        count("detail", self.detail, 1, MAX_DETAIL)?;
        Ok(())
    }
}

/// Generated land and what was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Land {
    pub land: MultiPolygon,
    pub report: LandReport,
}

/// What a generation made, for the person who asked (HP-08 requirement 2).
#[derive(Clone, Debug, PartialEq)]
pub struct LandReport {
    /// The share of the map that is land, and the share asked for.
    pub land_share: f64,
    pub asked_share: f64,
    /// Landmasses asked for and made (a landmass: a quarter of the smallest one asked, or more).
    pub asked: u32,
    pub landmasses: u32,
    /// Smaller pieces of land kept.
    pub islets: u32,
    /// Islets left out so the land keeps at most [`MAX_RINGS`] rings.
    pub left_out: u32,
    /// The land's vertices.
    pub vertices: usize,
}

impl LandReport {
    /// Whether the share made is within [`SHARE_TOLERANCE`] of the share asked.
    pub fn share_met(&self) -> bool {
        (self.land_share - self.asked_share).abs() <= SHARE_TOLERANCE
    }

    /// What the person should be told, the first that applies: a land share past its tolerance,
    /// islets left out, or a landmass count other than the one asked. `None` when the land is as
    /// asked.
    pub fn note(&self) -> Option<Message> {
        if !self.share_met() {
            let percent = |share: f64| to_grid(share * 100.0).unwrap_or(0);
            return Some(
                Message::new(
                    "Made {made} % land of the {asked} % asked for: at this detail so many landmasses are too small to keep. Raise the detail, ask for fewer landmasses or change the land share.",
                )
                .with("made", percent(self.land_share))
                .with("asked", percent(self.asked_share)),
            );
        }
        if self.left_out > 0 {
            return Some(Message::plural(
                "{n} islet was left out to keep the land within its limits.",
                "{n} islets were left out to keep the land within its limits.",
                self.left_out.into(),
            ));
        }
        (self.landmasses != self.asked).then(|| {
            Message::new("Made {made} landmasses of the {asked} asked for: at this land share and roughness some merged, split or were too small.")
                .with("made", self.landmasses)
                .with("asked", self.asked)
        })
    }
}

/// A seeded ellipse: centre, radius, turn and proportion, in units of the map's long side.
struct Cone {
    cx: f64,
    cy: f64,
    r: f64,
    cos: f64,
    sin: f64,
    aspect: f64,
}

impl Cone {
    /// 1 at the centre, 0 at the radius, falling on beyond it.
    fn height(&self, x: f64, y: f64) -> f64 {
        let (dx, dy) = (x - self.cx, y - self.cy);
        let (u, v) = (dx * self.cos + dy * self.sin, dy * self.cos - dx * self.sin);
        let (u, v) = (u / self.aspect, v * self.aspect);
        1.0 - (u * u + v * v).sqrt() / self.r
    }
}

/// One landmass: a few lobes about its centre, melted together, with gulfs reaching in between.
struct Mass {
    cx: f64,
    cy: f64,
    /// The radius of a disc of its share of the land.
    r: f64,
    lobes: Vec<Cone>,
    gulfs: Vec<Cone>,
}

/// Over what difference of height two lobes melt together, and how deep a gulf is.
const MELT: f64 = 0.35;
const GULF_DEPTH: f64 = 1.1;

impl Mass {
    /// The landmass of radius `r` about `(cx, cy)`, drawn from `shapes`; `fine` for one of few, which
    /// is large enough on the map to show its shape.
    fn new(shapes: &mut Stream, (cx, cy): (f64, f64), r: f64, fine: bool) -> Mass {
        let turn = shapes.unit();
        let about = |away: f64, at: f64, size: f64, aspect: f64, lean: f64| {
            let (sin, cos) = canon_sin_cos(at);
            let (lean_sin, lean_cos) = canon_sin_cos(at + lean);
            Cone { cx: cx + away * cos, cy: cy + away * sin, r: size, cos: lean_cos, sin: lean_sin, aspect }
        };
        let (count, gulfs) = if fine { (5u32, 2u32) } else { (3, 1) };
        let mut lobes = Vec::with_capacity(count as usize);
        for k in 0..count {
            let at = turn + (f64::from(k) + shapes.range(-0.3, 0.3)) / f64::from(count);
            lobes.push(about(r * shapes.range(0.4, 0.95), at, r * shapes.range(0.42, 0.85), shapes.range(0.8, 1.6), shapes.range(-0.1, 0.1)));
        }
        let first = shapes.unit();
        let gulfs = (0..gulfs)
            .map(|k| {
                let at = first + f64::from(k) * shapes.range(0.3, 0.6);
                about(r * shapes.range(0.8, 1.35), at, r * shapes.range(0.2, 0.5), shapes.range(0.9, 1.7), shapes.range(-0.12, 0.12))
            })
            .collect();
        Mass { cx, cy, r, lobes, gulfs }
    }

    /// The height of a plain disc of its share of the land.
    fn disc(&self, x: f64, y: f64) -> f64 {
        let (dx, dy) = (x - self.cx, y - self.cy);
        1.0 - (dx * dx + dy * dy).sqrt() / self.r
    }

    fn height(&self, x: f64, y: f64) -> f64 {
        let melt = |a: f64, b: f64| {
            let near = (1.0 - (a - b).abs() / MELT).max(0.0);
            a.max(b) + 0.25 * MELT * near * near
        };
        // Each lobe is measured in the landmass's own radius, so a small lobe is as steep as a large one.
        let land = self.lobes.iter().map(|l| l.height(x, y) * l.r / self.r).fold(f64::NEG_INFINITY, melt);
        let sea: f64 = self.gulfs.iter().map(|g| g.height(x, y).max(0.0)).map(|d| d * (2.0 - d)).fold(0.0, f64::max);
        land - GULF_DEPTH * sea
    }
}

/// How far a landmass sinks at the border of its territory, where its disc and another's are as
/// high, and over what difference of their heights.
const STRAIT_DEPTH: f64 = 1.8;
const STRAIT_WIDTH: f64 = 0.3;
/// Up to how many landmasses each has its full number of lobes and gulfs.
const FINE: usize = 12;
/// How far the field falls at the map's border.
const BORDER_FALL: f64 = 3.0;
/// How often its width changes along the border, per map's long side.
const BORDER_FREQ: f64 = 3.5;

/// How far in the coast falls off from an area's edge, in parts of its widest place: more than from the map's border, for
/// an area is drawn by hand and its land should not look cut out along it.
const AREA_MARGIN: f64 = 0.32;
/// How far the field sinks a margin's width outside an area.
const OUTSIDE_FALL: f64 = 60.0;
/// How many places are drawn, at most, for a landmass's centre in an area, which may fill little of its box.
const MOST_TRIES: usize = 256;

/// Stage keys of the seed's streams.
const CENTRES: u64 = 1;
const SHAPES: u64 = 2;
const WARP_X: u64 = 3;
const WARP_Y: u64 = 4;
const DETAIL: u64 = 5;
const RUGGED: u64 = 6;
const BORDER: u64 = 7;

/// The field: everything that depends on the parameters, computed once per generation.
struct Field {
    masses: Vec<Mass>,
    /// The map in units of its long side.
    w: f64,
    h: f64,
    warp: f64,
    warp_freq: f64,
    freq: f64,
    octaves: u32,
    persistence: f64,
    low: f64,
    high: f64,
    rugged_freq: f64,
    margin: f64,
    border_freq: f64,
    seed: u64,
    /// The area the land keeps to, else the map's border.
    ground: Option<Ground>,
}

impl Field {
    fn new(p: &LandParams, ground: Option<Ground>, seed: Seed, long_cells: f64) -> Field {
        let long = p.width.0.max(p.height.0);
        let (w, h) = (p.width.0 / long, p.height.0 / long);
        let n = p.landmasses as usize;
        let area = ground.as_ref().map_or(w * h, |g| g.size);
        // How wide it is, across the widest place of an area.
        let across = ground.as_ref().map_or(w.min(h), |g| 2.0 * g.deepest);
        let pi = std::f64::consts::PI;
        // Sizes that do not depend on the share set the noise's scale, so the share moves the
        // coast without reshuffling it.
        let r_ref = (0.35 * area / (pi * n as f64)).sqrt();
        let share = p.land_share.max(0.02);
        let weights: Vec<f64> = (0..n).map(|k| 1.0 / (1.0 + 2.0 * p.size_spread * k as f64)).collect();
        let total: f64 = weights.iter().sum();

        // Centres: best of twelve candidates, farthest from those placed (Mitchell), inside a
        // margin; they depend only on the seed, the count and the extent.
        // Few large landmasses keep off the border, or their coasts would run along it.
        let margin = (0.8 * r_ref).clamp(0.1 * across, 0.4 * across);
        let middle = ground.as_ref().map_or((w / 2.0, h / 2.0), |g| g.middle);
        let mut stream = Stream::new(derive(seed.0, CENTRES));
        let mut centres: Vec<(f64, f64)> = Vec::with_capacity(n);
        for k in 0..n {
            let tries = if k == 0 { 1 } else { 12 };
            let mut best: Option<(f64, (f64, f64))> = None;
            let mut fit = 0;
            for _ in 0..if ground.is_some() { MOST_TRIES } else { tries } {
                let c = match &ground {
                    None => (stream.range(margin, w - margin), stream.range(margin, h - margin)),
                    Some(g) => {
                        let c = (stream.range(0.0, w), stream.range(0.0, h));
                        if fit == tries || g.depth(c.0, c.1) < margin.min(0.6 * g.deepest) {
                            continue;
                        }
                        fit += 1;
                        c
                    }
                };
                let gap = centres.iter().map(|&(x, y)| (x - c.0) * (x - c.0) + (y - c.1) * (y - c.1)).fold(f64::INFINITY, f64::min);
                if best.is_none_or(|(g, _)| gap > g) {
                    best = Some((gap, c));
                }
            }
            centres.push(best.map_or(middle, |(_, c)| c));
        }
        // The largest landmass goes nearest the middle of the map.
        let mut order: Vec<usize> = (0..n).collect();
        let to_middle = |c: (f64, f64)| (c.0 - middle.0) * (c.0 - middle.0) + (c.1 - middle.1) * (c.1 - middle.1);
        let centre = |k: usize| centres.get(k).copied().unwrap_or(middle);
        order.sort_by(|&a, &b| to_middle(centre(a)).total_cmp(&to_middle(centre(b))).then(a.cmp(&b)));
        let mut shapes = Stream::new(derive(seed.0, SHAPES));
        let mut masses: Vec<Mass> = Vec::with_capacity(n);
        for (rank, &k) in order.iter().enumerate() {
            let (cx, cy) = centre(k);
            let weight = weights.get(rank).copied().unwrap_or(1.0);
            let r = (share * area * weight / total / pi).sqrt();
            masses.push(Mass::new(&mut shapes, (cx, cy), r, n <= FINE));
        }

        let freq = 1.0 / (1.2 * r_ref);
        // Octaves until the finest lattice step is about two grid cells.
        let mut octaves = 1u32;
        while octaves < 10 && freq * f64::from(1u32 << octaves) <= long_cells / 2.0 {
            octaves += 1;
        }
        let rough = p.roughness;
        Field {
            masses,
            w,
            h,
            warp: r_ref * (0.5 + 0.4 * rough),
            warp_freq: 1.0 / (1.5 * r_ref),
            freq,
            octaves: octaves.max(3),
            persistence: 0.45 + 0.2 * rough,
            low: 0.35 + 0.25 * rough,
            high: 0.15 + 1.6 * rough,
            rugged_freq: 1.0 / (2.0 * r_ref),
            margin: if ground.is_some() { AREA_MARGIN } else { 0.14 } * across,
            border_freq: if ground.is_some() { 1.6 / across } else { BORDER_FREQ },
            seed: seed.0,
            ground,
        }
    }

    fn at(&self, x: f64, y: f64) -> f64 {
        let s = self.seed;
        let (wf, f) = (self.warp_freq, self.freq);
        let wx = x + self.warp * fbm2(derive(s, WARP_X), x * wf, y * wf, 0, 4, 4, 0.55);
        let wy = y + self.warp * fbm2(derive(s, WARP_Y), x * wf, y * wf, 0, 4, 4, 0.55);
        // Each landmass keeps to its own territory, the ground its disc rises highest over: towards
        // and past the border of it the landmass sinks, so neighbours keep a strait between them
        // unless the share fills it, however far their lobes reach.
        let discs = self.masses.iter().map(|m| m.disc(wx, wy));
        let (first, second) = discs.fold((f64::NEG_INFINITY, f64::NEG_INFINITY), |(a, b), v| if v > a { (v, a) } else { (a, b.max(v)) });
        let mut cone = f64::NEG_INFINITY;
        for mass in &self.masses {
            let own = mass.disc(wx, wy);
            let gap = (own - if own < first { first } else { second }) / STRAIT_WIDTH;
            // Two borders away it is far below any land there.
            if gap > -2.0 {
                let sunk = (1.0 - gap).max(0.0);
                cone = cone.max(mass.height(wx, wy) - STRAIT_DEPTH * sunk * sunk);
            }
        }
        let (o, pers) = (self.octaves, self.persistence);
        let low = fbm2(derive(s, DETAIL), x * f, y * f, 0, 2, o, pers);
        let high = fbm2(derive(s, DETAIL), x * f, y * f, 2, o - 2, o, pers);
        let rf = self.rugged_freq;
        let rugged = (0.6 + 1.2 * fbm2(derive(s, RUGGED), x * rf, y * rf, 0, 2, 2, 0.5)).clamp(0.1, 1.0);
        // The border's fall, its width varied by the slow field so the coast along it is not straight.
        let border = self.ground.as_ref().map_or_else(|| x.min(self.w - x).min(y).min(self.h - y), |g| g.depth(x, y));
        let edge = border + 1.2 * self.margin * fbm2(derive(s, BORDER), x * self.border_freq, y * self.border_freq, 0, 3, 3, 0.5);
        let fall = if edge < self.margin { BORDER_FALL * ((self.margin - edge) / self.margin) * ((self.margin - edge) / self.margin) } else { 0.0 };
        // Past an area's edge the field sinks fast, so the level is fitted on the area's own ground.
        let past = if self.ground.is_some() { OUTSIDE_FALL * (-border).max(0.0) / self.margin } else { 0.0 };
        cone + self.low * low + self.high * rugged * high - fall - past
    }
}

/// Generates land for `params` and `seed` (recipe [`LAND_RECIPE`]). Rows of the field and of the
/// contour run on `parallel`'s workers; the result does not depend on how many there are.
/// Refused before any work if a parameter is out of bounds, and after the contour if the land
/// would have more than [`MAX_VERTICES`] points.
pub fn generate_land(params: &LandParams, seed: Seed, limits: &Limits, parallel: &(impl Parallel + ?Sized)) -> Result<Land, WorldgenError> {
    make(params, None, seed, limits, parallel)
}

/// [`generate_land`] kept to `area`, which lies in the box `params` gives the sides of: all of the
/// land is in it, the coast falls off towards its edge as it does towards the map's border, and the
/// land share is of its ground.
pub fn generate_land_within(
    params: &LandParams,
    area: &MultiPolygon,
    seed: Seed,
    limits: &Limits,
    parallel: &(impl Parallel + ?Sized),
) -> Result<Land, WorldgenError> {
    make(params, Some(area), seed, limits, parallel)
}

fn make(params: &LandParams, within: Option<&MultiPolygon>, seed: Seed, limits: &Limits, parallel: &(impl Parallel + ?Sized)) -> Result<Land, WorldgenError> {
    params.check(limits)?;
    let (wq, hq) = (params.width.0 * QUANTA_PER_MU as f64, params.height.0 * QUANTA_PER_MU as f64);
    let (wq_i, hq_i) = (to_grid(wq).unwrap_or(0), to_grid(hq).unwrap_or(0));
    for v in [wq_i, hq_i] {
        if v > limits.max_extent_quanta() {
            return Err(WorldgenError::OutsideLimits { param: "extent" });
        }
    }
    let empty = |asked| Land {
        land: MultiPolygon::empty(),
        report: LandReport { land_share: 0.0, asked_share: params.land_share, asked, landmasses: 0, islets: 0, left_out: 0, vertices: 0 },
    };
    if params.land_share == 0.0 || within.is_some_and(MultiPolygon::is_empty) {
        return Ok(empty(params.landmasses));
    }

    // The grid: 64 · detail cells on the long side.
    let long_cells = f64::from(64 * params.detail);
    let long = params.width.0.max(params.height.0);
    let cells = |side: f64| (to_grid(long_cells * side / long).unwrap_or(8)).max(8) as usize;
    let (nx, ny) = (cells(params.width.0) + 1, cells(params.height.0) + 1);
    let sides = (params.width.0 / long, params.height.0 / long);
    let ground = within.map(|area| Ground::new(area, long * QUANTA_PER_MU as f64, sides, parallel));
    let field = Field::new(params, ground, seed, long_cells);
    let (w, h) = (field.w, field.h);
    let rows: Vec<usize> = (0..ny).collect();
    let values: Vec<f64> = parallel::map(parallel, &rows, |&j| {
        let y = j as f64 / (ny - 1) as f64 * h;
        (0..nx).map(|i| field.at(i as f64 / (nx - 1) as f64 * w, y)).collect::<Vec<f64>>()
    })
    .into_iter()
    .flatten()
    .collect();
    let grid = Grid { nx, ny, dx: wq / (nx - 1) as f64, dy: hq / (ny - 1) as f64, values };

    // The level whose land has the asked share: bisection on the exact area of the contour, then
    // the cleanup below (specks, islets past the ring limit). Cleanup can take away or add more
    // than the tolerance (many small landmasses at low detail), so the share is measured again
    // after it and, while it is off by more than half a point, the bisection's aim is moved by the
    // difference and the level fitted again (a few rounds); the closest result is kept, and the
    // report says when even that misses the tolerance.
    let long_q = long * QUANTA_PER_MU as f64;
    let whole = wq * hq;
    let map = field.ground.as_ref().map_or(whole, |g| g.size * long_q * long_q);
    let target = params.land_share * map;
    let (min, max) = grid.values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    let speck = 12.0 * grid.dx * grid.dy;
    let smallest = field.masses.iter().map(|m| m.r).fold(f64::INFINITY, f64::min);
    let landmass = 0.25 * std::f64::consts::PI * smallest * smallest * long_q * long_q;
    let mut aim = target;
    let mut best: Option<Cleaned> = None;
    for _ in 0..REFITS {
        let (mut lo, mut hi) = (min - 1.0, max);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if grid.area_above(mid, parallel) > aim {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let made = clean(&grid, 0.5 * (lo + hi), (wq_i, hq_i), within, speck, limits, parallel)?;
        let off = made.area - target;
        if best.as_ref().is_none_or(|b| off.abs() < (b.area - target).abs()) {
            best = Some(made);
        }
        if off.abs() <= 0.005 * map {
            break;
        }
        aim = (aim - off).clamp(0.0, whole);
    }
    let Some(Cleaned { polygons, left_out, area: made }) = best else { return Ok(empty(params.landmasses)) };
    let landmasses = polygons.iter().filter(|(a, _)| *a >= landmass).count();
    let islets = polygons.len() - landmasses;
    let land = MultiPolygon::new(polygons.into_iter().map(|(_, p)| p));
    let vertices = land.rings().map(|r| r.points().len()).sum();
    Ok(Land {
        report: LandReport {
            land_share: made / map,
            asked_share: params.land_share,
            asked: params.landmasses,
            landmasses: u32::try_from(landmasses).unwrap_or(u32::MAX),
            islets: u32::try_from(islets).unwrap_or(u32::MAX),
            left_out,
            vertices,
        },
        land,
    })
}

/// Rounds of fitting the level against the cleaned land.
const REFITS: usize = 5;

/// The land at one level after cleanup: its polygons largest first with their areas, the islets
/// left out for the ring limit, and its area in square quanta.
struct Cleaned {
    polygons: Vec<(f64, Polygon)>,
    left_out: u32,
    area: f64,
}

/// The contour of `grid` at `level`, made canonical, without specks of land or water below
/// `speck`, and with islets past [`MAX_RINGS`] left out (largest kept first); what of it is `within`.
fn clean(
    grid: &Grid,
    level: f64,
    (wq, hq): (i64, i64),
    within: Option<&MultiPolygon>,
    speck: f64,
    limits: &Limits,
    parallel: &(impl Parallel + ?Sized),
) -> Result<Cleaned, WorldgenError> {
    let loops: Vec<Vec<GridPoint>> = grid
        .contours(level, parallel)
        .into_iter()
        .map(|ring| ring.into_iter().map(|(x, y)| GridPoint::new(to_grid(x).unwrap_or(0).clamp(0, wq), to_grid(y).unwrap_or(0).clamp(0, hq))).collect())
        .collect();
    if loops.iter().map(Vec::len).sum::<usize>() > MAX_VERTICES {
        return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
    }
    let region = MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default())?;
    let (mut polygons, mut left_out) = keep_largest(&region, [speck; 2], MAX_RINGS, usize::MAX);
    if let Some(area) = within {
        let whole = MultiPolygon::new(polygons.into_iter().map(|(_, p)| p));
        let region = boolean(&whole, area, BoolOp::Intersection, limits, &BooleanBudget::default())?;
        if region.rings().map(|r| r.points().len()).sum::<usize>() > MAX_VERTICES {
            return Err(WorldgenError::TooDetailed { cap: MAX_VERTICES });
        }
        // A small hole left now is the area's: no land goes there.
        let (kept, more) = keep_largest(&region, [speck, 0.0], MAX_RINGS, usize::MAX);
        polygons = kept;
        left_out = left_out.saturating_add(more);
    }
    let made = polygons.iter().map(|(a, _)| a).sum();
    Ok(Cleaned { polygons, left_out, area: made })
}

/// The polygons of `region` with their areas, the largest first, without land below the first of
/// `specks` or water below the second, as many as fit in `max_rings` and `max_points`; and how many did not fit.
pub(crate) fn keep_largest(region: &MultiPolygon, specks: [f64; 2], max_rings: usize, max_points: usize) -> (Vec<(f64, Polygon)>, u32) {
    let area = |twice: i128| twice as f64 / 2.0;
    let mut kept: Vec<(f64, Polygon)> = region
        .polygons()
        .iter()
        .filter(|p| area(p.outer().twice_area()) >= specks[0])
        .map(|p| {
            let holes = p.holes().iter().filter(|r| -area(r.twice_area()) >= specks[1]).cloned();
            let p = Polygon::new(p.outer().clone(), holes);
            (area(p.twice_area()), p)
        })
        .collect();
    kept.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.outer().cmp(b.1.outer())));
    let (mut rings, mut points, mut left_out, mut polygons) = (0usize, 0usize, 0u32, Vec::new());
    for (a, p) in kept {
        let (r, n) = p.rings().fold((0, 0), |(r, n), ring| (r + 1, n + ring.points().len()));
        if rings + r > max_rings || points + n > max_points {
            left_out += 1;
            continue;
        }
        rings += r;
        points += n;
        polygons.push((a, p));
    }
    (polygons, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct InOrder;

    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            (0..n).for_each(job);
        }
    }

    #[test]
    fn cleanup_counts_omitted_polygons_and_reports_dropped_islets() -> Result<(), Box<dyn std::error::Error>> {
        // Separated peaks give one polygon each, with no specks or holes. This exercises the
        // actual cleanup boundary without depending on noise producing enough small islands.
        let side = 2 * (MAX_RINGS.isqrt() + 2) + 1;
        let mut values = vec![0.0; side * side];
        let mut peaks = 0usize;
        for y in (1..side - 1).step_by(2) {
            for x in (1..side - 1).step_by(2) {
                values[y * side + x] = 1.0;
                peaks += 1;
            }
        }
        let grid = Grid { nx: side, ny: side, dx: 100.0, dy: 100.0, values };
        let extent = (side as i64 - 1) * 100;
        let cleaned = clean(&grid, 0.5, (extent, extent), None, 0.0, &Limits::default(), &InOrder)?;
        assert!(peaks > MAX_RINGS);
        assert_eq!(cleaned.polygons.len(), MAX_RINGS, "cleanup fills the ring budget");
        let omitted = peaks - cleaned.polygons.len();
        assert!(omitted > 0, "the fixture must actually drop polygons");
        assert_eq!(cleaned.left_out as usize, omitted, "every omitted polygon is reported");
        let share = cleaned.area / (extent as f64 * extent as f64);
        let mut report = LandReport {
            land_share: share,
            asked_share: share,
            asked: 1,
            landmasses: 1,
            islets: (cleaned.polygons.len() - 1) as u32,
            left_out: cleaned.left_out,
            vertices: cleaned.polygons.iter().map(|(_, p)| p.outer().points().len()).sum(),
        };
        assert!(report.share_met());
        assert_eq!(report.landmasses, report.asked);
        let notice = report.note().ok_or("actual drops must have a notice")?;
        assert_eq!(notice.plural_form().map(|p| p.count), Some(omitted as u64));
        assert!(notice.english().contains("islets were left out"));
        report.left_out = 0;
        assert_eq!(report.note(), None, "no other shortfall masks a missing drop notice");
        Ok(())
    }
}
