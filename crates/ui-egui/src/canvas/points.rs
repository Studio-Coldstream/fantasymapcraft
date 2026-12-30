//! Editing a selected road or river by its control points (D166 J6, R5 V6b):
//!
//! - **Handles** are drawn through the V2 canvas overlay ([`super::overlay`]), sized in screen
//!   points ([`overlay::HANDLE_PX`] circles for ordinary steps, [`overlay::JUNCTION_PX`] diamonds
//!   for road junctions) and hit within [`overlay::HIT_PX`] at any zoom.
//! - **Pointer**: dragging a handle previews the move in the overlay only (for a junction, every
//!   road meeting there moves together in the overlay) and commits one registered command on
//!   release (`route.edit` / `river.edit` move, or `junction.move` for a junction) — one undo
//!   step. Clicking a control segment inserts a point between its ends; clicking a handle gives it
//!   keyboard focus.
//!   A road's points are shown as it is selected, a river's once they are asked for (Edit points, `E`): one drawn with the brush
//!   has so many that they hide it.
//! - **Keyboard** (AGENTS.md rule 21): `E` (or `Enter` on a selected road/river's object node)
//!   enters point editing on Point 1 with real egui focus (`request_focus`). `Tab` / `Shift+Tab`
//!   move real focus between points (leaving after the last, no trap); `Home` / `End` jump to the
//!   first / last; arrow keys (`Shift` for 8×) nudge live in the overlay while held and commit one
//!   move on key release (matching the editor's held-arrow opacity nudge in `panels::layers`);
//!   `Insert` adds a point after the focused one; `Delete` (and `Backspace`) removes it; `Escape`
//!   cancels a live drag/nudge or leaves point editing back to the canvas. The view recentres on
//!   the focused point before these keys are read, so they act in view; only an `Insert` whose new
//!   point would land outside the visible canvas is refused, said once per hold (#613).
//! - **Leaving**: a tab, tool or map switch, or a deselect, drops the handles and any live drag or
//!   nudge without committing.

use std::collections::BTreeSet;

use egui::{Id, Pos2, Rect, Sense, Ui, UiBuilder};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::{Line, LineShape, Map, Payload};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_tools::interact::overlay::{Handle, HandleId, HandleKind, HandleState, Overlay, Shape, Style};

use super::overlay::{self, OnScreen};
use super::select::Select;
use super::{Canvas, Events, extent_mu};
use crate::i18n::{tr, trf};
use crate::panels::properties::mu_text;

/// Maximum focusable point widgets emitted per frame (bounded, matching `canvas::nodes::MAX_NODES`).
pub const MAX_POINT_NODES: usize = 200;
/// Keyboard nudge distance per arrow press, in screen points (Shift multiplies by 8).
const NUDGE_PT: f64 = 8.0;
/// Fallback extrapolation length in screen points when inserting after the last point.
const APPEND_PT: f64 = 24.0;

/// One committed point edit emitted by the canvas for the editor to run through a registered command.
#[derive(Clone, Debug, PartialEq)]
pub enum PointAction {
    /// Move step `index` of `object` (or `junction` via `junction.move` when `Some`) to `to` (map units). One `dragged` there joins
    /// the water it is let go beside, as a river drawn there; the arrow keys, whose steps are smaller than that reach, would never
    /// get away from it.
    Move { object: ObjectId, index: u32, junction: Option<ObjectId>, to: [f64; 2], dragged: bool },
    /// Insert a new step at `at` (before step `at`, or appended when `at == len`) at `pos` (map units).
    Insert { object: ObjectId, at: u32, pos: [f64; 2] },
    /// Delete step `index` of `object`.
    Delete { object: ObjectId, index: u32 },
}

/// One handle rendered on screen last frame, for tests and inspection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleInfo {
    pub id: HandleId,
    pub kind: HandleKind,
    pub at: GridPoint,
    /// Drawn bounding rectangle in screen points.
    pub drawn: Rect,
    /// Interactive / hit-target rectangle in screen points.
    pub hit: Rect,
    pub junction: Option<ObjectId>,
}

#[derive(Clone, Debug)]
struct Drag {
    object: ObjectId,
    index: u32,
    junction: Option<ObjectId>,
    original: GridPoint,
    current: [f64; 2],
    origin_screen: Pos2,
    view: ViewId,
    moved: bool,
}

#[derive(Clone, Debug)]
struct Nudge {
    object: ObjectId,
    index: u32,
    junction: Option<ObjectId>,
    original: GridPoint,
    current: [f64; 2],
    view: ViewId,
}

/// Interactive point-editing state on the canvas (see the [module](self) docs).
#[derive(Default)]
pub struct Points {
    drag: Option<Drag>,
    nudge: Option<Nudge>,
    hovered: Option<HandleId>,
    /// The point handle that held egui focus last frame.
    focused: Option<(ObjectId, u32)>,
    /// A point handle to give egui focus to on the next draw.
    focus_req: Option<(ObjectId, u32)>,
    /// Handles dismissed by a tab switch for `(object, selection_generation)`: stay dropped until
    /// selection changes or the user enters point editing again.
    dismissed: Option<(ObjectId, u64)>,
    /// The line whose points were asked for (Edit points, `E`), until it is left or another object is selected. A river shows
    /// its points only then: one drawn with the brush has so many that they hide it.
    editing: Option<ObjectId>,
    /// Whether they were asked for (`E`, Edit points), and not only one of them pressed: a road shows its own as it is selected.
    asked: bool,
    /// Handles drawn last frame, in screen points.
    last_handles: Vec<HandleInfo>,
    /// An out-of-view Insert refusal (#613) was said for the Insert key held now: said once a
    /// hold, latched until Insert is let go.
    told: bool,
}

/// What the pointer handler consumed this frame so Select does not run over it, plus the built
/// point overlay (if already constructed for hit testing) so `Canvas::show` builds it at most once
/// per frame.
#[derive(Default)]
pub(super) struct PointerUse {
    pub drag: bool,
    pub click: bool,
    pub overlay: Option<(ObjectId, u64, Overlay)>,
}

