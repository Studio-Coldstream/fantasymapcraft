//! The start screen (R5 V8b, V8c; the V8 brief §2, mockup 01 without other seeds, D163): a kind of
//! map, a start, a look (World), a paper and the two sizes (D217, #660), then Start. It fills the window while no map is open; New map (Ctrl
//! N, `map.new` in All commands) shows it over an open map, with "Back to *title*" and Escape,
//! the bars and the sheet hidden and the editor's keys held back (only New map and Open reach
//! the keymap), so the open map stays as it was until Start replaces it (`Editor::start_map`,
//! one replacement: ruling 1).
//!
//! The choices resolve to one [`StartRecipe`] (ruling 3): its seeds are drawn when the screen
//! opens and kept as the choices change; the seed field edits the land's. Battle has no paper
//! step, so the paper is left out of the screen and its focus order (ruling 6). What nothing can
//! do yet is left out (O4 (a)): Template, "Also dress the land", the page size and units
//! pickers, other seeds. The left column lists your maps folder by file name (O3 (a); #656: a
//! recent row is its file's name, not its recorded title, which instead shows dimmed in the
//! row's detail when it differs and is not the default); a row opens its map only after Enter,
//! double-click or Open Map. A click or keyboard focus selects one row and previews its saved
//! map on the right, keeping focus. Up/Down moves focus and selection; selection is announced.
//! Escape or any changed new-map choice restores the recipe picture. Above the rows, pinned so
//! it is always visible, a New map row (#657) is selected while the choices show; choosing it
//! by click, Enter or the arrows restores them as they were.
//!
//! The live picture (R5 V8c, `app::preview`): the choices' recipe made and drawn on a worker, with
//! its readout ("seed 4417 · 3 landmasses · 38 % land") and Try another beside the seed, which
//! changes only the land's seed. A picture of older choices says "Updating…" over it. Start makes
//! only what was shown (ruling 4): while the picture of the current choices is coming, Start waits
//! for it (the choices frozen, "Updating…" said, Escape stops waiting); after it failed, the reason
//! is shown and said and Start reads "Start with empty land"; with no memory for it, the screen
//! says "Preview unavailable: not enough memory" and Start still makes the map, unseen. Back and
//! Start let the picture go.
//!
//! Keyboard (rule 21): every control is an egui widget that takes focus, named by its visible
//! label (the choice groups are AccessKit radio groups named by their step); Start has the
//! keyboard when the screen opens, so Enter starts; the arrows move a group's choice; a change
//! that shows or hides controls is said in the live region.

use egui::{RichText, Ui};
use fantasymapcraft_base::{Arg, MapId, Message};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_engine::tools::map::{Settlement, Shape};
use fantasymapcraft_tools::world::LandKind;

use crate::app::preview::{Answer, Came};
use crate::app::{Editor, Focus, ListedMap, StartGenerated, StartLand, StartRecipe};
use crate::i18n::{message, tr, tr_text, trf, trn};
use crate::panels::library::Scale;
use crate::theme::{START_COLUMN, START_CONTROLS, START_GUTTER, START_HEIGHT, START_PADDING, Tokens};

/// The seed field's margin around its text, set so the field and Try another beside it fit.
const FIELD_MARGIN: egui::Margin = egui::Margin::symmetric(4, 2);

/// At most this many of your maps are listed; the rest are counted, and Open a map… reaches them.
pub const LISTED: usize = 50;

/// What a World map starts from, as chosen on the screen: the generated land's settings are kept beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    Generated,
    Page,
    Empty,
}

/// The start screen's choices and where it is shown.
pub(crate) struct Screen {
    /// The World start drawn when the screen opened ([`Editor::start_recipe`]): every seed, the
    /// extent, the paper and the generated land's settings, kept while the kind and start change.
    choices: StartRecipe,
    kind: MapKind,
    /// What a World map starts from.
    from: Ground,
    /// How large a place a City map is of, and half its longer side in map units, which can be another than that place's.
    settlement: (Settlement, u32),
    /// The seed field's text: the land's seed while it reads as one.
    seed: Seeded,
    /// The map the screen is shown over (New map with a map open), else `None`.
    pub(crate) over: Option<MapId>,
    /// Start takes the keyboard on the next frame.
    focus_start: bool,
    /// The steps are higher than the window's room: they scroll, with Start below them.
    scrolls: bool,
    /// How high Start was last drawn, with why it cannot be pressed above it.
    start_height: f32,
    /// Where each row of controls lies among the steps, from their top: where they scroll, one of them is cut in two by Start's footer.
    rows: Vec<egui::Rangef>,
    focus_map: Option<String>,
    /// The New map row takes the keyboard next frame (an Up arrow from the first row).
    focus_new_map: bool,
    /// Your maps, listed when the screen is shown: each file's name, where it is and any
    /// recorded title, or why not.
    pub(crate) listed: Option<Result<Vec<ListedMap>, String>>,
    /// The selected map's row, or `None` while the new-map choices show (the New map row is
    /// then the selected one).
    selected: Option<ListedMap>,
    /// Why a map was not opened, and the map that was selected then: shown while that is so.
    refused: Option<(Option<String>, String)>,
    /// Start was pressed and waits for the picture of the choices (ruling 4).
    waiting: bool,
    /// A scale changed while its field was active: its new value is said when it settles (D217).
    scale_changed: bool,
    /// A Battle map's cells, or a City map's width, were dragged and not yet said.
    cells_changed: bool,
}

impl Screen {
    /// A screen whose choices are `world`'s (the World defaults with fresh seeds), shown over the
    /// map `over` (or with no map open), Start with the keyboard.
    pub(crate) fn new(world: StartRecipe, over: Option<MapId>) -> Screen {
        let seed = match &world.land {
            StartLand::Generated(g) => Seeded::new(g.land_seed),
            StartLand::Empty | StartLand::Page => Seeded::default(),
        };
        Screen {
            choices: world,
            kind: MapKind::World,
            from: Ground::Generated,
            settlement: (Settlement::Town, Settlement::Town.half_extent_mu()),
            seed,
            over,
            focus_start: true,
            scrolls: false,
            start_height: 0.0,
            rows: Vec::new(),
            focus_map: None,
            focus_new_map: false,
            listed: None,
            selected: None,
            refused: None,
            waiting: false,
            scale_changed: false,
            cells_changed: false,
        }
    }

    /// The recipe the choices resolve to: Start makes this map.
    pub(crate) fn recipe(&self) -> StartRecipe {
        let mut recipe = self.choices.clone();
        recipe.kind = self.kind;
        if self.kind == MapKind::Battle {
            recipe.paper = None;
        }
        if self.kind == MapKind::City {
            (recipe.settlement, recipe.half_extent_mu) = (Some(self.settlement.0), self.settlement.1);
        }
        recipe.outdoors &= self.kind == MapKind::Battle;
        match self.from {
            Ground::Generated if self.kind == MapKind::World => {}
            Ground::Page if self.kind == MapKind::World => recipe.land = StartLand::Page,
            _ => recipe.land = StartLand::Empty,
        }
        recipe
    }

    /// Whether Start makes a generated start.
    fn generated(&self) -> bool {
        self.kind == MapKind::World && self.from == Ground::Generated
    }

    /// Why the seed field's text is not a seed, if it is not.
    fn seed_error(&self) -> Option<&'static str> {
        if self.generated() { seed_error(&self.seed.text) } else { None }
    }
}

/// How wide a City map of that half longer side is, in metres, as [`fantasymapcraft_doc::MapSettings::distance_for`] measures it.
fn metres(half_extent_mu: u32) -> u32 {
    (f64::from(half_extent_mu) * 2.0 * per_unit()).round() as u32
}

fn per_unit() -> f64 {
    fantasymapcraft_doc::MapSettings::distance_for(MapKind::City).map_or(1.0, |d| d.per_mu)
}

/// The widths a City map can be given here, in metres.
const WIDTHS: std::ops::RangeInclusive<u32> = 50..=5000;

/// A map's shape as its choice names it.
fn shape_name(shape: Shape) -> &'static str {
    match shape {
        Shape::Square => tr("Square"),
        Shape::A4 => tr("A4"),
        Shape::Letter => tr("Letter"),
        Shape::Screen4x3 => tr("4:3"),
        Shape::Screen16x9 => tr("16:9"),
        Shape::Screen21x9 => tr("21:9"),
    }
}

/// The paper's name, or "no paper".
fn paper_name(papers: &[(String, String)], recipe: &StartRecipe) -> String {
    match &recipe.paper {
        Some(p) => papers
            .iter()
            .find(|(key, _)| *key == crate::app::packages::paper_key(&p.pack, &p.preset))
            .map_or_else(|| p.preset.clone(), |(_, name)| tr_text(name)),
        None => tr("no paper").to_owned(),
    }
}

