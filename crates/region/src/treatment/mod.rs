//! Coast treatments (HP-02; R5 CO1b): ripples, shallows and a hatched shore on the water side of
//! a land region, derived from its outline, never stored (HP-11).
//!
//! **What follows the coast.** Every treatment follows a **smoothed copy** of the detailed coast
//! ([`smooth`], HP-02 Q3: lines on the fractal detail look busy), within `smoothing` of it. A
//! treatment at distance `d` is drawn from the smoothed copy **grown by `d`** (`geom::grow`, round
//! joins, its rounds within a tolerance): the grown region's rings are the line before the pen.
//! So:
//!
//! - a line lies at `d` from the smoothed copy (less the grow's tolerance), so between
//!   `d − smoothing − τ` and `d + smoothing` from the coast, on the water side (requirement 1);
//! - two islands closer than `2d` grow into one region and share one ring; a bay narrower than
//!   `2d` is closed over and its line disappears, never turning inside out; a lake keeps its own
//!   ring inside it, and an island in the lake its own ring inside that (requirements 2 and 3);
//! - the pen's ink reaches at most [`Pen::reach`] from the line, and a treatment is refused unless
//!   that and the smoothing stay short of its distance, so no ink enters land.
//!
//! **Ripples** are `count` lines at `first + spacing·(1 + growth + … + growth^(i−1))`, each with
//! its own seed ([`pen`]), fading by `fade` from the first to the last; a treatment is refused
//! when the pen's reach could let two ripples touch. **Shallows** are `bands` areas: the copy
//! grown by `distance·k/bands`, each containing the one inside it (made so by a union), painted
//! outermost first, each at the opacity that makes the stack of them read as the band's opacity,
//! falling from `opacity` at the coast to `opacity/bands` at the last band. Nested areas never
//! leave a gap between bands nor paint a band twice by accident: a band's edge is the edge of one
//! area painted over the one below, so there is one antialiased edge, not two that meet
//! (requirement 4, HP-12). They are drawn under the land, which covers what lies under it.
//! **Hatching** ([`hatch`]) is pen marks across the band from `near` to `far`.
//!
//! **Locality and determinism** (requirements 5, 6): the smoothing works between anchors (put where
//! the coast crosses a fixed map grid, and hashed vertices: [`smooth`]), the pen's samples and the
//! hatch stations are lattice points phased from the map's origin along each edge's line, not from
//! its ends ([`pen::Lattice`]; computed from the edge's line in lowest terms, so the same bits),
//! every coarsening is decided per grid cell from what lies near it (below), and
//! `geom`'s grow and union are canonical. An edit leaves the geometry the same bits away from where
//! the coast changed (`region/it::treatment` checks it after a far stroke and after a long edge is
//! lengthened at its far end).
//!
//! **Level of detail** (`lod`, map units per pixel; [`Lod::FULL`] for export, which thins
//! nothing): a ripple less than [`MIN_GAP_PX`] beyond the one before is left out, hatch stations
//! closer than that are thinned to every 2^k-th lattice point, a band thinner than a pixel merges
//! with the next, and the smoothing and the pen's step are at least half a pixel. **Bounds**
//! (requirement 7): parameters past their ranges are refused (§4.9) before any work; the land's
//! vertices are capped; every stage counts the points it would make before it makes them
//! ([`TreatmentBudget::max_points`]) and the hatching's edge tests are charged
//! ([`TreatmentBudget::max_work`]); and the pen's samples and the hatch marks' points are held,
//! **per grid cell** the coast crosses and the cells it pays for, per level drawn: each cell drawn
//! in pays for its own drawing up to a **floor's share**, [`TreatmentBudget::per_level`] times
//! [`TreatmentBudget::cell_floor`], and what the cells a coast cell pays for draw past their
//! shares is paid by `per_level` times the coast's points in the cell (its vertices and where it
//! crosses into the cell) past the floor. A share pays only for its own cell's drawing: an empty
//! sea cell's unused share is not lent to a dense coast beside it. With one cell drawn in, that is
//! `per_level · max(points, floor)`, requirement 7's rule. A cell the coast does not cross is paid
//! for by the nearest one it does within the treatment's reach. Past it, the pen's step is doubled there (at most [`MAX_COARSENING`] times), the hatching's marks
//! drawn in fewer steps and then thinned there (at most [`MAX_HATCH_COARSENING`] times;
//! [`Treated::coarsened`] says so), and then the treatment is refused. The lines' own vertices, as
//! the grow made them, are drawn too and bounded by the boolean budget. So a level draws at most
//! `per_level · (Σ points past the floor in a paying cell + drawing cells · floor)` samples, plus
//! two a line vertex. The floor ([`CELL_FLOOR_VERTICES`] = 96, giving 384 points per cell drawn:
//! 120 mu of ripple at the pen's 0.625 mu step) and a share for every cell drawn in read requirement 7's "4× the coast's vertices" for a
//! coast stored sparsely, where the lines' points follow the coast's length, not its vertices:
//! ordinary generated World coasts and convex capes draw at full detail while very dense coasts
//! still coarsen, and every decision stays local.
//!
//! **Metering** ([`treat_metered`]): a caller's [`Meter`] (a derivation's work budget and its
//! cancellation) is charged as the treatment goes, before what it pays for: the smoothing's
//! points, each grow's input, the points each stage would make, the hatch indexes' segments and
//! entries and each hatch query's edge tests. Every grow, union and region drawn from loops first
//! reserves `geom`'s **estimate** of the vertices it gives
//! ([`fantasymapcraft_geom::grow_vertex_estimate`],
//! [`fantasymapcraft_geom::BooleanBound::vertex_estimate`]) and once made settles to what it gave:
//! the rest given back, any excess charged after ([`Meter::reserve`]: by default a charge like any
//! other; a meter with a byte account, which bounds the operation, may charge only what it gave,
//! [`Meter::settle`]). A charge refused stops the treatment there,
//! before the operation it was for; what it did until then stays paid, a refused operation's
//! reservation included. The meter never coarsens anything, so the drawing never depends on how
//! much of the caller's budget was left.
//!
//! **Side by side** (`src/treatment/beside.rs`): the ripples, each grown from the same copy, are worked out
//! on as many threads as the meter allows ([`Meter::at_once`]), and where the room or the steps run out
//! there, one after another: the same treatment, or the same refusal, as on one thread.
//!
//! **The contract with `geom`.** The meter is enforced per `geom` operation, not inside one: an
//! operation that the meter let start may pass the caller's remaining allowance (its estimate is
//! not a proven bound, and without a byte account computing it allocates before it is charged; with
//! one, the operation counts it in the account, "Memory" below), by at most what `geom`'s
//! own budget ([`TreatmentBudget::boolean`]) lets that one operation do, checked before its engine
//! runs: `boolean` and `MultiPolygon::from_loops` (`geom/src/boolean.rs`: `within_vertices`, then
//! `engine_shapes` → `checked_bound` → `pairs_within`) and `grow` (`geom/src/grow.rs`: `prepare`,
//! then its union `from_loops`). The water line has the same contract. Those checks cap the
//! vertices and the pairs of segments whose bounds overlap; the default budget sets no byte cap
//! (`max_bytes`, `max_outline_bytes`), so the working memory of an operation's later split rounds
//! and column layout is not capped by them, and grow's outline engine is checked on its corners'
//! boxes unweighted (`prepare`; only rounds that go the long way are weighted).
//!
//! **Memory** (#673): a meter may keep a run's byte account ([`Meter::account`], `geom`'s
//! `Account`), which bounds what the treatment holds at once, not only each operation. Every
//! `geom` operation is then counted in it (`boolean_counted_reserving`,
//! `from_loops_counted_reserving`, `grow_counted_reserving`: the counting of the estimate the meter
//! reserves, charged before it allocates and done once, inside the operation, which tells the
//! estimate before its engine runs; the engine's working memory by its bound before it runs, their
//! own buffers as they grow, then the result, which stays charged while the treatment keeps it and
//! goes when it lets it go); and the treatment's own large buffers are charged before they are
//! made: the smoothing's working set ring by ring (the cut points, anchors, pieces and
//! Douglas–Peucker's buffers, `smooth`'s `SMOOTH_BYTES_PER_POINT`) and its loops, the coast cut
//! into cells, the cuts' loops, the rings' index and edges a window reads, the pen's stations and
//! loops ([`PEN_BYTES_PER_STATION`] a station, settled to the loops once drawn), the hatching's
//! edges, indexes, marks and loops, the copy each band keeps for the next, and the given
//! treatment's index and the loops a window reads from it. The cell maps (an entry a cell) are
//! charged before they are made as large as one entry a point, and settled to their size once
//! made. Once a public operation ([`treat_metered`], [`treat_in`], [`treated_in`],
//! [`GivenTreatment::work_out`], [`smooth::smoothed_metered`]) has ended, the account holds what
//! it held on entry and what the operation gives, and on any refusal (the account's, the meter's,
//! a cancellation) exactly what it held on entry. Past the account's cap the treatment is refused with
//! `geom`'s `TooMuchMemory` before the buffer it was for, as a meter's no refuses it; the treatment
//! never depends on the account (`testkit`'s `geom_memory` checks the account's peak against the
//! allocator's, and the treatment against the one made uncounted). Without an account (the
//! default, [`Unmetered`]) nothing is counted.
//!
//! The region of a line's ink or of the hatching's marks (many loops, short edges) is made in strips on as many threads as
//! the meter allows ([`Meter::at_once`]), the same one as at once (`MultiPolygon::from_loops_beside`); `geom`'s vertex and
//! pair budgets are then each strip's, and the meter is told the loops' points.
//!
//! **The neighbourhood of a coarsening.** Let `R` be the treatment's reach in grid cells, plus two
//! (`⌊reach / 32 mu⌋ + 2`). A cell's payer is the nearest coast cell within `R` of it; a payer's
//! choice depends on its own coast and on the drawing cells it pays for (within `R` of it: their
//! summed cost and their shares, each its own cost up to a floor's share), whose stations and
//! payers depend on the line in those cells and on the coast within `R` of them. So the shares do
//! not widen the neighbourhood: an edit changes the plan only within `3R` cells of the cells
//! whose coast changed (or `2R` cells of those whose stations changed). A
//! ripple's ink at a station reaches at most the next cell: ripples change only within `3R + 1`
//! cells
//! (`region/it::treatment::a_cell_tipped_over_its_budget_changes_the_treatment_only_near_it`). A
//! hatch mark is at most the band's depth `D = far − near` long (and a pen wide); it depends on
//! its station's plan, on the band within `D` of its station, and on the marks that cross it as
//! they were before any was cut (their stations within `2D` of its own), each of which depends
//! only on its own station's plan and the band near it. So a point of hatch ink depends on plans
//! within `3D` and a pen's width of it, and the hatching changes only within `3R + H` cells, with
//! `H = ⌈3·(D + pen width) / 32 mu⌉ + 1`
//! (`region/it::treatment::a_cell_tipped_over_its_budget_changes_the_hatching_only_near_it`). The
//! band changes only within the reach of the coast that changed, inside these bounds.
//!
//! **How far an edit reaches** ([`CoastTreatment::change_reach`]), as a distance (the larger of
//! the two axes', what growing a rectangle covers) from where the land changed: the edges an edit
//! changed (those before or after it that are not in both), but an edge along an axis that was
//! only cut short or lengthened on its own line from where its end moved. `G` is the grid's
//! cell, `r` the reach, `R` as above and `e = max(G, 2r, ℓ)`, an **edge's reach**, where `ℓ` is
//! the treatment's [`Treated::long_edge`] (the larger of the treatments before and after the
//! edit): the longest edge that does not run along an axis, on the larger of its axes, of every
//! region the treatment reads or makes (the copy, every grow, union and difference and their
//! operands, the pen's loops and their region), measured, not assumed. A piece of the copy lies
//! in one cell, but region making drops a vertex the boundary runs straight on through, so where
//! pieces line up exactly (a straight slanted coast whose grid crossings fall on lattice points)
//! or their offsets do (narrow inlets an offset closes, so the offsets on either side meet on one
//! line), they become one edge as long as the run, and a cut anywhere along it can turn all of
//! it: `ℓ` counts every such edge where it is made. Along an axis a line, its lattice and where it
//! is cut stay the same bits however far it runs, so its length does not matter. So every edge
//! an operation reads or makes is at most `e` long or runs along an axis, and so is the step from
//! a station of a line to the next (both on one of its edges). And every `geom` operation
//! (a union, a grow, a boolean) **carries a change at most an edge further**: where an edge that
//! did not change is cut where a changed one crosses it, or joined to one it runs straight on
//! into, the piece it gives runs from there to its own other end, and the cut's rounding can turn
//! its line. So:
//!
//! 1. the **copy** changes within `2G + e`: a changed piece lies in a cell the changed coast is in
//!    (a ring kept as a triangle in two), and the union of the loops carries it an edge;
//! 2. a **line** at `d ≤ r` (a ripple's spine, a band's or the hatching's edges) changes within
//!    `L = 2G + e + r + e`: a point of a grown region's boundary depends on the copy within `d`;
//! 3. a cell's **plan** (above) changes within `P = max((3R + 1)·G, (2R + 1)·G + L)`: only where a
//!    cell the changed coast is in lies within `3R` cells, or one whose stations (on the lines)
//!    changed lies within `2R`, and the farthest point of a cell `k` cells from another is
//!    `(k + 1)·G` from any point of it;
//! 4. **ripples** within `P + 2e + 3p` (`p` their pen's reach): a loop of ink joins neighbouring
//!    stations, at most `e` apart, `p` to either side, and their union carries a change an edge
//!    of ink (`e + 2p`) further;
//! 5. **shallows** within `L + bands·e`: each band is united with the one inside it (the first,
//!    zoomed out, with the land: `ℓ` counts the land's edges there too);
//! 6. **hatching** within `P + 3D + h + m + max(e, m)` (`D = far − near`, `h` the pen's reach and
//!    width, `m = D + 2h` a mark's longest edge): a point of hatch ink depends on plans and band
//!    within `3D` and `h` of it (above), and the marks' region and its difference with the inner
//!    edge each carry a change an edge further;
//!
//! the most of the parts drawn, and [`SNAP_SLACK`]. With the World look's three ripples (`r`
//! 10.6 map units, `R = 2`, `e = G` where `ℓ ≤ G`) that is about 364 map units: the `(3R + 1)·G` of a cell's
//! own neighbourhood above is measured from the cell, not the coast, and does not count the cut
//! pieces. Checked where edits change the treatment farther than its reach (a tipped cell's
//! ripples and hatching, a cape):
//! `region/it::treatment::an_edit_changes_the_treatment_only_within_its_change_reach`.

