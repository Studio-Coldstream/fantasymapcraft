//! The Properties sheet (U3, 01-ux-concept §6.2, mockups 04 and 12; R5 V2f, the V2 brief C11) and
//! the context bar's summary of the selection; the side panel's two buttons, "Layers ›" and "Properties ›", and the switch at its top.
//!
//! One sheet, in one layout ([`super::form`]), which says at its top what it is about and keeps that in sight. With nothing
//! selected: the settings of the tool in hand (a brush's, as its bar has them; Select's shape and active-layer tick, changed on
//! the context bar; "This tool has no settings yet" for the rest). One
//! object: its name, typed (F2 opens the sheet there; Enter or leaving the field renames it, and
//! Enter also keeps an untouched name that only followed the label's text or the fill's symbols;
//! Escape puts the name back), its kind and layer, and a symbol's position, typed. A symbol's or a label's
//! size is dragged or typed and shown on the map as it changes ([`crate::app::draft`], #651), as a
//! symbol's colours are ([`super::colours`]). Several: how many of each kind, what they share, and "mixed" where they differ;
//! each section for those that have what it changes. Then the edit commands of the
//! objects' kind ([`EDITS`], keyed by payload kind: their sheets open with the ids filled in), and the actions Duplicate, Copy,
//! Paste, Lock, Group (R5 V3f) and Delete ([`crate::app`]'s `actions`), and last the size of the whole layer, folded at first. Every
//! change is a registered command, one undo step.
//!
//! A value to read is heard with its field ("Shape: Box"), each field is named by its visible label (rule 21).

use egui::{Align, Layout, RichText, Ui};
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{
    Align as LabelAlign, CoreKind, Decoration, LabelAnchor, LayerId, LineShape, Map, Object, PaintedKind, Payload, RouteClass, RouteCurve,
};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::Role;
use serde_json::{Value, json};

use crate::app::draft::{Sizing, size_of};
use crate::app::{Editor, Field, Focus, Lead, Sheet};
use crate::canvas::steps::RoadClass;
use crate::i18n::{message, tr, tr_text, trf, trn};
use crate::panels::finish::Part;
use crate::panels::form::{self, Act, Folds, For, Row as Line};
use crate::panels::own_colour::Whose;
use crate::schema_form;
use crate::theme::Tokens;

/// The edit commands of each kind of object, by payload kind, offered in Properties with the
/// selection's ids filled in (C11). V5–V7 replace an entry by a section of their own.
const EDITS: &[(&str, &[&str])] = &[
    ("symbol", &["object.transform", "symbol.swap"]),
    ("river", &["river.edit", "river.reseed"]),
    ("road", &["route.edit"]),
    ("realm", &["realm.split", "realm.merge"]),
];

/// The most kinds of the selected objects listed.
const LISTED: usize = 12;

/// The most the context bar keeps for saying what is selected, in points.
const ABOUT: f32 = 140.0;

/// The two halves of the side panel that its switch goes between; other sheets take its place without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SideHalf {
    Properties,
    Layers,
}

/// A map-unit value as typed: up to two decimals, no trailing zeros.
pub(crate) fn mu_text(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The key into [`EDITS`] (English, not translated).
fn edit_key(o: &Object) -> &'static str {
    match o.payload() {
        Payload::Instance { .. } => "symbol",
        Payload::Line(l) if matches!(l.shape, LineShape::River { .. }) => "river",
        Payload::Line(_) => "road",
        Payload::Realm(_) => "realm",
        Payload::Biome(_) => "biome",
        _ => "",
    }
}

/// One selected object as Properties shows it.
struct Row {
    id: ObjectId,
    name: String,
    kind: &'static str,
    layer: LayerId,
    core: CoreKind,
    edits: &'static str,
    /// A symbol's anchor, in map units.
    at: Option<[f64; 2]>,
    /// A route's class (`Road`, `Trail`, `Sea route`), if this object is a route.
    route_class: Option<RouteClass>,
    route_curve: Option<RouteCurve>,
    /// A label's text, if this object is a label.
    text: Option<String>,
    /// A label's text style, by id.
    style: Option<String>,
    /// How a label sits against its point or, `true`, its line.
    align: Option<(LabelAlign, bool)>,
}

/// Those of the selected objects each section of the sheet is for.
#[derive(Default)]
struct Has {
    /// Symbols and names, which have a size.
    sized: Vec<ObjectId>,
    /// Rivers and roads.
    lines: Vec<ObjectId>,
    /// Those with colours of their own.
    coloured: Vec<ObjectId>,
}

impl Has {
    fn of(map: &Map, ids: &[ObjectId]) -> Has {
        let those = |is: &dyn Fn(ObjectId) -> bool| ids.iter().copied().filter(|id| is(*id)).collect();
        Has {
            sized: those(&|id| size_of(map, id).is_some()),
            lines: those(&|id| map.object(id).is_some_and(|o| matches!(o.payload(), Payload::Line(_)))),
            coloured: those(&|id| super::colours::coloured(map, id)),
        }
    }
}

/// Whether `had` are other objects than `now`. In whatever order: one is as they were selected, the other as they lie in the layers.
fn others(had: &[ObjectId], now: &[ObjectId]) -> bool {
    let set = |ids: &[ObjectId]| ids.iter().copied().collect::<std::collections::BTreeSet<_>>();
    had != now && set(had) != set(now)
}

/// A symbol's anchor in map units; `None` for any other object.
pub(crate) fn anchor_mu(map: &Map, id: ObjectId) -> Option<[f64; 2]> {
    match map.object(id)?.payload() {
        Payload::Instance { xform, .. } => Some([xform.x as f64 / QUANTA_PER_MU as f64, xform.y as f64 / QUANTA_PER_MU as f64]),
        _ => None,
    }
}

fn rows(map: &Map, ids: &[ObjectId]) -> Vec<Row> {
    crate::app::holders(map, ids)
        .into_iter()
        .filter_map(|(id, core, layer)| {
            let o = map.object(id)?;
            let at = anchor_mu(map, id);
            let route_class = match o.payload() {
                Payload::Line(l) => match l.shape {
                    LineShape::Route { class, .. } => Some(class),
                    LineShape::River { .. } => None,
                },
                _ => None,
            };
            Some(Row {
                id,
                name: crate::i18n::object_name(o),
                kind: crate::canvas::select::Select::kind_word(o, Some(core)),
                layer,
                core,
                edits: edit_key(o),
                at,
                route_class,
                route_curve: match o.payload() {
                    Payload::Line(l) => match l.shape {
                        LineShape::Route { curve, .. } => Some(curve.unwrap_or_default()),
                        _ => None,
                    },
                    _ => None,
                },
                text: match o.payload() {
                    Payload::Label(l) => Some(l.text.clone()),
                    _ => None,
                },
                style: match o.payload() {
                    Payload::Label(l) => Some(l.style.as_str().to_owned()),
                    _ => None,
                },
                align: match o.payload() {
                    Payload::Label(l) => Some((l.align, matches!(l.anchor, LabelAnchor::Curve(_)))),
                    _ => None,
                },
            })
        })
        .collect()
}

/// The value every row shares, or `None` when they differ ("Mixed").
fn shared<T: PartialEq + Clone>(rows: &[Row], f: impl Fn(&Row) -> T) -> Option<T> {
    let first = f(rows.first()?);
    rows.iter().all(|r| f(r) == first).then_some(first)
}

/// What a button of the actions does.
type Does = fn(&mut Editor);

/// What Properties is about, at its top: kept in sight above what scrolls as far as there is the room.
#[derive(Clone, Default)]
pub(super) struct About {
    pub title: String,
    /// What kind it is and where.
    pub line: Option<Where>,
    /// Whether there are more like it to select.
    pub like: bool,
}

/// The line under what Properties is about.
#[derive(Clone, Debug, Default)]
pub(super) struct Where {
    painted: String,
    /// What is read of it, a long name of a layer whole.
    whole: String,
    /// What it is told as where that says more.
    more: Option<String>,
}

impl Where {
    pub(super) fn new(words: impl Into<String>) -> Where {
        let words = words.into();
        Where { painted: words.clone(), whole: words, more: None }
    }
}

/// How much of the panel's height what it is about may keep from what scrolls.
const PINNED: f32 = 0.25;

impl About {
    /// How high its parts are in `wide` points, the title first.
    fn heights(&self, ui: &Ui, wide: f32) -> [f32; 3] {
        let high = |text: &str, font: egui::FontId| ui.painter().layout(text.to_owned(), font, egui::Color32::WHITE, wide).size().y;
        [
            high(&self.title, title_font(ui)),
            self.line.as_ref().map_or(0.0, |line| high(&line.painted, egui::TextStyle::Small.resolve(ui.style()))),
            if self.like { ui.spacing().interact_size.y } else { 0.0 },
        ]
    }
}

/// The font of what Properties is about: larger than its headings.
fn title_font(ui: &Ui) -> egui::FontId {
    let body = egui::TextStyle::Body.resolve(ui.style());
    egui::FontId::new(body.size * 1.15, body.family)
}

/// A tick, in a word.
pub(crate) fn on_off(on: bool) -> String {
    (if on { tr("on") } else { tr("off") }).to_owned()
}

impl Editor {
    /// The objects Properties is about: those selected, or none while a tool that draws is in hand, whose settings it has then.
    fn about_ids(&self) -> Vec<ObjectId> {
        if self.sets_selection_aside() { Vec::new() } else { self.canvas.select.ids() }
    }

    /// The door or window it is about, likewise.
    fn about_opening(&self) -> Option<(ObjectId, u64)> {
        self.canvas.select.opening().filter(|_| !self.sets_selection_aside())
    }

    /// What is selected, in a few words; `None` with nothing.
    fn about_words(&self) -> Option<String> {
        if let Some(words) = self.rooms_words() {
            return Some(words);
        }
        match self.about_ids().as_slice() {
            [] => self.about_opening().and_then(|(_, o)| self.session.view().0.map(|m| crate::canvas::select::opening_label(m, o))),
            [one] => self.session.view().0.map(|m| {
                let core = crate::app::cores_of(m, &[*one]).first().map(|c| c.1);
                crate::canvas::select::label(m, *one, core)
            }),
            more => Some(trn("{n} selected", "{n} selected", more.len() as u64)),
        }
    }

    /// The room on the context bar that is kept for saying what is selected; none with nothing.
    pub(crate) fn about_room(&self, ui: &Ui) -> f32 {
        self.about_words().map_or(0.0, |words| super::text_width(ui, words).min(ABOUT) + ui.spacing().item_spacing.x)
    }

