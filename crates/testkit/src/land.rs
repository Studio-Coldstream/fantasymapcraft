//! Land at scale (R5 CO1a, CONCEPT P2): the large World fixture and the 1,000-stroke torture
//! subset, shared by the timing program (`engine`'s `examples/p1b_budgets.rs`, `--land generated`)
//! and the tests (`tests/it/land.rs`).
//!
//! **The fixture** ([`Fixture`], [`LARGE`]) is land from WG2's generator (`worldgen::generate_land`,
//! recipe `worldgen.land` at its current version) with fixed parameters, built in code, never a
//! file. One generation is capped at `worldgen::MAX_VERTICES` (100k, `land.fill_polygon`'s
//! limit), so a coast of 250k vertices is generated as a row-major grid of **tiles**, each one
//! generation with its own seed (tile `i`'s is [`Fixture::seed`] with `i` mixed in) and its own
//! polygon entry in one land region's stack, as `world.generate` lays generated land
//! (`land.fill`, `Mode::Add`), placed [`Fixture::pitch_mu`] apart so tiles never touch. A coast of
//! `n` vertices is the first tiles whose vertices add up to `n` or more; tile 0 is the same at every
//! size, so strokes kept on it ([`Place::Window`]) are §5's fixed footprint on a generated coast,
//! as the comb's first tooth is on `engine`'s synthetic coast.
//!
//! **The torture subset** ([`torture`]): HP-01 §5 test 1's seeded strokes (adds and water at zooms
//! from 1/32× to 16×), a thousand of them, of the kinds P1b's case lists name: strokes across the
//! coast, cuts that open inlets and channels, fills across inlets, new islands, islands removed,
//! lakes, bridges between landmasses, dots, the corpus's own land gestures (the owner's recording
//! and the scripted scenes) set down on the coast, and strokes repeated exactly or drawn again
//! inside the one before (H14's "identical or contained strokes add nothing"). Every stroke is
//! samples as a device gives them, framed per 16.7 ms, so it goes through the Hand like a live
//! stroke. [`window`] is §5's own workload on the generated coast: `land-rough` at 1.2 map units
//! per pixel, 200 to 600 map units across the coast, 70 % `Add`.
//!
//! Deterministic on every target: everything comes from the fixture's parameters and the seed
//! given (SplitMix64); no clock, no hash map, one worker; and only canonical arithmetic (`+ − × ÷`,
//! `sqrt`, `floor`/`ceil`, `base::canon`'s sine and cosine; no `hypot`, `powi`, `log2` or `exp2`),
//! as WG2's generator.

use fantasymapcraft_base::{Limits, Mu, Sample, Seed, Tool};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, MAX_TIP_RUNS, Mode, Outline, Painted, PolygonEntry, Recipe, TipRun, Tips};
use fantasymapcraft_derive::InOrder;
use fantasymapcraft_doc::Bookkeeping;
use fantasymapcraft_engine::apply_entry;
use fantasymapcraft_engine::tools::land::{FILL_BRUSH, FILL_BRUSH_VERSION};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use fantasymapcraft_stroke::Device;
use fantasymapcraft_worldgen::generate_land;
pub use fantasymapcraft_worldgen::{LAND_RECIPE, LandParams, LandReport};

use crate::conformance::corpus::{self, Gesture, Target};
use crate::kill;

