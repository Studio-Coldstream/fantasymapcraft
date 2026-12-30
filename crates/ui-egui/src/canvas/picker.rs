//! The brush picker (D19, R5 V4d; mockup 06): a right-click on the canvas opens it at the
//! pointer, and the context-menu key or Shift F10 at the keyboard cursor (C11). It shows the
//! active layer's brushes in the rows of the tray's entries, each entry's icon and name with its kinds and their pictures beside it,
//! the eraser apart, the one in hand selected, and the brush size as a number of map units to type. The arrows move among its controls and stay in
//! it. Choosing a brush takes it and gives the canvas the keyboard; Escape closes the picker and
//! gives the keyboard back to what had it (rule 21); a press on the canvas closes it and gives the
//! canvas the keyboard; a press elsewhere, or the keyboard leaving it (Tab, F6), closes it too.
//! Every close is said, unless what closed it said something itself.
//!
//! Not here yet (V5): saving the brush in hand as a new one, recent brushes from other layers and
//! the way to the Library.

use egui::{Id, Pos2, RichText};

use super::brush::Brush;
use crate::app::{Editor, Focus};
use crate::i18n::{tr, trf};
use crate::icons;
use crate::panels::kind_pictures::{About, SIZE};
use crate::theme::Tokens;

/// The open picker.
pub struct Picker {
    /// Its top-left corner on screen, in points (kept on screen).
    at: Pos2,
    /// Whether the keyboard has been given to it yet, and what had the keyboard before it opened
    /// (read once: `None` until then): given back when Escape closes it.
    entered: bool,
    pub(super) return_to: Option<Option<Id>>,
    /// The size as typed, while the field has the keyboard.
    size: Option<String>,
    /// Its controls last frame, to tell when the keyboard left it.
    controls: Vec<Id>,
    /// The announcement as it stood after its last frame: when another changed it since, that
    /// one says what closed the picker.
    said: Option<String>,
}

/// How the picker closes, and where the keyboard goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Close {
    /// Escape or Close: back to what had it when the picker opened (the canvas when nothing did).
    Back,
    /// A press on the canvas: to the canvas.
    Canvas,
    /// A press elsewhere, Tab or F6: where it went.
    Elsewhere,
}

/// The room round what is in it, and how wide that is at the least.
const MARGIN: f32 = 12.0;
const LEAST: f32 = 260.0;
/// How high a brush is, at the least, and how large its sign.
const HIGH: f32 = 34.0;
const ICON: f32 = 24.0;

/// The brushes `all` in rows: each tray entry with its kinds after it, as many of them as `all` has.
fn rows_of(all: &[Brush]) -> Vec<Vec<Brush>> {
    let entries = all.iter().filter(|b| b.entry() == **b);
    entries.map(|entry| all.iter().copied().filter(|b| b == entry).chain(all.iter().copied().filter(|b| b != entry && b.entry() == *entry)).collect()).collect()
}

/// What `brush` is called beside its entry's name: "Low".
fn short_name(brush: Brush) -> &'static str {
    brush.kinds().iter().find(|(kind, _)| *kind == brush).map_or("", |(_, name)| tr(name))
}

/// How the rows lie: the entries' names in one column and their kinds in others, all kinds as wide as the widest.
#[derive(Clone, Copy)]
struct Layout {
    name: f32,
    kind: f32,
    wide: f32,
    /// Whether the kinds have their pictures, and whether they stand under their entry's name: where the room asks for it.
    pictures: bool,
    under: bool,
}

impl Layout {
    fn of(ui: &egui::Ui, rows: &[Vec<Brush>], room: f32) -> Layout {
        let (gap, padding) = (ui.spacing().item_spacing.x, 2.0 * ui.spacing().button_padding.x + 4.0);
        let widest = |words: &mut dyn Iterator<Item = &'static str>| words.map(|w| crate::panels::text_width(ui, w)).fold(0.0, f32::max).ceil();
        let name = widest(&mut rows.iter().filter_map(|r| r.first()).map(|b| tr(b.name()))) + ICON + 2.0 * ui.spacing().icon_spacing + padding;
        let words = widest(&mut rows.iter().flat_map(|r| r.iter().skip(1)).map(|b| short_name(*b))) + ui.spacing().icon_spacing + padding;
        let many = rows.iter().map(|r| r.len() - 1).max().unwrap_or(0) as f32;
        let of = |pictures: bool, under: bool| {
            let kind = words + if pictures { SIZE.x + ui.spacing().icon_spacing } else { 0.0 };
            let kinds = many * (kind + gap);
            Layout { name, kind, wide: if under { name.max(kinds) } else { name + kinds }, pictures, under }
        };
        [of(true, false), of(false, false)].into_iter().find(|l| l.wide <= room).unwrap_or(of(false, many > 0.0))
    }
}

