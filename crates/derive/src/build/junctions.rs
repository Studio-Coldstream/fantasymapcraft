//! Road junctions drawn clean (R5 LI5b; D110, D112; HP-06 §3.7, §5.4).
//!
//! A junction (`doc::Junction`, R5 LI5a) draws nothing of its own. Within one **composed group**
//! (a core layer's opaque user layers together, or one translucent user layer or group, or one part
//! of a group faded in parts: `build/layers.rs`) LI3's order already joins the roads that meet:
//! every casing lies below every fill. This module joins them everywhere else.
//!
//! **Arms and participants.** An arm is each member road's stretch from the junction along its
//! steps, as many as it takes, cut at [`MAX_JOIN_REACH`] times the widest casing (or fill) of the
//! roads drawn there (note road-networks v2.1 §6); it is the casing and fill bands `lines` makes
//! of that stretch. The participants are the members drawn: in a visible layer whose every group
//! is visible, with an opacity above 0 down the layer tree, and that `lines` builds. A hidden
//! member joins the network but draws nothing, here neither: no stub of it shows.
//!
//! **Across composed groups.** Each composed group whose casing is drawn over another group's fill
//! (in the order LO1's walk places them, nested groups included) gets a **patch** (*v2.2*, #195):
//! the arm fills of the participants of other composed groups drawn before its last casing,
//! intersected with the arm casings of its own participants. It is drawn right after that casing,
//! in that group (so at its opacity), in the fill colour: exactly where its casings cross a lower
//! fill, at any angle, as far as the arms reach (its own fills, drawn over the patch anyway, are
//! left out of it: the same picture, a smaller patch, and the overlap the reach check reads). Over
//! opaque fills the patch also has a **strip** past its casings, under the lower fill it continues
//! (#234, [`STRIP_INSET`]): the casings grown by their border (how far a casing shows past its
//! fill) ∩ the lower arm fills narrowed by a quarter of that border on each side − the lower
//! roads' dashes grown by as much. In that fill's colour, it changes nothing drawn: its edges lie
//! inside the fill, clear of the fill's anti-aliased edge and of its dashes, and it covers the
//! casing's anti-aliased edge, where the patch's own edge left a hairline seam of casing. That
//! seam stays only within the inset of the lower fill's edge, where the casing meets it, and
//! where a dash crosses the casing's edge. Over a faded fill there is no strip (it would widen the
//! block reported below), nor when a lower road's dashes are not known here. The
//! lowest group has none; the topmost participant's group (the **host**'s) is the one v2 patched.
//! Only a patch's polygons that contain the junction are kept: where a road crosses another again
//! along an arm, with no junction there, the roads stay unjoined. A patch is a group of the
//! junction's object, an ordinary display item: both back ends draw it as any fill. It never
//! paints over anything drawn between (*v2.1*): when an item drawn after the lower roads' fills
//! and before the group's casing (a symbol, a label, another road or shape) meets it, that patch
//! is left out.
//!
//! **Under a faded road.** A group's casing under a faded road's fill (a participant of another
//! composed group below full opacity, drawn after that casing) would show through it at that
//! road's opacity. With the group's patch, so right after its last casing and at its opacity, a
//! **reverse patch** is drawn in the fill colour (*v2.2*, #196): those faded arm fills ∩ the
//! group's arm casings, its polygons at the junction. Everything after that casing is drawn over
//! it, so it never paints over anything between. The faded road then opens a mouth in the opaque
//! road (D121): its casing stops at the opaque road's outer casing edge, and the opaque road's
//! fill colour shows at full strength where its casing was, as it does over its fill. That is the
//! look wanted, at any opacity, and it is not reported.
//!
//! **Dashes.** Each participant's dashes are cut by the other participants' arm fills, so a
//! trail's dashes never run across another road, at any angle, in one composed group or across. An
//! arm's fill cuts them wherever it lies, so also where it crosses the trail again within the
//! reach with no junction there. The walk draws the dashes as laid out; they are cut once the
//! layer is composed (*v2.2*, #197), so a cut never opens a gap over something drawn between: the
//! shapes of the items drawn after a fill and before the dashes (a symbol's box, a label, another
//! road or shape) that meet what that fill would cut are taken out of it, so the dashes run on
//! over them and stay off the road where it shows. Only an item whose shape is not known (a
//! stroke, known only by its bounds, such as a river's bank; a symbol without a definition) leaves
//! the fill out of the cut instead, reported.
//!
//! **What is reported** (AGENTS.md rule 15). Where an overlap runs to the end of an arm the reach
//! cut (a merge shallower than the reach allows), the rest stays a seam: [`Notice::JunctionSeam`].
//! So does a junction whose patch is left out for something drawn between, where the casing then
//! crosses the lower fill beside that thing (not where it covers the whole join), and one whose
//! dash cut leaves a fill out for an item of unknown shape (a stroke, such as a river's bank). A
//! junction whose roads do not lie on it (a map mid-edit; reading a map checks the network), with
//! more than `doc`'s `MAX_ARMS` arms, whose arms pass [`MAX_JOIN_VERTICES`] (points or vertices),
//! or whose arms `lines` refuses, is drawn unjoined (as its roads were before they were joined)
//! and reported the same way; a patch or a dash cut `geom` refuses is left out (that seam or those
//! dashes as unjoined), reported too. Where a patch lies over a faded road's fill (a road drawn
//! over a faded one below it: the patch is a block of full fill in it, or with both faded a darker
//! band) a faint seam remains: each build says so once ([`Notice::JunctionOpacity`]), counted only
//! where that patch is drawn. A faded road over an opaque one opens a mouth in it (D121, above)
//! and is not reported.
//!
//! **Bounds.** At most two booleans per composed group at a junction (its patch and its reverse
//! patch: at most 2 × `MAX_ARMS`) and, for its strip, a band per lower participant (`lines`,
//! charged by points and vertices), two growths (its casings, the dashes near them) and three more
//! (the strip, its dashes taken out, its union with the patch), one per patch left out (what its items leave showing) and one
//! per dashed road (its cut, and two per other road whose fill something drawn between may meet:
//! what that fill would cut, and that fill less the items), on at most `MAX_ARMS` arms and
//! [`MAX_JOIN_VERTICES`] vertices (an arm's points counted before `lines` builds it); steps, arms
//! and vertices are charged before the work. Every drawn item's bounds are worked out once per
//! layer, charged per vertex; the items between are tested by those bounds first, then by one
//! charged boolean with the patch itself, or with what a fill would cut of the dashes (a fill's or
//! glyph run's shape, a symbol's box as placed, a stroke's grown bounds). Canonical arithmetic
//! only: arm ends are rounded with `base::canon::to_grid`, booleans are `geom`'s integer ones, the
//! reach check compares integer squared distances. A road layer costs one scan of its objects
//! here, and only one whose roads name junctions more; a map without a junction, or whose joined
//! roads are all in one composed group and dashless, draws the list it drew before.
//!
//! **Status** (moved from the card). Not drawn: confluences, bridges, fillets; joins at a crossing
//! without a junction look joined only in a composed group, but a trail's dashes are cut by another
//! road's arm fill wherever it runs within the reach, a crossing without a junction there included;
//! a patch that something drawn between would cover is left out, not cut around it (reported only
//! where the casing then crosses the lower fill beside it); a dash cut is cut around such a thing
//! by its box, so dashes may show over a symbol's transparent corners; a dashed road's cut takes,
//! in one boolean, every dash meeting the bounds of all its junctions' fills (charged, so bounded,
//! but more than each junction's nearby dashes).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Arg, Explain, Message, Mu, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::junction::{MAX_ARMS, arms};
use fantasymapcraft_doc::layer::FULL_OPACITY;
use fantasymapcraft_doc::{CoreKind, CoreLayer, Line, LineShape, NodeKind, Payload};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean, grow};
use fantasymapcraft_lines::{Dash, LinesError};

