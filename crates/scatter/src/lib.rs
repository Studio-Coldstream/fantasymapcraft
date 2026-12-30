//! FantasyMapCraft `scatter` (layer 4, rank 40): placing symbols in an area and along a spine so
//! that they stay put (HP-05, N-W-08; its solution note is in the private plan).
//!
//! - [`fill`]: a [`FillArea`]'s instances. Candidates sit on a lattice anchored to the map's
//!   origin (cell side = the area's spacing), [`DARTS`] to a cell, each placed and dressed (mix,
//!   size, rotation, mirror) by a hash of the seed and its own [`SlotKey`], never by a sequence.
//!   The candidates inside the area whose footprints the [`Mask`] allows then settle conflicts in
//!   [`ROUNDS`] rounds by hashed priority, so no two instances are closer than the spacing; those
//!   that would stand on a symbol placed by hand among them ([`Stand::Among`]) are taken away, nothing else moved; last,
//!   each is kept by its hashed rank against the density (thinned toward the edge by the
//!   falloff). Every step reads only a bounded neighbourhood, so an instance farther than
//!   [`LOCALITY_SPACINGS`] spacings from where the area changed, or [`MASK_LOCALITY_SPACINGS`]
//!   from where the mask changed (a footprint reads the mask up to [`MAX_FOOTPRINT_SPACINGS`]
//!   away), keeps its slot, its symbol and its transform bit for bit; raising the density only
//!   adds instances and lowering it only removes them.
//! - [`spray`]: instances along a spine (a stroke's samples), in a band either side of it, slots
//!   keyed by the station along it and the column across it; earlier stations never move for
//!   later ones, so extending a spray keeps what it placed before the stroke's last segment (the
//!   tangent at the old last sample changes when a sample follows it).
//! - [`rederive`]: a fresh fill matched against the instances an area already has, by slot: what
//!   to keep, update, create and remove. Pins, tombstones and hand edits are kept, and an override
//!   whose slot the fresh fill no longer has is kept and reported, never dropped. Whatever is kept
//!   somewhere other than its fresh place keeps fresh instances the spacing away.
//! - [`ScatterBudget`]: the bounds every call checks, including the placed-result cap; [`ScatterError`]: why a call
//!   gave no result.
//!
//! Pure functions: no engine, no commands, no I/O. Positions are integers on the stored grid;
//! distances are IEEE `+ − × ÷ sqrt` on exact integers, so every target gives the same instances.
//! Work is split by lattice rows over a [`Parallel`], with results merged by index, so one worker
//! or many give the same instances.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod clip;
mod error;
mod fill;
mod hash;
mod rederive;
mod shape;
mod spray;
mod track;
mod window;

