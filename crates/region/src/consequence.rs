//! Consequences (CONCEPT §2.8 "Consequences form on their own layer", B.3a; HP-02, the minimal
//! subset): geometry derived from a region's outline rather than drawn by its strokes, published
//! as one set per outline revision.
//!
//! **The water line** (P1 plan §2.2: 1.5 map units outside the coast, 0.15 wide) is the only
//! consequence so far. It is the land grown by a canonical disc of radius `d`, the line's
//! distance: every ring of the land is swept as a closed stroke of constant radius `d`, built
//! from the dry body's capsule hulls (`fantasymapcraft_brush::body`: B.6's canonical disc polygon at each vertex,
//! the integer convex hull of each pair, their non-zero union), and united with the land. Its
//! rings are the line. Uniting with the land is the "minus the land" of the plan: it takes away
//! the inner side of the swept band, which lies in the land, so what is left of the band's
//! boundary is only its water side. So:
//!
//! - every point of the line lies between `d − τ` and `d` from the land (the disc polygons lie
//!   inside their discs and within τ of them, [`WaterLine::tolerance`]), up to the grid's
//!   rounding and the booleans' snapping, and never inside it;
//! - a bay narrower than `2d` is closed over and its line disappears, without turning inside
//!   out; islands closer than `2d` share one ring; a lake wider than `2d` keeps a ring of its
//!   own, inside the lake;
//! - corners are round (the discs), and the line is a plain line: no wobble, dashes or
//!   brush look yet (HP-02's hand-drawn treatments are P2).
//!
//! The water line follows the **detailed** outline (the rough edge, [`crate::derive`]),
//! the coast as it is drawn.
//!
//! **One set per outline revision.** A [`ConsequenceSet`] is the water line of one object at one
//! revision of its outline: a publication unit (B.3a.1). [`ConsequenceSet::next`] gives the set
//! of the next revision and what of it changed ([`SetChange`]): nothing when the detailed outline
//! is the same or the line comes out the same (B.3a.2: no change without an outline change),
//! and otherwise the area within which the line can differ. That area is found from
//! [`crate::Detailed::changed_from`], never from `edge_influence` alone, because a
//! detailed outline that gave a ring back as stored changes far from the stroke that caused it:
//! the whole set then changes. A line point depends only on the land within `d` of it, so the
//! line changes only within `d` of the detailed edges that changed; the area is every detailed
//! edge (before and after) that meets the changed area, grown by [`WaterLine::reach`].
//!
//! **Bounds**, checked before the work: the land's vertices ([`WaterBudget::max_vertices`]), every
//! disc on the map and within its vertex budget, and the vertices the union is given (the
//! boolean budget, which also bounds the union's sweep).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush_model::coast::check_water_line;
pub use fantasymapcraft_brush_model::coast::{MAX_WATER_DISTANCE_MU, MAX_WATER_WIDTH_MU, SNAP_SLACK};
use fantasymapcraft_geom::{Account, BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, Ring, boolean};

use fantasymapcraft_brush::BrushError;
use fantasymapcraft_brush::body::{BodyBudget, DEFAULT_MAX_DISC_VERTICES, hull_loops};
use fantasymapcraft_brush::chain::ChainVertex;

use crate::treatment::{CoastTreatment, Meter, Treated, TreatmentBudget, Unmetered, treat_metered};
use crate::{Detailed, DetailedRing, Lod};

/// The most land vertices one water line is built from, by default.
pub const DEFAULT_MAX_LAND_VERTICES: u32 = 1 << 18;

/// A water line's shape: its distance from the land and its width, in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterLine {
    distance: f64,
    width: f64,
}

impl WaterLine {
    /// A line `distance` outside the land, `width` wide. Refused: either not a finite number above
    /// 0, a distance past [`MAX_WATER_DISTANCE_MU`], a width past [`MAX_WATER_WIDTH_MU`].
    pub fn new(distance: Mu, width: Mu) -> Result<Self, BrushError> {
        let (distance, width) = check_water_line(distance, width)?;
        Ok(Self { distance, width })
    }

    /// The distance from the land, in quanta.
    pub fn distance(&self) -> f64 {
        self.distance
    }

    /// The width, in quanta.
    pub fn width(&self) -> f64 {
        self.width
    }

    /// τ, the disc's flattening tolerance in quanta: a quarter of the line's width (at least one
    /// quantum), so the line's place varies by less than its own width.
    pub fn tolerance(&self) -> f64 {
        (self.width / 4.0).max(1.0)
    }