/// SplitMix64 ([`kill::Rng`]) with the draws the strokes need.
struct Rng(kill::Rng);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(kill::Rng(seed))
    }

    fn below(&mut self, n: u64) -> u64 {
        self.0.below(n)
    }

    /// Uniform in `lo..hi` (`hi > lo`).
    fn int(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.0.below(hi.abs_diff(lo)) as i64
    }

    /// Uniform in [0, 1).
    fn unit(&mut self) -> f64 {
        (self.0.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Quanta per map unit.
const MU: f64 = fantasymapcraft_base::units::QUANTA_PER_MU as f64;

/// Map units per screen pixel at zoom 1: `land-rough` is 40 px across, so its radius is 24 map
/// units (§5's workload).
pub const LAND_SCALE: f64 = 1.2;

/// The zooms torture strokes are drawn at (HP-01 §5 test 1): from 1/32× to 16×.
pub const ZOOMS: (f64, f64) = (1.0 / 32.0, 16.0);

/// The most a torture stroke reaches from the tile it is drawn on, in map units: its samples lie
/// within [`MAX_STROKE_MU`] of the tile, and its body within a brush radius of them.
pub const MAX_STROKE_MU: f64 = 4096.0;

/// The large World fixture's parameters (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fixture {
    /// Each tile's generation: its size in map units and the generator's settings.
    pub tile: LandParams,
    /// Tile 0's seed; tile `i`'s mixes in `i`.
    pub seed: Seed,
    /// From one tile's corner to the next, in map units, across and down.
    pub pitch_mu: f64,
    /// Tiles per row.
    pub columns: usize,
}

/// The large World: tiles of 4096 × 2867 map units at the generator's finest detail (a vertex
/// every 6.4 map units or so), jagged coasts, twelve landmasses a tile with islets and lakes (about
/// 8k vertices a tile, so the 15k coast is two tiles and 250k about thirty), 16,384 map units
/// apart: more than [`MAX_STROKE_MU`] and the largest brush radius twice over, so a stroke on one
/// tile never reaches another.
pub const LARGE: Fixture = Fixture {
    tile: LandParams { width: Mu(4096.0), height: Mu(2867.0), land_share: 0.4, roughness: 1.0, landmasses: 12, size_spread: 0.5, detail: 10 },
    seed: Seed(0xC01A),
    pitch_mu: 16_384.0,
    columns: 6,
};

/// One tile: its land, placed at `origin` (quanta), and the generator's report.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub index: usize,
    /// Its generation's seed.
    pub seed: Seed,
    pub origin: GridPoint,
    pub land: MultiPolygon,
    pub report: LandReport,
}

impl Tile {
    /// The tile's vertices.
    pub fn vertices(&self) -> usize {
        self.land.rings().map(|r| r.points().len()).sum()
    }
}

/// The fixture at one size: its tiles in order.
#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub tiles: Vec<Tile>,
}

impl World {
    /// The land's vertices, over every tile.
    pub fn vertices(&self) -> usize {
        self.tiles.iter().map(Tile::vertices).sum()
    }

    /// The land region's stack: one polygon entry a tile (`land.fill`, `Mode::Add`, ids from
    /// `bk`), applied in order by the stack rule, as `world.generate` lays generated land.
    pub fn painted(&self, bk: &mut Bookkeeping, limits: &Limits, min_feature: Mu) -> Result<Painted, String> {
        self.painted_tipped(bk, limits, min_feature, None)
    }

    /// [`World::painted`], each tile's entry with shore tips by `tipping` (R5 CO2a a4: the
    /// tipped variants of the fixture, as outline to land tips its land); untipped with `None`.
    pub fn painted_tipped(&self, bk: &mut Bookkeeping, limits: &Limits, min_feature: Mu, tipping: Option<&Tipping>) -> Result<Painted, String> {
        let brush = BrushRef { id: BrushId::new(FILL_BRUSH).map_err(|e| format!("{e:?}"))?, version: FILL_BRUSH_VERSION };
        let mut outline = Outline::empty();
        let mut entries = Vec::with_capacity(self.tiles.len());
        for tile in &self.tiles {
            let id = bk.ids.allocate().map_err(|e| format!("{e:?}"))?;
            let tips = tipping.map(|t| t.table(tile.vertices())).transpose()?;
            let entry = Entry::polygon(PolygonEntry { id, brush: brush.clone(), seed: tile.seed, mode: Mode::Add, body: tile.land.clone(), tips })
                .map_err(|e| say(&e))?;
            outline = apply_entry(&outline, &entry, None, min_feature, limits).map_err(|e| say(&e))?.outline;
            entries.push(entry);
        }
        Ok(Painted { base: None, entries, outline })
    }
}

/// Shore tips for the fixture's entries (R5 CO2a a4): its land has no beach or rocky stretches,
/// so runs of `run_segments` source segments take `first` and `second` in turn from segment 0, at
/// `draw_scale`. Equal brushes make one run, the whole edge in one tip.
#[derive(Clone, Debug, PartialEq)]
pub struct Tipping {
    pub first: BrushRef,
    pub second: BrushRef,
    pub run_segments: u32,
    pub draw_scale: f64,
}

impl Tipping {
    /// The whole edge in `brush` at [`LAND_SCALE`].
    pub fn whole(brush: BrushRef) -> Tipping {
        Tipping { first: brush.clone(), second: brush, run_segments: u32::MAX, draw_scale: LAND_SCALE }
    }