use fantasymapcraft_base::{Mu, QUANTA_PER_MU, Seed};
use fantasymapcraft_doc::object::{MAX_MIX, MAX_SCALE, MAX_SPACING_MU, MIN_SCALE, SCALE_ONE};
use fantasymapcraft_doc::{MixItem, SlotKey, SymbolChoice, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

pub use clip::{Clip, Stretch, winding};
pub use error::ScatterError;
pub use fill::{Told, fill, fill_told};
pub use rederive::{Existing, Rederived, rederive};
pub use spray::{Aside, Spray, spray, spray_aside};
pub use window::{Counters, Dirty, Fallback, MAX_GROWTHS, MAX_RECTS, Settled, Shapes, Within, rederive_within};

pub use fantasymapcraft_base::Parallel;
pub use fantasymapcraft_doc::FillArea;

/// The newest placement recipe this crate implements ([`FillArea::recipe_version`]), of all from 1. The places are the same in each. What
/// keeps symbols from them is the caller's to give, in 1 by footprints, in 2 by hulls ([`Mask::hulls`]).
pub const RECIPE_VERSION: u32 = fantasymapcraft_doc::object::FILL_RECIPES;
/// Candidates per lattice cell (dart throwing per cell).
pub const DARTS: u32 = 4;
/// Conflict rounds: in each, a candidate with a higher priority than every undecided neighbour
/// within the spacing is placed, and its neighbours are dropped. What is undecided after the last
/// round is dropped.
pub const ROUNDS: u32 = 3;
/// The edge band's width, in spacings: falloff thins and shrinks symbols within it.
pub const FALLOFF_SPACINGS: f64 = 3.0;
/// How much a symbol on the very edge shrinks at full falloff.
pub const SHRINK: f64 = 0.5;
/// The stated locality radius `r` of an area edit (HP-05 §3.1), in spacings: an instance farther
/// than this from the changed region (the old and new areas' symmetric difference) keeps its
/// slot, symbol and transform. The conflict rounds read `2 · ROUNDS` spacings; the edge band
/// reads [`FALLOFF_SPACINGS`], less.
pub const LOCALITY_SPACINGS: f64 = 2.0 * ROUNDS as f64;
/// The largest footprint, at a fill's largest size, in spacings.
pub const MAX_FOOTPRINT_SPACINGS: f64 = 8.0;
/// The locality radius of a mask edit (land or a shape to avoid), in spacings: a candidate's
/// footprint reads the mask up to [`MAX_FOOTPRINT_SPACINGS`] away, and the conflict rounds pass
/// that on [`LOCALITY_SPACINGS`] further. For a fill whose largest footprint at its largest size
/// is `f` spacings, `LOCALITY_SPACINGS + f` holds; this is the bound for every fill.
pub const MASK_LOCALITY_SPACINGS: f64 = LOCALITY_SPACINGS + MAX_FOOTPRINT_SPACINGS;

/// The most lattice cells (or spray stations times columns) one call may span.
pub const MAX_CELLS: u64 = 1 << 20;
/// The most instances one call may place.
pub const MAX_INSTANCES: usize = 1 << 20;
/// The most vertices of a mask's shapes, together.
pub const MAX_MASK_VERTICES: usize = 1 << 20;
/// The most points of a spray's spine.
pub const MAX_SPINE: usize = 1 << 16;
/// The most edge-to-row insertions of a shape's index.
pub const MAX_INSERTS: u64 = 1 << 24;
/// The most instances an area may already have when it is re-derived (tombstones included).
pub const MAX_EXISTING: usize = 1 << 21;

/// The bounds a call checks; the instance cap is checked on the placed result, not before
/// placement. Every field is clamped to the crate's ceilings ([`MAX_CELLS`], [`MAX_INSTANCES`],
/// [`MAX_MASK_VERTICES`], [`MAX_SPINE`], [`MAX_INSERTS`], [`MAX_EXISTING`]) whatever a caller sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScatterBudget {
    /// Most lattice cells the area's bounds span (or spray stations times columns).
    pub max_cells: u64,
    /// Most instances placed; past it the call is refused, not cut short.
    pub max_instances: usize,
    /// Most vertices of the mask's shapes together.
    pub max_mask_vertices: usize,
    /// Most points of a spray's spine.
    pub max_spine: usize,
    /// Most edge-to-row insertions when a shape's edges are bucketed.
    pub max_inserts: u64,
    /// Most instances an area already has when it is re-derived, and most fresh ones.
    pub max_existing: usize,
}

impl Default for ScatterBudget {
    fn default() -> Self {
        Self { max_cells: 1 << 18, max_instances: 1 << 16, max_mask_vertices: 1 << 18, max_spine: 4096, max_inserts: 1 << 22, max_existing: 1 << 18 }
    }
}

impl ScatterBudget {
    pub(crate) fn cells(&self) -> u64 {
        self.max_cells.min(MAX_CELLS)
    }
    pub(crate) fn instances(&self) -> usize {
        self.max_instances.min(MAX_INSTANCES)
    }
    pub(crate) fn mask_vertices(&self) -> usize {
        self.max_mask_vertices.min(MAX_MASK_VERTICES)
    }
    pub(crate) fn spine(&self) -> usize {
        self.max_spine.min(MAX_SPINE)
    }
    pub(crate) fn inserts(&self) -> u64 {
        self.max_inserts.min(MAX_INSERTS)
    }
    pub(crate) fn existing(&self) -> usize {
        self.max_existing.min(MAX_EXISTING)
    }
}

/// Where symbols may not stand: their footprint (a disc) must lie wholly on `land` when the fill
/// keeps to land, and wholly off every shape in `avoid` (roads, rivers, other areas). The caller
/// gives the shapes; `scatter` reads only their edges near the area.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mask<'a> {
    pub land: Option<&'a MultiPolygon>,
    pub avoid: &'a [MultiPolygon],
    /// The symbols others placed.
    pub stands: &'a [Stand],
    /// Convex loops no symbol's anchor stands in, which may lie over one another: the edges of what is kept to and off, each swept by the
    /// outline of the symbols. They are asked one by one, so nobody has to unite them.
    pub hulls: &'a [Vec<GridPoint>],
}

