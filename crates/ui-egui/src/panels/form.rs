//! The one layout of the settings panel, "Properties" (D310): a column of labels and a column of controls, in sections that fold.
//!
//! Every section is made of the same few parts, and none places its own widths:
//!
//! - [`Grid`]: how wide the two columns are in a panel of a given width. Below [`STACKED`] the labels stand above their controls,
//!   the whole panel at once.
//! - [`section`]: a rule, a strong heading that folds its rows away and stays folded, and for how many of a mixed choice it goes.
//! - [`row`]: a label and its controls; how the selected stand ("Banks: mixed") in the label, and a note under the control.
//! - [`amount`]: a slider and a number at the right edge, as the tools' bar has them too.
//! - [`strip`]: one of a few, joined, the chosen one filled.
//! - [`buttons`]: things to do, in two equal columns, each with its keys at its right edge.
//!
//! What does not fit wraps or takes a row of its own; nothing is cut.

use egui::{Align, Color32, CornerRadius, Key, Layout, Modifiers, Rect, Response, RichText, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::i18n::{tr, trf};
use crate::panels::kind_pictures::{self, About, AboutOf};
use crate::theme::Tokens;

/// Below this width the labels stand above their controls.
pub(crate) const STACKED: f32 = 290.0;
/// Between a label and its control, a slider and its number, two buttons.
pub(crate) const GAP: f32 = 8.0;
/// Between two rows.
const ROWS: f32 = 4.0;
/// Between a control and what stands under it.
const NOTE: f32 = 2.0;
/// A number's field.
pub(crate) const VALUE: f32 = 72.0;
/// Before a section's rule.
const APART: f32 = 8.0;
/// The room a heading's triangle takes.
const FOLD: f32 = 16.0;

/// The columns of a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grid {
    /// The labels' width, and the controls' beside or below them.
    pub label: f32,
    pub control: f32,
    pub stacked: bool,
}

impl Grid {
    /// Those of a panel `width` wide.
    pub fn of(width: f32) -> Grid {
        if width < STACKED {
            return Grid { label: width, control: width, stacked: true };
        }
        let label = (0.35 * width).clamp(88.0, 160.0).round();
        Grid { label, control: width - label - GAP, stacked: false }
    }
}

/// Spaces the rows of a panel, `ui`, that is made of these parts.
pub(crate) fn begin(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = ROWS;
}

/// A row's label, with how the selected stand where no one value says it, and a note under its control.
#[derive(Default)]
pub(crate) struct Row<'a> {
    pub label: &'a str,
    /// "mixed".
    pub how: Option<&'a str>,
    /// Shown under the control, and what a screen reader is told of the row.
    pub note: Option<&'a str>,
    /// What it is told where that is shown otherwise.
    pub told: Option<&'a str>,
}

impl<'a> From<&'a str> for Row<'a> {
    fn from(label: &'a str) -> Self {
        Row { label, ..Row::default() }
    }
}

/// "Banks: mixed".
pub(crate) fn headed(what: &str, how: Option<&str>) -> String {
    how.map_or_else(|| what.to_owned(), |how| format!("{what}: {how}"))
}

/// Makes `ui` a group to a screen reader, called `name` and described by `words`.
pub(crate) fn in_group(ui: &Ui, name: &str, words: Option<&str>) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(egui::accesskit::Role::Group);
        n.set_label(name);
        if let Some(words) = words {
            n.set_description(words);
        }
    });
}

/// A size, `factor` times the usual, as every panel shows it, in whole percents: "100 %", "63 %". The number itself is kept
/// whole until another is typed.
pub(crate) fn percent(factor: f64) -> String {
    format!("{} %", (factor * 1e2).round())
}

/// The same as a message says what a size became: "62.5 %".
pub(crate) fn percent_whole(factor: f64) -> String {
    format!("{} %", (factor * 1e4).round() / 1e2)
}

/// `text` without the `unit` after it.
pub(crate) fn bare<'a>(text: &'a str, unit: &str) -> &'a str {
    let text = text.trim();
    if unit.is_empty() { text } else { text.strip_suffix(unit).unwrap_or(text).trim_end() }
}

/// Keeps the "%" after the number typed in `text`, so that a plain 2 is seen to be two percent before it is taken. "×2" is
/// another way to write a size and is left as it is.
pub(crate) fn keep_percent(text: &mut String) {
    if text.contains(['×', 'x', 'X']) {
        return;
    }
    let number: String = text.chars().filter(|c| *c != '%').collect();
    let number = number.trim_end();
    if number.is_empty() {
        text.clear();
    } else if number.contains(|c: char| c.is_ascii_digit()) {
        *text = format!("{number} %");
    }
}

/// The size written in `text`, as a factor: "150" and "150 %" are one and a half times the usual, and so is "×1.5".
pub(crate) fn factor(text: &str) -> Option<f64> {
    // A decimal comma, as every other number here takes.
    let text = text.trim().replace(',', ".");
    let factor = match text.strip_prefix(['×', 'x', 'X']) {
        Some(times) => times.trim().parse::<f64>().ok(),
        None => text.trim_end_matches('%').trim().parse::<f64>().ok().map(|n| n / 100.0),
    };
    factor.filter(|n| n.is_finite())
}

