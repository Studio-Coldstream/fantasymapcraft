//! Object nodes (R5 V2e; architecture §7.7, the V2 brief's C7): the map's objects reached by
//! keyboard, each a widget that takes egui's focus and an AccessKit `ListBoxOption`, in one
//! `ListBox` per core layer under the canvas's node. Node ids come from `ObjectId`s, so they hold
//! across frames and membership changes.
//!
//! **Membership.** The active layer's objects, all over the map, ordered by row (the anchor's y in 32 bands of the page's
//! height; of a name, the middle of its letters), then x, then id: the way through them, and each one's name, are the same whatever the view and the window. Past
//! [`MAX_NODES`] those in view come first and then the nearest to it, in that order; then the selected objects not among them (at
//! most [`MAX_NODES`] more), and the object with the keyboard, always (focus is pinned). Anchors are `tools::interact::select::anchor`'s,
//! from the payload alone, never from the hit index (C7): labels without fonts, junctions and
//! marks have one, and the nodes work while the index is pending. A name with letters stands where they are drawn ([`super::census`]),
//! which may be far off the point it is placed by; it is still moved by that point. What a frame that ends the map cuts away whole is seen nowhere:
//! it is neither listed nor numbered, whether or not an index knows it ([`super::census`]), but stays while it is selected or has the
//! keyboard, called "outside the frame". With no node holding the
//! keyboard, membership is computed again when the view, the active layer, the map or the
//! selection changes; while one holds it, only when the user moves the view or the layer changes.
//! The view the focus moves (below) is not the user's: the order stays put while the view follows
//! the focus. A change is taken once it has held for a frame, so a pan or zoom under way computes
//! nothing. A fill is one node, told with how many symbols it has: those are not nodes of their own until Enter on the fill (or
//! a screen reader's Expand) opens it, one fill at a time, and then follow it in a list of their own under it, up to [`MAX_NODES`] of
//! them beside the others; Escape on one of them, or Enter on the fill again, closes it. A node whose object left the map (deleted, or a fill's instance turned tombstone) goes,
//! and its keyboard passes to the node now in its place, or to the canvas.
//!
//! **Bounded.** A map of 20,000 objects builds at most 200 nodes for the view, the selection's up
//! to 200 and the focused one, each frame, whatever the map holds. Where every object stands and what it is called is kept
//! ([`super::census`]): an edit reads the objects it changed, never per frame, and a pan or a zoom goes once over the places kept,
//! holding no more than the nearest ([`Nearest`]). Past the cap, the canvas's description says how many objects
//! are here.
//!
//! **Keys** while a node has the keyboard. Tab and Shift Tab move real focus, in egui's order: the
//! canvas, its navigator and left-out card, then the nodes; Tab past the last leaves the canvas.
//! Space selects only that object, as a click on it would: said when others leave the selection,
//! and entering the object's layer (D21, D159). Shift Space, as Shift click does, or
//! Ctrl Space (the Ctrl key, also on macOS, where Cmd Space is the system's search) adds or removes it alone, unsaid:
//! the node's own state carries it. Input methods and the switching of input sources often take Ctrl Space (#353).
//! Either acts on a tap, as Space on the canvas does: released with no pointer press or pan since it
//! went down, so a Space drag pans and a held key repeats nothing. A screen reader's default action
//! (Click) acts as Space. A locked or hidden object is not selected, and that is said. The arrows
//! stay on the node and do nothing yet (V5 nudges), and Escape gives the keyboard back to the
//! canvas. The view follows the focus, bringing the node's anchor (a name's letters) into view, and the keyboard cursor
//! goes to it. A node's name is its label, kind and layer, then "locked" or "hidden", through one
//! translated template; whether it is selected is its AccessKit state, and its place in its list
//! (n of N) is told too. Objects called alike are told apart by their name, counted over the whole map (a fill's in the fill): which of
//! them it is, and the part of the page it stands in ("Broadleaf, 3 of 24, north-west, Terrain").

use std::collections::BTreeSet;

use egui::{Id, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::{CoreKind, Map};
use fantasymapcraft_geom::GridPoint;

use super::census::{Census, Order};
use super::select::{label, shown};
use super::{Canvas, Events};
use crate::i18n::{message, tr, trf};
use crate::theme::Tokens;

/// Nodes for the layer's objects, at most; an open fill's symbols and the selection elsewhere take as many more each, at most.
pub const MAX_NODES: usize = 200;

/// The view and layer membership was computed for.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    layer: Option<CoreKind>,
    centre: [f64; 2],
    scale: f64,
    size: Vec2,
}