use super::lines::{RouteShape, budget, route_style};
use super::plumbing::{Cx, Notes, grown, ring_bounds, steps, vertices};
use super::{Notice, Role};
use crate::list::{Defs, Item, Opacity, Paint, PathStyle};
use crate::{DeriveError, Work};

/// How far an arm reaches from its junction, in multiples of the widest casing (or fill) of the
/// roads drawn there.
pub const MAX_JOIN_REACH: f64 = 32.0;

/// The most vertices the arms of one junction may have, casings and fills together; past it the
/// junction is drawn unjoined and reported.
pub const MAX_JOIN_VERTICES: u64 = 1 << 12;

const Q: f64 = QUANTA_PER_MU as f64;

/// Why a junction is not drawn wholly joined.
#[derive(Clone, Debug)]
enum Seam {
    /// An overlap runs to the end of an arm the reach cut (its road goes on).
    Reach,
    /// The junction is not one, or a road's step does not lie on it.
    Broken,
    /// More than `MAX_ARMS` arms meet there.
    Arms,
    /// Its arms have more than [`MAX_JOIN_VERTICES`] points or vertices.
    Budget,
    /// Something is drawn between a lower road's fill and a casing where the patch would go, so
    /// the patch is left out (*v2.1*), and the casing crosses that fill beside it; or a dash cut
    /// had to leave a road's fill out for something between whose shape is not known.
    Between,
    /// `lines` or `geom` refused its arms, its patch or a cut: the refusal, in English.
    Refused(String),
}

impl Seam {
    fn reason(&self) -> String {
        match self {
            Seam::Reach => Message::new("two of its roads overlap at so shallow an angle that the overlap runs past the join's reach").english(),
            Seam::Broken => Message::new("it is not a junction its roads' steps lie on, so it is drawn unjoined").english(),
            Seam::Arms => Message::new("more than {max} roads meet there, so it is drawn unjoined").with("max", Arg::Literal(MAX_ARMS.to_string())).english(),
            Seam::Budget => Message::new("its roads are too detailed to join (more than {max} points), so it is drawn unjoined")
                .with("max", Arg::Literal(MAX_JOIN_VERTICES.to_string()))
                .english(),
            Seam::Between => {
                Message::new("something drawn between its roads lies over part of the join, so the roads there are not joined beside it").english()
            }
            Seam::Refused(reason) => reason.clone(),
        }
    }
}

/// Where the reach cut an arm (its road goes on), and half its widest band (quanta): an overlap
/// within that of the point runs past the arm.
#[derive(Clone, Copy, Debug)]
struct End {
    at: GridPoint,
    half: i64,
}

/// A participant of a junction: a member road drawn there, and its arms.
#[derive(Debug)]
struct Member {
    route: ObjectId,
    /// Some layer or group it is in, itself included, is below full opacity.
    translucent: bool,
    /// Its arms' casing and fill (each region's polygons).
    casing: Vec<Polygon>,
    fill: Vec<Polygon>,
    ends: Vec<End>,
    /// How far its casing shows past its fill on each side, in map units (0 when it does not).
    border_mu: f64,
    /// Its arms' points and fill width (map units), for the narrower fill a patch's strip keeps
    /// inside (#234), and whether it has dashes.
    points: Vec<GridPoint>,
    /// Whether those are a smooth road's curve, so drawn with its joints ([`bands`]).
    curved: bool,
    fill_mu: f64,
    dashed: bool,
}

/// The casing and fill along `points`, a stretch of a road, as `lines` draws the whole road's there:
/// with a smooth road's joints when `curved`.
fn bands(cx: &Cx<'_, '_>, points: &[GridPoint], curved: bool, style: &fantasymapcraft_lines::RouteStyle) -> Result<fantasymapcraft_lines::Route, LinesError> {
    let draw = if curved { fantasymapcraft_lines::flattened_route } else { fantasymapcraft_lines::route };
    draw(points, style, &cx.limits, &budget())
}

/// The participants of one junction, in the order they are drawn.
#[derive(Debug)]
struct Join {
    /// Where it is: every patch polygon kept contains it.
    at: GridPoint,
    members: Vec<Member>,
}

/// One other participant's arm fill that cuts a road's dashes at a junction, and its ends, past
/// which a dash still over it is a seam.
#[derive(Debug)]
struct CutBy {
    junction: ObjectId,
    route: ObjectId,
    fill: Vec<Polygon>,
    ends: Vec<End>,
}

/// A dashed road drawn with its dashes as `lines` laid them out, to be cut once its layer is
/// composed (*v2.2*, #197): the dashes' path in the list, the dashes, and what cuts them.
#[derive(Debug)]
struct Uncut {
    geom: Arc<MultiPolygon>,
    dashes: Vec<Dash>,
    by: Vec<CutBy>,
}

/// What a build has found of junctions: the current core layer's joins, roads built ahead and dash
/// cuts, and every layer's reports.
#[derive(Debug, Default)]
pub(super) struct State {
    joins: BTreeMap<ObjectId, Join>,
    /// Participants' roads, built when the joins were worked out and taken when they are drawn.
    routes: BTreeMap<ObjectId, Result<Arc<RouteShape>, LinesError>>,
    cuts: BTreeMap<ObjectId, Vec<CutBy>>,
    /// Dashed roads drawn with a cut to make, taken when the layer is composed.
    uncut: BTreeMap<ObjectId, Uncut>,
    /// Per layer: the junctions not drawn wholly joined, and the first one's reason.
    seams: BTreeMap<CoreKind, (BTreeSet<ObjectId>, String)>,
    /// Per layer: the junctions across composed groups not all at full opacity.
    faint: BTreeMap<CoreKind, BTreeSet<ObjectId>>,
}

impl State {
    fn seam(&mut self, layer: CoreKind, junction: ObjectId, why: &Seam) {
        let entry = self.seams.entry(layer).or_insert_with(|| (BTreeSet::new(), why.reason()));
        entry.0.insert(junction);
    }

    /// The road `id` as the joins built it, if they did (taken: each is drawn once).
    /// The route `id` is left out after all: no dash of it is cut.
    pub(super) fn forget(&mut self, id: ObjectId) {
        self.uncut.remove(&id);
    }

    pub(super) fn take_route(&mut self, id: ObjectId) -> Option<Result<Arc<RouteShape>, LinesError>> {
        self.routes.remove(&id)
    }

    /// What this build reports of junctions.
    pub(super) fn notices(&self) -> impl Iterator<Item = Notice> + '_ {
        let seams = self.seams.iter().map(|(&layer, (set, reason))| Notice::JunctionSeam { layer, count: steps(set.len()), reason: reason.clone() });
        seams.chain(self.faint.iter().map(|(&layer, set)| Notice::JunctionOpacity { layer, count: steps(set.len()) }))
    }
}