/// Stable egui widget id for point `index` of `object` under `canvas`.
pub(super) fn point_node_id(canvas: Id, object: ObjectId, index: u32) -> Id {
    canvas.with(("point handle", object.raw(), index))
}

fn handle_kind(junction: Option<ObjectId>) -> HandleKind {
    if junction.is_some() { HandleKind::Junction } else { HandleKind::Point }
}

/// Whether `id` itself or any layer, group or core layer holding it is locked.
/// Matches `tools`' `Net::locked`: an object in no layer is treated as locked.
pub(crate) fn is_object_locked(map: &Map, id: ObjectId) -> bool {
    if map.object(id).is_none_or(|o| o.locked()) {
        return true;
    }
    for core in map.layers() {
        for node in &core.nodes {
            if node.objects().contains(&id) {
                return core.is_locked(node.id);
            }
        }
    }
    true
}

/// Computes the subset of `line`'s junctions whose move is blocked by a lock on the junction or
/// any road meeting there, in at most one pass over `map.objects()` and one pass over
/// `map.layers()` per frame (skipped when `line` has no junctions).
fn locked_junctions(map: &Map, object: ObjectId, line: &Line) -> BTreeSet<ObjectId> {
    let candidates: BTreeSet<ObjectId> = line.junctions.iter().map(|t| t.node).collect();
    if candidates.is_empty() {
        return BTreeSet::new();
    }
    let mut locked = BTreeSet::new();
    for &jid in &candidates {
        if map.object(jid).is_none_or(|o| o.locked()) {
            locked.insert(jid);
        }
    }
    if locked.len() == candidates.len() {
        return locked;
    }

    // One pass over map objects: collect unlocked-flag roads touching still-unlocked junctions,
    // and mark junctions locked immediately when a touching road carries an object lock.
    let mut touching: Vec<(ObjectId, ObjectId)> = Vec::new();
    for other in map.objects().iter() {
        if other.id() == object {
            continue;
        }
        if let Payload::Line(l) = other.payload()
            && !l.junctions.is_empty()
        {
            for tag in &l.junctions {
                if candidates.contains(&tag.node) && !locked.contains(&tag.node) {
                    if other.locked() {
                        locked.insert(tag.node);
                    } else {
                        touching.push((other.id(), tag.node));
                    }
                }
            }
        }
    }

    // One pass over the layers to resolve layer/group/core locks for the remaining candidates and
    // touching roads; any object missing from all layers is treated as locked (matching Net::locked).
    let mut need: BTreeSet<ObjectId> = candidates.iter().copied().filter(|j| !locked.contains(j)).collect();
    for &(other_id, jid) in &touching {
        if !locked.contains(&jid) {
            need.insert(other_id);
        }
    }
    if need.is_empty() {
        return locked;
    }
    let mut layer_locked = BTreeSet::new();
    'layers: for core in map.layers() {
        for node in &core.nodes {
            let node_locked = core.is_locked(node.id);
            for &oid in node.objects() {
                if need.remove(&oid) {
                    if node_locked {
                        layer_locked.insert(oid);
                    }
                    if need.is_empty() {
                        break 'layers;
                    }
                }
            }
        }
    }
    layer_locked.extend(need);

    for &jid in &candidates {
        if layer_locked.contains(&jid) {
            locked.insert(jid);
        }
    }
    for (other_id, jid) in touching {
        if layer_locked.contains(&other_id) {
            locked.insert(jid);
        }
    }
    locked
}

/// Preview the same curve as the committed drawing, without moving its stored handles.
fn preview_ring(map: &Map, line: &Line, steps: Vec<GridPoint>) -> Vec<GridPoint> {
    if !fantasymapcraft_derive::build::route_smooth(line) {
        return steps;
    }
    let live = Line { steps: steps.clone(), ..line.clone() };
    match fantasymapcraft_derive::build::route_spans(&live, &map.meta().limits, &fantasymapcraft_derive::build::lines_budget()) {
        Ok(spans) => spans.into_iter().enumerate().flat_map(|(i, s)| s.into_iter().skip(usize::from(i != 0))).collect(),
        // A refused drag remains a control preview; the command reports the refusal on release.
        Err(_) => steps,
    }
}

fn mu(p: GridPoint) -> [f64; 2] {
    let (x, y) = p.to_mu();
    [x.0, y.0]
}

/// Accessible name for step `index` of `total`: `"Point 3 of 7"` or `"Junction, point 3 of 7"`.
pub fn point_name(index: usize, total: usize, is_junction: bool) -> String {
    let (i, n) = ((index + 1).to_string(), total.to_string());
    if is_junction { trf("Junction, point {i} of {n}", &[("i", &i), ("n", &n)]) } else { trf("Point {i} of {n}", &[("i", &i), ("n", &n)]) }
}

/// Projects `pos` onto screen segment `a`–`b` and returns the interpolated map point between
/// `a_mu` and `b_mu`.
fn project_on_segment(a_screen: Pos2, b_screen: Pos2, a_mu: [f64; 2], b_mu: [f64; 2], pos: Pos2) -> [f64; 2] {
    let ab = b_screen - a_screen;
    let t = if ab.length_sq() > 0.0 { f64::from(((pos - a_screen).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)) } else { 0.5 };
    [a_mu[0] + (b_mu[0] - a_mu[0]) * t, a_mu[1] + (b_mu[1] - a_mu[1]) * t]
}

