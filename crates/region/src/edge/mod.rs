//! The rough edge of a region (CONCEPT §2.6): the stored outline displaced along smoothed normals
//! by each owner's seeded noise, limited and then validated so that detail never changes topology.
//! Derived, never stored.
//!
//! **Samples.** Every span of the stored outline (a *piece*: one owner over part of one edge) is
//! cut into equal steps no longer than half the finest noise cell its owner keeps at the level of
//! detail, and no longer than [`STEP_MAX_AMPS`] amplitudes. A piece of a smooth owner is one
//! step. Everything a sample needs is found by walking the outline outward from the sample
//! itself, so it depends on the outline near it and not on where a ring starts.
//!
//! **Displacement before validation**, at a sample `x` of owner `k`:
//! `d = clamp(Σ wᵢ · ampᵢ · nᵢ(x), ±limit)` along the smoothed outward normal, where
//!
//! - `ampᵢ` is the owner's amplitude ([`EdgeStyle::limited_amp`]): the recipe's `amp` at the
//!   owner's draw scale, times the stroke's roughness override (1 without one), lowered so that the
//!   steepest slope the noise can have along the edge is at most [`SLOPE_MAX`];
//! - `nᵢ` is the owner's world-anchored fractal noise ([`fantasymapcraft_marks::noise`], purpose `RegionEdge`,
//!   seeded per owner), in `[−1, 1]`;
//! - the weights cross-fade neighbouring runs: within `l_j / 2` of a change of owner along the
//!   ring, the neighbour's field has weight `½ · (1 − e ÷ (l_j / 2))` at distance `e`, so both
//!   fields weigh a half at the junction; `l_j` is [`JUNCTION_AMPS`] times the largest amplitude
//!   of the object;
//! - the **normal** is perpendicular to the chord between the outline points `h = λ / 2` before
//!   and after the sample along the ring (a box filter of the tangent with support `λ`,
//!   [`LAMBDA_AMPS`] amplitudes), which blends corners; on a ring shorter than `4h`, `h` is a
//!   quarter of its length;
//! - the **limit** is the smaller of [`CLEARANCE_FRACTION`] of the clearance (the distance to
//!   the nearest stored boundary that is not adjacent, looked up to `ρ_c`, [`RHO_C_AMPS`]
//!   amplitudes; adjacent is within `2 · ρ_c` along the same ring) and [`CURVATURE_FRACTION`] of
//!   the radius of curvature of the smoothed outline (`h ÷ |T⁺ − T⁻|`, with `T` the unit chords
//!   before and after the sample).
//!
//! **Validation** runs on canonical cells: squares aligned to the map origin whose side is the
//! smallest power of two of at least [`CELL_RHO`] times `ρ_c` of the largest amplitude. With every
//! sample displaced by the same factor `f`, a cell fails when a displaced segment with an end in
//! it crosses, touches or overlaps another segment. A cell's factor is the first of 1, ½, ¼, ⅛ and
//! 1⁄16 at which it does not fail, and 0 if it fails them all: a function of the outline within
//! the cell and its halo only. Factors are blended: each cell corner takes the smallest factor of
//! its four cells, and a sample takes the bilinear blend of its cell's corners. Because blending
//! changes what was checked, the blended outline is checked once more ([`VERIFY_ROUNDS`]) and the
//! cells that still fail are set to zero with their corners. Stored geometry is taken as valid: two
//! segments that both stand where they are stored are not checked against each other.
//!
//! **What is given back is what was checked.** A ring whose detailed form has no area, turned over
//! or left the map is given back as stored. The rings are then checked once more as they are
//! given back, substitutions included: for a clash ([`EdgeStats::unresolved_cells`]), and for
//! nesting (each ring's first point is inside the same nearby rings as in the stored outline; a
//! ring further than a validation cell away cannot have been crossed). If either fails, the
//! stored outline is given back whole and [`EdgeStats::stored_fallback`] says so: a derivation
//! never returns detail that was not found safe.
//!
//! **These substitutions are not local.** A ring given back as stored changes along its whole
//! length, and the whole-outline fallback changes every ring, however far from the change that
//! caused it: both are outside [`edge_influence`]. Whenever the result before or after a change
//! has one ([`EdgeStats::stored_fallback`], or [`EdgeStats::rings_kept`] not 0), the whole object
//! must be redrawn. [`Detailed::changed_from`] gives what to redraw with that rule in it, and is
//! what a renderer should ask instead of [`edge_influence`] alone.
//!
//! **Cost.** [`EdgeBudget`] bounds the samples, the entries of each spatial index (a long edge
//! touches many validation cells however few samples it has) and the pairings of each pass (many
//! segments in one cell are compared pair by pair). Each is counted before the work it counts,
//! and a derivation over any of them is refused with its reason.
//!
//! **The wet edge** (H2) imitates the displacement before validation. [`EdgeStyle::displacement`]
//! is its primitive (one field along a given normal); [`boundary_samples`] is the contract at the
//! level of the boundary: where the samples are, their smoothed normals, the cross-fade at
//! junctions of owners, the limits and the level of detail.
//!
//! **Level of detail.** An octave is weighted by the lattice's band limit ([`fantasymapcraft_marks::band_weight`])
//! at a pitch of [`LOD_PITCH_PX`] device pixels: gone when its noise cell is half a device pixel
//! or less, whole from one pixel. Rings are the same at every level, and are identified by their
//! place in the stored outline ([`DetailedRing`]). A detailed ring is held in shared chunks
//! ([`rings`]'s docs), read through its methods.
//!
//! **Incremental.** [`derive`] with a previous [`EdgeCache`] and the dirty area does only the work
//! the change can reach (P1 land edge v2), and the result is the same, bit for bit, as a fresh
//! derivation (rings, counts and cache):
//!
//! - **the edge state** (P1b-O4c-b1) is held in trees that mirror the stored outline's, one derived
//!   chunk per stored chunk ([`DetailedRing`]'s module): the outline is compared with the one the
//!   cache describes through the nodes they share ([`Outline::compare`]), which names the derived
//!   chunk the derivation before made for each stored chunk both hold, and the pieces of the chunks
//!   only that one holds; a derived chunk or node that comes out the same is kept as the same
//!   allocation;
//! - **displacements before validation** are kept for every piece of the outline that lies farther
//!   than [`disp_reach`] from the dirty area (a sample reads the outline no farther than that) and
//!   computed for the rest;
//! - **cell factors** are recomputed only inside [`edge_influence`], the others reused; each check
//!   indexes only the segments that meet the bounds of those that can be blamed (a pair counts only
//!   when one of its segments has a moved end in a wanted cell);
//! - **the last check** compares only the segments that may differ from the derivation before's
//!   (samples inside [`edge_influence`], and rings given back as stored one time and detailed the
//!   other), when that one gave its detail back: two segments that are both as before were
//!   compared then and did not clash. The nesting check is asked of the rings whose first point,
//!   or a ring near it, may have moved.
//!
//! **Local** (P1b-O4c-b2, [`local`]'s docs): with a cache that applies, the passes run only over
//! the stretches of the outline near the change (the chunks whose output may differ, and what
//! their checks read), the cell maps are made again only inside the factor cells ([`cellmap`]),
//! the detailed points are cleaned between anchors the cleaning before kept, and the edge state
//! keeps every node and chunk below which nothing was made: the work follows the change, not the
//! coast ([`EdgeWork`]). Where it cannot show that what it does not read is as before, the
//! derivation goes through the whole outline as above, and [`EdgeWork::whole`] says why.
//!
//! The cache is not used (and the derivation is fresh) when the largest amplitude or the level of
//! detail differs from the cache's; the last check is whole when the derivation before gave the
//! stored outline back whole. The styles must be the same as the cache's. A local derivation
//! counts less work against the budget than a fresh one, so a budget a fresh derivation passes
//! is never refused by the local one.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Limits, QUANTA_PER_MU, Seed, canon};
use fantasymapcraft_brush_model::outline::{CompareWork, Comparison, RingRun, SharedRun};
use fantasymapcraft_brush_model::recipe::{EdgeTerm, Output, RoughStyle};
use fantasymapcraft_brush_model::{BrushModelError, Outline, Overrides, Owner, Recipe};
use fantasymapcraft_geom::{CellId, CellRange, CellSize, GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use fantasymapcraft_brush::BrushError;
use fantasymapcraft_marks::noise::{Fractal, NoiseKey, Purpose};

use super::stack::{check_region_recipe, cross, dot, grow};

mod cellmap;
mod check;
mod derive;
mod factors;
mod local;
pub(crate) mod rings;
mod sample;
mod wet;

pub use crate::styles::OwnerStyles;
use cellmap::{CellMap, CellSet};
use check::{Field, Given, Prior, emit, failing, settle};
pub use derive::{Calm, derive, derive_calmed, derive_in, derive_local, derive_local_in, derive_whole_in};
use derive::{Prepared, prepare};
pub use factors::{EdgeFactors, MAX_KEPT_ENTRIES, MAX_KEPT_WORK, on_rings};
pub use rings::{DetailedChunk, DetailedRing, PointSum};
use rings::{EdgeChildren, EdgeNode, EdgeState, Form, RingEntry, canonical_start, mirror};
use sample::{ChunkData, Geometry, IndexEntry, Piece, Prep, RingData, Sample, Slots, cell_of, cells_along, chunk_pieces, index_entries, index_pieces};
pub use wet::{BoundarySample, EdgeField, EdgeGeometry, EdgePiece, EdgeRing, FillRule, boundary_samples, edge_geometry};

/// `ρ_c`, the radius within which clearance is looked up, in amplitudes: beyond four amplitudes a
/// neighbour cannot be reached even by two full displacements facing each other.
pub const RHO_C_AMPS: f64 = 4.0;
/// The fraction of the clearance a displacement may take: under a half, so two boundaries facing
/// each other cannot meet.
pub const CLEARANCE_FRACTION: f64 = 0.4;
/// The fraction of the smoothed outline's radius of curvature a displacement may take: under 1, so
/// the inside of a bend does not fold.
pub const CURVATURE_FRACTION: f64 = 0.5;
/// The steepest slope (displacement per length along the edge) the noise may have at its worst.
/// The Land-rough term (4 px over 28 px, four octaves, rocky) stays under it, so it is unchanged.
pub const SLOPE_MAX: f64 = 3.0;
/// `l_j`, the length over which two runs' fields cross-fade, in amplitudes (half on each side).
pub const JUNCTION_AMPS: f64 = 4.0;
/// `λ`, the support of the normal-smoothing kernel, in amplitudes: the outline is low-passed at
/// the scale of the detail put on it.
pub const LAMBDA_AMPS: f64 = 4.0;
/// How far along its own ring a boundary counts as adjacent for the clearance, in `ρ_c`.
pub const ADJACENT_RHO: f64 = 2.0;
/// The side of a validation cell, in `ρ_c` of the largest amplitude (rounded up to a power of two).
pub const CELL_RHO: f64 = 4.0;
/// How many times a failing cell's factor is halved before it is set to zero.
pub const MAX_HALVINGS: u8 = 4;
/// How many times the blended outline is checked again and its failing cells zeroed.
pub const VERIFY_ROUNDS: i64 = 1;
/// The pitch of the level-of-detail band limit, in device pixels.
pub const LOD_PITCH_PX: f64 = 0.25;
/// The longest sample step, in amplitudes.
pub const STEP_MAX_AMPS: f64 = 2.0;
/// The most sample points one derivation makes by default.
pub const DEFAULT_MAX_EDGE_SAMPLES: u64 = 1 << 22;
/// The most entries one spatial index holds by default: half the samples, since an entry costs
/// more memory than a sample and an outline with its samples needs about one per sample.
pub const DEFAULT_MAX_EDGE_INDEX_ENTRIES: u64 = 1 << 21;
/// The most pairings one pass makes by default: about 64 per sample at the most samples, where a
/// straight edge through a validation cell makes about 20.
pub const DEFAULT_MAX_EDGE_PAIRS: u64 = 1 << 28;

/// The rough edge of one owner: its recipe's `Rough` term at its draw scale, and its seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeStyle {
    /// The amplitude in quanta, with the stroke's roughness override; 0 is a smooth edge.
    pub amp: f64,
    /// The side of the first octave's noise cell, in quanta.
    pub scale: f64,
    pub octaves: u8,
    pub style: RoughStyle,
    /// The steepest slope its noise may have ([`EdgeStyle::limited_amp`]): [`SLOPE_MAX`], and as
    /// many times it as a stroke's roughness past 1 asks for.
    pub steepest: f64,
    pub seed: Seed,
    /// How far the owner was moved since it was drawn, in quanta ([`Overrides::moved`]): its noise
    /// moved with it, so its edge keeps its detail.
    pub moved: [i64; 2],
}