    /// How far the drawn line reaches from the land's outline, in whole quanta: the distance, half
    /// the width and [`SNAP_SLACK`].
    pub fn reach(&self) -> i64 {
        // Both are at most 64 map units: far inside i64.
        (self.distance + self.width / 2.0).ceil() as i64 + SNAP_SLACK
    }
}

/// What building one water line may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaterBudget {
    /// Most vertices of the land it is built from.
    pub max_vertices: u32,
    /// Most vertices of the disc polygon.
    pub max_disc_vertices: u32,
    /// The budget of the hulls' union and of the union with the land.
    pub boolean: BooleanBudget,
}

impl Default for WaterBudget {
    fn default() -> Self {
        Self { max_vertices: DEFAULT_MAX_LAND_VERTICES, max_disc_vertices: DEFAULT_MAX_DISC_VERTICES, boolean: BooleanBudget::default() }
    }
}

fn vertex(pos: GridPoint, radius: f64) -> ChainVertex {
    ChainVertex { pos, u: 0.0, t_ms: 0.0, pressure: 0.0, speed: 0.0, size: 1.0, load: 1.0, roughness: 0.0, radius }
}

/// The water line of `land`: the land grown by `line`'s distance, whose rings are the line (see
/// the [module](self) docs). Empty land has no line.
///
/// Refused: land over `budget.max_vertices`; a disc off the map or over its vertex budget; hulls
/// or a union over the boolean budget.
pub fn water_line(land: &MultiPolygon, line: &WaterLine, limits: &Limits, budget: &WaterBudget) -> Result<MultiPolygon, BrushError> {
    water_line_beside(land, line, limits, budget, 1)
}

/// [`water_line`] worked out on up to `workers` threads: the same line, or the same refusal.
pub fn water_line_beside(land: &MultiPolygon, line: &WaterLine, limits: &Limits, budget: &WaterBudget, workers: usize) -> Result<MultiPolygon, BrushError> {
    let count: usize = land.rings().map(|r| r.points().len()).sum();
    if u32::try_from(count).map_or(true, |n| n > budget.max_vertices) {
        return Err(BrushError::TooManyVertices { cap: budget.max_vertices });
    }
    if land.is_empty() {
        return Ok(MultiPolygon::empty());
    }
    let body_budget = BodyBudget {
        max_chain_vertices: budget.max_vertices.saturating_add(1),
        max_disc_vertices: budget.max_disc_vertices,
        max_vertices_per_mu: u32::MAX,
        boolean: budget.boolean,
    };
    let mut loops: Vec<Vec<GridPoint>> = Vec::new();
    let mut input = count;
    for ring in land.rings() {
        // The ring as a closed stroke: its first point again at the end.
        let chain: Vec<ChainVertex> = ring.points().iter().chain(ring.points().first()).map(|&p| vertex(p, line.distance)).collect();
        let (hulls, _) = hull_loops(&chain, line.tolerance(), limits, &body_budget)?;
        input = input.saturating_add(hulls.iter().map(Vec::len).sum());
        if input > budget.boolean.max_vertices {
            return Err(GeomError::TooManyVertices { cap: budget.boolean.max_vertices }.into());
        }
        loops.extend(hulls);
    }
    let swept = swept(loops, limits, &budget.boolean, workers)?;
    Ok(boolean(land, &swept, BoolOp::Union, limits, &budget.boolean)?)
}

/// The region of the hulls `loops`. Many small ones are quicker in strips where several are made at once, and all at once on
/// one thread; both within one operation's memory (`budget.max_bytes`). What one way refuses the other is asked for, so what is
/// refused, and as what, does not hang on `workers`.
fn swept(mut loops: Vec<Vec<GridPoint>>, limits: &Limits, budget: &BooleanBudget, workers: usize) -> Result<MultiPolygon, GeomError> {
    let in_strips = |loops: &mut [Vec<GridPoint>]| {
        MultiPolygon::from_loops_beside(loops, limits, budget, &mut Account::new(budget.max_bytes), workers, |_| Ok::<(), GeomError>(()))
    };
    if workers > 1 {
        in_strips(&mut loops).or_else(|_| MultiPolygon::from_loops(&loops, limits, budget))
    } else {
        MultiPolygon::from_loops(&loops, limits, budget).or_else(|e| in_strips(&mut loops).map_err(|_| e))
    }
}