    /// The context bar's right end: what is selected.
    pub(super) fn context_properties(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let room = ui.available_size_before_wrap().x;
        let Some(words) = self.about_words().filter(|_| room >= super::LEAST_TEXT) else { return };
        let row_h = ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y);
        ui.allocate_ui_with_layout(egui::vec2(room, row_h), Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(&words).color(t.text)).truncate()).on_hover_text(words);
        });
    }

    /// "Properties ›" and "Layers ›": each opens its half of the side panel, or closes it where it is the one open.
    pub(super) fn side_buttons(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::Toolbar);
            n.set_label(tr("Side panel"));
        });
        for (sheet, words) in [(Sheet::Properties, tr("Properties ›")), (Sheet::Layers, tr("Layers ›"))] {
            let open = self.sheet.as_ref() == Some(&sheet);
            // Marked as the switch below marks it.
            let button = egui::Button::new(RichText::new(words).color(if open { t.on_accent } else { t.text }));
            let mut r = ui.add(if open { button.fill(t.accent) } else { button });
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, words));
            if sheet == Sheet::Properties {
                r = self.keys.hint(r, "edit.rename");
            }
            // A control of the context bar: F6 moves on from the bar's stop, as from Select's switch.
            if r.has_focus() {
                self.canvas.region_focus = Some(Focus::ContextBar);
            }
            if r.clicked() {
                match sheet {
                    _ if open => self.close_sheet(),
                    Sheet::Layers => self.open_layers(),
                    _ => self.open_properties(),
                }
            }
        }
    }

    /// The top of the side panel's two halves, in place of a title: which of them is shown, to change by a press or the arrows, and Close.
    /// The panel stays as it is, so the map does, and what is selected stays selected. Close.
    pub(super) fn side_header(&mut self, ui: &mut Ui, now: SideHalf) -> egui::Response {
        let (rect, clip) = self.sheet_head;
        let id = egui::Id::unique("side panel head");
        let mut head = ui.new_child(egui::UiBuilder::new().scope_id(id).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        head.set_clip_rect(clip);
        let t = Tokens::get(ui.ctx());
        let close = super::controls_width(&head, &[tr("Close")]) + form::GAP;
        let halves = [(SideHalf::Properties, tr("Properties")), (SideHalf::Layers, tr("Layers"))];
        let wide = (super::controls_width(&head, &halves.map(|h| h.1)) + 4.0 * form::GAP).min(rect.width() - close);
        let mut to = now;
        let switch = |ui: &mut Ui| {
            ui.set_width(wide);
            let top = ui.cursor().top();
            let focused = form::strip(ui, &t, ("Side panel", "side panel"), None, &halves, &mut to, false);
            (focused, ui.cursor().top() - ui.spacing().item_spacing.y - top)
        };
        let (focused, high) = head.allocate_ui_with_layout(egui::vec2(wide, rect.height()), Layout::top_down(Align::LEFT), switch).inner;
        // In two rows where its words are too long for one beside Close.
        super::sheet_head_needs(ui, high);
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        let close = head.with_layout(Layout::right_to_left(Align::Center), |ui| ui.button(tr("Close"))).inner;
        if close.clicked() {
            self.close_sheet();
        } else if to != now {
            // The keyboard stays on the switch.
            match to {
                SideHalf::Layers => {
                    self.ready_layers();
                    self.sheet = Some(Sheet::Layers);
                    self.say_layers();
                }
                SideHalf::Properties => {
                    self.sheet = Some(Sheet::Properties);
                    self.say_properties();
                }
            }
            ui.ctx().request_repaint();
        }
        close
    }

    /// After the sheets are drawn: a field typed in when Properties closed or gave way to another
    /// sheet is committed as if it had let go.
    pub(super) fn settle_properties(&mut self) {
        if self.sheet == Some(Sheet::Properties) {
            return;
        }
        // The scale draft's controls live in the Symbols sheet (D217): while that sheet shows
        // them the drag or typing is still theirs to settle, not this frame's business.
        let scaling = if self.sheet == Some(Sheet::Symbols) { self.props.scaling.take() } else { None };
        match self.props.editing.take() {
            Some(Field::Name) => self.commit_name(),
            Some(Field::Position) => self.commit_position(),
            Some(Field::Text) => self.commit_text(),
            Some(Field::Colour(role)) => self.put_back_bad_colour(role),
            None => {}
        }
        self.settle_drafts();
        if let Some(draft) = scaling {
            self.props.scaling = Some(draft);
        }
    }

    pub(super) fn properties_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        // A folded section would hide the control the person was led to.
        if self.props.lead.is_some_and(|lead| lead != Lead::SymbolScale) {
            ["size", "shape", "lines"].into_iter().for_each(|key| form::unfold(ui.ctx(), key));
        }
        let ids = self.about_ids();
        let Has { sized, lines, coloured } = self.session.view().0.map(|map| Has::of(map, &ids)).unwrap_or_default();
        // A size or a colour chosen for other objects than those shown now is kept, for them.
        if self.props.sizing.as_ref().is_some_and(|s| others(&s.ids, &sized))
            || self.props.widening.as_ref().is_some_and(|w| others(&w.ids, &lines))
            || self.props.colouring.as_ref().is_some_and(|c| others(&c.selected, &coloured))
            || self.props.scaling.is_some()
        {
            self.settle_drafts();
            // A colour's field shows other symbols' now.
            if matches!(self.props.editing, Some(Field::Colour(_))) {
                self.props.editing = None;
            }
        }
        let (rows, view) = match self.session.view() {
            (Some(m), v) => (rows(m, &ids), v),
            _ => return,
        };
        // A field that had the keyboard and is not shown now (the selection changed under it) is
        // committed as if it had let go.
        let one = rows.len() == 1;
        // Colours are typed for one or for several (#786); every other field for one.
        let any_coloured = !coloured.is_empty();
        match self.props.editing {
            Some(Field::Name) if !one => self.commit_name(),
            Some(Field::Position) if !(one && rows[0].at.is_some()) => self.commit_position(),
            Some(Field::Text) if !(one && rows[0].text.is_some()) => self.commit_text(),
            // Text of a colour not whole yet stays with the symbols it was typed for.
            Some(Field::Colour(role)) if !any_coloured || self.props.of.as_ref().is_some_and(|(of, _)| *of != ids) => {
                self.put_back_bad_colour(role);
                self.props.editing = None;
            }
            _ => {}
        }
        if !one && !(any_coloured && matches!(self.props.editing, Some(Field::Colour(_)))) {
            self.props.editing = None;
        }
        // A text edit can change the derived name while another field has focus.
        if self.props.editing != Some(Field::Name) {
            self.props.name = rows.first().map(|r| r.name.clone()).unwrap_or_default();
            self.props.name_loaded.clone_from(&self.props.name);
        }
        // The typed text follows the selection and the map, unless a field has the keyboard (its
        // text is committed to the object it came from when it lets go) and something is typed there.
        // X and Y are kept together: what was typed in the one stands while the other has the keyboard.
        let moved = self.props.editing == Some(Field::Position) && self.props.at_loaded != [self.props.x.as_str(), &self.props.y];
        let untouched = !moved && crate::typing::untouched(ui.ctx());
        if (self.props.editing.is_none() || untouched) && self.props.of.as_ref() != Some(&(ids.clone(), view)) {
            self.props.of = Some((ids.clone(), view));
            self.props.name = rows.first().map(|r| r.name.clone()).unwrap_or_default();
            self.props.name_loaded.clone_from(&self.props.name);
            self.props.text = rows.first().and_then(|r| r.text.clone()).unwrap_or_default();
            let at = rows.first().and_then(|r| r.at);
            self.props.x = at.map(|a| mu_text(a[0])).unwrap_or_default();
            self.props.y = at.map(|a| mu_text(a[1])).unwrap_or_default();
            self.props.at_loaded = [self.props.x.clone(), self.props.y.clone()];
            self.load_colours(&coloured);
            // What the field undoes is what was typed there, not what it showed of another object.
            crate::typing::renew(ui.ctx());
        }
        let close = self.side_header(ui, SideHalf::Properties);
        let of_rooms = self.about_rooms();
        let first = match self.about_opening() {
            Some(_) => !form::folded(ui.ctx(), "shape"),
            None if of_rooms.is_some() => false,
            None => rows.is_empty() && self.tool_controls(ui.ctx()) > 0,
        };
        if self.sheet.is_some() && !first {
            // The sheet's first control (F6), where it is not one of what is shown below: with objects chosen not their name, which
            // takes the keys meant for the map.
            self.sheet_first(ui, &close);
        }
        form::begin(ui);
        let opening = self.about_opening();
        let refused = self.about_refused().filter(|_| rows.is_empty() && opening.is_none() && of_rooms.is_none());
        let about = match opening {
            Some((_, o)) => About {
                title: self.session.view().0.map(|m| crate::canvas::select::opening_label(m, o)).unwrap_or_default(),
                line: Some(Where::new(tr("Door or window · Walls layer"))),
                like: false,
            },
            None if of_rooms.is_some() => of_rooms.unwrap_or_default(),
            None if rows.is_empty() => refused.as_ref().map_or_else(|| self.about_tool(), |(about, _)| about.clone()),
            None => self.about_objects(&rows),
        };
        let shown = !self.sets_selection_aside();
        let wall = self.canvas.select.wall().filter(|_| shown);
        let rooms = shown && !self.canvas.select.rooms().is_empty();
        // The scroll bar stands in the panel's margin, so nothing moves or narrows as it comes and goes.
        let wide = ui.available_width();
        let most = PINNED * ui.max_rect().height();
        let mut high = 0.0;
        let pinned = about.heights(ui, wide).map(|h| {
            high += h + ui.spacing().item_spacing.y;
            high <= most
        });
        self.about_ui(ui, &t, &about, pinned, true);
        let foot = ui.cursor().top();
        let room = ui.available_rect_before_wrap();
        let bar = ui.spacing().scroll.bar_width.min(crate::theme::SHEET_MARGIN);
        let scrolls = egui::UiBuilder::new().max_rect(room.with_max_x(room.right() + bar));
        // Not a part of the panel to `ui`, which would grow by the margin.
        let mut scrolled = ui.new_child(scrolls);
        scrolled.spacing_mut().scroll.floating_allocated_width = 0.0;
        let down = self.sheet_scroll(&mut scrolled, &Sheet::Properties, |e, ui| {
            ui.set_max_width(wide);
            e.about_ui(ui, &t, &about, pinned, false);
            if let Some((plan, opening)) = opening {
                e.opening_properties(ui, &t, plan, opening);
            } else if let Some((_, wall)) = wall {
                e.wall_properties(ui, &t, wall);
            } else if rooms {
                e.room_properties(ui, &t);
            } else if let Some((_, why)) = &refused {
                form::rule(ui, &t);
                form::words(ui, &t, why);
            } else if rows.is_empty() {
                e.tool_settings(ui, &t);
            } else {
                e.object_properties(ui, &t, &rows);
            }
        });
        ui.allocate_rect(scrolled.min_rect().intersect(room), egui::Sense::hover());
        if down > 0.0 {
            // What scrolls goes under what is kept in sight.
            ui.painter().hline(room.x_range(), foot, egui::Stroke::new(1.0, t.card_border));
        }
    }

    /// What was chosen last in Layers and cannot be selected, with nothing selected since: what it is, and why it cannot be changed.
    fn about_refused(&self) -> Option<(About, String)> {
        let (id, core) = self.layers.refused(self.canvas.select.generation()).filter(|_| self.select_in_hand() || self.canvas.select.chosen_now)?;
        let map = self.session.view().0?;
        let object = map.object(id)?;
        let layer = map.layer(core)?;
        let node = layer.nodes.iter().find(|n| n.objects().contains(&id))?;
        let words = if object.locked() {
            "{name} is locked. Unlock it in Layers to change it."
        } else if crate::canvas::points::is_object_locked(map, id) {
            "{name} is in a layer that is locked. Unlock the layer in Layers to change it."
        } else if !crate::canvas::select::shown(layer, node) {
            "{name} is in a layer that is hidden. Show the layer in Layers to change it."
        } else if fantasymapcraft_tools::object::fill_hidden(map, object) {
            "{name} is hidden. Show it in Layers to change it."
        } else {
            return None;
        };
        let name = object.name().to_owned();
        let why = trf(words, &[("name", &name)]);
        Some((About { title: name, line: Some(self.lies_in((core, node.id))), like: false }, why))
    }

    /// The tool in hand, in words.
    fn about_tool(&self) -> About {
        let tool = if let Some(brush) = self.painting.brush {
            tr(brush.name())
        } else if let Some(kind) = self.steps.active {
            self.steps_name(kind)
        } else if self.placing.is_some() {
            tr("Place symbol")
        } else if self.labeling.is_some() {
            self.label_tool()
        } else if self.canvas.pan {
            tr("Pan")
        } else {
            tr("Select")
        };
        // Select makes nothing, nor does Pan; and those that have no settings say so below.
        use crate::canvas::steps::StepsKind as K;
        let bare = self.steps.active.is_some_and(|k| !matches!(k, K::Fill | K::Outline) && self.on_the_bar(k).is_none());
        let line = if self.painting.brush.is_some_and(crate::canvas::brush::Brush::is_eraser) {
            Some(tr("Settings for what it rubs out"))
        } else {
            (!self.select_in_hand() && !self.canvas.pan && !bare).then(|| tr("Settings for what it makes next"))
        };
        About { title: tool.to_owned(), line: line.map(Where::new), like: false }
    }

    /// Where a thing is, in words.
    fn lies_in(&self, layer: (CoreKind, LayerId)) -> Where {
        let [painted, whole] = self.session.view().0.map(|map| crate::app::to_layer::place_line(map, layer)).unwrap_or_default();
        Where { painted, whole, more: None }
    }

    /// The object selected, or how many of each kind.
    fn about_objects(&self, rows: &[Row]) -> About {
        if let [r] = rows {
            let Where { painted, whole, .. } = self.lies_in((r.core, r.layer));
            let [painted, whole] = [painted, whole].map(|place| format!("{} · {place}", r.kind));
            return About { title: r.name.clone(), line: Some(Where { painted, whole, more: None }), like: true };
        }
        let kinds = self.session.view().0.map(|map| crate::canvas::select::by_kind(map, rows.iter().map(|r| (r.id, (r.core, r.layer))))).unwrap_or_default();
        let mut layers: Vec<(CoreKind, LayerId)> = Vec::new();
        for (_, layer) in &kinds {
            if !layers.contains(layer) {
                layers.push(*layer);
            }
        }
        let mut line: Vec<String> = kinds.iter().take(LISTED).map(|(counted, _)| counted.clone()).collect();
        if kinds.len() > LISTED {
            line.push(trn("and {n} more kind", "and {n} more kinds", (kinds.len() - LISTED) as u64));
        }
        let place = match layers.as_slice() {
            [one] => self.lies_in(*one),
            several => Where::new(trn("in {n} layer", "in {n} layers", several.len() as u64)),
        };
        let [painted, whole] = [place.painted, place.whole].map(|place| line.iter().cloned().chain([place]).collect::<Vec<_>>().join(" · "));
        let each: Vec<String> = kinds.iter().map(|(counted, layer)| format!("{counted} · {}", self.lies_in(*layer).whole)).collect();
        About { title: trn("{n} object", "{n} objects", rows.len() as u64), line: Some(Where { painted, whole, more: Some(each.join("\n")) }), like: true }
    }

    /// Those parts of what Properties is about that are `pinned` (`above`), or those that are not, at the top of what scrolls.
    fn about_ui(&mut self, ui: &mut Ui, t: &Tokens, about: &About, pinned: [bool; 3], above: bool) {
        let [_, line, like] = pinned;
        // The title is always kept, on one line where it would take too much of a low window.
        if above {
            let mut job = egui::text::LayoutJob::simple(about.title.clone(), title_font(ui), t.text, ui.available_width());
            if !pinned[0] {
                job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width());
            }
            let galley = ui.painter().layout_job(job);
            let (rect, r) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
            form::strong(ui, rect.min, &galley, t.text);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &about.title));
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_role(egui::accesskit::Role::Heading);
                n.set_label(about.title.as_str());
            });
            if !pinned[0] {
                r.on_hover_text(&about.title);
            }
        }
        if let Some(Where { painted, whole, more }) = about.line.as_ref().filter(|_| line == above) {
            // A count and what it counts stay on one line; what is read has them as they are typed.
            let unbroken: Vec<String> = painted.split(" · ").map(|part| part.replace(' ', "\u{a0}")).collect();
            let r = form::note_under(ui, t, &unbroken.join(" · "));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_value(whole.as_str()));
            if let Some(more) = more {
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(more.as_str()));
                r.on_hover_text(more);
            } else if painted != whole {
                r.on_hover_text(whole);
            }
        }
        if about.like && like == above {
            let hint = tr("Every symbol of the same kind, every river, every road of the same class, or every name in the same style.");
            let (pressed, focused) = ui.scope(|ui| form::whole(ui, &self.keys, &Act::new(self.like_words()).keys("edit.select_like").about(hint))).inner;
            if focused {
                self.canvas.region_focus = Some(Focus::SheetStart);
            }
            if pressed {
                self.select_like();
            }
        }
    }

    /// The selection's size (#651): a number dragged, stepped by the arrow keys or typed, shown on
    /// the map at once ([`crate::app::draft`]) and kept, as one undo step, when it lets go (the
    /// drag's release, Enter, leaving the field); Escape puts it back. One object shows its size;
    /// several a factor for each one's own.
    fn selection_size_control(&mut self, ui: &mut Ui, t: &Tokens, ids: Vec<ObjectId>) {
        let (Some(map), view) = self.session.view() else { return };
        let editable = !ids.iter().any(|id| crate::canvas::points::is_object_locked(map, *id));
        let sizes: Vec<(f64, f64, f64)> = ids.iter().filter_map(|id| size_of(map, *id)).collect();
        // Several take a factor, which every object's own size leaves room for.
        let (had, least, most) = match sizes.as_slice() {
            [(size, least, most)] => (Some(*size), *least, *most),
            _ => sizes.iter().fold((None, 0.0, f64::INFINITY), |(_, l, m), (size, least, most)| (None, f64::max(l, least / size), f64::min(m, most / size))),
        };
        // One is given a size; several are each made larger or smaller by as much.
        let (name, about) = if had.is_some() {
            (tr("Size"), tr("100 % is its usual size."))
        } else {
            // Not all as one, which their box on the map does.
            let about = if self.canvas.transform.holds_others().is_some() {
                tr("200 % makes each twice as large where it stands. Size of all, above, resizes them as one.")
            } else {
                tr("200 % makes each twice as large where it stands. To resize them all as one, pull a corner of their box on the map.")
            };
            (tr("Resize each by"), about)
        };
        let labels = ids.iter().any(|id| anchor_mu(map, *id).is_none());
        let how = if labels {
            tr("Drag, or type a number: the map shows it when you let go or press Enter; Escape puts it back.")
        } else {
            tr("Drag, or type a number: the map shows it as you change it. Letting go or Enter keeps it; Escape puts it back.")
        };
        // Its id is the selection's, whatever the sheet shows above it.
        let scope = ui.make_persistent_id(("selection-size", &ids));
        ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
            if !editable {
                ui.disable();
            }
            form::row(ui, t, form::Row { label: name, note: Some(about), ..form::Row::default() }, |ui, label| {
                ui.horizontal(|ui| {
                    let mut value = self.props.sizing.as_ref().map(|s| s.value).or(had).unwrap_or(1.0);
                    let (typed, began) = (std::cell::Cell::new(None), value);
                    let (typing, edited) = (ui.ctx().text_edit_focused(), std::cell::Cell::new(false));
                    let mut field = |ui: &mut Ui, shown_bare: bool| {
                        let field = egui::DragValue::new(&mut value)
                            .range(least..=most)
                            // A drag changes a large size faster; an arrow key steps the typed one.
                            .speed(if typing { 0.05 } else { 0.01 * had.unwrap_or(1.0).max(1.0) })
                            .fixed_decimals(2)
                            .custom_formatter(move |v, _| {
                                let shown = form::percent(v);
                                if shown_bare { form::bare(&shown, "%").to_owned() } else { shown }
                            })
                            .custom_parser(|text| {
                                // Left as it was shown and never edited it stays, whatever is rounded away there.
                                if form::bare(text, "%") == form::bare(&form::percent(began), "%") && !edited.get() {
                                    return None;
                                }
                                let size = form::factor(text).filter(|n| *n > 0.0);
                                typed.set(Some(size.is_none()));
                                size
                            });
                        ui.add(field)
                    };
                    let field = form::number_field(ui, t, form::VALUE, "%", |ui, typing| {
                        edited.set(form::edited(ui, ui.next_auto_id()));
                        field(ui, typing)
                    });
                    let field = field.labelled_by(label);
                    let told = form::told_unit(ui, field.id, &format!("{about} {how}"));
                    ui.ctx().accesskit_node_builder(field.id, |n| n.set_description(told));
                    if self.props.led_to(Lead::Size) {
                        field.request_focus();
                    }
                    if field.has_focus() {
                        self.canvas.region_focus = Some(Focus::SheetStart);
                    }
                    if let Some(bad) = typed.get() {
                        self.props.size_bad = bad;
                    }
                    if std::mem::take(&mut self.props.size_dropped) {
                        if field.dragged() {
                            ui.ctx().stop_dragging();
                        }
                    } else if field.changed() {
                        self.props.sizing = Some(Sizing { ids, had: sizes.iter().map(|s| s.0).collect(), value, view });
                    }
                    // A drag's Escape is the size's alone: the canvas would clear the selection by it.
                    let dragging = field.dragged() || field.drag_stopped();
                    let (escape, enter) = ui.input_mut(|i| {
                        let escape = if dragging { i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) } else { i.key_pressed(egui::Key::Escape) };
                        (escape, i.key_pressed(egui::Key::Enter))
                    });
                    if escape && (dragging || field.lost_focus()) {
                        ui.ctx().stop_dragging();
                        self.props.size_bad = false;
                        if self.props.sizing.take().is_some() {
                            self.say(tr("The size was put back."));
                        }
                    } else if field.drag_stopped() || field.lost_focus() || field.changed() && !field.dragged() && !field.has_focus() {
                        // The last: a step asked for by assistive technology.
                        if std::mem::take(&mut self.props.size_bad) {
                            self.warn(tr("A size is in percent and above 0, such as 150 %."));
                        }
                        self.leave_drafts(ui.ctx());
                        if enter {
                            field.request_focus();
                        }
                    }
                })
            });
        });
    }

    /// How many controls the tool's settings show that take the keyboard as the sheet opens (the brush's size, a Battle map's
    /// ground, Paste): none of a section that is folded.
    fn tool_controls(&self, ctx: &egui::Context) -> usize {
        let sized = self.painting.brush.is_some() && self.brush_width().is_some() && !form::folded(ctx, "brush");
        let ground = self.has_battle_ground() && !form::folded(ctx, "ground");
        usize::from(sized) + usize::from(ground) + usize::from(self.can_paste())
    }

    fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }

    /// What the bar of the tool `kind` has to choose, by a heading, as it is chosen now; `None` for one with nothing there, or with more here.
    fn on_the_bar(&self, kind: crate::canvas::steps::StepsKind) -> Option<(&'static str, Vec<(&'static str, String)>)> {
        use crate::canvas::steps::StepsKind;
        let widths = self.steps.widths;
        Some(match kind {
            StepsKind::Road => (
                tr(if self.kind() == Some(fantasymapcraft_doc::MapKind::City) { "New streets" } else { "New roads" }),
                vec![(tr("Kind"), tr(self.road_class().label()).to_owned()), (tr("Width"), format!("{:.0} %", widths.road))],
            ),
            StepsKind::River => {
                (tr("New rivers"), vec![(tr("River width"), format!("{:.0} %", widths.river)), (tr("One width all along"), on_off(widths.even))])
            }
            StepsKind::Area => {
                let mut values = vec![
                    (tr(if self.draws_pool() { "Depth" } else { "Kind of area" }), self.steps.area_name(self.area_kind()).to_owned()),
                    (tr("Edge"), tr(if self.steps.area_smooth { "Smooth" } else { "Straight" }).to_owned()),
                ];
                if self.draws_pool() {
                    values.push((tr("Roughness"), format!("{:.0} %", self.painting.biome.wash(crate::canvas::brush::Brush::Water).roughness * 100.0)));
                    return Some((tr("New pools"), values));
                }
                if self.kind() == Some(fantasymapcraft_doc::MapKind::Battle) {
                    values.insert(0, self.shape_now());
                }
                (tr("New areas"), values)
            }
            StepsKind::Houses => (tr("New houses"), self.steps.houses.shown().map(|(name, value)| (tr(name), tr(value).to_owned())).to_vec()),
            StepsKind::Realm => (tr("New realms"), vec![(tr("Realm colour"), trf("Colour {n}", &[("n", &(self.steps.realm_colour + 1).to_string())]))]),
            StepsKind::Wall => (tr("New walls"), vec![(tr("Round the town"), on_off(!self.steps.wall_open))]),
            StepsKind::Pier => {
                let pier = self.steps.pier;
                (tr("New piers"), vec![(tr("Pier width"), format!("{:.1} m", pier.width)), (tr("Platform at its end"), format!("{:.0} m", pier.head))])
            }
            kind => return self.battle_choices(kind),
        })
    }

    /// The state with nothing selected: the settings of the tool in hand.
    fn tool_settings(&mut self, ui: &mut Ui, t: &Tokens) {
        use crate::canvas::steps::StepsKind;
        let mut first = true;
        // A tool's choices that are made on its bar: what they are, and where they are changed.
        let on_the_bar = |ui: &mut Ui, title: &str, values: &[(&str, String)]| {
            form::section(ui, t, ("tool", title), Folds::Open, None, |ui| {
                for (name, value) in values {
                    form::value(ui, t, name, Some(value));
                }
                let how = if values.len() == 1 { tr("Change it on the context bar above (F6).") } else { tr("Change them on the context bar above (F6).") };
                form::words(ui, t, how);
            });
        };
        if let Some(brush) = self.painting.brush {
            first = !self.brush_settings(ui, t, brush);
        } else if self.placing.is_some() {
            form::section(ui, t, ("new symbols", tr("New symbols")), Folds::Open, None, |ui| {
                self.next_size_setting(ui, t);
                self.next_colour_setting(ui, t);
            });
        } else if self.labeling.is_some() {
            form::section(ui, t, ("new names", if self.writes_notes() { tr("New notes") } else { tr("New names") }), Folds::Open, None, |ui| {
                self.next_style_setting(ui, t);
                self.next_size_setting(ui, t);
                self.name_outline_setting(ui, t);
            });
        } else {
            match self.steps.active {
                Some(StepsKind::Fill) => {
                    let names = if self.steps.mix.is_empty() { tr("None").to_owned() } else { super::mix::summary(&self.steps.mix) };
                    form::section(ui, t, ("new symbols", tr("New symbols")), Folds::Open, None, |ui| {
                        form::value(ui, t, tr("Symbols"), Some(&names));
                        form::row(ui, t, "", |ui, _| form::note_under(ui, t, tr("Choose them with Symbols… on the context bar above (F6).")));
                        if form::row(ui, t, tr("Density"), |ui, _| self.fill_density_number(ui, None)) {
                            self.canvas.region_focus = Some(Focus::SheetStart);
                        }
                        self.next_size_setting(ui, t);
                    });
                }
                Some(StepsKind::Outline) => {
                    let title = if self.outlining_lake() { tr("New lake") } else { tr("New land") };
                    form::section(ui, t, ("new land", title), Folds::Open, None, |ui| self.outline_settings(ui, t));
                }
                // Select's settings are its shape and the active-layer tick (V2d), changed on the
                // context bar, where F6 reaches them.
                _ if self.select_in_hand() => {
                    let settings = self.canvas.select.settings;
                    let values = [(tr("Shape"), settings.mode.name().to_owned()), (tr("Only the active layer (Alt)"), on_off(settings.only_active))];
                    on_the_bar(ui, tr("Selecting"), &values);
                }
                Some(kind @ (StepsKind::Room | StepsKind::Opening | StepsKind::Table)) => {
                    let title = self.on_the_bar(kind).map_or("", |(title, _)| title);
                    let has = form::section(ui, t, ("tool", title), Folds::Open, None, |ui| self.plan_settings(ui, t, kind));
                    if has.flatten() == Some(true) {
                        self.canvas.region_focus = Some(Focus::SheetStart);
                    }
                }
                kind => {
                    if let Some((title, values)) = kind.and_then(|kind| self.on_the_bar(kind)) {
                        on_the_bar(ui, title, &values);
                    } else {
                        form::rule(ui, t);
                        form::words(ui, t, tr("This tool has no settings yet."));
                    }
                }
            }
        }
        if self.has_battle_ground() {
            let mine = std::mem::take(&mut first);
            let focus = mine && !form::folded(ui.ctx(), "whole map") && self.take_focus(Focus::SheetStart);
            let ground = |ui: &mut Ui| form::row(ui, t, tr("Lies on"), |ui, _| self.battle_ground(ui, focus));
            let has = form::section(ui, t, ("whole map", tr("Whole map")), Folds::Open, None, ground);
            if has == Some(true) && mine {
                self.canvas.region_focus = Some(Focus::SheetStart);
            }
        }
        // What goes for a whole layer comes last, past what the tool makes. A room goes into two of them, neither of which it is about.
        if self.steps.active != Some(StepsKind::Room) {
            self.properties_node_size(ui, t);
        }
        form::rule(ui, t);
        ui.add_space(4.0);
        form::note_under(ui, t, tr("To change something already on the map, select it."));
        // D217: the map's two sizes live in one place only, the Symbols sheet (the same tools
        // that place symbols), not again here.
        // Not twice: a tool that sets its next symbols' size leads there beside it.
        let led = self.leads_to_symbol_scale();
        // Only beside a size it goes with.
        let sizes = self.sized_in_hand().is_some() && !led;
        if sizes {
            form::note_under(ui, t, tr("The size of all symbols and names of the map is set in Symbols."));
        }
        ui.horizontal_wrapped(|ui| {
            if sizes && ui.button(tr("Symbols…")).clicked() {
                self.open_sheet(Sheet::Symbols);
            }
            if self.can_paste() {
                let r = self.keys.hint(ui.button(tr("Paste")), "edit.paste");
                if first {
                    self.sheet_first(ui, &r);
                }
                if r.clicked() {
                    self.paste();
                }
            }
        });
    }

    /// One object or several: their fields, the edit commands of their kind and the actions.
    fn object_properties(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) {
        let one = rows.len() == 1;
        let ids: Vec<ObjectId> = rows.iter().map(|r| r.id).collect();
        let Has { sized, lines, coloured } = self.session.view().0.map(|map| Has::of(map, &ids)).unwrap_or_default();
        let symbols = rows.iter().all(|r| r.at.is_some());
        // A symbol of a fill: the whole of it first, as what is most often meant, then this one alone.
        let whole = rows.first().filter(|_| one && symbols).and_then(|r| self.fill_mix_section(ui, t, r.id));
        let mut editing = None;
        if let Some(this) = whole {
            // F2 goes to its name, also where that was folded away.
            if self.focus == Some(Focus::Name) {
                form::unfold(ui.ctx(), "one of a fill");
            }
            // Its own part is about it alone, under its own heading.
            form::section(ui, t, ("one of a fill", this), Folds::Open, None, |ui| {
                editing = self.naming(ui, t, rows);
                self.selection_size_control(ui, t, sized.clone());
            });
        } else {
            ui.add_space(2.0);
            editing = self.naming(ui, t, rows);
            self.layer_choice(ui, t);
            // All of several as one, before what each has; of one alone it comes after its own settings.
            if !one {
                self.whole_size(ui, t, false);
            }
            if !sized.is_empty() {
                // "Of each" for several: all of them as one is the whole selection's, above.
                let title = if sized.len() > 1 { tr("Size of each") } else { tr("Size") };
                let goes = For { n: sized.len(), all: rows.len(), what: "symbols and names", short: self.short(&sized) };
                form::section(ui, t, ("size", title), Folds::Open, Some(&goes), |ui| self.selection_size_control(ui, t, sized.clone()));
            }
        }
        if !lines.is_empty() {
            self.line_section(ui, t, rows, &lines);
        }
        if let [r] = rows {
            self.finishing_sections(ui, r.id);
        }
        if let [r] = rows {
            if r.edits == "realm" {
                form::section(ui, t, ("shape", tr("Shape")), Folds::Open, None, |ui| form::row(ui, t, tr("Area"), |ui, _| self.realm_area(ui, r.id)));
            }
            if !symbols {
                self.fill_mix_section(ui, t, r.id);
            }
        }
        // A placed symbol's colours (R5 SC5): a row per colour role.
        let goes = For { n: coloured.len(), all: rows.len(), what: "symbols, roads and rivers", short: self.short(&coloured) };
        let lakes = !rows.is_empty() && rows.iter().all(|r| r.core == CoreKind::WorldWater && r.edits != "river");
        let title = match (whole.is_some(), lakes) {
            (true, _) => tr("Its colours"),
            (_, true) if one => tr("This lake"),
            (_, true) => tr("These lakes"),
            _ => tr("Colours"),
        };
        if let Some(field) = self.colours_section(ui, t, &coloured, (&goes, title)) {
            editing = Some(field);
        }
        // Where it stands is dragged more often than typed: after what it looks like.
        if symbols {
            let placing = form::section(ui, t, ("place", tr("Place")), Folds::Open, None, |ui| self.placing(ui, t, rows));
            editing = placing.flatten().or(editing);
        }
        self.props.editing = editing;
        self.ground_section(ui, t, rows);
        self.names_section(ui, t, rows);
        // A title box has its size with its text; a scale bar and a key stay as large and as straight as they are.
        let finishing = |r: &Row| {
            matches!(
                self.session.view().0.and_then(|m| m.object(r.id)).map(|o| o.payload()),
                Some(Payload::Decoration(Decoration::Title(_) | Decoration::ScaleBar(_) | Decoration::PlaceKey(_)))
            )
        };
        if one && !rows.iter().any(finishing) {
            self.whole_size(ui, t, true);
        }
        self.edit_commands(ui, t, rows);
        self.actions(ui, t, rows.len());
        // What goes for a whole layer comes last, past what is selected; none where that is in several.
        if rows.iter().all(|r| r.core == rows[0].core) {
            self.properties_node_size(ui, t);
        }
    }

    /// What a title box, a frame, a scale bar or a key of places has in its tool's own sheet.
    fn finishing_sections(&mut self, ui: &mut Ui, id: ObjectId) {
        let Some(Payload::Decoration(it)) = self.session.view().0.and_then(|m| m.object(id)).map(|o| o.payload()) else { return };
        let parts: &[Part] = match it {
            Decoration::Title(_) => return self.title_sections(ui, false),
            Decoration::Frame(_) => &[Part::Frame],
            Decoration::ScaleBar(_) => &[Part::Measure, Part::Bar],
            Decoration::PlaceKey(_) => &[Part::Key],
        };
        self.finish_parts(ui, parts, false);
    }

    /// The colour of the land, or of the water, among `rows`, and whether the paper shows through: both are the whole map's, as Paper
    /// sets them, and say so. Not where land and water are both selected.
    fn ground_section(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) {
        let Some(map) = self.session.view().0 else { return };
        let region = |r: &&Row| matches!(map.object(r.id).map(|o| o.payload()), Some(Payload::Painted { kind: PaintedKind::Region, .. }));
        let areas: Vec<&Row> = rows.iter().filter(region).collect();
        let Some(core) = areas.first().map(|r| r.core).filter(|core| areas.iter().all(|r| r.core == *core)) else { return };
        // The roles these layers are filled in. The heading says it is all of it: a lake has colours of its own below.
        let (heading, role, name, note, what) = match core {
            CoreKind::WorldLand | CoreKind::CityGround => (
                tr("All land"),
                Role::Ground,
                tr("Colour of the land"),
                tr("Changes all land on this map. Same setting as Palette in the Paper layer."),
                "land",
            ),
            CoreKind::WorldWater => (
                tr("The sea and all lakes"),
                Role::Sea,
                tr("Colour of the water"),
                tr("Changes the sea and every lake on this map. Same setting as Palette in the Paper layer."),
                "water",
            ),
            CoreKind::CityWater => (
                tr("All water"),
                Role::Water,
                tr("Colour of the water"),
                tr("Changes all water on this map. Same setting as Palette in the Paper layer."),
                "water",
            ),
            _ => return,
        };
        let goes = For { n: areas.len(), all: rows.len(), what, short: tr(what).to_owned() };
        let changes = self.map_changes();
        let colours = self.session.look().map(|look| fantasymapcraft_derive::map_colours(self.session.packs(), look, &changes));
        let Some(now) = colours.and_then(|c| c.into_iter().find(|c| c.role == role)) else { return };
        form::section(ui, t, ("ground", heading), Folds::Open, Some(&goes), |ui| {
            let back = Some(tr("Back to the look's"));
            let row =
                super::own_colour::Row { key: "ground", label: tr("Colour"), name, own: now.own, from: now.look, whose: Whose::Look, back, note: Some(note) };
            if let Some(to) = self.own_colour_row(ui, t, &row) {
                self.recolour_map(Some(role), to);
            }
        });
        if self.session.view().0.is_some_and(|m| m.paper().is_some()) {
            form::section(ui, t, ("whole map", tr("Whole map")), Folds::Open, None, |ui| self.paper_shows_through(ui, t));
        }
    }

    /// The kinds of the objects `ids`, beside a heading: "symbols, rivers".
    fn short(&self, ids: &[ObjectId]) -> String {
        let Some(map) = self.session.view().0 else { return String::new() };
        let kinds = [tr("symbols"), tr("names"), tr("rivers"), tr("roads"), tr("lakes")];
        let mut has = [false; 5];
        for id in ids {
            let kind = match map.object(*id).map(|o| o.payload()) {
                Some(Payload::Instance { .. }) => 0,
                Some(Payload::Label(_)) => 1,
                Some(Payload::Line(l)) if matches!(l.shape, LineShape::River { .. }) => 2,
                Some(Payload::Line(_)) => 3,
                _ => 4,
            };
            has[kind] = true;
        }
        let kinds: Vec<&str> = kinds.into_iter().zip(has).filter(|(_, has)| *has).map(|(kind, _)| kind).collect();
        kinds.join(", ")
    }

    /// The name of the one object, and a label's text (D166 J7b): typed, committed when they let go. Of several, the name they
    /// share, if they do.
    fn naming(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) -> Option<Field> {
        let [r] = rows else {
            if let Some(name) = shared(rows, |r| r.name.clone()) {
                form::value(ui, t, tr("Name"), Some(&name));
            }
            return None;
        };
        let mut editing = None;
        // What the map shows comes before what lists call it.
        if let Some(text) = &r.text
            && form::row(ui, t, tr("Text"), |ui, label| self.text_field(ui, t, label, text))
        {
            editing = Some(Field::Text);
        }
        // Beside a title box's own title it says which of the two it is.
        let finishing = matches!(self.session.view().0.and_then(|m| m.object(r.id)).map(|o| o.payload()), Some(Payload::Decoration(_)));
        form::row(ui, t, tr("Name"), |ui, label| {
            let id = egui::Id::unique("properties-name");
            let field = ui.add(crate::theme::text_field(&mut self.props.name).id(id).desired_width(f32::INFINITY)).labelled_by(label);
            let keys = tr("F2 comes here; Enter keeps this name, Escape puts the old one back.");
            let field = field.on_hover_text(keys);
            ui.ctx().accesskit_node_builder(field.id, |n| {
                n.set_description(if r.text.is_some() || finishing { format!("{} {keys}", tr(IN_LISTS)) } else { keys.to_owned() });
            });
            if self.take_focus(Focus::Name) {
                take_whole(&field, self.props.name.chars().count());
            }
            if field.has_focus() {
                self.canvas.region_focus = Some(Focus::SheetStart);
                editing = Some(Field::Name);
            }
            if field.lost_focus() {
                let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
                if escape || self.props.name.trim().is_empty() {
                    self.props.name.clone_from(&r.name);
                } else if enter {
                    self.enter_name();
                } else {
                    self.commit_name();
                }
                if enter {
                    // The keyboard stays on the name, so Tab goes on through the sheet.
                    field.request_focus();
                }
            }
            if r.text.is_some() {
                form::note_under(ui, t, tr(IN_LISTS));
            }
        });
        editing
    }

    /// Where the symbols `rows` stand: typed for one, shown for several.
    fn placing(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) -> Option<Field> {
        let mut editing = None;
        if !rows.iter().all(|r| r.at.is_some()) {
            return None;
        }
        if rows.len() == 1 {
            if self.position_fields(ui, t, rows) {
                editing = Some(Field::Position);
            }
        } else {
            let x = shared(rows, |r| r.at.map(|a| mu_text(a[0])));
            let y = shared(rows, |r| r.at.map(|a| mu_text(a[1])));
            form::value(ui, t, tr("X (map units)"), x.flatten().as_deref());
            form::value_for(ui, t, tr("Y (map units)"), y.flatten().as_deref(), Some(tr("Select one to change them.")));
        }
        // Mirror (R5 V5b2): placed symbols only; the box's handles turn and resize them.
        let editable = self.editable(rows);
        let r = form::row(ui, t, "", |ui, _| ui.add_enabled(editable, egui::Button::new(tr("Mirror"))));
        ui.ctx().accesskit_node_builder(r.id, |n| {
            n.set_description(tr("Mirrors each selected symbol across its own upright axis; one undo step. On the map, the box's handles turn and resize them, as R, Shift R, + and − do."))
        });
        if r.clicked() {
            self.mirror_selection();
        }
        editing
    }

    /// Whether none of `rows` is locked.
    fn editable(&self, rows: &[Row]) -> bool {
        self.session.view().0.is_some_and(|map| rows.iter().all(|r| !crate::canvas::points::is_object_locked(map, r.id)))
    }

    /// The rivers and roads `lines` among `rows`: their class, width, banks, curve and bridges, and the points of one.
    fn line_section(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row], lines: &[ObjectId]) {
        let rivers = rows.iter().filter(|r| r.edits == "river").count();
        let (title, what) = match (lines.len() == rows.len(), rivers) {
            (true, _) => (tr("Shape"), "rivers and roads"),
            (_, 0) => (tr("Roads"), "roads and trails"),
            (_, n) if n == lines.len() => (tr("Rivers"), "rivers"),
            _ => (tr("Rivers and roads"), "rivers and roads"),
        };
        let goes = For { n: lines.len(), all: rows.len(), what, short: String::new() };
        // Where it is of a mixed choice it folds by itself, not with one river's shape.
        let key = if lines.len() == rows.len() { "shape" } else { "lines" };
        form::section(ui, t, (key, title), Folds::Open, Some(&goes), |ui| {
            let editable = self.editable(rows);
            // A route's class (D166 J6): a choice for one, shared or mixed for several.
            if let [r] = rows
                && let Some(stored) = r.route_class
            {
                let mut chosen = RoadClass::from_stored(stored);
                let map = self.kind().unwrap_or(fantasymapcraft_doc::MapKind::World);
                // A route of a class this kind does not offer (made by a command) still shows its own.
                let other = (!RoadClass::offered(map).contains(&chosen)).then_some(chosen);
                let all: Vec<(RoadClass, &str)> = RoadClass::offered(map).iter().copied().chain(other).map(|c| (c, tr(c.label()))).collect();
                if form::row(ui, t, tr("Kind"), |ui, _| form::strip(ui, t, ("Kind", "kind"), None, &all, &mut chosen, false)) {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if chosen != RoadClass::from_stored(stored) {
                    self.set_route_class(r.id, chosen);
                }
            } else {
                self.route_class_choice(ui, t, rows);
            }
            self.line_width_rows(ui, t, lines);
            if let [r] = rows
                && let Some(stored) = r.route_curve
            {
                let mut chosen = stored;
                let choices = [(RouteCurve::Smooth, tr("Smooth")), (RouteCurve::Straight, tr("Straight"))];
                let strip = |ui: &mut Ui| form::strip(ui, t, ("Curve", "curve"), None, &choices, &mut chosen, false);
                if form::row(ui, t, tr("Curve"), |ui, _| ui.add_enabled_ui(editable, strip).inner) {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if chosen != stored {
                    self.set_route_curve(r.id, chosen);
                }
            }
            self.line_more_rows(ui, t, lines);
            if let [r] = rows {
                let on = self.canvas.points.edits(r.id);
                let button = form::row(ui, t, tr("Points"), |ui, _| super::panel_button(ui, tr("Edit points"), on, true, true));
                if self.keys.hint(button, "edit.points").clicked() {
                    if on {
                        self.canvas.points.leave();
                        self.say(tr("Left the points."));
                    } else {
                        self.enter_point_editing();
                    }
                }
            }
        });
    }

    /// The class of the several roads among `rows`, where each of the lines is one: none is marked where they differ, and the one chosen goes to
    /// all of them in one step.
    fn route_class_choice(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) {
        let Some(stored) = rows.iter().map(|r| r.route_class).collect::<Option<Vec<_>>>().filter(|all| all.len() > 1) else { return };
        let one = stored.first().copied().filter(|first| stored.iter().all(|c| c == first)).map(RoadClass::from_stored);
        let map = self.kind().unwrap_or(fantasymapcraft_doc::MapKind::World);
        let other = one.filter(|class| !RoadClass::offered(map).contains(class));
        let all: Vec<(Option<RoadClass>, &str)> = RoadClass::offered(map).iter().copied().chain(other).map(|c| (Some(c), tr(c.label()))).collect();
        let mut chosen = one;
        let editable = self.editable(rows);
        let line = Line { label: tr("Kind"), how: one.is_none().then(|| tr("mixed")), ..Default::default() };
        let strip = |ui: &mut Ui| form::strip(ui, t, ("Kind", "kind"), None, &all, &mut chosen, false);
        if form::row(ui, t, line, |ui, _| ui.add_enabled_ui(editable, strip).inner) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if let Some(class) = chosen.filter(|_| chosen != one) {
            let ids: Vec<ObjectId> = rows.iter().map(|r| r.id).collect();
            if self.edit_many("route.restyle", &ids, &json!({ "class": class.as_param() })) {
                let n = crate::i18n::integer(ids.len() as u64);
                self.acted_edit(trf("{n} roads are now of the class {class}.", &[("n", &n), ("class", tr(class.label()))]));
            }
        }
    }

    /// The names among `rows`: their style, letters and outline; and of one alone how it stands and what it points to.
    fn names_section(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) {
        let names: Vec<(ObjectId, &String)> = rows.iter().filter_map(|r| Some((r.id, r.style.as_ref()?))).collect();
        let Some((_, first)) = names.first() else { return };
        let style = names.iter().all(|(_, s)| s == first).then_some(first.as_str());
        let ids: Vec<ObjectId> = names.iter().map(|(id, _)| *id).collect();
        let goes = For { n: ids.len(), all: rows.len(), what: "names", short: String::new() };
        form::section(ui, t, ("names", tr("Names")), Folds::Open, Some(&goes), |ui| {
            self.label_style_choice(ui, t, &ids, style);
            self.label_weight_choice(ui, t, &ids);
            self.label_outline_choice(ui, t, &ids);
            if let [r] = rows
                && let Some((stored, along)) = r.align
            {
                let mut chosen = stored;
                let editable = self.editable(rows);
                let about = if along { "Where the name sits along its line." } else { "Whether the name starts at its point, is centred on it or ends there." };
                let choices = ALIGNMENTS.map(|(a, name)| (a, tr(name)));
                let strip = |ui: &mut Ui| form::strip(ui, t, ("Alignment", "alignment"), Some(about), &choices, &mut chosen, false);
                if form::row(ui, t, tr("Alignment"), |ui, _| ui.add_enabled_ui(editable, strip).inner) {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if chosen != stored {
                    self.set_label_align(r.id, chosen);
                }
                self.label_leader_choice(ui, t, r.id);
            }
        });
    }

    /// What is done with the `n` objects selected; Delete last and apart.
    fn actions(&mut self, ui: &mut Ui, t: &Tokens, n: usize) {
        let mut acts = vec![(Act::new(tr("Duplicate")).keys("edit.duplicate"), Self::duplicate_selection as Does)];
        acts.push((Act::new(tr("Copy")).keys("edit.copy"), Self::copy_selection));
        if self.can_paste() {
            acts.push((Act::new(tr("Paste")).keys("edit.paste"), Self::paste));
        }
        acts.push((Act::new(tr("Lock")).about(tr("Locked objects cannot be selected or changed until unlocked.")), Self::lock_selection));
        // One group per core layer they are in (R5 V3f, mockup 12).
        acts.push((Act::new(tr("Group")).keys("edit.group"), Self::group_selection));
        acts.push((Act::new(tr("Keep as an arrangement…")).keys("edit.arrangements"), |e| {
            e.command("edit.arrangements");
        }));
        let (acts, does): (Vec<Act<'_>>, Vec<Does>) = acts.into_iter().unzip();
        let delete = if n == 1 { tr("Delete").to_owned() } else { trn("Delete {n}", "Delete {n}", n as u64) };
        let delete = Act { ink: Some(t.danger), ..Act::new(delete).keys("edit.delete") };
        form::section(ui, t, ("actions", tr("Actions")), Folds::Never, None, |ui| {
            let (pressed, focused) = form::buttons(ui, &self.keys, &acts);
            ui.add_space(form::GAP);
            let (gone, last) = form::whole(ui, &self.keys, &delete);
            if focused || last {
                self.canvas.region_focus = Some(Focus::SheetStart);
            }
            if let Some(act) = pressed.and_then(|i| does.get(i)) {
                act(self);
            }
            if gone {
                self.delete_selection();
            }
        });
    }

    /// The layer what is selected is in, chosen from those that can take it: moved there, all of it in one step.
    fn layer_choice(&mut self, ui: &mut Ui, t: &Tokens) {
        let ids = self.canvas.select.ids();
        let Some(places) = self.places_for(&ids) else { return };
        let mut chosen = None;
        let focused = form::row(ui, t, tr("Layer"), |ui, _| {
            let list = egui::ComboBox::from_id_salt("move to layer").width(ui.available_width()).selected_text(places.here[0].as_str()).truncate();
            let shown = list.show_ui(ui, |ui| {
                for place in &places.all {
                    if place.to.new {
                        ui.separator();
                    }
                    let here = Some(place.to) == places.now;
                    let r = ui.selectable_label(here, &place.painted);
                    if super::whole_name(ui, r, &place.painted, &place.name).clicked() && !here {
                        chosen = Some(place.to);
                    }
                }
            });
            let [painted, here] = &places.here;
            let r = shown.response.on_hover_text(tr("Moves what is selected into another layer; it stays where it is on the map."));
            let r = if painted == here { r } else { r.on_hover_text(here) };
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Layer: {here}, move to another", &[("here", here)])));
            r.has_focus()
        });
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if let Some(to) = chosen {
            self.move_to_layer(&ids, to);
        }
    }

    /// A label's pointer line (R6 C8): a checkbox that points it at the place nearest it, or takes
    /// the line away (`label.edit`'s `leader`), and what it points to now.
    fn label_leader_choice(&mut self, ui: &mut Ui, t: &Tokens, id: ObjectId) {
        let Some(map) = self.session.view().0 else { return };
        let Some(Payload::Label(label)) = map.object(id).map(|o| o.payload()) else { return };
        let to = label.leader.filter(|&to| map.object(to).is_some());
        self.places.update(map);
        // Among every place, however many a key numbers.
        let nearest = label.anchor.points().first().and_then(|&at| {
            let far = |p: GridPoint| (p.x - at.x) as f64 * (p.x - at.x) as f64 + (p.y - at.y) as f64 * (p.y - at.y) as f64;
            self.places.all.iter().map(|&(p, q)| (far(q), p)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p)
        });
        let name = |p: ObjectId| fantasymapcraft_doc::finish::place_name(map, p);
        let (now, near) = (to.map(name), nearest.map(|p| (p, name(p))));
        let editable = !crate::canvas::points::is_object_locked(map, id) && (to.is_some() || nearest.is_some());
        let mut on = to.is_some();
        let about = match &now {
            Some(name) => trf("It points to {place}.", &[("place", name)]),
            None if near.is_none() => tr("Nothing to point to yet: a building placed on its own, or a square.").to_owned(),
            None => tr("A line from the name to the place, drawn when it stands away from it.").to_owned(),
        };
        // Only a town map has such places.
        if map.kind() != fantasymapcraft_doc::MapKind::City && to.is_none() {
            return;
        }
        let line = Line { label: tr("Pointer line"), note: Some(&about), ..Line::default() };
        let check = form::row(ui, t, line, |ui, _| ui.add_enabled(editable, egui::Checkbox::new(&mut on, tr("Point to the nearest place"))));
        if check.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if check.changed() {
            match (on, near) {
                (true, Some((place, name))) => {
                    if self.edit("label.edit", json!({ "id": id.raw(), "leader": place.raw() })).is_some() {
                        self.acted_edit(trf("Pointer line to {place}.", &[("place", &name)]));
                    }
                }
                _ => {
                    if self.edit("label.edit", json!({ "id": id.raw(), "leader": 0 })).is_some() {
                        self.acted_edit(tr("Pointer line taken away.").to_owned());
                    }
                }
            }
        }
    }

    /// The text style of the labels `ids`, `stored` when they share one: one of those the map's look and packs give, chosen for all
    /// of them in one step; or which they name when those give no such style.
    fn label_style_choice(&mut self, ui: &mut Ui, t: &Tokens, ids: &[ObjectId], stored: Option<&str>) {
        let styles = self.label_styles();
        let now = styles.iter().position(|(s, _)| Some(s.as_str()) == stored);
        let mut choices: Vec<(Option<usize>, &str)> = styles.iter().enumerate().map(|(i, (_, name))| (Some(i), name.as_str())).collect();
        if now.is_none() && stored.is_some() {
            choices.push((None, tr("Own")));
        }
        // Where they differ none is marked.
        let marked = now.or(if stored.is_some() { None } else { Some(usize::MAX) });
        let mut chosen = marked;
        let editable = self.session.view().0.is_some_and(|map| !ids.iter().any(|id| crate::canvas::points::is_object_locked(map, *id)));
        let about = Some("How names of this kind are set: their size, letters and colour. A size of its own is kept.");
        let strip = |ui: &mut Ui| form::strip(ui, t, ("Style", "style"), about, &choices, &mut chosen, false);
        let own = stored.filter(|_| now.is_none()).map(|stored| trf("Its style “{style}” is not in this map's look.", &[("style", stored)]));
        let line = Line { label: tr("Style"), how: stored.is_none().then(|| tr("mixed")), note: own.as_deref(), ..Default::default() };
        if form::row(ui, t, line, |ui, _| ui.add_enabled_ui(editable, strip).inner) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if chosen != marked
            && let Some((style, name)) = chosen.and_then(|i| styles.get(i))
        {
            self.set_label_style(ids, style, name);
        }
    }

    /// How heavy the letters of the labels `ids` are, chosen for all of them in one step (`label.restyle`).
    fn label_weight_choice(&mut self, ui: &mut Ui, t: &Tokens, ids: &[ObjectId]) {
        let Some(map) = self.session.view().0 else { return };
        let weight = |id: &ObjectId| if let Payload::Label(l) = map.object(*id)?.payload() { Some(l.overrides.weight) } else { None };
        let weights: Vec<Option<f64>> = ids.iter().filter_map(weight).collect();
        let editable = !ids.iter().any(|id| crate::canvas::points::is_object_locked(map, *id));
        let mixed = weights.iter().any(|w| *w != weights[0]);
        // A weight no choice gives is a choice of its own, marked; where they differ none is.
        let now = LETTERS.iter().map(|(name, w, _)| (*name, *w)).find(|(_, w)| weights.iter().all(|own| own == w)).map(|(name, _)| name);
        let own = weights.first().copied().flatten().map(outline_width);
        let mut choices: Vec<(Option<&str>, &str)> = LETTERS.iter().map(|(name, _, label)| (Some(*name), tr(label))).collect();
        if let Some(own) = own.as_deref().filter(|_| now.is_none() && !mixed) {
            choices.push((None, own));
        }
        let marked = if mixed { Some("") } else { now };
        let mut chosen = marked;
        let about = Some("How heavy the letters are. Bold and heavy ones keep the style's font, drawn with a thicker pen.");
        let strip = |ui: &mut Ui| form::strip(ui, t, ("Weight", "letters"), about, &choices, &mut chosen, false);
        let line = Line { label: tr("Weight"), how: mixed.then(|| tr("mixed")), ..Default::default() };
        if form::row(ui, t, line, |ui, _| ui.add_enabled_ui(editable, strip).inner) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if chosen != marked
            && let Some((name, _, label)) = LETTERS.iter().find(|(name, ..)| Some(*name) == chosen)
            && self.edit_many("label.restyle", ids, &json!({ "weight": name }))
        {
            self.acted_edit(trf("Weight: {weight}.", &[("weight", tr(label))]));
        }
    }

    /// How wide the outline of the labels `ids` is, chosen for all of them in one step (`label.restyle`); where they have it from
    /// without one of their own; and that outline given to every name in their style, or the look's again (`look.outline`).
    fn label_outline_choice(&mut self, ui: &mut Ui, t: &Tokens, ids: &[ObjectId]) {
        let Some(map) = self.session.view().0 else { return };
        let labels: Vec<_> = ids.iter().filter_map(|id| if let Payload::Label(l) = map.object(*id)?.payload() { Some(l) } else { None }).collect();
        let halos: Vec<_> = labels.iter().map(|l| (l.overrides.bare, l.overrides.halo)).collect();
        let colours: Vec<_> = labels.iter().map(|l| l.overrides.halo_colour.map(fantasymapcraft_pack::Colour)).collect();
        let styles: Vec<_> = labels.iter().map(|l| l.style.clone()).collect();
        let editable = !ids.iter().any(|id| crate::canvas::points::is_object_locked(map, *id));
        let style = styles.first().filter(|first| styles.iter().all(|s| s == *first)).cloned();
        let by_map = style.as_ref().map(|s| (map.look().overrides.outline(s), map.look().overrides.outline_colour(s).map(fantasymapcraft_pack::Colour)));
        let by_map = by_map.filter(|(width, colour)| width.is_some() || colour.is_some());
        let from_look =
            styles.first().zip(self.session.look()).map(|(s, look)| fantasymapcraft_tools::label::style_colours(map, look, self.session.packs(), s)[1]);
        let from_style = outline_of_style(map, &styles);
        let Some(first) = halos.first().copied() else { return };
        let now = HALOS.iter().find(|(_, bare, width, _)| halos.iter().all(|own| *own == (*bare, *width))).map(|(name, ..)| *name);
        let mixed = halos.iter().any(|h| *h != first);
        let shown = |name: &str, label: &'static str| if name == "style" { from_style.clone() } else { tr(label).to_owned() };
        let labelled: Vec<(&str, String)> = HALOS.iter().map(|(name, .., label)| (*name, shown(name, label))).collect();
        let mut choices: Vec<(Option<&str>, &str)> = labelled.iter().map(|(name, label)| (Some(*name), label.as_str())).collect();
        // A width of its own that no choice gives, as a command may: a choice of its own, marked. Where they differ none is.
        let own = first.1.map(outline_width);
        if let Some(own) = own.as_deref().filter(|_| now.is_none() && !mixed) {
            choices.push((None, own));
        }
        let marked = if mixed { Some("") } else { now };
        let mut chosen = marked;
        let about = Some(
            "The band of colour round the letters, so they are read on anything. The style's is thinner for smaller letters. A width of its own is in percent of their size.",
        );
        let strip = |ui: &mut Ui| form::strip(ui, t, ("Outline", "outline"), about, &choices, &mut chosen, false);
        let line = Line { label: tr("Outline"), how: mixed.then(|| tr("mixed")), ..Default::default() };
        if form::row(ui, t, line, |ui, _| ui.add_enabled_ui(editable, strip).inner) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        let raw: Vec<u64> = ids.iter().map(|id| id.raw()).collect();
        if chosen != marked
            && let Some((name, label)) = labelled.iter().find(|(name, _)| Some(*name) == chosen)
        {
            if self.edit_many("label.restyle", ids, &json!({ "halo": name })) {
                self.acted_edit(trf("Outline: {how}.", &[("how", label)]));
            }
            return;
        }
        // Its colour, where any of them has one.
        let by_map_none = by_map.is_some_and(|(width, _)| width == Some(0.0));
        if editable && halos.iter().any(|(bare, width)| !bare && (width.is_some() || !by_map_none)) {
            let one = colours.first().copied().flatten().filter(|c| colours.iter().all(|other| *other == Some(*c)));
            let from_map = by_map.and_then(|(_, colour)| colour);
            let mixed = one.is_none() && colours.iter().any(Option::is_some);
            let row = super::own_colour::Row {
                key: "outline of names",
                label: tr("Outline colour"),
                name: tr("Outline colour"),
                own: one,
                from: if mixed { None } else { from_map.or(from_look.flatten()) },
                whose: match from_map {
                    _ if mixed => Whose::Mixed,
                    Some(_) => Whose::StyleOnMap,
                    None => Whose::Style,
                },
                back: Some(tr("Back to the style's")),
                note: None,
            };
            if let Some(to) = self.own_colour_row(ui, t, &row) {
                let given = to.map_or_else(|| "style".to_owned(), super::colours::hex);
                if self.edit_many("label.restyle", ids, &json!({ "halo_colour": given })) {
                    self.acted_edit(to.map_or_else(
                        || tr("The outline has its style's colour again.").to_owned(),
                        |c| trf("Outline colour: {colour}.", &[("colour", &super::colours::hex(c))]),
                    ));
                }
                return;
            }
        }
        let Some(style) = style.filter(|_| editable) else { return };
        let of = tr_text(&fantasymapcraft_tools::label::style_name(style.as_str()));
        // Theirs for every name in the style, where those with an outline of their own have the same; they give it up and follow the map's.
        // And the look's again, once the map has any.
        let mut owns = halos.iter().zip(&colours).map(|((bare, width), colour)| (*bare, *width, *colour)).filter(|(b, w, c)| *b || w.is_some() || c.is_some());
        let own = owns.next().filter(|one| owns.all(|o| o == *one));
        // Of its width and its colour only what is their own: the other stays as the style has it on this map.
        let (own_width, own_colour) = own.map_or((None, None), |(none, width, colour)| (if none { Some(0.0) } else { width }, colour));
        let mut to_style = json!({ "follow": raw });
        if let Some(width) = own_width {
            to_style["halo"] = if width == 0.0 { json!("none") } else { json!(width) };
        }
        if let Some(colour) = own_colour {
            to_style["colour"] = json!(super::colours::hex(colour));
        }
        // The map has it for their style already: what is left is that they follow it.
        let same = own.is_some() && by_map.is_some_and(|(w, c)| (own_width.is_none() || own_width == w) && (own_colour.is_none() || own_colour == c));
        let give = match (own_width, own_colour) {
            _ if same => tr("Let them follow the style's outline").to_owned(),
            (Some(0.0), _) => trf("Use no outline for every name in the style {style}", &[("style", &of)]),
            (Some(_), Some(_)) => trf("Use this width and colour for every name in the style {style}", &[("style", &of)]),
            (None, Some(_)) => trf("Use this colour for every name in the style {style}", &[("style", &of)]),
            _ => trf("Use this width for every name in the style {style}", &[("style", &of)]),
        };
        let mut offered = Vec::new();
        if own.is_some() {
            let about = if same {
                "The map gives every name in the style {style} the same outline. Without one of their own they take whatever it gives later."
            } else {
                OF_THE_STYLE
            };
            offered.push((give, about, same, to_style));
        }
        if by_map.is_some() {
            offered.push((tr("Back to the look's outline").to_owned(), OF_THE_STYLE, false, json!({ "halo": "style", "colour": "style" })));
        }
        let abouts: Vec<String> = offered.iter().map(|(_, about, ..)| trf(about, &[("style", &of)])).collect();
        let acts: Vec<Act<'_>> = offered.iter().zip(&abouts).map(|((words, ..), about)| Act::new(words.as_str()).about(about)).collect();
        let (pressed, focused) = form::buttons(ui, &self.keys, &acts);
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        let all = pressed.and_then(|i| offered.into_iter().nth(i)).map(|(_, _, follows, ask)| (ask, follows));
        if let Some((mut ask, follows)) = all {
            ask["style"] = json!(style.as_str());
            if let Some(done) = self.edit("look.outline", ask) {
                let count = |what: &str| done[what].as_u64().unwrap_or(0);
                if follows {
                    let n = count("names");
                    let said = message(&fantasymapcraft_base::Message::plural(
                        "{n} name follows the style's outline now.",
                        "{n} names follow the style's outline now.",
                        n,
                    ));
                    return self.acted_edit(format!("{said} {}", tr("Undo takes it back.")));
                }
                let of = fantasymapcraft_base::Arg::Literal(of);
                let mut said = message(
                    &fantasymapcraft_base::Message::plural("{n} name in the style {style} changed.", "{n} names in the style {style} changed.", count("names"))
                        .with("style", of),
                );
                if count("own") > 0 {
                    let kept = fantasymapcraft_base::Message::plural("{n} keeps an outline of its own.", "{n} keep an outline of their own.", count("own"));
                    said = format!("{said} {}", message(&kept));
                }
                self.acted_edit(format!("{said} {}", tr("Undo takes it back.")));
            }
        }
    }

    /// A label's text, typed: Enter or leaving the field changes it (`label.edit`), Escape puts it
    /// back; whether it has the keyboard.
    fn text_field(&mut self, ui: &mut Ui, t: &Tokens, label: egui::Id, stored: &str) -> bool {
        let field = ui.add(crate::theme::text_field(&mut self.props.text).desired_width(f32::INFINITY)).labelled_by(label);
        let keys = tr("Enter changes the text, Escape puts it back.");
        ui.ctx().accesskit_node_builder(field.id, |n| n.set_description(format!("{} {keys}", tr(ON_THE_MAP))));
        if self.props.led_to(Lead::Text) {
            take_whole(&field, self.props.text.chars().count());
        }
        if field.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if field.lost_focus() {
            let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
            if escape || self.props.text.trim().is_empty() {
                self.props.text = stored.to_owned();
            } else {
                self.commit_text();
            }
            if enter {
                field.request_focus();
            }
        }
        form::note_under(ui, t, tr(ON_THE_MAP));
        field.has_focus()
    }

    /// A symbol's X and Y, typed, committed when they let go; whether either has the keyboard.
    fn position_fields(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) -> bool {
        let Some(at) = rows.first().and_then(|r| r.at) else { return false };
        let mut focused = false;
        let mut lost = false;
        for (axis, label) in [(0usize, tr("X (map units)")), (1, tr("Y (map units)"))] {
            let text = if axis == 0 { &mut self.props.x } else { &mut self.props.y };
            let r = form::row(ui, t, label, |ui, label| ui.add(crate::theme::text_field(text).desired_width(f32::INFINITY)).labelled_by(label));
            focused |= r.has_focus();
            lost |= r.lost_focus();
        }
        if lost && !focused {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.props.x = mu_text(at[0]);
                self.props.y = mu_text(at[1]);
                return false;
            }
            self.commit_position();
        }
        focused
    }

    /// The edit commands every selected object's kind has ([`EDITS`]); for several, only those
    /// that take a list of ids. Each opens its sheet with the ids filled in.
    fn edit_commands(&mut self, ui: &mut Ui, t: &Tokens, rows: &[Row]) {
        let Some(key) = shared(rows, |r| r.edits).filter(|k| !k.is_empty()) else { return };
        let Some((_, commands)) = EDITS.iter().find(|(k, _)| *k == key) else { return };
        let ids: Vec<u64> = rows.iter().map(|r| r.id.raw()).collect();
        let mut offered = Vec::new();
        for command in *commands {
            let Some(spec) = self.registry.get(command).copied() else { continue };
            let fields = schema_form::fields(&spec.params.schema().to_value());
            let filled = if let Some(f) = fields.iter().find(|f| f.name == "ids") {
                Some((f.name.clone(), Value::from(ids.clone()).to_string()))
            } else if let ([id], Some(f)) = (ids.as_slice(), fields.iter().find(|f| f.name == "id" || f.name == "realm")) {
                Some((f.name.clone(), id.to_string()))
            } else {
                None
            };
            if let Some(filled) = filled {
                offered.push((spec.id, spec.title, filled));
            }
        }
        if offered.is_empty() {
            return;
        }
        let about = tr("Opens its command's sheet with the selection filled in.");
        let acts: Vec<Act<'_>> = offered
            .iter()
            .map(|(id, title, _)| {
                // By what its sheet is for: the choices above change the line too.
                let (words, name) = match *id {
                    "river.edit" => (tr("Every setting"), tr("Every setting of this river")),
                    "route.edit" => (tr("Every setting"), tr("Every setting of this road")),
                    "river.reseed" => (tr("Try another shape"), tr("Try another shape…")),
                    _ => (tr(title), tr(title)),
                };
                Act::new(format!("{words}…")).named(name).about(about)
            })
            .collect();
        let pressed = form::section(ui, t, ("more", tr("More")), Folds::Open, None, |ui| form::buttons(ui, &self.keys, &acts));
        let Some((pressed, focused)) = pressed else { return };
        if focused {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if let Some((id, _, (field, value))) = pressed.and_then(|i| offered.into_iter().nth(i)) {
            self.forms.entry(id).or_default().insert(field, value);
            self.open_sheet(Sheet::Command(id));
        }
    }
}

/// Whose outline a change of a style's is.
const OF_THE_STYLE: &str = "For every name in the style {style} without an outline of its own.";

/// The letter weights offered: as `label.restyle` names each, in ems, and as shown.
pub(super) const LETTERS: [(&str, Option<f64>, &str); 3] = [
    ("style", None, "As the style"),
    ("bold", Some(fantasymapcraft_tools::label::BOLD), "Bold"),
    ("heavy", Some(fantasymapcraft_tools::label::HEAVY), "Heavy"),
];

/// What a label's two fields are, which mostly read the same.
const IN_LISTS: &str = "What lists and Search call it: its text, unless you give it a name of its own.";
const ON_THE_MAP: &str = "What the map shows.";

/// Gives `field`, `long` characters of text, the keyboard with all of it selected, so typing replaces it.
fn take_whole(field: &egui::Response, long: usize) {
    field.request_focus();
    let mut state = egui::text_edit::TextEditState::load(&field.ctx, field.id).unwrap_or_default();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(long))));
    state.store(&field.ctx, field.id);
}