/// The level of detail: the scale the outline is derived for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lod {
    /// Map units per device pixel; 0 keeps every octave.
    pub mu_per_px: f64,
}

impl Lod {
    /// Every octave, whatever the scale.
    pub const FULL: Lod = Lod { mu_per_px: 0.0 };

    fn pitch(self) -> f64 {
        if self.mu_per_px.is_finite() && self.mu_per_px > 0.0 { LOD_PITCH_PX * self.mu_per_px * QUANTA_PER_MU as f64 } else { 1e-9 }
    }
}

impl EdgeStyle {
    /// A smooth edge: an owner without a rough term (a polygon fill).
    pub fn smooth(seed: Seed) -> Self {
        Self { amp: 0.0, scale: 1.0, octaves: 1, style: RoughStyle::Smooth, steepest: SLOPE_MAX, seed, moved: [0; 2] }
    }

    /// The edge of an owner painted with `recipe` at `draw_scale` (map units per pixel).
    ///
    /// The roughness override is a factor on the amplitude: bays and headlands of the same width
    /// go deeper and steeper, so past 1 it is a factor on the steepest slope too
    /// ([`EdgeStyle::steepest`]), which would stop the rise.
    ///
    /// Refused: a brush that is not a region brush; `Feather`; more than one `Rough` term; a
    /// `Roughness` dynamics map (a roughness that changes along the edge needs the pass at each
    /// outline point, which the stored body does not keep yet).
    pub fn of(recipe: &Recipe, seed: Seed, draw_scale: f64, overrides: &Overrides) -> Result<Self, BrushError> {
        check_region_recipe(recipe)?;
        overrides.validate()?;
        if recipe.dynamics.iter().any(|m| m.output == Output::Roughness) {
            return Err(BrushError::UnsupportedTerm("a roughness that changes along a region's edge"));
        }
        if !(draw_scale.is_finite() && draw_scale > 0.0) {
            return Err(BrushModelError::OutOfRange { field: "draw_scale" }.into());
        }
        let mut rough = recipe.edge.iter().filter_map(|t| match *t {
            EdgeTerm::Rough { amp, scale, octaves, style } => Some((amp, scale, octaves, style)),
            EdgeTerm::Feather { .. } => None,
        });
        let Some((amp, scale, octaves, style)) = rough.next() else { return Ok(Self::smooth(seed)) };
        if rough.next().is_some() {
            return Err(BrushError::UnsupportedTerm("more than one rough edge term"));
        }
        let quanta = QUANTA_PER_MU as f64;
        let roughness = overrides.roughness.unwrap_or(1.0);
        let this = Self {
            amp: amp.to_mu(draw_scale).0 * quanta * roughness,
            scale: scale.to_mu(draw_scale).0 * quanta,
            octaves,
            style,
            steepest: SLOPE_MAX * roughness.max(1.0),
            seed,
            moved: overrides.moved,
        };
        this.check()?;
        Ok(this)
    }