/// Road `steps`' stretch from step `from` (on `at`) forward or back along its steps, as far as
/// `reach` quanta along it (*v2.1*): its points after `at`, the last cut short on the grid when
/// the reach ends inside a segment; and whether it was (the road goes on past its end). One step
/// of work per step walked: at most the road's steps.
fn stretch(steps: &[GridPoint], from: usize, forward: bool, at: GridPoint, reach: f64, work: &mut Work<'_>) -> Result<(Vec<GridPoint>, bool), DeriveError> {
    let mut out = Vec::new();
    let (mut prev, mut left, mut k) = (at, reach, from);
    loop {
        let Some(next) = (if forward { k.checked_add(1) } else { k.checked_sub(1) }) else { return Ok((out, false)) };
        k = next;
        let Some(&p) = steps.get(k) else { return Ok((out, false)) };
        work.spend(1)?;
        let (dx, dy) = ((p.x - prev.x) as f64, (p.y - prev.y) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        if len.is_nan() || len <= 0.0 {
            continue;
        }
        if len <= left {
            left -= len;
            out.push(p);
            prev = p;
            continue;
        }
        let t = left / len;
        let (Some(x), Some(y)) = (to_grid(prev.x as f64 + dx * t), to_grid(prev.y as f64 + dy * t)) else { return Ok((out, true)) };
        let q = GridPoint::new(x, y);
        if q != prev {
            out.push(q);
        }
        return Ok((out, true));
    }
}

/// Works out the joins of core layer `core` before its objects are drawn: the participants of each
/// junction its roads name, their roads (built here, once) and arms, and the cuts of their dashes.
/// Nothing for a layer that takes no roads, or whose roads name no junction.
pub(super) fn prepare(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, core: &CoreLayer, work: &mut Work<'_>) -> Result<(), DeriveError> {
    let state = &mut notes.junctions;
    state.joins.clear();
    state.routes.clear();
    state.cuts.clear();
    state.uncut.clear();
    if !core.kind.takes_routes() {
        return Ok(());
    }
    // Each junction's drawn members, in the order they are drawn: (road, step, translucent).
    let mut tags: BTreeMap<ObjectId, Vec<(ObjectId, u32, bool)>> = BTreeMap::new();
    let mut hidden = BTreeSet::new();
    let mut faded = BTreeSet::new();
    for node in &core.nodes {
        work.spend(1)?;
        if !node.visible || node.opacity == 0 || node.parent.is_some_and(|p| hidden.contains(&p)) {
            hidden.insert(node.id);
            continue;
        }
        let translucent = node.opacity < FULL_OPACITY || node.parent.is_some_and(|p| faded.contains(&p));
        if translucent {
            faded.insert(node.id);
        }
        let NodeKind::Layer { objects } = &node.kind else { continue };
        for &id in objects {
            work.spend(1)?;
            if cx.leaves_out(id) {
                continue;
            }
            let Some(Payload::Line(line)) = cx.map.object(id).map(|o| o.payload()) else { continue };
            if !matches!(line.shape, LineShape::Route { .. }) {
                continue;
            }
            for t in &line.junctions {
                work.spend(1)?;
                if cx.leaves_out(t.node) {
                    continue;
                }
                tags.entry(t.node).or_default().push((id, t.step, translucent));
            }
        }
    }
    for (junction, members) in tags {
        // One road drawn at a junction looks as it did unjoined.
        if members.len() < 2 || !near(cx, junction, &members, work)? {
            continue;
        }
        if let Some(why) = join(cx, notes, work, junction, &members)? {
            notes.junctions.seam(core.kind, junction, &why);
        }
    }
    Ok(())
}

/// Whether what joining `members` at `junction` draws or cuts may meet the region (#337): its arms
/// reach `MAX_JOIN_REACH` times the widest band from it, and its patches and cuts lie on them. A
/// junction away from it is not worked out, so a tile reports only those near it.
fn near(cx: &Cx<'_, '_>, junction: ObjectId, members: &[(ObjectId, u32, bool)], work: &mut Work<'_>) -> Result<bool, DeriveError> {
    work.spend(steps(members.len()))?;
    // A broken one is said wherever it is.
    let Some(Payload::Junction(j)) = cx.map.object(junction).map(|o| o.payload()) else { return Ok(true) };
    let width = |&(route, ..): &(ObjectId, u32, bool)| match &line_of(cx, route)?.shape {
        LineShape::Route { style, .. } => Some(style.casing_mu.max(style.fill_mu)),
        _ => None,
    };
    let widest = members.iter().filter_map(width).fold(0.0, f64::max);
    let reach = ((MAX_JOIN_REACH + 2.0) * widest * Q).ceil() as i64;
    Ok(cx.may_show(&grown(GridRect::new(j.at, j.at), reach.saturating_add(16))))
}

/// The line of road `id`, if it is one.
fn line_of<'m>(cx: &Cx<'m, '_>, id: ObjectId) -> Option<&'m Line> {
    match cx.map.object(id).map(|o| o.payload()) {
        Some(Payload::Line(line)) => Some(line),
        _ => None,
    }
}

/// Works out one junction's join: `Some` why it is drawn unjoined.
fn join(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    junction: ObjectId,
    members: &[(ObjectId, u32, bool)],
) -> Result<Option<Seam>, DeriveError> {
    let Some(Payload::Junction(j)) = cx.map.object(junction).map(|o| o.payload()) else { return Ok(Some(Seam::Broken)) };
    let at = j.at;
    let mut arm_count = 0u64;
    for &(route, step, _) in members {
        let Some(line) = line_of(cx, route) else { return Ok(Some(Seam::Broken)) };
        if usize::try_from(step).ok().and_then(|s| line.steps.get(s)) != Some(&at) {
            return Ok(Some(Seam::Broken));
        }
        arm_count = arm_count.saturating_add(arms(step, line.steps.len()));
    }
    if arm_count > MAX_ARMS {
        return Ok(Some(Seam::Arms));
    }
    // The members `lines` builds: the participants.
    let mut drawn = Vec::with_capacity(members.len());
    for &(route, step, translucent) in members {
        let Some(line) = line_of(cx, route) else { continue };
        let LineShape::Route { style, .. } = &line.shape else { continue };
        if let std::collections::btree_map::Entry::Vacant(slot) = notes.junctions.routes.entry(route) {
            work.spend(steps(line.steps.len()))?;
            match super::lines::ask_line(work, line) {
                // Its roads are asked for again one by one, and left out where they do not fit.
                Err(e) if work.leaves_out(&e) => return Ok(None),
                asked => asked?,
            }
            slot.insert(super::lines::route(cx, line, style));
        }
        if notes.junctions.routes.get(&route).is_some_and(Result::is_ok) {
            drawn.push((route, step, translucent, line, *style));
        }
    }
    if drawn.len() < 2 {
        return Ok(None);
    }
    let widest = drawn.iter().map(|d| d.4.casing_mu.max(d.4.fill_mu)).fold(0.0, f64::max);
    // Trails alone: no fill for a dash to stay off, no casing to cross one.
    if widest.is_nan() || widest <= 0.0 {
        return Ok(None);
    }
    let reach = MAX_JOIN_REACH * widest * Q;
    let mut parts = Vec::with_capacity(drawn.len());
    // The arms' vertices, and before they are built their points (each makes at least one).
    let (mut total, mut points_total) = (0u64, 0u64);
    for &(route, step, translucent, line, style) in &drawn {
        let Ok(s) = usize::try_from(step) else { return Ok(Some(Seam::Broken)) };
        let half = ((style.casing_mu.max(style.fill_mu) * Q / 2.0).ceil() as i64).max(1);
        let spans = match super::lines::route_spans(line, &cx.limits, &budget()) {
            Ok(s) => s,
            Err(e) => return Ok(Some(Seam::Refused(e.message().english()))),
        };
        let flat_index = spans.iter().take(s).map(|p| p.len() - 1).sum();
        let flat: Vec<_> = spans.iter().enumerate().flat_map(|(i, p)| p.iter().skip(usize::from(i != 0)).copied()).collect();
        let (back, back_cut) = stretch(&flat, flat_index, false, at, reach, work)?;
        let (ahead, ahead_cut) = stretch(&flat, flat_index, true, at, reach, work)?;
        // An end only where the reach cut the arm: past it the road goes on.
        let ends: Vec<End> = [(back_cut, &back), (ahead_cut, &ahead)]
            .into_iter()
            .filter(|(cut, _)| *cut)
            .map(|(_, arm)| End { at: arm.last().copied().unwrap_or(at), half })
            .collect();
        if back.is_empty() && ahead.is_empty() {
            continue;
        }
        let mut points = Vec::with_capacity(back.len().saturating_add(ahead.len()).saturating_add(1));
        points.extend(back.iter().rev());
        points.push(at);
        points.extend(ahead);
        points_total = points_total.saturating_add(steps(points.len()));
        if points_total > MAX_JOIN_VERTICES {
            return Ok(Some(Seam::Budget));
        }
        let curved = super::lines::route_smooth(line) && line.steps.len() > 2;
        let arm_style = fantasymapcraft_lines::RouteStyle { dash: None, ..route_style(&style) };
        work.spend(steps(points.len()))?;
        let arm = match bands(cx, &points, curved, &arm_style) {
            Ok(a) => a,
            Err(e) => return Ok(Some(Seam::Refused(e.message().english()))),
        };
        total = total.saturating_add(vertices(&arm.casing)).saturating_add(vertices(&arm.fill));
        if total > MAX_JOIN_VERTICES {
            return Ok(Some(Seam::Budget));
        }
        work.spend(vertices(&arm.casing).saturating_add(vertices(&arm.fill)))?;
        let border_mu = ((style.casing_mu - style.fill_mu) / 2.0).max(0.0);
        let (casing, fill) = (arm.casing.polygons().to_vec(), arm.fill.polygons().to_vec());
        let member = Member { route, translucent, casing, fill, ends, border_mu, points, curved, fill_mu: style.fill_mu, dashed: style.dash.is_some() };
        parts.push((member, style.dash.is_some()));
    }
    // Each dashed participant's dashes are cut by the other participants' arm fills.
    for (m, dashed) in &parts {
        if !dashed {
            continue;
        }
        let by = parts.iter().filter(|(o, _)| o.route != m.route && !o.fill.is_empty()).map(|(o, _)| CutBy {
            junction,
            route: o.route,
            fill: o.fill.clone(),
            ends: o.ends.clone(),
        });
        notes.junctions.cuts.entry(m.route).or_default().extend(by);
    }
    notes.junctions.joins.insert(junction, Join { at, members: parts.into_iter().map(|(m, _)| m).collect() });
    Ok(None)
}

/// Whether any vertex of `polygons` lies within an end's half width of it.
fn reaches(polygons: &[Polygon], end: &End) -> bool {
    let r = i128::from(end.half.saturating_add(2));
    let near = grown(GridRect::new(end.at, end.at), end.half.saturating_add(2));
    polygons.iter().filter(|p| p.outer().bounds().intersects(&near)).flat_map(|p| p.rings()).flat_map(|r| r.points()).any(|v| {
        let (dx, dy) = (i128::from(v.x) - i128::from(end.at.x), i128::from(v.y) - i128::from(end.at.y));
        dx * dx + dy * dy <= r * r
    })
}

/// Road `id`'s dashes as `lines` laid them out, as drawn in the list; a road with a cut to make at
/// its junctions is noted, to be cut once its layer is composed and what lies between is known
/// (*v2.2*, #197: see [`cut_dashes`]).
pub(super) fn dashes(notes: &mut Notes<'_>, id: ObjectId, dashes: &[Dash]) -> Arc<MultiPolygon> {
    let geom = Arc::new(MultiPolygon::new(dashes.iter().flat_map(|d| d.region.polygons().to_vec())));
    if let Some(by) = notes.junctions.cuts.remove(&id)
        && !by.is_empty()
        && !geom.is_empty()
    {
        notes.junctions.uncut.insert(id, Uncut { geom: Arc::clone(&geom), dashes: dashes.to_vec(), by });
    }
    geom
}

/// Where a participant's groups are in a core layer's items.
struct Found {
    /// Its first group's place in drawing order (its casing, when it has one).
    order: u64,
    /// Its last group's place (its fill, when it has one).
    last: u64,
    /// The indices down to the composed group holding its first group.
    path: Vec<usize>,
    index: usize,
    /// The same for its last group (its fill and dashes).
    last_path: Vec<usize>,
    last_index: usize,
}

/// What a core layer draws, in drawing order: each item that draws (a path, a glyph run or a
/// symbol), with the object whose group holds it and the bounds of what it may cover, worked out
/// once while listing (`None`: a symbol without a definition, which counts as meeting anything).
struct Drawn<'a> {
    order: u64,
    object: Option<ObjectId>,
    item: &'a Item,
    bounds: Option<GridRect>,
}