mod again;
mod beside;
mod given;
mod hatch;
pub mod pen;
pub mod smooth;
mod window;

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Seed};
use fantasymapcraft_brush_model::coast::{CoastHatching, CoastParams, CoastRipples, CoastShallows};
pub use fantasymapcraft_brush_model::coast::{LINE_TOLERANCE_MU, MAX_BANDS, MAX_GROWTH, MAX_RIPPLES, MAX_SMOOTHING_MU};
use fantasymapcraft_geom::{
    Account, BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean, boolean_bound, boolean_counted_reserving, grow,
    grow_counted_reserving, grow_vertex_estimate, loops_bound,
};

use fantasymapcraft_brush::BrushError;

use crate::Lod;
use crate::consequence::{DEFAULT_MAX_LAND_VERTICES, SNAP_SLACK};
pub use again::{Again, WORTH, Whole};
pub use given::GivenTreatment;
pub use pen::MIN_PEN_WIDTH_MU;
pub use pen::Pen;
use pen::{Ink, draw_ring, resample};

/// The least gap, in device pixels, between two lines drawn at a level of detail.
pub const MIN_GAP_PX: f64 = 3.0;
/// The least coast a grid cell's budget is counted for, in vertices, by default
/// ([`TreatmentBudget::cell_floor`]): a cell a coast stored sparsely crosses, or a line far out
/// where there is no coast, needs some points for its lines whatever the coast has there. At
/// `per_level = 4`, 96 vertices allows 384 points (120 mu of ripple at the pen's 0.625 mu step, or
/// 64 mu of 1 mu hatching) per cell drawn: enough for ordinary generated World coasts and convex
/// capes at full detail while still coarsening very dense coasts.
pub const CELL_FLOOR_VERTICES: u64 = 96;
/// How many times a ripple's pen step is doubled in a cell over its budget before the treatment is
/// refused.
pub const MAX_COARSENING: u32 = 3;
/// How many times the hatching is made coarser in a cell over its budget (its marks' steps halved,
/// then its stations) before the treatment is refused.
pub const MAX_HATCH_COARSENING: u32 = 5;
/// The most points a treatment's stage may make at once, by default (counted before it runs).
pub const DEFAULT_MAX_POINTS: u64 = 1 << 23;
/// The most edges the hatching may test against its marks, by default.
pub const DEFAULT_MAX_WORK: u64 = 1 << 27;

/// Lines stepping out to sea (see the [module](self) docs). Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ripples {
    inner: CoastRipples,
    pen: Pen,
}

impl Ripples {
    /// `count` ripples (1 to [`MAX_RIPPLES`]), the first `first` from the coast, then `spacing`
    /// apart, each gap `growth` (1 to [`MAX_GROWTH`]) times the one before, the last drawn at
    /// `1 − fade` (0 to 1) of the first's opacity, all with `pen`. Refused: a value out of its
    /// range; a spacing not beyond twice the pen's reach and the grow's tolerance
    /// ([`LINE_TOLERANCE_MU`]; two ripples could touch, §4.9's spacing below the line width); the last ripple past the farthest water line
    /// (`MAX_WATER_DISTANCE_MU`).
    pub fn new(count: u8, first: Mu, spacing: Mu, growth: f64, fade: f64, pen: Pen) -> Result<Self, BrushError> {
        Ok(Self { inner: CoastRipples::new(count, first, spacing, growth, fade, pen.0)?, pen })
    }

    pub fn count(&self) -> u8 {
        self.inner.count()
    }

    /// The first ripple's distance from the coast, in quanta.
    pub fn first(&self) -> f64 {
        self.inner.first()
    }

