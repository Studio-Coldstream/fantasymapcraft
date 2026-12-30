//! Rivers and routes (R5 LI3; HP-06; D56, D100): each stored [`Line`] drawn from the geometry
//! `lines` gives it, placed, clipped, painted and ordered here, never reshaped.
//!
//! **One conversion.** `doc` keeps a line as `lines` takes it but cannot depend on it; this module
//! is the one place a stored line becomes `lines`' inputs ([`river_preset`], [`route_style`],
//! [`mouth`]) with the one budget lines are built with ([`budget`]). `tools` stores only lines
//! `lines` builds within that budget, through these same functions.
//!
//! **Rivers.** Built by the recipe version the river stores (version 1 bit for bit, version 2
//! irregular): its outline is filled in the layer's fill (the water's colour) and stroked
//! as wide as its own banks are (`doc::RiverPreset::bank_mu`; 0: none), else [`BANK_MU`], or as wide as the look draws its lakes' shores ([`river_bank_mu`]), in the
//! layer's ink (its banks; a town's river has the edge of the town's other water, below it, `build/surfaces.rs`), in one group clipped to the land as drawn
//! (`build/land.rs`): a river shows over land and stops at the coast and at visible lakes, so the
//! edge that closes its outline across a mouth at the sea or a lake is not drawn. On a map without
//! land a river is drawn whole. A river whose outline's bounds meet the bounds of no land polygon
//! shows nothing and is reported ([`Notice::RiversAtSea`]) by a build whose region holds it; the
//! check is by bounds only, so a river over the sea inside the bounds of land (a bay) is drawn
//! clipped to nothing and not reported.
//!
//! **Rivers that join** (`doc::LineEnd::Joins` a river): the two are one water. On a World map each one's banks are drawn only
//! outside the other's outline ([`outside`]), so no bank crosses the confluence, and one that joins a river of another colour has that
//! river's water over its own inside it, whichever is drawn first. One wider than the river it ends in narrows into it over its last
//! stretch, with a round end (`lines::confluence`), and has no bank of its own past the other's middle: [`river_of`] is a river so
//! drawn, for whoever needs its water. The end itself lies where it is stored: the commands let it in
//! to the middle of what it joins (`tools`' `joins`). A town's banks lie below all its water, so they open by themselves.
//!
//! **Mouths break the coast's ink** (E4.1, D189). The coast's ink is the water line drawn round each
//! region and its coast treatment's ripples and hatching (`build/regions.rs`; the shallows are
//! not cut). A river whose mouth meets the sea or a lake finds the coasts it
//! crosses there and masks each one's line with its outline and a cap across its whole mouth
//! (`build/mouths.rs`: up the river from the mouth; only when a rough edge bulges past the mouth,
//! seaward of it to that edge's own coast; every overlapping region's coast; never an island's
//! across a strait; at any angle down to `MIN_MOUTH_SINE`). A mouth short of its water (inland,
//! short of a lake, or at sea short of a coast) cuts nothing and is reported. A river whose source
//! is at water cuts that water's coasts where it leaves them, across its width there, and one that
//! cannot is reported as a source ([`Notice::SourcesUnbroken`], #301). Each region's water line, and its ripples and hatching, are drawn in groups clipped to everything but its
//! masks ([`coast_cut`]): a derived cut on the coast's drawing, the stored land unchanged. The mouths are found once per build, only when a water line
//! or a treatment's lines are drawn and a river has a mouth at water near the view, so a list without one is the same as
//! before. A mouth that reaches no coast near it, a cap that would leave the map, and a cut that is
//! refused are reported ([`Notice::MouthsUnbroken`]).
//!
//! **Routes.** Casing, fill and dashes as `lines` lays them out, by arc length per segment, so an
//! straight-route edit leaves the dashes outside it unchanged in the list too; smooth routes
//! also reshape the neighbouring spans sharing an edited tangent. A route's casing is a group of its
//! own placed, with every other casing of the layer, where the layer's first route is drawn: every
//! casing below every route's fill (HP-06 §3.7), so roads that meet read as one surface (a road drawn after a placed symbol of the same layer
//! has its casing under the symbol and its fill over it: layer order is the V lane's and LO1's). Fill and
//! dashes (in the layer's fill and ink) are the route's main group. Routes are not clipped: a sea
//! route crosses the sea, and a road crosses a river on a bridge or a ford (`build/crossings.rs`). At a road
//! junction (R5 LI5b, `build/junctions.rs`) a road's dashes are cut by the other roads' fills
//! there once the layer is composed, and roads joined across composed groups get a patch; a road
//! at a junction is built once, when the joins are worked out, and drawn here from that.
//!
//! **Bounds.** Every line is built with [`budget`]: `lines` checks its steps, samples and dashes
//! before it works and its booleans against their budget. Steps are charged before a line is
//! built and its vertices before it is drawn. The masks' cut is one boolean under
//! [`land::budget`], counted before it runs. A line `lines` refuses is not drawn and is reported
//! ([`Notice::Undrawable`]); a cut that is refused leaves the coast unbroken, reported
//! ([`Notice::MouthsUnbroken`]); never a panic.
//!
//! **Culling.** A river is kept when its outline, grown by half its bank, meets the region; a route
//! when any of its bands or dashes does (they carry their width).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Explain, Mu, ObjectId, QUANTA_PER_MU, Quanta, Seed};
use fantasymapcraft_doc::{CoreKind, Line, LineShape, LineSide, Payload, PayloadKind};
use fantasymapcraft_geom::{BoolOp, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean};
use fantasymapcraft_lines::{LinesBudget, LinesError, Mouth};