    /// The table for a body of `segments` source segments; refused past `MAX_TIP_RUNS` runs.
    pub fn table(&self, segments: usize) -> Result<Tips, String> {
        let step = self.run_segments.max(1) as usize;
        let mut runs: Vec<TipRun> = Vec::new();
        for (k, first) in (0..segments.max(1)).step_by(step).enumerate() {
            let brush = if k % 2 == 0 { &self.first } else { &self.second };
            if runs.last().is_some_and(|r| &r.brush == brush) {
                continue;
            }
            if runs.len() as u64 >= MAX_TIP_RUNS {
                return Err(format!("{segments} segments in runs of {step} take more than {MAX_TIP_RUNS} runs"));
            }
            runs.push(TipRun { first_segment: u32::try_from(first).map_err(|e| e.to_string())?, brush: brush.clone() });
        }
        Ok(Tips { moved: [0; 2], draw_scale: self.draw_scale, runs })
    }
}

fn say(e: &dyn fantasymapcraft_base::Explain) -> String {
    e.message().english()
}

impl Fixture {
    /// Tile `index`'s seed.
    pub fn tile_seed(&self, index: usize) -> Seed {
        Seed(self.seed.0 ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    /// Tile `index`: its generation, moved to its place in the grid.
    pub fn tile(&self, index: usize, limits: &Limits) -> Result<Tile, String> {
        let seed = self.tile_seed(index);
        let made = generate_land(&self.tile, seed, limits, &InOrder).map_err(|e| format!("tile {index}: {}", say(&e)))?;
        let columns = self.columns.max(1);
        let q = |mu: f64| (mu * MU).round() as i64;
        let origin = GridPoint::new(q((index % columns) as f64 * self.pitch_mu), q((index / columns) as f64 * self.pitch_mu));
        let moved =
            |r: &Ring| Ring::new(r.points().iter().map(|p| GridPoint::new(p.x + origin.x, p.y + origin.y)), limits).map_err(|e| format!("tile {index}: {e:?}"));
        let polygons = made
            .land
            .polygons()
            .iter()
            .map(|p| Ok(Polygon::new(moved(p.outer())?, p.holes().iter().map(moved).collect::<Result<Vec<_>, String>>()?)))
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Tile { index, seed, origin, land: MultiPolygon::new(polygons), report: made.report })
    }

    /// The fixture of about `vertices` vertices: tiles 0, 1, … until their vertices add up to
    /// `vertices` or more (at least one tile).
    pub fn world(&self, vertices: usize, limits: &Limits) -> Result<World, String> {
        let mut tiles: Vec<Tile> = Vec::new();
        while tiles.is_empty() || tiles.iter().map(Tile::vertices).sum::<usize>() < vertices {
            if tiles.len() >= 4096 {
                return Err(format!("{vertices} vertices take more than 4096 tiles"));
            }
            tiles.push(self.tile(tiles.len(), limits)?);
        }
        Ok(World { tiles })
    }
}

// ---- strokes ---------------------------------------------------------------------------------------

/// What a torture stroke is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Across the coast, along it, either side (§5's stroke at any zoom).
    Across,
    /// Water from offshore deep into the land: an inlet or a channel, sometimes a split.
    Cut,
    /// Land along the coast, across the inlets beside it.
    Fill,
    /// A new island offshore.
    Island,
    /// Water over an islet of the generated land (or a new island made before).
    RemoveIsland,
    /// Water inland: a lake.
    Lake,
    /// Land from one landmass or islet to the nearest other.
    Bridge,
    /// A dab: one or two samples.
    Dot,
    /// A stroke before it, again exactly.
    Repeat,
    /// The add stroke just before it, again along the same path at twice the zoom: inside its body.
    Contained,
    /// A land gesture of the corpus (the owner's recording, the scripted scenes) set on the coast.
    Corpus,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Across,
        Kind::Cut,
        Kind::Fill,
        Kind::Island,
        Kind::RemoveIsland,
        Kind::Lake,
        Kind::Bridge,
        Kind::Dot,
        Kind::Repeat,
        Kind::Contained,
        Kind::Corpus,
    ];
}

/// One stroke of a list: its kind, the tile it is drawn on, and its gesture (positions in map
/// units, each sample's scale [`LAND_SCALE`] over its zoom; frames of 16.7 ms).
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub kind: Kind,
    pub tile: usize,
    pub gesture: Gesture,
}