    fn check(&self) -> Result<(), BrushError> {
        // An amplitude past 2³¹ quanta is wider than any map.
        let ok = self.amp.is_finite()
            && (0.0..=2_147_483_648.0).contains(&self.amp)
            && self.scale.is_finite()
            && self.scale > 0.0
            && self.steepest.is_finite()
            && self.steepest > 0.0
            && (1..=8).contains(&self.octaves);
        if ok { Ok(()) } else { Err(BrushModelError::OutOfRange { field: "edge.rough" }.into()) }
    }

    /// The amplitude in quanta after the slope limit: the worst slope of the full fractal sum,
    /// per unit of amplitude, is `Σ wₖ · g ÷ cₖ ÷ Σ wₖ` (`g` the steepest value noise can be across
    /// one cell, 3.75, doubled for the ridged style), and the amplitude is lowered until that is
    /// at most [`EdgeStyle::steepest`]. It does not depend on the level of detail.
    pub fn limited_amp(&self) -> f64 {
        let gain = if self.style == RoughStyle::Ragged { 0.75 } else { 0.5 };
        let steep = if self.style == RoughStyle::Rocky { 7.5 } else { 3.75 };
        let (mut side, mut weight, mut total, mut slope) = (self.scale, 1.0, 0.0, 0.0);
        for _ in 0..self.octaves {
            slope += weight * steep / side;
            total += weight;
            side *= 0.5;
            weight *= gain;
        }
        if slope > 0.0 && total > 0.0 { self.amp.min(self.steepest * total / slope) } else { self.amp }
    }

    fn fractal(&self, lod: Lod) -> Fractal {
        Fractal::new(NoiseKey::new(self.seed, Purpose::RegionEdge), self.scale, self.octaves, self.style, lod.pitch()).moved(self.moved.map(|v| v as f64))
    }

    /// The owner's noise at a map position in quanta, in `[−1, 1]`.
    pub fn noise(&self, lod: Lod, x: f64, y: f64) -> f64 {
        self.fractal(lod).at(x, y)
    }

    /// The displacement at `pos` (quanta) along the unit `normal`, before the clearance and
    /// curvature limits, the cross-fade and validation: what the wet edge imitates (H2).
    pub fn displacement(&self, lod: Lod, pos: [f64; 2], normal: [f64; 2]) -> [f64; 2] {
        let d = self.limited_amp() * self.noise(lod, pos[0], pos[1]);
        [d * normal[0], d * normal[1]]
    }
}

/// What one derivation may cost. Each count is checked before the work it counts is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeBudget {
    /// Most sample points, counted before any is made.
    pub max_samples: u64,
    /// Most entries one spatial index may hold: a piece of the stored outline, or a segment of a
    /// displaced one, in one validation cell it touches (counted before duplicates are removed).
    pub max_index_entries: u64,
    /// Most pairings one pass may make: in the sampling pass, a sample with a piece of the
    /// outline (stepped over for its normal and its junctions, or measured for its clearance);
    /// in each check of a displaced outline, two segments in one validation cell; in the nesting
    /// check, a point with an edge of a nearby ring.
    pub max_pairs: u64,
}

impl Default for EdgeBudget {
    fn default() -> Self {
        Self { max_samples: DEFAULT_MAX_EDGE_SAMPLES, max_index_entries: DEFAULT_MAX_EDGE_INDEX_ENTRIES, max_pairs: DEFAULT_MAX_EDGE_PAIRS }
    }
}

/// The pairings one pass has left ([`EdgeBudget::max_pairs`]); none once it asked for too many.
struct Work {
    left: Cell<Option<u64>>,
    cap: u64,
    /// Whether a read along a ring left the stretch it reads (a local derivation then goes whole).
    missed: Cell<bool>,
}

impl Work {
    fn new(cap: u64) -> Self {
        Self { left: Cell::new(Some(cap)), cap, missed: Cell::new(false) }
    }

    /// Takes `n` pairings before they are made; `false` when the pass may not make them.
    fn take(&self, n: usize) -> bool {
        let left = self.left.get().and_then(|l| l.checked_sub(n as u64));
        self.left.set(left);
        left.is_some()
    }

    fn check(&self) -> Result<(), BrushError> {
        if self.left.get().is_some() { Ok(()) } else { Err(BrushError::TooManyEdgePairs { cap: self.cap }) }
    }
}

/// What a derivation did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgeStats {
    pub samples: u64,
    /// The most octaves any owner kept at this level of detail.
    pub octaves: u8,
    /// Cells whose factor was halved one to four times.
    pub reduced_cells: u64,
    /// Cells set to zero after four halvings.
    pub zeroed_cells: u64,
    /// Cells set to zero by the check of the blended outline.
    pub verify_zeroed_cells: u64,
    /// Cells that still fail in the rings as they would be given back; not 0 means the detail
    /// is not safe, and the stored outline is given back whole (`stored_fallback`).
    pub unresolved_cells: u64,
    /// Rings given back as stored because their detailed form had no area, turned over or left
    /// the map.
    pub rings_kept: u64,
    /// The whole stored outline was given back, because the detailed rings did not pass the last
    /// check (a clash, or a ring nested otherwise than in the stored outline). Every ring lost its
    /// detail, also far outside [`edge_influence`] of the change: see [`Detailed::changed_from`].
    pub stored_fallback: bool,
    /// Whether the cell factors were all computed afresh (no cache, or one that did not apply).
    pub fresh: bool,
    /// The stored outline's nodes, rings and chunks read to find what the derivation before holds
    /// of it ([`fantasymapcraft_brush_model::outline::CompareWork`]: the comparison of the two
    /// outlines and the changed rings' runs); 0 with nothing reused (P1b-O4c-b1).
    pub compared_nodes: u64,
    /// What the derivation read and made (P1b-O4c-b2): how it went, not what it gave.
    pub work: EdgeWork,
}

