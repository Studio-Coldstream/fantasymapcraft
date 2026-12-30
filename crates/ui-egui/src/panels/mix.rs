//! A mix's symbols: how often each is picked beside the others (N-B-18) and the colours it wears, while choosing the mix of Fill
//! with symbols and the Scatter brush, and in a fill's Properties.
//!
//! Each symbol has a row: a swatch of its main colour, its name, and once there are two, its number and what part of all that is.
//! The swatch opens the colours in a panel below the rows, which stay in sight with the row it is for marked: Done and Cancel
//! first, then the map's, yours and the balanced colours as swatches, the look's again, the symbol's other parts, and sliders
//! under "Any other colour". "+ Colour" puts the symbol in the mix once more, in another colour, which is how a wood is mostly
//! green with one tree in eight pale. A mix being chosen takes a change at once; a fill's Properties keep it until it is applied
//! to the fill, one undo step.

use egui::{RichText, Ui};
use fantasymapcraft_base::{Message, ObjectId, Seed};
use fantasymapcraft_derive::pack::{Colour, Role};
use fantasymapcraft_derive::{BALANCED_MIX, Budget, CancelToken, NoProgress, SymbolRole, ViewId, Work};
use fantasymapcraft_doc::object::{MAX_MIX, SymbolChoice};
use fantasymapcraft_doc::{CoreKind, MixItem, Payload, RefId, RoadRoom, SourceRef, SourceRole, StyleOverrides};
use serde_json::{Map as Json, Value, json};

use super::colours::{Called, Groups, Picked, colour_strip, hex, shown, swatch};
use super::form;
use super::library::slot_label;
use super::parts::{is_tree, part_name};

use crate::app::{Editor, Focus};
use crate::i18n::{message, tr, trf};
use crate::theme::Tokens;

/// The most a symbol is picked for one of another, as far as the editor's numbers go.
const MOST: u32 = 100;

/// The rows shown at once; the sheet scrolls as a whole, so only a longer mix scrolls by itself.
const ROWS: usize = 8;

/// The rows shown at once above the open colours, so that a low window has room for both.
const ROWS_ABOVE: usize = 4;

/// A symbol of a mix, as a row shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub symbol: SymbolChoice,
    pub weight: u32,
    pub style: StyleOverrides,
    /// Its place in the mix of the fill it is of.
    from: usize,
    /// What it was chosen as in Symbols, where that is a kind of one package's ([`super::library::slot_key`]): shown by its first drawing.
    key: Option<String>,
}

impl Row {
    /// What was just chosen, by its slot or as a kind of one of the packs of the map it is for; `None` for what is neither.
    pub(crate) fn of_slot(key: &str, on: (Option<&fantasymapcraft_doc::Map>, fantasymapcraft_engine::Loaded<'_>)) -> Option<Row> {
        let (slot, pack) = super::library::slot_and_pack(key);
        let symbol = match pack {
            None => SymbolChoice::Slot { slot: RefId::new(slot).ok()?, variant_seed: Seed(0) },
            Some(id) => super::library::one_of(on, id, slot, super::library::mode_of(on.0?.kind()), Seed(0))?,
        };
        Some(Row { symbol, weight: 1, style: StyleOverrides::default(), from: 0, key: pack.map(|_| key.to_owned()) })
    }

    fn stored((from, m): (usize, &MixItem)) -> Row {
        Row { symbol: m.symbol.clone(), weight: m.weight, style: m.style.clone(), from, key: None }
    }

    /// What it is in Symbols: the slot it shows, or a package's kind, if it is one.
    pub fn slot(&self) -> Option<&str> {
        if self.key.is_some() {
            return self.key.as_deref();
        }
        match &self.symbol {
            SymbolChoice::Slot { slot, .. } => Some(slot.as_str()),
            SymbolChoice::Pinned { .. } => None,
        }
    }

    fn name(&self) -> String {
        if let Some(key) = &self.key {
            return slot_label(key);
        }
        match &self.symbol {
            SymbolChoice::Slot { slot, .. } => slot_label(slot.as_str()),
            SymbolChoice::Pinned { symbol, .. } => symbol.as_str().to_owned(),
        }
    }

    /// Whether both show the same symbol, in whatever drawings of it.
    fn shows_as(&self, other: &Row) -> bool {
        match (&self.symbol, &other.symbol) {
            (SymbolChoice::Slot { slot: a, .. }, SymbolChoice::Slot { slot: b, .. }) => a == b,
            (a, b) => a == b,
        }
    }

    fn own(&self, role: Role) -> Option<Colour> {
        self.style.colours.iter().find(|c| c.role.as_str() == role.as_str()).map(|c| Colour(c.rgba))
    }

    /// Its colours as the commands take them.
    fn colours(&self) -> Value {
        Value::Object(self.style.colours.iter().map(|c| (c.role.as_str().to_owned(), json!(hex(Colour(c.rgba))))).collect::<Json<_, _>>())
    }

    /// Itself as `scatter.fill` takes it.
    pub(crate) fn item(&self) -> Value {
        let (slot, pack) = super::library::slot_and_pack(self.slot().unwrap_or_default());
        let mut item = mix_item(slot, self.weight);
        if let Some(pack) = pack {
            item["pack"] = json!(pack);
        }
        if !self.style.is_empty() {
            item["colours"] = self.colours();
        }
        item
    }
}

/// Where a mix's rows are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// The mix being chosen in Symbols.
    Chosen,
    /// This fill's, in Properties.
    Fill(ObjectId),
}