/// Where strokes fall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On tile 0 only: the same strokes at every coast size (§5's fixed footprint).
    Window,
    /// On any tile, each stroke's tile drawn at random.
    Anywhere,
}

/// The corpus's land gestures, as the conformance harness reads them: the owner's recordings
/// (`testdata/conformance/`, every committed vector stroke) then the scripted land scenes (the
/// strokes before each and its own), with `recipes` the development pack's.
pub fn corpus_gestures(recipes: &[Recipe]) -> Result<Vec<Gesture>, String> {
    let land = recipes.iter().find(|r| r.id.as_str() == "land-rough").ok_or("the pack has no land-rough")?;
    let mut out = Vec::new();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/conformance");
    for (file, _) in corpus::OWNER_RECORDINGS {
        let bytes = std::fs::read(dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
        for scene in corpus::recording(file, &bytes, recipes)? {
            if scene.targets.contains(&Target::Land) {
                out.push(scene.gesture);
            }
        }
    }
    for scene in corpus::scripted(land) {
        if scene.targets.contains(&Target::Land) {
            out.extend(scene.before);
            out.push(scene.gesture);
        }
    }
    Ok(out)
}

/// A point on the coast and its direction there: `at` and the unit tangent `along` (land on its
/// left), in map units.
#[derive(Clone, Copy, Debug)]
struct Shore {
    at: (f64, f64),
    along: (f64, f64),
}

impl Shore {
    /// Inland by `d` map units (outward for negative `d`).
    fn inland(&self, d: f64) -> (f64, f64) {
        (self.at.0 - self.along.1 * d, self.at.1 + self.along.0 * d)
    }
}

fn mu(p: GridPoint) -> (f64, f64) {
    (p.x as f64 / MU, p.y as f64 / MU)
}

/// The coast of one tile, to draw strokes against.
struct Coast<'a> {
    tile: &'a Tile,
    /// Every ring with its polygon's index, in order.
    rings: Vec<(usize, &'a [GridPoint])>,
    vertices: usize,
    /// Polygons by area, smallest first (islets first).
    by_size: Vec<usize>,
}

impl<'a> Coast<'a> {
    fn new(tile: &'a Tile) -> Coast<'a> {
        let rings: Vec<(usize, &[GridPoint])> = tile.land.polygons().iter().enumerate().flat_map(|(i, p)| p.rings().map(move |r| (i, r.points()))).collect();
        let vertices = rings.iter().map(|(_, r)| r.len()).sum();
        let mut by_size: Vec<usize> = (0..tile.land.polygons().len()).collect();
        by_size.sort_by_key(|&i| tile.land.polygons().get(i).map_or(0, |p| p.twice_area()));
        Coast { tile, rings, vertices, by_size }
    }

    /// The shore at vertex `k` of all of them, in order; the polygon it is on.
    fn shore(&self, mut k: usize) -> Option<(Shore, usize)> {
        for &(polygon, ring) in &self.rings {
            if k < ring.len() {
                let n = ring.len();
                let (a, b) = (mu(ring[(k + n - 3) % n]), mu(ring[(k + 3) % n]));
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let length = (dx * dx + dy * dy).sqrt();
                let along = if length > 0.0 { (dx / length, dy / length) } else { (1.0, 0.0) };
                return Some((Shore { at: mu(ring[k]), along }, polygon));
            }
            k -= ring.len();
        }
        None
    }

    fn random_shore(&self, rng: &mut Rng) -> Option<(Shore, usize)> {
        if self.vertices == 0 {
            return None;
        }
        self.shore(rng.below(self.vertices as u64) as usize)
    }

    /// The vertex nearest `p` on another polygon than `polygon`.
    fn nearest_other(&self, p: (f64, f64), polygon: usize) -> Option<(f64, f64)> {
        self.rings.iter().filter(|(i, _)| *i != polygon).flat_map(|(_, r)| r.iter().map(|q| mu(*q))).min_by(|a, b| squared(*a, p).total_cmp(&squared(*b, p)))
    }

    /// The tile's bounds in map units, grown by [`MAX_STROKE_MU`]: where its strokes' samples stay.
    fn reach(&self) -> [f64; 4] {
        reach(self.tile)
    }
}

/// Where a stroke on `tile` keeps its samples, in map units (`[x0, y0, x1, y1]`): the tile's
/// land grown by [`MAX_STROKE_MU`].
pub fn reach(tile: &Tile) -> [f64; 4] {
    let (lo, hi) = tile.land.bounds().map_or(((0.0, 0.0), (0.0, 0.0)), |b| (mu(b.min()), mu(b.max())));
    [lo.0 - MAX_STROKE_MU, lo.1 - MAX_STROKE_MU, hi.0 + MAX_STROKE_MU, hi.1 + MAX_STROKE_MU]
}

/// A gesture through `path` (map units) at `zoom`: a sample every 4 screen pixels, 8 ms apart,
/// framed per 16.7 ms as a 60 Hz host drains them; a pen's pressure from `pressure` (0 to 1 along).
fn along(path: &[(f64, f64)], zoom: f64, device: Device, mode: Mode, pressure: &dyn Fn(f64) -> f32) -> Gesture {
    let scale = LAND_SCALE / zoom;
    let step = 4.0 * scale;
    let mut points: Vec<(f64, f64)> = path.iter().take(1).copied().collect();
    for w in path.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        let n = (squared((x0, y0), (x1, y1)).sqrt() / step).ceil().max(1.0) as usize;
        points.extend((1..=n).map(|k| {
            let f = k as f64 / n as f64;
            (x0 + (x1 - x0) * f, y0 + (y1 - y0) * f)
        }));
    }
    let count = points.len().max(1);
    let tool = if device == Device::Pen { Tool::Pen } else { Tool::Mouse };
    let samples: Vec<Sample> = points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let t = i as f64 / (count - 1).max(1) as f64;
            Sample { t_ms: 8.0 * i as f64, x, y, scale, pressure: (device == Device::Pen).then(|| pressure(t)), tilt: None, twist: None, tool }
        })
        .collect();
    Gesture { device, frames: frames_of(&samples), samples, mode }
}