use super::land;
use super::plumbing::{Cx, Layer, Notes, ask_room, grown, ring_bounds, steps, vertices};
use super::{MAX_NAMED, NamedLabel, Notice, Role, Trouble};
use crate::list::{ClipRef, Defs, Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// How wide a river's banks are drawn, in map units, in a look that gives its water no line of its own.
pub const BANK_MU: f64 = 0.15;

/// How wide `look` draws a World map's river banks, in map units: as wide as the shore line it gives its lakes (the
/// `water_line` of its `world.water` style), so all its inland water is drawn with one pen; [`BANK_MU`] when it gives none.
pub fn river_bank_mu(look: &fantasymapcraft_pack::Look) -> f64 {
    let water = fantasymapcraft_pack::StyleKey::new(CoreKind::WorldWater.id()).ok().and_then(|key| look.styles.get(&key));
    water.and_then(|s| s.water_line).map_or(BANK_MU, |w| w.width)
}

const Q: f64 = QUANTA_PER_MU as f64;

/// The budget every stored line is built with: `lines`' defaults, with as many steps as a stored
/// line may have.
pub fn budget() -> LinesBudget {
    LinesBudget { max_steps: fantasymapcraft_lines::MAX_STEPS, ..LinesBudget::default() }
}

/// A stored river preset, with its river's seed and recipe version, as `lines` takes it.
pub fn river_preset(p: &fantasymapcraft_doc::RiverPreset, seed: Seed, recipe: u32) -> fantasymapcraft_lines::RiverPreset {
    fantasymapcraft_lines::RiverPreset {
        amplitude: Mu(p.amplitude_mu),
        wavelength: Mu(p.wavelength_mu),
        mouth_width: Mu(p.mouth_width_mu),
        taper: p.taper,
        jaggedness: p.jaggedness,
        seed,
        irregularity: p.irregularity,
        recipe,
    }
}

/// A stored route style as `lines` takes it.
pub fn route_style(s: &fantasymapcraft_doc::RouteStyle) -> fantasymapcraft_lines::RouteStyle {
    fantasymapcraft_lines::RouteStyle {
        casing: Mu(s.casing_mu),
        fill: Mu(s.fill_mu),
        dash: s.dash.map(|d| fantasymapcraft_lines::DashPattern { width: Mu(d.width_mu), on: Mu(d.on_mu), off: Mu(d.off_mu) }),
    }
}

/// How far past its steps a river with `preset` draws, at most, in map units (ruling 8), by
/// `lines`' own recipe: its centreline within the meander amplitude of the steps' corner-cut base
/// (which lies within the steps' bounds); each bank within the half width (half the mouth's at
/// most, `MIN_HALF` quanta at least) moved out by its roughness, up to `JAG` × jaggedness of it,
/// and in recipe 2 by the inlet's, up to `INLET` × irregularity (0 in recipe 1); the outline is
/// hulls of bank points, so no further; then a map unit for its joints' squares (a few `MIN_HALF`)
/// and rounding, and the bank's stroke, `stroke` wide in the look.
pub fn river_reach(preset: &fantasymapcraft_doc::RiverPreset, stroke: f64) -> f64 {
    use fantasymapcraft_lines::river::{INLET, JAG, MIN_HALF};
    let half = (preset.mouth_width_mu / 2.0).max(MIN_HALF / Q);
    let bank = half * (1.0 + JAG * preset.jaggedness + INLET * preset.irregularity);
    preset.amplitude_mu + bank + 1.0 + preset.bank_mu.unwrap_or(stroke).max(super::surfaces::EDGE_MU)
}

/// Whether a build with a room to keep to leaves the river `line` unmade: it lies more than [`land::MARGIN`] past the region.
/// Any other build makes it, and says of one far away too what is wrong with it.
pub(super) fn far_river(cx: &Cx<'_, '_>, notes: &Notes<'_>, work: &Work<'_>, line: &Line) -> bool {
    far_river_by(cx, notes, work, line, 0)
}

/// [`far_river`], the region grown by `more` quanta first: how far what is drawn for the river may lie from it.
pub(super) fn far_river_by(cx: &Cx<'_, '_>, notes: &Notes<'_>, work: &Work<'_>, line: &Line, more: i64) -> bool {
    let LineShape::River { preset, .. } = &line.shape else { return false };
    // One without an amplitude curves out from its steps, too.
    let reach = || ((river_reach(preset, river_bank_mu(notes.colours.look)) * Q).ceil() as i64).saturating_add(route_curve_reach(line));
    work.in_a_room()
        && !GridRect::bounding(line.steps.iter().copied())
            .is_some_and(|b| grown(b, reach().saturating_add(land::MARGIN).saturating_add(more)).intersects(&cx.region))
}

/// Asks for the room `line` takes while it is laid out ([`ask_room`]).
pub(super) fn ask_line(work: &mut Work<'_>, line: &Line) -> Result<(), DeriveError> {
    ask_room(work, || match &line.shape {
        LineShape::River { .. } => 320.0 * river_points(line),
        LineShape::Route { .. } => 512.0 * 1024.0 + 128.0 * long(line),
    })
}

/// About how many points the river `line` is laid out on at most; 0 for a route.
pub fn river_points(line: &Line) -> f64 {
    let LineShape::River { preset, .. } = &line.shape else { return 0.0 };
    fantasymapcraft_lines::river::most_points(long(line), preset.wavelength_mu)
}

/// How long the steps of `line` are together, in map units.
fn long(line: &Line) -> f64 {
    let leg = |a: GridPoint, b: GridPoint| {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        (dx * dx + dy * dy).sqrt() / Q
    };
    line.steps.windows(2).map(|w| if let [a, b] = w { leg(*a, *b) } else { 0.0 }).sum()
}

/// Whether the stored route uses the interpolating curve; absent is the legacy polyline.
pub fn route_smooth(line: &Line) -> bool {
    matches!(line.shape, LineShape::Route { curve: Some(fantasymapcraft_doc::RouteCurve::Smooth), .. })
}

/// Whether the stored river runs along the same curve: one without an amplitude, by a recipe that draws it so.
fn river_smooth(line: &Line) -> bool {
    matches!(&line.shape, LineShape::River { preset, recipe_version, .. } if preset.amplitude_mu == 0.0 && *recipe_version >= fantasymapcraft_lines::river::SMOOTH_RECIPE)
}

/// Conservative departure of a route, or of a river without an amplitude, past the stored control polygon, in quanta, including rounding.
pub fn route_curve_reach(line: &Line) -> i64 {
    if !route_smooth(line) && !river_smooth(line) {
        return 0;
    }
    // A river's bends are rounder: a third of the way between two steps, a route's a sixth.
    let share = if river_smooth(line) { 3.0 } else { 6.0 };
    line.steps
        .windows(2)
        .map(|w| {
            let dx = (w[1].x - w[0].x) as f64;
            let dy = (w[1].y - w[0].y) as f64;
            ((dx * dx + dy * dy).sqrt() / share).ceil() as i64
        })
        .max()
        .unwrap_or(0)
        .saturating_add(2)
}

/// A rectangle holding everything `lines` draws of the route `line` in `style`, from its stored
/// steps alone: their bounds grown by how far its curve leaves them and half its widest band.
fn route_bounds(line: &Line, style: &fantasymapcraft_doc::RouteStyle) -> Option<GridRect> {
    let widest = style.dash.map_or(0.0, |d| d.width_mu).max(style.casing_mu).max(style.fill_mu);
    let reach = route_curve_reach(line).saturating_add((widest * Q / 2.0).ceil() as i64).saturating_add(8);
    line.steps.iter().map(|&p| GridRect::new(p, p)).reduce(GridRect::union).map(|b| grown(b, reach))
}

/// What a road's bands are made from.
#[derive(PartialEq)]
pub(super) struct RouteKey {
    pub(super) steps: Vec<GridPoint>,
    smooth: bool,
    style: fantasymapcraft_doc::RouteStyle,
    limits: fantasymapcraft_base::Limits,
}

/// A road as `lines` lays it out, its bands as a list holds them.
#[derive(Debug)]
pub(super) struct RouteShape {
    casing: Arc<MultiPolygon>,
    fill: Arc<MultiPolygon>,
    pub(super) dashes: Vec<fantasymapcraft_lines::Dash>,
}

impl RouteShape {
    pub(super) fn vertices(&self) -> u64 {
        let dashes = self.dashes.iter().map(|d| vertices(&d.region)).fold(0, u64::saturating_add);
        vertices(&self.casing).saturating_add(vertices(&self.fill)).saturating_add(dashes)
    }
}

/// The road `line` in `style`: found where the host keeps what its builds make
/// (`build/kept.rs`), or laid out.
pub(super) fn route(cx: &Cx<'_, '_>, line: &Line, style: &fantasymapcraft_doc::RouteStyle) -> Result<Arc<RouteShape>, LinesError> {
    let make = || {
        fantasymapcraft_lines::curved_route(&line.steps, route_smooth(line), &route_style(style), &cx.limits, &budget())
            .map(|r| Arc::new(RouteShape { casing: Arc::new(r.casing), fill: Arc::new(r.fill), dashes: r.dashes }))
    };
    match cx.given.and_then(|g| g.sheets()) {
        Some(kept) => kept.road(RouteKey { steps: line.steps.clone(), smooth: route_smooth(line), style: *style, limits: cx.limits }, make),
        None => make(),
    }
}

/// Flattened route spans, with stored indexes retained for junctions and point editing.
pub fn route_spans(line: &Line, limits: &fantasymapcraft_base::Limits, budget: &LinesBudget) -> Result<Vec<Vec<GridPoint>>, LinesError> {
    fantasymapcraft_lines::route_spans(&line.steps, route_smooth(line), limits, budget)
}

/// One stored span of a route before it is flattened (see [`fantasymapcraft_lines::Span`]).
pub fn route_span(line: &Line, i: usize, limits: &fantasymapcraft_base::Limits) -> Result<fantasymapcraft_lines::Span, LinesError> {
    fantasymapcraft_lines::Span::new(&line.steps, i, route_smooth(line), limits)
}

/// Which end of the steps a stored river's mouth is, as `lines` takes it.
pub fn mouth(side: LineSide) -> Mouth {
    match side {
        LineSide::First => Mouth::First,
        LineSide::Last => Mouth::Last,
    }
}

/// A mouth: its point and unit seaward direction (quanta), and its half width.
pub(super) type MouthAt = ([f64; 2], [f64; 2], f64);

/// A river as this module draws it: its outline, its mouth, its centreline from the mouth up to
/// [`land::MARGIN`] away, and from the source down as far, with each point's half width (where
/// the coasts its ends cross are looked for).
#[derive(Debug)]
pub(super) struct Shape {
    pub(super) outline: Arc<MultiPolygon>,
    pub(super) mouth: Option<MouthAt>,
    pub(super) near_mouth: Vec<GridPoint>,
    pub(super) near_source: Vec<(GridPoint, f64)>,
    /// The whole centreline from the mouth, each point with its half width.
    pub(super) middle: Vec<(GridPoint, f64)>,
    /// Where it is narrowed into another river, and which.
    entries: Vec<(ObjectId, fantasymapcraft_lines::confluence::Entry)>,
}

/// Mouths, or sources, that leave the coast's line unbroken: how many, the first reason, and their rivers.
type Unbroken = (u64, String, Vec<NamedLabel>);

/// One coast's cut: the masks of the mouths and sources that cross it, then its clip and their
/// bounds.
#[derive(Debug)]
enum Cut {
    /// The masks, and the rivers whose mouths and whose sources they are of.
    Masks(Vec<Polygon>, [Vec<ObjectId>; 2]),
    Done(Option<(ClipRef, GridRect)>),
}

/// What a build has found of rivers and routes so far.
#[derive(Debug, Default)]
pub(super) struct State {
    rivers: BTreeMap<ObjectId, Result<Arc<Shape>, LinesError>>,
    /// Each coast's cut (by the region whose line it cuts), once the mouths were found.
    cuts: Option<BTreeMap<ObjectId, Cut>>,
    /// Per layer and kind: how many objects could not be drawn, and the first reason.
    undrawable: BTreeMap<(CoreKind, PayloadKind), (u64, String)>,
    /// How many mouths leave the coast's line (partly) unbroken, and the first reason.
    unbroken: Option<Unbroken>,
    /// How many sources at water leave its line (partly) unbroken, and the first reason.
    sources: Option<Unbroken>,
    /// The rivers laid out for those that end in them.
    laid: Laid,
    /// The rivers each river shown joins or is joined by, once they were looked for.
    joined: Option<BTreeMap<ObjectId, Vec<ObjectId>>>,
    /// Where the banks of each river drawn so far are ([`outside`]).
    open: BTreeMap<ObjectId, Option<ClipRef>>,
    /// Per layer: rivers with no land under them, which show nothing.
    at_sea: BTreeMap<CoreKind, u64>,
}

impl State {
    /// Counts one object of `what` in `layer` not drawn, for `why`.
    /// The reports of what is drawn, without what is kept between lines and what is found once for them all.
    pub(super) fn reports(&self) -> State {
        State { undrawable: self.undrawable.clone(), at_sea: self.at_sea.clone(), ..State::default() }
    }

    /// Back to the reports `before`, and forgets the clips `defs` no longer defines ([`super::plumbing::Notes::back_to`]).
    pub(super) fn back_to(&mut self, before: State, defs: &Defs) {
        (self.undrawable, self.at_sea) = (before.undrawable, before.at_sea);
        self.open.retain(|_, clip| clip.is_none_or(|c| defs.clip(c).is_some()));
    }

    pub(super) fn undrawable(&mut self, layer: CoreKind, what: PayloadKind, why: impl FnOnce() -> String) {
        let entry = self.undrawable.entry((layer, what)).or_insert_with(|| (0, why()));
        entry.0 = entry.0.saturating_add(1);
    }

    /// Counts one mouth (`source` false) or source that leaves the coast's line unbroken, for
    /// `why`.
    fn unbroken(&mut self, map: &fantasymapcraft_doc::Map, river: ObjectId, source: bool, why: &str) {
        let entry = if source { &mut self.sources } else { &mut self.unbroken }.get_or_insert_with(|| (0, why.to_owned(), Vec::new()));
        entry.0 = entry.0.saturating_add(1);
        if entry.2.len() < MAX_NAMED && !entry.2.iter().any(|r| r.id == river) {
            entry.2.push(NamedLabel::of(river, map.object(river).map_or("", |o| o.name()), Trouble::Beyond(why.trim_end_matches('.').to_owned())));
        }
    }

    /// The river `id` as built so far, if it can be drawn.
    pub(super) fn river(&self, id: ObjectId) -> Option<Arc<Shape>> {
        self.rivers.get(&id)?.as_ref().ok().cloned()
    }

    /// What this build reports of rivers and routes.
    pub(super) fn notices(&self) -> impl Iterator<Item = Notice> + '_ {
        let undrawable =
            self.undrawable.iter().map(|(&(layer, what), (count, reason))| Notice::Undrawable { layer, what, count: *count, reason: reason.clone() });
        let at_sea = self.at_sea.iter().map(|(&layer, &count)| Notice::RiversAtSea { layer, count });
        let sources =
            self.sources.iter().map(|(count, reason, rivers)| Notice::SourcesUnbroken { count: *count, reason: reason.clone(), rivers: rivers.clone() });
        undrawable
            .chain(self.unbroken.iter().map(|(count, reason, rivers)| Notice::MouthsUnbroken { count: *count, reason: reason.clone(), rivers: rivers.clone() }))
            .chain(sources)
            .chain(at_sea)
    }
}