/// What membership follows while no node has the keyboard.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    place: Place,
    view: ViewId,
    selection: u64,
}

struct Member {
    id: ObjectId,
    core: CoreKind,
    /// Its anchor, or the middle of a name's letters, in map units.
    at: [f64; 2],
    /// The box round a name's letters.
    letters: Option<[[f64; 2]; 2]>,
    /// As said: "Mirewood, forest".
    label: String,
    /// The node's name: the label, the layer and the states.
    name: String,
    locked: bool,
    hidden: bool,
    /// The open fill whose symbol it is, under whose node it stands.
    within: Option<ObjectId>,
    /// Of a fill with symbols: whether it is open.
    open: Option<bool>,
}

/// The canvas's object nodes (see the [module](self) docs).
#[derive(Default)]
pub struct Nodes {
    /// In Tab order: the active layer's first, then the other layers' in the map's order.
    members: Vec<Member>,
    /// What membership was computed for; its place moves with the view the focus moves.
    key: Option<Key>,
    /// Last frame's key: a change is taken once it holds for a frame.
    last: Option<Key>,
    /// The map's view the members were named for, and the language.
    named: Option<(ViewId, craft_i18n::Lang)>,
    /// The active layer's objects when membership was computed, a fill's as one, and the open fill's symbols.
    here: usize,
    inside: usize,
    /// Where every object stands, what it is called and which of those called alike it is.
    census: Census,
    /// The fill whose symbols have nodes.
    open: Option<ObjectId>,
    /// The object whose node had the keyboard last frame, and its place in `members`.
    pub(super) focus: Option<(ObjectId, usize)>,
    /// Space held down while a node has the keyboard, and whether a pan or pointer press came since.
    space: Option<bool>,
    /// Whether Shift or Ctrl was down when that Space went down: letting go of it first is still a toggle.
    toggles: bool,
}

/// The node of object `id` under the canvas `canvas`: the same every frame.
fn node_id(canvas: Id, id: ObjectId) -> Id {
    canvas.with(("object node", id.raw()))
}

/// The part of `map`'s page `at` lies in, a third of it each way.
fn part_of_page(map: &Map, at: [f64; 2]) -> &'static str {
    let e = map.meta().extent;
    let (lo, hi) = (mu(e.min()), mu(e.max()));
    let third = |k: usize| ((at[k] - lo[k]) / (hi[k] - lo[k]).max(f64::MIN_POSITIVE) * 3.0).clamp(0.0, 2.0) as u8;
    match (third(0), third(1)) {
        (0, 0) => tr("north-west"),
        (1, 0) => tr("north"),
        (2, 0) => tr("north-east"),
        (0, 1) => tr("west"),
        (1, 1) => tr("in the middle"),
        (2, 1) => tr("east"),
        (0, _) => tr("south-west"),
        (1, _) => tr("south"),
        _ => tr("south-east"),
    }
}

fn mu(p: GridPoint) -> [f64; 2] {
    let (x, y) = p.to_mu();
    [x.0, y.0]
}

impl Nodes {
    /// What is kept of the map's objects, for the caches.
    pub fn bytes(&self) -> u64 {
        self.census.bytes()
    }

    /// The members for `view` (map units: left, top, right, bottom), in order (the module docs).
    fn members_of(&mut self, layer: Option<CoreKind>, view: [f64; 4], selected: Vec<ObjectId>, pinned: Option<ObjectId>) -> Vec<ObjectId> {
        let (mut outer, mut inside) = (Nearest::default(), Nearest::default());
        for (order, seen) in layer.into_iter().flat_map(|core| self.census.of_layer(core)) {
            // A fill's symbols are found through it, once it is open.
            if seen.fill.is_some() && seen.fill != self.open {
                continue;
            }
            // A name is in view while any of the box round its letters is.
            let (lo, hi) = self.census.letters(order.2).filter(|_| seen.name).map_or((seen.at, seen.at), |l| (l.bounds.min(), l.bounds.max()));
            let ([x0, y0], [x1, y1]) = (mu(lo), mu(hi));
            let (dx, dy) = ((view[0] - x1).max(x0 - view[2]).max(0.0), (view[1] - y1).max(y0 - view[3]).max(0.0));
            if seen.fill.is_some() { &mut inside } else { &mut outer }.push((order, dx * dx + dy * dy));
        }
        (self.here, self.inside) = (outer.all, inside.all);
        let mut ids = outer.ids();
        if let Some(fill) = self.open.filter(|_| inside.all > 0) {
            // The open fill stays, wherever it is, with its symbols after it, in a room of their own.
            let at = ids.iter().position(|id| *id == fill).unwrap_or_else(|| {
                ids.insert(0, fill);
                0
            });
            ids.splice(at + 1..at + 1, inside.ids());
        }
        let taken: BTreeSet<ObjectId> = ids.iter().copied().collect();
        ids.extend(selected.into_iter().filter(|id| !taken.contains(id)).take(MAX_NODES));
        if let Some(id) = pinned.filter(|id| !ids.contains(id)) {
            ids.push(id);
        }
        ids
    }