/// A symbol others placed, and where it lets no instance stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stand {
    /// Ground to keep off, a closed loop: the fill arranges itself around it. Those of a mask run the same way round and
    /// may overlap: they are one more shape to avoid, read by its non-zero winding, as their union would be.
    Ground(Vec<GridPoint>),
    /// One that stands among the instances as another of them, none nearer to `at` than `by` quanta. Those that would be
    /// are taken once the fill is arranged, as if picked out by hand: no other moves for it, and none comes in their place.
    Among { at: GridPoint, by: i64 },
}

impl Stand {
    /// The box outside which it keeps no instance off, but for one whose footprint reaches into it.
    pub fn bounds(&self) -> Option<GridRect> {
        match self {
            Stand::Ground(points) => GridRect::bounding(points.iter().copied()),
            Stand::Among { at, by } => Some(GridRect::new(
                GridPoint::new(at.x.saturating_sub(*by), at.y.saturating_sub(*by)),
                GridPoint::new(at.x.saturating_add(*by), at.y.saturating_add(*by)),
            )),
        }
    }
}

/// One placed symbol: its slot (its identity across re-derivations), which mix item it shows and
/// the resolved symbol, and its canonical transform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub slot: SlotKey,
    pub mix: usize,
    pub choice: SymbolChoice,
    pub xform: Xform,
}

/// What a call did with its candidates, so a caller can say why a fill is sparse (rule 15).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Candidates drawn.
    pub candidates: u64,
    /// Outside the area or the spray's band, or off the map.
    pub outside: u64,
    /// Their footprint touched water or a shape to avoid.
    pub masked: u64,
    /// Of `masked`, those a fill had chosen when a symbol among them took them ([`Stand::Among`]); the others were never
    /// candidates to choose from.
    pub taken: u64,
    /// Closer than the spacing to a candidate that won.
    pub crowded: u64,
    /// Not kept by the density or the edge falloff.
    pub thinned: u64,
    /// Placed.
    pub placed: u64,
}

/// A fill's or a spray's instances, back to front (by `y`, then `x`, then slot), and its report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scattered {
    pub placed: Vec<Placed>,
    pub report: Report,
    /// Of `report.masked`, how many each set of marks kept away ([`fill_told`]; empty from any other call): those of every shape and
    /// [`Stand::Ground`] in the way of a place, or of every [`Stand::Among`] that took one chosen. Whether one of those is near a place that a
    /// shape kept is not told.
    pub kept: std::collections::BTreeMap<u64, u64>,
}

/// The parameters fills and sprays share, checked and in quanta.
pub(crate) struct Params<'a> {
    pub mix: &'a [MixItem],
    pub first: &'a MixItem,
    pub total_weight: u64,
    pub spacing: i64,
    pub density: f64,
    pub size: [u32; 2],
    pub rotation: [u16; 2],
    pub flip: bool,
    pub falloff: f64,
    pub seed: Seed,
    /// Footprint radii at scale one, in quanta, per mix item.
    pub footprints: Vec<f64>,
}

/// The raw parameters a fill or a spray gives, before their checks.
pub(crate) struct RawParams<'a> {
    pub mix: &'a [MixItem],
    pub spacing_mu: f64,
    pub density: f64,
    pub size: [u32; 2],
    pub rotation: [u16; 2],
    pub flip: bool,
    pub falloff: f64,
    pub seed: Seed,
}

