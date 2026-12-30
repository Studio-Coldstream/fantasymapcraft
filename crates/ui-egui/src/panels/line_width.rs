//! How wide roads and rivers are (D272): a number on the Road and River tools' bar for those drawn next, and a slider in
//! Properties for the road or river selected. Both speak of percent of what is usual on the map (`route::usual_width`,
//! `river::usual_width`), so a number means the same on every map; the commands get map units. A river may also be one
//! width all along instead of widening towards its mouth.

use egui::Ui;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::{LineShape, Map, Payload};
use fantasymapcraft_tools::river::{self, EVEN};
use fantasymapcraft_tools::route;
use serde_json::{Value, json};

use crate::app::{Editor, Focus, Lead};
use crate::i18n::{message, tr, trf};
use crate::panels::form;
use crate::theme::Tokens;

/// What the slider spans, in percent of the usual width.
const RANGE: std::ops::RangeInclusive<f64> = 10.0..=400.0;
const STEP: f64 = 5.0;

/// How wide the Road and River tools draw, in percent of the usual, and whether a river is as wide all along.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineWidths {
    pub road: f64,
    pub river: f64,
    pub even: bool,
}

impl Default for LineWidths {
    fn default() -> Self {
        Self { road: 100.0, river: 100.0, even: false }
    }
}

impl LineWidths {
    /// The width in map units `route.draw` is given for a road usually `usual` wide; none for the usual one.
    pub fn of_road(&self, usual: f64) -> Option<f64> {
        (self.road != 100.0).then_some(usual * self.road / 100.0)
    }

    /// The settings `river.draw` is given for a river whose mouth is usually `usual` wide.
    pub fn of_river(&self, usual: f64) -> Value {
        let mut preset = json!({});
        if self.river != 100.0 {
            preset["mouth_width"] = json!(usual * self.river / 100.0);
        }
        if self.even {
            preset["taper"] = json!(EVEN);
        }
        preset
    }
}

/// A width being dragged in Properties.
#[derive(Clone, Debug)]
pub(crate) struct Widening {
    /// The roads and rivers it is for.
    pub(crate) ids: Vec<ObjectId>,
    /// What each was when the drag began, and what all would be, in percent of the usual.
    had: Vec<f64>,
    percent: f64,
    /// The view the lines were last found unchanged in.
    pub(crate) view: ViewId,
}

impl Widening {
    /// Whether each line is as wide as when the drag began.
    pub(crate) fn stands(&self, map: &Map) -> bool {
        self.ids.iter().zip(&self.had).all(|(id, had)| width_of(map, *id).is_some_and(|(now, _)| now == *had))
    }
}

/// What `id` is of: its width in percent of the usual, and for a river whether it is as wide all along.
fn width_of(map: &Map, id: ObjectId) -> Option<(f64, Option<bool>)> {
    let Payload::Line(line) = map.object(id)?.payload() else { return None };
    let (width, usual, even) = match &line.shape {
        LineShape::Route { class, style, .. } => (route::width_of(style), route::usual_width(map, *class), None),
        LineShape::River { preset, .. } => (preset.mouth_width_mu, river::usual_width(map), Some(preset.taper <= EVEN)),
    };
    Some((width / usual * 100.0, even))
}

/// What all of `values` are, if they are alike.
pub(super) fn alike<T: PartialEq + Copy>(values: impl IntoIterator<Item = T>) -> Option<T> {
    let mut values = values.into_iter();
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

/// `rivers` rivers and `roads` roads, trails and sea routes, in words.
pub(super) fn how_many_of(rivers: usize, roads: usize) -> String {
    let of = |one: &'static str, many: &'static str, n: usize| message(&fantasymapcraft_base::Message::plural(one, many, n as u64));
    match (rivers, roads) {
        (0, k) => of("{n} road", "{n} roads", k),
        (r, 0) => of("{n} river", "{n} rivers", r),
        (r, k) => trf("{rivers} and {roads}", &[("rivers", &of("{n} river", "{n} rivers", r)), ("roads", &of("{n} road", "{n} roads", k))]),
    }
}

/// The same; nothing for one alone.
fn how_many(rivers: usize, roads: usize) -> Option<String> {
    (rivers + roads > 1).then(|| how_many_of(rivers, roads))
}

/// `said`, and for how many where they are several.
pub(super) fn said_for(said: &str, rivers: usize, roads: usize) -> String {
    how_many(rivers, roads).map_or_else(|| said.to_owned(), |n| trf("{what} For {n}.", &[("what", said), ("n", &n)]))
}

/// The same as a number to drag or type, for the tool's bar: a slider there would take a second row, and the map would move
/// under the pointer as the tool is taken.
fn number(ui: &mut Ui, percent: &mut f64, about: &str, name: &'static str) -> egui::Response {
    let number =
        egui::DragValue::new(percent).range(RANGE).clamp_existing_to_range(false).speed(2.0).fixed_decimals(0).suffix(" %").update_while_editing(false);
    let r = ui.add(number.prefix(format!("{} ", tr(name)))).on_hover_text(about);
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_label(tr(name));
        n.set_numeric_value_step(STEP);
    });
    r
}