/// A row: its label, and `add`'s controls in their column, given the label's id to be named by. A label of no words leaves its
/// column empty.
pub(crate) fn row<'a, R>(ui: &mut Ui, t: &Tokens, of: impl Into<Row<'a>>, add: impl FnOnce(&mut Ui, egui::Id) -> R) -> R {
    let of = of.into();
    ui.scope(|ui| {
        let name = headed(of.label, of.how);
        let told = of.told.or(of.note);
        if of.how.is_some() || told.is_some() && !of.label.is_empty() {
            in_group(ui, &name, told);
        }
        let grid = Grid::of(ui.available_width());
        let (at, line) = (ui.cursor().min, ui.spacing().interact_size.y);
        let column = |x: f32, y: f32, wide: f32| {
            let foot = ui.max_rect().bottom().max(y + line);
            UiBuilder::new().max_rect(Rect::from_min_max(pos2(x, y), pos2(x + wide, foot))).layout(Layout::top_down(Align::LEFT))
        };
        let (left, beside) = (column(at.x, at.y, grid.label), at.x + if grid.stacked { 0.0 } else { grid.label + GAP });
        let mut words = ui.new_child(left);
        let mut label = egui::Id::NULL;
        if !name.is_empty() {
            if !grid.stacked {
                // Its first line beside the middle of the first control.
                words.add_space(((line - words.text_style_height(&egui::TextStyle::Body)) / 2.0).max(0.0));
            }
            let r = words.add(egui::Label::new(RichText::new(of.label).color(t.text)).wrap());
            label = r.id;
            if of.how.is_some() {
                // Shown with the values, below; heard as one with the label.
                words.ctx().accesskit_node_builder(r.id, |n| n.set_value(name.as_str()));
            }
        }
        let under = grid.stacked && !name.is_empty();
        let top = if under { words.min_rect().bottom() + 2.0 } else { at.y };
        let column = UiBuilder::new()
            .max_rect(Rect::from_min_max(pos2(beside, top), pos2(beside + grid.control, ui.max_rect().bottom().max(top + line))))
            .layout(Layout::top_down(Align::LEFT));
        let mut control = ui.new_child(column);
        // What stands under a control is its own.
        control.spacing_mut().item_spacing.y = NOTE;
        let out = add(&mut control, label);
        if let Some(how) = of.how {
            let how = control.painter().layout_no_wrap(how.to_owned(), egui::TextStyle::Small.resolve(control.style()), t.text_dim);
            let (rect, _) = control.allocate_exact_size(how.size(), egui::Sense::hover());
            control.painter().galley(rect.min, how, t.text_dim);
        }
        if let Some(note) = of.note {
            note_under(&mut control, t, note);
        }
        let foot = words.min_rect().bottom().max(control.min_rect().bottom());
        ui.allocate_rect(Rect::from_min_max(at, pos2(beside + grid.control, foot)), egui::Sense::hover());
        out
    })
    .inner
}

/// A dim line of small words under a control.
pub(crate) fn note_under(ui: &mut Ui, t: &Tokens, note: &str) -> Response {
    ui.add(egui::Label::new(RichText::new(note).small().color(t.text_dim)).wrap())
}

/// Dim words across the panel.
pub(crate) fn words(ui: &mut Ui, t: &Tokens, words: &str) -> Response {
    ui.add(egui::Label::new(RichText::new(words).color(t.text_dim)).wrap())
}

/// A value to read, no control: heard as "Shape: Box". Where the selected differ (none) that is the value.
pub(crate) fn value(ui: &mut Ui, t: &Tokens, field: &str, shown: Option<&str>) {
    value_for(ui, t, field, shown, None);
}

/// [`value`], with a `note` under it.
pub(crate) fn value_for(ui: &mut Ui, t: &Tokens, field: &str, shown: Option<&str>, note: Option<&str>) {
    row(ui, t, Row { label: field, note, ..Row::default() }, |ui, _| {
        let line = ui.spacing().interact_size.y;
        ui.add_space(((line - ui.text_style_height(&egui::TextStyle::Body)) / 2.0).max(0.0));
        let r = ui.add(egui::Label::new(shown.unwrap_or(tr("mixed"))).wrap());
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_value(format!("{field}: {}", shown.unwrap_or(tr("mixed")))));
    });
}

/// To which of the selected objects a section or a row goes: `n` of `all`, those with `what`.
#[derive(Clone, Debug, Default)]
pub(crate) struct For {
    pub n: usize,
    pub all: usize,
    /// In a sentence, a translation key: "symbols and names".
    pub what: &'static str,
    /// Beside a heading that does not say it: "symbols, names".
    pub short: String,
}

impl For {
    /// That in words, where it is not all of them.
    pub fn words(&self) -> Option<String> {
        let For { n, all, what, .. } = self;
        (n < all).then(|| {
            trf(
                "For {n} of the {all} selected: {what}.",
                &[("n", &crate::i18n::integer(*n as u64)), ("all", &crate::i18n::integer(*all as u64)), ("what", tr(what))],
            )
        })
    }

    /// The same beside a heading.
    fn count(&self) -> Option<String> {
        let (n, all) = (crate::i18n::integer(self.n as u64), crate::i18n::integer(self.all as u64));
        (self.n < self.all).then(|| match self.short.as_str() {
            "" => trf("{n} of {all}", &[("n", &n), ("all", &all)]),
            what => trf("{n} of {all}: {what}", &[("n", &n), ("all", &all), ("what", what)]),
        })
    }
}

/// How a section folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Folds {
    /// Not at all: its heading is no button.
    Never,
    /// Open until it is folded.
    Open,
    /// Folded until it is opened.
    Closed,
}

/// Paints `text` strong. The fonts have one weight: drawn twice, a hair apart, it is the heavier of the two.
pub(crate) fn strong(ui: &Ui, at: egui::Pos2, text: &std::sync::Arc<egui::Galley>, ink: Color32) {
    ui.painter().galley(at, text.clone(), ink);
    ui.painter().galley(at + vec2(0.5, 0.0), text.clone(), ink);
}

/// A rule across the panel with room before it, as before every section.
pub(crate) fn rule(ui: &mut Ui, t: &Tokens) {
    ui.add_space(APART);
    let (_, line) = ui.allocate_space(vec2(ui.available_width(), 1.0));
    ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, t.card_border));
}

fn folded_id(key: &str) -> egui::Id {
    egui::Id::unique(("settings section folded", key))
}

/// Whether the section `key`, open at first, was folded.
pub(crate) fn folded(ctx: &egui::Context, key: &str) -> bool {
    ctx.data(|d| d.get_temp::<bool>(folded_id(key))).unwrap_or(false)
}

/// Opens the section `key`: something in it is to have the keyboard.
pub(crate) fn unfold(ctx: &egui::Context, key: &str) {
    ctx.data_mut(|d| d.insert_temp(folded_id(key), false));
}