/// What `find` gathers: the place reached in drawing order, where each wanted road's groups are,
/// and everything drawn.
#[derive(Default)]
struct Listing<'a> {
    order: u64,
    found: BTreeMap<ObjectId, Found>,
    drawn: Vec<Drawn<'a>>,
}

/// Finds the groups of each road of `wanted` in `items`, depth first (drawing order), and lists
/// everything drawn.
fn find<'a>(
    defs: &Defs,
    items: &'a [Item],
    wanted: &BTreeSet<ObjectId>,
    path: &mut Vec<usize>,
    out: &mut Listing<'a>,
    work: &mut Work<'_>,
) -> Result<(), DeriveError> {
    for (index, item) in items.iter().enumerate() {
        work.spend(1)?;
        out.order = out.order.saturating_add(1);
        let order = out.order;
        match item {
            Item::Group { object: Some(o), .. } => {
                if wanted.contains(o) {
                    out.found
                        .entry(*o)
                        .and_modify(|f| {
                            f.last = order;
                            f.last_path.clone_from(path);
                            f.last_index = index;
                        })
                        .or_insert_with(|| Found { order, last: order, path: path.clone(), index, last_path: path.clone(), last_index: index });
                }
                list(defs, item, Some(*o), order, &mut out.drawn, work)?;
            }
            Item::Group { object: None, items: inner, .. } => {
                path.push(index);
                find(defs, inner, wanted, path, out, work)?;
                path.pop();
            }
            _ => list(defs, item, None, order, &mut out.drawn, work)?,
        }
    }
    Ok(())
}

/// Lists `item`'s drawing items (all of a group's, at its place `order`) with their bounds: a fill's
/// or glyph run's, a stroke's grown by half its width, a symbol's box's (grown by half its line, as
/// `render` culls it). Charged per vertex read; an item without geometry draws nothing and is left
/// out.
fn list<'a>(defs: &Defs, item: &'a Item, object: Option<ObjectId>, order: u64, drawn: &mut Vec<Drawn<'a>>, work: &mut Work<'_>) -> Result<(), DeriveError> {
    let bounds = match item {
        // Within the symbol they are the ground of, which is listed.
        Item::Group { .. } if item.clips_as_one() => return Ok(()),
        Item::Group { object: inner, items, .. } => {
            for i in items {
                work.spend(1)?;
                list(defs, i, inner.or(object), order, drawn, work)?;
            }
            return Ok(());
        }
        Item::Path { geom, style, .. } => {
            work.spend(vertices(geom))?;
            let Some(b) = ring_bounds(geom) else { return Ok(()) };
            match style {
                PathStyle::Fill => Some(b),
                PathStyle::Stroke { width } => Some(grown(b, width.0.saturating_add(1) / 2 + 1)),
                // A pixel wide at any scale: drawn over by a quantum at least, its shape not known.
                PathStyle::Hairline => Some(grown(b, 1)),
            }
        }
        Item::Glyphs { run } => {
            work.spend(vertices(run.ink()))?;
            let Some(b) = ring_bounds(run.ink()) else { return Ok(()) };
            Some(b)
        }
        Item::Instance { symbol, xform, paints } => {
            work.spend(1)?;
            defs.symbol(*symbol).map(|def| super::instances::bounds(&xform.get(), def.size(), paints.line_width().0 as f64 / 2.0))
        }
    };
    drawn.push(Drawn { order, object, item, bounds });
    Ok(())
}