/// The colours open below the rows.
struct Picking {
    place: Place,
    row: usize,
    role: Role,
    /// The colours it had.
    was: StyleOverrides,
    /// Its row was put in the mix by what opened them: Cancel takes it out again.
    added: bool,
    /// Just opened: the ticked swatch or the first takes the keyboard, and rows and colours come into sight together.
    fresh: bool,
    /// Whether the sliders are unfolded.
    other: bool,
}

/// New rows for a fill's mix, not kept yet.
struct Draft {
    fill: ObjectId,
    /// The mix they are for: one changed since drops them.
    had: Vec<MixItem>,
    rows: Vec<Row>,
}

/// The roles a symbol paints, with the look's colours for them.
type Looks = Vec<(SymbolChoice, Vec<SymbolRole>)>;

/// What the rows remember between frames.
#[derive(Default)]
pub(crate) struct MixRows {
    draft: Option<Draft>,
    picking: Option<Picking>,
    /// The row whose swatch takes the keyboard when it is next drawn.
    to_swatch: Option<(Place, usize)>,
    /// The roles each symbol paints and the look's colours for them, in one view.
    looks: Option<(ViewId, Looks)>,
    /// The first symbol was just chosen by a click: its row is brought into sight if it is not, so that its colours are found.
    show: bool,
    /// How many of a fill's symbols are coloured by hand, in one view.
    by_hand: Option<(ViewId, ObjectId, usize)>,
    density: Option<Density>,
}

/// How densely fill `fill` stands in `view`, in percent, and what its slider is dragged to.
#[derive(Clone, Copy)]
struct Density {
    view: ViewId,
    fill: ObjectId,
    now: f64,
    dragged: Option<f64>,
}

/// A symbol of a mix as `scatter.fill` takes it.
pub(crate) fn mix_item(slot: &str, weight: u32) -> Value {
    if weight == 1 { json!({ "slot": slot }) } else { json!({ "slot": slot, "weight": weight }) }
}

/// What part of all picks `weight` is, in percent, to a tenth where it is not whole; under one, it says so.
fn part(weight: u32, all: u64) -> String {
    let tenths = (f64::from(weight) * 1000.0 / all.max(1) as f64).round() as u64;
    match (tenths, tenths % 10) {
        (0..10, _) => tr("under 1 %").to_owned(),
        (_, 0) => format!("{} %", tenths / 10),
        (_, tenth) => format!("{}.{tenth} %", tenths / 10),
    }
}

/// What a mix is called in few words: each symbol once, with how many colours it has where they are several.
pub(crate) fn summary(rows: &[Row]) -> String {
    let mut seen: Vec<(&Row, usize)> = Vec::new();
    for row in rows {
        match seen.iter_mut().find(|(r, _)| r.shows_as(row)) {
            Some((_, n)) => *n += 1,
            None => seen.push((row, 1)),
        }
    }
    let word = |(row, n): &(&Row, usize)| match n {
        1 => row.name(),
        n => trf("{symbol}, {n} colours", &[("symbol", &row.name()), ("n", &n.to_string())]),
    };
    let apart = if seen.iter().any(|(_, n)| *n > 1) { "; " } else { ", " };
    seen.iter().map(word).collect::<Vec<_>>().join(apart)
}

/// What was done to the rows in a frame.
enum Did {
    Open(usize),
    Again(usize),
    Remove(usize),
}

impl MixRows {
    /// The next frame brings the chosen mix's rows into sight.
    pub(super) fn show_rows(&mut self) {
        self.show = true;
    }

    /// Rows of the mix being chosen go: those `gone` says, by their places. Open colours stay with their row, and go with it.
    pub(crate) fn rows_go(&mut self, gone: impl Fn(usize) -> bool) {
        if let Some(p) = self.picking.as_mut().filter(|p| p.place == Place::Chosen) {
            if gone(p.row) {
                self.picking = None;
            } else {
                p.row -= (0..p.row).filter(|i| gone(*i)).count();
            }
        }
    }
}

impl Editor {
    /// The roles `symbol` paints, with the look's colours.
    fn mix_roles(&mut self, symbol: &SymbolChoice) -> Vec<SymbolRole> {
        let (map, view) = self.session.view();
        let known = self.mix.looks.take().filter(|(of, _)| *of == view).map(|(_, known)| known).unwrap_or_default();
        let found = known.iter().find(|(s, _)| s == symbol).map(|(_, roles)| roles.clone());
        let roles = found.clone().unwrap_or_else(|| {
            let cancel = CancelToken::new();
            let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
            let look = self.session.look();
            let roles = look.and_then(|look| {
                fantasymapcraft_derive::symbol_roles(self.session.packs(), look, map, symbol, &StyleOverrides::default(), &mut work).ok().flatten()
            });
            roles.unwrap_or_default()
        });
        let mut known = known;
        if found.is_none() {
            known.push((symbol.clone(), roles.clone()));
        }
        self.mix.looks = Some((view, known));
        roles
    }