/// What Start makes, in a sentence. Quoted names let translators add the noun they need.
fn summary(papers: &[(String, String)], recipe: &StartRecipe) -> String {
    let kind = tr(recipe.kind.english());
    let start = match (&recipe.land, recipe.kind) {
        (StartLand::Generated(g), _) => message(
            &Message::plural(
                "generated land, {n} landmass, {share} % land, seed {seed}",
                "generated land, {n} landmasses, {share} % land, seed {seed}",
                u64::from(g.landmasses),
            )
            .with("share", Arg::Number((g.land_share * 100.0).round()))
            .with("seed", Arg::Literal(g.land_seed.to_string())),
        ),
        (StartLand::Page, _) => tr("land all over").to_owned(),
        (StartLand::Empty, MapKind::World) => tr("empty sea").to_owned(),
        (StartLand::Empty, MapKind::Battle) if recipe.outdoors => tr("outdoors, on grass").to_owned(),
        (StartLand::Empty, MapKind::Battle) => tr("on rock").to_owned(),
        (StartLand::Empty, _) => trf("empty, {width} m across", &[("width", &metres(recipe.half_extent_mu).to_string())]),
    };
    let start = recipe.look.as_ref().map_or(start.clone(), |l| trf("{start}, drawn in “{look}”", &[("start", &start), ("look", &tr_text(&l.name))]));
    match recipe.paper {
        Some(_) => trf("Start makes a {kind} map: {start}, on “{paper}”.", &[("kind", kind), ("start", &start), ("paper", &paper_name(papers, recipe))]),
        None => match recipe.battle_cells() {
            Some([wide, high]) => trf(
                "Start makes a {kind} map of {wide} by {high} cells: {start}, with no paper.",
                &[("kind", kind), ("wide", &wide.to_string()), ("high", &high.to_string()), ("start", &start)],
            ),
            None => trf("Start makes a {kind} map: {start}, with no paper.", &[("kind", kind), ("start", &start)]),
        },
    }
}

impl Screen {
    /// Shows `why` a map was not opened, until another is selected or the choices change.
    pub(crate) fn refuse(&mut self, why: &str) {
        self.refused = Some((self.selected.as_ref().map(|row| row.path.clone()), why.to_owned()));
    }

    /// [`Screen::refuse`]'s reason, while it holds.
    fn refusal(&self) -> Option<&str> {
        self.refused.as_ref().filter(|(of, _)| of.as_deref() == self.selected.as_ref().map(|row| row.path.as_str())).map(|(_, why)| why.as_str())
    }

    pub(crate) fn focus_recent(&mut self, path: Option<String>) {
        self.focus_start = path.is_none();
        self.focus_map = path;
        self.focus_new_map = false;
    }

    pub(crate) fn invalidate_maps(&mut self) {
        self.listed = None;
        self.selected = None;
        self.focus_new_map = false;
    }
}

/// What the picture shown is of, for its name: the kind, its readout and the paper.
fn shown_summary(papers: &[(String, String)], recipe: &StartRecipe, readout: &str) -> String {
    let kind = tr(recipe.kind.english());
    match recipe.paper {
        Some(_) => trf("{kind}, {readout}, on “{paper}”", &[("kind", kind), ("readout", readout), ("paper", &paper_name(papers, recipe))]),
        None => trf("{kind}, {readout}, with no paper", &[("kind", kind), ("readout", readout)]),
    }
}

/// A step's number and title, with an optional note beside it.
/// A listed map's file name without `.fmap` (in any case, as `Maps::listed` matches it): its row's
/// label (#656).
fn stem(name: &str) -> &str {
    name.get(..name.len().saturating_sub(5)).filter(|_| name.to_ascii_lowercase().ends_with(".fmap")).unwrap_or(name)
}

/// A map's title to show beside its file name (#656): only when it is there, differs from the
/// file name and is not the default title a new map is given.
fn dim_title<'a>(title: Option<&'a str>, file_stem: &str) -> Option<&'a str> {
    title.filter(|t| !t.is_empty() && *t != fantasymapcraft_engine::tools::map::UNTITLED && *t != file_stem)
}

/// What a map's picture and its Open button are called: its title, or its file name when the
/// title says nothing (none, or the default one).
fn said_title<'a>(title: Option<&'a str>, file_stem: &'a str) -> &'a str {
    dim_title(title, file_stem).unwrap_or(file_stem)
}

fn rows_id() -> egui::Id {
    egui::Id::unique("rows of the start screen's steps")
}

/// Notes a row of controls, while the start screen asks for them.
fn row_at(ui: &Ui, row: egui::Rect) {
    ui.data_mut(|d| {
        if let Some(mut rows) = d.get_temp::<Vec<egui::Rangef>>(rows_id()) {
            if rows.last().is_none_or(|last| last.min != row.top()) {
                rows.push(row.y_range());
            }
            d.insert_temp(rows_id(), rows);
        }
    });
}

/// How much of the steps shows where at most `most` points can: down to the middle of one of `rows`, so it is plain that they go on. A cut
/// between two steps, or under a heading, looks like the end.
fn cut(most: f32, rows: &[egui::Rangef]) -> f32 {
    let last = rows.iter().rfind(|r| r.min + 0.35 * r.span() <= most);
    last.map_or(most, |r| most.min(r.min + 0.65 * r.span()))
}

fn step(ui: &mut Ui, t: &Tokens, n: usize, title: &str, note: Option<&str>) {
    ui.add_space(ui.spacing().item_spacing.y * 2.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(n.to_string()).color(t.text_dim).strong());
        ui.label(RichText::new(title).strong());
        if let Some(note) = note {
            ui.label(RichText::new(note).color(t.text_dim));
        }
    });
}

/// A row of choices, one taken (a segmented control: craft-ui has none at the pinned rev, C12):
/// an AccessKit radio group named `group`, each choice a radio button named by its label; a click,
/// Space or Enter takes one, and the left and right arrows take the next or previous and move the
/// focus with it, stopping at the ends (the group keeps the arrows, so they never leave it).
/// The choice taken, if another.
fn choices<T: Copy + PartialEq>(ui: &mut Ui, t: &Tokens, group: &str, options: &[(T, &str)], current: T) -> Option<T> {
    pictured(ui, t, group, options, current, None)
}

/// Draws the small picture of a choice.
type Sketch<'a, T> = &'a dyn Fn(&egui::Painter, egui::Rect, T);
/// How large it is, in points.
const SKETCH: egui::Vec2 = egui::vec2(42.0, 28.0);

/// [`choices`], each with a small picture before its name where `sketch` draws one.
fn pictured<T: Copy + PartialEq>(ui: &mut Ui, t: &Tokens, group: &str, options: &[(T, &str)], current: T, sketch: Option<Sketch<'_, T>>) -> Option<T> {
    let step = ui.input(|i| match (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)) {
        (true, false) => -1,
        (false, true) => 1,
        _ => 0,
    });
    let (mut chosen, mut moved) = (None, None);
    let mut buttons = Vec::with_capacity(options.len());
    ui.horizontal_wrapped(|ui| {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::accesskit::Role::RadioGroup);
            n.set_label(group);
        });
        for (i, (value, label)) in options.iter().enumerate() {
            let on = *value == current;
            let ink = if on { t.on_accent } else { t.text };
            let (words, least) = (RichText::new(*label).color(ink), egui::vec2(0.0, ui.spacing().interact_size.y * 1.4));
            let r = match sketch {
                None => ui.add(egui::Button::new(words).selected(on).min_size(least)),
                Some(draw) => {
                    let place = egui::IdSalt::new(("start sketch", i));
                    let shown = egui::Button::new((egui::Atom::custom(place, SKETCH), words)).selected(on).min_size(least).atom_ui(ui);
                    if let Some(at) = shown.rect(place) {
                        draw(ui.painter(), at, *value);
                    }
                    shown.response
                }
            };
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
            if r.clicked() {
                chosen = Some(*value);
            }
            if r.has_focus() {
                // The group reads the left and right arrows itself (egui's would leave it at an end).
                let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: false, escape: false, tab: false };
                ui.memory_mut(|m| m.set_focus_lock_filter(r.id, filter));
                if step != 0
                    && let Some(j) = i.checked_add_signed(step).filter(|j| *j < options.len())
                {
                    chosen = options.get(j).map(|(v, _)| *v);
                    moved = Some(j);
                }
            }
            row_at(ui, r.rect);
            buttons.push(r);
        }
    });
    if let Some(r) = moved.and_then(|j| buttons.get(j)) {
        r.request_focus();
    }
    chosen.filter(|c| *c != current)
}

/// What a new Battle map lies on, small, in the colours of `c`: a room cut from rock, or grass with its tufts and a stream.
fn ground_sketch(painter: &egui::Painter, at: egui::Rect, outdoors: bool, c: &crate::app::GroundColours) {
    let part = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(at.lerp_inside([x0, y0]), at.lerp_inside([x1, y1]));
    painter.rect_filled(at, 2.0, if outdoors { c.grass } else { c.rock });
    let line = |width: f32, colour| egui::Stroke::new(width, colour);
    if outdoors {
        let stream = [[0.72, 0.0], [0.62, 0.3], [0.74, 0.62], [0.6, 1.0]].map(|p| at.lerp_inside(p)).to_vec();
        painter.add(egui::Shape::line(stream, line(5.0, c.water)));
        for [x, y] in [[0.14, 0.3], [0.36, 0.52], [0.2, 0.8], [0.48, 0.2], [0.88, 0.36], [0.86, 0.8]] {
            let foot = at.lerp_inside([x, y]);
            for lean in [-2.0, 0.0, 2.0] {
                painter.line_segment([foot, foot + egui::vec2(lean, -4.0)], line(1.0, c.tuft));
            }
        }
    } else {
        let room = part(0.24, 0.2, 0.76, 0.8);
        painter.rect(room, 0.0, c.floor, line(2.0, c.wall), egui::StrokeKind::Middle);
        for x in [0.42, 0.59] {
            painter.line_segment([at.lerp_inside([x, 0.24]), at.lerp_inside([x, 0.76])], line(1.0, c.rock));
        }
    }
}