/// Position for a keyboard `Insert` after step `index` of `steps`: midpoint to the next step, or
/// extrapolated past the last step inside `extent`.
fn insert_after_pos(steps: &[GridPoint], index: usize, scale: f64, extent: [f64; 4]) -> Option<(u32, [f64; 2])> {
    let a = mu(*steps.get(index)?);
    if let Some(&next) = steps.get(index + 1) {
        let b = mu(next);
        return Some(((index + 1) as u32, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]));
    }
    let prev = mu(*steps.get(index.checked_sub(1)?)?);
    let (dx, dy) = (a[0] - prev[0], a[1] - prev[1]);
    let len = (dx * dx + dy * dy).sqrt();
    let step = if scale.is_finite() && scale > 0.0 { (APPEND_PT / scale).min(len * 0.5).max(1.0) } else { 10.0 };
    let (ux, uy) = if len > 1e-6 { (dx / len, dy / len) } else { (1.0, 0.0) };
    let clamp = |p: [f64; 2]| [p[0].clamp(extent[0], extent[2]), p[1].clamp(extent[1], extent[3])];
    let mut pos = clamp([a[0] + ux * step, a[1] + uy * step]);
    if GridPoint::from_mu(Mu(pos[0]), Mu(pos[1])).ok() == steps.get(index).copied() {
        // Near the sheet's edge: try perpendicular, then inward along the segment.
        pos = clamp([a[0] - uy * step, a[1] + ux * step]);
        if GridPoint::from_mu(Mu(pos[0]), Mu(pos[1])).ok() == steps.get(index).copied() {
            pos = [(prev[0] + a[0]) * 0.5, (prev[1] + a[1]) * 0.5];
        }
    }
    Some((steps.len() as u32, pos))
}

/// Which step indices get focusable widgets: all when `total <= MAX_POINT_NODES`; when a point
/// has focus, a `MAX_POINT_NODES`-wide sliding window centred on it (clamped to `0..total`) so
/// `Tab` and `Shift+Tab` reach every point without emitting more than `MAX_POINT_NODES` widgets
/// per frame, while `Tab` past the last and `Shift+Tab` before the first still leave; when no
/// point has focus, the first half and last half so `Tab` enters at the first point and
/// `Shift+Tab` enters at the last.
fn widget_indices(total: usize, focus: Option<u32>) -> Vec<usize> {
    if total <= MAX_POINT_NODES {
        return (0..total).collect();
    }
    let Some(i) = focus else {
        let head = MAX_POINT_NODES / 2;
        let tail = MAX_POINT_NODES - head;
        return (0..head).chain((total - tail)..total).collect();
    };
    let center = (i as usize).min(total - 1);
    let start = center.saturating_sub(MAX_POINT_NODES / 2).min(total - MAX_POINT_NODES);
    (start..(start + MAX_POINT_NODES)).collect()
}

impl Points {
    /// The single selected road or river eligible for point editing right now, if any.
    pub fn target<'m>(&self, map: &'m Map, select: &Select, active: bool) -> Option<(ObjectId, &'m Line)> {
        if !active {
            return None;
        }
        let ids = select.ids();
        let [id] = ids.as_slice() else { return None };
        if self.dismissed == Some((*id, select.generation())) {
            return None;
        }
        match map.object(*id)?.payload() {
            Payload::Line(line) if matches!(line.shape, LineShape::Route { .. }) || self.editing == Some(*id) => Some((*id, line)),
            _ => None,
        }
    }

    /// Leaves the points of a line that is no longer what is selected.
    pub(super) fn follow(&mut self, select: &Select) {
        if self.editing.is_some_and(|id| select.len() != 1 || !select.contains(id)) {
            (self.editing, self.asked) = (None, false);
        }
    }

    /// Drops any live drag, nudge, hover and pending focus without committing.
    pub fn cancel(&mut self) {
        self.drag = None;
        self.nudge = None;
        self.hovered = None;
        self.focus_req = None;
    }

    /// Leaves point editing on a tab switch: drops any live drag/nudge and suppresses handles for
    /// the current selection until selection changes or the user enters point editing again.
    pub fn dismiss(&mut self, select: &Select) {
        self.cancel();
        self.focused = None;
        self.last_handles.clear();
        let ids = select.ids();
        if let [id] = ids.as_slice() {
            self.dismissed = Some((*id, select.generation()));
        }
    }

    /// Clears any tab-switch dismissal so handles show again for the current selection.
    pub fn undismiss(&mut self) {
        self.dismissed = None;
    }

    /// Clears the handles cache when handles are not shown.
    pub fn clear_handles(&mut self) {
        self.focused = None;
        self.last_handles.clear();
    }

    /// Enters point editing on `object` at step `index`, clearing any tab-switch dismissal.
    pub fn enter(&mut self, object: ObjectId, index: u32) {
        self.dismissed = None;
        (self.editing, self.asked) = (Some(object), true);
        self.cancel();
        self.focus_req = Some((object, index));
    }

    /// Requests egui focus on step `index` of `object` on the next frame.
    pub fn focus_point(&mut self, object: ObjectId, index: u32) {
        self.dismissed = None;
        self.editing = Some(object);
        self.focus_req = Some((object, index));
    }

    /// Whether the points of `object` are being edited: asked for, and not left since.
    pub(crate) fn edits(&self, object: ObjectId) -> bool {
        self.asked && self.editing == Some(object) && self.dismissed.is_none()
    }

    /// Leaves them.
    pub(crate) fn leave(&mut self) {
        self.cancel();
        (self.editing, self.asked) = (None, false);
    }

    /// The point handle that currently holds keyboard focus, if any.
    pub fn focused_point(&self) -> Option<(ObjectId, u32)> {
        self.focused
    }

    /// Whether a pointer drag of a point handle is currently in progress.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Handles drawn on screen last frame, in screen points.
    pub fn handles(&self) -> &[HandleInfo] {
        &self.last_handles
    }

    fn is_moving(&self, object: ObjectId, index: u32) -> bool {
        self.drag.as_ref().is_some_and(|d| d.object == object && d.index == index)
            || self.nudge.as_ref().is_some_and(|n| n.object == object && n.index == index)
    }

    fn live_pos(&self, object: ObjectId, index: u32, original: GridPoint) -> GridPoint {
        if let Some(d) = &self.drag
            && d.object == object
            && d.index == index
        {
            return GridPoint::from_mu(Mu(d.current[0]), Mu(d.current[1])).unwrap_or(original);
        }
        if let Some(n) = &self.nudge
            && n.object == object
            && n.index == index
        {
            return GridPoint::from_mu(Mu(n.current[0]), Mu(n.current[1])).unwrap_or(original);
        }
        original
    }

    fn live_junction(&self) -> Option<(ObjectId, GridPoint)> {
        if let Some(d) = &self.drag
            && let Some(j) = d.junction
        {
            return Some((j, GridPoint::from_mu(Mu(d.current[0]), Mu(d.current[1])).unwrap_or(d.original)));
        }
        if let Some(n) = &self.nudge
            && let Some(j) = n.junction
        {
            return Some((j, GridPoint::from_mu(Mu(n.current[0]), Mu(n.current[1])).unwrap_or(n.original)));
        }
        None
    }

    /// Drops any live drag or nudge whose view or target object no longer matches. Does not clear
    /// `focused`: [`Canvas::point_nodes`] resolves lost focus so real egui focus moves to the
    /// nearest remaining point or back to the canvas.
    pub(super) fn validate(&mut self, view: ViewId, target: Option<(ObjectId, &Line)>) {
        let Some((id, line)) = target else {
            self.cancel();
            self.last_handles.clear();
            return;
        };
        if self.drag.as_ref().is_some_and(|d| d.object != id || d.view != view || (d.index as usize) >= line.steps.len()) {
            self.drag = None;
        }
        if self.nudge.as_ref().is_some_and(|n| n.object != id || n.view != view || (n.index as usize) >= line.steps.len()) {
            self.nudge = None;
        }
        if let Some((fid, idx)) = self.focus_req {
            if fid != id || line.steps.is_empty() {
                self.focus_req = None;
            } else if (idx as usize) >= line.steps.len() {
                self.focus_req = Some((id, (line.steps.len() - 1) as u32));
            }
        }
    }

    fn handle_state(&self, object: ObjectId, index: u32) -> HandleState {
        let id = HandleId { object, index };
        if self.is_moving(object, index) {
            HandleState::Pressed
        } else if self.focused == Some((object, index)) {
            HandleState::Focused
        } else if self.hovered == Some(id) {
            HandleState::Hover
        } else {
            HandleState::Idle
        }
    }

    fn append_junction_shapes(&self, map: &Map, object: ObjectId, o: &mut Overlay) {
        // When dragging or nudging a junction, preview every other road meeting there too.
        if let Some((j_id, j_pos)) = self.live_junction() {
            for other in map.objects().iter() {
                if other.id() == object {
                    continue;
                }
                if let Payload::Line(other_line) = other.payload()
                    && other_line.junctions.iter().any(|t| t.node == j_id)
                {
                    let ring: Vec<GridPoint> =
                        other_line.steps.iter().enumerate().map(|(i, &p)| if other_line.junction_at(i as u32) == Some(j_id) { j_pos } else { p }).collect();
                    if ring.len() >= 2 {
                        o.shapes.push(Shape { ring: preview_ring(map, other_line, ring), closed: false, style: Style::Hover });
                    }
                }
            }
        }
    }

    fn sync_overlay(&self, map: &Map, object: ObjectId, line: &Line, o: &mut Overlay) {
        *o = self.overlay(map, object, line);
    }

    /// Builds the V2 canvas [`Overlay`] for `object` (its control polyline, any connected roads
    /// moving with a live junction drag/nudge, and one handle per step).
    pub(super) fn overlay(&self, map: &Map, object: ObjectId, line: &Line) -> Overlay {
        let mut o = Overlay::default();
        let steps: Vec<GridPoint> = line.steps.iter().enumerate().map(|(i, &p)| self.live_pos(object, i as u32, p)).collect();
        if steps.len() >= 2 {
            o.shapes.push(Shape { ring: preview_ring(map, line, steps.clone()), closed: false, style: Style::Hover });
        }
        self.append_junction_shapes(map, object, &mut o);
        for (i, &at) in steps.iter().enumerate() {
            let index = i as u32;
            let id = HandleId { object, index };
            let kind = handle_kind(line.junction_at(index));
            let state = self.handle_state(object, index);
            o.handles.push(Handle { id, at, kind, state });
        }
        o
    }
}