    /// The spacing between the first two ripples, in quanta.
    pub fn spacing(&self) -> f64 {
        self.inner.spacing()
    }

    pub fn growth(&self) -> f64 {
        self.inner.growth()
    }

    pub fn fade(&self) -> f64 {
        self.inner.fade()
    }

    /// Each ripple's distance from the coast, in quanta.
    pub fn distances(&self) -> Vec<f64> {
        self.inner.distances()
    }

    pub fn pen(&self) -> &Pen {
        &self.pen
    }
}

/// Banded shallows (see the [module](self) docs). Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shallows(CoastShallows);

impl Shallows {
    /// `bands` bands (1 to [`MAX_BANDS`]) out to `distance` from the coast (at most
    /// `MAX_WATER_DISTANCE_MU`), `opacity` (above 0, at most 1) at the coast.
    pub fn new(distance: Mu, bands: u8, opacity: f64) -> Result<Self, BrushError> {
        Ok(Self(CoastShallows::new(distance, bands, opacity)?))
    }

    /// The outer distance from the coast, in quanta.
    pub fn distance(&self) -> f64 {
        self.0.distance()
    }

    pub fn bands(&self) -> u8 {
        self.0.bands()
    }

    pub fn opacity(&self) -> f64 {
        self.0.opacity()
    }

    /// Each band's outer distance from the coast, in quanta, nearest first.
    pub fn distances(&self) -> Vec<f64> {
        self.0.distances()
    }
}

/// A hatched shore (see [`hatch`]). Distances in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hatching {
    inner: CoastHatching,
    pen: Pen,
}

impl Hatching {
    /// Marks across the band from `near` to `far` from the coast, about `spacing` apart, each
    /// shortened by up to `jitter` (0 to 1) of the band's depth, drawn with `pen`. Refused: a
    /// value out of range; `far` not beyond `near` by three pen widths; a spacing less than twice
    /// the pen's reach.
    pub fn new(near: Mu, far: Mu, spacing: Mu, jitter: f64, pen: Pen) -> Result<Self, BrushError> {
        Ok(Self { inner: CoastHatching::new(near, far, spacing, jitter, pen.0)?, pen })
    }

    /// The band's inner distance from the coast, in quanta.
    pub fn near(&self) -> f64 {
        self.inner.near()
    }

    /// The band's outer distance from the coast, in quanta.
    pub fn far(&self) -> f64 {
        self.inner.far()
    }

    /// The spacing between stations, in quanta.
    pub fn spacing(&self) -> f64 {
        self.inner.spacing()
    }

    pub fn jitter(&self) -> f64 {
        self.inner.jitter()
    }

    pub fn pen(&self) -> &Pen {
        &self.pen
    }
}

/// A coast treatment: what a look gives a land layer's coast (HP-02 §2's stack, its ripples,
/// shallows and hatching parts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoastTreatment {
    inner: CoastParams,
    ripples: Option<Ripples>,
    shallows: Option<Shallows>,
    hatching: Option<Hatching>,
    seed: Seed,
}

impl CoastTreatment {
    /// The treatment of `ripples`, `shallows` and `hatching` (at least one), following the coast
    /// smoothed within `smoothing` (0 to [`MAX_SMOOTHING_MU`]), seeded by `seed`. Refused: nothing
    /// to draw; a smoothing out of range; a line whose pen's reach and the smoothing would reach
    /// the coast (the first ripple, or the hatching's near edge, too close for its pen); a first
    /// shallow band no wider than the smoothing and its grow's rounds (it would leave a sliver of
    /// sea between the land and the band).
    pub fn new(smoothing: Mu, ripples: Option<Ripples>, shallows: Option<Shallows>, hatching: Option<Hatching>, seed: Seed) -> Result<Self, BrushError> {
        let inner = CoastParams::new(smoothing, ripples.map(|r| r.inner), shallows.map(|s| s.0), hatching.map(|h| h.inner))?;
        Ok(Self { inner, ripples, shallows, hatching, seed })
    }

    pub fn ripples(&self) -> Option<&Ripples> {
        self.ripples.as_ref()
    }

    pub fn shallows(&self) -> Option<&Shallows> {
        self.shallows.as_ref()
    }

    pub fn hatching(&self) -> Option<&Hatching> {
        self.hatching.as_ref()
    }

    /// The smoothing, in quanta.
    pub fn smoothing(&self) -> f64 {
        self.inner.smoothing()
    }

    pub fn seed(&self) -> Seed {
        self.seed
    }

    /// The same treatment with another seed.
    pub fn with_seed(self, seed: Seed) -> Self {
        Self { seed, ..self }
    }

    /// How far anything it draws reaches from the coast, in whole quanta: the farthest line and
    /// its pen's reach, the smoothing and [`SNAP_SLACK`].
    pub fn reach(&self) -> i64 {
        self.inner.reach()
    }

    /// How far an edit of the coast can change what it draws, in whole quanta, along either axis
    /// (what growing a rectangle by it covers), where the treatments before and after it have no
    /// [`Treated::long_edge`] longer than a cell or twice the reach: nothing it draws farther than
    /// this from every land edge the edit changed (before or after) changes. Derived from the code
    /// in the [module](self) docs ("How far an edit reaches"); a bound, not the least one. With
    /// longer edges, [`CoastTreatment::change_reach_over`].
    pub fn change_reach(&self) -> i64 {
        self.change_reach_over(0)
    }

    /// [`CoastTreatment::change_reach`] where the treatments before and after an edit have
    /// slanted edges up to `long_edge` long (the larger of their [`Treated::long_edge`]).
    pub fn change_reach_over(&self, long_edge: i64) -> i64 {
        let g = smooth::ANCHOR_GRID;
        let r = self.reach();
        let cells = r.div_euclid(g).saturating_add(2);
        let e = edge_reach(r).max(long_edge);
        let line = g.saturating_mul(2).saturating_add(e).saturating_add(r).saturating_add(e);
        let plan =
            cells.saturating_mul(3).saturating_add(1).saturating_mul(g).max(cells.saturating_mul(2).saturating_add(1).saturating_mul(g).saturating_add(line));
        let mut out = 0i64;
        if let Some(s) = &self.shallows {
            out = out.max(line.saturating_add(e.saturating_mul(i64::from(s.bands()))));
        }
        if let Some(rp) = &self.ripples {
            let p = whole(rp.pen.reach());
            out = out.max(plan.saturating_add(e.saturating_mul(2)).saturating_add(p.saturating_mul(3)));
        }
        if let Some(h) = &self.hatching {
            let (depth, pen) = (whole(h.far() - h.near()), whole(h.pen.reach() + h.pen.width()));
            let mark = depth.saturating_add(pen.saturating_mul(2));
            out = out.max(plan.saturating_add(depth.saturating_mul(3)).saturating_add(pen).saturating_add(mark).saturating_add(e.max(mark)));
        }
        out.saturating_add(SNAP_SLACK)
    }

    /// How far its ink reaches from the line it follows, in whole quanta: the widest of its pens'
    /// reach and [`SNAP_SLACK`] (0 and the slack for shallows alone).
    pub fn ink_reach(&self) -> i64 {
        let pens = self.ripples.map(|r| r.pen).into_iter().chain(self.hatching.map(|h| h.pen));
        whole(pens.map(|p| p.reach()).fold(0.0, f64::max)).saturating_add(SNAP_SLACK)
    }
}

/// `q` quanta rounded up to whole ones (a distance the parameters' checks keep small).
fn whole(q: f64) -> i64 {
    // At most a few hundred map units: far inside i64.
    q.ceil() as i64
}

/// How long an edge of a treatment's copy, of a line grown from it or between two of a line's
/// stations may be on either axis, unless it runs along one (see the [module](self) docs, "How
/// far an edit reaches"): a cell, or the diameter of the farthest round.
fn edge_reach(reach: i64) -> i64 {
    smooth::ANCHOR_GRID.max(reach.saturating_mul(2))
}

/// Where a treatment charges its work as it goes (see the [module](self) docs, "Metering").
pub trait Meter {
    /// Charges `steps` (points made, edges tested, vertices reserved); `false` stops the
    /// treatment, which is then refused with [`BrushError::OverVertexBudget`] (the meter knows
    /// why it said no).
    fn spend(&mut self, steps: u64) -> bool;

    /// Reserves `steps` for one `geom` operation about to run: `geom`'s estimate of the vertices
    /// it gives, settled once it has run ([`Meter::settle`]). `false` stops the treatment before the
    /// operation, as [`Meter::spend`] does. By default charged as [`Meter::spend`]; a meter whose
    /// operations are bounded otherwise (a byte cap in [`TreatmentBudget::boolean`], checked
    /// before each runs) may let one start past what it has left and count what it settles to.
    fn reserve(&mut self, steps: u64) -> bool {
        self.spend(steps)
    }

    /// Gives back `steps` of a reservation the operation did not use (never more than was charged
    /// for it).
    fn refund(&mut self, steps: u64);