/// A section of the panel headed `title`: a rule, the heading with what it goes for (`goes`) at its end, and its rows unless it is
/// folded, which is kept by its `key` as long as the program runs. One named group, so it is heard as the keyboard comes into it.
pub(crate) fn section<R>(
    ui: &mut Ui,
    t: &Tokens,
    (key, title): (&'static str, &str),
    folds: Folds,
    goes: Option<&For>,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    rule(ui, t);
    first_section(ui, t, (key, title), folds, goes, add)
}

/// [`section`] without the rule: the first under a panel's own line.
pub(crate) fn first_section<R>(
    ui: &mut Ui,
    t: &Tokens,
    (key, title): (&'static str, &str),
    folds: Folds,
    goes: Option<&For>,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    // Its ids are its own, whatever is shown above it.
    let scope = ui.make_persistent_id(("section", key));
    ui.scope_builder(UiBuilder::new().scope_id(scope), |ui| {
        let words = goes.and_then(For::words);
        in_group(ui, title, words.as_deref());
        let kept = folded_id(key);
        let mut open = folds == Folds::Never || ui.data(|d| d.get_temp::<bool>(kept)).map_or(folds == Folds::Open, |folded| !folded);
        if heading(ui, t, title, (folds != Folds::Never).then_some(open), goes.and_then(For::count).as_deref(), words.as_deref()) {
            open = !open;
            ui.data_mut(|d| d.insert_temp(kept, !open));
            ui.ctx().request_repaint();
        }
        open.then(|| add(ui))
    })
    .inner
}

/// A section's heading: a button with a triangle where it folds (`open`), `count` at its end, or below it where both do not fit.
/// Whether it was pressed.
fn heading(ui: &mut Ui, t: &Tokens, title: &str, open: Option<bool>, count: Option<&str>, about: Option<&str>) -> bool {
    let body = egui::TextStyle::Body.resolve(ui.style());
    let (wide, line) = (ui.available_width(), ui.spacing().interact_size.y);
    let indent = if open.is_some() { FOLD } else { 0.0 };
    let count = count.map(|c| ui.painter().layout(c.to_owned(), egui::TextStyle::Small.resolve(ui.style()), t.text_dim, wide - indent));
    let name = ui.painter().layout(title.to_owned(), egui::FontId::new(body.size * 1.05, body.family), t.text, wide - indent - 1.0);
    let beside = count.as_ref().is_none_or(|c| c.rows.len() == 1 && indent + name.size().x + 2.0 * GAP + c.size().x <= wide);
    let first = name.size().y.max(line);
    let high = first + if beside { 0.0 } else { count.as_ref().map_or(0.0, |c| c.size().y + 2.0) };
    let (rect, r) = ui.allocate_exact_size(vec2(wide, high), if open.is_some() { egui::Sense::click() } else { egui::Sense::hover() });
    let at = pos2(rect.left() + indent, rect.top() + (first - name.size().y) / 2.0);
    let painter = ui.painter();
    if let Some(open) = open {
        let middle = pos2(rect.left() + 5.0, rect.top() + first / 2.0);
        let points = if open { [vec2(-4.0, -2.0), vec2(4.0, -2.0), vec2(0.0, 3.0)] } else { [vec2(-2.0, -4.0), vec2(3.0, 0.0), vec2(-2.0, 4.0)] };
        painter.add(egui::Shape::convex_polygon(points.map(|p| middle + p).to_vec(), t.text, Stroke::NONE));
        if r.hovered() {
            painter.hline(at.x..=at.x + name.size().x, at.y + name.size().y, Stroke::new(1.0, t.text));
        }
        if r.has_focus() {
            painter.rect_stroke(rect.expand2(vec2(3.0, 0.0)), t.r(), Stroke::new(2.0, t.text), egui::StrokeKind::Inside);
        }
    }
    strong(ui, at, &name, t.text);
    if let Some(count) = count {
        let y = if beside { rect.top() + (first - count.size().y) / 2.0 } else { rect.top() + first };
        let x = if beside { rect.right() - count.size().x } else { at.x };
        painter.galley(pos2(x, y), count, t.text_dim);
    }
    r.widget_info(|| egui::WidgetInfo::labeled(if open.is_some() { egui::Role::Button } else { egui::Role::Label }, true, title));
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_label(title);
        match open {
            Some(open) => n.set_expanded(open),
            None => n.set_role(egui::accesskit::Role::Heading),
        }
        if let Some(about) = about {
            n.set_description(about);
        }
    });
    r.clicked()
}

/// Between the parts of a colour's row.
pub(crate) const NEAR: f32 = 4.0;
/// A colour's swatch, and the field with its value.
pub(crate) const SWATCH: f32 = 28.0;
const HEX: f32 = 98.0;

/// What a colour's value has of its field.
pub(crate) fn hex_width(ui: &Ui) -> f32 {
    HEX - 2.0 * ui.spacing().button_padding.x
}

/// The field of a colour's value; `mixed`: those selected have several.
pub(crate) fn hex_field(ui: &mut Ui, text: &mut String, mixed: bool) -> Response {
    // As wide for "#110c0759", which lets something through, as for every other, so that what stands beside them is in one column.
    let field = crate::theme::text_field(text).desired_width(hex_width(ui));
    crate::theme::add_field(ui, if mixed { field.hint_text("—") } else { field })
}

/// Where a colour is from, in dim words in the rest of its line; given back where it does not fit there, to stand under it.
pub(crate) fn beside<'a>(ui: &mut Ui, t: &Tokens, from: Option<&'a str>) -> Option<&'a str> {
    let from = from?;
    let font = egui::TextStyle::Small.resolve(ui.style());
    if ui.painter().layout_no_wrap(from.to_owned(), font, t.text_dim).size().x > ui.available_width() {
        return Some(from);
    }
    ui.add(egui::Label::new(RichText::new(from).small().color(t.text_dim)).extend());
    None
}

/// Where a number's field, `wide` points of the line, has its number: at its right edge.
///
/// While one types in it its `unit`, where its number is shown with one, stands beside what is typed, which `add` is told to
/// show without it.
pub(crate) fn number_field<R>(ui: &mut Ui, t: &Tokens, wide: f32, unit: &str, add: impl FnOnce(&mut Ui, bool) -> R) -> R {
    let line = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(vec2(wide, line), Layout::right_to_left(Align::Center).with_main_align(Align::Max), |ui| {
        as_field(ui, t);
        ui.spacing_mut().interact_size.x = wide;
        let id = ui.next_auto_id();
        let typing = !unit.is_empty() && ui.memory(|m| m.has_focus(id));
        if typing {
            let said = ui.painter().layout_no_wrap(unit.to_owned(), egui::TextStyle::Button.resolve(ui.style()), t.text);
            let room = said.size().x + 2.0 * NOTE;
            let at = ui.max_rect();
            without_unit(ui, unit);
            ui.add_space(room);
            ui.spacing_mut().interact_size.x = wide - room;
            ui.spacing_mut().item_spacing.x = 0.0;
            let out = add(ui, true);
            let times = as_times(ui, at.with_max_x(at.right() - room));
            if !times {
                ui.painter().galley(pos2(at.right() - NOTE - said.size().x, at.center().y - said.size().y / 2.0), said, t.text);
            }
            let told = match unit {
                _ if times => "",
                "%" => tr("In percent."),
                "°" => tr("In degrees."),
                _ => "",
            };
            ui.data_mut(|d| d.insert_temp(unit_id(id), told));
            return out;
        }
        add(ui, false)
    })
    .inner
}