impl EdgeStats {
    /// The counts of what was given back, without how the derivation went (whether it was fresh,
    /// what it compared, its work): what a fresh derivation of the same outline also gives.
    pub fn outcome(&self) -> EdgeStats {
        EdgeStats { fresh: false, compared_nodes: 0, work: EdgeWork::default(), ..*self }
    }
}

/// What a derivation read and made, by counters that follow the work (P1b-O4c-b2; §5 "Locality
/// of work"): a local derivation's follow the change, a whole one's the outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgeWork {
    /// Stored chunks read: their pieces made (the stretches of the outline the passes run over,
    /// and the chunks whose pieces the clearance index holds).
    pub chunks: u64,
    /// Samples made, their displacement computed or reused.
    pub samples: u64,
    /// Samples whose displacement was computed.
    pub displaced: u64,
    /// Points emitted, over every pass.
    pub emitted: u64,
    /// Segments the checks looked at, over every pass.
    pub segments: u64,
    /// Points the derivation cleaned (its own cleaning of `geom`'s, whole rings or near a change).
    pub cleaned: u64,
    /// Tree nodes and chunks read finding chunks by area, by place, and for the nesting check.
    pub nodes: u64,
    /// Derived chunks, nodes and map nodes made or looked at to keep.
    pub made: u64,
    /// Vertices of the rings given back as stored that were read: those that went from or came to
    /// the list of kept rings (a kept ring nothing touched is shared, not read).
    pub kept: u64,
    /// Rings of the outline whose entry was looked at (the edge state's list of rings, one entry
    /// per ring: this one follows the rings, not the change).
    pub rings: u64,
    /// Times a local derivation ran again to cover the segments its checks reached beyond its
    /// covered area (a long stored edge near the change, P1b-M1c); its work counts every round.
    pub covered: u64,
    /// Why a derivation with a cache that applied went through the whole outline; `None` for a
    /// local derivation and a fresh one.
    pub whole: Option<&'static str>,
}

/// A piece of a stored outline as the cache knows it: its ends, its owner and its field (an owner
/// with shore tips has one per distinct tip).
type PieceKey = (GridPoint, GridPoint, Owner, usize);

/// The stored rings a derivation gave back as stored, sorted: each ring shared by every
/// derivation that kept it, the list by every one that kept the same rings (P1b-O4c-b2, fix
/// round 1: a ring nothing touched is never copied).
pub(crate) type KeptRings = Arc<Vec<Arc<Ring>>>;

/// The state a later derivation can reuse (see the [module](self) docs, "Incremental"): the cell
/// factors, and the edge state of every ring (its derived chunks, in trees that mirror the stored
/// outline's: [`DetailedRing`]'s module), which the detailed rings are read from.
#[derive(Clone, Debug, Default)]
pub struct EdgeCache {
    cell_log2: u32,
    amp_bits: u64,
    pitch_bits: u64,
    /// Halvings per cell, where not 0; `MAX_HALVINGS + 1` is zero (shared between versions:
    /// [`cellmap`]).
    halvings: CellMap,
    zeroed: CellSet,
    /// The stored outline derived, and each ring's edge state: every sample's displacement before
    /// validation and before any calm (reused for the pieces a change cannot reach, [`disp_reach`])
    /// and the detailed points.
    state: Arc<EdgeState>,
    /// The stored rings given back as stored ([`EdgeStats::rings_kept`]), sorted.
    kept: KeptRings,
    /// Whether the stored outline was given back whole ([`EdgeStats::stored_fallback`]).
    fallback: bool,
    /// The limits the rings were given back within (a local derivation reuses what they passed).
    limits: Limits,
    /// How many spans each owner of the stored outline has: its owners, found again from what a
    /// change replaced (P1b-O4c-b2), not from every span.
    owners: Arc<BTreeMap<Owner, u64>>,
}

impl PartialEq for EdgeCache {
    /// The same cell factors, kept rings and edge state, content for content (not the same
    /// allocations): what a derivation would reuse.
    fn eq(&self, other: &Self) -> bool {
        (self.cell_log2, self.amp_bits, self.pitch_bits, &self.halvings, &self.zeroed, &self.kept, self.fallback, &self.owners)
            == (other.cell_log2, other.amp_bits, other.pitch_bits, &other.halvings, &other.zeroed, &other.kept, other.fallback, &other.owners)
            && (Arc::ptr_eq(&self.state, &other.state) || self.state.same_content(&other.state))
    }
}

impl Eq for EdgeCache {}

/// Bytes per entry of an ordered map beside its key and value: a B-tree's nodes hold up to 11
/// entries with their edges and lengths, and are often not full; generous.
const MAP_ENTRY: u64 = 32;

impl EdgeCache {
    /// Whether a derivation whose largest amplitude is `top`, at level of detail `lod`, can reuse
    /// this cache (the field is the same: [`derive`]'s module docs, "the cache is not used").
    pub(crate) fn applies(&self, top: f64, lod: Lod) -> bool {
        cell_size(top).is_ok_and(|s| s.log2() == self.cell_log2) && self.amp_bits == top.to_bits() && self.pitch_bits == lod.pitch().to_bits()
    }

    /// The bytes it holds on the heap: every allocation [`EdgeCache::visit`] reports, counted
    /// whole (what it shares with another cache or a result, its edge state, cell maps and kept
    /// rings, too, so the sum can only overstate), its edge state from the trees' sums. Linear in
    /// its kept rings and rings, not in their points or cells.
    pub fn heap_bytes(&self) -> u64 {
        let kept = self.kept.iter().fold(kept_list_bytes(&self.kept), |t, r| t.saturating_add(kept_ring_bytes(r)));
        [self.halvings.heap_bytes(), self.zeroed.0.heap_bytes(), self.state.heap_bytes(), kept, owners_bytes(&self.owners)]
            .into_iter()
            .fold(0, u64::saturating_add)
    }

    /// The samples a local derivation from this cache reads in `outline` with the owners' `styles`
    /// at `lod`, estimated (#485), `changed` holding every area `outline` differs from this cache's in: every ring
    /// this cache's outline does not hold (one a change rewrote or made), the rings near the change
    /// it reads whole (small or short ones, those the derivation this cache is of gave back stored
    /// or kept), and its stretches of the others near it. From the rings' and chunks' bounds, as
    /// the derivation plans what it reads, but neither a bound nor exact: a caller reserving for
    /// [`derive_local_in`] passes the samples it reserved for, and the derivation counts what it
    /// reads against them. Linear in the rings and in the chunks it counts (every chunk of a
    /// rewritten ring this cache does not hold); `u64::MAX` for an owner without a style.
    pub fn local_reads(&self, outline: &Outline, styles: &dyn OwnerStyles, lod: Lod, changed: GridRect) -> u64 {
        local::local_reads(self, outline, styles, lod, changed)
    }