/// What of a consequence set changed from the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetChange {
    /// Nothing: the set is the one before, under the new revision.
    None,
    /// Only inside this area, which includes the drawn line's width.
    Within(GridRect),
    /// Anywhere.
    Whole,
}

/// One object's consequences at one revision of its outline: published together (B.3a.1).
#[derive(Clone, Debug, PartialEq)]
pub struct ConsequenceSet {
    pub object: ObjectId,
    /// The revision of the outline it was derived from: the caller's count, newer is larger.
    pub revision: u64,
    pub style: WaterLine,
    /// The water line: each ring drawn as a line `style.width()` wide. Shared with the set before
    /// when it did not change.
    pub line: Arc<MultiPolygon>,
    /// The coast treatment (HP-02's ripples, shallows and hatching, `crate::treatment`), when the
    /// set's style has one. Each of its areas is shared with the set before when it did not
    /// change.
    pub coast: Option<Coast>,
}

/// A set's coast treatment: what was asked, at which level of detail, and what it gave.
#[derive(Clone, Debug, PartialEq)]
pub struct Coast {
    pub treatment: CoastTreatment,
    pub lod: Lod,
    pub treated: Treated,
}

/// What a consequence set holds: the water line and, if any, a coast treatment at a level of
/// detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetStyle {
    pub line: WaterLine,
    pub coast: Option<(CoastTreatment, Lod)>,
}

impl From<WaterLine> for SetStyle {
    fn from(line: WaterLine) -> Self {
        Self { line, coast: None }
    }
}

/// What building a consequence set may cost: its water line and its treatment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SetBudget {
    pub water: WaterBudget,
    pub treatment: TreatmentBudget,
}

impl ConsequenceSet {
    /// The set of `object` at `revision`, from its detailed outline.
    pub fn derive(object: ObjectId, revision: u64, detailed: &Detailed, style: WaterLine, limits: &Limits, budget: &WaterBudget) -> Result<Self, BrushError> {
        Self::derive_styled(object, revision, detailed, &style.into(), limits, &SetBudget { water: *budget, ..SetBudget::default() })
    }

    /// The set of `object` at `revision` in `style`, from its detailed outline: its water line and
    /// its coast treatment, if the style has one (`crate::treatment::treat`).
    pub fn derive_styled(
        object: ObjectId,
        revision: u64,
        detailed: &Detailed,
        style: &SetStyle,
        limits: &Limits,
        budget: &SetBudget,
    ) -> Result<Self, BrushError> {
        Self::derive_styled_metered(object, revision, detailed, style, limits, budget, &mut Unmetered)
    }

    /// [`ConsequenceSet::derive_styled`], its treatment charging `meter` as it goes
    /// (`crate::treatment::treat_metered`): also refused where the meter says no.
    pub fn derive_styled_metered(
        object: ObjectId,
        revision: u64,
        detailed: &Detailed,
        style: &SetStyle,
        limits: &Limits,
        budget: &SetBudget,
        meter: &mut dyn Meter,
    ) -> Result<Self, BrushError> {
        match Self::derive_or_line(object, revision, detailed, style, limits, budget, meter)? {
            (set, None) => Ok(set),
            (_, Some(refused)) => Err(refused),
        }
    }

    /// [`ConsequenceSet::derive_styled_metered`], but a coast treatment that is refused (by its
    /// budget, its checks or `meter`) leaves the set without one instead of refusing the set: the
    /// set, its water line in any case (worked out on [`Meter::at_once`] threads), and the treatment's refusal if it was refused. A host
    /// keeps the water line it paid for and says why the treatment is not drawn.
    pub fn derive_or_line(
        object: ObjectId,
        revision: u64,
        detailed: &Detailed,
        style: &SetStyle,
        limits: &Limits,
        budget: &SetBudget,
        meter: &mut dyn Meter,
    ) -> Result<(Self, Option<BrushError>), BrushError> {
        let land = detailed.region_in(None);
        let line = water_line_beside(&land, &style.line, limits, &budget.water, meter.at_once())?;
        let (coast, refused) = match style.coast {
            Some((treatment, lod)) => match treat_metered(&land, &treatment, lod, limits, &budget.treatment, meter) {
                Ok(treated) => (Some(Coast { treatment, lod, treated }), None),
                Err(e) => (None, Some(e)),
            },
            None => (None, None),
        };
        Ok((Self { object, revision, style: style.line, line: Arc::new(line), coast }, refused))
    }