/// Whether the river is as wide all along, as a checkbox; `mixed` for several of which only some are.
fn even_box(ui: &mut Ui, even: &mut bool, mixed: bool) -> egui::Response {
    ui.add(egui::Checkbox::new(even, tr("One width all along")).indeterminate(mixed))
        .on_hover_text(tr("Off, the river starts as a point and widens to its mouth."))
}

fn said(percent: f64) -> String {
    trf("Width {n} % of the usual.", &[("n", &format!("{percent:.0}"))])
}

impl Editor {
    /// The Road (`river`: River) tool's width, and for a river whether it is as wide all along. Whether one has the
    /// keyboard.
    pub(super) fn line_width_bar(&mut self, ui: &mut Ui, river: bool, focus: bool) -> bool {
        let mut set = self.steps.widths;
        let percent = if river { &mut set.river } else { &mut set.road };
        let about =
            if river { "How wide its mouth is, in percent of what is usual on this map." } else { "How wide it is, in percent of what is usual on this map." };
        let name = if river { "River width" } else { "Width" };
        super::wrap_if_needed(ui, super::controls_width(ui, &[&format!("{} 400 %", tr(name))]));
        let width = number(ui, percent, tr(about), name);
        let now = *percent;
        if focus {
            width.request_focus();
        }
        let mut focused = width.has_focus();
        self.steps.widths = set;
        if river {
            focused |= self.even_on_bar(ui);
        }
        // Said once it settles: on release, or at each key step.
        if width.drag_stopped() || width.changed() && !width.dragged() {
            self.say(said(now));
        }
        focused
    }

    /// Whether the next rivers are as wide all along, however they are drawn, on the bar of either tool. Whether it has the keyboard.
    pub(super) fn even_on_bar(&mut self, ui: &mut Ui) -> bool {
        let mut even = self.steps.widths.even;
        let r = even_box(ui, &mut even, false);
        if r.changed() {
            self.steps.widths.even = even;
            self.say(tr(if even { "Rivers are as wide all along." } else { "Rivers widen towards their mouth." }));
        }
        r.has_focus()
    }

    /// Keeps the width being dragged, if there is one, for the roads and rivers it was begun on. Whether nothing was refused.
    pub(crate) fn commit_width(&mut self) -> bool {
        let Some(w) = self.props.widening.take() else { return true };
        self.widen(&w.ids, w.percent)
    }

    /// Makes the roads and rivers `ids` `percent` of the usual width, in one undo step. Whether it was not refused.
    fn widen(&mut self, ids: &[ObjectId], percent: f64) -> bool {
        let Some(map) = self.session.view().0 else { return true };
        let lines: Vec<(f64, Option<bool>)> = ids.iter().filter_map(|id| width_of(map, *id)).collect();
        if lines.iter().all(|(had, _)| *had == percent) {
            return true;
        }
        let rivers = lines.iter().filter(|(_, even)| even.is_some()).count();
        let kept = self.edit_many("route.restyle", ids, &json!({ "width": percent }));
        if kept {
            self.acted_edit(said_for(&said(percent), rivers, lines.len() - rivers));
        }
        kept
    }