    /// The operation `reserved` was reserved for has run and given `made` vertices: by default the
    /// rest is given back, or what it gave past it charged (`false` stops the treatment). A meter
    /// that charges no reservation charges `made`.
    fn settle(&mut self, reserved: u64, made: u64) -> bool {
        if made > reserved {
            return self.spend(made - reserved);
        }
        self.refund(reserved - made);
        true
    }

    /// The run's byte account (#673; see the [module](self) docs, "Memory"), if the meter keeps
    /// one: every `geom` operation is counted in it, and the treatment's own large buffers and
    /// the regions it keeps are charged to it before they are made, so a treatment past its cap
    /// is refused there (`geom`'s `TooMuchMemory`). `None` (the default): nothing is counted.
    fn account(&mut self) -> Option<&mut Account> {
        None
    }

    /// How many threads a treatment may be worked out on (`src/treatment/beside.rs`): by default one, the caller's. What it
    /// gives is the same whatever this says; so is whether it is refused, as long as the meter charges no reservation, whose
    /// sum at any time hangs on which thread comes first: one that does keeps to one thread.
    fn at_once(&self) -> usize {
        1
    }
}

/// A meter that never stops a treatment ([`treat`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Unmetered;

impl Meter for Unmetered {
    fn spend(&mut self, _steps: u64) -> bool {
        true
    }

    fn refund(&mut self, _steps: u64) {}
}

/// `steps` charged to `meter`, refused when it says no.
fn pay(meter: &mut dyn Meter, steps: u64) -> Result<(), BrushError> {
    if meter.spend(steps) { Ok(()) } else { Err(BrushError::OverVertexBudget { vertices: steps, allowed: 0 }) }
}

/// `steps` reserved on `meter` ([`Meter::reserve`]), refused when it says no.
fn reserve(meter: &mut dyn Meter, steps: u64) -> Result<(), BrushError> {
    if meter.reserve(steps) { Ok(()) } else { Err(BrushError::OverVertexBudget { vertices: steps, allowed: 0 }) }
}

/// One `geom` operation of a treatment.
#[derive(Clone, Copy)]
enum Op<'a> {
    /// The region grown by `by` quanta, rounds within `tolerance` quanta.
    Grow { region: &'a MultiPolygon, by: f64, tolerance: f64 },
    /// `a op b`.
    Boolean { a: &'a MultiPolygon, b: &'a MultiPolygon, op: BoolOp },
    /// The region of the loops (`from_loops`).
    Loops(&'a [Vec<GridPoint>]),
}

/// `op`, `geom`'s estimate of the vertices it gives (counted before its engine runs, not proven)
/// reserved first and settled to the vertices it gave: the rest given back, any past the estimate
/// charged after it ran. A refused reservation stops before the engine runs; a refused operation
/// keeps its reservation paid.
///
/// Without a byte account the estimate is counted first (`grow_vertex_estimate`, `boolean_bound`,
/// `loops_bound`). With one, the operation is counted in it and counts the estimate itself, charged
/// before it allocates, and tells it before its engine runs (`geom`'s `*_counted_reserving`): the
/// same number, counted once (#673). The account is worked on as a copy while the operation runs
/// (the meter is reserved on meanwhile), and put back after, refused or not.
fn run_op(meter: &mut dyn Meter, op: Op<'_>, limits: &Limits, budget: &BooleanBudget) -> Result<MultiPolygon, BrushError> {
    let q = QUANTA_PER_MU as f64;
    let mut reserved = None;
    let out = match meter.account().map(|a| *a) {
        None => {
            let bound = match op {
                Op::Grow { region, by, tolerance } => grow_vertex_estimate(region, Mu(by / q), Mu(tolerance / q), budget)?,
                Op::Boolean { a, b, .. } => boolean_bound(a, b, budget)?.vertex_estimate(),
                Op::Loops(loops) => loops_bound(loops, budget)?.vertex_estimate(),
            };
            reserve(meter, bound)?;
            reserved = Some(bound);
            match op {
                Op::Grow { region, by, tolerance } => grow(region, Mu(by / q), Mu(tolerance / q), limits, budget),
                Op::Boolean { a, b, op } => boolean(a, b, op, limits, budget),
                Op::Loops(loops) => MultiPolygon::from_loops(loops, limits, budget),
            }
            .map_err(BrushError::from)
        }
        Some(mut account) => {
            let on = |bound: u64| -> Result<(), BrushError> {
                reserve(&mut *meter, bound)?;
                reserved = Some(bound);
                Ok(())
            };
            let out = match op {
                Op::Grow { region, by, tolerance } => grow_counted_reserving(region, Mu(by / q), Mu(tolerance / q), limits, budget, &mut account, on),
                Op::Boolean { a, b, op } => boolean_counted_reserving(a, b, op, limits, budget, &mut account, on),
                Op::Loops(loops) => MultiPolygon::from_loops_counted_reserving(loops, limits, budget, &mut account, on),
            };
            if let Some(held) = meter.account() {
                *held = account;
            }
            out
        }
    };
    let out = out?;
    let (made, bound) = (count(&out), reserved.unwrap_or(0));
    if meter.settle(bound, made) { Ok(out) } else { Err(BrushError::OverVertexBudget { vertices: made, allowed: 0 }) }
}

/// The region of `loops`, many and short-edged, made in strips on as many threads as the meter allows
/// ([`MultiPolygon::from_loops_beside`]), reserved and settled as [`run_op`] does.
fn region_beside(meter: &mut dyn Meter, loops: &mut [Vec<GridPoint>], limits: &Limits, budget: &BooleanBudget) -> Result<MultiPolygon, BrushError> {
    let workers = meter.at_once();
    let counted = meter.account().map(|a| *a);
    let mut account = counted.unwrap_or(Account::new(u64::MAX));
    let mut reserved = 0;
    let out = MultiPolygon::from_loops_beside(loops, limits, budget, &mut account, workers, |points| {
        reserve(&mut *meter, points)?;
        reserved = points;
        Ok::<(), BrushError>(())
    });
    if let (Some(_), Some(own)) = (counted, meter.account()) {
        *own = account;
    }
    let out = out?;
    let made = count(&out);
    if meter.settle(reserved, made) { Ok(out) } else { Err(BrushError::OverVertexBudget { vertices: made, allowed: 0 }) }
}

/// `op` on `meter` (a public operation of the treatments), the meter's byte account, if it keeps
/// one, back to what it held on entry once `op` has ended (#673): exactly that on every refusal
/// (the account's, the meter's, a cancellation), and that and what `kept` says the result holds
/// on success, charged after (refused past the cap, with the entry balance kept).
fn balanced<T>(meter: &mut dyn Meter, kept: impl FnOnce(&T) -> u64, op: impl FnOnce(&mut dyn Meter) -> Result<T, BrushError>) -> Result<T, BrushError> {
    let before = meter.account().map(|a| a.held());
    let out = op(&mut *meter);
    if let (Some(before), Some(account)) = (before, meter.account()) {
        let held = account.held();
        if held > before {
            account.release(held - before);
        } else if held < before {
            // Never past the cap: it held this much on entry.
            account.charge(before - held)?;
        }
        if let Ok(out) = &out {
            account.charge(kept(out))?;
        }
    }
    out
}

/// Charges `bytes` to the meter's byte account, if it keeps one, before what holds them is made:
/// refused past its cap (`geom`'s `TooMuchMemory`).
fn hold(meter: &mut dyn Meter, bytes: u64) -> Result<(), BrushError> {
    match meter.account() {
        Some(account) => Ok(account.charge(bytes)?),
        None => Ok(()),
    }
}

/// Gives `bytes` charged with [`hold`] back to the meter's byte account, once what held them is
/// gone.
fn let_go(meter: &mut dyn Meter, bytes: u64) {
    if let Some(account) = meter.account() {
        account.release(bytes);
    }
}

/// The heap bytes `region` holds, as its operation charged them (`u64::MAX` past it).
fn bytes_of(region: &MultiPolygon) -> u64 {
    region.heap_bytes().unwrap_or(u64::MAX)
}

/// The bytes of `points` points held in `loops` lists, each list up to twice as long as it holds
/// (a list of lists too): what a stage's loops hold, charged before they are made.
fn loop_bytes(points: u64, loops: u64) -> u64 {
    let point = size_of::<GridPoint>() as u64;
    let list = size_of::<Vec<GridPoint>>() as u64;
    points.saturating_mul(2 * point).saturating_add(loops.saturating_mul(2 * list))
}

/// What [`Level::plan`] keeps charged for a plan of `cells` drawing cells, until its caller lets
/// it go: the owners, the coarsenings chosen and the plan it gives.
fn plan_held(cells: usize) -> u64 {
    map_bytes(cells, size_of::<(Cell, Cell)>()).saturating_add(map_bytes(cells, size_of::<(Cell, u32)>()).saturating_mul(2))
}

/// The heap bytes `loops` hold, by their lists' capacities.
fn loops_held(loops: &Vec<Vec<GridPoint>>) -> u64 {
    let list = (loops.capacity() * size_of::<Vec<GridPoint>>()) as u64;
    loops.iter().map(|l| (l.capacity() * size_of::<GridPoint>()) as u64).fold(list, u64::saturating_add)
}

/// The bytes a cell map of `entries` entries of `entry` bytes holds, at most: its entries in a
/// tree's nodes at least half full, and the nodes' own room; and the root, the one node that may
/// hold a single entry and still has room for 11, its links and its children's.
fn map_bytes(entries: usize, entry: usize) -> u64 {
    if entries == 0 {
        return 0;
    }
    let entry = entry as u64;
    u64::try_from(entries).unwrap_or(u64::MAX).saturating_mul(3 * entry).saturating_add(11 * entry + 128)
}

/// What deriving a treatment may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreatmentBudget {
    /// Most vertices of the land.
    pub max_vertices: u32,
    /// Most output vertices per coast vertex and level drawn, in each grid cell (requirement 7's
    /// proposal: 4; a cell counts at least `cell_floor`).
    pub per_level: u32,
    /// The budget of every grow and union.
    pub boolean: BooleanBudget,
    /// Most points one stage may make (anchors, stations, index entries), counted before it runs.
    pub max_points: u64,
    /// Most edges the hatching's marks may be tested against.
    pub max_work: u64,
    /// The least land vertices a grid cell's budget is counted for.
    pub cell_floor: u64,
}