/// The polygon of `corners` rounded to the grid, if it is one.
fn quad(cx: &Cx<'_, '_>, corners: [(f64, f64); 4]) -> Option<MultiPolygon> {
    let mut points = Vec::with_capacity(4);
    for (x, y) in corners {
        points.push(GridPoint::new(to_grid(x)?, to_grid(y)?));
    }
    Ring::new(points, &cx.limits).ok().map(|r| MultiPolygon::new([Polygon::new(r, [])]))
}

/// What drawn item `d` draws over `region` (its bounds `rb`).
enum Meet {
    /// Nothing.
    Clear,
    /// Something, within this shape: a fill's or glyph run's shape, a symbol's box as placed (grown
    /// by half its line).
    Shape(Arc<MultiPolygon>),
    /// Something whose shape is not known: a stroke (only its grown bounds are, which can be far
    /// wider than its line: a river's bank across the whole join), a symbol without a definition,
    /// a box that is not a polygon, a refused intersection.
    Unknown,
}

/// Whether drawn item `d` draws anything over `region` (its bounds `rb`): by bounds first, then
/// by one `geom` intersection of its shape with `region` itself (see [`Meet`]).
fn meet(cx: &Cx<'_, '_>, defs: &Defs, d: &Drawn<'_>, region: &MultiPolygon, rb: GridRect, work: &mut Work<'_>) -> Result<Meet, DeriveError> {
    work.spend(1)?;
    let Some(b) = d.bounds else { return Ok(Meet::Unknown) };
    if !b.intersects(&rb) {
        return Ok(Meet::Clear);
    }
    let shape = match d.item {
        Item::Path { geom, style: PathStyle::Fill, .. } => Some(Arc::clone(geom)),
        Item::Glyphs { run } => Some(Arc::clone(run.ink())),
        Item::Instance { symbol, xform, paints } => match defs.symbol(*symbol) {
            Some(def) => quad(cx, super::instances::corners(&xform.get(), def.size(), paints.line_width().0 as f64 / 2.0)).map(Arc::new),
            None => None,
        },
        Item::Path { style: PathStyle::Stroke { .. } | PathStyle::Hairline, .. } => {
            let (lo, hi) = (b.min(), b.max());
            quad(cx, [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|(x, y)| (x as f64, y as f64))).map(Arc::new)
        }
        Item::Group { .. } => None,
    };
    let Some(shape) = shape else { return Ok(Meet::Unknown) };
    work.spend(vertices(&shape).saturating_add(vertices(region)))?;
    let stroke = matches!(d.item, Item::Path { style: PathStyle::Stroke { .. } | PathStyle::Hairline, .. });
    Ok(match boolean(&shape, region, BoolOp::Intersection, &cx.limits, &BooleanBudget::default()) {
        Ok(r) if r.is_empty() => Meet::Clear,
        // A stroke's bounds may meet the region where its line does not: never taken out of it.
        Ok(_) if stroke => Meet::Unknown,
        Ok(_) => Meet::Shape(shape),
        Err(_) => Meet::Unknown,
    })
}

/// What the items of `window` that meet `region` cover of it: `Ok(None)` when none meets it, else
/// their shapes (`None` when one's shape is not known). The window is charged an item at a time;
/// the junction's own roads (`members`) are skipped.
fn covering(
    cx: &Cx<'_, '_>,
    defs: &Defs,
    window: &[Drawn<'_>],
    members: &BTreeSet<ObjectId>,
    region: &MultiPolygon,
    work: &mut Work<'_>,
) -> Result<Option<Option<Vec<Arc<MultiPolygon>>>>, DeriveError> {
    let Some(rb) = ring_bounds(region) else { return Ok(None) };
    work.spend(steps(window.len()))?;
    let (mut met, mut shapes) = (false, Some(Vec::new()));
    for d in window {
        if d.object.is_some_and(|o| members.contains(&o)) {
            continue;
        }
        match meet(cx, defs, d, region, rb, work)? {
            Meet::Clear => {}
            Meet::Shape(shape) => {
                met = true;
                if let Some(s) = &mut shapes {
                    s.push(shape);
                }
            }
            Meet::Unknown => {
                met = true;
                shapes = None;
            }
        }
    }
    Ok(met.then_some(shapes))
}

/// `region` less `shapes` (one charged boolean): `None` when `geom` refuses it.
fn less(cx: &Cx<'_, '_>, region: &MultiPolygon, shapes: &[Arc<MultiPolygon>], work: &mut Work<'_>) -> Result<Option<MultiPolygon>, DeriveError> {
    let shapes = MultiPolygon::new(shapes.iter().flat_map(|s| s.polygons().iter().cloned()));
    work.spend(vertices(region).saturating_add(vertices(&shapes)))?;
    Ok(boolean(region, &shapes, BoolOp::Difference, &cx.limits, &BooleanBudget::default()).ok())
}

/// Whether `p` lies inside `polygon` (even-odd over its rings, exact on the grid; a point on an
/// edge may count either way).
fn contains(polygon: &Polygon, p: GridPoint) -> bool {
    let mut inside = false;
    for ring in polygon.rings() {
        for (a, b) in ring.edges() {
            if (a.y > p.y) == (b.y > p.y) {
                continue;
            }
            let cross = (i128::from(b.x) - i128::from(a.x)) * (i128::from(p.y) - i128::from(a.y))
                - (i128::from(p.x) - i128::from(a.x)) * (i128::from(b.y) - i128::from(a.y));
            if (cross > 0) == (b.y > a.y) {
                inside = !inside;
            }
        }
    }
    inside
}

/// The composed group at `path` in `items`.
fn container<'a>(items: &'a mut Vec<Item>, path: &[usize]) -> Option<&'a mut Vec<Item>> {
    let Some((&first, rest)) = path.split_first() else { return Some(items) };
    match items.get_mut(first)? {
        Item::Group { items, .. } => container(items, rest),
        _ => None,
    }
}

/// One composed group at a junction: its participants (`side`), the other groups' participants
/// whose fills are drawn before its last casing (`under`) and the faded ones whose fills are drawn
/// after it (`over`), and that casing (`host`).
struct Group<'a> {
    junction: ObjectId,
    /// The dashes of the layer's dashed participants as drawn, before their cuts.
    dashes: &'a BTreeMap<ObjectId, Arc<MultiPolygon>>,
    join: &'a Join,
    side: Vec<&'a (&'a Member, &'a Found)>,
    under: Vec<&'a (&'a Member, &'a Found)>,
    over: Vec<&'a (&'a Member, &'a Found)>,
    host: &'a Found,
}

/// What a patch's strip keeps clear of, as a fraction of the border it reaches: the edge of the
/// lower fill and the lower roads' dashes (#234).
const STRIP_INSET: f64 = 0.25;