    /// The limits its rings were given back within.
    pub(crate) fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Every allocation it holds of its own, `(address, bytes)` (see [`Detailed::visit_shared`]):
    /// the same allocations, by the same bytes, that [`EdgeCache::heap_bytes`] sums.
    fn visit(&self, visit: &mut dyn FnMut(usize, u64)) {
        self.state.visit(visit);
        self.halvings.visit_nodes(visit);
        self.zeroed.0.visit_nodes(visit);
        visit(Arc::as_ptr(&self.kept).addr(), kept_list_bytes(&self.kept));
        for r in self.kept.iter() {
            visit(Arc::as_ptr(r).addr(), kept_ring_bytes(r));
        }
        visit(Arc::as_ptr(&self.owners).addr(), owners_bytes(&self.owners));
    }
}

/// The allocation of a list of kept rings: the `Arc`, the list and its slots.
fn kept_list_bytes(list: &KeptRings) -> u64 {
    let slots = (list.capacity() as u64).saturating_mul(size_of::<Arc<Ring>>() as u64);
    rings::ARC_HEADER.saturating_add(size_of::<Vec<Arc<Ring>>>() as u64).saturating_add(slots)
}

/// The allocation of a kept ring: the `Arc`, the ring and its points.
fn kept_ring_bytes(r: &Ring) -> u64 {
    rings::ARC_HEADER.saturating_add(size_of::<Ring>() as u64).saturating_add(r.heap_bytes().unwrap_or(u64::MAX))
}

/// The allocation of the owners' counts: the `Arc`, the map and its entries (each with
/// [`MAP_ENTRY`] more).
fn owners_bytes(owners: &Arc<BTreeMap<Owner, u64>>) -> u64 {
    let entries = (owners.len() as u64).saturating_mul((size_of::<Owner>() + size_of::<u64>()) as u64 + MAP_ENTRY);
    rings::ARC_HEADER.saturating_add(size_of::<BTreeMap<Owner, u64>>() as u64).saturating_add(entries)
}

/// A region's detailed outline at one level of detail. Its rings are read through
/// [`Detailed::rings`], each a view of its edge state ([`DetailedRing`]); [`Detailed::default`]
/// has none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detailed {
    pub stats: EdgeStats,
    pub cache: EdgeCache,
}

/// What of an object's detailed outline differs between two derivations, and must be redrawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeChange {
    /// Only inside this area ([`edge_influence`] of the change).
    Within(GridRect),
    /// Anywhere: the whole object.
    Whole,
}

impl Detailed {
    /// The rings, one per ring of the stored outline, in its order.
    pub fn rings(&self) -> impl ExactSizeIterator<Item = DetailedRing<'_>> + Clone + '_ {
        self.cache.state.rings.iter().map(DetailedRing::of)
    }

    /// The stored outline it was derived from (empty for [`Detailed::default`]): its rings given
    /// back as stored are read from it, and its nodes are held as long as this is.
    pub fn outline(&self) -> &Outline {
        &self.cache.state.outline
    }

    /// Every allocation its edge state and cache hold of their own, each `(address, bytes)` with
    /// the bytes of the allocation (its `Arc` header included, not what it points to): the state,
    /// each node of its trees and each derived chunk, each node of its cell maps (P1b-O4c-b2: shared
    /// between the derivations of one stroke), its list of rings given back as stored and each of
    /// them, and its owners' counts (fix round 1). Results,
    /// looks, copies and later derivations hold the same allocations where nothing changed, so a
    /// holder that counts each address once counts each once. The stored outline's nodes are not
    /// among them ([`Detailed::outline`]). Linear in the nodes, chunks and kept rings.
    pub fn visit_shared(&self, visit: &mut dyn FnMut(usize, u64)) {
        self.cache.visit(visit);
    }

    /// What must be redrawn of this detailed outline, derived after the stored outline's edges
    /// changed inside `dirty` ([`super::Applied::changed`], or the union of several), where
    /// `previous` was drawn before the change.
    ///
    /// [`edge_influence`] bounds the change only between two results that both kept their detail.
    /// It is [`EdgeChange::Whole`] when either result gave a ring back as stored
    /// ([`EdgeStats::rings_kept`]) or fell back to the whole stored outline
    /// ([`EdgeStats::stored_fallback`]), since a substitution takes away or brings back detail far
    /// from the change that caused it, going into it and coming out of it alike; and when the
    /// largest amplitude or the level of detail differs between the two.
    pub fn changed_from(&self, previous: &Detailed, dirty: GridRect) -> Result<EdgeChange, BrushError> {
        Ok(match self.changed_in(previous, std::slice::from_ref(&dirty))? {
            Some(areas) => areas.first().copied().map_or(EdgeChange::Whole, EdgeChange::Within),
            None => EdgeChange::Whole,
        })
    }

    /// [`Detailed::changed_from`] for a change in several areas (a deep edit's
    /// `crate::Edited::changed`, kept apart, P1b-O5b): the [`edge_influence`] of each, in their
    /// order, or `None` for the whole object (the same exceptions).
    pub fn changed_in(&self, previous: &Detailed, dirty: &[GridRect]) -> Result<Option<Vec<GridRect>>, BrushError> {
        let substituted = |d: &Detailed| d.stats.stored_fallback || d.stats.rings_kept > 0;
        let (was, now) = (&previous.cache, &self.cache);
        let same_field = was.cell_log2 == now.cell_log2 && was.amp_bits == now.amp_bits && was.pitch_bits == now.pitch_bits;
        if substituted(previous) || substituted(self) || !same_field {
            return Ok(None);
        }
        Ok(Some(Areas::of(dirty).influence(f64::from_bits(now.amp_bits))?.0))
    }

    /// How many of its rings are not the canonical rings they stand for (`geom`'s `Ring::new` would
    /// refuse them or give other points), which [`Detailed::region_in`] would leave out or draw
    /// otherwise: never above 0 unless the edge state is built wrong. Reads every ring (`Ring::new`
    /// on each): a check for tests, not part of a derivation (P1b-O4c-b2; it was
    /// `EdgeStats::uncanonical_rings`, counted in every derivation).
    pub fn uncanonical_rings(&self) -> u64 {
        self.rings().filter(|r| !r.is_canonical()).count() as u64
    }

    /// The detailed polygons whose outer ring's bounds touch `area` (all of them without one),
    /// each whole: clipping is the renderer's. A ring that is not canonical is left out
    /// ([`Detailed::uncanonical_rings`], 0 on every ring a derivation gives).
    pub fn region_in(&self, area: Option<GridRect>) -> MultiPolygon {
        let mut polygons = Vec::new();
        let mut rings = self.rings().peekable();
        while let Some(outer) = rings.next() {
            let mut holes = Vec::new();
            while let Some(h) = rings.next_if(|r| r.polygon == outer.polygon) {
                holes.push(h);
            }
            if area.is_none_or(|a| outer.bounds().intersects(&a))
                && let Some(outer) = outer.to_ring()
            {
                polygons.push(Polygon::new(outer, holes.into_iter().filter_map(DetailedRing::to_ring)));
            }
        }
        MultiPolygon::new(polygons)
    }
}

/// The largest slope-limited amplitude, in quanta, among the owners of `outline` (every run's of
/// an owner whose edge changes along it).
pub fn amp_max(outline: &Outline, styles: &dyn OwnerStyles) -> f64 {
    let owners: BTreeSet<Owner> = outline.owners().collect();
    crate::styles::styles_of(styles, owners.into_iter()).map(EdgeStyle::limited_amp).filter(|a| a.is_finite()).fold(0.0, f64::max)
}