impl Default for TreatmentBudget {
    fn default() -> Self {
        Self {
            max_vertices: DEFAULT_MAX_LAND_VERTICES,
            per_level: 4,
            boolean: BooleanBudget::default(),
            max_points: DEFAULT_MAX_POINTS,
            max_work: DEFAULT_MAX_WORK,
            cell_floor: CELL_FLOOR_VERTICES,
        }
    }
}

/// One line of a treatment: its distance, the region whose rings are the line before the pen
/// (the smoothed coast grown by the distance), its ink as an area and the opacity it is drawn at.
#[derive(Clone, Debug, PartialEq)]
pub struct TreatedLine {
    /// From the coast, in quanta.
    pub distance: f64,
    pub spine: Arc<MultiPolygon>,
    pub ink: Arc<MultiPolygon>,
    pub opacity: f64,
}

/// One area of the shallows: the smoothed coast grown by `distance`, painted at `alpha` over the
/// areas farther out.
#[derive(Clone, Debug, PartialEq)]
pub struct TreatedBand {
    pub distance: f64,
    pub area: Arc<MultiPolygon>,
    pub alpha: f64,
}

/// A treatment derived from one land outline: what is drawn, in drawing order within each part.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Treated {
    /// The shallows' areas, outermost first (each painted over the one before).
    pub shallows: Vec<TreatedBand>,
    /// The hatch marks, as one line (`spine` is the band's inner edge).
    pub hatching: Option<TreatedLine>,
    /// The ripples drawn at this level of detail, nearest first.
    pub ripples: Vec<TreatedLine>,
    /// Ripples left out at this level of detail.
    pub thinned: u8,
    /// How many times the pen steps, tolerances or hatch stations were coarsened to stay in
    /// budget (0: none; the most of any part).
    pub coarsened: u32,
    /// The hatch marks drawn.
    pub marks: usize,
    /// Vertices of the land it was derived from, and of everything it draws.
    pub coast_vertices: u64,
    pub vertices: u64,
    /// The longest edge that does not run along an axis, on the larger of its axes, in quanta, of
    /// every region the treatment read or made: the smoothed copy, each grow, union, difference
    /// and region of the pen's loops (its loops too), and the land where the first shallow area
    /// is united with it (not the cut to a window). How far one `geom` operation can carry an
    /// edit's change along an edge ([`CoastTreatment::change_reach_over`]).
    pub long_edge: i64,
}

impl Treated {
    /// Every area drawn, in drawing order.
    pub fn areas(&self) -> impl Iterator<Item = &Arc<MultiPolygon>> {
        self.shallows.iter().map(|b| &b.area).chain(self.hatching.iter().map(|h| &h.ink)).chain(self.ripples.iter().map(|r| &r.ink))
    }
}

fn count(region: &MultiPolygon) -> u64 {
    region.rings().map(|r| r.points().len() as u64).sum()
}

type Cell = (i64, i64);

fn cell_of(p: [f64; 2]) -> Cell {
    smooth::cell(p[0], p[1])
}

/// Whether lattice index `j` is kept when every `2^shift`-th is.
fn kept(j: i64, shift: u32) -> bool {
    j.trailing_zeros() >= shift
}

/// What a treatment may draw and how much coarser it had to be. The budget is per grid cell of
/// the anchors' grid ([`smooth::ANCHOR_GRID`]) that holds land vertices: `per_level` times its
/// vertices past [`TreatmentBudget::cell_floor`], plus what each drawing cell it pays for
/// ([`Level::owner`]) draws, up to `per_level · cell_floor` each, for each level drawn. Every
/// decision to coarsen is taken per paying cell from what lies in and near it, so an edit far
/// away never changes it here.
struct Level<'a> {
    of: Common<'a>,
    coarsened: u32,
    meter: &'a mut dyn Meter,
    /// The longest edge not along an axis of every region an operation here read or made (see
    /// [`Treated::long_edge`]).
    long_edge: i64,
}

/// What a treatment's stages read and none changes: stages on threads of their own ([`beside`]) share it.
#[derive(Clone, Copy)]
struct Common<'a> {
    copy: &'a MultiPolygon,
    /// The land's vertices per cell, with a point where it crosses into a cell.
    land: &'a BTreeMap<Cell, u64>,
    per_level: u64,
    floor: u64,
    /// How many cells out a cell looks for the coast that pays for it.
    reach_cells: i64,
    max_points: u64,
    max_work: u64,
    limits: &'a Limits,
    budget: &'a BooleanBudget,
}

/// What one paying cell covers, at each coarsening level: the summed cost of the drawing cells it
/// pays for, and their shares (each its own cost, at most `per_level · floor`).
struct Paid<const K: usize> {
    cost: [u64; K],
    shares: [u64; K],
}