/// The strip a group's patch reaches past its casings, under the lower fills it continues (#234):
/// (the casings grown by their border) ∩ (the lower arm fills narrowed by [`STRIP_INSET`] of that
/// border on each side) − (the lower roads' dashes grown by as much). Its edges then lie inside
/// the lower fills, clear of their anti-aliased edges and of their dashes, in that fill's colour,
/// so it changes nothing drawn; the casing's anti-aliased edge, which the patch's own edge used to
/// lie on (a hairline seam), is covered. `None` when there is no strip: a lower fill is faded (the
/// patch would widen the block reported there), the casings show no border, the lower fills are
/// too narrow, or a lower road's dashes are not known here. The inner `Err` is `geom`'s refusal.
fn strip(cx: &Cx<'_, '_>, group: &Group<'_>, casings: &MultiPolygon, work: &mut Work<'_>) -> Result<Option<Result<MultiPolygon, GeomError>>, DeriveError> {
    let Group { side, under, dashes, .. } = group;
    let border = side.iter().map(|(m, _)| m.border_mu).fold(0.0, f64::max);
    if border <= 0.0 || under.iter().any(|(m, _)| m.translucent || (m.dashed && !dashes.contains_key(&m.route))) {
        return Ok(None);
    }
    let inset = border * STRIP_INSET;
    let mut inner = Vec::new();
    for (m, _) in under {
        let width = m.fill_mu - 2.0 * inset;
        if width < fantasymapcraft_lines::route::MIN_WIDTH_MU {
            continue;
        }
        work.spend(steps(m.points.len()))?;
        let style = fantasymapcraft_lines::RouteStyle { casing: Mu(0.0), fill: Mu(width), dash: None };
        match bands(cx, &m.points, m.curved, &style) {
            Ok(r) => {
                work.spend(vertices(&r.fill))?;
                inner.extend(r.fill.polygons().iter().cloned());
            }
            Err(_) => return Ok(None),
        }
    }
    let inner = MultiPolygon::new(inner);
    if inner.is_empty() {
        return Ok(None);
    }
    let limits = &cx.limits;
    let budget = BooleanBudget::default();
    let tolerance = |by: f64| Mu((by / 8.0).max(1.0 / Q));
    let grown = match grow(casings, Mu(border), tolerance(border), limits, &budget) {
        Ok(g) => g,
        Err(e) => return Ok(Some(Err(e))),
    };
    work.spend(vertices(&grown))?;
    let reach = match ring_bounds(&grown) {
        Some(b) => b,
        None => return Ok(None),
    };
    let strip = match boolean(&inner, &grown, BoolOp::Intersection, limits, &budget) {
        Ok(s) => s,
        Err(e) => return Ok(Some(Err(e))),
    };
    work.spend(vertices(&strip))?;
    // Only the dashes the strip could reach, grown clear.
    let near = MultiPolygon::new(
        under
            .iter()
            .filter_map(|(m, _)| dashes.get(&m.route))
            .flat_map(|d| d.polygons().iter().filter(|p| p.outer().bounds().intersects(&reach)).cloned().collect::<Vec<_>>()),
    );
    if strip.is_empty() || near.is_empty() {
        return Ok(Some(Ok(strip)));
    }
    work.spend(vertices(&near))?;
    let clear = match grow(&near, Mu(inset), tolerance(inset), limits, &budget) {
        Ok(c) => c,
        Err(e) => return Ok(Some(Err(e))),
    };
    work.spend(vertices(&clear))?;
    Ok(Some(boolean(&strip, &clear, BoolOp::Difference, limits, &budget)))
}

/// The patch of one composed group at a junction (see the [module](self) docs): `under`'s arm
/// fills ∩ `side`'s arm casings, only its polygons at the junction, `None` when there is nothing to
/// patch, `geom` refuses it, something drawn between lies over it (each reported), or it lies
/// outside the list's region.
fn group_patch(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    layer: CoreKind,
    group: &Group<'_>,
    drawn: &[Drawn<'_>],
    work: &mut Work<'_>,
) -> Result<Option<MultiPolygon>, DeriveError> {
    let Group { junction, join, side, under, host, .. } = group;
    let junction = *junction;
    let casings = MultiPolygon::new(side.iter().flat_map(|(m, _)| m.casing.iter().cloned()));
    let fills = MultiPolygon::new(under.iter().flat_map(|(m, _)| m.fill.iter().cloned()));
    if casings.is_empty() || fills.is_empty() {
        return Ok(None);
    }
    work.spend(vertices(&casings).saturating_add(vertices(&fills)))?;
    // #234: the overlap, with the strip it reaches past the casings under the fill it continues.
    let strip = strip(cx, group, &casings, work)?;
    let region = boolean(&fills, &casings, BoolOp::Intersection, &cx.limits, &BooleanBudget::default()).and_then(|exact| match strip {
        Some(Ok(strip)) if !strip.is_empty() => boolean(&exact, &strip, BoolOp::Union, &cx.limits, &BooleanBudget::default()),
        Some(Err(e)) => Err(e),
        _ => Ok(exact),
    });
    let region = match region {
        Ok(r) => r,
        Err(e) => {
            notes.junctions.seam(layer, junction, &Seam::Refused(e.message().english()));
            return Ok(None);
        }
    };
    // Only the polygons at the junction: elsewhere along the arms (a road that crosses another
    // again within the reach, with no junction there) the roads stay unjoined.
    work.spend(vertices(&region))?;
    let region = MultiPolygon::new(region.polygons().iter().filter(|p| contains(p, join.at)).cloned());
    if region.is_empty() {
        return Ok(None);
    }
    let ends: Vec<&End> =
        side.iter().chain(under.iter()).filter(|(m, _)| !m.casing.is_empty() || !m.fill.is_empty()).flat_map(|(m, _)| m.ends.iter()).collect();
    work.spend(steps(ends.len()).saturating_mul(vertices(&region)))?;
    if ends.iter().any(|e| reaches(region.polygons(), e)) {
        notes.junctions.seam(layer, junction, &Seam::Reach);
    }
    let Some(rb) = ring_bounds(&region) else { return Ok(None) };
    // *v2.1*: anything drawn after the lower fills and before this group's casing that the patch
    // would cover leaves the patch out, rather than paint road over it. That is a seam only where
    // the casing then crosses a lower fill those items leave showing (*v2.2*, #197's round).
    let lo = under.iter().map(|(_, f)| f.last).min().unwrap_or(host.order);
    let members: BTreeSet<ObjectId> = join.members.iter().map(|m| m.route).collect();
    let first = drawn.partition_point(|d| d.order <= lo);
    let rest = drawn.get(first..).unwrap_or_default();
    let window = rest.get(..rest.partition_point(|d| d.order < host.order)).unwrap_or_default();
    if let Some(shapes) = covering(cx, &notes.defs, window, &members, &region, work)? {
        let shows = match shapes {
            Some(shapes) => less(cx, &region, &shapes, work)?.is_none_or(|r| !r.is_empty()),
            None => true,
        };
        if shows {
            notes.junctions.seam(layer, junction, &Seam::Between);
        }
        return Ok(None);
    }
    Ok(rb.intersects(&cx.region).then_some(region))
}

/// The reverse patch of one composed group at a junction (*v2.2*, #196): `over`'s arm fills ∩
/// `side`'s arm casings, only its polygons at the junction, drawn with the group's patch right
/// after its last casing, so a faded road's fill over it shows the fill colour, not the casing.
/// `None` when there is nothing to patch, `geom` refuses it (reported) or it lies outside the
/// list's region. It is drawn below everything after that casing, so nothing between can be
/// painted over.
fn reverse_patch(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, layer: CoreKind, group: &Group<'_>, work: &mut Work<'_>) -> Result<Option<MultiPolygon>, DeriveError> {
    let Group { junction, join, side, over, .. } = group;
    let casings = MultiPolygon::new(side.iter().flat_map(|(m, _)| m.casing.iter().cloned()));
    let fills = MultiPolygon::new(over.iter().flat_map(|(m, _)| m.fill.iter().cloned()));
    if casings.is_empty() || fills.is_empty() {
        return Ok(None);
    }
    work.spend(vertices(&casings).saturating_add(vertices(&fills)))?;
    let region = match boolean(&fills, &casings, BoolOp::Intersection, &cx.limits, &BooleanBudget::default()) {
        Ok(r) => r,
        Err(e) => {
            notes.junctions.seam(layer, *junction, &Seam::Refused(e.message().english()));
            return Ok(None);
        }
    };
    work.spend(vertices(&region))?;
    let region = MultiPolygon::new(region.polygons().iter().filter(|p| contains(p, join.at)).cloned());
    let Some(rb) = ring_bounds(&region) else { return Ok(None) };
    let ends: Vec<&End> = side.iter().chain(over.iter()).filter(|(m, _)| !m.casing.is_empty() || !m.fill.is_empty()).flat_map(|(m, _)| m.ends.iter()).collect();
    work.spend(steps(ends.len()).saturating_mul(vertices(&region)))?;
    if ends.iter().any(|e| reaches(region.polygons(), e)) {
        notes.junctions.seam(layer, *junction, &Seam::Reach);
    }
    Ok(rb.intersects(&cx.region).then_some(region))
}

/// Adds a patch, `region`, to `out` in the colours of the `fills` it goes on: whole in the lowest one's, and over that its
/// part on each higher one that is of another colour, as the fills themselves lie.
fn coloured(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    layer: CoreKind,
    region: MultiPolygon,
    fills: &[&(&Member, &Found)],
    out: &mut Vec<(MultiPolygon, ObjectId)>,
    work: &mut Work<'_>,
) -> Result<(), DeriveError> {
    let mut fills: Vec<&Member> = {
        let mut by_place: Vec<_> = fills.iter().map(|(m, g)| (g.last, *m)).collect();
        by_place.sort_by_key(|(at, _)| *at);
        by_place.into_iter().map(|(_, m)| m).collect()
    };
    let paint = |notes: &mut Notes<'_>, m: &Member| notes.colours.line(cx.map, m.route, layer, Role::Fill);
    let colours: Vec<_> = fills.iter().map(|m| paint(notes, m)).collect();
    if colours.windows(2).all(|w| w[0] == w[1]) {
        fills.truncate(1);
    }
    let Some((lowest, higher)) = fills.split_first() else { return Ok(()) };
    let mut over = Vec::with_capacity(higher.len());
    for m in higher {
        let fill = MultiPolygon::new(m.fill.iter().cloned());
        work.spend(vertices(&region).saturating_add(vertices(&fill)))?;
        // One `geom` refuses stays in the colour below it.
        if let Ok(part) = boolean(&region, &fill, BoolOp::Intersection, &cx.limits, &BooleanBudget::default())
            && !part.is_empty()
        {
            over.push((part, m.route));
        }
    }
    out.push((region, lowest.route));
    out.extend(over);
    Ok(())
}

/// A composed core layer as `patch` reads it: its joins, where their roads' groups are, and
/// everything drawn.
struct Composed<'a> {
    joins: &'a BTreeMap<ObjectId, Join>,
    found: &'a BTreeMap<ObjectId, Found>,
    drawn: &'a [Drawn<'a>],
}