/// Samples per 16.7 ms frame, by their times.
fn frames_of(samples: &[Sample]) -> Vec<u32> {
    let first = samples.first().map_or(0.0, |s| s.t_ms);
    let mut frames: Vec<u32> = Vec::new();
    let mut last = usize::MAX;
    for s in samples {
        let frame = ((s.t_ms - first) / (1000.0 / 60.0)) as usize;
        if frame != last {
            frames.push(0);
            last = frame;
        }
        if let Some(f) = frames.last_mut() {
            *f += 1;
        }
    }
    frames
}

/// A zigzag of `legs` legs, `length` map units along `dir` from `from`, `across` either side.
fn zigzag(from: (f64, f64), dir: (f64, f64), length: f64, across: f64, legs: i64, rng: &mut Rng) -> Vec<(f64, f64)> {
    let normal = (-dir.1, dir.0);
    let leg = length / legs.max(1) as f64;
    let at = |s: f64, side: f64| (from.0 + dir.0 * s + normal.0 * side, from.1 + dir.1 * s + normal.1 * side);
    let mut path = vec![at(0.0, -across)];
    for k in 1..=legs {
        let side = if k % 2 == 0 { -across } else { across };
        path.push(at(leg * k as f64, side * (0.8 + 0.4 * rng.unit())));
    }
    path
}

/// A scribble round `centre`: a spiral of `turns` turns out to `radius` map units.
fn scribble(centre: (f64, f64), radius: f64, turns: f64) -> Vec<(f64, f64)> {
    let n = (turns * 24.0).ceil().max(8.0) as usize;
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos((t * turns).fract());
            let r = radius * (0.25 + 0.75 * t);
            (centre.0 + r * cos, centre.1 + r * sin)
        })
        .collect()
}

/// The squared distance between two points, in square map units.
fn squared(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)
}

/// 2^(k/4) for k in 0..4, correctly rounded: the steps of a quarter octave.
const QUARTER_OCTAVES: [f64; 4] = [1.0, 1.189_207_115_002_721, std::f64::consts::SQRT_2, 1.681_792_830_507_429];

/// A zoom from [`ZOOMS`], uniform in its logarithm by quarter octaves: 2^(e + k/4) from the
/// table and an exact power of two, so the same bits on every target (no `log2` or `exp2`).
fn zoom(rng: &mut Rng) -> f64 {
    // ZOOMS is 2^-5 to 2^4: nine octaves of four steps.
    let i = rng.below(36);
    let octave = (0..i / 4).fold(ZOOMS.0, |z, _| z * 2.0);
    octave * QUARTER_OCTAVES[(i % 4) as usize]
}