/// Draws one line of the layer `lay`.
pub(super) fn draw(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, line: &Line) -> Result<(), DeriveError> {
    match &line.shape {
        LineShape::River { .. } => draw_river(cx, notes, lay, work, id, line),
        LineShape::Route { style, .. } => draw_route(cx, notes, lay, work, id, line, style),
    }
}

/// The river `line` (object `id`) as `lines` builds it, built once per build.
pub(super) fn river(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    id: ObjectId,
    line: &Line,
) -> Result<Result<Arc<Shape>, LinesError>, DeriveError> {
    if let Some(r) = notes.lines.rivers.get(&id) {
        return Ok(r.clone());
    }
    let Some(key) = river_key(cx.map, line) else { return Ok(Err(LinesError::TooFewSteps)) };
    work.spend(steps(line.steps.len()))?;
    ask_line(work, line)?;
    ask_on(cx.map, &key, &notes.lines.laid, work)?;
    let laid = &mut notes.lines.laid;
    let mut make = |key: &RiverKey| river_shape(key, laid);
    let shape = match cx.given.and_then(|g| g.sheets()) {
        Some(kept) => kept.river(key, make),
        None => make(&key),
    };
    if let Ok(s) = &shape {
        work.spend(vertices(&s.outline))?;
    }
    notes.lines.rivers.insert(id, shape.clone());
    Ok(shape)
}