/// Takes `unit` out of what is typed or pasted while a field has the keyboard, beside which it stands already.
fn without_unit(ui: &Ui, unit: &str) {
    use egui::Event;
    ui.input_mut(|i| {
        for e in &mut i.events {
            if let Event::Text(text) | Event::Paste(text) = e {
                *text = text.replace(unit, "");
            }
        }
        i.events.retain(|e| !matches!(e, Event::Text(text) | Event::Paste(text) if text.is_empty()));
    });
}

/// Whether what the field drawn in `at` has in it is written as "×2", a factor, which has no unit. Read from what was just drawn
/// there: egui keeps the text being typed to itself.
fn as_times(ui: &Ui, at: Rect) -> bool {
    let layer = ui.layer_id();
    ui.ctx().graphics(|g| {
        let drawn = g.get(layer).into_iter().flat_map(|list| list.all_entries());
        let words = drawn.filter_map(|s| match &s.shape {
            egui::Shape::Text(text) if at.contains(text.pos) => Some(text.galley.text()),
            _ => None,
        });
        words.last().is_some_and(|text| text.contains(['×', 'x', 'X']))
    })
}

/// Which unit stands beside what is typed in the field `id`, for who does not see it.
fn unit_id(id: egui::Id) -> egui::Id {
    id.with("unit beside it")
}

/// What is told `about` a number's field, with its unit while one types in it: the text one edits has none.
pub(crate) fn told_unit(ui: &Ui, id: egui::Id, about: &str) -> String {
    match ui.data(|d| d.get_temp::<&'static str>(unit_id(id))) {
        Some(unit) if ui.memory(|m| m.has_focus(id)) => format!("{unit} {about}").trim_end().to_owned(),
        _ => about.to_owned(),
    }
}

/// How a number's field looks: as one that is typed in.
pub(crate) fn as_field(ui: &mut Ui, t: &Tokens) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.weak_bg_fill = t.field;
    w.hovered.weak_bg_fill = t.field;
}

/// A number with a slider ([`amount`]).
pub(crate) struct Amount<'a> {
    /// As read, and shown before it where it has a label.
    pub name: &'a str,
    /// What is told of it, on hover too.
    pub about: &'a str,
    pub range: std::ops::RangeInclusive<f64>,
    /// What an arrow key adds; none: the caller takes the steps ([`Set::steps`]) for itself, on a slider that has as much of
    /// its length for a small number's double as for a large one's.
    pub step: Option<f64>,
    /// The number as its field shows it, and as it is told.
    pub shown: &'a dyn Fn(f64) -> String,
    pub told: &'a dyn Fn(f64) -> String,
    /// What may be written after it: "%", "map units".
    pub unit: &'a str,
    /// Those it is for differ: the field is a dash and the slider has no handle, until it is changed.
    pub mixed: bool,
    pub enabled: bool,
}

/// How long the slider and how wide the field of an [`amount`] are, and the room between them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    /// 0 for the field alone.
    pub rail: f32,
    pub field: f32,
    pub gap: f32,
}

impl Room {
    /// Those of the panel's control column, `ui`.
    pub fn of(ui: &Ui) -> Room {
        Room { rail: (ui.available_width() - VALUE - GAP).max(crate::theme::TARGET), field: VALUE, gap: GAP }
    }
}

/// What was done to an [`amount`].
pub(crate) struct Set {
    /// The slider and the field as one: the id of the one with the keyboard, else the slider's.
    pub response: Response,
    /// The arrow steps taken, up less down, where the caller takes them.
    pub steps: i32,
    /// The number typed as the field was let go, which may be past the range; an error for what is no number.
    pub typed: Option<Result<f64, ()>>,
}