    /// Names `ids` as `map` has them now, dropping those no longer on it, and orders them by layer
    /// (the active one first), keeping the order within each.
    fn name(&mut self, map: &Map, ids: Vec<ObjectId>, active: Option<CoreKind>) {
        let mut members: Vec<Member> = Vec::with_capacity(ids.len());
        for id in ids {
            // A fill's instance deleted is a tombstone: no longer on the map for the user.
            let (Some(seen), Some(object)) = (self.census.get(id), map.object(id)) else { continue };
            // A Battle map's rooms have nodes of their own ([`Canvas::room_nodes`]).
            if super::rooms::has_rooms(map, id) {
                continue;
            }
            let Some((core, node)) = map.layer(seen.core).and_then(|c| Some((c, c.node(seen.node)?))) else { continue };
            let (locked, hidden) = (object.locked() || core.is_locked(node.id), !shown(core, node));
            let within = seen.fill.filter(|f| self.open == Some(*f));
            let mut label = label(map, id, Some(core.kind));
            let layer = tr(core.kind.english_name());
            let mut name = match self.census.number(id) {
                Some((i, n)) => {
                    let args = [("name", &*seen.called.name), ("i", &*i.to_string()), ("n", &*n.to_string()), ("where", part_of_page(map, mu(seen.at)))];
                    trf("{name}, {i} of {n}, {where}", &args)
                }
                None => label.clone(),
            };
            let count = self.census.symbols(id);
            if count > 0 {
                let has = message(&Message::plural("{n} symbol", "{n} symbols", count as u64));
                label = format!("{label}, {has}");
                name = format!("{name}, {has}");
            }
            // An object called as its layer is ("Land") says it once.
            if label != layer {
                name = format!("{name}, {layer}");
            }
            for (on, word) in [(locked, tr("locked")), (hidden, tr("hidden")), (seen.cut, tr("outside the frame"))] {
                if on {
                    name.push_str(&format!(", {word}"));
                }
            }
            members.push(Member {
                id,
                core: core.kind,
                at: mu(seen.at),
                letters: self.census.letters(id).map(|l| [mu(l.bounds.min()), mu(l.bounds.max())]),
                label,
                name,
                locked,
                hidden,
                within,
                open: (count > 0).then_some(self.open == Some(id)),
            });
        }
        let rank = |k: CoreKind| (Some(k) != active, map.layers().iter().position(|c| c.kind == k));
        members.sort_by_key(|m| rank(m.core));
        self.members = members;
    }
}

/// An object's place in the order, and how far it is out of view, squared.
type Placed = (Order, f64);

/// The [`MAX_NODES`] nearest of the objects pushed, the first in order where they are as near, and how many were pushed. It keeps
/// at most twice as many at a time, so a large layer is neither held nor sorted.
#[derive(Default)]
struct Nearest {
    kept: Vec<Placed>,
    all: usize,
}

impl Nearest {
    fn push(&mut self, placed: Placed) {
        self.all += 1;
        self.kept.push(placed);
        if self.kept.len() >= 2 * MAX_NODES {
            self.trim();
        }
    }

    fn trim(&mut self) {
        if self.kept.len() > MAX_NODES {
            self.kept.select_nth_unstable_by(MAX_NODES - 1, |a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            self.kept.truncate(MAX_NODES);
        }
    }

    /// Those kept, in order.
    fn ids(mut self) -> Vec<ObjectId> {
        self.trim();
        self.kept.sort_by_key(|a| a.0);
        self.kept.into_iter().map(|((_, _, id), _)| id).collect()
    }
}

impl Canvas {
    /// Brings what is kept of the objects up to the scene's map; or, where it is, goes on with what is still to be worked out for it.
    fn follow_objects(&mut self, scene: &super::Scene<'_>, go_on: bool) {
        let inputs = super::select::inputs(scene.map, scene.view, scene.look, scene.packs, scene.fonts).ok();
        if go_on {
            self.nodes.census.go_on(scene.map, inputs.as_ref());
        } else {
            self.nodes.census.follow(scene.map, scene.view, inputs.as_ref());
        }
    }