    /// The rows of the mix `rows` (see the [module](self) docs), which take what is changed in them.
    fn mix_rows(&mut self, ui: &mut Ui, t: &Tokens, place: Place, rows: &mut Vec<Row>) {
        if self.mix.picking.as_ref().is_some_and(|p| p.place != place || p.row >= rows.len()) {
            self.mix.picking = None;
        }
        // Escape is the open colours' wherever the keyboard is.
        if self.mix.picking.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_mix_colours(rows, false);
        }
        let roles: Vec<Vec<SymbolRole>> = rows.iter().map(|r| self.mix_roles(&r.symbol)).collect();
        let groups = self.colour_groups();
        let called = |c: Colour| match self.called(c) {
            Called::Map(name) => trf("{colour} of the map", &[("colour", &name)]),
            Called::Named(name) => name,
            Called::Own => hex(c),
        };
        // What each is called: its symbol, its colour if it has one of its own, and its turn where that does not tell it apart.
        let own: Vec<Option<String>> = rows
            .iter()
            .zip(&roles)
            .map(|(row, roles)| {
                let main = fantasymapcraft_derive::main_role(roles).and_then(|role| row.own(role));
                main.map(called).or_else(|| (!row.style.is_empty()).then(|| tr("Own colours").to_owned()))
            })
            .collect();
        let mut names: Vec<String> = Vec::with_capacity(rows.len());
        for (row, own) in rows.iter().zip(&own) {
            let name = own.as_ref().map_or_else(|| row.name(), |c| format!("{}, {c}", row.name()));
            let same = names.iter().filter(|n| **n == name || n.starts_with(&format!("{name} ("))).count();
            names.push(if same == 0 { name } else { format!("{name} ({})", same + 1) });
        }
        let (several, all): (bool, u64) = (rows.len() > 1, rows.iter().map(|r| u64::from(r.weight)).sum());
        let (side, gap) = (ui.spacing().interact_size.y, ui.spacing().item_spacing.x);
        let (add, remove) = (tr("+ Colour"), tr("Remove"));
        let font = egui::TextStyle::Button.resolve(ui.style());
        let wide = |ui: &Ui, text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), t.text).size().x;
        let button = [add, remove].map(|text| wide(ui, text)).into_iter().fold(0.0, f32::max) + 2.0 * ui.spacing().button_padding.x;
        let share = [part(3, 8), part(1, 1000)].map(|text| wide(ui, &text)).into_iter().fold(0.0, f32::max);
        let number = wide(ui, "100") + 2.0 * ui.spacing().button_padding.x + 2.0;
        let mut did = None;
        // Fewer at once above the open colours, the one they are for among them.
        let most = if self.mix.picking.is_some() { ROWS_ABOVE } else { ROWS };
        let scrolls = rows.len() > most;
        // The scroll bar of a long mix has its room beside the rows.
        let room = ui.available_width() - if scrolls { ui.spacing().scroll.bar_width + gap } else { 0.0 };
        // The numbers begin where the panel's other controls do, the names before them.
        let grid = form::Grid::of(ui.available_width());
        let counted = if several { number + share + 2.0 * gap } else { 0.0 };
        let named =
            if several && !grid.stacked { grid.label + form::GAP - form::SWATCH - 2.0 * gap } else { room - form::SWATCH - gap - counted - button - gap };
        // Where that leaves no room for the button at the end, or too little for the name, it goes under the name.
        let tight = form::SWATCH + gap + named + counted + gap + button > room + 0.5 || named < 2.5 * side;
        let widest = if tight && (grid.stacked || !several) { room - form::SWATCH - gap - counted } else { named };
        // The button ends at the right edge.
        let share = if tight { share } else { room - form::SWATCH - widest - number - button - 4.0 * gap };
        let top = ui.cursor().top();
        let mut list = |this: &mut Editor, ui: &mut Ui| {
            for i in 0..rows.len() {
                let (Some(roles), Some(name), Some(own)) = (roles.get(i), names.get(i), own.get(i)) else { continue };
                let main = fantasymapcraft_derive::main_role(roles);
                let open = this.mix.picking.as_ref().is_some_and(|p| p.row == i);
                let first = rows.get(i).is_some_and(|row| !rows.iter().take(i).any(|r| r.shows_as(row)));
                let full = rows.len() as u64 >= MAX_MIX;
                let Some(row) = rows.get_mut(i) else { continue };
                // Room for the mark of the row whose colours are open, which lies under all of it.
                let mark = ui.painter().add(egui::Shape::Noop);
                let line = ui.horizontal_top(|ui| {
                    ui.set_min_height(side);
                    let look = roles.iter().find(|r| Some(r.role) == main).and_then(shown);
                    let state = own.clone().unwrap_or_else(|| tr("The look's colours").to_owned());
                    let label = trf("{symbol}: choose its colours", &[("symbol", name)]);
                    let r = ui.add_enabled_ui(main.is_some(), |ui| swatch(ui, t, main.and_then(|m| row.own(m)).or(look), &label, &state, open)).inner;
                    let r = r.on_hover_text(tr("Choose its colours"));
                    if this.mix.to_swatch == Some((place, i)) {
                        this.mix.to_swatch = None;
                        r.request_focus();
                    }
                    if r.has_focus() {
                        this.canvas.region_focus = Some(Focus::SheetStart);
                    }
                    if r.clicked() {
                        did = Some(Did::Open(i));
                    }
                    ui.scope(|ui| {
                        ui.set_min_width(widest);
                        ui.set_max_width(widest);
                        // Beside the swatch's middle, with the name of its own colour under it.
                        let small = ui.text_style_height(&egui::TextStyle::Small);
                        let tall = ui.text_style_height(&egui::TextStyle::Body) + if own.is_some() { small } else { 0.0 };
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add_space((side - tall).max(0.0) / 2.0);
                            ui.add(egui::Label::new(row.name()).wrap());
                            if let Some(own) = own {
                                ui.add(egui::Label::new(RichText::new(own).small().color(t.text_dim)).wrap());
                            }
                        });
                    });
                    if several {
                        let most = MOST.max(row.weight);
                        let r = form::number_field(ui, t, number, "", |ui, _| ui.add(egui::DragValue::new(&mut row.weight).range(1..=most).speed(0.05)));
                        let share_text = part(row.weight, all);
                        ui.ctx().accesskit_node_builder(r.id, |n| {
                            n.set_label(trf("How often {symbol} is picked", &[("symbol", name)]));
                            n.set_description(trf("{share} of the symbols.", &[("share", &share_text)]));
                        });
                        if r.has_focus() {
                            this.canvas.region_focus = Some(Focus::SheetStart);
                            r.scroll_to_me(None);
                        }
                        ui.allocate_ui_with_layout(egui::vec2(share, side), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(share);
                            ui.label(RichText::new(&share_text).color(t.text_dim));
                        });
                    }
                    if !tight {
                        let middle = egui::Layout::left_to_right(egui::Align::Center);
                        let at_end = ui.allocate_ui_with_layout(egui::vec2(button, side), middle, |ui| {
                            this.mix_row_button(ui, (&row.name(), name), (first, !full && main.is_some()), i)
                        });
                        did = at_end.inner.or(did.take());
                    }
                });
                if tight {
                    ui.horizontal(|ui| {
                        ui.add_space(form::SWATCH + form::GAP);
                        did = this.mix_row_button(ui, (&row.name(), name), (first, !full && main.is_some()), i).or(did.take());
                    });
                }
                if open {
                    let rect = line.response.rect.expand2(egui::vec2(4.0, 2.0));
                    ui.painter().set(mark, egui::Shape::rect_filled(rect, t.r(), t.hover));
                    let bar = egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + 3.0, rect.bottom()));
                    ui.painter().rect_filled(bar, 0.0, t.accent);
                    if scrolls && this.mix.picking.as_ref().is_some_and(|p| p.fresh) {
                        line.response.scroll_to_me(None);
                    }
                }
            }
        };
        if scrolls {
            egui::ScrollArea::vertical()
                .id_salt(("mix rows", matches!(place, Place::Chosen)))
                .max_height(most as f32 * (side + 6.0) * if tight { 2.0 } else { 1.0 })
                .auto_shrink([false, true])
                .show(ui, |ui| list(self, ui));
        } else {
            list(self, ui);
        }
        if let Some(i) = self.mix.picking.as_ref().map(|p| p.row)
            && let (Some(roles), Some(name)) = (roles.get(i), names.get(i))
        {
            self.mix_colours(ui, t, rows, (i, name.as_str(), top), roles, &groups);
        }
        match did {
            Some(Did::Open(i)) => {
                let again = self.mix.picking.as_ref().is_some_and(|p| p.row == i);
                self.mix.picking = None;
                if !again {
                    self.open_mix_colours(place, rows, i);
                }
            }
            Some(Did::Again(i)) => {
                let (Some(row), Some(roles)) = (rows.get(i).cloned(), roles.get(i)) else { return };
                let last = rows.iter().rposition(|r| r.shows_as(&row)).unwrap_or(i);
                let name = row.name();
                let another = another_colour(rows, &row, roles);
                let style = another.map_or_else(StyleOverrides::default, |(role, c)| self.painted(&row.symbol, &StyleOverrides::default(), role, c));
                rows.insert(last + 1, Row { weight: 1, style, ..row });
                self.open_mix_colours(place, rows, last + 1);
                if let Some(p) = &mut self.mix.picking {
                    p.added = true;
                }
                self.say(trf("{symbol} is in the mix once more: choose its colour.", &[("symbol", &name)]));
            }
            Some(Did::Remove(i)) if i < rows.len() => {
                rows.remove(i);
                self.mix.picking = None;
                self.mix.to_swatch = Some((place, i.saturating_sub(1)));
                self.say(trf("Removed {symbol} from the mix.", &[("symbol", names.get(i).map_or("", String::as_str))]));
            }
            _ => {}
        }
    }

    /// The button at the end of row `i` of a mix, of the symbol `name`, called `called` there: its symbol in another colour, `can`
    /// it be added, on the `first` row that has the symbol, else the row's Remove.
    fn mix_row_button(&mut self, ui: &mut Ui, (name, called): (&str, &str), (first, can): (bool, bool), i: usize) -> Option<Did> {
        let (r, does) = if first {
            let r = ui.add_enabled(can, egui::Button::new(tr("+ Colour")));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("+ Colour: {symbol} again, in another colour", &[("symbol", name)])));
            (r.on_hover_text(trf("Puts {symbol} in the mix once more, in another colour.", &[("symbol", name)])), Did::Again(i))
        } else {
            let r = ui.button(tr("Remove"));
            ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(trf("Remove {symbol} from the mix", &[("symbol", called)])));
            (r, Did::Remove(i))
        };
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        r.clicked().then_some(does)
    }

    /// `style` of `symbol` with `role` in `c`, its shaded side with it unless that was given a colour by itself.
    fn painted(&self, symbol: &SymbolChoice, style: &StyleOverrides, role: Role, c: Colour) -> StyleOverrides {
        let sides = self.shaded_sides(symbol, style, role, Some(c));
        std::iter::once((role, Some(c))).chain(sides).fold(style.clone(), |style, (role, c)| {
            let (Some(c), Ok(key)) = (c, RefId::new(role.as_str())) else { return style };
            style.with_colour(key, c.0).unwrap_or(style)
        })
    }

    fn open_mix_colours(&mut self, place: Place, rows: &[Row], i: usize) {
        let Some(row) = rows.get(i) else { return };
        let Some(role) = fantasymapcraft_derive::main_role(&self.mix_roles(&row.symbol)) else { return };
        self.mix.picking = Some(Picking { place, row: i, role, was: row.style.clone(), added: false, fresh: true, other: false });
    }

    /// Closes the open colours, keeping what was chosen, or putting back what the row had, or taking out the row they were opened
    /// with; its swatch gets the keyboard.
    fn close_mix_colours(&mut self, rows: &mut Vec<Row>, keep: bool) {
        let Some(p) = self.mix.picking.take().filter(|p| p.row < rows.len()) else { return };
        self.mix.to_swatch = Some((p.place, p.row));
        if !keep && p.added {
            let name = rows.remove(p.row).name();
            self.mix.to_swatch = Some((p.place, p.row.saturating_sub(1)));
            return self.say(trf("{symbol} is not added in another colour.", &[("symbol", &name)]));
        }
        let Some(row) = rows.get_mut(p.row) else { return };
        if !keep {
            row.style = p.was;
            return self.say(tr("The old colour is back."));
        }
        let (name, own) = (row.name(), row.own(p.role));
        let roles = self.mix_roles(&rows[p.row].symbol);
        let part = roles.iter().find(|r| r.role == p.role).map(|r| self.mix_part(&rows[p.row], r, &roles)).unwrap_or_default();
        let what =
            if fantasymapcraft_derive::main_role(&roles) == Some(p.role) { name } else { trf("{symbol}, {part}", &[("symbol", &name), ("part", &part)]) };
        let said = own.map_or_else(|| trf("{what} has the look's colour.", &[("what", &what)]), |c| self.called(c).said(&what));
        // In Properties the map changes only once it is applied.
        let waits = matches!(p.place, Place::Fill(_)) && rows.get(p.row).is_some_and(|row| row.style != p.was);
        self.say(if waits || p.added && matches!(p.place, Place::Fill(_)) { format!("{said} {}", tr("Apply it to see it on the map.")) } else { said });
    }

    /// What the part of `row`'s symbol, which paints `all`, that `role` paints is called.
    fn mix_part(&self, row: &Row, role: &SymbolRole, all: &[SymbolRole]) -> String {
        let slot = fantasymapcraft_tools::symbol::slot_of_choice(self.session.packs(), &row.symbol);
        slot.map_or_else(|_| super::colours::role_name(role.role), |slot| part_name(slot.as_str(), role, all))
    }

    /// The colours open for row `i`, called `name`, which wears them as they are chosen; `top` is where the rows begin.
    fn mix_colours(&mut self, ui: &mut Ui, t: &Tokens, rows: &mut Vec<Row>, (i, name, top): (usize, &str, f32), roles: &[SymbolRole], groups: &Groups) {
        let Some((mut role, fresh, mut other)) = self.mix.picking.as_mut().map(|p| (p.role, std::mem::take(&mut p.fresh), p.other)) else { return };
        let Some(row) = rows.get_mut(i) else { return };
        let look = roles.iter().find(|r| r.role == role).and_then(shown);
        let now = row.own(role).or(look).unwrap_or(Colour([0, 0, 0, u8::MAX]));
        let mut slid = now;
        let (mut out, mut taken) = (Picked::Open, None);
        let frame = egui::Frame::new().fill(t.raised).stroke(egui::Stroke::new(1.0, t.accent)).corner_radius(t.r()).inner_margin(6.0);
        let drawn = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            // First, so that they are in sight in the lowest window.
            ui.horizontal_wrapped(|ui| {
                for (button, does, about) in
                    [(tr("Done"), Picked::Done, tr("Keeps the colour.")), (tr("Cancel"), Picked::Cancel, tr("Leaves it as it was; Escape does the same."))]
                {
                    if ui.button(button).on_hover_text(about).clicked() {
                        out = does;
                    }
                }
                ui.add(egui::Label::new(RichText::new(trf("Colour of {symbol}", &[("symbol", name)])).strong()).truncate());
            });
            // The tick, and the keyboard with it, in the first group that has the colour; else the keyboard on the first swatch.
            let has = |list: &[(String, [u8; 3])]| list.iter().any(|(_, [r, g, b])| now.0 == [*r, *g, *b, u8::MAX]);
            let ticked = groups.iter().position(|(_, list)| has(list));
            let start = ticked.or(groups.iter().position(|(_, list)| !list.is_empty()));
            for (g, (title, list)) in groups.iter().enumerate().filter(|(_, (_, list))| !list.is_empty()) {
                ui.label(RichText::new(*title).small().color(t.text_dim));
                taken = colour_strip(ui, t, title, list, (ticked == Some(g)).then_some(now), fresh && start == Some(g)).or(taken);
            }
            ui.horizontal_wrapped(|ui| {
                let plain = ui.add_enabled(!row.style.is_empty(), egui::Button::new(tr("The look's colours")));
                ui.ctx().accesskit_node_builder(plain.id, |n| n.set_label(trf("The look's colours for {symbol} again", &[("symbol", &row.name())])));
                if plain.clicked() {
                    row.style = StyleOverrides::default();
                    out = Picked::Done;
                }
                let more = ui.add(egui::Button::new(tr("Any other colour")).selected(other));
                ui.ctx().accesskit_node_builder(more.id, |n| n.set_expanded(other));
                if more.clicked() {
                    other = !other;
                    self.props.focus_picker = other;
                }
            });
            if other {
                if self.sliders(ui, &mut slid) {
                    out = Picked::Done;
                }
                ui.horizontal_wrapped(|ui| {
                    Self::made_colour(ui, t, name, slid);
                    self.save_colour_button(ui, &row.name(), slid);
                });
            }
            // The main part is what most want to paint; the others are a choice away.
            if roles.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                        n.set_role(egui::accesskit::Role::RadioGroup);
                        n.set_label(tr("Which part to paint"));
                    });
                    ui.label(RichText::new(tr("Which part to paint")).small().color(t.text_dim));
                    let main = fantasymapcraft_derive::main_role(roles);
                    let (first, others): (Vec<&SymbolRole>, Vec<_>) = roles.iter().partition(|r| Some(r.role) == main);
                    for r in first.into_iter().chain(others) {
                        if ui.radio(r.role == role, self.mix_part(row, r, roles)).clicked() {
                            role = r.role;
                        }
                    }
                });
            }
        });
        let rect = drawn.response.rect;
        let keyboard = ui.memory(|m| m.focused());
        if keyboard.and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| rect.contains_rect(r.rect)) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if fresh {
            ui.scroll_to_rect(rect.with_min_y(top), Some(egui::Align::TOP));
        }
        // A swatch clicked is a choice, also of the colour the look gives now: another look then leaves it.
        let chosen = taken.map(|[r, g, b]| Colour([r, g, b, u8::MAX])).or((slid != now).then_some(slid));
        let before = self.mix.picking.as_mut().map(|p| {
            p.other = other;
            std::mem::replace(&mut p.role, role)
        });
        if let (Some(c), Some(role)) = (chosen, before) {
            row.style = self.painted(&row.symbol, &row.style, role, c);
        }
        match out {
            Picked::Done => self.close_mix_colours(rows, true),
            Picked::Cancel => self.close_mix_colours(rows, false),
            Picked::Open => {}
        }
    }

    /// The mix being chosen: each symbol's colours, and its number once there are two to weigh.
    pub(crate) fn chosen_mix(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        if self.steps.mix.len() > 1 {
            ui.label(RichText::new(tr("How often each is picked:")).color(t.text_dim));
        }
        let mut rows = std::mem::take(&mut self.steps.mix);
        let drawn = ui.scope(|ui| self.mix_rows(ui, &t, Place::Chosen, &mut rows)).response.rect;
        self.steps.mix = rows;
        if std::mem::take(&mut self.mix.show) && !ui.clip_rect().contains_rect(drawn) {
            ui.scroll_to_rect(drawn, Some(egui::Align::Center));
        }
    }

    /// The mix of the fill `selected`, or of the one it is a symbol of, in Properties, headed as what it is of: the whole wood
    /// where all its symbols are trees, else the whole fill. Each symbol with its colours and number, how many symbols keep
    /// colours given by hand, and what applies the changes, one undo step. What the one symbol selected is called, if it is one of
    /// a fill's: its own properties are to be headed so that they are not taken for the whole's.
    pub(crate) fn fill_mix_section(&mut self, ui: &mut Ui, t: &Tokens, selected: ObjectId) -> Option<&'static str> {
        let (Some(map), view) = self.session.view() else { return None };
        let object = map.object(selected)?;
        let owner = fantasymapcraft_tools::object::fill_owner(map, object);
        let id = owner.unwrap_or(selected);
        let Some(Payload::FillArea(fill)) = map.object(id).map(|o| o.payload()) else { return None };
        let (mix, editable) = (fill.mix.clone(), !crate::canvas::points::is_object_locked(map, id));
        // Said only of one that keeps off a layer of roads, or of water.
        let off = |is: &dyn Fn(CoreKind) -> bool| fill.sources.iter().any(|s| s.role == SourceRole::Avoid && matches!(s.of, SourceRef::Core(c) if is(c)));
        let roads = off(&|c| c.takes_routes()).then_some(fill.roads);
        let water = off(&|c| matches!(c, CoreKind::WorldWater | CoreKind::CityWater)).then_some(fill.water);
        let places = (map.kind() == fantasymapcraft_doc::MapKind::World).then_some(fill.off_places);
        let trees =
            |symbol: &SymbolChoice| fantasymapcraft_tools::symbol::slot_of_choice(self.session.packs(), symbol).is_ok_and(|slot| is_tree(slot.as_str()));
        let wood = mix.iter().all(|m| trees(&m.symbol));
        let this = match object.payload() {
            Payload::Instance { choice, .. } if owner.is_some() => Some(if trees(choice) { tr("This tree") } else { tr("This symbol") }),
            _ => None,
        };
        let by_hand = match self.mix.by_hand {
            Some((of, fill, n)) if of == view && fill == id => n,
            _ => fantasymapcraft_tools::scatter::coloured_by_hand_in(map, id),
        };
        self.mix.by_hand = Some((view, id, by_hand));
        if self.mix.draft.as_ref().is_some_and(|d| d.fill != id || d.had != mix) {
            self.mix.draft = None;
            self.mix.picking = None;
        }
        let title = if wood { tr("The whole wood") } else { tr("The whole fill") };
        form::section(ui, t, ("whole fill", title), form::Folds::Open, None, |ui| {
            let stored: Vec<Row> = mix.iter().enumerate().map(Row::stored).collect();
            let mut rows = self.mix.draft.take().map_or_else(|| stored.clone(), |d| d.rows);
            form::row(ui, t, "", |ui, _| form::note_under(ui, t, tr("How often")));
            ui.add_enabled_ui(editable, |ui| self.mix_rows(ui, t, Place::Fill(id), &mut rows));
            if by_hand > 0 {
                let n = u64::try_from(by_hand).unwrap_or(u64::MAX);
                let kept = Message::plural("{n} symbol coloured by hand keeps its colours.", "{n} symbols coloured by hand keep their colours.", n);
                form::words(ui, t, &message(&kept));
            }
            // Not beside the open colours' Done. Otherwise always there, so the keyboard stays on it once pressed.
            let mut applied = false;
            if self.mix.picking.is_none() {
                let hint = tr("Fills the area again with this mix, in one step. What was moved or coloured by hand stays.");
                let apply = form::Act::new(if wood { tr("Apply to the wood") } else { tr("Apply to the fill") }).about(hint);
                let (pressed, focused) = form::whole(ui, &self.keys, &form::Act { enabled: editable && rows != stored, ..apply });
                if focused {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if editable && rows == stored {
                    form::note_under(ui, t, tr("Change a kind, its colour or how often it comes, then apply."));
                }
                applied = pressed && self.edit("scatter.update", update(id, &stored, &rows)).is_some();
            }
            if applied {
                self.say_edit(tr("Filled again with the new mix.").to_owned());
            } else if rows != stored {
                self.mix.draft = Some(Draft { fill: id, had: mix, rows });
            }
            ui.add_space(form::GAP / 2.0);
            self.fill_density(ui, t, id, view, editable);
            if roads.is_some() || water.is_some() {
                self.road_room(ui, t, id, [roads, water], editable);
            }
            if let Some(mut clear) = places {
                let tick = |ui: &mut Ui, _: _| ui.add_enabled(editable, egui::Checkbox::new(&mut clear, tr("Clear of places and names")));
                let r = form::row(ui, t, "", tick);
                if r.has_focus() {
                    self.canvas.region_focus = Some(Focus::SheetStart);
                }
                if r.changed() && self.edit("scatter.update", json!({ "fill": id.raw(), "places": clear })).is_some() {
                    let said = if clear { "{where}: symbols stay clear." } else { "{where}: symbols may overlap." };
                    self.say_edit(trf(said, &[("where", tr("Settlements, landmarks and names"))]));
                }
            }
            let hint = tr("Arranges the symbols anew around the roads, the water and the places as they are now. What was moved or coloured by hand stays.");
            let again = form::Act { enabled: editable, ..form::Act::new(tr("Arrange again")).about(hint) };
            let (pressed, focused) = form::whole(ui, &self.keys, &again);
            if focused {
                self.canvas.region_focus = Some(Focus::SheetStart);
            }
            if pressed && self.edit("scatter.rederive", json!({ "fill": id.raw() })).is_some() {
                self.say_edit(tr("Arranged again.").to_owned());
            }
        });
        this
    }

    /// How densely the fill `id` stands, in percent of a new one of the same symbols, changed as one step when the slider lets go or
    /// a number is entered; Escape puts back one being dragged. One made closer, by a command, starts past 100.
    fn fill_density(&mut self, ui: &mut Ui, t: &Tokens, id: ObjectId, view: ViewId, editable: bool) {
        let known = self.mix.density.filter(|d| (d.view, d.fill) == (view, id));
        let now = match known {
            Some(d) => d.now,
            None => {
                let share = self.session.view().0.and_then(|map| fantasymapcraft_tools::scatter::density_of(map, self.session.packs(), id));
                let Some(share) = share else { return };
                (share * 100.0).round()
            }
        };
        let mut percent = known.and_then(|d| d.dragged).unwrap_or(now);
        // Changed at once: not a part of the mix above, which Apply keeps.
        let least = crate::canvas::spray::MIN_DENSITY * 100.0;
        let shown = |v: f64| format!("{v:.0} %");
        let amount = form::Amount {
            name: tr("Density"),
            about: tr(
                "How closely the symbols stand. 100 % is as close as they are filled; mountains overlap there as a range does, crates and barrels stand as in a full store, and both stand apart towards the low end.",
            ),
            range: least..=now.max(100.0),
            step: Some(5.0),
            shown: &shown,
            told: &shown,
            unit: "%",
            mixed: false,
            enabled: editable,
        };
        // Its id is the fill's: a drag never goes on to another one's.
        let scope = ui.make_persistent_id(("fill-density", id));
        let r = ui
            .scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
                form::row(ui, t, tr("Density"), |ui, _| {
                    let room = form::Room::of(ui);
                    form::amount(ui, t, &amount, room, &mut percent).response
                })
            })
            .inner;
        if r.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        let dragging = r.dragged() || r.drag_stopped();
        let escape = dragging && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            ui.ctx().stop_dragging();
        }
        let dragged = (r.dragged() && !escape).then_some(percent);
        self.mix.density = Some(Density { view, fill: id, now, dragged });
        if !escape && (r.drag_stopped() && percent != now || r.changed() && !r.dragged()) {
            let to = self.session.view().0.and_then(|map| fantasymapcraft_tools::scatter::spread_of(map, self.session.packs(), id, percent / 100.0));
            if let Some((spacing, density)) = to
                && self.edit("scatter.update", json!({ "fill": id.raw(), "spacing": spacing, "density": density })).is_some()
            {
                // Its symbols stand anew, the one selected gone among them: the fill is what is selected from here on.
                let whole = self.canvas.select.ids() != [id];
                if whole && let Some(map) = self.session.view().0 {
                    self.canvas.select.replace(map, &[id]);
                }
                let said = super::density_said(percent);
                self.say_edit(if whole { format!("{said} {}", tr("The whole fill is selected.")) } else { said });
            }
        }
    }

    /// How much room the fill `id` leaves the roads and the water it keeps off, as each is `now` where it keeps off some: one choice
    /// of two for both, and a third where they differ, or were made before it could be said. One undo step.
    fn road_room(&mut self, ui: &mut Ui, t: &Tokens, id: ObjectId, now: [Option<Option<RoadRoom>>; 2], editable: bool) {
        let (name, noun, feet, whole) = match now {
            [Some(_), Some(_)] => ("Beside roads and water", "beside roads and water", tr("May overlap them"), tr("Stay clear of them")),
            [Some(_), None] => ("Beside roads", "beside roads", tr("May overlap the road"), tr("Stay clear of it")),
            [None, _] => ("Beside water", "beside water", tr("May overlap the water"), tr("Stay clear of it")),
        };
        let mut each = now.into_iter().flatten();
        let first = each.next().flatten();
        let one = first.filter(|_| each.all(|other| other == first));
        let mut choices = vec![(Some(RoadRoom::Feet), feet), (Some(RoadRoom::Whole), whole)];
        if one.is_none() {
            choices.push((None, tr("As it was made")));
        }
        let about = Some(
            "May overlap: trunks and the bases of mountains stay off the road or the water, but a crown or a peak may reach across it. Stay clear: no part of a symbol reaches it.",
        );
        let mut chosen = one;
        let strip = |ui: &mut Ui| form::strip(ui, t, (name, noun), about, &choices, &mut chosen, false);
        if form::row(ui, t, tr(name), |ui, _| ui.add_enabled_ui(editable, strip).inner) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if chosen == one {
            return;
        }
        let mut params = json!({ "fill": id.raw() });
        for (key, now) in ["roads", "water"].into_iter().zip(now) {
            if now.is_some() {
                params[key] = json!(chosen);
            }
        }
        if self.edit("scatter.update", params).is_some() {
            let said = if chosen == Some(RoadRoom::Feet) { "{where}: symbols may overlap." } else { "{where}: symbols stay clear." };
            let of = match now {
                [Some(_), Some(_)] => "Roads and water",
                [Some(_), None] => "Roads",
                [None, _] => "Water",
            };
            self.say_edit(trf(said, &[("where", tr(of))]));
        }
    }
}