    /// The width in Properties of the roads and rivers `ids`, changed as one step when the slider lets go
    /// or a number is entered; Escape and Undo put back one being dragged. Where they differ that is said, and what is chosen
    /// goes to all.
    pub(super) fn line_width_rows(&mut self, ui: &mut Ui, t: &Tokens, ids: &[ObjectId]) {
        let (Some(map), view) = self.session.view() else { return };
        let lines: Vec<(f64, Option<bool>)> = ids.iter().filter_map(|id| width_of(map, *id)).collect();
        let editable = !ids.iter().any(|id| crate::canvas::points::is_object_locked(map, *id));
        let one = alike(lines.iter().map(|(width, _)| *width));
        let evens: Vec<bool> = lines.iter().filter_map(|(_, even)| *even).collect();
        let roads = lines.len() - evens.len();
        // Among theirs, where they differ.
        let among = lines.iter().map(|(width, _)| width).sum::<f64>() / lines.len().max(1) as f64;
        let dragged = self.props.widening.as_ref().filter(|w| w.ids == ids).map(|w| w.percent);
        let mut percent = dragged.or(one).unwrap_or(among.round());
        let about = match (evens.len(), roads) {
            (1, 0) => "How wide its mouth is, in percent of what is usual on this map.",
            (0, 1) => "How wide it is, in percent of what is usual on this map.",
            (_, 0) => "How wide the mouth of each is, in percent of what is usual on this map.",
            (0, _) => "How wide each is, in percent of what is usual for its kind on this map.",
            _ => "How wide each is, a river at its mouth, in percent of what is usual for its kind on this map.",
        };
        // Its id is the objects': a drag never goes on to another one's slider.
        let scope = ui.make_persistent_id(("line-width", ids));
        let mixed = one.is_none() && dragged.is_none();
        let shown = |v: f64| format!("{v:.0} %");
        let amount = form::Amount {
            name: tr("Width"),
            about: tr(about),
            range: RANGE,
            step: Some(STEP),
            shown: &shown,
            told: &shown,
            unit: "%",
            mixed,
            enabled: editable,
        };
        let (width, even) = ui
            .scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
                let line = form::Row { label: tr("Width"), how: one.is_none().then(|| tr("mixed")), ..Default::default() };
                let width = form::row(ui, t, line, |ui, _| {
                    let room = form::Room::of(ui);
                    form::amount(ui, t, &amount, room, &mut percent).response
                });
                // Where some are and some are not, the box is neither, and a click makes all of them so.
                let even = (!evens.is_empty()).then(|| {
                    let all = alike(evens.iter().copied());
                    let mut even = all.unwrap_or(false);
                    let for_some = (roads > 0).then(|| how_many_of(evens.len(), 0));
                    let line = form::Row { note: for_some.as_deref(), ..form::Row::default() };
                    let r = form::row(ui, t, line, |ui, _| ui.add_enabled_ui(editable, |ui| even_box(ui, &mut even, all.is_none())).inner);
                    (r, even)
                });
                (width, even)
            })
            .inner;
        if self.props.led_to(Lead::Width) {
            width.request_focus();
        }
        if width.has_focus() || even.as_ref().is_some_and(|(r, _)| r.has_focus()) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        // A drag's Escape is the width's alone: the canvas would clear the selection by it.
        let dragging = width.dragged() || width.drag_stopped();
        let escape = dragging && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if std::mem::take(&mut self.props.width_dropped) || escape {
            if width.dragged() {
                ui.ctx().stop_dragging();
            }
            if self.props.widening.take().is_some() {
                self.say(tr("The width was put back."));
            }
        } else if width.drag_stopped() {
            self.commit_width();
        } else if width.dragged() {
            if width.changed() {
                self.props.widening = Some(Widening { ids: ids.to_vec(), had: lines.iter().map(|(width, _)| *width).collect(), percent, view });
            }
        } else if width.changed() {
            self.widen(ids, percent);
        }
        if let Some((r, even)) = even
            && r.changed()
            && self.edit_many("route.restyle", ids, &json!({ "even": even }))
        {
            let said = match (even, evens.len()) {
                (true, 1) => "The river is as wide all along.",
                (false, 1) => "The river widens towards its mouth.",
                (true, _) => "The rivers are as wide all along.",
                (false, _) => "The rivers widen towards their mouth.",
            };
            self.acted_edit(said_for(tr(said), evens.len(), 0));
        }
    }
}