impl Canvas {
    /// Handles pointer hover, handle drag, handle click and segment-insert click for the selected
    /// road or river. Runs before Select's own pointer handling so handle drags and segment clicks
    /// never fall through to Select.
    pub(super) fn point_pointer(&mut self, ui: &Ui, response: &egui::Response, map: &Map, view: ViewId, on: &OnScreen, events: &mut Events) -> PointerUse {
        let Some((object, line)) = self.points.target(map, &self.select, true) else {
            return PointerUse::default();
        };
        let mut built: Option<Overlay> = None;
        let polygon_empty = self.select.polygon().is_empty();
        let mut used = PointerUse::default();
        // Escape cancels a handle drag from anywhere, as it cancels a box or lasso drag.
        if self.points.drag.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.points.drag = None;
            events.said.push(tr("Point move cancelled.").to_owned());
            return PointerUse { drag: true, click: true, overlay: None };
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if self.points.drag.is_none() && !response.dragged() {
            self.points.hovered = response.hover_pos().and_then(|pos| {
                let po = built.get_or_insert_with(|| self.points.overlay(map, object, line));
                match overlay::hit(po, on, pos) {
                    Some(overlay::Hit::Handle(h)) if h.object == object => Some(h),
                    _ => None,
                }
            });
        }
        // With Shift a drag is a selection shape's, over a line's points too.
        if response.drag_started_by(egui::PointerButton::Primary)
            && !shift
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let hit = {
                let po = built.get_or_insert_with(|| self.points.overlay(map, object, line));
                overlay::hit(po, on, origin)
            };
            match hit {
                Some(overlay::Hit::Handle(hid)) if hid.object == object => {
                    if let Some(&orig) = line.steps.get(hid.index as usize) {
                        self.points.nudge = None;
                        self.points.drag = Some(Drag {
                            object,
                            index: hid.index,
                            junction: line.junction_at(hid.index),
                            original: orig,
                            current: mu(orig),
                            origin_screen: origin,
                            view,
                            moved: false,
                        });
                        used.drag = true;
                    }
                }
                _ => {}
            }
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(drag) = &mut self.points.drag
        {
            if let Some(at) = response.interact_pointer_pos() {
                if at.distance(drag.origin_screen) >= 1.0 {
                    drag.moved = true;
                }
                drag.current = on.map(at);
            }
            used.drag = true;
        }
        let mut finished_drag = false;
        if response.drag_stopped_by(egui::PointerButton::Primary)
            && let Some(mut drag) = self.points.drag.take()
        {
            if let Some(at) = response.interact_pointer_pos()
                && at.distance(drag.origin_screen) >= 1.0
            {
                drag.moved = true;
                drag.current = on.map(at);
            }
            if drag.moved {
                finished_drag = true;
                if GridPoint::from_mu(Mu(drag.current[0]), Mu(drag.current[1])).ok() != Some(drag.original) {
                    events.point_actions.push(PointAction::Move {
                        object: drag.object,
                        index: drag.index,
                        junction: drag.junction,
                        to: drag.current,
                        dragged: true,
                    });
                }
            }
            used.drag = true;
        }
        if response.clicked()
            && !finished_drag
            && !shift
            && ui.input(|i| i.pointer.primary_clicked())
            && let Some(at) = response.interact_pointer_pos()
        {
            let hit = {
                let po = built.get_or_insert_with(|| self.points.overlay(map, object, line));
                overlay::hit(po, on, at)
            };
            match hit {
                Some(overlay::Hit::Handle(hid)) if hid.object == object => {
                    self.points.focus_req = Some((object, hid.index));
                    let name = point_name(hid.index as usize, line.steps.len(), line.junction_at(hid.index).is_some());
                    events.said.push(trf("{name}.", &[("name", &name)]));
                    used.click = true;
                }
                Some(overlay::Hit::ShapeSegment { shape: 0, edge }) if polygon_empty => {
                    let spans = fantasymapcraft_derive::build::route_spans(line, &map.meta().limits, &fantasymapcraft_derive::build::lines_budget()).ok();
                    let mut left = edge;
                    let stored_span = spans
                        .as_ref()
                        .and_then(|spans| {
                            spans.iter().position(|span| {
                                if left < span.len() - 1 {
                                    true
                                } else {
                                    left -= span.len() - 1;
                                    false
                                }
                            })
                        })
                        .unwrap_or(edge);
                    let ring = built.as_ref().and_then(|o| o.shapes.first()).map(|s| s.ring.as_slice()).unwrap_or(&line.steps);
                    if let (Some(&a), Some(&b)) = (ring.get(edge), ring.get(edge + 1)) {
                        let pos = project_on_segment(on.grid(a), on.grid(b), mu(a), mu(b), at);
                        events.point_actions.push(PointAction::Insert { object, at: (stored_span + 1) as u32, pos });
                        used.click = true;
                    }
                }
                _ => {}
            }
        }
        if let Some(mut po) = built {
            self.points.sync_overlay(map, object, line, &mut po);
            used.overlay = Some((object, self.select.generation(), po));
        }
        used
    }