impl Editor {
    /// The brushes, a row for each entry of the tray with its kinds beside it, the eraser, which makes nothing, apart below them. `each` is told
    /// each one's button and the row it is in, but of one that cannot be taken, which takes no keyboard either.
    fn brush_rows(&mut self, ui: &mut egui::Ui, t: &Tokens, (rows, layout): (&[Vec<Brush>], Layout), mut each: impl FnMut(egui::Response, Brush, usize)) {
        let high = ui.spacing().interact_size.y.max(HIGH);
        let mut at = 0;
        for row in rows {
            let Some((&entry, kinds)) = row.split_first() else { continue };
            if entry.is_eraser() && rows.len() > 1 {
                ui.separator();
            }
            let line = |ui: &mut egui::Ui, brushes: &[Brush], at: usize, each: &mut dyn FnMut(egui::Response, Brush, usize), this: &mut Editor| {
                ui.horizontal(|ui| {
                    for &brush in brushes {
                        let size = egui::vec2(if brush == entry { layout.name } else { layout.kind }, high);
                        if let Some(r) = this.brush_button(ui, t, brush, size, layout.pictures) {
                            each(r, brush, at);
                        }
                    }
                });
            };
            if layout.under && !kinds.is_empty() {
                line(ui, &[entry], at, &mut each, self);
                at += 1;
                line(ui, kinds, at, &mut each, self);
            } else {
                line(ui, row, at, &mut each, self);
            }
            at += 1;
        }
    }