/// One of the two scale numbers (D217), `scale`: a typed number (dragged, stepped or typed) named by
/// its name and described by its one-sentence `help`. Returns whether it changed, whether it
/// settled (the drag stopped or the field was left: what a change of it says), and whether bad
/// text was refused.
fn scale_row(ui: &mut Ui, scale: Scale, help: &str, value: &mut f64) -> (bool, bool, bool, bool) {
    let bad = std::cell::Cell::new(false);
    let (mut changed, mut settled, mut active, mut refused) = (false, false, false, false);
    ui.horizontal(|ui| {
        let l = ui.add_sized([ui.spacing().interact_size.x * 2.2, ui.spacing().interact_size.y], egui::Label::new(tr(scale.name)));
        let r = crate::panels::library::scale_value(ui, crate::panels::form::VALUE, value, scale, &bad).labelled_by(l.id);
        let told = crate::panels::form::told_unit(ui, r.id, help);
        ui.ctx().accesskit_node_builder(r.id, |b| b.set_description(told));
        changed = r.changed();
        settled = r.drag_stopped() || r.lost_focus();
        active = r.dragged() || r.has_focus();
        refused = bad.get() && crate::panels::library::refusal_is_new(ui, r.id);
        row_at(ui, r.rect);
    });
    (changed, settled, refused, active)
}

/// A Battle map's cells along one side, a number typed or stepped by the arrows from 1 to `max`, named by `label`:
/// whether it changed, whether it is being dragged, and whether a drag just ended.
fn cells_row(ui: &mut Ui, label: &str, value: &mut u32, max: u32) -> (bool, bool, bool) {
    ui.horizontal(|ui| {
        let l = ui.add_sized([ui.spacing().interact_size.x * 2.2, ui.spacing().interact_size.y], egui::Label::new(label));
        // A whole cell a step: an integer's default speed is a quarter, which the arrows' step rounds away.
        let r = ui.add(egui::DragValue::new(value).range(1..=max).speed(1.0).update_while_editing(false)).labelled_by(l.id);
        let named = label.to_owned();
        ui.ctx().accesskit_node_builder(r.id, |b| b.set_label(named));
        row_at(ui, r.rect);
        (r.changed(), r.dragged(), r.drag_stopped())
    })
    .inner
}

/// A slider with its typed value beside it (03b §1: every slider has a typed number with its
/// unit), named by `label`, its rail and fill from theme tokens. The slider, and whether the value changed.
pub(super) fn slider(ui: &mut Ui, t: &Tokens, label: &str, value: &mut u32, range: std::ops::RangeInclusive<u32>, unit: &str) -> (egui::Response, bool) {
    ui.horizontal(|ui| {
        let l = ui.add_sized([ui.spacing().interact_size.x * 2.2, ui.spacing().interact_size.y], egui::Label::new(label));
        let s = ui
            .scope(|ui| {
                // A rail and a fill 3:1 against the screen (rule 21).
                ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
                ui.visuals_mut().selection.bg_fill = t.marker;
                ui.add(egui::Slider::new(value, range.clone()).show_value(false).trailing_fill(true))
            })
            .inner
            .labelled_by(l.id);
        let shown = format!("{value}{unit}");
        let typed = ui.add(egui::DragValue::new(value).range(range).suffix(unit).update_while_editing(false));
        ui.ctx().accesskit_node_builder(s.id, |b| {
            b.set_label(label);
            b.set_value(shown);
        });
        let typed_named = trf("{label}, typed", &[("label", label)]);
        ui.ctx().accesskit_node_builder(typed.id, |b| b.set_label(typed_named));
        row_at(ui, typed.rect);
        let changed = s.changed() || typed.changed();
        (s, changed)
    })
    .inner
}

/// A seed's field: its text, and whether it was typed in since it was last said.
#[derive(Clone, Debug, Default)]
pub(super) struct Seeded {
    pub(super) text: String,
    typed: bool,
}

impl Seeded {
    pub(super) fn new(seed: u64) -> Seeded {
        Seeded { text: seed.to_string(), typed: false }
    }
}

/// Why `text` is not a seed, if it is not.
pub(super) fn seed_error(text: &str) -> Option<&'static str> {
    text.trim().parse::<u64>().is_err().then(|| tr("The seed must be a whole number from 0 to 18446744073709551615."))
}

/// A seed's field, `width` wide and named by `label`: the seed as it is typed goes to `value`; once typed, it is
/// given back to be said.
pub(super) fn seed_field(ui: &mut Ui, label: egui::Id, seed: &mut Seeded, value: &mut u64, width: f32) -> Option<u64> {
    let r = ui.add(crate::theme::text_field(&mut seed.text).margin(FIELD_MARGIN).desired_width(width)).labelled_by(label);
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr("A whole number: the same seed and settings make the same land.")));
    if r.changed()
        && let Ok(n) = seed.text.trim().parse::<u64>()
    {
        *value = n;
        seed.typed = true;
    }
    (r.lost_focus() && std::mem::take(&mut seed.typed)).then_some(*value)
}

/// The land generator's settings `g` (the start screen's and the Generate tool's): land share and
/// roughness, landmasses, more (size spread and detail) and the seed, under the ready-made kinds of land, each
/// of which sets them all but the seed; the kind whose settings these are is marked, none once one is changed.
/// What a change says.
pub(super) fn land_settings(ui: &mut Ui, t: &Tokens, g: &mut StartGenerated, seed: &mut Seeded) -> Option<String> {
    // − and + change a value shown in another control: the new count is said (rule 21).
    let mut counted = None;
    let kinds = LandKind::ALL.map(|k| (Some(k), tr(k.name())));
    let current = LandKind::ALL.into_iter().find(|k| g.is_kind(*k));
    let picked = choices(ui, t, tr("Kind of land"), &kinds, current).flatten();
    if let Some(kind) = picked {
        g.take_kind(kind);
    }
    let mut share = (g.land_share * 100.0).round() as u32;
    if slider(ui, t, tr("Land share"), &mut share, 0..=100, " %").1 {
        g.land_share = f64::from(share) / 100.0;
    }
    let mut rough = (g.roughness * 100.0).round() as u32;
    if slider(ui, t, tr("Roughness"), &mut rough, 0..=100, " %").1 {
        g.roughness = f64::from(rough) / 100.0;
    }
    ui.horizontal(|ui| {
        let l = ui.add_sized([ui.spacing().interact_size.x * 2.2, ui.spacing().interact_size.y], egui::Label::new(tr("Landmasses")));
        let fewer = ui.add_enabled(g.landmasses > 1, super::small_button("−")).on_hover_text(tr("Fewer landmasses"));
        fewer.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, g.landmasses > 1, format!("−, {}", tr("fewer landmasses"))));
        let typed = ui.add(egui::DragValue::new(&mut g.landmasses).range(1..=64).update_while_editing(false)).labelled_by(l.id);
        ui.ctx().accesskit_node_builder(typed.id, |b| b.set_label(tr("Landmasses")));
        let more = ui.add_enabled(g.landmasses < 64, super::small_button("+")).on_hover_text(tr("More landmasses"));
        more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, g.landmasses < 64, format!("+, {}", tr("more landmasses"))));
        row_at(ui, typed.rect);
        if fewer.clicked() {
            g.landmasses = g.landmasses.saturating_sub(1).max(1);
            counted = Some(g.landmasses);
        }
        if more.clicked() {
            g.landmasses = (g.landmasses + 1).min(64);
            counted = Some(g.landmasses);
        }
    });
    egui::CollapsingHeader::new(tr("More")).id_salt("start-more").show(ui, |ui| {
        let mut spread = (g.size_spread * 100.0).round() as u32;
        if slider(ui, t, tr("Size spread"), &mut spread, 0..=100, " %").1 {
            g.size_spread = f64::from(spread) / 100.0;
        }
        slider(ui, t, tr("Detail"), &mut g.detail, 1..=10, "");
    });
    let seeded = seed_row(ui, seed, &mut g.land_seed, tr("Another seed: the same settings, other land."));
    if let Some(kind) = picked {
        Some(trf("{kind}: its settings are below, to change as you like.", &[("kind", tr(kind.name()))]))
    } else {
        seeded.or_else(|| counted.map(|n: u32| trn("{n} landmass.", "{n} landmasses.", u64::from(n))))
    }
}