/// One river as it is by itself, and the rivers its mouth and its source end in.
#[derive(Clone, PartialEq)]
struct One {
    steps: Vec<GridPoint>,
    mouth: Mouth,
    preset: fantasymapcraft_lines::RiverPreset,
    into: [Option<ObjectId>; 2],
}

/// A river another is laid out by.
#[derive(Clone, PartialEq)]
struct On {
    id: ObjectId,
    river: One,
}

/// What a river's shape is made from.
#[derive(Clone, PartialEq)]
pub(super) struct RiverKey {
    river: One,
    /// The rivers it ends in, those they end in, and so on, each after all it ends in itself; with `apart` the first alone.
    on: Vec<On>,
    /// Whether it is fitted to the rivers it ends in as each is by itself: where the way on from it goes round, or is longer than
    /// [`MAX_ON`].
    apart: bool,
    limits: fantasymapcraft_base::Limits,
}

impl RiverKey {
    /// How many steps it holds, its own and those of the rivers on from it.
    pub(super) fn steps(&self) -> usize {
        self.on.iter().map(|on| on.river.steps.len()).fold(self.river.steps.len(), usize::saturating_add)
    }

    /// The bytes it owns.
    pub(super) fn bytes(&self) -> u64 {
        let RiverKey { river, on, apart: _, limits: _ } = self;
        let rivers = std::iter::once(river).chain(on.iter().map(|on| &on.river));
        rivers.map(|One { steps, mouth: _, preset: _, into: _ }| super::kept::owned(steps)).fold(super::kept::owned(on), u64::saturating_add)
    }

    /// What `on`, one of the rivers on from this one, is made from here: with those on from it, or with `apart` as it is by itself.
    fn of(&self, on: &On) -> RiverKey {
        let mut river = on.river.clone();
        let mut all = Vec::new();
        if self.apart {
            river.into = [None; 2];
        } else {
            let mut wanted: Vec<ObjectId> = river.into.iter().flatten().copied().collect();
            // Each comes after all it ends in, so back from the last, every one is wanted before it is reached.
            for other in self.on.iter().rev().filter(|o| o.id != on.id) {
                if wanted.contains(&other.id) {
                    wanted.extend(other.river.into.iter().flatten());
                    all.push(other.clone());
                }
            }
            all.reverse();
        }
        RiverKey { river, on: all, apart: false, limits: self.limits }
    }
}

/// The most rivers on from one that it is laid out by, each as it is drawn.
const MAX_ON: usize = 16;

/// The rivers of `map` on from the river `line`: those its ends are in, those theirs are in, and so on, each after all it ends in
/// itself, and `false`; or the first alone, and `true`, where the way on goes round or is longer than [`MAX_ON`]. What it is does not
/// hang on which river is asked for first: each river on from one that is not apart is not apart either.
fn rivers_on<'m>(map: &'m fantasymapcraft_doc::Map, line: &Line) -> (Vec<(ObjectId, &'m Line)>, bool) {
    let river = |id: ObjectId| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) if matches!(l.shape, LineShape::River { .. }) => Some((id, l)),
        _ => None,
    };
    let first: BTreeMap<ObjectId, &Line> = line.joined().filter_map(river).collect();
    let mut all = first.clone();
    let mut next: Vec<&Line> = first.values().copied().collect();
    while let Some(l) = next.pop() {
        for (id, l) in l.joined().filter_map(river) {
            if all.insert(id, l).is_none() {
                next.push(l);
            }
        }
        if all.len() > MAX_ON {
            return (first.into_iter().collect(), true);
        }
    }
    let mut out: Vec<(ObjectId, &Line)> = Vec::with_capacity(all.len());
    while out.len() < all.len() {
        let done = |id: ObjectId| out.iter().any(|(o, _)| *o == id);
        let ready = all.iter().find(|(id, l)| !done(**id) && l.joined().all(|to| done(to) || !all.contains_key(&to)));
        let Some((&id, &l)) = ready else { return (first.into_iter().collect(), true) };
        out.push((id, l));
    }
    (out, false)
}

/// The rivers of `map` that `line` is laid out by beside itself ([`river_of`]): what its drawing changes with.
pub fn laid_out_by(map: &fantasymapcraft_doc::Map, line: &Line) -> Vec<ObjectId> {
    rivers_on(map, line).0.into_iter().map(|(id, _)| id).collect()
}

/// The river `line` as it is by itself; none for a route.
fn one(line: &Line) -> Option<One> {
    let LineShape::River { preset, mouth: side, recipe_version } = &line.shape else { return None };
    let into = |end: usize| line.ends.get(end)?.object();
    let first = usize::from(*side == LineSide::Last);
    Some(One { steps: line.steps.clone(), mouth: mouth(*side), preset: river_preset(preset, line.seed, *recipe_version), into: [into(first), into(1 - first)] })
}

/// What the river `line` of `map` is made from; none for a route.
fn river_key(map: &fantasymapcraft_doc::Map, line: &Line) -> Option<RiverKey> {
    let river = one(line)?;
    let (on, apart) = rivers_on(map, line);
    let on = on.into_iter().filter_map(|(id, l)| Some(On { id, river: one(l)? })).collect();
    Some(RiverKey { river, on, apart, limits: map.meta().limits })
}