/// The validation cells of an object whose largest amplitude is `amp_max` quanta.
pub fn cell_size(amp_max: f64) -> Result<CellSize, BrushError> {
    let want = CELL_RHO * RHO_C_AMPS * amp_max;
    // Never under one map unit: finer cells would only cost.
    let log2 = (10u32..40).find(|&l| (1u64 << l) as f64 >= want).unwrap_or(40);
    Ok(CellSize::new(log2)?)
}

/// The cells whose factors a change inside `dirty` can change: `dirty` grown by
/// `ρ_c + 2·amp_max + l_j + λ` (CONCEPT §2.6), rounded out to cells.
fn factor_cells(dirty: GridRect, amp_max: f64, size: CellSize) -> CellRange {
    let reach = (RHO_C_AMPS + 2.0 + JUNCTION_AMPS + LAMBDA_AMPS) * amp_max;
    size.cells_of(grow(dirty, canon::to_grid(reach.ceil()).unwrap_or(i64::MAX)))
}

fn widen(range: CellRange, rings: i64) -> CellRange {
    CellRange {
        min: CellId { x: range.min.x.saturating_sub(rings), y: range.min.y.saturating_sub(rings) },
        max: CellId { x: range.max.x.saturating_add(rings), y: range.max.y.saturating_add(rings) },
    }
}

/// The area within which the detailed outline can change when the stored outline changes inside
/// `dirty`, for an object whose largest amplitude is `amp_max` quanta: `dirty` grown by
/// `ρ_c + 2·amp_max + l_j + λ`, rounded out to validation cells, plus `1 + 2 · VERIFY_ROUNDS`
/// rings of cells (one for the blend of the factors, two for each check of the blended outline).
/// When the largest amplitude itself changed, everything can change.
///
/// **Exception.** The bound holds between two derivations that both kept their detail. A
/// derivation that gave a ring back as stored, or the stored outline whole
/// ([`EdgeStats::rings_kept`], [`EdgeStats::stored_fallback`]), differs from the one before or
/// after it outside this area too. [`Detailed::changed_from`] applies the exception; use it to
/// invalidate.
///
/// `dirty` must hold every stored edge that changed: [`super::Applied::changed`], not the body's
/// bounds, because the samples of an edge are placed along the whole edge, and an edge the body
/// cut changed as a whole.
pub fn edge_influence(dirty: GridRect, amp_max: f64) -> Result<GridRect, BrushError> {
    let size = cell_size(amp_max)?;
    let cells = widen(factor_cells(dirty, amp_max, size), 1 + 2 * VERIFY_ROUNDS);
    let side = size.side();
    Ok(GridRect::new(
        GridPoint::new(cells.min.x.saturating_mul(side), cells.min.y.saturating_mul(side)),
        GridPoint::new(
            cells.max.x.saturating_add(1).saturating_mul(side).saturating_sub(1),
            cells.max.y.saturating_add(1).saturating_mul(side).saturating_sub(1),
        ),
    ))
}

/// The areas a change is in, kept apart (P1b-O5b): a deep edit changes the stored outline in
/// rectangles that can lie far from each other (`crate::Edited::changed`), and the union of two far
/// ones covers the coast between them. Each bound a derivation takes from the change
/// ([`edge_influence`], the factor cells, the reach of a displacement) is taken around each area,
/// and a test asks whether any area holds a point.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Areas(Vec<GridRect>);

impl Areas {
    pub(super) fn of(rects: &[GridRect]) -> Areas {
        Areas(rects.to_vec())
    }

    pub(super) fn intersects(&self, r: &GridRect) -> bool {
        self.0.iter().any(|a| a.intersects(r))
    }

    pub(super) fn contains(&self, p: GridPoint) -> bool {
        self.0.iter().any(|a| a.contains(p))
    }

    pub(super) fn grown(&self, by: i64) -> Areas {
        Areas(self.0.iter().map(|&a| grow(a, by)).collect())
    }

    pub(super) fn rects(&self) -> &[GridRect] {
        &self.0
    }

    /// Each area's [`edge_influence`].
    pub(super) fn influence(&self, amp_max: f64) -> Result<Areas, BrushError> {
        self.0.iter().map(|&a| edge_influence(a, amp_max)).collect::<Result<Vec<_>, _>>().map(Areas)
    }

    /// Each area's factor cells.
    pub(super) fn factor_cells(&self, amp_max: f64, size: CellSize) -> CellRanges {
        CellRanges(self.0.iter().map(|&a| factor_cells(a, amp_max, size)).collect())
    }
}

/// Ranges of validation cells, kept apart as [`Areas`] are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CellRanges(Vec<CellRange>);

impl CellRanges {
    pub(super) fn contains(&self, c: CellId) -> bool {
        self.0.iter().any(|r| r.contains(c))
    }

    pub(super) fn widened(&self, rings: i64) -> CellRanges {
        CellRanges(self.0.iter().map(|&r| widen(r, rings)).collect())
    }