/// The seed's row: its field and Try another, which `another` describes. What a change of it says.
pub(super) fn seed_row(ui: &mut Ui, seed: &mut Seeded, value: &mut u64, another: &'static str) -> Option<String> {
    let (mut tried, mut typed) = (None, None);
    let (mut below, mut again) = (None, None);
    ui.horizontal(|ui| {
        let l = ui.add_sized([ui.spacing().interact_size.x * 2.2, ui.spacing().interact_size.y], egui::Label::new(tr("Seed")));
        // The field, then Try another beside it: the focus order is the order on screen
        // (rule 21). The field takes the room the button leaves.
        let button = egui::WidgetText::from(tr("Try another")).into_galley(ui, None, f32::INFINITY, egui::TextStyle::Button).size().x
            + 2.0 * ui.spacing().button_padding.x;
        // The field's own margin either side of its text (set below).
        let margin = 2.0 * f32::from(FIELD_MARGIN.left);
        let room = ui.available_width() - margin;
        let beside = room - button - ui.spacing().item_spacing.x;
        // Every digit in sight: the button goes below the field where both have not the room.
        let whole = super::text_width(ui, u64::MAX.to_string());
        typed = seed_field(ui, l.id, seed, value, if beside < whole { room } else { beside });
        below = (beside < whole).then(|| l.rect.right() - ui.min_rect().left() + ui.spacing().item_spacing.x);
        if below.is_none() {
            again = Some(ui.button(tr("Try another")));
        }
    });
    if let Some(indent) = below {
        ui.horizontal(|ui| {
            ui.add_space(indent);
            again = Some(ui.button(tr("Try another")));
        });
    }
    if let Some(again) = again {
        row_at(ui, again.rect);
        ui.ctx().accesskit_node_builder(again.id, |n| n.set_description(another));
        if again.clicked() {
            *value = crate::app::next_seed(*value);
            *seed = Seeded::new(*value);
            tried = Some(another);
        }
    }
    tried.map(str::to_owned).or_else(|| typed.map(|seed| trf("Seed {seed}.", &[("seed", &seed.to_string())])))
}

impl Editor {
    /// Whether the start screen is shown: with no map open, or over the map New map was asked
    /// over. Once that map is closed (Start replaced it, Open opened another, or a Start closed it
    /// and made none) it is let go, so the same map opened again shows as itself.
    pub(crate) fn screen_shown(&mut self) -> bool {
        match self.session.map().map(|m| m.meta().id) {
            None => {
                self.screen.over = None;
                true
            }
            Some(id) if self.screen.over == Some(id) => true,
            Some(_) => {
                self.screen.over = None;
                self.screen.listed = None;
                false
            }
        }
    }

    /// Whether Start waits for the picture of the screen's choices (tests).
    pub fn start_waiting(&self) -> bool {
        self.screen.waiting
    }

    /// The recipe the start screen's choices resolve to now (tests).
    pub fn screen_recipe(&self) -> StartRecipe {
        self.screen.recipe()
    }

    /// New map (Ctrl N, the File menu, `map.new` in All commands): the start screen, over the
    /// open map if there is one, with fresh seeds and Start with the keyboard. Already shown,
    /// Start takes the keyboard.
    pub(crate) fn open_screen(&mut self) {
        if self.screen_shown() {
            self.screen.focus_start = true;
            return;
        }
        // A stroke or point drag under way ends first, as a close does.
        self.lift_pen();
        self.canvas.points.cancel();
        let over = self.session.map().map(|m| m.meta().id);
        self.screen = Screen::new(self.start_recipe(MapKind::World), over);
        self.say(tr("New map: choose a kind, a start and a paper, then Start. Escape goes back to the map."));
    }

    /// Says why a command the screen holds back did nothing (rule 15), once: a repeat of the same
    /// refusal (a key held) is not said again.
    pub(crate) fn refuse_on_screen(&mut self) {
        let text = if self.session.map().is_some() {
            tr("Not available on the start screen: Back (Escape) returns to the map, or start or open another.")
        } else {
            tr("Not available on the start screen: start or open a map first.")
        };
        if self.said() != Some(text) {
            self.say(text);
        }
    }

    /// Back to the open map (Escape): the screen goes, the map as it was, the canvas with the
    /// keyboard.
    pub(crate) fn back(&mut self) {
        self.picture.release();
        self.screen.waiting = false;
        self.screen.over = None;
        self.screen.listed = None;
        self.focus = Some(Focus::Canvas);
        let title = self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default();
        self.say(trf("Back to {title}.", &[("title", &title)]));
    }

    /// Start: the map the choices resolve to, through `start_map` (one replacement; ruling 1),
    /// once its picture is shown (ruling 4: `start_from_screen`).
    fn press_start(&mut self) {
        if let Some(why) = self.screen.seed_error() {
            return self.warn(trf("Nothing was started: {why}", &[("why", why)]));
        }
        let updating = tr("Updating… Start makes the map once the picture of these choices is drawn. Escape stops waiting.");
        // Pressed again while it waits: said again, nothing more.
        if self.screen.waiting {
            return self.say(updating);
        }
        let recipe = self.screen.recipe();
        if self.start_from_screen(recipe) {
            self.screen.waiting = true;
            self.say(updating);
        }
    }

    /// A Start waiting for its picture gives way to another way out of the screen (Open, a row of
    /// Your maps, Back): it never goes on behind them (ruling 4).
    pub(crate) fn stop_waiting(&mut self) {
        self.screen.waiting = false;
    }

    /// The frame's picture (R5 V8c): asked for the choices, polled, said when it fails or cannot
    /// be made; a Start waiting for it goes on once it is shown, or stops when it fails.
    fn picture_frame(&mut self, ctx: &egui::Context, escape: bool) -> bool {
        // Escape while Start waits stops the wait and does nothing else, even in the frame its
        // picture arrives: no map is made, and Back needs a second Escape.
        if self.screen.waiting && escape {
            self.screen.waiting = false;
            self.say(tr("Start stopped waiting: the choices can change again."));
            return true;
        }
        if self.screen.selected.is_some() && escape {
            self.screen.selected = None;
            self.picture.release();
            self.say(tr("New map choices"));
            return true;
        }
        if let Some(row) = self.screen.selected.clone() {
            self.picture.want_file(&row.path);
            match self.poll_picture(ctx) {
                Some(Came::Failed(why)) => {
                    self.screen.refuse(&why);
                    self.warn(why);
                }
                Some(Came::Unavailable) => self.say(tr("Preview unavailable: not enough memory")),
                Some(Came::Drawn) if self.picture.file_answer(&row.path) == Answer::Shown => {
                    self.clear_missing_map(&row.path);
                    let title = said_title(self.picture.shown().and_then(|p| p.title()), stem(&row.name)).to_owned();
                    self.say(trf("Preview of {title}", &[("title", &title)]));
                }
                _ => {}
            }
            return false;
        }
        let recipe = self.screen.recipe();
        if self.screen.seed_error().is_none() {
            self.picture.want(&recipe);
        }
        match self.poll_picture(ctx) {
            Some(Came::Failed(why)) if self.picture.failure(&recipe).is_some() => {
                let then = if self.screen.generated() { tr("Start with empty land makes the map without it.") } else { tr("Start still makes the map.") };
                self.warn(format!("{} {then}", trf("No picture: {why}", &[("why", why.trim_end_matches('.'))]) + "."));
            }
            Some(Came::Unavailable) => self.say(tr("Preview unavailable: not enough memory. Start still makes the map from these choices.")),
            _ => {}
        }
        // Under a prompt (keep this map, recover a map) the wait goes on: Start never takes it over.
        if !self.screen.waiting || self.prompt.is_some() {
            return false;
        }
        match self.picture.answer(&recipe) {
            Answer::Coming => false,
            // It failed: Start now reads "Start with empty land", for the user to press.
            Answer::Failed => {
                self.screen.waiting = false;
                false
            }
            Answer::Shown | Answer::Unavailable => {
                self.screen.waiting = false;
                self.start_from_screen(recipe);
                false
            }
        }
    }