/// Where a river's mouth and its source enter the rivers they are narrowed into.
pub(super) type Entries = [Option<fantasymapcraft_lines::confluence::Entry>; 2];

/// A river laid out, with where its ends enter others.
pub(super) type LaidRiver = (fantasymapcraft_lines::River, Entries);

/// Rivers laid out for those that end in them, by object: as they are drawn, or (`true`) as each is by itself.
pub(super) type Laid = BTreeMap<(ObjectId, bool), Option<Arc<LaidRiver>>>;

/// The river `one` as `lines` lays it out, in the rivers of `laid` it ends in. One that cannot be made so narrowed is as it is by itself.
fn lay_one(one: &One, (laid, apart): (&Laid, bool), limits: &fantasymapcraft_base::Limits, budget: &LinesBudget) -> Result<LaidRiver, LinesError> {
    #[cfg(test)]
    tests::LAID.with(|n| n.set(n.get() + 1));
    let into = one.into.map(|id| laid.get(&(id?, apart))?.as_deref().map(|(river, _)| river));
    let made = |into| fantasymapcraft_lines::river_into(&one.steps, one.mouth, &one.preset, into, limits, budget);
    match made(into) {
        Err(_) if into.iter().any(Option::is_some) => made([None; 2]),
        done => done,
    }
}

/// The river of `key`, with where its ends enter others: those on from it are taken from `laid` or put there, each once, from the last
/// up, so every river that ends in one is fitted to it as it is drawn. Within the crate's own [`budget`] each is one laid out before,
/// where it was ([`super::kept::laid_river`]); within any other it is made, as what is refused hangs on that.
fn lay(key: &RiverKey, budget: &LinesBudget, laid: &mut Laid) -> Result<Arc<LaidRiver>, LinesError> {
    let kept = |key: RiverKey, make: &dyn Fn(&RiverKey) -> Result<LaidRiver, LinesError>| {
        if *budget == self::budget() { super::kept::laid_river(key, |k| make(k).map(Arc::new)) } else { make(&key).map(Arc::new) }
    };
    for on in &key.on {
        if !laid.contains_key(&(on.id, key.apart)) {
            let made = kept(key.of(on), &|k| lay_one(&k.river, (laid, false), &k.limits, budget));
            laid.insert((on.id, key.apart), made.ok());
        }
    }
    kept(key.clone(), &|k| lay_one(&k.river, (laid, k.apart), &k.limits, budget))
}

/// Charges the rivers [`lay`] will put into `laid` for `key`.
fn ask_on(map: &fantasymapcraft_doc::Map, key: &RiverKey, laid: &Laid, work: &mut Work<'_>) -> Result<(), DeriveError> {
    for on in key.on.iter().filter(|on| !laid.contains_key(&(on.id, key.apart))) {
        if let Some(Payload::Line(theirs)) = map.object(on.id).map(|o| o.payload()) {
            work.spend(steps(theirs.steps.len()))?;
            ask_line(work, theirs)?;
        }
    }
    Ok(())
}

/// [`river_of`], for one of several: the rivers they end in are in `laid`, each laid out once and charged then.
pub(super) fn river_among(
    map: &fantasymapcraft_doc::Map,
    line: &Line,
    laid: &mut Laid,
    work: &mut Work<'_>,
) -> Result<Result<fantasymapcraft_lines::River, LinesError>, DeriveError> {
    let Some(key) = river_key(map, line) else { return Ok(Err(LinesError::TooFewSteps)) };
    ask_line(work, line)?;
    ask_on(map, &key, laid, work)?;
    Ok(lay(&key, &budget(), laid).map(|r| r.0.clone()))
}

/// The river `line` as a map draws it: by its steps and preset, and narrowed into the rivers of `map` its ends are in
/// ([`laid_out_by`]). A route is refused.
pub fn river_of(map: &fantasymapcraft_doc::Map, line: &Line, budget: &LinesBudget) -> Result<fantasymapcraft_lines::River, LinesError> {
    let key = river_key(map, line).ok_or(LinesError::TooFewSteps)?;
    lay(&key, budget, &mut Laid::new()).map(|r| r.0.clone())
}

/// The river `lines` lays out, as this module draws it.
fn river_shape(key: &RiverKey, laid: &mut Laid) -> Result<Arc<Shape>, LinesError> {
    let laid = lay(key, &budget(), laid)?;
    let (r, entries) = (&laid.0, laid.1.clone());
    let entries = entries.into_iter().zip(key.river.into).filter_map(|(entry, other)| Some((other?, entry?))).collect();
    let mouth = seaward(&r.centreline, r.half_widths.first().map_or(0.0, |h| h.0 as f64));
    let near = |from: Option<GridPoint>, p: &GridPoint| {
        from.is_some_and(|f| (p.x - f.x).unsigned_abs().max((p.y - f.y).unsigned_abs()) <= land::MARGIN.unsigned_abs())
    };
    let (first, last) = (r.centreline.first().copied(), r.centreline.last().copied());
    let n = r.centreline.iter().take_while(|p| near(first, p)).count().saturating_add(1);
    let near_mouth = r.centreline.iter().take(n).copied().collect();
    let n = r.centreline.iter().rev().take_while(|p| near(last, p)).count().saturating_add(1);
    let widths = r.half_widths.iter().map(|h| h.0 as f64);
    let middle: Vec<(GridPoint, f64)> = r.centreline.iter().copied().zip(widths).collect();
    let near_source = middle.iter().copied().rev().take(n).collect();
    Ok(Arc::new(Shape { outline: Arc::new(r.outline.clone()), mouth, near_mouth, near_source, middle, entries }))
}

/// The mouth of a centreline (mouth first) with half width `h`: its point and the unit direction
/// from a point upstream (the first at least two half widths, and a map unit, away) to it.
fn seaward(centreline: &[GridPoint], h: f64) -> Option<MouthAt> {
    let p = |g: &GridPoint| [g.x as f64, g.y as f64];
    let m = p(centreline.first()?);
    let far = (2.0 * h).max(Q);
    let dist = |q: [f64; 2]| ((m[0] - q[0]) * (m[0] - q[0]) + (m[1] - q[1]) * (m[1] - q[1])).sqrt();
    let up = centreline.iter().skip(1).map(p).find(|&q| dist(q) >= far).or_else(|| centreline.last().map(p))?;
    let d = dist(up);
    if !(d > 0.0 && h > 0.0) {
        return None;
    }
    Some((m, [(m[0] - up[0]) / d, (m[1] - up[1]) / d], h))
}