    /// The style the set was derived in.
    pub fn set_style(&self) -> SetStyle {
        SetStyle { line: self.style, coast: self.coast.as_ref().map(|c| (c.treatment, c.lod)) }
    }

    /// Where the drawn line and the treatment lie: their areas' bounds, the line's grown by half
    /// its width; `None` without either.
    pub fn bounds(&self) -> Option<GridRect> {
        let half = (self.style.width / 2.0).ceil() as i64;
        let line = self.line.bounds().map(|b| grow(b, half));
        let coast = self.coast.iter().flat_map(|c| c.treated.areas()).filter_map(|a| a.bounds());
        line.into_iter().chain(coast).reduce(|a, b| a.union(b))
    }

    /// The set of the next revision of the outline (see [`Revision`]), and what of it changed
    /// (see the [module](self) docs). A different `style` is a new set: [`SetChange::Whole`].
    pub fn next(&self, step: &Revision<'_>, style: WaterLine, limits: &Limits, budget: &WaterBudget) -> Result<(Self, SetChange), BrushError> {
        let (next, changes) = self.next_in(step, std::slice::from_ref(&step.dirty), style, limits, budget)?;
        let change = match changes {
            SetChanges::None => SetChange::None,
            SetChanges::Within(areas) => areas.first().copied().map_or(SetChange::Whole, SetChange::Within),
            SetChanges::Whole => SetChange::Whole,
        };
        Ok((next, change))
    }

    /// [`ConsequenceSet::next`] after a change in several areas, kept apart (P1b-O5b: a deep
    /// edit's `crate::Edited::changed`, or [`crate::changed_areas`]); `step.dirty` is not read.
    /// What changed is reported per area ([`Detailed::changed_in`]), so a host redraws around each
    /// rather than the box around them all.
    pub fn next_in(
        &self,
        step: &Revision<'_>,
        dirty: &[GridRect],
        style: WaterLine,
        limits: &Limits,
        budget: &WaterBudget,
    ) -> Result<(Self, SetChanges), BrushError> {
        self.next_styled(step, dirty, &style.into(), limits, &SetBudget { water: *budget, ..SetBudget::default() })
    }

    /// [`ConsequenceSet::next_in`] in `style`, with a coast treatment if it has one. The
    /// treatment is derived afresh, and what of it changed is found from the two treatments
    /// themselves: every edge of an area that is not in the area before, or was and is gone (an
    /// edge along an axis only where it covers its line otherwise), grouped by the area where the
    /// detailed outline changed ([`Detailed::changed_in`] over `dirty`, with the edges meeting it)
    /// it lies in, grown by the treatment's [`CoastTreatment::change_reach_over`] the two
    /// treatments' [`Treated::long_edge`] (so a plan an edit tipped is reported with the edit),
    /// and any left over in one more area; parts that did not change are shared with the set
    /// before.
    pub fn next_styled(
        &self,
        step: &Revision<'_>,
        dirty: &[GridRect],
        style: &SetStyle,
        limits: &Limits,
        budget: &SetBudget,
    ) -> Result<(Self, SetChanges), BrushError> {
        self.next_styled_metered(step, dirty, style, limits, budget, &mut Unmetered)
    }

    /// [`ConsequenceSet::next_styled`], its treatment charging `meter` as it goes
    /// (`crate::treatment::treat_metered`): also refused where the meter says no.
    pub fn next_styled_metered(
        &self,
        step: &Revision<'_>,
        dirty: &[GridRect],
        style: &SetStyle,
        limits: &Limits,
        budget: &SetBudget,
        meter: &mut dyn Meter,
    ) -> Result<(Self, SetChanges), BrushError> {
        if let Some(same) = self.unchanged(step, style) {
            return Ok((same, SetChanges::None));
        }
        let next = Self::derive_styled_metered(self.object, step.revision, step.detailed, style, limits, budget, meter)?;
        self.changes_to(step, dirty, next)
    }

    /// [`ConsequenceSet::next_styled_metered`], but a coast treatment that is refused leaves the
    /// set without one instead of refusing the set (as [`ConsequenceSet::derive_or_line`]): the
    /// set, what of it changed, and the treatment's refusal if it was refused. A set that so
    /// loses its treatment, or gains one after a refused one, is in another style than the set
    /// before and changed [`SetChanges::Whole`]; one refused its treatment after one that was
    /// refused too changed where its water line did.
    pub fn next_or_line(
        &self,
        step: &Revision<'_>,
        dirty: &[GridRect],
        style: &SetStyle,
        limits: &Limits,
        budget: &SetBudget,
        meter: &mut dyn Meter,
    ) -> Result<(Self, SetChanges, Option<BrushError>), BrushError> {
        if let Some(same) = self.unchanged(step, style) {
            return Ok((same, SetChanges::None, None));
        }
        let (next, refused) = Self::derive_or_line(self.object, step.revision, step.detailed, style, limits, budget, meter)?;
        let (next, changes) = self.changes_to(step, dirty, next)?;
        Ok((next, changes, refused))
    }