    /// The object nodes, after the canvas's other widgets, so Tab reaches them last: membership
    /// kept up to date, a widget and AccessKit node for each, and the keys of the one with the
    /// keyboard. What selecting said goes to `events`.
    pub(super) fn object_nodes(&mut self, ui: &mut Ui, canvas: &egui::Response, scene: &super::Scene<'_>, selecting: bool, t: &Tokens, events: &mut Events) {
        let (map, view) = (scene.map, scene.view);
        let place = Place { layer: self.select.layer, centre: self.center, scale: self.scale, size: self.rect.size() };
        let key = Key { place, view, selection: self.select.generation() };
        let pinned = self.nodes.focus.map(|(id, _)| id);
        let named = Some((view, crate::i18n::lang()));
        let stale = self.nodes.key.is_none_or(|k| if pinned.is_some() { k.place != place } else { k != key });
        if stale && self.nodes.last == Some(key) {
            self.follow_objects(scene, false);
            let (lo, hi) = (self.to_map(self.rect, self.rect.min), self.to_map(self.rect, self.rect.max));
            let ids = self.nodes.members_of(place.layer, [lo[0], lo[1], hi[0], hi[1]], self.select.ids(), pinned);
            self.nodes.name(map, ids, place.layer);
            (self.nodes.key, self.nodes.named) = (Some(key), named);
        } else if self.nodes.named != named {
            self.follow_objects(scene, false);
            let ids = self.nodes.members.iter().map(|m| m.id).collect();
            self.nodes.name(map, ids, place.layer);
            self.nodes.named = named;
        } else if self.nodes.census.waits() {
            self.follow_objects(scene, true);
            // Once all are where their letters are, whose nodes there are, their order and their names are worked out again.
            if !self.nodes.census.waits() {
                self.nodes.named = None;
                if pinned.is_none() {
                    self.nodes.key = None;
                }
                ui.ctx().request_repaint();
            }
        }
        if self.nodes.census.waits() {
            ui.ctx().request_repaint();
        }
        self.nodes.last = Some(key);
        // The object with the keyboard left the map: the node now in its place takes it.
        if let Some((id, i)) = self.nodes.focus
            && !self.nodes.members.iter().any(|m| m.id == id)
        {
            match self.nodes.members.get(i.min(self.nodes.members.len().saturating_sub(1))) {
                Some(m) => ui.memory_mut(|mem| mem.request_focus(node_id(canvas.id, m.id))),
                None => canvas.request_focus(),
            }
        }
        if self.nodes.here > MAX_NODES {
            let (n, here) = (crate::i18n::integer(MAX_NODES as u64), crate::i18n::integer(self.nodes.here as u64));
            let said =
                trf("{n} of this layer's {here} objects are listed, the nearest first; move the view or search for the rest", &[("n", &n), ("here", &here)]);
            ui.ctx().accesskit_node_builder(canvas.id, |b| b.set_description(said));
        }

        // A screen reader's default action on a node (§7.7): taken as Space there; and its opening or closing of a fill.
        use egui::accesskit::Action;
        let asked: Vec<(egui::accesskit::NodeId, Action)> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::AccessKitActionRequest(r) if matches!(r.action, Action::Click | Action::Expand | Action::Collapse) => {
                        Some((r.target_node, r.action))
                    }
                    _ => None,
                })
                .collect()
        });
        let asks = |id: Id, action: Action| asked.contains(&(id.accesskit_id(), action));
        let (mut focus, mut act, mut turn) = (None, None, None);
        let mut start = 0;
        while let Some(first) = self.nodes.members.get(start) {
            let core = first.core;
            let end = start + self.nodes.members[start..].iter().take_while(|m| m.core == core).count();
            let mut list = ui.new_child(UiBuilder::new().id_salt(("object nodes", core.english_name())).max_rect(self.rect).accessibility_parent(canvas.id));
            let named = trf("Objects in “{layer}”", &[("layer", tr(core.english_name()))]);
            ui.ctx().accesskit_node_builder(list.unique_id(), |b| {
                b.set_role(egui::Role::ListBox);
                b.set_label(named);
                b.set_multiselectable();
            });
            let inside = self.nodes.members[start..end].iter().filter(|m| m.within.is_some()).count();
            let (mut outer, mut inner) = (0, 0);
            let mut sublist: Option<Ui> = None;
            for (i, m) in self.nodes.members.iter().enumerate().take(end).skip(start) {
                let id = node_id(canvas.id, m.id);
                // An open fill's symbols are in a list of their own under it.
                if let Some(fill) = m.within.filter(|_| sublist.is_none()) {
                    let sub = list.new_child(UiBuilder::new().id_salt("a fill's symbols").max_rect(self.rect).accessibility_parent(node_id(canvas.id, fill)));
                    ui.ctx().accesskit_node_builder(sub.unique_id(), |b| {
                        b.set_role(egui::Role::ListBox);
                        b.set_label(tr("Symbols of the fill"));
                        b.set_multiselectable();
                        if self.nodes.inside > MAX_NODES {
                            let (n, all) = (crate::i18n::integer(MAX_NODES as u64), crate::i18n::integer(self.nodes.inside as u64));
                            b.set_description(trf(
                                "{n} of its {all} symbols are listed, the nearest first; move the view for the rest",
                                &[("n", &n), ("all", &all)],
                            ));
                        }
                    });
                    sublist = Some(sub);
                }
                let (place, of) = if m.within.is_some() { (&mut inner, inside) } else { (&mut outer, end - start - inside) };
                *place += 1;
                let place = *place;
                let rect = Rect::from_center_size(self.to_screen(self.rect, m.at), Vec2::splat(24.0));
                // Focusable only: the pointer's clicks and drags stay the canvas's.
                let r = sublist.as_ref().filter(|_| m.within.is_some()).unwrap_or(&list).interact(rect, id, Sense::focusable_noninteractive());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, &m.name));
                let selected = self.select.contains(m.id);
                // Its place in its list (n of N), so alike names (unnamed symbols) are told apart.
                ui.ctx().accesskit_node_builder(id, |b| {
                    b.set_selected(selected);
                    b.set_position_in_set(place);
                    b.set_size_of_set(of);
                    b.add_action(Action::Click);
                    if let Some(open) = m.open {
                        b.set_expanded(open);
                        b.add_action(if open { Action::Collapse } else { Action::Expand });
                        b.set_description(if open {
                            tr("Enter closes it: its symbols are left out of the way through the map.")
                        } else {
                            tr("Enter opens it: its symbols come next, one by one.")
                        });
                    }
                });
                if r.has_focus() {
                    focus = Some(i);
                }
                if m.open.is_some() && (asks(id, Action::Expand) || asks(id, Action::Collapse)) {
                    turn = Some((m.id, asks(id, Action::Expand)));
                }
                if asks(id, Action::Click) {
                    r.request_focus();
                    act = Some((i, false));
                }
            }
            start = end;
        }

        let had = self.nodes.focus.map(|(id, _)| id);
        self.nodes.focus = focus.and_then(|i| self.nodes.members.get(i).map(|m| (m.id, i)));
        let arrived = self.nodes.focus.is_some_and(|(id, _)| had != Some(id));
        if let Some(m) = focus.and_then(|i| self.nodes.members.get(i)) {
            let (id, at, letters) = (m.id, m.at, m.letters);
            events.focused = true;
            self.focused = true;
            // The arrows and Escape are the node's: egui would otherwise move focus with them or drop it.
            ui.memory_mut(|mem| {
                mem.set_focus_lock_filter(
                    node_id(canvas.id, id),
                    egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false },
                )
            });
            // Space acts on a tap, as on the canvas: a Space drag pans, a held key repeats nothing.
            let (held, toggles) = (&mut self.nodes.space, &mut self.nodes.toggles);
            let (tap, escape, enter) = ui.input(|i| {
                if i.pointer.any_pressed()
                    && let Some(moved) = held.as_mut()
                {
                    *moved = true;
                }
                (super::space_tap(i, held, toggles, i.pointer.any_down()), i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter))
            });
            if let Some(toggle) = tap {
                act = act.or(focus.map(|i| (i, toggle)));
            }
            if selecting && enter && !m.locked && !m.hidden && matches!(map.object(id).map(|o| o.payload()), Some(fantasymapcraft_doc::Payload::Line(_))) {
                if self.select.ids() != [id] {
                    act = act.or(focus.map(|i| (i, false)));
                }
                events.enter_points = true;
            }
            if let Some(open) = m.open.filter(|_| enter) {
                turn = Some((id, !open));
            }
            // Out of an open fill to the fill, which closes; else to the canvas.
            match m.within.filter(|_| escape) {
                Some(fill) => {
                    ui.memory_mut(|mem| mem.request_focus(node_id(canvas.id, fill)));
                    turn = Some((fill, false));
                }
                None if escape => canvas.request_focus(),
                None => {}
            }
            // Shown by a ring, not by colour alone (rule 21), where this frame drew the object.
            let c = self.to_screen(self.rect, at);
            let painter = ui.painter_at(self.rect);
            painter.circle_stroke(c, 14.0, Stroke::new(3.0, t.marker));
            painter.circle_stroke(c, 17.0, Stroke::new(1.0, t.card));
            // The view follows the focus; the members keep their order, as the user did not move it. A name comes into view with all
            // its letters, where they fit.
            let inner = self.rect.shrink(24.0);
            let all = letters.map(|[lo, hi]| Rect::from_min_max(self.to_screen(self.rect, lo), self.to_screen(self.rect, hi)));
            let all = all.filter(|all| arrived && all.width() <= inner.width() && all.height() <= inner.height());
            if all.map_or(!inner.contains(c), |all| !inner.contains_rect(all)) {
                self.center = letters.filter(|_| all.is_some()).map_or(at, |[lo, hi]| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]);
                self.snap();
                if let Some(k) = &mut self.nodes.key {
                    k.place.centre = self.center;
                }
            }
            self.cursor = at;
        } else {
            self.nodes.space = None;
        }
        if let Some((fill, open)) = turn {
            let label = self.nodes.members.iter().find(|m| m.id == fill).map(|m| m.label.clone()).unwrap_or_default();
            events.said.push(if open {
                trf("Opened {fill}: Tab goes through its symbols, Escape back to it.", &[("fill", &label)])
            } else {
                trf("Closed {fill}.", &[("fill", &label)])
            });
            self.nodes.open = open.then_some(fill);
            // The fill has the keyboard now: a symbol of it that had is not kept.
            self.nodes.focus = self.nodes.members.iter().position(|m| m.id == fill).map(|i| (fill, i)).or(self.nodes.focus);
            // Whose nodes there are is worked out again though one has the keyboard.
            (self.nodes.key, events.node) = (None, true);
        }
        if let Some((i, toggle)) = act {
            events.node = true;
            self.points.undismiss();
            self.select_node(map, i, toggle, events);
        }
    }

    /// Space (`toggle`: with Shift or Ctrl) on the node of member `i`, or a screen reader's Click on it.
    fn select_node(&mut self, map: &Map, i: usize, toggle: bool, events: &mut Events) {
        let Some(m) = self.nodes.members.get(i) else { return };
        let (id, core, locked, hidden, said) = (m.id, m.core, m.locked, m.hidden, m.label.clone());
        let ids = self.select.ids();
        let ids = match (toggle, ids.contains(&id)) {
            (true, true) => ids.into_iter().filter(|x| *x != id).collect(),
            _ if locked || hidden => {
                let refused = if locked {
                    trf("{name} is locked, so it is not selected.", &[("name", &said)])
                } else {
                    trf("{name} is hidden, so it is not selected.", &[("name", &said)])
                };
                return events.said.push(refused);
            }
            (true, false) => [ids, vec![id]].concat(),
            (false, _) => {
                // As a click: said when others leave the selection or it enters another layer
                // (D21, D159), which the editor then says after it.
                let enter = self.select.layer != Some(core);
                if enter || ids.iter().any(|x| *x != id) {
                    events.said.push(trf("Selected {name}.", &[("name", &said)]));
                }
                events.enter = enter.then_some(core);
                vec![id]
            }
        };
        self.select.replace(map, &ids);
    }
}