    /// Focusable point-handle widgets and keyboard editing (Tab, arrows, Insert, Delete, Escape)
    /// for the single selected road or river.
    pub(super) fn point_nodes(&mut self, ui: &mut Ui, canvas: &egui::Response, map: &Map, view: ViewId, active: bool, events: &mut Events) {
        let prev_focused = self.points.focused;
        let prev_still_focused = prev_focused.is_some_and(|(fid, fidx)| ui.memory(|mem| mem.has_focus(point_node_id(canvas.id, fid, fidx))));
        let Some((object, line)) = self.points.target(map, &self.select, active) else {
            if prev_still_focused {
                canvas.request_focus();
                events.said.push(tr("Point editing ended; focus returned to the map canvas.").to_owned());
            }
            self.points.clear_handles();
            return;
        };
        let n = line.steps.len();
        if n == 0 {
            if prev_still_focused {
                canvas.request_focus();
            }
            self.points.clear_handles();
            return;
        }
        // When an undo or edit removes the focused point (or replaces the target), move focus to
        // the nearest remaining point, matching `canvas::nodes` for object nodes.
        if self.points.focus_req.is_none()
            && prev_still_focused
            && let Some((fid, fidx)) = prev_focused
            && (fid != object || (fidx as usize) >= n)
        {
            let nearest = if fid == object { (fidx as usize).min(n - 1) as u32 } else { 0 };
            self.points.focus_req = Some((object, nearest));
        }

        let on = self.on_screen();
        let handles_info: Vec<HandleInfo> = line
            .steps
            .iter()
            .enumerate()
            .map(|(i, &orig)| {
                let index = i as u32;
                let at = self.points.live_pos(object, index, orig);
                let junction = line.junction_at(index);
                let kind = handle_kind(junction);
                let h = Handle { id: HandleId { object, index }, at, kind, state: HandleState::Idle };
                HandleInfo { id: h.id, kind, at, drawn: overlay::handle_bounds(&on, &h), hit: overlay::handle_hit_rect(&on, &h), junction }
            })
            .collect();
        self.points.last_handles = handles_info;

        let line_locked = is_object_locked(map, object);
        let locked_jids = if line_locked || line.junctions.is_empty() { BTreeSet::new() } else { locked_junctions(map, object, line) };
        let pinned = self.points.focus_req.or(self.points.focused).filter(|(fid, _)| *fid == object).map(|(_, idx)| idx);
        let indices = widget_indices(n, pinned);
        let obj_label = super::select::label(map, object, None);
        let group = ui.new_child(UiBuilder::new().id_salt(("point handles", object.raw())).max_rect(self.rect).accessibility_parent(canvas.id));
        let group_label = trf("Points of {name}", &[("name", &obj_label)]);
        ui.ctx().accesskit_node_builder(group.unique_id(), |b| {
            b.set_role(egui::Role::Group);
            b.set_label(group_label);
        });

        let mut focused_now = None;
        let mut just_requested = None;
        for i in indices {
            let index = i as u32;
            let Some(info) = self.points.last_handles.get(i) else { continue };
            let id = point_node_id(canvas.id, object, index);
            let r = group.interact(info.hit, id, Sense::focusable_noninteractive());
            let is_junction = info.junction.is_some();
            let locked = line_locked || info.junction.is_some_and(|jid| locked_jids.contains(&jid));
            let editable = !locked;
            let name = point_name(i, n, is_junction);
            let is_moving = self.points.is_moving(object, index);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, editable, &name));
            let [mx, my] = mu(info.at);
            let (x, y) = (mu_text(mx), mu_text(my));
            let coord = trf("{x}, {y}", &[("x", &x), ("y", &y)]);
            let value = if locked {
                trf("{coord}, locked, not editable", &[("coord", &coord)])
            } else if is_moving {
                trf("{coord}, moving", &[("coord", &coord)])
            } else {
                coord
            };
            let desc = match (locked, is_junction) {
                (true, true) => tr("Junction is locked and cannot be edited."),
                (true, false) => tr("Locked: cannot be edited."),
                (false, true) => tr(
                    "Junction: moves every road meeting here. Drag a point to move it; Tab moves between points, arrows nudge, Insert adds a point, Delete removes, Escape leaves.",
                ),
                (false, false) => tr("Drag a point to move it; Tab moves between points, arrows nudge, Insert adds a point, Delete removes, Escape leaves."),
            };
            ui.ctx().accesskit_node_builder(id, |b| {
                b.set_value(value);
                b.set_position_in_set(i + 1);
                b.set_size_of_set(n);
                b.set_description(desc);
            });
            if self.points.focus_req == Some((object, index)) {
                r.request_focus();
                self.points.focus_req = None;
                just_requested = Some(index);
            }
            if r.has_focus() {
                focused_now = Some(index);
            }
        }

        // If focus left the point that was being nudged (e.g. Tabbed away), commit its held nudge.
        if let Some(nudge) = self.points.nudge.take_if(|ng| focused_now != Some(ng.index) || ng.object != object)
            && GridPoint::from_mu(Mu(nudge.current[0]), Mu(nudge.current[1])).ok() != Some(nudge.original)
        {
            events.point_actions.push(PointAction::Move {
                object: nudge.object,
                index: nudge.index,
                junction: nudge.junction,
                to: nudge.current,
                dragged: false,
            });
        }

        self.points.focused = focused_now.or(just_requested).map(|idx| (object, idx));
        let Some(idx) = focused_now else { return };
        events.focused = true;
        self.focused = true;
        let id = point_node_id(canvas.id, object, idx);
        // Lock arrows and Escape to the point handle; Tab stays free so Tab/Shift+Tab walk points
        // and leave after the last (no keyboard trap, rule 21).
        ui.memory_mut(|mem| mem.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false }));

        let extent = extent_mu(map.meta().extent);
        let orig = line.steps.get(idx as usize).copied().unwrap_or_default();
        let junction = line.junction_at(idx);
        let live = self.points.live_pos(object, idx, orig);
        let live_mu = mu(live);
        let screen_at = on.grid(live);
        if !self.rect.shrink(24.0).contains(screen_at) {
            // #613: the keyboard edits below rely on this recentring: arrows, Backspace and
            // Delete's command path act on the focused point, kept in view by it.
            self.center = live_mu;
            self.snap();
        }
        self.cursor = live_mu;
        // The view as it now lies, the recentring above included, for the Insert gate below.
        let on = self.on_screen();

        let step = (NUDGE_PT / self.shown_scale).max(1.0 / fantasymapcraft_base::QUANTA_PER_MU as f64);
        let (mut delta, mut any_arrow_down, mut escape, mut insert, mut insert_down, mut backspace, mut home, mut end) =
            ([0.0, 0.0], false, false, false, false, false, false, false);
        ui.input(|i| {
            let fast = if i.modifiers.shift { 8.0 } else { 1.0 };
            for (key, dx, dy) in
                [(egui::Key::ArrowLeft, -1.0, 0.0), (egui::Key::ArrowRight, 1.0, 0.0), (egui::Key::ArrowUp, 0.0, -1.0), (egui::Key::ArrowDown, 0.0, 1.0)]
            {
                if i.key_pressed(key) {
                    delta[0] += dx * step * fast;
                    delta[1] += dy * step * fast;
                }
                if i.key_down(key) {
                    any_arrow_down = true;
                }
            }
            escape = i.key_pressed(egui::Key::Escape);
            insert = i.key_pressed(egui::Key::Insert);
            insert_down = i.key_down(egui::Key::Insert);
            backspace = i.key_pressed(egui::Key::Backspace);
            home = i.key_pressed(egui::Key::Home);
            end = i.key_pressed(egui::Key::End);
        });

        if escape {
            if self.points.nudge.take().is_some() {
                events.said.push(tr("Point move cancelled.").to_owned());
            } else {
                canvas.request_focus();
                self.points.focused = None;
                (self.points.editing, self.points.asked) = (None, false);
                events.said.push(tr("Left point editing.").to_owned());
            }
            return;
        }
        if home && idx != 0 {
            self.points.focus_req = Some((object, 0));
            ui.memory_mut(|mem| mem.request_focus(point_node_id(canvas.id, object, 0)));
            return;
        }
        if end && (idx as usize) + 1 < n {
            let last = (n - 1) as u32;
            self.points.focus_req = Some((object, last));
            ui.memory_mut(|mem| mem.request_focus(point_node_id(canvas.id, object, last)));
            return;
        }
        if !insert_down {
            self.points.told = false;
        }
        if delta[0] != 0.0 || delta[1] != 0.0 {
            let nudge = self.points.nudge.get_or_insert(Nudge { object, index: idx, junction, original: orig, current: mu(orig), view });
            nudge.current[0] = (nudge.current[0] + delta[0]).clamp(extent[0], extent[2]);
            nudge.current[1] = (nudge.current[1] + delta[1]).clamp(extent[1], extent[3]);
        }
        // Matches `panels::layers`'s held-arrow opacity nudge: live in the overlay while an arrow
        // key is held, committed as one command (one undo step) when the key lets go.
        if !any_arrow_down
            && let Some(nudge) = self.points.nudge.take()
            && GridPoint::from_mu(Mu(nudge.current[0]), Mu(nudge.current[1])).ok() != Some(nudge.original)
        {
            events.point_actions.push(PointAction::Move {
                object: nudge.object,
                index: nudge.index,
                junction: nudge.junction,
                to: nudge.current,
                dragged: false,
            });
        }
        if insert
            && !self.points.told
            && let Some((at, pos)) = insert_after_pos(&line.steps, idx as usize, self.shown_scale, extent)
        {
            // #613: refused when the new point would land outside the visible canvas, said once a hold;
            // a repeat in that hold inserts nothing, even if the place has come into view since.
            if on.shows(pos) {
                events.point_actions.push(PointAction::Insert { object, at, pos });
            } else {
                self.points.told = true;
                events.said.push(super::point_out_of_view_said());
            }
        }
        if backspace {
            events.point_actions.push(PointAction::Delete { object, index: idx });
        }
    }
}