    /// The picture's place: the picture shown, its readout and "Updating…" while a newer one is
    /// coming; or why there is none.
    fn picture_ui(&mut self, ui: &mut Ui, t: &Tokens) {
        if let Some(row) = self.screen.selected.clone() {
            return self.saved_picture_ui(ui, t, &row);
        }
        let recipe = self.screen.recipe();
        let papers = self.papers.clone();
        let answer = self.picture.answer(&recipe);
        let updating = answer == Answer::Coming;
        let note = |ui: &mut Ui, text: &str, colour| {
            ui.add_space((ui.available_height() / 2.0 - ui.text_style_height(&egui::TextStyle::Body) * 2.0).max(0.0));
            ui.vertical_centered(|ui| {
                ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap());
            });
        };
        if let Some(why) = self.picture.failure(&recipe).map(str::to_owned) {
            let then = if self.screen.generated() { tr("Start with empty land makes the map without it.") } else { tr("Start still makes the map.") };
            return note(ui, &format!("{} {then}", trf("No picture: {why}", &[("why", why.trim_end_matches('.'))]) + "."), t.danger);
        }
        if answer == Answer::Unavailable {
            return note(ui, tr("Preview unavailable: not enough memory. Start still makes the map from these choices."), t.text);
        }
        let Some(p) = self.picture.shown() else { return note(ui, tr("Updating…"), t.text_dim) };
        let (texture, readout) = (p.texture().clone(), p.readout().to_owned());
        let named = trf("Picture of the map: {what}", &[("what", &shown_summary(&papers, p.recipe(), &readout))]);
        // The picture fills the room left above its readout and what is on it for size, in the map's shape, centred.
        // The picture's size with the words `high` under it.
        let whole = texture.size_vec2();
        let line = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y * 2.0;
        let fits = |room: egui::Vec2, high: f32| whole * (room.x / whole.x).min((room.y - high - line) / whole.y).max(0.0);
        // What is on it for size is spoken of where it can be made out.
        let bare = egui::Rect::from_min_size(egui::Pos2::ZERO, fits(ui.available_size(), 0.0));
        let caption = p.samples.as_ref().filter(|s| s.legible(&recipe, bare)).map(|_| crate::app::size_samples::caption(recipe.kind));
        let words = caption.map_or(0.0, |c| {
            let font = egui::TextStyle::Body.resolve(ui.style());
            ui.painter().layout(c.to_owned(), font, t.text, ui.available_width()).size().y + ui.spacing().item_spacing.y
        });
        let size = fits(ui.available_size(), words);
        ui.vertical_centered(|ui| {
            let (rect, r) = ui.allocate_exact_size(size, egui::Sense::hover());
            let tint = if updating { t.stale } else { egui::Color32::WHITE };
            ui.painter().image(texture.id(), rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), tint);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &named));
            if let Some(samples) = self.picture.shown().and_then(|p| p.samples.as_ref()) {
                samples.paint(ui, &recipe, rect);
            }
            if updating {
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr("Updating…")));
                let galley = ui.painter().layout_no_wrap(tr("Updating…").to_owned(), egui::TextStyle::Heading.resolve(ui.style()), t.text);
                let back = egui::Rect::from_center_size(rect.center(), galley.size() + egui::vec2(START_PADDING, START_PADDING) * 2.0);
                ui.painter().rect_filled(back, t.r(), t.raised);
                ui.painter().galley(back.min + egui::vec2(START_PADDING, START_PADDING), galley, t.text);
                // The words drawn over the picture, as a node of their own.
                let words = ui.interact(back, r.id.with("updating"), egui::Sense::hover());
                words.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, tr("Updating…")));
            }
            ui.label(RichText::new(readout).color(t.text_dim));
            if let Some(caption) = caption {
                ui.add(egui::Label::new(RichText::new(caption).color(t.text)).wrap());
            }
        });
    }

    fn open_selected(&mut self, path: &str) {
        self.stop_waiting();
        if self.screen.over.is_some() && self.path() == Some(path) {
            self.remember_map();
            self.back();
        } else {
            self.open_path(path);
        }
    }

    fn saved_picture_ui(&mut self, ui: &mut Ui, t: &Tokens, row: &ListedMap) {
        let (name, path) = (&row.name, row.path.as_str());
        ui.vertical(|ui| {
            if self.is_recent_map(path) && self.map_missing(path) && ui.button(tr("Remove from list")).clicked() {
                self.remove_recent_map(path);
            }
            let answer = self.picture.file_answer(path);
            let picture = self.picture.shown().filter(|_| answer == Answer::Shown);
            // The map's own title names its picture and its Open button; the heading is the
            // file name (#656), with the title dimmed under it when it differs from the file
            // name and is not the default: from the picture when it has drawn, else the title
            // recorded in the recent list.
            let title = said_title(picture.and_then(|p| p.title()), stem(name)).to_owned();
            let shown_title = dim_title(picture.and_then(|p| p.title()).filter(|t| !t.is_empty()).or(row.title.as_deref()), stem(name)).map(str::to_owned);
            let texture = picture.map(|p| p.texture().clone());
            let heading = if self.map_missing(path) { trf("{name} — Not found", &[("name", stem(name))]) } else { stem(name).to_owned() };
            ui.heading(heading);
            if let Some(title) = shown_title {
                ui.add(egui::Label::new(RichText::new(title).color(t.text_dim)).wrap());
            }
            ui.add(egui::Label::new(RichText::new(fantasymapcraft_platform::maps::display_map_path(path)).color(t.text_dim)).wrap());
            // A map this program cannot open says so first, and the button that would open it does nothing.
            let refused = self.picture.file_failure(path).filter(|(_, refused)| *refused).map(|(why, _)| why.to_owned());
            if let Some(why) = &refused {
                ui.add(egui::Label::new(RichText::new(why).color(t.text).strong()).wrap());
            }
            ui.add(
                egui::Label::new(tr("Choose New map in Your maps, change any new-map choice, or press Escape, to return to the new map's picture and Start."))
                    .wrap(),
            );
            let open = egui::Button::new(RichText::new(tr("Open map")).color(if refused.is_some() { t.text_dim } else { t.on_accent }).strong())
                .min_size(egui::vec2(0.0, ui.spacing().interact_size.y * 2.0));
            let r = ui.add_enabled(refused.is_none(), if refused.is_some() { open } else { open.fill(t.accent) });
            let does = refused.clone().unwrap_or_else(|| trf("Open {title}", &[("title", &title)]));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(does.as_str()));
            let r = r.on_disabled_hover_text(does);
            if r.clicked() {
                self.open_selected(path);
            }
            if let Some(texture) = texture {
                let room = ui.available_size();
                let size = texture.size_vec2();
                let scale = (room.x / size.x).min(room.y / size.y).max(0.0);
                let (rect, r) = ui.allocate_exact_size(size * scale, egui::Sense::hover());
                ui.painter().image(texture.id(), rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, trf("Preview of {title}", &[("title", &title)])));
            } else {
                let text = if refused.is_some() {
                    return;
                } else if let Some((why, _)) = self.picture.file_failure(path) {
                    why.to_owned()
                } else if answer == Answer::Unavailable {
                    tr("Preview unavailable: not enough memory").to_owned()
                } else {
                    tr("Loading preview…").to_owned()
                };
                ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
            }
        });
    }

    /// Your maps (D179): recent files first, then other maps-folder files by name.
    fn your_maps_ui(&mut self, ui: &mut Ui, t: &Tokens) {
        ui.label(RichText::new(tr("Your maps")).color(t.text_dim).strong());
        if let Some(notice) = &self.recent.notice {
            ui.add(egui::Label::new(notice).wrap());
        }
        if self.screen.listed.is_none() {
            self.screen.listed = Some(self.listed_maps());
            ui.ctx().request_repaint();
        }
        let listed = self.screen.listed.clone().unwrap_or_else(|| Ok(Vec::new()));
        let notices: Vec<_> = self.recent.notice.iter().chain(self.recent.folder_notice.iter()).cloned().collect();
        let notice = (!notices.is_empty()).then(|| notices.join(" "));
        if notice != self.recent.announced_notice {
            if let Some(text) = &notice {
                self.say(text.clone());
            }
            self.recent.announced_notice = notice;
        }
        if matches!(&listed, Ok(rows) if !rows.is_empty())
            && let Some(notice) = &self.recent.folder_notice
        {
            ui.add(egui::Label::new(notice).wrap());
        }
        let mut remove = None;
        let mut open = None;
        // A changed selection this frame: `Some(None)` is the New map row, `Some(Some(row))` a
        // map row.
        let mut selection: Option<Option<ListedMap>> = None;
        let mut focus = self.screen.focus_map.take();
        let mut focus_new = std::mem::take(&mut self.screen.focus_new_map);
        let mut rows = Vec::new();
        // New map (#657): pinned above the scrolling rows so it is always visible, styled as
        // one of them, and selected while the new-map choices show. Choosing it (click, Enter
        // or Space activates the button; an arrow moves the focus and with it the selection, as
        // between map rows) only clears the selected map: the choices in `screen` are untouched,
        // so kind, settings and what was typed are as they were. Tab only passes it: the map
        // chosen, and its preview, stay. It stays here after Open was cancelled or failed, which
        // change nothing on the screen.
        let new_selected = self.screen.selected.is_none();
        let new_map = ui
            .push_id("new-map", |ui| {
                ui.add(
                    egui::Button::selectable(new_selected, RichText::new(tr("New map")).color(if new_selected { t.on_accent } else { t.text }))
                        .min_size(egui::vec2(0.0, ui.spacing().interact_size.y * 1.4)),
                )
            })
            .inner;
        ui.ctx().accesskit_node_builder(new_map.id, |n| {
            n.set_description(tr("Show the new map choices."));
            n.set_selected(new_selected);
        });
        if new_map.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(new_map.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
            if ui.input(|i| i.key_pressed(egui::Key::ArrowDown))
                && let Ok(maps) = &listed
                && let Some(first) = maps.first()
            {
                selection = Some(Some(first.clone()));
                focus = Some(first.path.clone());
            }
        }
        if new_map.clicked() {
            new_map.request_focus();
            selection = Some(None);
        }
        match &listed {
            Err(why) => {
                ui.add(egui::Label::new(RichText::new(why.as_str()).color(t.text_dim)).wrap());
            }
            Ok(maps) if maps.is_empty() => {
                ui.add(egui::Label::new(RichText::new(tr("No maps yet: save a map here to see it in this list.")).color(t.text_dim)).wrap());
            }
            Ok(maps) => {
                egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                        n.set_role(egui::accesskit::Role::List);
                        n.set_label(tr("Your maps"));
                    });
                    let keyboard = super::FocusInView::before(ui);
                    for (index, row) in maps.iter().take(LISTED).enumerate() {
                        let (name, shown) = (&row.name, &row.path);
                        // `.fmap` in any case (`Maps::listed` matches it so). The label is the
                        // file name (#656); any title shows in the row's detail, not here.
                        let missing = self.is_recent_map(shown) && self.map_missing(shown);
                        let label = if missing { trf("{name} — Not found", &[("name", stem(name))]) } else { stem(name).to_owned() };
                        let selected = self.screen.selected.as_ref().is_some_and(|r| &r.path == shown);
                        let r = ui
                            .push_id(shown, |ui| {
                                ui.add(
                                    egui::Button::selectable(
                                        selected,
                                        RichText::new(&label).color(if selected {
                                            t.on_accent
                                        } else if missing {
                                            t.text_dim
                                        } else {
                                            t.text
                                        }),
                                    )
                                    .min_size(egui::vec2(0.0, ui.spacing().interact_size.y * 1.4)),
                                )
                            })
                            .inner
                            .on_hover_text(fantasymapcraft_platform::maps::display_map_path(shown));
                        ui.ctx().accesskit_node_builder(r.id, |n| {
                            let mut description = trf(
                                "{path}. Select to preview; Enter or double-click to open.",
                                &[("path", &fantasymapcraft_platform::maps::display_map_path(shown))],
                            );
                            if missing {
                                description.push(' ');
                                description.push_str(tr("Delete removes this missing map from the recent list."));
                            }
                            n.set_description(description);
                            n.set_selected(selected);
                        });
                        if r.has_focus() && missing && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                            remove = Some(shown.clone());
                            let next = maps.get(index + 1).or_else(|| index.checked_sub(1).and_then(|i| maps.get(i)));
                            focus = next.map(|row| row.path.clone());
                            selection = next.map(|row| Some(row.clone()));
                        }
                        if r.has_focus() {
                            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
                            let delta = ui.input(|i| {
                                if i.key_pressed(egui::Key::ArrowDown) {
                                    1
                                } else if i.key_pressed(egui::Key::ArrowUp) {
                                    -1
                                } else {
                                    0
                                }
                            });
                            if delta != 0 {
                                if index == 0 && delta < 0 {
                                    // Above the first row is New map (#657), as far up as it goes.
                                    selection = Some(None);
                                    focus_new = true;
                                } else {
                                    let next = index.saturating_add_signed(delta).min(maps.len().min(LISTED) - 1);
                                    if let Some(row) = maps.get(next) {
                                        selection = Some(Some(row.clone()));
                                        focus = Some(row.path.clone());
                                    }
                                }
                            }
                        }
                        if r.clicked() {
                            r.request_focus();
                        }
                        if r.clicked() || r.gained_focus() {
                            selection = Some(Some(row.clone()));
                        }
                        if r.double_clicked() || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                            open = Some(Ok(shown.clone()));
                        }
                        rows.push((shown.clone(), r));
                    }
                    if maps.len() > LISTED {
                        let more = trn("and {n} more: Open a map…", "and {n} more: Open a map…", (maps.len() - LISTED) as u64);
                        if ui.button(more).clicked() {
                            open = Some(Err(()));
                        }
                    }
                    keyboard.keep(ui, false);
                });
            }
        }
        if focus_new {
            // Pinned above the rows: there is nothing to scroll to it.
            new_map.request_focus();
        }
        if let Some(path) = focus
            && let Some((_, r)) = rows.iter().find(|(p, _)| *p == path)
        {
            // The list scrolls to it once it has the keyboard.
            r.request_focus();
        }
        if let Some(selected) = selection.clone()
            && self.screen.selected != selected
        {
            self.stop_waiting();
            match selected {
                Some(row) => {
                    self.screen.selected = Some(row.clone());
                    self.picture.want_file(&row.path);
                    let name = stem(&row.name).to_owned();
                    self.say(trf("{name} selected. Loading preview…", &[("name", &name)]));
                }
                None => {
                    // Back to the choices as they were (#657): only the selected map and its
                    // picture go; `screen`'s choices are not touched.
                    if self.screen.selected.is_some() {
                        self.screen.selected = None;
                        self.picture.release();
                        self.say(tr("New map choices"));
                    }
                }
            }
        }
        if let Some(path) = remove {
            self.remove_recent_map(&path);
            self.screen.selected = selection.flatten();
        }
        match open {
            Some(Ok(path)) => self.open_selected(&path),
            Some(Err(())) => {
                self.stop_waiting();
                self.open();
            }
            None => {}
        }
    }

    /// The start screen: see the [module](self) docs.
    pub(super) fn start(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let ctx = ui.ctx().clone();
        // Read before the widgets: Escape and Enter belong to a text field that has the keyboard.
        let typing = ctx.text_edit_focused();
        let unfocused = ctx.memory(|m| m.focused().is_none());
        // A prompt over the screen (recover a map, keep this map) has the keys.
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        let (enter, escape) = (enter && self.prompt.is_none(), escape && self.prompt.is_none());
        // Escape stops a Start waiting for its picture before it goes back.
        let escape = !self.picture_frame(&ctx, escape && !typing) && escape;
        let over = self.screen.over.is_some() && self.session.map().is_some();
        // Narrower in a narrow window, or with large text, so the choices keep their width.
        let column = START_COLUMN.min(ui.available_width() * 0.3);
        let room = ui.available_width() - column - 2.0 * START_GUTTER;
        let beside = room - START_CONTROLS.min(room) - START_GUTTER >= START_COLUMN;
        // In a low window, or with large text, the steps scroll and Start stays below them: it has the keyboard from
        // the first, and the first step is what is seen.
        let foot = self.screen.scrolls && self.screen.selected.is_none();
        let mut small = foot && !beside;
        egui::Panel::left("start-maps")
            .exact_size(column)
            .resizable(false)
            .frame(egui::Frame::new().fill(t.chrome).inner_margin(START_PADDING).stroke(egui::Stroke::new(1.0, t.card_border)))
            .show(ui, |ui| {
                // No "New map" heading here (#657): the New map row at the top of Your maps
                // below is that control, and two controls named alike would confuse the
                // keyboard and a screen reader alike.
                if ui.button(tr("Open a map…")).clicked() {
                    self.stop_waiting();
                    self.open();
                }
                ui.add_space(ui.spacing().item_spacing.y * 3.0);
                // Where the steps scroll the picture's place is out of sight below them, so it is here, small, under the maps, while
                // those keep most of the column.
                let whole = ui.available_rect_before_wrap();
                let words = 5.0 * ui.text_style_height(&egui::TextStyle::Body);
                let high = (whole.width() + words).min(whole.height() * 0.55);
                small &= high > 2.0 * words;
                let (maps, picture) = whole.split_top_bottom_at_y(whole.bottom() - if small { high } else { 0.0 });
                ui.scope_builder(egui::UiBuilder::new().max_rect(maps), |ui| {
                    ui.set_max_height(maps.height());
                    self.your_maps_ui(ui, &t);
                });
                if small {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(picture), |ui| {
                        // It stands under Your maps and is none of them.
                        ui.separator();
                        ui.label(RichText::new(tr("Preview")).color(t.text_dim).small().strong());
                        self.picture_ui(ui, &t);
                    });
                }
            });
        let mut margin = egui::Margin::from(START_GUTTER);
        if foot {
            margin.bottom = 0;
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.backdrop).inner_margin(margin)).show(ui, |ui| {
            let tall = ui.available_height();
            let start = self.screen.start_height.max(START_HEIGHT) + 2.0 * START_PADDING;
            let shown = if foot { cut(tall - start, &self.screen.rows) } else { tall };
            let keys = (escape, enter && unfocused && !foot, typing);
            let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
            egui::ScrollArea::vertical().auto_shrink(false).max_height(shown).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                let focus = super::FocusInView::before(ui);
                let top = ui.min_rect().top();
                ui.data_mut(|d| d.insert_temp(rows_id(), Vec::<egui::Rangef>::new()));
                let high = self.start_choices(ui, &t, over, shown, (!foot, beside, small), keys);
                let rows = ui.data_mut(|d| d.remove_temp::<Vec<egui::Rangef>>(rows_id())).unwrap_or_default();
                let rows: Vec<_> = rows.into_iter().map(|r| egui::Rangef::new((r.min - top).round(), (r.max - top).round())).collect();
                if foot && rows != self.screen.rows {
                    ui.ctx().request_discard("where the steps are cut");
                }
                self.screen.rows = rows;
                // As much room as there is when Start stands after them, so that where it stands does not decide where it stands.
                let scrolls = high + start > tall - if foot { START_GUTTER } else { 0.0 } + 1.0;
                if scrolls == self.screen.scrolls {
                    focus.keep(ui, false);
                } else {
                    // Start moves, and the keyboard with it: the steps are seen from the first.
                    let up = egui::vec2(0.0, (ui.clip_rect().top() - ui.min_rect().top()).max(0.0));
                    ui.scroll_with_delta_animation(up, egui::style::ScrollAnimation::none());
                    self.screen.scrolls = scrolls;
                    ui.ctx().request_discard("where Start is");
                }
            });
            if foot {
                // A footer of its own, with a line above it: what is over the line goes on under it.
                let across = ui.max_rect().x_range().expand(START_GUTTER);
                let footer = egui::Rect::from_x_y_ranges(across, ui.cursor().top()..=ui.max_rect().bottom());
                ui.painter().rect_filled(footer, 0.0, t.chrome);
                ui.painter().hline(across, footer.top(), egui::Stroke::new(1.0, t.field_border));
                ui.add_space(((footer.height() - self.screen.start_height) / 2.0).max(START_PADDING));
                self.start_button(ui, &t, enter && unfocused && !typing);
            }
        });
    }

    /// The start screen's main area, `tall` points of which show at once: the heading, the steps, and the picture beside
    /// them, or below them where the window has no room for both (not `beside`), but where it is shown `elsewhere`, with Start after the
    /// steps when `start`; returns how high the steps are without it. `keys`: Escape, Enter with nothing focused, and
    /// whether a text field has the keyboard.
    fn start_choices(
        &mut self,
        ui: &mut Ui,
        t: &Tokens,
        over: bool,
        tall: f32,
        (start, beside, elsewhere): (bool, bool, bool),
        (escape, enter, typing): (bool, bool, bool),
    ) -> f32 {
        let top = ui.cursor().top();
        if over {
            let title = self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default();
            let r = ui.button(trf("Back to {title}", &[("title", &title)]));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(tr("Escape also goes back; the map is as you left it.")));
            if r.clicked() || (escape && !typing) {
                self.back();
                return 0.0;
            }
        }
        let room = ui.available_width();
        // Where the picture's own place is out of view, or no map is selected for one.
        if let Some(why) = self.screen.refusal().filter(|_| !beside || self.screen.selected.is_none()) {
            egui::Frame::new().fill(t.card).stroke(egui::Stroke::new(1.0, t.danger)).corner_radius(t.r()).inner_margin(START_PADDING).show(ui, |ui| {
                // Clear of the bar this scrolls by.
                ui.set_width(ui.available_width() - START_PADDING);
                ui.add(egui::Label::new(RichText::new(why).color(t.text).strong()).wrap());
            });
            ui.add_space(START_PADDING);
        }
        ui.heading(tr("What are you making?"));
        // Keeping edits for recovery needs a data folder and a build that writes map files;
        // without either, the map is in memory only (rule 15, D164, D170).
        let subtitle = if crate::app::CANNOT_SAVE {
            tr("Choose a kind of map, a start and a paper. The paper and the land can change later.")
        } else if self.host.app.is_some() {
            tr("Choose a kind of map, a start and a paper. The paper and the land can change later; edits are kept for recovery until you save.")
        } else if crate::app::IN_A_PAGE {
            tr("Choose a kind of map, a start and a paper. The paper and the land can change later. The map is kept in this page only until you save it.")
        } else {
            tr(
                "Choose a kind of map, a start and a paper. The paper and the land can change later. Without a data folder, the map is kept in memory only until you save it.",
            )
        };
        ui.label(RichText::new(subtitle).color(t.text_dim));
        if crate::app::CANNOT_SAVE {
            ui.add(egui::Label::new(RichText::new(crate::app::cannot_save()).color(t.danger)).wrap());
        }
        let controls = START_CONTROLS.min(room);
        let left = tall - (ui.cursor().top() - top);
        let steps = |editor: &mut Self, ui: &mut Ui| {
            ui.set_width(controls);
            editor.start_controls(ui, t);
            let high = ui.min_rect().bottom() - top;
            if start && editor.screen.selected.is_none() {
                ui.add_space(ui.spacing().item_spacing.y * 4.0);
                editor.start_button(ui, t, enter && !typing);
            }
            high
        };
        if beside {
            ui.horizontal_top(|ui| {
                let high = ui.vertical(|ui| steps(self, ui)).inner;
                ui.add_space(START_GUTTER);
                self.start_picture(ui, t, egui::vec2(ui.available_width(), left.max(START_CONTROLS)));
                high
            })
            .inner
        } else {
            let high = ui.vertical(|ui| steps(self, ui)).inner;
            ui.add_space(START_GUTTER);
            if !elsewhere {
                self.start_picture(ui, t, egui::vec2(room, room.min(START_CONTROLS)));
            }
            high
        }
    }

    /// The live picture (V8c) on its card, `size` with its edge.
    fn start_picture(&mut self, ui: &mut Ui, t: &Tokens, size: egui::Vec2) {
        // Its stroke (1 point a side) and margin inside the room left.
        let inset = 2.0 * (1.0 + START_GUTTER);
        egui::Frame::new().fill(t.card).stroke(egui::Stroke::new(1.0, t.card_border)).corner_radius(t.r()).inner_margin(START_GUTTER).show(ui, |ui| {
            ui.set_min_size(size - egui::vec2(inset, inset));
            ui.set_max_size(size - egui::vec2(inset, inset));
            self.picture_ui(ui, t);
        });
    }

    /// The numbered steps.
    fn start_controls(&mut self, ui: &mut Ui, t: &Tokens) {
        let before = self.screen.recipe();
        let before_seed = self.screen.seed.text.clone();
        let papers = self.papers.clone();
        // While Start waits for its picture the choices are frozen (ruling 4).
        let said = ui.add_enabled_ui(!self.screen.waiting, |ui| self.choice_controls(ui, t, &papers)).inner;
        if before != self.screen.recipe() || before_seed != self.screen.seed.text {
            self.screen.refused = None;
            if self.screen.selected.take().is_some() {
                self.picture.release();
                self.say(tr("New map choices"));
            }
        }
        if let Some(said) = said {
            self.say(said);
        }
    }

    /// Start, and why a seed is refused. `enter`: Enter was pressed with nothing focused.
    fn start_button(&mut self, ui: &mut Ui, t: &Tokens, enter: bool) {
        let papers = self.papers.clone();
        let top = ui.cursor().top();
        if let Some(why) = self.screen.seed_error() {
            ui.label(RichText::new(why).color(t.danger));
        }
        // After its picture failed, a generated start is made with empty land, and Start says so.
        let failed = self.screen.generated() && self.picture.failure(&self.screen.recipe()).is_some();
        let recipe = if failed { self.screen.recipe().with_empty_land() } else { self.screen.recipe() };
        let mut described = summary(&papers, &recipe);
        if self.screen.waiting {
            described = format!("{described} {}", tr("Waiting for the picture of these choices; Escape stops waiting."));
        }
        // On the control that has the keyboard at launch, too: a live region may not be read then (D164).
        if crate::app::CANNOT_SAVE {
            described = format!("{described} {}", crate::app::cannot_save());
        }
        let label = if failed { tr("Start with empty land") } else { tr("Start") };
        // One id wherever it is, so it keeps the keyboard.
        let r = ui
            .scope_builder(
                egui::UiBuilder::new().scope_id(egui::Id::unique("start-button")).layout(egui::Layout::top_down_justified(egui::Align::Center)),
                |ui| ui.add(egui::Button::new(RichText::new(label).color(t.on_accent).strong()).fill(t.accent).min_size(egui::vec2(0.0, START_HEIGHT))),
            )
            .inner;
        let height = r.rect.bottom() - top;
        if (height - self.screen.start_height).abs() > 0.5 {
            self.screen.start_height = height;
            ui.ctx().request_discard("Start's room");
        }
        ui.ctx().accesskit_node_builder(r.id, |n| n.set_description(described));
        // Start takes the keyboard once no prompt has it.
        if self.prompt.is_none() && std::mem::take(&mut self.screen.focus_start) {
            r.request_focus();
        }
        if r.clicked() || enter {
            self.press_start();
        }
    }

    /// How large a place a City map is of, and its width: what a change says.
    fn how_large(&mut self, ui: &mut Ui, t: &Tokens) -> Option<String> {
        let mut said = None;
        let sizes =
            [(Settlement::Village, tr("Village")), (Settlement::Town, tr("Town")), (Settlement::City, tr("Large city"))].map(|(s, name)| (Some(s), name));
        // None is marked once the width is another.
        let (of, half) = self.screen.settlement;
        let current = (of.half_extent_mu() == half).then_some(of);
        if let Some(size) = choices(ui, t, tr("How large"), &sizes, current).flatten() {
            self.screen.settlement = (size, size.half_extent_mu());
            let width = metres(size.half_extent_mu()).to_string();
            said = Some(match size {
                Settlement::Village => trf("A village, {width} m across.", &[("width", &width)]),
                Settlement::Town => trf("A town, {width} m across.", &[("width", &width)]),
                Settlement::City => trf("A large city, {width} m across.", &[("width", &width)]),
            });
        }
        let row = ui.horizontal(|ui| {
            let l = ui.add_sized([ui.spacing().interact_size.x * 2.2, ui.spacing().interact_size.y], egui::Label::new(tr("Width")));
            let mut width = metres(self.screen.settlement.1);
            let field = egui::DragValue::new(&mut width).range(WIDTHS).suffix(tr(" m")).speed(5.0).update_while_editing(false);
            let r = ui.add(field).labelled_by(l.id).on_hover_text(tr("The map's longer side, in metres."));
            ui.ctx().accesskit_node_builder(r.id, |b| b.set_label(tr("Width")));
            if r.changed() {
                self.screen.settlement.1 = (f64::from(width) / 2.0 / per_unit()).round() as u32;
                self.screen.cells_changed = true;
            }
            if !r.dragged() && std::mem::take(&mut self.screen.cells_changed) {
                said = Some(trf("{width} m across.", &[("width", &metres(self.screen.settlement.1).to_string())]));
            }
        });
        let note = tr("The map starts empty. Houses keep their size in metres, so on a smaller map you see them larger.");
        let note = ui.label(RichText::new(note).color(t.text_dim).small());
        // One row with its note, so that where the steps are cut it is the note that goes on, and the width is whole.
        row_at(ui, row.response.rect.union(note.rect));
        said
    }

    /// A look or a paper that is no longer offered is not chosen on the start screen any more either.
    pub(crate) fn screen_takes_what_is_offered(&mut self) {
        let kind = self.screen.kind;
        let there = |look: &Option<crate::app::StartLook>| match self.start_looks.get(&kind) {
            Some(looks) => looks.iter().any(|(_, l)| l == look),
            None => look.is_none(),
        };
        if !there(&self.screen.choices.look) {
            self.screen.choices.look = self.first_look(kind);
        }
        if let Some(paper) = &mut self.screen.choices.paper {
            let key = crate::app::packages::paper_key(&paper.pack, &paper.preset);
            if !self.papers.iter().any(|(k, _)| *k == key)
                && let Some((first, _)) = self.papers.first()
            {
                let (pack, preset) = crate::app::packages::paper_of(first);
                (paper.pack, paper.preset) = (pack.to_owned(), preset.to_owned());
            }
        }
    }

    /// The numbered steps: what a change of them says, if anything.
    fn choice_controls(&mut self, ui: &mut Ui, t: &Tokens, papers: &[(String, String)]) -> Option<String> {
        let mut said = None;
        step(ui, t, 1, tr("Kind of map"), None);
        let kinds = [(MapKind::World, tr("World")), (MapKind::City, tr("City")), (MapKind::Battle, tr("Battle"))];
        if let Some(kind) = choices(ui, t, tr("Kind of map"), &kinds, self.screen.kind) {
            // The symbol scale stays the share of the kind's own that it is shown as.
            use fantasymapcraft_doc::MapSettings;
            let own = |k: MapKind| MapSettings::scale_for_extent(k, f64::from(self.screen.choices.half_extent_mu) * 2.0);
            let share = self.screen.choices.symbol_scale / own(self.screen.kind);
            self.screen.choices.symbol_scale = (share * own(kind)).clamp(MapSettings::SCALE_MIN, MapSettings::SYMBOL_SCALE_MAX);
            // A look is one kind's: another kind starts from its own host look again.
            if kind != self.screen.kind {
                self.screen.choices.look = self.first_look(kind);
            }
            self.screen.kind = kind;
            said = Some(summary(papers, &self.screen.recipe()));
        }
        step(ui, t, 2, if self.screen.kind == MapKind::City { tr("How large") } else { tr("Start from") }, None);
        if self.screen.kind == MapKind::World {
            let starts = [(Ground::Generated, tr("Generated land")), (Ground::Page, tr("Land all over")), (Ground::Empty, tr("Empty sea"))];
            if let Some(from) = choices(ui, t, tr("Start from"), &starts, self.screen.from) {
                self.screen.from = from;
                said = Some(summary(papers, &self.screen.recipe()));
            }
            if self.screen.from == Ground::Generated
                && let StartLand::Generated(g) = &mut self.screen.choices.land
                && let Some(now) = land_settings(ui, t, g, &mut self.screen.seed)
            {
                said = Some(now);
            }
        } else if self.screen.kind == MapKind::City {
            said = self.how_large(ui, t).or(said);
        } else {
            let lies = [(false, tr("Rock")), (true, tr("Outdoors"))];
            let colours = self.start_ground;
            let sketch = |painter: &egui::Painter, at: egui::Rect, outdoors: bool| ground_sketch(painter, at, outdoors, &colours);
            if let Some(outdoors) = pictured(ui, t, tr("Start from"), &lies, self.screen.choices.outdoors, Some(&sketch)) {
                self.screen.choices.outdoors = outdoors;
                said = Some(summary(papers, &self.screen.recipe()));
            }
            let note = if self.screen.choices.outdoors {
                tr("Grass all over, for woods, streams and huts. No paper.")
            } else {
                tr("Rock all over, to cut rooms and caves from. No paper.")
            };
            ui.label(RichText::new(note).color(t.text_dim).small());
        }
        let mut next = 3;
        if let Some(looks) = self.start_looks.get(&self.screen.kind) {
            step(ui, t, next, tr("Look"), Some(tr("colours, symbols and lettering")));
            next += 1;
            let names: Vec<String> = looks.iter().map(|(name, _)| tr_text(name)).collect();
            let options: Vec<(usize, &str)> = names.iter().map(String::as_str).enumerate().collect();
            let at = looks.iter().position(|(_, l)| *l == self.screen.choices.look).unwrap_or(0);
            if let Some((_, look)) = choices(ui, t, tr("Look"), &options, at).and_then(|i| looks.get(i)) {
                self.screen.choices.look = look.clone();
                said = Some(summary(papers, &self.screen.recipe()));
            }
        }
        // Battle maps take no paper (ruling 6): no step, nothing to reach.
        if self.screen.kind != MapKind::Battle
            && let Some(current) = self.screen.choices.paper.as_ref().map(|p| crate::app::packages::paper_key(&p.pack, &p.preset))
        {
            step(ui, t, next, tr("Paper"), Some(tr("the bottom layer you draw on")));
            let names: Vec<(String, String)> = papers.iter().map(|(id, name)| (id.clone(), tr_text(name))).collect();
            let options: Vec<(usize, &str)> = names.iter().enumerate().map(|(i, (_, name))| (i, name.as_str())).collect();
            let at = names.iter().position(|(id, _)| *id == current).unwrap_or(0);
            if let Some(i) = choices(ui, t, tr("Paper"), &options, at)
                && let (Some(paper), Some((id, _))) = (self.screen.choices.paper.as_mut(), names.get(i))
            {
                let (pack, preset) = crate::app::packages::paper_of(id);
                (paper.pack, paper.preset) = (pack.to_owned(), preset.to_owned());
                said = Some(summary(papers, &self.screen.recipe()));
            }
            next += 1;
        }
        self.way_to_packages(ui, t, &self.not_shown_at_start(self.screen.kind));
        // The map's shape (#789), then the two sizes (D217) every kind takes: map scale 1 and the extent's symbol scale
        // unless chosen, exactly as a new map has always started.
        step(ui, t, next, tr("Sizes"), None);
        // A Battle map's size is its cells (D263 6a), typed or stepped with the arrows.
        if let (MapKind::Battle, Some(cells)) = (self.screen.kind, self.screen.choices.cells.as_mut()) {
            let max = fantasymapcraft_engine::tools::map::MAX_CELLS;
            for (i, label) in [(0, tr("Cells wide")), (1, tr("Cells high"))] {
                // Said as it is typed or stepped, and once at the end of a drag.
                let (changed, dragging, let_go) = cells_row(ui, label, &mut cells[i], max);
                if changed && dragging {
                    self.screen.cells_changed = true;
                } else if changed || let_go && std::mem::take(&mut self.screen.cells_changed) {
                    said = Some(trf("{wide} by {high} cells.", &[("wide", &cells[0].to_string()), ("high", &cells[1].to_string())]));
                }
            }
            ui.label(RichText::new(tr("Each cell is 64 map units, the size a token stands on.")).color(t.text_dim).small());
        } else {
            ui.label(tr("Shape"));
            let shapes: Vec<(Shape, &str)> = Shape::ALL.into_iter().map(|s| (s, shape_name(s))).collect();
            if let Some(shape) = choices(ui, t, tr("Shape"), &shapes, self.screen.choices.shape) {
                self.screen.choices.shape = shape;
                said = Some(trf("Shape: {shape}.", &[("shape", shape_name(shape))]));
            }
            ui.label(RichText::new(tr("A4 is the shape of A3 too. 4:3, 16:9 and 21:9 are screens.")).color(t.text_dim).small());
            let mut upright = self.screen.choices.upright;
            let square = self.screen.choices.shape == Shape::Square;
            let r = ui.add_enabled(!square, egui::Checkbox::new(&mut upright, tr("Upright")));
            let r = r.on_hover_text(tr("Higher than it is wide, as a page of a book.")).on_disabled_hover_text(tr("A square is as high as it is wide."));
            if r.changed() {
                self.screen.choices.upright = upright;
                said = Some(tr(if upright { "The map stands: higher than it is wide." } else { "The map lies: wider than it is high." }).to_owned());
            }
        }
        let usual = self.screen.recipe().usual_symbol_scale();
        let scales = [
            (true, Scale::MAP, tr("Makes symbols and names bigger or smaller together."), self.screen.choices.map_scale),
            (
                false,
                Scale::symbol(usual),
                tr("How large symbols are, and names as you first place them. The picture shows it."),
                self.screen.choices.symbol_scale,
            ),
        ];
        for (is_map, scale, help, current) in scales {
            let mut value = current;
            let (changed, settled, bad, active) = scale_row(ui, scale, help, &mut value);
            if changed {
                if is_map {
                    self.screen.choices.map_scale = value;
                } else {
                    self.screen.choices.symbol_scale = value;
                }
                if active {
                    self.screen.scale_changed = true;
                }
            }
            ui.label(RichText::new(help).color(t.text_dim).small());
            if bad {
                said = Some(scale.refusal());
            } else if settled && (changed || std::mem::take(&mut self.screen.scale_changed)) {
                said = Some(trf("{label} {value}.", &[("label", tr(scale.name)), ("value", &scale.shown(value))]));
            }
        }
        said
    }
}