impl Level<'_> {
    /// The copy grown by `by`: its input paid for, and the estimate of the vertices it gives
    /// reserved, before it runs.
    fn grown(&mut self, by: f64, tolerance: f64) -> Result<MultiPolygon, BrushError> {
        let (copy, limits, budget) = (self.of.copy, self.of.limits, self.of.budget);
        pay(self.meter, count(copy))?;
        let out = run_op(self.meter, Op::Grow { region: copy, by, tolerance }, limits, budget)?;
        self.long_edge = self.long_edge.max(longest_slanted(copy)).max(longest_slanted(&out));
        Ok(out)
    }

    /// `a op b`, the estimate of the vertices it gives reserved before it runs.
    fn boolean(&mut self, a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> Result<MultiPolygon, BrushError> {
        let (limits, budget) = (self.of.limits, self.of.budget);
        let out = run_op(self.meter, Op::Boolean { a, b, op }, limits, budget)?;
        self.long_edge = self.long_edge.max(longest_slanted(a)).max(longest_slanted(b)).max(longest_slanted(&out));
        Ok(out)
    }

    /// Lets `region` go, a region this run made and charged and no longer holds.
    fn let_go(&mut self, region: MultiPolygon) {
        let_go(self.meter, bytes_of(&region));
    }

    /// The region of `loops`, what it may give reserved before it is made. Points a straight line goes on through may be taken
    /// out of `loops`.
    fn region_of(&mut self, loops: &mut [Vec<GridPoint>]) -> Result<MultiPolygon, BrushError> {
        let (limits, budget) = (self.of.limits, self.of.budget);
        let edges = loops.iter().flat_map(|l| l.iter().zip(l.iter().cycle().skip(1)).map(|(a, b)| (*a, *b)));
        self.long_edge = self.long_edge.max(slanted_length(edges));
        let out = region_beside(self.meter, loops, limits, budget)?;
        self.long_edge = self.long_edge.max(longest_slanted(&out));
        Ok(out)
    }

    /// What the coast in cell `c` adds to the shares of the cells it pays for ([`Paid`]):
    /// `per_level` times its points past the floor.
    fn allow(&self, c: &Cell) -> u64 {
        self.of.land.get(c).copied().unwrap_or(0).saturating_sub(self.of.floor).saturating_mul(self.of.per_level)
    }

    /// The cell whose coast pays for what is drawn in cell `c`: the nearest cell with land vertices
    /// (by rings of cells, the least first among equals) within the treatment's reach, else `c`.
    /// What is drawn derives from the coast within that reach, so this is local too.
    fn owner(&self, c: Cell) -> Cell {
        for r in 0..=self.of.reach_cells {
            let ring = (-r..=r).flat_map(|dx| (-r..=r).map(move |dy| (dx, dy))).filter(|&(dx, dy)| dx.abs() == r || dy.abs() == r);
            if let Some(found) = ring.map(|(dx, dy)| (c.0.saturating_add(dx), c.1.saturating_add(dy))).filter(|o| self.of.land.contains_key(o)).min() {
                return found;
            }
        }
        c
    }

    /// `costs` per drawing cell gathered per paying cell ([`Level::owner`]), with each drawing
    /// cell's share (its own cost, at most a floor's share: `per_level · floor`), and each drawing
    /// cell's paying cell. A drawing cell pays for itself up to a floor's share and no further;
    /// what the cells draw past their shares is paid by the coast's points past the floor
    /// ([`Level::allow`]). So the unused share of an empty sea cell is not lent to a dense coast
    /// beside it.
    fn by_owner<const K: usize>(&self, costs: &BTreeMap<Cell, [u64; K]>) -> (BTreeMap<Cell, Paid<K>>, BTreeMap<Cell, Cell>) {
        let share = self.of.floor.saturating_mul(self.of.per_level);
        let (mut paid, mut owners) = (BTreeMap::new(), BTreeMap::new());
        for (c, cost) in costs {
            if cost.iter().all(|&n| n == 0) {
                continue;
            }
            let o = self.owner(*c);
            owners.insert(*c, o);
            let entry = paid.entry(o).or_insert(Paid { cost: [0u64; K], shares: [0u64; K] });
            for (s, n) in entry.cost.iter_mut().zip(cost) {
                *s = s.saturating_add(*n);
            }
            for (s, n) in entry.shares.iter_mut().zip(cost) {
                *s = s.saturating_add((*n).min(share));
            }
        }
        (paid, owners)
    }

    /// Refused when `n` points would be made: more than the treatment may make at once, or more
    /// than the meter allows (paid for here, before they are made).
    fn may_make(&mut self, n: u64) -> Result<(), BrushError> {
        if n > self.of.max_points {
            return Err(BrushError::OverVertexBudget { vertices: n, allowed: self.of.max_points });
        }
        pay(self.meter, n)
    }

    /// For each drawing cell, the coarsening of its paying cell: the least whose cost (`costs[c][k]`,
    /// the points drawn in `c` at coarsening `k`, summed over the cells it pays for) fits that
    /// cell's allowance; refused where none does.
    /// Its maps (the paying cells' costs, the owners and the coarsenings chosen) are charged to the
    /// run's byte account before they are made, and stay charged with the plan it gives
    /// ([`plan_held`]): the caller lets them go with it.
    fn plan<const K: usize>(&mut self, costs: &BTreeMap<Cell, [u64; K]>) -> Result<BTreeMap<Cell, u32>, BrushError> {
        hold(self.meter, plan_held(costs.len()).saturating_add(map_bytes(costs.len(), size_of::<(Cell, Paid<K>)>())))?;
        let (paid, owners) = self.by_owner(costs);
        let chosen = self.choose(&paid, owners);
        let_go(self.meter, map_bytes(costs.len(), size_of::<(Cell, Paid<K>)>()));
        chosen
    }

    /// The coarsening of each drawing cell (see [`Level::plan`]) from what each paying cell pays
    /// for, `paid`, and each drawing cell's payer, `owners`.
    fn choose<const K: usize>(&mut self, paid: &BTreeMap<Cell, Paid<K>>, owners: BTreeMap<Cell, Cell>) -> Result<BTreeMap<Cell, u32>, BrushError> {
        let mut chosen = BTreeMap::new();
        for (c, p) in paid {
            let own = self.allow(c);
            let allowed = |k: usize| own.saturating_add(p.shares.get(k).copied().unwrap_or(0));
            let Some(k) = p.cost.iter().enumerate().position(|(k, &n)| n <= allowed(k)) else {
                return Err(BrushError::OverVertexBudget { vertices: p.cost.last().copied().unwrap_or(0), allowed: allowed(K.saturating_sub(1)) });
            };
            let k = u32::try_from(k).unwrap_or(u32::MAX);
            self.coarsened = self.coarsened.max(k);
            chosen.insert(*c, k);
        }
        Ok(owners.into_iter().filter_map(|(c, o)| chosen.get(&o).copied().filter(|&k| k > 0).map(|k| (c, k))).collect())
    }
}

/// The treatment `t` of `land` at the level of detail `lod` (see the [module](self) docs). Empty
/// land has none.
///
/// Refused: land over `budget.max_vertices`; a grow or union over the boolean budget or off the
/// map; a stage that would make more than `budget.max_points` points or test more than
/// `budget.max_work` edges (counted before it runs); a cell whose drawing does not fit its
/// allowance after [`MAX_COARSENING`] coarsenings (the hatching's [`MAX_HATCH_COARSENING`]).
pub fn treat(land: &MultiPolygon, t: &CoastTreatment, lod: Lod, limits: &Limits, budget: &TreatmentBudget) -> Result<Treated, BrushError> {
    treat_metered(land, t, lod, limits, budget, &mut Unmetered)
}

/// [`treat`], charging `meter` as it goes (see the [module](self) docs, "Metering"): also refused
/// where the meter says no, having paid for what it did until then.
pub fn treat_metered(
    land: &MultiPolygon,
    t: &CoastTreatment,
    lod: Lod,
    limits: &Limits,
    budget: &TreatmentBudget,
    meter: &mut dyn Meter,
) -> Result<Treated, BrushError> {
    // Without a window nothing is checked, so there is always a treatment or a refusal.
    match treat_with(land, t, lod, limits, budget, meter, None)? {
        Worked::Out(treated) => Ok(treated),
        // Nothing guards it.
        Worked::LongEdge(_) => Err(BrushError::OverVertexBudget { vertices: 0, allowed: 0 }),
    }
}

/// [`treat_metered`] of `land` within `window` (`src/treatment/window.rs` says how): the treatment the whole
/// coast gives, the same bits where it can be seen in the window (its areas cut to the window
/// grown by [`CoastTreatment::ink_reach`]), worked out from the coast near the window, so its
/// work and memory follow the window, not the coast. The land is cut, too, where what it draws
/// would leave the map, so a coast near the map's edge is drawn, cut to the map, instead of
/// refused. When the window grown by the margin holds the whole land away from the map's edge,
/// nothing is cut and the treatment is [`treat_metered`]'s.
///
/// The meter pays for reading the land (a step a vertex each time, before it reads: the rings'
/// bounds, first, the edges near the window, the rings each cut meets, twice), the cut land's points, the region made of
/// them and the cut of each area, besides what the treatment pays. Refused as [`treat_metered`]
/// is, for the land as cut.
pub fn treat_in(
    land: &MultiPolygon,
    window: GridRect,
    t: &CoastTreatment,
    lod: Lod,
    limits: &Limits,
    budget: &TreatmentBudget,
    meter: &mut dyn Meter,
) -> Result<Treated, BrushError> {
    window::treat_in(land, window, t, lod, limits, budget, meter)
}

/// What [`treat_in`] of the land `given` was worked out from ([`GivenTreatment::work_out`]) within
/// `window` gives, under `given`'s treatment, level of detail, limits and budget, taken from the
/// whole coast's treatment `given` holds instead of working it out: that itself where `treat_in`
/// would draw the whole coast uncut, else its areas cut to the window grown by
/// [`CoastTreatment::ink_reach`], which is what `treat_in` keeps (the same bits:
/// `src/treatment/window.rs` and `src/treatment/given.rs`). `None` for land within the
/// treatment's reach of the map's edge, which `treat_in` works out another way. Its `coarsened`
/// and `long_edge` are the whole coast's.
///
/// The meter pays for what of `given`'s index the window reads, a step a node, the points of the
/// areas it keeps near the window, a step each, and each region and cut made of them (their
/// estimates reserved first): what the window costs, not the coast; nothing of the land is read.
pub fn treated_in(given: &GivenTreatment, window: GridRect, meter: &mut dyn Meter) -> Result<Option<Treated>, BrushError> {
    given::given_in(given, window, meter)
}

/// The whole coast's treatment of `land`, the land after an edit, from `before`, the one kept
/// for the land before it ([`GivenTreatment::work_out`] or this), where `changed` holds every
/// land edge the edit changed (before or after; `src/treatment/again.rs` says how): its window,
/// `changed` grown by [`CoastTreatment::change_reach_over`] `before`'s long edge and an edge's
/// reach, is worked out with [`treat_in`] and its edges joined to `before`'s outside it.
/// [`Again::Joined`] draws as [`GivenTreatment::work_out`] of `land` draws, the same bits in
/// every area and spine, with the same parts, distances, opacities and `thinned`, `coarsened` 0;
/// its `long_edge` is the larger of `before`'s and the window's (at least the whole's, by the
/// change reach's argument), and its `marks` are `before`'s (a count, not drawn). Where that
/// cannot be promised, or the window covers more than `worth` of the land's box (pass [`WORTH`],
/// measured; the equality does not depend on it), [`Again::WorkItOut`] says why; never an
/// approximation. Nothing calls it yet (#513, first step).
///
/// The meter pays as [`treat_in`] does for the window, a step a vertex for the land's rings'
/// bounds and for every ring of an area's polygons the window's box meets, the region made of
/// them (its estimate reserved first), and a step a vertex of each area indexed again. Refused as
/// [`treat_in`] is, for the land as cut; cancelled where the meter says no.
pub fn treat_again(before: &GivenTreatment, land: &MultiPolygon, changed: GridRect, worth: f64, meter: &mut dyn Meter) -> Result<Again, BrushError> {
    again::treat_again(before, land, changed, worth, meter)
}

/// What [`treat_with`] checks and cuts for [`treat_in`]: a [`Treated::long_edge`] at most `edge`
/// (else it gives [`Worked::LongEdge`]); every area cut to `trim`.
struct Windowed {
    edge: i64,
    trim: GridRect,
}