/// The torture subset (see the [module](self) docs): `count` strokes on `world`'s tiles by
/// `place`, from `seed`, with `corpus` the corpus's land gestures ([`corpus_gestures`]).
pub fn torture(world: &World, place: Place, corpus: &[Gesture], count: usize, seed: u64) -> Vec<Stroke> {
    let tiles: &[Tile] = match place {
        Place::Window => world.tiles.get(..1).unwrap_or(&[]),
        Place::Anywhere => &world.tiles,
    };
    let coasts: Vec<Coast<'_>> = tiles.iter().map(Coast::new).collect();
    let mut rng = Rng::new(seed);
    let mut out: Vec<Stroke> = Vec::with_capacity(count);
    // Islands made so far (their centres and the tile), for `RemoveIsland` once islets run out.
    let mut islands: Vec<(usize, (f64, f64), f64)> = Vec::new();
    let mut islets_taken = vec![0usize; coasts.len()];
    let mut tries = 0;
    while out.len() < count && !coasts.is_empty() && tries < 100 * count.max(1) {
        tries += 1;
        let c = rng.below(coasts.len() as u64) as usize;
        let coast = &coasts[c];
        let tile = coast.tile.index;
        let kind = pick(&mut rng);
        let pressure = rng.unit() as f32;
        let device = if rng.unit() < 0.3 { Device::Pen } else { Device::Mouse };
        let firm = move |t: f64| (0.3 + 0.7 * pressure as f64 * (1.0 - (2.0 * t - 1.0) * (2.0 * t - 1.0))) as f32;
        let Some((shore, polygon)) = coast.random_shore(&mut rng) else { continue };
        let z = zoom(&mut rng);
        let radius = 24.0 / z;
        let length = (rng.int(40, 401) as f64 * LAND_SCALE / z).min(MAX_STROKE_MU / 2.0);
        let gesture = match kind {
            Kind::Across => {
                let mode = if rng.unit() < 0.7 { Mode::Add } else { Mode::Remove };
                let back = (shore.at.0 - shore.along.0 * length / 2.0, shore.at.1 - shore.along.1 * length / 2.0);
                let legs = rng.int(3, 7);
                along(&zigzag(back, shore.along, length, 1.25 * radius, legs, &mut rng), z, device, mode, &firm)
            }
            Kind::Cut => {
                let from = shore.inland(-2.0 * radius);
                let to = shore.inland(length);
                along(&[from, to], z, device, Mode::Remove, &firm)
            }
            Kind::Fill => {
                let from = shore.inland(-0.5 * radius);
                let to = (from.0 + shore.along.0 * length, from.1 + shore.along.1 * length);
                along(&[from, to], z, device, Mode::Add, &firm)
            }
            Kind::Island => {
                let centre = shore.inland(-(3.0 + 3.0 * rng.unit()) * radius);
                islands.push((c, centre, radius));
                along(&scribble(centre, radius, 1.5), z, device, Mode::Add, &firm)
            }
            Kind::RemoveIsland => {
                let islet = coast.by_size.get(islets_taken[c]).and_then(|&i| coast.tile.land.polygons().get(i)).map(|p| p.outer().bounds());
                islets_taken[c] += 1;
                let (centre, size) = match islet {
                    Some(b) if islets_taken[c] <= coast.by_size.len() / 2 => {
                        let (lo, hi) = (mu(b.min()), mu(b.max()));
                        (((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0), (hi.0 - lo.0).max(hi.1 - lo.1) / 2.0)
                    }
                    _ => match islands.iter().rev().find(|(t, _, _)| *t == c) {
                        Some(&(_, centre, r)) => (centre, 2.0 * r),
                        None => continue,
                    },
                };
                let r = size.clamp(2.0, 768.0);
                let z = (24.0 / r).clamp(ZOOMS.0, ZOOMS.1);
                along(&scribble(centre, r, 1.0), z, device, Mode::Remove, &firm)
            }
            Kind::Lake => along(&scribble(shore.inland(4.0 * radius), 1.5 * radius, 1.25), z, device, Mode::Remove, &firm),
            Kind::Bridge => {
                let from = shore.at;
                let Some(to) = coast.nearest_other(from, polygon) else { continue };
                if squared(to, from) > (MAX_STROKE_MU / 2.0) * (MAX_STROKE_MU / 2.0) {
                    continue;
                }
                along(&[from, to], z, device, Mode::Add, &firm)
            }
            Kind::Dot => {
                let mode = if rng.unit() < 0.5 { Mode::Add } else { Mode::Remove };
                along(&[shore.at, (shore.at.0 + LAND_SCALE / z, shore.at.1)], z, device, mode, &firm)
            }
            Kind::Repeat => match out.iter().rev().take(64).nth(rng.below(64) as usize) {
                Some(before) => {
                    out.push(Stroke { kind, tile: before.tile, gesture: before.gesture.clone() });
                    continue;
                }
                None => continue,
            },
            Kind::Contained => match out.last() {
                Some(before) if before.gesture.mode == Mode::Add && before.kind != Kind::Corpus => {
                    let g = &before.gesture;
                    let samples = g.samples.iter().map(|s| Sample { scale: s.scale / 2.0, ..*s }).collect();
                    out.push(Stroke { kind, tile: before.tile, gesture: Gesture { samples, ..g.clone() } });
                    continue;
                }
                _ => continue,
            },
            Kind::Corpus => {
                if corpus.is_empty() {
                    continue;
                }
                let g = &corpus[rng.below(corpus.len() as u64) as usize];
                let f = (LAND_SCALE / z) / g.draw_scale().max(f64::MIN_POSITIVE);
                let g = g.at_zoom(1.0 / f);
                let [x0, y0, x1, y1] = g.bounds();
                if (x1 - x0).max(y1 - y0) > MAX_STROKE_MU {
                    continue;
                }
                let (dx, dy) = (shore.at.0 - (x0 + x1) / 2.0, shore.at.1 - (y0 + y1) / 2.0);
                let samples = g.samples.iter().map(|s| Sample { x: s.x + dx, y: s.y + dy, ..*s }).collect();
                Gesture { samples, ..g }
            }
        };
        let [x0, y0, x1, y1] = gesture.bounds();
        let [r0, s0, r1, s1] = coast.reach();
        if gesture.samples.is_empty() || x0 < r0 || y0 < s0 || x1 > r1 || y1 > s1 {
            continue;
        }
        out.push(Stroke { kind, tile, gesture });
    }
    out
}

/// A kind, by the subset's mix.
fn pick(rng: &mut Rng) -> Kind {
    const MIX: [(Kind, u64); 11] = [
        (Kind::Across, 33),
        (Kind::Corpus, 15),
        (Kind::Cut, 8),
        (Kind::Fill, 8),
        (Kind::Island, 6),
        (Kind::RemoveIsland, 4),
        (Kind::Lake, 5),
        (Kind::Bridge, 4),
        (Kind::Dot, 5),
        (Kind::Repeat, 6),
        (Kind::Contained, 6),
    ];
    let mut r = rng.below(MIX.iter().map(|(_, w)| w).sum());
    for (kind, w) in MIX {
        if r < w {
            return kind;
        }
        r -= w;
    }
    Kind::Across
}

/// §5's workload on the generated coast: `count` strokes of `land-rough` by mouse at zoom 1
/// ([`LAND_SCALE`]), 200 to 600 map units long, zigzagging 30 map units either side of the coast
/// at a seeded vertex of a tile by `place`, 70 % `Add`.
pub fn window(world: &World, place: Place, count: usize, seed: u64) -> Vec<Stroke> {
    let tiles: &[Tile] = match place {
        Place::Window => world.tiles.get(..1).unwrap_or(&[]),
        Place::Anywhere => &world.tiles,
    };
    let coasts: Vec<Coast<'_>> = tiles.iter().map(Coast::new).collect();
    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(count);
    while out.len() < count && !coasts.is_empty() {
        let coast = &coasts[rng.below(coasts.len() as u64) as usize];
        let mode = if rng.unit() < 0.7 { Mode::Add } else { Mode::Remove };
        let Some((shore, _)) = coast.random_shore(&mut rng) else { break };
        let length = rng.int(200, 601) as f64;
        let back = (shore.at.0 - shore.along.0 * length / 2.0, shore.at.1 - shore.along.1 * length / 2.0);
        let legs = rng.int(3, 7);
        let path = zigzag(back, shore.along, length, 30.0, legs, &mut rng);
        out.push(Stroke { kind: Kind::Across, tile: coast.tile.index, gesture: along(&path, 1.0, Device::Mouse, mode, &|_| 1.0) });
    }
    out
}