/// A Battle plan's door, window or arch as a node (R7): its plan, its id, its middle (map units), its name and state.
pub(crate) struct OpeningMark {
    plan: ObjectId,
    id: u64,
    at: [f64; 2],
    name: String,
    state: &'static str,
}

/// The id of the node for opening `id` on the canvas `canvas`.
pub(crate) fn opening_node_id(canvas: Id, id: u64) -> Id {
    canvas.with(("battle opening", id))
}

/// The openings of the map's plan as nodes, when they can be selected: the Openings layer and the plan object, its
/// layer and the groups it is in each shown and unlocked (`select::openings_blocked`; review of #891).
fn opening_marks(map: &Map) -> Vec<OpeningMark> {
    use fantasymapcraft_tools::rooms::{plan_object, seen};
    let (Some(plan), Some(view)) = (plan_object(map), seen(map)) else { return Vec::new() };
    if super::select::openings_blocked(map, plan).is_some() {
        return Vec::new();
    }
    let walls: std::collections::BTreeMap<u64, _> = view.walls.iter().map(|w| (w.id, *w)).collect();
    view.openings
        .iter()
        .filter_map(|o| {
            let w = walls.get(&o.wall)?;
            let t = (o.at + o.width / 2.0) / w.length().max(f64::MIN_POSITIVE);
            let at = [w.a[0] + (w.b[0] - w.a[0]) * t, w.a[1] + (w.b[1] - w.a[1]) * t];
            Some(OpeningMark { plan, id: o.id, at, name: super::select::opening_label_in(&view, o.id), state: super::select::opening_state_word(o.state) })
        })
        .collect()
}