/// What [`treat_with`] gives: the treatment, or the long edge its guard stopped at.
enum Worked {
    Out(Treated),
    LongEdge(i64),
}

impl Worked {
    fn bytes(&self) -> u64 {
        match self {
            Worked::Out(treated) => treated_bytes(treated),
            Worked::LongEdge(_) => 0,
        }
    }
}

/// The longest edge of `region` that does not run along an axis, on the larger of its axes.
fn longest_slanted(region: &MultiPolygon) -> i64 {
    slanted_length(region.rings().flat_map(Ring::edges))
}

/// The longest of `edges` that does not run along an axis, on the larger of its axes.
fn slanted_length(edges: impl Iterator<Item = (GridPoint, GridPoint)>) -> i64 {
    let longest = edges.filter(|(a, b)| a.x != b.x && a.y != b.y).map(|(a, b)| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))).max().unwrap_or(0);
    i64::try_from(longest).unwrap_or(i64::MAX)
}

/// The treatment, and with `windowed` its checks and cuts. In the
/// meter's byte account, once it has ended, only the treatment it gives stays charged: what it made
/// and let go (the copy, the cell maps, every stage's regions and loops) goes, refused or not.
fn treat_with(
    land: &MultiPolygon,
    t: &CoastTreatment,
    lod: Lod,
    limits: &Limits,
    budget: &TreatmentBudget,
    meter: &mut dyn Meter,
    windowed: Option<Windowed>,
) -> Result<Worked, BrushError> {
    balanced(meter, Worked::bytes, |meter| treat_counted(land, t, lod, limits, budget, meter, windowed))
}

/// The heap bytes of the regions `treated` holds (each line's spine and ink, each band's area).
fn treated_bytes(treated: &Treated) -> u64 {
    let lines = treated.hatching.iter().chain(&treated.ripples).flat_map(|l| [&l.spine, &l.ink]);
    treated.shallows.iter().map(|b| &b.area).chain(lines).map(|a| bytes_of(a)).fold(0, u64::saturating_add)
}

/// [`treat_with`], what it holds charged to the meter's byte account as it goes.
fn treat_counted(
    land: &MultiPolygon,
    t: &CoastTreatment,
    lod: Lod,
    limits: &Limits,
    budget: &TreatmentBudget,
    meter: &mut dyn Meter,
    windowed: Option<Windowed>,
) -> Result<Worked, BrushError> {
    let coast = count(land);
    if coast > u64::from(budget.max_vertices) {
        return Err(BrushError::TooManyVertices { cap: budget.max_vertices });
    }
    if land.is_empty() {
        return Ok(Worked::Out(Treated::default()));
    }
    let px = if lod.mu_per_px.is_finite() && lod.mu_per_px > 0.0 { lod.mu_per_px * QUANTA_PER_MU as f64 } else { 0.0 };
    // Zoomed out, the copy is smoothed by half a pixel at least, but never into the room each
    // line keeps from the coast.
    let room = t
        .ripples
        .map(|r| (r.first(), r.pen))
        .into_iter()
        .chain(t.hatching.map(|h| (h.near(), h.pen)))
        .map(|(d, pen)| d - pen.reach() - pen.width() - SNAP_SLACK as f64 - t.smoothing())
        .fold(f64::INFINITY, f64::min);
    let smoothing = t.smoothing().max((px / 2.0).min(room / 2.0));
    let added = smooth::crossings(land);
    if added > budget.max_points {
        return Err(BrushError::OverVertexBudget { vertices: added, allowed: budget.max_points });
    }
    let copy = smooth::smoothed_metered(land, smoothing, limits, &budget.boolean, budget.max_points, meter)?;
    // How far an edit reaches follows the longest slanted edge of what is read and made (the
    // module docs): the copy's checked first, so a window gives up before the work; the land's
    // own edges matter only where the first shallow area is united with it, which counts them.
    let long_edge = longest_slanted(&copy);
    if windowed.as_ref().is_some_and(|w| long_edge > w.edge) {
        return Ok(Worked::LongEdge(long_edge));
    }
    // The coast's cells: their map charged before it is made, as large as one entry a point of the
    // land cut at the grid, then settled to one entry a cell (small beside the copy).
    let most = map_bytes(usize::try_from(coast.saturating_add(added)).unwrap_or(usize::MAX), size_of::<(Cell, u64)>());
    hold(meter, most)?;
    let cells = smooth::coast_cells(land, meter)?;
    let_go(meter, most);
    hold(meter, map_bytes(cells.len(), size_of::<(Cell, u64)>()))?;
    let of = Common {
        copy: &copy,
        land: &cells,
        per_level: u64::from(budget.per_level),
        floor: budget.cell_floor,
        reach_cells: t.reach().div_euclid(smooth::ANCHOR_GRID).saturating_add(2),
        max_points: budget.max_points,
        max_work: budget.max_work,
        limits,
        budget: &budget.boolean,
    };
    let mut level = Level { of, coarsened: 0, meter, long_edge };
    let mut out = Treated { coast_vertices: coast, ..Treated::default() };
    if let Some(s) = &t.shallows {
        shallows(&mut level, land, s, smoothing, px, &mut out)?;
    }
    if let Some(h) = &t.hatching {
        hatching(&mut level, h, t.seed, px, &mut out)?;
    }
    if let Some(r) = &t.ripples {
        ripples(&mut level, r, t.seed, px, &mut out)?;
    }
    out.coarsened = level.coarsened;
    out.long_edge = level.long_edge;
    if let Some(w) = &windowed {
        // Joined into a longer edge at a later stage (offsets or marks that line up exactly).
        if out.long_edge > w.edge {
            return Ok(Worked::LongEdge(out.long_edge));
        }
        trim(&mut out, w.trim, level.of.limits, level.of.budget, level.meter)?;
    }
    out.vertices = out.areas().map(|a| count(a)).sum();
    Ok(Worked::Out(out))
}

/// Every area of `out` (the lines' spines too) cut to `r`, each cut's estimate reserved first;
/// all of them emptied where `r` has no area.
fn trim(out: &mut Treated, r: GridRect, limits: &Limits, budget: &BooleanBudget, meter: &mut dyn Meter) -> Result<(), BrushError> {
    let (lo, hi) = (r.min(), r.max());
    if lo.x >= hi.x || lo.y >= hi.y {
        let areas =
            out.shallows.iter_mut().map(|b| &mut b.area).chain(out.hatching.iter_mut().chain(out.ripples.iter_mut()).flat_map(|l| [&mut l.spine, &mut l.ink]));
        areas.for_each(|a| *a = Arc::new(MultiPolygon::empty()));
        return Ok(());
    }
    let ring = Ring::new([lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)], limits)?;
    let window = MultiPolygon::new([Polygon::new(ring, [])]);
    let areas =
        out.shallows.iter_mut().map(|b| &mut b.area).chain(out.hatching.iter_mut().chain(out.ripples.iter_mut()).flat_map(|l| [&mut l.spine, &mut l.ink]));
    for area in areas {
        if !area.is_empty() {
            let cut = run_op(meter, Op::Boolean { a: area, b: &window, op: BoolOp::Intersection }, limits, budget)?;
            let_go(meter, bytes_of(area));
            *area = Arc::new(cut);
        }
    }
    Ok(())
}

/// The shallows' band distances at a pixel of `px` quanta: bands thinner than a pixel merge with
/// the next one out.
fn band_distances(s: &Shallows, px: f64) -> Vec<f64> {
    let mut distances: Vec<f64> = Vec::new();
    for d in s.distances() {
        match distances.last_mut() {
            Some(last) if d - *last < px => *last = d,
            _ => distances.push(d),
        }
    }
    distances
}

fn shallows(level: &mut Level<'_>, land: &MultiPolygon, s: &Shallows, smoothing: f64, px: f64, out: &mut Treated) -> Result<(), BrushError> {
    let distances = band_distances(s, px);
    let tolerance = s.0.band_tolerance(px);
    let mut inner: Option<MultiPolygon> = None;
    let mut areas = Vec::new();
    for &d in &distances {
        let g = level.grown(d, tolerance)?;
        // Each area holds the one inside it, so the stack reads as its bands exactly. The first
        // holds the land itself when the smoothing and the grow's rounds could leave a sliver of
        // it uncovered (zoomed out; `CoastTreatment::new` refuses it at full detail).
        let g = match &inner {
            Some(i) => {
                let union = level.boolean(&g, i, BoolOp::Union)?;
                level.let_go(g);
                union
            }
            None if d <= smoothing + tolerance + SNAP_SLACK as f64 => {
                let union = level.boolean(&g, land, BoolOp::Union)?;
                level.let_go(g);
                union
            }
            None => g,
        };
        // The copy kept for the next band, in place of the last: charged as large as the area
        // before it is made, then as large as it is.
        hold(level.meter, bytes_of(&g))?;
        let copy = g.clone();
        let_go(level.meter, bytes_of(&g).saturating_sub(bytes_of(&copy)));
        if let Some(i) = inner.replace(copy) {
            level.let_go(i);
        }
        areas.push((d, g));
    }
    if let Some(i) = inner {
        level.let_go(i);
    }
    let of = areas.len();
    // Painted outermost first: band k (0 nearest) reads 1 − Π(1 − alpha) over the areas that
    // cover it, the outermost painted at its own target.
    let mut below = 0.0;
    for (k, (d, g)) in areas.into_iter().enumerate().rev() {
        let want = s.0.target(k, of);
        let alpha = if below >= 1.0 { 0.0 } else { (1.0 - (1.0 - want) / (1.0 - below)).clamp(0.0, 1.0) };
        below = want;
        out.shallows.push(TreatedBand { distance: d, area: Arc::new(g), alpha });
    }
    Ok(())
}