/// A dashed road's dashes as cut: the group holding them (its path and index), their path's
/// geometry as drawn uncut, and the cut.
struct DashEdit {
    /// The group's place in drawing order.
    order: u64,
    path: Vec<usize>,
    index: usize,
    geom: Arc<MultiPolygon>,
    cut: MultiPolygon,
}

/// Cuts the dashes of the roads in `uncut` by the other participants' arm fills at their
/// junctions, once the layer is composed (see the [module](self) docs). A fill drawn before the
/// dashes is left out of the cut when something drawn between them (not one of the junction's
/// roads) lies over what it would cut: the dashes are kept there, and the junction is reported
/// (*v2.2*, #197). Items are tested by their bounds against the fill's first; only when one may
/// meet it is the part of the dashes the fill would cut worked out (one charged boolean) and the
/// item tested against that. Then one charged difference per road, as before.
fn cut_dashes(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    layer: CoreKind,
    composed: &Composed<'_>,
    uncut: BTreeMap<ObjectId, Uncut>,
    work: &mut Work<'_>,
) -> Result<Vec<DashEdit>, DeriveError> {
    let Composed { joins, found, drawn } = composed;
    let mut edits = Vec::new();
    for (id, Uncut { geom, dashes, by }) in uncut {
        // Not in the list (out of the region): nothing to cut.
        let Some(at) = found.get(&id) else { continue };
        let all = MultiPolygon::new(by.iter().flat_map(|b| b.fill.iter().cloned()));
        let Some(bounds) = ring_bounds(&all) else { continue };
        work.spend(steps(dashes.len()))?;
        let (near, far): (Vec<Dash>, Vec<Dash>) = dashes.into_iter().partition(|d| ring_bounds(&d.region).is_some_and(|b| b.intersects(&bounds)));
        let near = MultiPolygon::new(near.into_iter().flat_map(|d| d.region.polygons().to_vec()));
        let mut kept: Vec<CutBy> = Vec::with_capacity(by.len());
        // With no dash near the fills, nothing is cut, and nothing between can matter.
        let by = if near.is_empty() {
            kept = by;
            Vec::new()
        } else {
            by
        };
        for b in by {
            let fill = MultiPolygon::new(b.fill.iter().cloned());
            let (Some(fb), Some(lower)) = (ring_bounds(&fill), found.get(&b.route)) else {
                kept.push(b);
                continue;
            };
            // Only what is drawn after the fill and before the dashes (none when the fill is drawn
            // after them: it covers them anyway).
            let members: BTreeSet<ObjectId> = joins.get(&b.junction).map(|j| j.members.iter().map(|m| m.route).collect()).unwrap_or_default();
            let first = drawn.partition_point(|d| d.order <= lower.last);
            let rest = drawn.get(first..).unwrap_or_default();
            let window = rest.get(..rest.partition_point(|d| d.order < at.last)).unwrap_or_default();
            work.spend(steps(window.len()))?;
            if !window.iter().any(|d| !d.object.is_some_and(|o| members.contains(&o)) && d.bounds.is_none_or(|db| db.intersects(&fb))) {
                kept.push(b);
                continue;
            }
            // What this fill would cut, and what lies over it between.
            work.spend(vertices(&near).saturating_add(vertices(&fill)))?;
            let cut = match boolean(&near, &fill, BoolOp::Intersection, &cx.limits, &BooleanBudget::default()) {
                Ok(r) => r,
                Err(e) => {
                    notes.junctions.seam(layer, b.junction, &Seam::Refused(e.message().english()));
                    kept.push(b);
                    continue;
                }
            };
            match covering(cx, &notes.defs, window, &members, &cut, work)? {
                // Nothing between lies over it: cut as before.
                None => kept.push(b),
                // The items' shapes are taken out of the fill, so the dashes run on over them and
                // stay off the road where it shows (*v2.2*, #197's round).
                Some(Some(shapes)) => match less(cx, &fill, &shapes, work)? {
                    Some(rest) => kept.push(CutBy { fill: rest.polygons().to_vec(), ..b }),
                    None => notes.junctions.seam(layer, b.junction, &Seam::Between),
                },
                // A shape not known: the fill is left out of the cut, and the dashes may cross the
                // road where it shows, so it is a seam.
                Some(None) => notes.junctions.seam(layer, b.junction, &Seam::Between),
            }
        }
        let mut out: Vec<Polygon> = far.into_iter().flat_map(|d| d.region.polygons().to_vec()).collect();
        let mut cut_made = false;
        let fills = MultiPolygon::new(kept.iter().flat_map(|b| b.fill.iter().cloned()));
        if near.is_empty() || fills.is_empty() {
            out.extend(near.polygons().iter().cloned());
        } else {
            work.spend(vertices(&near).saturating_add(vertices(&fills)))?;
            match boolean(&near, &fills, BoolOp::Difference, &cx.limits, &BooleanBudget::default()) {
                Ok(cut) => {
                    out.extend(cut.polygons().iter().cloned());
                    cut_made = true;
                }
                Err(e) => {
                    let why = Seam::Refused(e.message().english());
                    for b in &kept {
                        notes.junctions.seam(layer, b.junction, &why);
                    }
                    out.extend(near.polygons().iter().cloned());
                }
            }
        }
        let ends = kept.iter().flat_map(|b| b.ends.iter().map(move |e| (b.junction, e)));
        work.spend(steps(kept.iter().map(|b| b.ends.len()).sum::<usize>().saturating_mul(out.len())))?;
        for (junction, end) in ends {
            if reaches(&out, end) {
                notes.junctions.seam(layer, junction, &Seam::Reach);
            }
        }
        if cut_made {
            edits.push(DashEdit { order: at.last, path: at.last_path.clone(), index: at.last_index, geom, cut: MultiPolygon::new(out) });
        }
    }
    Ok(edits)
}