/// An outline of `ems` in words: the choice that gives it, else its width.
fn outline_width(ems: f64) -> String {
    let named = HALOS.iter().find(|(name, bare, width, _)| *name != "style" && if *bare { ems == 0.0 } else { *width == Some(ems) });
    named.map_or_else(|| trf("Own ({n})", &[("n", &format!("{} %", mu_text(ems * 100.0)))]), |(.., label)| tr(label).to_owned())
}

/// Where a name in one of `styles` has its outline from while it has none of its own: its text style, and which it is there where
/// `map` gives the style another than the look does.
pub(crate) fn outline_of_style(map: &Map, styles: &[fantasymapcraft_doc::RefId]) -> String {
    let own: Vec<Option<f64>> = styles.iter().map(|s| map.look().overrides.outline(s)).collect();
    match own.first().copied().flatten() {
        _ if own.iter().any(|o| *o != own[0]) => tr("As each style").to_owned(),
        Some(ems) => trf("As the style on this map ({how})", &[("how", &outline_width(ems))]),
        None => tr("As the style").to_owned(),
    }
}

/// How much ground is cleared behind a label's letters: the name `label.restyle` takes, whether none is, the width of its own, and
/// as shown.
pub(crate) const HALOS: [(&str, bool, Option<f64>, &str); 4] = [
    ("style", false, None, "As the style"),
    ("none", true, None, "None"),
    ("thin", false, Some(fantasymapcraft_tools::label::THIN_HALO), "Thin"),
    ("wide", false, Some(fantasymapcraft_tools::label::WIDE_HALO), "Wide"),
];