/// A colour for `row`'s symbol once more in the mix `rows`: the first balanced colour that is not near one it has there.
fn another_colour(rows: &[Row], row: &Row, roles: &[SymbolRole]) -> Option<(Role, Colour)> {
    let role = fantasymapcraft_derive::main_role(roles)?;
    let look = roles.iter().find(|r| r.role == role).and_then(shown);
    let has: Vec<[u8; 4]> = rows.iter().filter(|r| r.shows_as(row)).filter_map(|r| r.own(role).or(look)).map(|c| c.0).collect();
    let near = |a: &[u8; 4], [r, g, b]: [u8; 3]| a.iter().zip([r, g, b]).map(|(a, b)| u32::from(a.abs_diff(b))).sum::<u32>() < 60;
    let free = BALANCED_MIX.iter().map(|(_, rgb)| *rgb).find(|rgb| !has.iter().any(|a| near(a, *rgb)));
    free.map(|[r, g, b]| (role, Colour([r, g, b, u8::MAX])))
}

/// `scatter.update`'s parameters that make `rows` of the mix `stored` of fill `fill`: what changed, and nothing else.
fn update(fill: ObjectId, stored: &[Row], rows: &[Row]) -> Value {
    let mut params = json!({ "fill": fill.raw() });
    let same = |of: fn(&Row) -> Value| stored.iter().map(of).eq(rows.iter().map(of));
    let moved = !same(|r| json!(r.from));
    if moved {
        params["symbols"] = rows.iter().map(|r| json!(r.from)).collect();
    }
    if moved || !same(|r| json!(r.weight)) {
        params["weights"] = rows.iter().map(|r| json!(r.weight)).collect();
    }
    if moved || !same(Row::colours) {
        params["colours"] = rows.iter().map(Row::colours).collect();
    }
    params
}