/// The clip that cuts river mouths out of the water line of region `region` with `bounds` (see
/// the [module](self) docs), or `None` when no mouth crosses that region's coast near it. The
/// mouths are found once per build, on the first water line; each coast's clip on its first use.
pub(super) fn coast_cut(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    region: ObjectId,
    bounds: GridRect,
) -> Result<Option<ClipRef>, DeriveError> {
    if notes.lines.cuts.is_none() {
        let found = super::mouths::find(cx, notes, work)?;
        for (river, why) in found.unbroken {
            notes.lines.unbroken(cx.map, river, false, why);
        }
        for (river, why) in found.sources {
            notes.lines.unbroken(cx.map, river, true, why);
        }
        notes.lines.cuts = Some(found.masks.into_iter().map(|(id, (masks, n))| (id, Cut::Masks(masks, n))).collect());
    }
    let Some(cut) = notes.lines.cuts.as_mut().and_then(|c| c.remove(&region)) else { return Ok(None) };
    let done = match cut {
        Cut::Done(done) => done,
        Cut::Masks(polygons, rivers) => {
            let masks = MultiPolygon::new(polygons);
            match ring_bounds(&masks) {
                None => None,
                Some(mask_bounds) => {
                    let max = cx.limits.max_extent_quanta();
                    let all =
                        Ring::new([GridPoint::new(-max, -max), GridPoint::new(max, -max), GridPoint::new(max, max), GridPoint::new(-max, max)], &cx.limits)?;
                    let all = MultiPolygon::new([Polygon::new(all, [])]);
                    work.spend(vertices(&masks).saturating_add(4))?;
                    match boolean(&all, &masks, BoolOp::Difference, &cx.limits, &land::budget()) {
                        Ok(cut) if !cut.is_empty() => Some((notes.defs.add_clip(Arc::new(cut))?, mask_bounds)),
                        Ok(_) => None,
                        Err(e) => {
                            for (source, rivers) in [false, true].into_iter().zip(rivers) {
                                for river in rivers {
                                    notes.lines.unbroken(cx.map, river, source, &e.message().english());
                                }
                            }
                            None
                        }
                    }
                }
            }
        }
    };
    let clip = done.filter(|(_, b)| b.intersects(&bounds)).map(|(c, _)| c);
    if let Some(cuts) = notes.lines.cuts.as_mut() {
        cuts.insert(region, Cut::Done(done));
    }
    Ok(clip)
}

fn draw_river(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, line: &Line) -> Result<(), DeriveError> {
    if far_river(cx, notes, work, line) {
        return Ok(());
    }
    let shape = match river(cx, notes, work, id, line)? {
        Ok(s) => s,
        Err(e) => {
            notes.lines.undrawable(lay.kind, PayloadKind::Line, || e.message().english());
            return Ok(());
        }
    };
    // A town's river has the edge its other water has, below the layer's fills with theirs, so it
    // opens into a harbour (`build/surfaces.rs`).
    let town = lay.kind == CoreKind::CityWater;
    // Twice as wide as it shows there: the water covers the inner half.
    let own = if let LineShape::River { preset, .. } = &line.shape { preset.bank_mu } else { None };
    let bank = if town { Quanta((2.0 * own.unwrap_or(super::surfaces::EDGE_MU) * Q).round() as i64) } else { bank_quanta(cx, notes, id) };
    if !ring_bounds(&shape.outline).is_some_and(|b| grown(b, bank.0 / 2 + 1).intersects(&cx.region)) {
        return Ok(());
    }
    let clip = match land::land_clip(cx, notes, work)? {
        None => None,
        // Land, but none near the view: the river shows nothing here.
        Some(None) => {
            at_sea(cx, notes, lay.kind, &shape.outline);
            return Ok(());
        }
        Some(Some(c)) => {
            let land::Land::Area { area, .. } = land::land(cx, notes, work)? else { return Ok(()) };
            let under = ring_bounds(&shape.outline).is_some_and(|b| area.polygons().iter().any(|p| p.outer().bounds().intersects(&b)));
            if !under {
                at_sea(cx, notes, lay.kind, &shape.outline);
                return Ok(());
            }
            Some(c)
        }
    };
    let fill = notes.colours.line(cx.map, id, lay.kind, Role::Fill);
    let ink = notes.colours.line(cx.map, id, lay.kind, Role::Ink);
    let water = Item::Path { geom: Arc::clone(&shape.outline), style: PathStyle::Fill, paint: Paint::Solid(fill) };
    let banks = Item::Path { geom: Arc::clone(&shape.outline), style: PathStyle::Stroke { width: bank }, paint: Paint::Solid(ink) };
    let group = |items| Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip, items };
    if town {
        notes.count_items(4, work)?;
        lay.casings_at.get_or_insert(lay.items.len());
        if bank.0 > 0 {
            lay.casings.push(group(vec![banks]));
        }
        lay.items.push(group(vec![water]));
        return Ok(());
    }
    let inner = |clip, items| Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: Some(clip), items };
    let banked = |outside: Option<ClipRef>, banks| match outside {
        Some(outside) => inner(outside, vec![banks]),
        None => banks,
    };
    let mut items = vec![water];
    for other in joined(cx, notes, work, id)?.iter().filter(|o| line.joined().any(|j| j == **o)) {
        // The water of a river it joins that is another colour, and its banks, over its own: a little farther than its own reaches, or its
        // smoothed edge would show there.
        let colour = notes.colours.line(cx.map, *other, lay.kind, Role::Fill);
        let Some(theirs) = notes.lines.river(*other).filter(|_| colour != fill) else { continue };
        let past = shape.mouth.map_or(1.0, |m| m.2 / Q).max(1.0);
        work.spend(vertices(&shape.outline))?;
        let Ok(about) = fantasymapcraft_geom::grow(&shape.outline, Mu(past), Mu(past / 8.0), &cx.limits, &budget().boolean) else { continue };
        let about = notes.defs.add_clip(Arc::new(about))?;
        let mut again = vec![Item::Path { geom: Arc::clone(&theirs.outline), style: PathStyle::Fill, paint: Paint::Solid(colour) }];
        let width = bank_quanta(cx, notes, *other);
        if width.0 > 0 {
            let ink = notes.colours.line(cx.map, *other, lay.kind, Role::Ink);
            let banks = Item::Path { geom: Arc::clone(&theirs.outline), style: PathStyle::Stroke { width }, paint: Paint::Solid(ink) };
            again.push(banked(outside(cx, notes, work, *other, &theirs)?, banks));
        }
        items.push(inner(about, again));
    }
    if bank.0 > 0 {
        items.push(banked(outside(cx, notes, work, id, &shape)?, banks));
    }
    notes.count_items(steps(items.len()).saturating_mul(3).saturating_add(1), work)?;
    lay.items.push(group(items));
    Ok(())
}

/// The river `id` of `cx`'s map.
fn river_line<'m>(cx: &Cx<'m, '_>, id: ObjectId) -> Option<&'m Line> {
    match cx.map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(l)) if matches!(l.shape, LineShape::River { .. }) => Some(l),
        _ => None,
    }
}

/// How wide the banks of the World map's river `id` are drawn, in quanta.
fn bank_quanta(cx: &Cx<'_, '_>, notes: &Notes<'_>, id: ObjectId) -> Quanta {
    let own = river_line(cx, id).and_then(|l| if let LineShape::River { preset, .. } = &l.shape { preset.bank_mu } else { None });
    Quanta((own.unwrap_or_else(|| river_bank_mu(notes.colours.look)) * Q).round() as i64)
}