/// The arrow keys and a screen reader's steps meant for the control `id`, taken from the input: `up` less `down`.
fn steps_of(ui: &Ui, id: egui::Id, down: Key, up: Key) -> i32 {
    use egui::accesskit::Action;
    if !ui.is_enabled() {
        return 0;
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let steps = |n: usize| i32::try_from(n).unwrap_or(0);
    ui.input_mut(|i| {
        let mut by = 0;
        if focused {
            by += steps(i.count_and_consume_key(Modifiers::NONE, up)) - steps(i.count_and_consume_key(Modifiers::NONE, down));
        }
        let asked = |action| i.num_accesskit_action_requests(id, action);
        by += steps(asked(Action::Increment)) - steps(asked(Action::Decrement));
        let node = id.accesskit_id();
        i.events.retain(
            |e| !matches!(e, egui::Event::AccessKitActionRequest(r) if r.target_node == node && matches!(r.action, Action::Increment | Action::Decrement)),
        );
        by
    })
}

/// A slider and a field for the number `value`, which end at the right edge of their `room`. The arrow keys step it by its own
/// step, Home and End on the slider take its ends; in the field Enter keeps what is typed and Escape puts the number back.
pub(crate) fn amount(ui: &mut Ui, t: &Tokens, a: &Amount<'_>, room: Room, value: &mut f64) -> Set {
    let (least, most) = (*a.range.start(), *a.range.end());
    let began = *value;
    let typed = std::cell::Cell::new(None);
    let refused = std::cell::RefCell::new(None);
    let told = |v: f64| if a.mixed && v == began { tr("Mixed").to_owned() } else { (a.told)(v) };
    let (mut steps, mut stepped) = (0, false);
    let set = ui.scope(|ui| {
        if !a.enabled {
            ui.disable();
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = room.gap;
            // The slider's id, as it was drawn last: it lays itself out, and is asked for its keys before it takes them.
            let kept = ui.unique_id().with("slider");
            let id = ui.data(|d| d.get_temp::<egui::Id>(kept)).unwrap_or(egui::Id::NULL);
            let slid = steps_of(ui, id, Key::ArrowLeft, Key::ArrowRight);
            if ui.is_enabled() && ui.memory(|m| m.has_focus(id)) {
                let end = ui.input_mut(|i| [(Key::Home, least), (Key::End, most)].into_iter().find(|(k, _)| i.consume_key(Modifiers::NONE, *k)));
                if let Some((_, to)) = end {
                    (*value, stepped) = (to, true);
                }
            }
            let slider = (room.rail > 0.0).then(|| {
                ui.scope(|ui| {
                    ui.spacing_mut().slider_width = room.rail;
                    let still = super::by_pointer(ui.ctx()) && !ui.ctx().is_being_dragged(id);
                    let v = ui.visuals_mut();
                    // A rail and a fill from the theme's tokens, 3:1 against the sheet and the bar (rule 21).
                    v.widgets.inactive.bg_fill = t.field_border;
                    v.selection.bg_fill = t.marker;
                    // The keyboard's ring and colour only once a key is used, as every tile has them.
                    if still {
                        v.widgets.active = v.widgets.inactive;
                    }
                    let mut slider = egui::Slider::new(&mut *value, a.range.clone()).show_value(false).clamping(egui::SliderClamping::Edits);
                    slider = match a.step {
                        Some(step) => slider.step_by(step),
                        None => slider.logarithmic(true).smallest_positive(least.max(f64::MIN_POSITIVE)),
                    };
                    if a.mixed {
                        // No handle: there is no one place for it.
                        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
                            (w.fg_stroke, w.expansion) = (Stroke::NONE, 0.0);
                            w.bg_fill = Color32::TRANSPARENT;
                        }
                        v.widgets.inactive.bg_fill = t.field_border;
                        slider = slider.handle_shape(egui::style::HandleShape::Rect { aspect_ratio: 0.0 });
                    }
                    ui.add(slider.trailing_fill(!a.mixed))
                })
                .inner
            });
            if let Some(slider) = &slider {
                ui.data_mut(|d| d.insert_temp(kept, slider.id));
                if a.mixed {
                    // Paler than a rail with a number on it, its edge 3:1 all the same.
                    let rail = Rect::from_center_size(slider.rect.center(), vec2(slider.rect.width(), ui.spacing().slider_rail_height));
                    let edge = Stroke::new(1.0, t.field_border);
                    ui.painter().rect(rail, ui.visuals().widgets.inactive.corner_radius, t.card, edge, egui::StrokeKind::Inside);
                    ui.painter().rect_filled(rail.shrink(1.0), ui.visuals().widgets.inactive.corner_radius, t.field_border.gamma_multiply(0.35));
                }
                if a.mixed && slider.has_focus() {
                    ui.painter().rect_stroke(slider.rect, t.r(), Stroke::new(2.0, t.text), egui::StrokeKind::Inside);
                }
            }
            // In the frame after Enter or Escape let the field go egui reads what was typed once more.
            let settled = ui.data_mut(|d| d.remove_temp::<bool>(kept.with("settled"))).unwrap_or(false);
            // Beside the number only where it is shown with it.
            let unit = if (a.shown)(least).ends_with(a.unit) { a.unit } else { "" };
            let shown_as = |v: f64, typing: bool| {
                let shown = (a.shown)(v);
                if typing { bare(&shown, unit).to_owned() } else { shown }
            };
            let field = number_field(ui, t, room.field, unit, |ui, typing| {
                let edited = edited(ui, ui.next_auto_id());
                steps = slid + steps_of(ui, ui.next_auto_id(), Key::ArrowDown, Key::ArrowUp);
                if let Some(step) = a.step.filter(|_| steps != 0) {
                    (*value, stepped) = ((*value + f64::from(steps) * step).clamp(least.min(*value), most.max(*value)), true);
                }
                // Across the field it goes as far as across the slider, or by a share of itself.
                let speed = if a.step.is_some() { (most - least) / f64::from(room.rail.max(100.0)) } else { (value.abs() * 0.01).max(1e-3) };
                let whole = a.step.is_some_and(|s| s >= 1.0);
                ui.add(
                    egui::DragValue::new(&mut *value)
                        .range(a.range.clone())
                        .clamp_existing_to_range(false)
                        .speed(speed)
                        .update_while_editing(false)
                        .custom_formatter(move |v, _| if a.mixed && v == began { "—".to_owned() } else { shown_as(v, typing) })
                        .custom_parser(|text| {
                            // Left as it was shown and never edited, the number stays, whatever is rounded away as it is shown.
                            let as_shown = if a.mixed { text.trim() == "—" } else { bare(text, unit) == bare(&(a.shown)(began), unit) };
                            if settled || as_shown && !edited {
                                return None;
                            }
                            let number = number(text, a.unit).map(|v| if whole { v.round() } else { v });
                            typed.set(Some(number.ok_or(())));
                            if number.is_none() {
                                refused.replace(Some(text.trim().to_owned()));
                            }
                            number
                        }),
                )
            });
            if field.lost_focus() {
                ui.data_mut(|d| d.insert_temp(kept.with("settled"), true));
            }
            (slider, field)
        })
        .inner
    });
    let (slider, field) = set.inner;
    if let Some(text) = refused.take() {
        let why = trf("{name}: “{text}” is not a number. Nothing was changed.", &[("name", a.name), ("text", &text)]);
        ui.ctx().data_mut(|d| d.insert_temp(refused_id(), why));
    }
    let words = told(*value);
    let typing = field.has_focus();
    for r in slider.iter().chain([&field]) {
        let described = told_unit(ui, r.id, a.about);
        ui.ctx().accesskit_node_builder(r.id, |n| {
            n.set_label(a.name);
            n.set_description(described.as_str());
            // The field says itself what is typed in it.
            if !typing || r.id != field.id {
                n.set_value(words.as_str());
            }
            if let Some(step) = a.step {
                n.set_numeric_value_step(step);
            }
        });
    }
    let hint = |r: Response| if a.enabled { r.on_hover_text(a.about) } else { r.on_disabled_hover_text(a.about) };
    let field = hint(field);
    let mut response = match slider.map(hint) {
        Some(slider) if !(field.gained_focus() || field.has_focus() || field.lost_focus()) => slider.union(field),
        Some(slider) => field.union(slider),
        None => field,
    };
    let typed = typed.take();
    // The number it began with is a choice too, once it is typed: for several that differ, or for one that is only near it.
    if stepped && *value != began || typed == Some(Ok(began)) {
        response.mark_changed();
    }
    Set { response, steps, typed }
}