/// A Battle plan's room as a node: its plan, its id, a point inside it (map units), and its name, with its place among those called alike.
pub(crate) struct RoomNode {
    plan: ObjectId,
    id: u64,
    at: [f64; 2],
    name: String,
}

/// The id of the node for room `id` on the canvas `canvas`.
pub(crate) fn room_node_id(canvas: Id, id: u64) -> Id {
    canvas.with(("battle room", id))
}

/// The rooms of the map's plan as nodes, when they can be selected.
fn room_marks(map: &Map) -> Vec<RoomNode> {
    use fantasymapcraft_tools::rooms::{plan_object, seen};
    let (Some(plan), Some(view)) = (plan_object(map), seen(map)) else { return Vec::new() };
    if super::rooms::plan_blocked(map, plan).is_some() {
        return Vec::new();
    }
    let node = |(id, _): &(u64, _)| {
        let at = view.room_mark(*id)?;
        let name = trf("{name}, {where}", &[("name", &super::rooms::room_label_in(map, &view, *id)), ("where", part_of_page(map, at))]);
        Some(RoomNode { plan, id: *id, at, name })
    };
    view.rooms.iter().filter_map(node).collect()
}

impl Canvas {
    /// The plan's rooms in view as nodes, with Select in hand (D334): Tab reaches each, Space or Enter selects it, with Shift it is added or
    /// taken away; Escape gives the keyboard back to the canvas, where Alt and the arrows move what is selected.
    pub(super) fn room_marks_nodes(
        &mut self,
        ui: &mut Ui,
        canvas: &egui::Response,
        scene: &super::Scene<'_>,
        selecting: bool,
        t: &Tokens,
        events: &mut Events,
    ) {
        use egui::accesskit::Action;
        if !selecting {
            return;
        }
        if self.room_marks.as_ref().is_none_or(|(v, _)| *v != scene.view) {
            self.room_marks = Some((scene.view, room_marks(scene.map)));
        }
        let Some((_, marks)) = &self.room_marks else { return };
        let chosen = self.select.rooms();
        let has_keys = |id: u64| ui.memory(|mem| mem.has_focus(room_node_id(canvas.id, id)));
        let shown: Vec<&RoomNode> =
            marks.iter().filter(|m| self.rect.contains(self.to_screen(self.rect, m.at)) || chosen.contains(&m.id) || has_keys(m.id)).take(MAX_NODES).collect();
        if shown.is_empty() {
            return;
        }
        let list = ui.new_child(UiBuilder::new().id_salt("room nodes").max_rect(self.rect).accessibility_parent(canvas.id));
        ui.ctx().accesskit_node_builder(list.unique_id(), |b| {
            b.set_role(egui::Role::ListBox);
            b.set_label(tr("Rooms"));
            b.set_multiselectable();
        });
        let (n, mut focused, mut asked) = (shown.len(), None, None);
        for (i, m) in shown.iter().enumerate() {
            let hit = Rect::from_center_size(self.to_screen(self.rect, m.at), Vec2::splat(24.0));
            let id = room_node_id(canvas.id, m.id);
            let r = list.interact(hit, id, Sense::focusable_noninteractive());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, &m.name));
            ui.ctx().accesskit_node_builder(id, |b| {
                b.set_selected(chosen.contains(&m.id));
                b.set_position_in_set(i + 1);
                b.set_size_of_set(n);
                b.add_action(Action::Click);
                b.set_description(tr("Space or Enter selects it, with Shift too; Escape goes back to the map, where Alt and the arrows move it."));
            });
            if ui.input(|i| i.has_accesskit_action_request(id, Action::Click)) {
                r.request_focus();
                asked = Some((m.plan, m.id));
            }
            if r.has_focus() {
                focused = Some((m.plan, m.id, m.at));
            }
        }
        events.choose_room = asked.map(|(plan, id)| (plan, id, false));
        let Some((plan, id, at)) = focused else { return };
        (events.focused, self.focused) = (true, true);
        // Shown by a ring, not by colour alone (rule 21), as an object's node is.
        let c = self.to_screen(self.rect, at);
        let painter = ui.painter_at(self.rect);
        painter.circle_stroke(c, 14.0, Stroke::new(3.0, t.marker));
        painter.circle_stroke(c, 17.0, Stroke::new(1.0, t.card));
        let node = room_node_id(canvas.id, id);
        ui.memory_mut(|m| m.set_focus_lock_filter(node, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false }));
        if !self.rect.shrink(24.0).contains(self.to_screen(self.rect, at)) {
            self.center = at;
            self.snap();
        }
        self.cursor = at;
        let (pick, back, shift) =
            ui.input(|i| (i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space), i.key_pressed(egui::Key::Escape), i.modifiers.shift));
        if pick {
            events.choose_room = Some((plan, id, shift));
        }
        if back {
            canvas.request_focus();
        }
    }

    /// The plan's openings in view as nodes, with Select in hand (R7): Tab reaches each, Space or Enter selects it
    /// alone, the arrows slide it along its wall, Escape gives the keyboard back to the canvas. Its name says what and
    /// where it is ("Door, shut, on room 1's north wall"), its value its state; whether it is selected is its state.
    pub(super) fn opening_nodes(&mut self, ui: &mut Ui, canvas: &egui::Response, scene: &super::Scene<'_>, selecting: bool, t: &Tokens, events: &mut Events) {
        if !selecting {
            return;
        }
        if self.opening_marks.as_ref().is_none_or(|(v, _)| *v != scene.view) {
            self.opening_marks = Some((scene.view, opening_marks(scene.map)));
        }
        let Some((_, marks)) = &self.opening_marks else { return };
        let chosen = self.select.opening().map(|(_, id)| id);
        let shown: Vec<&OpeningMark> = marks
            .iter()
            .filter(|m| {
                self.rect.contains(self.to_screen(self.rect, m.at)) || Some(m.id) == chosen || ui.memory(|mem| mem.has_focus(opening_node_id(canvas.id, m.id)))
            })
            .take(MAX_NODES)
            .collect();
        let n = shown.len();
        let mut focused = None;
        for (i, m) in shown.iter().enumerate() {
            let hit = Rect::from_center_size(self.to_screen(self.rect, m.at), Vec2::splat(2.0 * super::STEP_REACH_PT));
            let r = ui.interact(hit, opening_node_id(canvas.id, m.id), Sense::focusable_noninteractive());
            let selected = Some(m.id) == chosen;
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &m.name));
            ui.ctx().accesskit_node_builder(r.id, |b| {
                b.set_value(m.state);
                b.set_position_in_set(i + 1);
                b.set_size_of_set(n);
                b.set_description(tr("Space or Enter selects it; the arrows slide it along its wall; Escape goes back to the map."));
            });
            if r.has_focus() {
                focused = Some((m.plan, m.id, m.at));
            }
        }
        let Some((plan, id, at)) = focused else { return };
        (events.focused, self.focused) = (true, true);
        // Shown by a ring, not by colour alone (rule 21), as an object's node is (review of #891).
        let c = self.to_screen(self.rect, at);
        let painter = ui.painter_at(self.rect);
        painter.circle_stroke(c, 14.0, Stroke::new(3.0, t.marker));
        painter.circle_stroke(c, 17.0, Stroke::new(1.0, t.card));
        let node = opening_node_id(canvas.id, id);
        ui.memory_mut(|m| m.set_focus_lock_filter(node, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false }));
        if !self.rect.shrink(24.0).contains(self.to_screen(self.rect, at)) {
            self.center = at;
            self.snap();
        }
        self.cursor = at;
        let (pick, back, by) = ui.input(|i| {
            let pressed = |k| f64::from(u8::from(i.key_pressed(k)));
            let by = [pressed(egui::Key::ArrowRight) - pressed(egui::Key::ArrowLeft), pressed(egui::Key::ArrowDown) - pressed(egui::Key::ArrowUp)];
            (i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space), i.key_pressed(egui::Key::Escape), by)
        });
        if pick {
            events.pick_opening = Some((plan, id));
        }
        if by != [0.0, 0.0] {
            events.slide_opening = Some((plan, id, by));
        }
        if back {
            canvas.request_focus();
        }
    }
}