/// Draws the patches of core layer `layer`'s joins across composed groups into its composed
/// `items` (see the [module](self) docs), after its objects were drawn.
pub(super) fn patch(cx: &Cx<'_, '_>, notes: &mut Notes<'_>, layer: CoreKind, items: &mut Vec<Item>, work: &mut Work<'_>) -> Result<(), DeriveError> {
    let joins = std::mem::take(&mut notes.junctions.joins);
    let uncut = std::mem::take(&mut notes.junctions.uncut);
    let dashes: BTreeMap<ObjectId, Arc<MultiPolygon>> = uncut.iter().map(|(&id, u)| (id, Arc::clone(&u.geom))).collect();
    // Without a translucent participant every one is in the core layer's own composed group: only
    // dashes may need cutting.
    if uncut.is_empty() && !joins.values().any(|j| j.members.iter().any(|m| m.translucent)) {
        return Ok(());
    }
    let wanted: BTreeSet<ObjectId> = joins.values().flat_map(|j| j.members.iter().map(|m| m.route)).collect();
    let mut patches = Vec::new();
    let edits;
    // What is found borrows the items; the patches go in once it is done.
    {
        let mut listing = Listing::default();
        find(&notes.defs, items, &wanted, &mut Vec::new(), &mut listing, work)?;
        let Listing { found, drawn, .. } = listing;
        edits = cut_dashes(cx, notes, layer, &Composed { joins: &joins, found: &found, drawn: &drawn }, uncut, work)?;
        for (&junction, join) in &joins {
            let present: Vec<(&Member, &Found)> = join.members.iter().filter_map(|m| found.get(&m.route).map(|f| (m, f))).collect();
            let groups: BTreeSet<&[usize]> = present.iter().map(|(_, f)| f.path.as_slice()).collect();
            if groups.len() < 2 {
                continue;
            }
            // One patch per composed group with a casing drawn over another group's fill (*v2.2*,
            // #195): (those fills) ∩ (that group's arm casings), right after its last casing. The
            // lowest group has none under it; at most one boolean per group above it. With it, the
            // reverse patch (*v2.2*, #196): (the faded fills of other groups drawn after that
            // casing) ∩ (the same casings), so a faded road over it shows no casing through it.
            let mut done: BTreeSet<&[usize]> = BTreeSet::new();
            for &(_, f) in &present {
                if !done.insert(f.path.as_slice()) {
                    continue;
                }
                let side: Vec<&(&Member, &Found)> = present.iter().filter(|(_, g)| g.path == f.path).collect();
                let Some(&&(_, host)) = side.iter().filter(|(m, _)| !m.casing.is_empty()).max_by_key(|(_, g)| g.order) else { continue };
                // The other groups' fills drawn before this group's last casing: the ones it crosses.
                let under: Vec<&(&Member, &Found)> = present.iter().filter(|(m, g)| g.path != host.path && !m.fill.is_empty() && g.last < host.order).collect();
                // The faded fills of other groups drawn after it: its casings show through them.
                let over: Vec<&(&Member, &Found)> =
                    present.iter().filter(|(m, g)| g.path != host.path && !m.fill.is_empty() && m.translucent && g.last > host.order).collect();
                if under.is_empty() && over.is_empty() {
                    continue;
                }
                let group = Group { junction, dashes: &dashes, join, side, under, over, host };
                let patch = group_patch(cx, notes, layer, &group, &drawn, work)?;
                // A patch drawn over a faded road's fill is a block of full fill in it (or, both
                // faded, a darker band): that faint seam stays, said once per build.
                if patch.is_some() && group.under.iter().any(|(m, _)| m.translucent) {
                    notes.junctions.faint.entry(layer).or_default().insert(junction);
                }
                let reverse = reverse_patch(cx, notes, layer, &group, work)?;
                let mut regions = Vec::new();
                for (region, fills) in [(patch, &group.under), (reverse, &group.over)] {
                    if let Some(region) = region {
                        coloured(cx, notes, layer, region, fills, &mut regions, work)?;
                    }
                }
                if !regions.is_empty() {
                    patches.push((host.order, host.path.clone(), host.index, junction, regions));
                }
            }
        }
    }
    // The dash cuts and the patches, the last in drawing order first, so the places of those
    // before stay where they were found (a cut can remove its group, a patch adds one).
    enum Op {
        Cut(DashEdit),
        Patch(Vec<usize>, usize, ObjectId, Vec<(MultiPolygon, ObjectId)>),
    }
    let mut ops: Vec<(u64, Option<ObjectId>, Op)> = edits.into_iter().map(|e| (e.order, None, Op::Cut(e))).collect();
    ops.extend(patches.into_iter().map(|(order, path, index, junction, regions)| (order, Some(junction), Op::Patch(path, index, junction, regions))));
    ops.sort_by_key(|o| std::cmp::Reverse((o.0, o.1)));
    for (_, _, op) in ops {
        match op {
            Op::Cut(edit) => {
                let Some(group) = container(items, &edit.path) else { continue };
                let Some(Item::Group { items: inner, .. }) = group.get_mut(edit.index) else { continue };
                let Some(at) = inner.iter().position(|i| matches!(i, Item::Path { geom, .. } if Arc::ptr_eq(geom, &edit.geom))) else { continue };
                if !edit.cut.is_empty() {
                    if let Some(Item::Path { geom, .. }) = inner.get_mut(at) {
                        *geom = Arc::new(edit.cut);
                    }
                    continue;
                }
                inner.remove(at);
                // A trail with no dash left draws no group, as when the walk drew none.
                if inner.is_empty() {
                    group.remove(edit.index);
                }
            }
            Op::Patch(path, index, junction, regions) => {
                notes.count_items(steps(regions.len()).saturating_add(1), work)?;
                let mut joined = Vec::with_capacity(regions.len());
                for (region, road) in regions {
                    let fill = notes.colours.line(cx.map, road, layer, Role::Fill);
                    joined.push(Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(fill) });
                }
                let Some(group) = container(items, &path) else { continue };
                let item = Item::Group { layer, object: Some(junction), consequence: false, opacity: Opacity::OPAQUE, clip: None, items: joined };
                group.insert(index.saturating_add(1).min(group.len()), item);
            }
        }
    }
    Ok(())
}