/// The choices of a label's alignment, as shown.
const ALIGNMENTS: [(LabelAlign, &str); 3] = [(LabelAlign::Start, "Start"), (LabelAlign::Centre, "Centre"), (LabelAlign::End, "End")];

/// One of `choices` (each with its name as shown) for the field `named`, described by `about`: a
/// radio group moved by the left and right arrows with egui's focus, as the route class choice is;
/// each choice is read as "Smooth, curve". Laid out as `ui` is (a row that wraps); `focus` gives the
/// keyboard to the choice made. Whether it has the keyboard.
pub(crate) fn choice_picker<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &Tokens,
    (named, noun): (&'static str, &'static str),
    about: Option<&'static str>,
    choices: &[(T, &str)],
    current: &mut T,
    focus: bool,
) -> bool {
    let mut focused = false;
    let mut arrow_to = None;
    let mut ids = Vec::with_capacity(choices.len());
    ui.scope(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::RadioGroup);
            n.set_label(tr(named));
            if let Some(about) = about {
                n.set_description(tr(about));
            }
        });
        for (i, (choice, label)) in choices.iter().enumerate() {
            let on = *current == *choice;
            let ink = if on { t.on_accent } else { t.text };
            let r = ui.add(egui::Button::new(RichText::new(*label).color(ink)).selected(on));
            let read = format!("{label}, {}", tr(noun));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, &read));
            ids.push(r.id);
            if on && focus {
                r.request_focus();
            }
            ui.ctx().accesskit_node_builder(r.id, |n| {
                n.set_position_in_set(i + 1);
                n.set_size_of_set(choices.len());
            });
            if r.has_focus() {
                focused = true;
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: false, escape: false, tab: false })
                });
                let (left, right) = ui.input(|k| (k.key_pressed(egui::Key::ArrowLeft), k.key_pressed(egui::Key::ArrowRight)));
                if left != right {
                    arrow_to = Some((i + if right { 1 } else { choices.len() - 1 }) % choices.len());
                }
            }
            if r.clicked() {
                *current = *choice;
            }
        }
    });
    if let Some((id, (choice, _))) = arrow_to.and_then(|i| Some((*ids.get(i)?, choices.get(i)?))) {
        ui.memory_mut(|m| m.request_focus(id));
        *current = *choice;
    }
    focused
}