    /// This set under `step`'s revision when nothing it is derived from changed: the same
    /// detailed outline, in the same style.
    fn unchanged(&self, step: &Revision<'_>, style: &SetStyle) -> Option<Self> {
        let Revision { revision, previous, detailed, .. } = *step;
        let same_outline = previous.rings().len() == detailed.rings().len() && previous.rings().zip(detailed.rings()).all(|(a, b)| a.same_points(b));
        (same_outline && *style == self.set_style()).then(|| Self { revision, ..self.clone() })
    }

    /// `next`, derived afresh for `step`, and what of it changed from this set (see
    /// [`ConsequenceSet::next_styled`]), its parts that did not change shared with this set's.
    fn changes_to(&self, step: &Revision<'_>, dirty: &[GridRect], mut next: Self) -> Result<(Self, SetChanges), BrushError> {
        let Revision { revision, previous, detailed, .. } = *step;
        let style = next.set_style();
        if style != self.set_style() {
            return Ok((next, SetChanges::Whole));
        }
        let mut areas = Vec::new();
        let line_changed = next.line != self.line;
        if !line_changed {
            next.line = Arc::clone(&self.line);
        }
        // Where the detailed outline changed: each area with the edges that meet it.
        let changed = if line_changed || next.coast.is_some() {
            match detailed.changed_in(previous, dirty)? {
                None => return Ok((next, SetChanges::Whole)),
                Some(changed) => changed.into_iter().map(|area| edges_meeting(area, [previous, detailed])).collect(),
            }
        } else {
            Vec::new()
        };
        if line_changed {
            areas.extend(changed.iter().map(|area| grow(*area, style.line.reach())));
        }
        if let (Some(before), Some(now)) = (&self.coast, &mut next.coast) {
            let reach = before.treatment.change_reach_over(before.treated.long_edge.max(now.treated.long_edge));
            let grown: Vec<GridRect> = changed.iter().map(|area| grow(*area, reach)).collect();
            areas.extend(coast_changes(&before.treated, &mut now.treated, &grown));
        }
        if areas.is_empty() {
            return Ok((Self { revision, ..self.clone() }, SetChanges::None));
        }
        Ok((next, SetChanges::Within(areas)))
    }
}

/// Every area of a treatment, paired with its place in the other treatment (by part and number).
fn parts(t: &mut Treated) -> Vec<&mut Arc<MultiPolygon>> {
    t.shallows.iter_mut().map(|b| &mut b.area).chain(t.hatching.iter_mut().map(|h| &mut h.ink)).chain(t.ripples.iter_mut().map(|r| &mut r.ink)).collect()
}

/// Where `now` differs from `before` (see [`ConsequenceSet::next_styled`]): the bounds of the
/// edges either has and the other does not, one rectangle per area of `near` that holds some, and
/// one for the rest. Areas of `now` equal to `before`'s are made to share its allocation.
fn coast_changes(before: &Treated, now: &mut Treated, near: &[GridRect]) -> Vec<GridRect> {
    let mut before = before.clone();
    let (old, new) = (parts(&mut before), parts(now));
    let mut edges: Vec<(GridPoint, GridPoint)> = Vec::new();
    if old.len() != new.len() {
        // Another number of parts (a band or a ripple more or fewer): every edge of both.
        for a in old.iter().chain(new.iter()) {
            edges.extend(a.rings().flat_map(|r| r.edges()));
        }
    } else {
        for (o, n) in old.into_iter().zip(new) {
            if **o == **n {
                *n = Arc::clone(o);
                continue;
            }
            // Rings in one and not the other, then their edges in one and not the other.
            let was: BTreeSet<&Ring> = o.rings().collect();
            let is: BTreeSet<&Ring> = n.rings().collect();
            let gone: BTreeSet<(GridPoint, GridPoint)> = was.difference(&is).flat_map(|r| r.edges()).collect();
            let came: BTreeSet<(GridPoint, GridPoint)> = is.difference(&was).flat_map(|r| r.edges()).collect();
            edges.extend(changed_edges(&gone, &came));
        }
    }
    let mut per_area: Vec<Option<GridRect>> = vec![None; near.len() + 1];
    for (a, b) in edges {
        let e = GridRect::new(a, b);
        let slot = near.iter().position(|n| n.contains(a) && n.contains(b)).unwrap_or(near.len());
        if let Some(r) = per_area.get_mut(slot) {
            *r = Some(r.map_or(e, |r| r.union(e)));
        }
    }
    per_area.into_iter().flatten().map(|r| grow(r, SNAP_SLACK)).collect()
}