/// The rivers of the World Water layer shown on `cx`'s map that river `id` joins or is joined by, each made.
fn joined(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, id: ObjectId) -> Result<Vec<ObjectId>, DeriveError> {
    if notes.lines.joined.is_none() {
        let shown: BTreeSet<ObjectId> = land::visible_in(cx, CoreKind::WorldWater, work)?.into_iter().collect();
        let mut all: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
        for &a in &shown {
            for b in river_line(cx, a).into_iter().flat_map(Line::joined).filter(|b| *b != a && shown.contains(b) && river_line(cx, *b).is_some()) {
                for (one, other) in [(a, b), (b, a)] {
                    let of = all.entry(one).or_default();
                    if !of.contains(&other) {
                        of.push(other);
                    }
                }
            }
        }
        notes.lines.joined = Some(all);
    }
    let others = notes.lines.joined.as_ref().and_then(|j| j.get(&id)).cloned().unwrap_or_default();
    for &other in &others {
        if let Some(line) = river_line(cx, other) {
            // One `lines` refuses is not drawn, and opens nothing.
            let _ = river(cx, notes, work, other, line)?;
        }
    }
    Ok(others)
}

/// Where the banks of river `id`, drawn as `shape`, are: outside every river it joins or is joined by, as they are drawn (see the
/// [module](self) docs). `None`: everywhere, also where they cannot be cut.
fn outside(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, work: &mut Work<'_>, id: ObjectId, shape: &Shape) -> Result<Option<ClipRef>, DeriveError> {
    if let Some(clip) = notes.lines.open.get(&id) {
        return Ok(*clip);
    }
    let own = ring_bounds(&shape.outline);
    let met = joined(cx, notes, work, id)?.into_iter().filter_map(|other| notes.lines.river(other));
    let mut met: Vec<Polygon> =
        met.filter(|s| ring_bounds(&s.outline).zip(own).is_some_and(|(a, b)| a.intersects(&b))).flat_map(|s| s.outline.polygons().to_vec()).collect();
    // Banks drawn wider than those of the river it ends in would show past them: it has none on that side of the other's middle.
    let bank = bank_quanta(cx, notes, id).0;
    for (other, entry) in shape.entries.iter().filter(|(other, _)| bank > bank_quanta(cx, notes, *other).0) {
        if notes.lines.river(*other).is_none() {
            continue;
        }
        let Ok(side) = MultiPolygon::from_loops(&entry.far_side(bank as f64), &cx.limits, &land::budget()) else { continue };
        work.spend(vertices(&side))?;
        met.extend(side.polygons().iter().cloned());
    }
    let mut clip = None;
    if !met.is_empty() {
        let masks = MultiPolygon::new(met);
        let max = cx.limits.max_extent_quanta();
        let all = Ring::new([GridPoint::new(-max, -max), GridPoint::new(max, -max), GridPoint::new(max, max), GridPoint::new(-max, max)], &cx.limits)?;
        work.spend(vertices(&masks).saturating_add(4))?;
        let cut = boolean(&MultiPolygon::new([Polygon::new(all, [])]), &masks, BoolOp::Difference, &cx.limits, &land::budget());
        if let Some(cut) = cut.ok().filter(|c| !c.is_empty()) {
            clip = Some(notes.defs.add_clip(Arc::new(cut))?);
        }
    }
    notes.lines.open.insert(id, clip);
    Ok(clip)
}

/// Counts a river with no land under it, when this build looked at all the land it could cross
/// (its outline within the region grown by the land's margin), as `build/realms.rs` does.
fn at_sea(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, layer: CoreKind, outline: &MultiPolygon) {
    let whole = grown(cx.region, land::MARGIN);
    if ring_bounds(outline).is_some_and(|b| whole.contains(b.min()) && whole.contains(b.max())) {
        let n = notes.lines.at_sea.entry(layer).or_default();
        *n = n.saturating_add(1);
    }
}

fn draw_route(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    lay: &mut Layer,
    work: &mut Work<'_>,
    id: ObjectId,
    line: &Line,
    style: &fantasymapcraft_doc::RouteStyle,
) -> Result<(), DeriveError> {
    work.spend(steps(line.steps.len()))?;
    // How far a street's bridges, or a road's bridges and fords, reach past its band (their
    // parapets, wings and shadows).
    let beyond = match super::bridges::beyond(line) {
        Some(street) => street,
        None => super::crossings::beyond(cx, notes, work, line)?.unwrap_or(0),
    };
    // A road away from the region is not built (#337), so a tile reports a road `lines` refuses
    // only where it would draw it.
    if !route_bounds(line, style).is_some_and(|b| cx.may_show(&grown(b, beyond))) {
        return Ok(());
    }
    // A road at a junction was built when the joins were worked out (`build/junctions.rs`).
    let built = match notes.junctions.take_route(id) {
        Some(built) => built,
        None => {
            ask_line(work, line)?;
            route(cx, line, style)
        }
    };
    let route = match built {
        Ok(r) => r,
        Err(e) => {
            notes.lines.undrawable(lay.kind, PayloadKind::Line, || e.message().english());
            return Ok(());
        }
    };
    let bounds = [&*route.casing, &*route.fill]
        .into_iter()
        .filter_map(ring_bounds)
        .chain(route.dashes.iter().filter_map(|d| ring_bounds(&d.region)))
        .reduce(GridRect::union);
    if !bounds.is_some_and(|b| grown(b, beyond).intersects(&cx.region)) {
        return Ok(());
    }
    // The street itself, where the region holds it; its bridges may reach a region it does not.
    if bounds.is_some_and(|b| b.intersects(&cx.region)) {
        draw_route_band(cx, notes, lay, work, id, &route)?;
    }
    // A town's street over water is a bridge there (R6 C8); a world road over a river, a bridge or a
    // ford.
    super::bridges::draw(cx, notes, lay, work, id, line)?;
    super::crossings::draw(cx, notes, lay, work, id, line)
}