#[cfg(test)]
mod tests {
    use fantasymapcraft_derive::{CancelToken, NoProgress};
    use fantasymapcraft_doc::CoreKind;
    use fantasymapcraft_engine::{Authority, Call, Caller, Session};
    use serde_json::json;

    use super::*;

    fn gp(x: f64, y: f64) -> GridPoint {
        GridPoint::from_mu(Mu(x), Mu(y)).unwrap()
    }

    fn run_cmd(session: &mut Session, registry: &fantasymapcraft_engine::Registry, tool: &str, params: serde_json::Value) {
        let authority = Authority::without_files(Caller::Ui);
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        registry.admit(session, tool, params, &call).expect("admit");
        let _ = session.commit_ready();
    }

    fn world_with_road(locked_object: bool, locked_layer: bool) -> (Map, ObjectId) {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut session = Session::new();
        run_cmd(&mut session, &registry, "map.new", json!({ "kind": "world" }));
        run_cmd(&mut session, &registry, "route.draw", json!({ "class": "road", "steps": [[-100.0, 0.0], [100.0, 0.0]] }));
        let road_id = session.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes[0].objects()[0];
        if locked_object {
            run_cmd(&mut session, &registry, "object.set_locked", json!({ "ids": [road_id.raw()], "locked": true }));
        }
        if locked_layer {
            let layer_id = session.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes[0].id.0;
            run_cmd(&mut session, &registry, "layer.set_locked", json!({ "layer": layer_id.raw(), "on": true }));
        }
        (session.map().unwrap().clone(), road_id)
    }