/// The steps a hatch mark is drawn in at full detail (a short mark tapers in a straight line; the
/// steps carry the pen's wander along it).
const HATCH_STEPS: u32 = 2;
/// Coarsenings of the hatching per cell (see [`hatch_at`]).
const HATCH_LEVELS: usize = MAX_HATCH_COARSENING as usize + 1;

/// At hatching coarsening `k`: the marks' steps (halved once from [`HATCH_STEPS`]) and how many
/// halvings of the stations (after the steps).
fn hatch_at(k: u32) -> (u32, u32) {
    (HATCH_STEPS >> k.min(1), k.saturating_sub(1))
}

fn hatching(level: &mut Level<'_>, h: &Hatching, seed: Seed, px: f64, out: &mut Treated) -> Result<(), BrushError> {
    let tolerance = (LINE_TOLERANCE_MU * QUANTA_PER_MU as f64).max(px / 4.0);
    let inner = level.grown(h.near(), tolerance)?;
    let outer = level.grown(h.far(), tolerance)?;
    let ink = Ink::new(seed, "hatching", 0, h.pen);
    // Zoomed out, every 2^lod-th station, so marks stay MIN_GAP_PX / 2 apart.
    let thin = if px > 0.0 { (MIN_GAP_PX * px / 2.0 / h.spacing()).ceil().clamp(1.0, 1.0e9) as u64 } else { 1 };
    let lod = thin.next_power_of_two().trailing_zeros();
    let stations = inner.rings().map(|r| pen::resample_count(r.points(), h.spacing())).fold(0, u64::saturating_add);
    level.may_make(stations)?;
    // The cell map, charged before it is made as large as one entry a station, then settled to
    // one entry a cell (small beside the stage's points), and the plan's maps before they are made.
    let most = map_bytes(usize::try_from(stations).unwrap_or(usize::MAX), size_of::<(Cell, [u64; HATCH_LEVELS])>());
    hold(level.meter, most)?;
    let mut costs: BTreeMap<Cell, [u64; HATCH_LEVELS]> = BTreeMap::new();
    for (j, p, _) in hatch::stations(&inner, h.spacing()) {
        if !kept(j, lod) {
            continue;
        }
        let cost = costs.entry(cell_of(p)).or_insert([0; HATCH_LEVELS]);
        for (k, c) in (0u32..).zip(cost.iter_mut()) {
            let (steps, shift) = hatch_at(k);
            if kept(j, lod + shift) {
                *c += 2 * (u64::from(steps) + 1);
            }
        }
    }
    let costs_held = map_bytes(costs.len(), size_of::<(Cell, [u64; HATCH_LEVELS])>());
    let_go(level.meter, most);
    hold(level.meter, costs_held)?;
    let ks = level.plan(&costs)?;
    let plan = |j: i64, p: [f64; 2]| {
        let (steps, shift) = hatch_at(ks.get(&cell_of(p)).copied().unwrap_or(0));
        kept(j, lod + shift).then_some(steps)
    };
    let band = hatch::Band {
        inner: &inner,
        outer: &outer,
        depth: h.far() - h.near(),
        spacing: h.spacing(),
        jitter: h.jitter(),
        plan: &plan,
        max_points: level.of.max_points,
        max_work: level.of.max_work,
    };
    let (mut loops, marks) = hatch::hatch(&band, &ink, h.pen.width(), level.meter)?;
    // No ink inside the inner edge, which holds the land.
    let region = level.region_of(&mut loops)?;
    let_go(level.meter, loops_held(&loops));
    drop(loops);
    let drawn = level.boolean(&region, &inner, BoolOp::Difference)?;
    level.let_go(region);
    level.let_go(outer);
    let_go(level.meter, costs_held.saturating_add(plan_held(costs.len())));
    out.marks = marks;
    out.hatching = Some(TreatedLine { distance: h.near(), spine: Arc::new(inner), ink: Arc::new(drawn), opacity: 1.0 });
    Ok(())
}

/// Coarsenings of a ripple per cell: the pen's step doubled up to [`MAX_COARSENING`] times.
const RIPPLE_LEVELS: usize = MAX_COARSENING as usize + 1;

/// What a ripple's pen holds for each station of its line while it draws (#673), charged before:
/// one ring's stations resampled (32 B, a list up to twice as long) and inked (40 B), and the
/// loops' two points a station (16 B each, their lists up to twice as long), of every ring so far.
const PEN_BYTES_PER_STATION: u64 = 256;

fn ripples(level: &mut Level<'_>, r: &Ripples, seed: Seed, px: f64, out: &mut Treated) -> Result<(), BrushError> {
    let distances = r.distances();
    let last = distances.len().saturating_sub(1).max(1) as f64;
    let mut kept_at = 0.0;
    let mut lines = Vec::new();
    for (i, d) in distances.into_iter().enumerate() {
        if px > 0.0 && d - kept_at < MIN_GAP_PX * px {
            out.thinned = out.thinned.saturating_add(1);
            continue;
        }
        kept_at = d;
        lines.push((i, d));
    }
    let of = level.of;
    let drawn = beside::side_by_side(level.meter, &lines, |&(i, d), meter| {
        let mut own = Level { of, coarsened: 0, meter, long_edge: 0 };
        let (spine, ink) = ripple(&mut own, r, &Ink::new(seed, "ripple", i as u32, r.pen), d, px)?;
        let line = TreatedLine { distance: d, spine: Arc::new(spine), ink: Arc::new(ink), opacity: 1.0 - r.fade() * i as f64 / last };
        Ok((line, own.coarsened, own.long_edge))
    })?;
    for (line, coarsened, long_edge) in drawn {
        out.ripples.push(line);
        level.coarsened = level.coarsened.max(coarsened);
        level.long_edge = level.long_edge.max(long_edge);
    }
    Ok(())
}

/// The line `d` from the copy of the coast, and what `ink` draws along it.
fn ripple(level: &mut Level<'_>, r: &Ripples, ink: &Ink, d: f64, px: f64) -> Result<(MultiPolygon, MultiPolygon), BrushError> {
    let tolerance = (LINE_TOLERANCE_MU * QUANTA_PER_MU as f64).max(px / 4.0);
    let spine = level.grown(d, tolerance)?;
    let step = r.pen.step().max(px / 2.0);
    let stations = spine.rings().map(|r| pen::resample_count(r.points(), step)).fold(0, u64::saturating_add);
    level.may_make(stations)?;
    // Two points a station (the line's two sides), the lattice's points every 2^k-th at
    // coarsening k. (The line's own vertices are drawn too, as the grow made them: bounded by
    // its budget, not by the cells'.) The cell map is charged before it is made as large as
    // one entry a station, and settled once made.
    let most = map_bytes(usize::try_from(stations).unwrap_or(usize::MAX), size_of::<(Cell, [u64; RIPPLE_LEVELS])>());
    hold(level.meter, most)?;
    let mut costs: BTreeMap<Cell, [u64; RIPPLE_LEVELS]> = BTreeMap::new();
    for ring in spine.rings() {
        for (a, b) in ring.edges() {
            if let Some(l) = pen::Lattice::new(a, b, step) {
                for (j, p) in l.points() {
                    for (k, c) in (0u32..).zip(costs.entry(cell_of(p)).or_insert([0; RIPPLE_LEVELS]).iter_mut()) {
                        if kept(j, k) {
                            *c += 2;
                        }
                    }
                }
            }
        }
    }
    // The cell map settled to one entry a cell (small beside the stage's points), the plan's
    // maps charged before they are made, and the pen's stations and loops before they are
    // drawn, settled to the loops once they are.
    let costs_held = map_bytes(costs.len(), size_of::<(Cell, [u64; RIPPLE_LEVELS])>());
    let_go(level.meter, most);
    hold(level.meter, costs_held)?;
    let ks = level.plan(&costs)?;
    let keep = |j: i64, p: [f64; 2]| kept(j, ks.get(&cell_of(p)).copied().unwrap_or(0));
    let drawing = stations.saturating_mul(PEN_BYTES_PER_STATION);
    hold(level.meter, drawing)?;
    let mut loops: Vec<Vec<GridPoint>> = Vec::new();
    for ring in spine.rings() {
        loops.extend(draw_ring(&resample(ring.points(), step, &keep), ink)?);
    }
    let_go(level.meter, drawing);
    hold(level.meter, loops_held(&loops))?;
    let drawn = level.region_of(&mut loops)?;
    let_go(level.meter, loops_held(&loops).saturating_add(costs_held).saturating_add(plan_held(costs.len())));
    drop(loops);
    Ok((spine, drawn))
}