    /// One brush of the picker, `size` large: an entry with its sign, a kind by its short name, with its picture where there is room.
    /// Its button, unless it cannot be taken.
    fn brush_button(&mut self, ui: &mut egui::Ui, t: &Tokens, brush: Brush, size: egui::Vec2, pictures: bool) -> Option<egui::Response> {
        let on = self.painting.brush == Some(brush);
        let ink = if on { t.on_accent } else { t.text };
        // A kind no loaded pack has cannot be taken, and says why.
        let missing = if on { None } else { self.spray_unavailable(brush) };
        let open = missing.is_none();
        let about = missing.unwrap_or_else(|| tr(brush.summary()).to_owned());
        let name = tr(brush.name());
        let placed = |ui: &mut egui::Ui, button: egui::Button<'_>| ui.add_enabled_ui(open, |ui| ui.add_sized(size, button)).inner;
        let r = if brush.entry() == brush {
            let image = icons::image(ui.ctx(), brush.icon(), ICON).tint(ink);
            let button = egui::Button::image_and_text(image, RichText::new(name).color(ink)).right_text("").selected(on);
            placed(ui, button).on_hover_text(&about).on_disabled_hover_text(&about)
        } else {
            let told = About { picture: pictures.then(|| self.picture_of_brush(ui, brush)), missing: !open, told: Some(about.clone()), beside: pictures };
            let button = told.button(RichText::new(short_name(brush)).color(ink)).right_text("").selected(on);
            told.tell(placed(ui, button), name)
        };
        // Named by its label, then what it does; selected when in hand.
        let named = format!("{name}, {about}");
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, open, on, &named));
        open.then_some(r)
    }

    /// Opens the brush picker at `at`, or by keyboard (`None`) at the keyboard cursor; announced.
    pub(crate) fn open_picker(&mut self, at: Option<Pos2>) {
        if self.session.map().is_none() {
            return;
        }
        self.search = None;
        self.canvas.select.set_preview(None);
        let at = at.unwrap_or_else(|| self.canvas.screen_of(self.canvas.cursor));
        let said = trf("Brush picker: {title}. Choose a brush or type its size; Escape closes.", &[("title", &self.picker_title())]);
        // Opened again where it is open: what had the keyboard before the first stays.
        let return_to = self.canvas.picker.take().and_then(|p| p.return_to);
        self.canvas.picker = Some(Picker { at, entered: false, return_to, size: None, controls: Vec::new(), said: Some(said.clone()) });
        self.say(said);
    }

    /// "Land brushes": what the picker holds.
    fn picker_title(&self) -> String {
        let layer = self.active_core().map_or("", |c| tr(c.english_name()));
        trf("{layer} brushes", &[("layer", layer)])
    }

    /// The size typed in the picker, in map units: the brush is drawn at it from the next stroke
    /// (within the brush's map-unit limits), and it is said.
    fn type_size(&mut self, text: &str) {
        if self.refuse_fixed_size() {
            return;
        }
        let (one, unit) = self.measured_in();
        let typed = crate::panels::form::number(text, unit).filter(|v| *v > 0.0);
        match typed.filter(|_| self.brush_width().is_some()) {
            Some(typed) => self.set_brush_width(typed * one, true),
            None => self.warn(self.type_a_size()),
        }
    }

    /// Closes the picker, every way but by choosing a brush: the keyboard goes where `how` says,
    /// and the close is said unless something else was said since the picker's last frame (a
    /// tab entered, a tool taken), which then says what closed it.
    fn close_picker(&mut self, ctx: &egui::Context, how: Close) {
        let Some(picker) = self.canvas.picker.take() else { return };
        match (how, picker.return_to.flatten()) {
            (Close::Back, Some(id)) => ctx.memory_mut(|m| m.request_focus(id)),
            (Close::Back, None) | (Close::Canvas, _) => self.focus = Some(Focus::Canvas),
            (Close::Elsewhere, _) => {}
        }
        if self.said.as_ref().map(|(s, _)| s) == picker.said.as_ref() {
            self.say(tr("Brush picker closed."));
        }
    }

    /// The picker, over the canvas, while it is open; the context-menu key opens it.
    pub(crate) fn picker_ui(&mut self, ctx: &egui::Context) {
        if self.canvas.picker.is_none() {
            // The context-menu key (Shift F10 is a shortcut of the keymap, `brush.picker`).
            if self.session.map().is_some() && self.prompt.is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Menu)) {
                self.ask_menu(None);
            }
            return;
        }
        if self.session.map().is_none() || self.prompt.is_some() {
            self.canvas.picker = None;
            return;
        }
        if std::mem::take(&mut self.canvas.dismissed) {
            self.close_picker(ctx, Close::Canvas);
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_picker(ctx, Close::Back);
            return;
        }
        let Some(mut picker) = self.canvas.picker.take() else { return };
        let enter = !picker.entered;
        if enter {
            picker.return_to = Some(picker.return_to.unwrap_or_else(|| ctx.memory(|m| m.focused())));
            picker.entered = true;
        }
        let t = Tokens::get(ctx);
        let title = self.picker_title();
        let brushes = self.layer_brushes();
        let mut chosen = None;
        let mut closed = false;
        let mut typed = None;
        let mut controls = Vec::new();
        let (mut brush_ids, mut size_id) = (Vec::new(), None);
        let first = self.painting.brush.filter(|b| brushes.contains(b)).or_else(|| brushes.iter().copied().find(|b| self.spray_unavailable(*b).is_none()));
        let rows = rows_of(&brushes);
        // On the canvas, as every menu there: the bar over it and the status line under it stay in sight.
        let within = self.canvas.on_screen().rect;
        let area = egui::Area::new(Id::unique("brush-picker")).order(egui::Order::Foreground).fixed_pos(picker.at).constrain_to(within).show(ctx, |ui| {
            egui::Frame::new().fill(t.raised).stroke(egui::Stroke::new(1.0, t.card_border)).corner_radius(t.radius).inner_margin(MARGIN).show(ui, |ui| {
                // A dialog named by its heading (rule 21).
                let description = tr("Brush picker: Escape closes.");
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(egui::accesskit::Role::Dialog);
                    n.set_label(title.clone());
                    n.set_description(description);
                });
                let layout = Layout::of(ui, &rows, within.width() - 2.0 * MARGIN);
                ui.set_width(layout.wide.max(LEAST));
                ui.label(RichText::new(&title).strong());
                if brushes.is_empty() {
                    ui.label(RichText::new(tr("This layer has no brushes yet.")).color(t.text_dim));
                    let r = ui.button(tr("Close"));
                    controls.push(r.id);
                    if enter {
                        r.request_focus();
                    }
                    closed = r.clicked();
                    return;
                }
                self.brush_rows(ui, &t, (&rows, layout), |r, brush, row| {
                    controls.push(r.id);
                    brush_ids.push((r.id, row));
                    if enter && Some(brush) == first {
                        r.request_focus();
                    }
                    if r.clicked() {
                        chosen = Some(brush);
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let l = ui.label(tr("Size"));
                    let shown = self.brush_width().map(|w| self.measured(w)).unwrap_or_default();
                    let unit = self.measured_in().1;
                    let text = picker.size.get_or_insert_with(|| shown.clone());
                    // Its own frame, with a ring in the marker colour while it has the keyboard:
                    // the theme's focused field shows no ring on the picker's background (rule 21).
                    let id = ui.scope_id().with("brush-size");
                    let ring = if ui.memory(|m| m.has_focus(id)) { egui::Stroke::new(2.0, t.marker) } else { egui::Stroke::new(1.0, t.field_border) };
                    let frame = egui::Frame::new().fill(t.field).stroke(ring).corner_radius(t.radius).inner_margin(egui::Margin::symmetric(4, 2));
                    let r = ui.add(crate::theme::text_field(text).id(id).frame(frame).desired_width(72.0)).labelled_by(l.id);
                    ui.ctx()
                        .accesskit_node_builder(r.id, |n| n.set_description(trf("in {unit}; [ and ] on the canvas change it by a step", &[("unit", unit)])));
                    controls.push(r.id);
                    size_id = Some(r.id);
                    ui.label(unit);
                    ui.label(RichText::new(tr("keys [ and ]")).color(t.text_dim));
                    if r.lost_focus() {
                        // A size typed (one only passed through is left as it was).
                        typed = picker.size.take().filter(|t| *t != shown);
                        // Enter keeps the keyboard in the field; Tab takes it on.
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            r.request_focus();
                        }
                    } else if !r.has_focus() {
                        picker.size = None;
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new(tr("Escape closes")).color(t.text_dim));
            });
        });
        if let Some(text) = typed {
            self.type_size(&text);
        }
        if let Some(brush) = chosen {
            // Takes it, gives the canvas the keyboard and says how to paint.
            self.choose_brush(brush);
            return;
        }
        // A press outside it (but a right press, which opens it again where it is released), or
        // the keyboard gone elsewhere (Tab, F6), closes it.
        let outside = ctx.input(|i| i.pointer.any_pressed() && !i.pointer.button_pressed(egui::PointerButton::Secondary)) && !area.response.contains_pointer();
        let focus = ctx.memory(|m| m.focused());
        let left = !enter && focus.is_some_and(|f| !picker.controls.contains(&f) && !controls.contains(&f));
        if closed || outside || left {
            self.canvas.picker = Some(picker);
            self.close_picker(ctx, if closed { Close::Back } else { Close::Elsewhere });
            return;
        }
        // The arrows stay inside: Left and Right go round the brushes as they are read, Up and Down from row to row, with the size
        // under the last.
        if let Some(f) = focus.filter(|f| controls.contains(f)) {
            ctx.memory_mut(|m| m.set_focus_lock_filter(f, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false }));
            let n = brush_ids.len();
            let [left, right, up, down] =
                [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown].map(|k| ctx.input(|i| i.key_pressed(k)));
            // A control given the keyboard this frame has no lock filter yet, so egui's own arrow
            // move would run beside the picker's (a held arrow): it is cancelled.
            if left || right || up || down {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
            let to = match brush_ids.iter().position(|(id, _)| *id == f) {
                Some(k) if left => brush_ids.get((k + n - 1) % n).map(|b| b.0),
                Some(k) if right => brush_ids.get((k + 1) % n).map(|b| b.0),
                Some(k) if up || down => {
                    let row = brush_ids.get(k).map_or(0, |b| b.1);
                    let along = brush_ids.iter().take(k).filter(|b| b.1 == row).count();
                    // The one above or below, else the last of a shorter row.
                    let of = |row: usize| brush_ids.iter().filter(move |b| b.1 == row).take(along + 1).last().map(|b| b.0);
                    if down { of(row + 1).or(size_id) } else { row.checked_sub(1).and_then(of) }
                }
                None if up && Some(f) == size_id => brush_ids.last().and_then(|last| brush_ids.iter().find(|b| b.1 == last.1)).map(|b| b.0),
                _ => None,
            };
            if let Some(to) = to {
                ctx.memory_mut(|m| m.request_focus(to));
            }
        }
        picker.controls = controls;
        picker.said = self.said.as_ref().map(|(s, _)| s.clone());
        self.canvas.picker = Some(picker);
    }
}