/// The street or road `id`'s band as `route` lays it out: casing, fill and dashes.
fn draw_route_band(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, lay: &mut Layer, work: &mut Work<'_>, id: ObjectId, route: &RouteShape) -> Result<(), DeriveError> {
    // As laid out; at a junction, cut by the other roads' fills once the layer is composed (R5
    // LI5b, #197).
    let dashes = super::junctions::dashes(notes, id, &route.dashes);
    work.spend(vertices(&route.casing).saturating_add(vertices(&route.fill)).saturating_add(vertices(&dashes)))?;
    let group = |items: Vec<Item>| Item::Group { layer: lay.kind, object: Some(id), consequence: false, opacity: Opacity::OPAQUE, clip: None, items };
    if !route.casing.is_empty() {
        notes.count_items(2, work)?;
        let ink = notes.colours.line(cx.map, id, lay.kind, Role::Ink);
        lay.casings_at.get_or_insert(lay.items.len());
        lay.casings.push(group(vec![Item::Path { geom: Arc::clone(&route.casing), style: PathStyle::Fill, paint: Paint::Solid(ink) }]));
    }
    let mut items = Vec::new();
    if !route.fill.is_empty() {
        let fill = notes.colours.line(cx.map, id, lay.kind, Role::Fill);
        items.push(Item::Path { geom: Arc::clone(&route.fill), style: PathStyle::Fill, paint: Paint::Solid(fill) });
    }
    if !dashes.is_empty() {
        let ink = notes.colours.line(cx.map, id, lay.kind, Role::Ink);
        items.push(Item::Path { geom: dashes, style: PathStyle::Fill, paint: Paint::Solid(ink) });
    }
    if !items.is_empty() {
        notes.count_items(steps(items.len()).saturating_add(1), work)?;
        lay.casings_at.get_or_insert(lay.items.len());
        lay.items.push(group(items));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fantasymapcraft_base::{Limits, MapId};
    use fantasymapcraft_doc::{Bookkeeping, LineEnd, Map, MapKind, MapMeta, ObjectContent};

    thread_local! {
        /// Rivers laid out by any of this module.
        pub(super) static LAID: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A river that ends in one that ends in a third, asked for again and again as a stroke beside it does, and each of those by itself, are
    /// three rivers laid out; one that changes is laid out again, with those that end in it, and no other.
    #[test]
    fn a_river_is_laid_out_once_however_often_it_is_asked_for() {
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, 1 << 20));
        let (id, limits) = (MapId::from_bytes([9; 16]), Limits::default());
        let meta = MapMeta { id, kind: MapKind::World, title: "Untitled".into(), extent, seed: Seed(42), grid: None, min_feature_mu: 0.5, limits };
        let mut map = Map::new(meta, &mut bk).unwrap();
        let mut ids: Vec<ObjectId> = Vec::new();
        let river = |steps: [[i64; 2]; 2], width: f64, into: Option<ObjectId>| {
            let preset = fantasymapcraft_doc::RiverPreset {
                amplitude_mu: 0.0,
                wavelength_mu: 40.0,
                mouth_width_mu: width,
                taper: -1.0,
                jaggedness: 0.0,
                irregularity: 0.0,
                bank_mu: None,
            };
            let shape = LineShape::River { preset, mouth: LineSide::Last, recipe_version: 1 };
            let ends = [LineEnd::Free, into.map_or(LineEnd::Free, LineEnd::Joins)];
            let steps = steps.map(|[x, y]| GridPoint::new(x << 10, y << 10)).to_vec();
            let line = Line { shape, steps, seed: Seed(77), ends, junctions: Vec::new(), houses: None, bridges: None };
            ObjectContent::new("River", Payload::Line(line))
        };
        for (steps, width) in [([[-311, 0], [311, 0]], 4.0), ([[0, -211], [0, 0]], 9.0), ([[-203, -100], [0, -100]], 15.0)] {
            let (next, id) = map.with_new_object(CoreKind::WorldWater, None, river(steps, width, ids.last().copied()), &mut bk).unwrap();
            map = next;
            ids.push(id);
        }
        let laid = |map: &Map| {
            LAID.with(|n| n.set(0));
            for id in ids.iter().rev().chain(&ids) {
                let Some(Payload::Line(l)) = map.object(*id).map(|o| o.payload()) else { continue };
                river_of(map, l, &budget()).unwrap();
            }
            LAID.with(std::cell::Cell::get)
        };
        assert_eq!((laid(&map), laid(&map)), (3, 0));
        let wider = map.with_object(ids[1], river([[0, -211], [0, 0]], 10.0, Some(ids[0])), &mut bk).unwrap();
        assert_eq!(laid(&wider), 2);
    }

    /// What is kept of the rivers laid out is counted whole: short streams into one of many points each hold the stretch of it they enter,
    /// more than is their own. However many there are, all that is kept is within its bound.
    #[test]
    fn what_is_kept_of_many_streams_is_counted_whole_and_bounded() {
        let mut bk = Bookkeeping::default();
        let extent = GridRect::new(GridPoint::new(-1 << 22, -1 << 22), GridPoint::new(1 << 22, 1 << 22));
        let (id, limits) = (MapId::from_bytes([8; 16]), Limits::default());
        let meta = MapMeta { id, kind: MapKind::World, title: "Untitled".into(), extent, seed: Seed(43), grid: None, min_feature_mu: 0.5, limits };
        let preset = |width: f64| fantasymapcraft_doc::RiverPreset {
            amplitude_mu: 0.0,
            wavelength_mu: 8.0,
            mouth_width_mu: width,
            taper: -1.0,
            jaggedness: 0.0,
            irregularity: 0.0,
            bank_mu: None,
        };
        let line = |steps: Vec<GridPoint>, width: f64, into: Option<ObjectId>| Line {
            shape: LineShape::River { preset: preset(width), mouth: LineSide::Last, recipe_version: 1 },
            steps,
            seed: Seed(78),
            ends: [LineEnd::Free, into.map_or(LineEnd::Free, LineEnd::Joins)],
            junctions: Vec::new(),
            houses: None,
            bridges: None,
        };
        let at = |x: i64, y: i64| GridPoint::new(x << 10, y << 10);
        let main = ObjectContent::new("River", Payload::Line(line(vec![at(-1800, 0), at(1800, 0)], 60.0, None)));
        let (map, main) = Map::new(meta, &mut bk).unwrap().with_new_object(CoreKind::WorldWater, None, main, &mut bk).unwrap();
        let shelf = super::super::kept::Shelf::new();
        let mut all = 0;
        for i in 0..40 {
            let steps = |k: i64| vec![at(80 * i - 1600, -50 - k), at(80 * i - 1600, 0)];
            let key = |k: i64| river_key(&map, &line(steps(k), 70.0, Some(main))).unwrap();
            let laid = lay(&key(0), &budget(), &mut Laid::new()).unwrap();
            let entry = laid.1.iter().flatten().next().expect("it is narrowed into the river");
            let along = entry.along.iter().map(Vec::len).sum::<usize>() * size_of::<([f64; 2], [f64; 2])>();
            let own = [laid.0.centreline.len(), laid.0.left.len(), laid.0.right.len(), laid.0.outline.rings().map(|r| r.points().len()).sum()];
            let own = own.iter().sum::<usize>() * size_of::<GridPoint>() + laid.0.half_widths.len() * size_of::<Quanta>();
            let counted = super::super::kept::laid_bytes(&key(0), &laid);
            assert!(counted >= (along + own) as u64, "{counted} counted of {along} and {own}");
            // As many more streams like it.
            for k in 0..20 {
                shelf.laid(key(k), |_| Ok::<_, LinesError>(Arc::new((*laid).clone()))).unwrap();
                all += counted;
                let (kept, most) = shelf.held();
                assert!(kept > 0 && kept <= most, "{kept} bytes kept of {most}");
            }
        }
        assert!(all > shelf.held().1, "more than it may keep was laid out: {all}");
    }
}