/// Whether the text of the field `id`, about to be drawn, was edited since it took the keyboard: also where it reads as it did.
pub(crate) fn edited(ui: &Ui, id: egui::Id) -> bool {
    use egui::Event;
    let key = id.with("edited");
    let edits = |e: &Event| match e {
        Event::Text(text) | Event::Paste(text) => !text.is_empty(),
        Event::Cut | Event::Key { key: Key::Backspace | Key::Delete, pressed: true, .. } | Event::Ime(egui::ImeEvent::Commit(_)) => true,
        _ => false,
    };
    // Kept while it has the keyboard, and asked once more as it has just let it go, for what was typed in it.
    let before = ui.data_mut(|d| d.remove_temp::<bool>(key)).unwrap_or(false);
    if !ui.memory(|m| m.has_focus(id)) {
        return before;
    }
    let now = before || ui.input(|i| i.events.iter().any(edits));
    ui.data_mut(|d| d.insert_temp(key, now));
    now
}

fn refused_id() -> egui::Id {
    egui::Id::unique("settings number refused")
}

/// Why what was typed for a number was not taken in this frame, to be said.
pub(crate) fn refused(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp(refused_id()))
}

/// A number as typed, with its `unit` or without: all of the text, or none.
pub(crate) fn number(text: &str, unit: &str) -> Option<f64> {
    let text = text.trim();
    let text = text.strip_suffix(unit).unwrap_or(text).trim();
    text.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

/// How many choices stand in each row of a strip `wide` across, theirs being `widths`: as few rows as hold each whole, and of
/// those the one with the most room in its closest row. One wider than all of it has a row of its own.
fn rows_of(widths: &[f32], wide: f32) -> Vec<usize> {
    // The best way to place the first `n`: its rows, how full its closest row is, and how many its last row has.
    let mut best: Vec<(usize, f32, usize)> = vec![(0, 0.0, 0)];
    for n in 1..=widths.len() {
        let mut found = (usize::MAX, f32::INFINITY, 1);
        for last in 1..=n {
            let cell = wide / last as f32;
            let full = widths[n - last..n].iter().fold(0.0, |most: f32, w| most.max(w / cell));
            if full > 1.0 && last > 1 {
                continue;
            }
            let (rows, before, _) = best[n - last];
            let now = (rows + 1, before.max(full), last);
            if (now.0, now.1) < (found.0, found.1) {
                found = now;
            }
        }
        best.push(found);
    }
    let (mut rows, mut n) = (Vec::new(), widths.len());
    while n > 0 {
        rows.push(best[n].2);
        n -= best[n].2;
    }
    rows.reverse();
    rows
}

/// One of `choices` (each with its name as shown) for the field `named`, described by `about`, as one joined strip in as many rows
/// as it takes: a radio group moved by the left and right arrows with egui's focus, each choice read as "Smooth, curve". None is
/// marked where `current` is none of them. `focus` gives the keyboard to the choice made. Whether it has the keyboard.
pub(crate) fn strip<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &Tokens,
    (named, noun): (&'static str, &'static str),
    about: Option<&'static str>,
    choices: &[(T, &str)],
    current: &mut T,
    focus: bool,
) -> bool {
    told_strip(ui, t, (named, noun), (about, None), choices, current, focus)
}