    /// `map` with every cell of these ranges taken out and `new`'s cells inside them put in
    /// ([`CellMap::replace`] range by range; a cell in two ranges takes `new`'s value both times).
    pub(super) fn replace(&self, map: &CellMap, new: &BTreeMap<CellId, u8>, made: &mut u64) -> CellMap {
        let mut out = map.clone();
        for &r in &self.0 {
            out = out.replace(r, new, made);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_geom::Winding;

    use super::check::Emitted;
    use super::*;

    fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Option<Ring> {
        Ring::new([GridPoint::new(x0, y0), GridPoint::new(x1, y0), GridPoint::new(x1, y1), GridPoint::new(x0, y1)], &Limits::default()).ok()
    }

    /// The geometry of stored rings `(polygon, ring, points)` of one owner, indexed.
    fn geometry(stored: &[(usize, usize, Ring)], owner: Owner, top: f64) -> Option<Geometry<'_>> {
        let size = cell_size(top).ok()?;
        let prep = vec![Prep { amp: top, fractal: EdgeStyle::smooth(Seed(1)).fractal(Lod::FULL), step: 1.0, kept: 1 }];
        let rings: Vec<RingData<'_>> = stored
            .iter()
            .map(|(polygon, ring, points)| {
                let pieces: Vec<Piece> = points.edges().map(|(a, b)| Piece { a, b, len: (dot(a, b, b) as f64).sqrt(), style: 0, owner }).collect();
                RingData {
                    stored: Some(std::borrow::Cow::Borrowed(points)),
                    id: 0,
                    polygon: *polygon,
                    ring: *ring,
                    perimeter: pieces.iter().map(|p| p.len).sum(),
                    base: 0,
                    total: pieces.len(),
                    pieces,
                    samples: Vec::new(),
                    node: None,
                    chunks: Vec::new(),
                    seam: None,
                }
            })
            .collect();
        let mut rings = rings;
        for (k, r) in rings.iter_mut().enumerate() {
            r.id = k as u32;
        }
        let index = index_pieces(&rings, size, u64::MAX).ok()?;
        Some(Geometry { rings, prep, size, index, fade: 1.0, owners: vec![owner] })
    }

    /// `ring` with every point for which `pick` holds moved by `by`.
    fn shifted(ring: &Ring, pick: impl Fn(GridPoint) -> bool, by: (i64, i64)) -> Vec<(GridPoint, bool, u32)> {
        (0u32..).zip(ring.points()).map(|(i, &p)| if pick(p) { (GridPoint::new(p.x + by.0, p.y + by.1), true, i) } else { (p, false, i) }).collect()
    }

    /// P1b-O4c-b1: the derivation cleans a ring's points itself, to give each kept point to the
    /// chunk of the sample that made it; it keeps the points `geom`'s `Ring::new` keeps, in the same
    /// cyclic order, and refuses where it refuses, on loops full of repeats, spikes and
    /// straight-through points.
    #[test]
    fn a_derivations_cleaning_keeps_what_a_ring_keeps() {
        let limits = Limits::default();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = |m: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % m
        };
        let mut compared = 0;
        for _ in 0..3_000 {
            let n = 3 + next(14) as usize;
            let mut points: Vec<GridPoint> = Vec::new();
            for _ in 0..n {
                let p = match next(4) {
                    // A repeat, a point on the line through the last two, or anywhere on a small grid.
                    0 => points.last().copied().unwrap_or_default(),
                    1 if points.len() >= 2 => {
                        let (a, b) = (points[points.len() - 2], points[points.len() - 1]);
                        GridPoint::new(2 * b.x - a.x, 2 * b.y - a.y)
                    }
                    _ => GridPoint::new(next(7) as i64, next(7) as i64),
                };
                points.push(p);
            }
            let tagged: Vec<(GridPoint, u32)> = (0u32..).zip(&points).map(|(i, &p)| (p, i)).collect();
            let cleaned = check::clean(tagged);
            let area: i128 = (0..cleaned.len())
                .map(|i| {
                    let (p, q) = (cleaned[i].0, cleaned[(i + 1) % cleaned.len()].0);
                    i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)
                })
                .sum();
            let ring = Ring::new(points.iter().copied(), &limits).ok();
            assert_eq!(ring.is_some(), cleaned.len() >= 3 && area != 0, "{points:?}");
            if let Some(ring) = ring {
                assert_eq!(ring.points().len(), cleaned.len(), "{points:?}");
                assert_eq!(Ring::new(cleaned.iter().map(|p| p.0), &limits).ok(), Some(ring), "{points:?}");
                assert!(cleaned.windows(2).all(|w| w[0].1 < w[1].1), "tags out of order");
                compared += 1;
            }
        }
        assert!(compared > 500, "{compared}");
    }

    /// Review of #59, finding 3: the rings are checked as they are given back. A ring that goes
    /// back to its stored form can meet a neighbour whose detail was only clear of its detailed
    /// form; detail that clashes, or that leaves a ring nested otherwise, is not returned at all.
    #[test]
    fn what_is_given_back_is_what_was_checked() {
        let (limits, budget) = (Limits::default(), EdgeBudget::default());
        let Some(owner) = fantasymapcraft_base::ObjectId::from_raw(1).map(Owner::Entry) else { return };
        // Two islands 4,000 quanta apart; and one island with a lake.
        let (Some(west), Some(east)) = (square(0, 0, 20_000, 20_000), square(24_000, 0, 44_000, 20_000)) else { return };
        let (Some(land), Some(lake)) = (square(0, 0, 60_000, 60_000), square(500, 500, 1_500, 1_500)) else { return };
        let lake = lake.with_winding(if land.winding() == Winding::Clockwise { Winding::CounterClockwise } else { Winding::Clockwise });
        let islands = [(0, 0, west.clone()), (1, 0, east.clone())];
        let nested = [(0, 0, land.clone()), (0, 1, lake.clone())];
        let (Some(two), Some(one)) = (geometry(&islands, owner, 1000.0), geometry(&nested, owner, 1000.0)) else { return };
        let run = |g: &Geometry<'_>, last: Emitted| {
            let mut stats = EdgeStats::default();
            let rings = settle(g, last, 1000.0, &limits, &budget, &mut stats, None).map(|r| r.0).unwrap_or_default();
            (rings, stats)
        };
        let same = |rings: &[Given], g: &Geometry<'_>| {
            rings.iter().zip(&g.rings).all(|(given, r)| r.stored.as_ref().is_some_and(|s| given.ring(s).as_ref() == Some(&**s)))
        };
        let unmoved = |ring: &Ring| shifted(ring, |_| false, (0, 0));

        // Detail that is safe is given back.
        let (rings, stats) = run(&two, vec![unmoved(&west), shifted(&east, |p| p.x == 24_000, (500, 0))]);
        assert!(!stats.stored_fallback && stats.unresolved_cells == 0 && rings.len() == 2 && !same(&rings, &two), "{stats:?}");

        // The west island's detail turned over, so that ring goes back to its stored form; the
        // east island's detail reaches over the west island's stored edge, clear of the turned
        // ring's points.
        let turned: Vec<(GridPoint, bool, u32)> =
            (0u32..).zip([(0, 0), (0, 20_000), (10_000, 20_000), (10_000, 0)]).map(|(i, (x, y))| (GridPoint::new(x, y), true, i)).collect();
        let (rings, stats) = run(&two, vec![turned, shifted(&east, |p| p.x == 24_000, (-5_000, 0))]);
        assert!(stats.rings_kept == 1 && stats.unresolved_cells > 0 && stats.stored_fallback, "{stats:?}");
        assert!(same(&rings, &two), "detail that crosses a ring given back as stored was returned");

        // A lake whose detail lands outside its land crosses nothing, and is still not returned.
        let (rings, stats) = run(&one, vec![unmoved(&land), shifted(&lake, |_| true, (0, -1_800))]);
        assert!(stats.unresolved_cells == 0 && stats.stored_fallback, "{stats:?}");
        assert!(same(&rings, &one), "a lake outside its land was returned");
    }

    /// Fix round 2 (review of #73): which of a frame's pieces lie on a ring given back as stored is
    /// found through an index built once per result, each piece once, its comparisons counted:
    /// 2,500 kept lakes and a long stroke's 60,000 pieces stay far inside [`MAX_KEPT_WORK`], with the
    /// same answer as a scan of every ring; a crowd of kept edges in one cell that every piece
    /// would read is refused past the budget, and a host then draws the frame unfactored, said.
    #[test]
    fn kept_rings_are_classified_through_an_index_within_a_budget() {
        let limits = Limits::default();
        let lake = |x: i64, y: i64| Ring::new([(x, y), (x + 5_000, y), (x + 5_000, y + 1_000), (x, y + 1_000)].map(|(x, y)| GridPoint::new(x, y)), &limits);
        let lakes: Vec<Ring> = (0..50).flat_map(|i| (0..50).map(move |j| (i, j))).filter_map(|(i, j)| lake(i * 40_000, j * 40_000).ok()).collect();
        assert_eq!(lakes.len(), 2_500);
        let factors = EdgeFactors::with_kept(16, lakes.clone());
        // A long stroke's pieces across the field, and the lakes' own edges cut in two.
        let mut pieces: Vec<(GridPoint, GridPoint)> =
            (0..60_000i64).map(|k| (GridPoint::new(k * 33, k * 31), GridPoint::new(k * 33 + 20, k * 31 + 7))).collect();
        pieces.extend(lakes.iter().flat_map(Ring::edges).map(|(a, b)| (a, GridPoint::new((a.x + b.x) / 2, (a.y + b.y) / 2))));
        let flags = factors.kept_flags(pieces.iter().copied(), MAX_KEPT_WORK).unwrap_or_default();
        assert_eq!(flags.len(), pieces.len());
        let scanned: Vec<bool> = pieces.iter().map(|&(a, b)| on_rings(&lakes, a, b)).collect();
        assert!(flags == scanned && flags.iter().filter(|f| **f).count() == 10_000);
        // The work is the kept edges in each piece's cell, a few dozen at most here: under a
        // million comparisons, where a scan of every ring makes 700 million.
        assert!(factors.kept_flags(pieces.iter().copied(), 1_000_000).is_some());
        // Every kept edge in one cell, and every piece in it: refused past the budget.
        let crowd: Vec<Ring> = (0..400).filter_map(|k| lake(k * 100, (k % 20) * 1_100).ok()).collect();
        let crowded = EdgeFactors::with_kept(20, crowd);
        let here: Vec<(GridPoint, GridPoint)> = (0..20_000).map(|k| (GridPoint::new(k, 3), GridPoint::new(k + 1, 3))).collect();
        assert!(crowded.kept_flags(here.iter().copied(), MAX_KEPT_WORK).is_none());
        // An index past its entries is not built: the flags are refused, the scan still answers.
        let wide: Vec<Ring> = (0..2)
            .filter_map(|k| {
                Ring::new([(0, k * 10), (1 << 21, k * 10), (1 << 21, k * 10 + 5), (0, k * 10 + 5)].map(|(x, y)| GridPoint::new(x, y)), &limits).ok()
            })
            .collect();
        assert_eq!(wide.len(), 2);
        let unindexed = EdgeFactors::with_kept(4, wide);
        assert!(unindexed.kept_flags([(GridPoint::new(0, 0), GridPoint::new(1, 0))], MAX_KEPT_WORK).is_none());
    }

    /// The local last check (P1 land edge v2) compares what may have changed since a derivation
    /// whose rings were all clean: a ring given back as stored one time and detailed the other is
    /// changed along its whole length, however far the change, so a clash it makes with detail
    /// that did not change is still found.
    #[test]
    fn a_ring_given_back_otherwise_than_before_is_checked_whole() {
        let (limits, budget) = (Limits::default(), EdgeBudget::default());
        let Some(owner) = fantasymapcraft_base::ObjectId::from_raw(1).map(Owner::Entry) else { return };
        let (Some(west), Some(east)) = (square(0, 0, 20_000, 20_000), square(24_000, 0, 44_000, 20_000)) else { return };
        let islands = [(0, 0, west.clone()), (1, 0, east.clone())];
        let Some(two) = geometry(&islands, owner, 1000.0) else { return };
        // The west island turns over (given back as stored); the east island's detail reaches
        // over its stored edge. Before, the west island was detailed and clear of it.
        let turned: Vec<(GridPoint, bool, u32)> =
            (0u32..).zip([(0, 0), (0, 20_000), (10_000, 20_000), (10_000, 0)]).map(|(i, (x, y))| (GridPoint::new(x, y), true, i)).collect();
        let far = GridRect::new(GridPoint::new(900_000, 900_000), GridPoint::new(901_000, 901_000));
        let run = |kept_before: &[Ring]| {
            let mut stats = EdgeStats::default();
            let kept_before: Vec<Arc<Ring>> = kept_before.iter().cloned().map(Arc::new).collect();
            let prior = Prior { influence: Areas::of(&[far]), kept: &kept_before };
            let last = vec![turned.clone(), shifted(&east, |p| p.x == 24_000, (-5_000, 0))];
            let _ = settle(&two, last, 1000.0, &limits, &budget, &mut stats, Some(&prior));
            stats
        };
        let stats = run(&[]);
        assert!(stats.rings_kept == 1 && stats.unresolved_cells > 0 && stats.stored_fallback, "{stats:?}");
        // Given back as stored both times, the same ring is as before: only a change can clash.
        let stats = run(std::slice::from_ref(&west));
        assert!(stats.rings_kept == 1 && stats.unresolved_cells == 0, "{stats:?}");
    }

    /// Verification of #59, finding 1: the whole-outline fallback takes the detail of a distant
    /// ring away, outside `edge_influence` of the change that caused it, and brings it back when
    /// the clash is gone. `changed_from` asks for the whole object both ways, and for the
    /// influence area only between two results that kept their detail.
    #[test]
    fn a_fallback_invalidates_the_whole_object() {
        let (limits, budget) = (Limits::default(), EdgeBudget::default());
        let Some(owner) = fantasymapcraft_base::ObjectId::from_raw(1).map(Owner::Entry) else { return };
        // Two islands 4,000 quanta apart, and a third far from both.
        let (Some(west), Some(east), Some(far)) = (square(0, 0, 20_000, 20_000), square(24_000, 0, 44_000, 20_000), square(900_000, 0, 920_000, 20_000)) else {
            return;
        };
        let stored = [(0, 0, west.clone()), (1, 0, east.clone()), (2, 0, far.clone())];
        let Some(three) = geometry(&stored, owner, 1000.0) else { return };
        let run = |east_by: i64| {
            let mut stats = EdgeStats::default();
            let last = vec![shifted(&west, |_| false, (0, 0)), shifted(&east, |p| p.x == 24_000, (east_by, 0)), shifted(&far, |p| p.x == 900_000, (300, 0))];
            let rings = settle(&three, last, 1000.0, &limits, &budget, &mut stats, None).map(|r| r.0).unwrap_or_default();
            let far = rings.get(2).zip(three.rings.get(2)).and_then(|(given, r)| given.ring(r.stored.as_ref()?));
            (Detailed { stats, cache: EdgeCache { cell_log2: three.size.log2(), amp_bits: 1000f64.to_bits(), ..EdgeCache::default() } }, rings, far)
        };
        // The change is between the two near islands; the far one is outside its influence.
        let dirty = GridRect::new(GridPoint::new(20_000, 0), GridPoint::new(24_000, 20_000));
        let Ok(influence) = edge_influence(dirty, 1000.0) else { return };
        assert!(far.points().iter().all(|p| !influence.contains(*p)));
        let ((safe, safe_rings, safe_far), (clash, _, clash_far), (again, again_rings, again_far)) = (run(500), run(-5_000), run(600));
        assert!(!safe.stats.stored_fallback && clash.stats.stored_fallback && !again.stats.stored_fallback);
        assert!(safe_far != clash_far && clash_far == Some(far.clone()), "the distant ring kept its detail through a fallback");
        assert_eq!(clash.changed_from(&safe, dirty), Ok(EdgeChange::Whole), "into the fallback");
        assert_eq!(again.changed_from(&clash, dirty), Ok(EdgeChange::Whole), "out of the fallback");
        // Between two results with their detail, the area is enough: the distant ring is the same.
        assert_eq!(again.changed_from(&safe, dirty), Ok(EdgeChange::Within(influence)));
        assert!(again_far == safe_far && again_rings != safe_rings);
    }
}