impl<'a> Params<'a> {
    /// Checks every parameter and the footprints (one per mix item, each from 0 to
    /// [`MAX_FOOTPRINT_SPACINGS`] spacings at the largest size).
    pub(crate) fn check(raw: RawParams<'a>, footprints: &[Mu]) -> Result<Self, ScatterError> {
        use error::within;
        let n = raw.mix.len();
        let refused = ScatterError::Parameter { name: "mix", value: n as f64, min: 1.0, max: MAX_MIX as f64 };
        let first = raw.mix.first().ok_or(refused.clone())?;
        if n as u64 > MAX_MIX {
            return Err(refused);
        }
        raw.mix.iter().try_for_each(MixItem::validate)?;
        if footprints.len() != n {
            return Err(ScatterError::Footprints { got: footprints.len(), mix: n });
        }
        let spacing_mu = within("spacing", raw.spacing_mu, 1.0 / QUANTA_PER_MU as f64, MAX_SPACING_MU)?;
        // At least one quantum and at most 2³⁰: exact in i64.
        let spacing = fantasymapcraft_base::canon::to_grid(spacing_mu * QUANTA_PER_MU as f64).unwrap_or(1).max(1);
        let density = within("density", raw.density, 0.0, 1.0)?;
        let falloff = within("edge_falloff", raw.falloff, 0.0, 1.0)?;
        let [least, most] = raw.size;
        for s in [least, most] {
            within("size", f64::from(s), f64::from(MIN_SCALE), f64::from(MAX_SCALE))?;
        }
        if least > most {
            return Err(ScatterError::Parameter { name: "size", value: f64::from(least), min: f64::from(MIN_SCALE), max: f64::from(most) });
        }
        let reach = MAX_FOOTPRINT_SPACINGS * spacing_mu * f64::from(SCALE_ONE) / f64::from(most);
        let footprints = footprints.iter().map(|f| within("footprint", f.0, 0.0, reach).map(|f| f * QUANTA_PER_MU as f64)).collect::<Result<Vec<_>, _>>()?;
        let total_weight = raw.mix.iter().map(|m| u64::from(m.weight)).sum();
        Ok(Params {
            mix: raw.mix,
            first,
            total_weight,
            spacing,
            density,
            size: raw.size,
            rotation: raw.rotation,
            flip: raw.flip,
            falloff,
            seed: raw.seed,
            footprints,
        })
    }

    /// The largest footprint at the largest size, in quanta.
    pub(crate) fn reach(&self) -> f64 {
        self.footprints.iter().copied().fold(0.0, f64::max) * f64::from(self.size[1]) / f64::from(SCALE_ONE)
    }

    /// The slot's mix item, its symbol, its full-size scale, rotation and mirror.
    pub(crate) fn dress(&self, slot: SlotKey) -> (usize, SymbolChoice, u32, u16, bool) {
        use hash::{Stream, below, word};
        let (cell, ord) = (slot.cell, slot.ordinal);
        let mut pick = below(self.seed, Stream::Mix, cell, ord, self.total_weight);
        let mut index = 0;
        for (i, m) in self.mix.iter().enumerate() {
            index = i;
            if pick < u64::from(m.weight) {
                break;
            }
            pick -= u64::from(m.weight);
        }
        let choice = match &self.mix.get(index).unwrap_or(self.first).symbol {
            SymbolChoice::Slot { slot: s, variant_seed } => {
                SymbolChoice::Slot { slot: s.clone(), variant_seed: Seed(word(*variant_seed, Stream::Variant, cell, ord)) }
            }
            other => other.clone(),
        };
        let [least, most] = self.size;
        let scale = least + below(self.seed, Stream::Size, cell, ord, u64::from(most - least) + 1) as u32;
        let span = u64::from(self.rotation[1].wrapping_sub(self.rotation[0]));
        let rotation = self.rotation[0].wrapping_add(below(self.seed, Stream::Rotation, cell, ord, span + 1) as u16);
        let flip = self.flip && word(self.seed, Stream::Flip, cell, ord) & 1 == 1;
        (index, choice, scale, rotation, flip)
    }

    /// How much of the density and size the edge leaves at `t`, 0 on the edge to 1 at the band's
    /// inner side: `(density factor, scale factor)`.
    pub(crate) fn edge(&self, t: f64) -> (f64, f64) {
        if self.falloff == 0.0 {
            return (1.0, 1.0);
        }
        let t = t.clamp(0.0, 1.0);
        let near = 1.0 - t * t * (3.0 - 2.0 * t);
        (1.0 - self.falloff * near, 1.0 - SHRINK * self.falloff * near)
    }

    /// `scale` times `factor`, on the stored scale's grid and within its range.
    pub(crate) fn shrunk(scale: u32, factor: f64) -> u32 {
        if factor >= 1.0 {
            return scale;
        }
        let s = fantasymapcraft_base::canon::round_half_even(f64::from(scale) * factor);
        (s.clamp(f64::from(MIN_SCALE), f64::from(MAX_SCALE))) as u32
    }
}