/// [`strip`], each choice with what `of` says of it: a picture before its name, and whether it can be chosen. With pictures every row
/// has as many; one below the other, the up and down arrows move it too.
pub(crate) fn told_strip<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &Tokens,
    (named, noun): (&'static str, &'static str),
    (about, mut of): (Option<&'static str>, Option<AboutOf<'_, T>>),
    choices: &[(T, &str)],
    current: &mut T,
    focus: bool,
) -> bool {
    let (wide, line, padding) = (ui.available_width(), ui.spacing().interact_size.y, ui.spacing().button_padding.x);
    let told: Vec<Option<About>> = choices.iter().map(|(choice, _)| of.as_mut().map(|of| of(ui, *choice))).collect();
    let open: Vec<bool> = choices.iter().zip(&told).map(|((choice, _), told)| *choice == *current || !told.as_ref().is_some_and(|a| a.missing)).collect();
    let beside = if told.iter().flatten().any(|a| a.beside) { kind_pictures::SIZE.x + ui.spacing().icon_spacing } else { 0.0 };
    let widths: Vec<f32> = choices.iter().map(|(_, label)| super::text_width(ui, *label) + beside + 2.0 * padding + 2.0).collect();
    let rows = if beside > 0.0 {
        let even = |many: &usize| choices.len().is_multiple_of(*many) && widths.iter().all(|w| *w <= wide / *many as f32);
        let many = (2..=choices.len()).rev().find(even).unwrap_or(1);
        vec![many; choices.len() / many]
    } else {
        rows_of(&widths, wide)
    };
    let list = rows.len() == choices.len() && rows.len() > 1;
    let (mut focused, mut arrow_to, mut taken) = (false, None, None);
    let mut ids = Vec::with_capacity(choices.len());
    ui.scope(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::RadioGroup);
            n.set_label(tr(named));
            if let Some(about) = about {
                n.set_description(tr(about));
            }
        });
        let at = ui.cursor().min;
        let (mut i, mut top) = (0, at.y);
        for (nth, many) in rows.iter().enumerate() {
            let cell = wide / *many as f32;
            let font = egui::TextStyle::Button.resolve(ui.style());
            let of_row = choices.iter().skip(i).take(*many);
            let high = of_row.clone().fold(line, |most: f32, (_, label)| {
                let text = ui.painter().layout((*label).to_owned(), font.clone(), t.text, cell - beside - 2.0 * padding);
                most.max(text.size().y + 2.0 * ui.spacing().button_padding.y)
            });
            for (k, (choice, label)) in of_row.enumerate() {
                let on = *current == *choice;
                let (first, last) = (nth == 0, nth + 1 == rows.len());
                let (left, right) = (k == 0, k + 1 == *many);
                // Each lies over the edge of the one before it, so there is one line between them.
                let from = pos2((at.x + cell * k as f32).round(), top);
                let to = pos2((at.x + cell * (k + 1) as f32).round() + if right { 0.0 } else { 1.0 }, top + high + if last { 0.0 } else { 1.0 });
                let corner = |is: bool| if is { t.r().nw } else { 0 };
                let corners = CornerRadius { nw: corner(first && left), ne: corner(first && right), sw: corner(last && left), se: corner(last && right) };
                let ink = if on { t.on_accent } else { t.text };
                let words = RichText::new(*label).color(ink);
                let (told, open_now) = (told.get(i + k).and_then(Option::as_ref), open.get(i + k) == Some(&true));
                let button =
                    told.map_or_else(|| egui::Button::new(words.clone()), |told| told.button(words.clone())).selected(on).corner_radius(corners).wrap();
                // One below the other, their pictures stand in a column.
                let button = if list && beside > 0.0 { button.right_text("") } else { button };
                let at = Rect::from_min_max(from, to);
                let r = ui.add_enabled_ui(open_now, |ui| ui.put(at, button)).inner;
                let r = told.map_or(r.clone(), |told| told.tell(r, label));
                let read = format!("{label}, {}", tr(noun));
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled() && open_now, on, &read));
                ui.ctx().accesskit_node_builder(r.id, |n| {
                    n.set_position_in_set(i + k + 1);
                    n.set_size_of_set(choices.len());
                });
                if on && focus {
                    r.request_focus();
                }
                if r.has_focus() {
                    focused = true;
                    // Over the one after it, which is drawn later.
                    ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(ui.clip_rect()).rect_stroke(
                        r.rect,
                        corners,
                        Stroke::new(2.0, if on { t.on_accent } else { t.text }),
                        egui::StrokeKind::Inside,
                    );
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(r.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: list, ..Default::default() })
                    });
                    let pressed = |one: Key, below: Key| ui.input(|k| k.key_pressed(one) || list && k.key_pressed(below));
                    let (left, right) = (pressed(Key::ArrowLeft, Key::ArrowUp), pressed(Key::ArrowRight, Key::ArrowDown));
                    if left != right {
                        // Past those that cannot be chosen.
                        let (n, step) = (choices.len(), if right { 1 } else { choices.len() - 1 });
                        arrow_to = (1..=n).map(|far| (i + k + far * step) % n).find(|&j| open.get(j) == Some(&true));
                    }
                }
                if r.clicked() {
                    taken = Some(*choice);
                }
                ids.push(r.id);
            }
            (i, top) = (i + many, top + high);
        }
        let all = Rect::from_min_max(at, pos2(at.x + wide, top));
        ui.advance_cursor_after_rect(all);
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_bounds(egui::accesskit::Rect { x0: all.min.x.into(), y0: all.min.y.into(), x1: all.max.x.into(), y1: all.max.y.into() });
        });
    });
    if let Some(choice) = taken {
        *current = choice;
    }
    if let Some((id, (choice, _))) = arrow_to.and_then(|i| Some((*ids.get(i)?, choices.get(i)?))) {
        ui.memory_mut(|m| m.request_focus(id));
        *current = *choice;
    }
    focused
}

/// A thing to do ([`buttons`]).
pub(crate) struct Act<'a> {
    /// As shown, and as read where that says more.
    pub text: String,
    pub name: Option<String>,
    /// The command whose keys are shown at its end.
    pub command: Option<&'static str>,
    pub about: Option<&'a str>,
    pub ink: Option<Color32>,
    pub enabled: bool,
}

impl<'a> Act<'a> {
    pub fn new(text: impl Into<String>) -> Act<'a> {
        Act { text: text.into(), name: None, command: None, about: None, ink: None, enabled: true }
    }

    pub fn keys(self, command: &'static str) -> Self {
        Act { command: Some(command), ..self }
    }

    pub fn named(self, name: impl Into<String>) -> Self {
        Act { name: Some(name.into()), ..self }
    }

    pub fn about(self, about: &'a str) -> Self {
        Act { about: Some(about), ..self }
    }
}

/// The buttons `acts` in two equal columns, each with its keys at its right edge; one whose words do not fit half the width, or
/// that none stands beside, has a row of its own. The one pressed, and whether one has the keyboard.
pub(crate) fn buttons(ui: &mut Ui, keys: &crate::keys::Keys, acts: &[Act<'_>]) -> (Option<usize>, bool) {
    let (wide, line) = (ui.available_width(), ui.spacing().interact_size.y);
    let half = ((wide - GAP) / 2.0).floor();
    let around = 2.0 * ui.spacing().button_padding.x + 2.0;
    let fits: Vec<bool> = acts
        .iter()
        .map(|a| {
            let chord = a.command.and_then(|c| keys.chord(ui.ctx(), c)).map_or(0.0, |c| super::text_width(ui, c) + 1.5 * GAP);
            super::text_width(ui, a.text.as_str()) + chord + around <= half
        })
        .collect();
    let (mut pressed, mut focused, mut i) = (None, false, 0);
    while i < acts.len() {
        let pair = fits.get(i) == Some(&true) && fits.get(i + 1) == Some(&true);
        let cell = if pair { half } else { wide };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (k, a) in acts.iter().enumerate().skip(i).take(if pair { 2 } else { 1 }) {
                // To the right edge, whatever a half was rounded to.
                let cell = if k > i { wide - half - GAP } else { cell };
                let r = ui.allocate_ui_with_layout(vec2(cell, line), Layout::top_down_justified(Align::LEFT), |ui| act(ui, keys, a)).inner;
                focused |= r.has_focus();
                if r.clicked() {
                    pressed = Some(k);
                }
            }
        });
        i += if pair { 2 } else { 1 };
    }
    (pressed, focused)
}

/// One button across the panel: whether it was pressed, and whether it has the keyboard.
pub(crate) fn whole(ui: &mut Ui, keys: &crate::keys::Keys, a: &Act<'_>) -> (bool, bool) {
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let r = ui.allocate_ui_with_layout(size, Layout::top_down_justified(Align::LEFT), |ui| act(ui, keys, a)).inner;
    (r.clicked(), r.has_focus())
}