/// The edges in one of `gone` and `came` and not the other; along an axis, only the stretches of
/// each line (in each direction) that one covers and the other not, so an edge cut short or
/// lengthened on its own line changed only where its end moved.
fn changed_edges(gone: &BTreeSet<(GridPoint, GridPoint)>, came: &BTreeSet<(GridPoint, GridPoint)>) -> Vec<(GridPoint, GridPoint)> {
    let along = |(a, b): &(GridPoint, GridPoint)| a.x == b.x || a.y == b.y;
    let mut out: Vec<(GridPoint, GridPoint)> = gone.symmetric_difference(came).filter(|e| !along(e)).copied().collect();
    // Per line (vertical, where, which way): the stretches gone and those come.
    type Stretches = (Vec<(i64, i64)>, Vec<(i64, i64)>);
    let mut lines: BTreeMap<(bool, i64, bool), Stretches> = BTreeMap::new();
    for (k, set) in [gone, came].into_iter().enumerate() {
        for &(a, b) in set.iter().filter(|e| along(e)) {
            let vertical = a.x == b.x;
            let (at, u, v) = if vertical { (a.x, a.y, b.y) } else { (a.y, a.x, b.x) };
            let entry = lines.entry((vertical, at, v > u)).or_default();
            let side = if k == 0 { &mut entry.0 } else { &mut entry.1 };
            side.push((u.min(v), u.max(v)));
        }
    }
    for ((vertical, at, _), (was, is)) in lines {
        for (lo, hi) in differ(&was, &is) {
            out.push(if vertical { (GridPoint::new(at, lo), GridPoint::new(at, hi)) } else { (GridPoint::new(lo, at), GridPoint::new(hi, at)) });
        }
    }
    out
}

/// The stretches of a line covered by `a` or by `b` but not by both (each a list of stretches).
fn differ(a: &[(i64, i64)], b: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut ends: Vec<(i64, i32, i32)> =
        a.iter().flat_map(|&(lo, hi)| [(lo, 1, 0), (hi, -1, 0)]).chain(b.iter().flat_map(|&(lo, hi)| [(lo, 0, 1), (hi, 0, -1)])).collect();
    ends.sort_unstable();
    let (mut in_a, mut in_b, mut from) = (0, 0, None);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&(at, _, _)) = ends.get(i) {
        while let Some(&(_, da, db)) = ends.get(i).filter(|e| e.0 == at) {
            (in_a, in_b, i) = (in_a + da, in_b + db, i + 1);
        }
        match ((in_a > 0) != (in_b > 0), from) {
            (true, None) => from = Some(at),
            (false, Some(start)) => {
                out.push((start, at));
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// [`SetChange`] for a change in several areas ([`ConsequenceSet::next_in`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetChanges {
    None,
    /// Only inside these areas, each including the drawn line's width.
    Within(Vec<GridRect>),
    Whole,
}

/// A new revision of an object's outline, as [`ConsequenceSet::next`] reads it.
#[derive(Clone, Copy, Debug)]
pub struct Revision<'a> {
    /// The new revision: the caller's count, larger than the set's.
    pub revision: u64,
    /// The detailed outline the set was derived from.
    pub previous: &'a Detailed,
    /// The detailed outline of the new revision.
    pub detailed: &'a Detailed,
    /// Where the stored outline's edges changed since ([`crate::Applied::changed`], or
    /// the union of several).
    pub dirty: GridRect,
}

/// `area` with the bounds of every edge of `outlines` that meets it.
fn edges_meeting(area: GridRect, outlines: [&Detailed; 2]) -> GridRect {
    let mut out = area;
    for d in outlines {
        for (a, b) in d.rings().flat_map(DetailedRing::edges) {
            let edge = GridRect::new(a, b);
            if edge.intersects(&area) {
                out = out.union(edge);
            }
        }
    }
    out
}

fn grow(rect: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (rect.min(), rect.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}