    /// F2: Point handles are plain buttons (never toggle buttons) and a locked line's handles
    /// expose that they cannot be edited in AccessKit (disabled + "not editable" / "cannot be edited").
    #[test]
    fn locked_line_point_handles_expose_not_editable_and_no_toggle_state() {
        for (locked_object, locked_layer, expect_locked) in [(false, false, false), (true, false, true), (false, true, true)] {
            let (map, id) = world_with_road(locked_object, locked_layer);
            let mut canvas = Canvas { rect: Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(800.0, 600.0)), ..Default::default() };
            canvas.select.replace(&map, &[id]);

            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let (_, resp) = ui.allocate_exact_size(egui::Vec2::new(800.0, 600.0), Sense::click_and_drag());
                let mut events = Events::default();
                canvas.point_nodes(ui, &resp, &map, ViewId(1), true, &mut events);
            });
            output.textures_delta.clear();
            let update = output.platform_output.accesskit_update.expect("accesskit tree");
            let mut found = 0;
            for (_, node) in &update.nodes {
                if let Some(label) = node.label()
                    && label.starts_with("Point ")
                {
                    found += 1;
                    assert_eq!(node.role(), egui::accesskit::Role::Button, "point handle has Button role");
                    assert_eq!(node.toggled(), None, "point handle is not a toggle button: {label}");
                    assert_eq!(node.is_disabled(), expect_locked, "disabled state matches lock ({locked_object}, {locked_layer})");
                    if expect_locked {
                        assert!(node.value().is_some_and(|v| v.contains("not editable")), "locked value says not editable: {:?}", node.value());
                        assert!(
                            node.description().is_some_and(|d| d.contains("cannot be edited")),
                            "locked description says cannot be edited: {:?}",
                            node.description()
                        );
                    }
                }
            }
            assert_eq!(found, 2, "both point handles present in AccessKit tree");
        }
    }

    /// F7 / N1: The sliding widget window never emits more than `MAX_POINT_NODES` widgets, exposes
    /// both ends when unfocused so Tab enters at Point 1 and Shift+Tab enters at Point N, and keeps
    /// every point on a long line reachable by Tab and Shift+Tab while still letting focus leave
    /// past the ends.
    #[test]
    fn sliding_window_reaches_every_point_past_the_cap_within_bound() {
        let total = MAX_POINT_NODES + 60;
        let initial = widget_indices(total, None);
        assert_eq!(initial.len(), MAX_POINT_NODES);
        assert_eq!(initial.first().copied(), Some(0), "Tab enters at the first point");
        assert_eq!(initial.last().copied(), Some(total - 1), "Shift+Tab enters at the last point");
        assert!(initial.windows(2).all(|w| w[0] < w[1]), "unfocused indices strictly increase");
        for i in 0..total {
            let win = widget_indices(total, Some(i as u32));
            assert_eq!(win.len(), MAX_POINT_NODES, "bounded at {i}");
            assert!(win.contains(&i), "focused index {i} is emitted");
            if i + 1 < total {
                assert!(win.contains(&(i + 1)), "next index {} reachable by Tab from {i}", i + 1);
            } else {
                assert_eq!(win.last().copied(), Some(total - 1), "last point is last in window so Tab leaves");
            }
            if i > 0 {
                assert!(win.contains(&(i - 1)), "previous index {} reachable by Shift+Tab from {i}", i - 1);
            } else {
                assert_eq!(win.first().copied(), Some(0), "first point is first in window so Shift+Tab leaves");
            }
        }
    }

    /// Card invariant 26: dragging a junction previews every joined road together in the overlay.
    #[test]
    fn junction_drag_overlay_previews_every_connected_road() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut session = Session::new();
        run_cmd(&mut session, &registry, "map.new", json!({ "kind": "world" }));
        run_cmd(&mut session, &registry, "route.draw", json!({ "class": "road", "steps": [[-100.0, 0.0], [100.0, 0.0]] }));
        run_cmd(
            &mut session,
            &registry,
            "route.draw",
            json!({ "class": "trail", "steps": [[0.0, -100.0], [0.0, 0.0]], "ends": { "last": { "snap": { "reach": 20.0 } } } }),
        );
        let map = session.map().unwrap();
        let jid = map.objects().iter().find(|o| matches!(o.payload(), Payload::Junction(_))).unwrap().id();
        let (branch_id, branch_line) = map
            .objects()
            .iter()
            .find_map(|o| match o.payload() {
                Payload::Line(l) if l.steps.len() == 2 => Some((o.id(), l)),
                _ => None,
            })
            .unwrap();
        let orig = branch_line.steps[1];
        let moved = gp(40.0, 50.0);
        let points = Points {
            drag: Some(Drag {
                object: branch_id,
                index: 1,
                junction: Some(jid),
                original: orig,
                current: mu(moved),
                origin_screen: Pos2::ZERO,
                view: ViewId(1),
                moved: true,
            }),
            ..Default::default()
        };

        let overlay = points.overlay(map, branch_id, branch_line);
        assert_eq!(overlay.shapes.len(), 2, "overlay previews selected road and joined road together");
        assert_eq!(overlay.shapes[0].ring[1], moved, "selected branch moves in overlay");
        assert!(overlay.shapes[1].ring.contains(&moved), "connected through road passes through its moved junction");
        assert!(overlay.shapes[1].ring.len() > 3, "the connected road previews its smooth bend");
        assert_eq!(overlay.shapes[1].ring.first(), Some(&gp(-100.0, 0.0)), "other ends stay put");
        assert_eq!(overlay.shapes[1].ring.last(), Some(&gp(100.0, 0.0)), "other ends stay put");
    }

    /// N3: `locked_junctions` identifies junctions blocked by a lock on the junction itself, on a
    /// joined road, or on a joined road's layer, while leaving unlocked junctions editable.
    #[test]
    fn locked_junctions_detects_junction_object_and_joined_road_layer_locks() {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let mut session = Session::new();
        run_cmd(&mut session, &registry, "map.new", json!({ "kind": "world" }));
        let default_layer = session.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes[0].id.0.raw();
        run_cmd(&mut session, &registry, "layer.add", json!({ "core": "world.places", "name": "Other roads" }));
        let other_layer = session.map().unwrap().layer(CoreKind::WorldPlaces).unwrap().nodes[1].id.0.raw();
        // Through road on `other_layer`, branch road on `default_layer`, snapped into a T junction.
        run_cmd(&mut session, &registry, "route.draw", json!({ "layer": other_layer, "class": "road", "steps": [[-100.0, 0.0], [100.0, 0.0]] }));
        run_cmd(
            &mut session,
            &registry,
            "route.draw",
            json!({ "layer": default_layer, "class": "trail", "steps": [[0.0, -100.0], [0.0, 0.0]], "ends": { "last": { "snap": { "reach": 20.0 } } } }),
        );
        let map = session.map().unwrap();
        let jid = map.objects().iter().find(|o| matches!(o.payload(), Payload::Junction(_))).unwrap().id();
        let (branch_id, through_id) = {
            let mut b = None;
            let mut t = None;
            for o in map.objects().iter() {
                if let Payload::Line(l) = o.payload() {
                    if l.steps.len() == 2 {
                        b = Some(o.id());
                    } else {
                        t = Some(o.id());
                    }
                }
            }
            (b.unwrap(), t.unwrap())
        };
        let line_of = |s: &Session| {
            match s.map().unwrap().object(branch_id).unwrap().payload() {
                Payload::Line(l) => Some(l.clone()),
                _ => None,
            }
            .unwrap()
        };

        // Unlocked: no locked junctions.
        assert!(locked_junctions(session.map().unwrap(), branch_id, &line_of(&session)).is_empty());

        // Locking the joined road's layer locks the junction even though the branch's layer is unlocked.
        run_cmd(&mut session, &registry, "layer.set_locked", json!({ "layer": other_layer, "on": true }));
        assert!(locked_junctions(session.map().unwrap(), branch_id, &line_of(&session)).contains(&jid));
        run_cmd(&mut session, &registry, "layer.set_locked", json!({ "layer": other_layer, "on": false }));
        assert!(locked_junctions(session.map().unwrap(), branch_id, &line_of(&session)).is_empty());

        // Locking the joined road itself locks the junction.
        run_cmd(&mut session, &registry, "object.set_locked", json!({ "ids": [through_id.raw()], "locked": true }));
        assert!(locked_junctions(session.map().unwrap(), branch_id, &line_of(&session)).contains(&jid));
        run_cmd(&mut session, &registry, "object.set_locked", json!({ "ids": [through_id.raw()], "locked": false }));

        // Locking the junction object itself locks the junction.
        run_cmd(&mut session, &registry, "object.set_locked", json!({ "ids": [jid.raw()], "locked": true }));
        assert!(locked_junctions(session.map().unwrap(), branch_id, &line_of(&session)).contains(&jid));
    }
    #[test]
    fn dragging_a_smooth_point_previews_a_curve_through_the_stored_handles() {
        let (map, id) = world_with_road(false, false);
        let Payload::Line(original) = map.object(id).unwrap().payload() else { panic!() };
        let mut line = original.clone();
        line.steps = vec![gp(-100.0, 0.0), gp(0.0, 40.0), gp(100.0, 0.0)];
        let points = Points {
            drag: Some(Drag {
                object: id,
                index: 1,
                junction: None,
                original: line.steps[1],
                current: [0.0, 80.0],
                origin_screen: Pos2::ZERO,
                view: ViewId(1),
                moved: true,
            }),
            ..Default::default()
        };
        let preview = points.overlay(&map, id, &line);
        let ring = &preview.shapes[0].ring;
        assert!(ring.len() > line.steps.len(), "preview is the derived curve, not three control segments");
        assert!(preview.handles.iter().all(|h| ring.contains(&h.at)), "curve passes through every live handle");
        assert_eq!(preview.handles[1].at, gp(0.0, 80.0));
        assert_eq!(line.steps[1], gp(0.0, 40.0), "preview has not changed the document");
        let mut synced = points.overlay(&map, id, &line);
        points.sync_overlay(&map, id, &line, &mut synced);
        assert_eq!(synced.shapes[0].ring, *ring);
    }
}