fn act(ui: &mut Ui, keys: &crate::keys::Keys, a: &Act<'_>) -> Response {
    let text = RichText::new(&a.text);
    let text = a.ink.map_or(text.clone(), |ink| text.color(ink));
    let chord = a.command.and_then(|c| keys.chord(ui.ctx(), c)).unwrap_or_default();
    let r = ui.add_enabled(a.enabled, egui::Button::new(text).shortcut_text(chord).wrap());
    let said = [a.about.map(str::to_owned), a.command.and_then(|c| keys.chord_words(c))].into_iter().flatten().collect::<Vec<_>>().join(" ");
    ui.ctx().accesskit_node_builder(r.id, |n| {
        n.set_label(a.name.as_deref().unwrap_or(&a.text));
        if !said.is_empty() {
            n.set_description(said);
        }
    });
    match a.about {
        Some(about) => r.on_hover_text(about).on_disabled_hover_text(about),
        None => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip has as few rows as hold every choice whole, and a long one a row of its own.
    #[test]
    fn a_strips_rows_hold_each_choice_whole() {
        for (widths, wide) in [
            (vec![40.0, 40.0, 40.0], 200.0),
            (vec![130.0, 40.0, 40.0, 40.0], 200.0),
            (vec![50.0, 55.0, 90.0, 50.0], 200.0),
            (vec![90.0, 40.0, 40.0, 40.0], 200.0),
            (vec![300.0, 40.0], 200.0),
        ] {
            let rows = rows_of(&widths, wide);
            assert_eq!(rows.iter().sum::<usize>(), widths.len());
            let mut i = 0;
            for many in &rows {
                assert!(*many == 1 || widths[i..i + many].iter().all(|w| *w <= wide / *many as f32), "{widths:?} in {rows:?}");
                i += many;
            }
        }
        assert_eq!(rows_of(&[40.0, 40.0, 40.0], 200.0).len(), 1);
        assert_eq!(rows_of(&[130.0, 40.0, 40.0, 40.0], 200.0)[0], 1, "the long one alone, above the rest");
        assert_eq!(rows_of(&[50.0, 55.0, 90.0, 50.0], 200.0), [2, 2]);
    }

    /// With words a third longer and more than English has, nothing passes the panel's right edge at any width, and nothing lies
    /// over what is under it.
    #[test]
    fn long_words_wrap_inside_the_panel() {
        use egui_kittest::kittest::{NodeT, Queryable};
        for wide in [240.0, 280.0, 326.0, 480.0] {
            let mut h = egui_kittest::Harness::builder().with_size(vec2(wide + 16.0, 900.0)).build_ui(move |ui| {
                crate::theme::apply(ui.ctx(), Default::default());
                let (t, mut width, mut chosen) = (Tokens::get(ui.ctx()), 40.0, 1);
                begin(ui);
                let goes = For { n: 24, all: 26, what: "names", short: "Kartensymbole, Ortsbeschriftungen, Flussläufe".into() };
                section(ui, &t, ("long", "Größe und Platzierung der Kartensymbole"), Folds::Open, Some(&goes), |ui| {
                    let percent = |v: f64| format!("{v:.0} %");
                    let amount = Amount {
                        name: "Breite",
                        about: "",
                        range: 10.0..=400.0,
                        step: Some(5.0),
                        shown: &percent,
                        told: &percent,
                        unit: "%",
                        mixed: false,
                        enabled: true,
                    };
                    let line = Row {
                        label: "Breite des Uferstreifens",
                        how: Some("unterschiedlich"),
                        note: Some("Zweiundzwanzig Flüsse und Landstraßen"),
                        told: None,
                    };
                    row(ui, &t, line, |ui, _| {
                        let room = Room::of(ui);
                        super::amount(ui, &t, &amount, room, &mut width)
                    });
                    let choices = [(0, "Wie es im Kartenstil festgelegt ist"), (1, "Keine"), (2, "Durchgehend"), (3, "Unterbrochen")];
                    row(ui, &t, "Umrandung", |ui, _| strip(ui, &t, ("Outline", "outline"), None, &choices, &mut chosen, false));
                    value(ui, &t, "Ausgewählte Ebenen", Some("Geländeformen und Gewässerlinien"));
                });
                let keys = crate::keys::Keys::new(craft_keymap::Platform::Linux);
                buttons(
                    ui,
                    &keys,
                    &[
                        Act::new("Duplizieren").keys("edit.duplicate"),
                        Act::new("Als wiederverwendbare Anordnung für alle künftigen Karten aufbewahren").keys("edit.arrangements"),
                    ],
                );
            });
            h.run_steps(2);
            // A button's words wrap where they do not fit across the panel.
            let long = h.get_by_label("Als wiederverwendbare Anordnung für alle künftigen Karten aufbewahren").rect().height();
            assert!(wide > 400.0 || long > 1.3 * h.get_by_label("Duplizieren").rect().height(), "{wide}: {long}");
            // Both end at the panel's right edge: neither is left beside a hole.
            for text in ["Duplizieren", "Als wiederverwendbare Anordnung für alle künftigen Karten aufbewahren"] {
                assert!((h.get_by_label(text).rect().right() - wide - 8.0).abs() < 1.5, "{wide}: {text}");
            }
            let mut seen: Vec<Rect> = Vec::new();
            for n in h.root().children_recursive() {
                let a = n.accesskit_node();
                if a.bounding_box().is_none()
                    || matches!(a.role(), egui::accesskit::Role::TextRun | egui::accesskit::Role::RadioGroup | egui::accesskit::Role::Group)
                {
                    continue;
                }
                let r = n.rect();
                assert!(r.right() <= wide + 8.5, "{wide}: {:?} {:?} at {r:?}", a.role(), a.label().or(a.value()));
                assert!(
                    !seen.iter().any(|s| s.shrink(1.5).intersects(r.shrink(1.5))),
                    "{wide}: {:?} {:?} at {r:?} lies over another",
                    a.role(),
                    a.label().or(a.value())
                );
                seen.push(r);
            }
            assert!(seen.len() > 10, "{wide}: {}", seen.len());
        }
    }

    #[test]
    fn a_number_is_read_with_its_unit() {
        assert_eq!(number(" 70 % ", "%"), Some(70.0));
        assert_eq!(number("1,5", "%"), Some(1.5));
        assert_eq!(number("274 map units", "map units"), Some(274.0));
        assert_eq!(number("1e3", "map units"), Some(1000.0));
        for text in ["wide", "", "12 miles", "70 % 5", "1.2.3", "1,234.5", "inf"] {
            assert_eq!(number(text, "%"), None, "{text}: all of it or none");
        }
    }
}
