//! The "Reference picture" sheet of the Paper tab (R5 RI, UX §23): a picture laid on the map to
//! trace (`paper.place_reference`), where it lies, how strong it is drawn and whether it is locked
//! in place (`paper.adjust_reference`), and taking it away (`paper.remove_reference`), each change
//! one undo step. Nothing exported or previewed holds it, which the sheet says.
//!
//! With the sheet open and no other tool in hand, the picture is moved, resized and turned on the
//! map ([`crate::canvas::reference`]). The fields follow the map as the Finish sheet's do.

use egui::{RichText, Ui};
use serde_json::{Value, json};

use super::finish::{Typed, field, number, typed};
use crate::app::{Choice, Editor, Focus, Sheet};
use crate::canvas::reference::{Commit, What, degrees};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

const ADJUST: &str = "paper.adjust_reference";

/// The sheet's fields as typed, and whether the keyboard goes to its first control, the one it was
/// on being gone.
#[derive(Clone, Debug, Default)]
pub(crate) struct ReferenceForm {
    /// The picture whose place the fields show: what was typed for another is never sent to it.
    of: Option<[u8; 32]>,
    x: Typed,
    y: Typed,
    width: Typed,
    turn: Typed,
    refocus: bool,
}

impl Editor {
    /// Whether the Reference picture tool is in hand: its sheet open and no other tool taken since.
    pub(crate) fn tracing(&self) -> bool {
        self.sheet == Some(Sheet::Reference)
            && self.painting.brush.is_none()
            && !self.steps.is_active()
            && self.placing.is_none()
            && self.labeling.is_none()
            && !self.canvas.pan
    }

    /// Takes the Reference picture tool: every other tool goes and its sheet opens.
    pub(crate) fn take_reference_tool(&mut self) {
        self.drop_brush();
        self.leave_steps();
        self.placing = None;
        if !self.leave_label_tool() {
            return;
        }
        self.canvas.pan = false;
        self.canvas.points.cancel();
        self.canvas.points.clear_handles();
        self.open_sheet(Sheet::Reference);
    }

    /// One rule for every tool: what is open beside the map stays when another tool is taken, but for a sheet that is the old
    /// tool's own. That is the Reference picture's, Generate's and Dress's, which are put away with it, and Symbols where Fill
    /// or Scatter opened it.
    pub(crate) fn leave_sheet_tool(&mut self) {
        if matches!(self.sheet, Some(Sheet::Reference | Sheet::Generate | Sheet::Dress)) || self.sheet_of_tool && self.sheet == Some(Sheet::Symbols) {
            // Generate and Dress hold nothing back: each of their settings is taken as it is changed.
            self.sheet_left = self.sheet.clone().filter(|s| *s == Sheet::Reference);
            self.close_sheet();
        }
    }

    /// Opens Symbols beside the map for what the tool in hand is to place, if it is not open.
    pub(crate) fn tool_opens_symbols(&mut self) {
        if self.sheet == Some(Sheet::Symbols) {
            return;
        }
        if self.sheet.is_none() {
            self.sheet_return = Some(Focus::Canvas);
        }
        self.sheet = Some(Sheet::Symbols);
        self.sheet_of_tool = true;
    }

    /// Asks for a picture and lays it on the map, in place of the one there.
    pub(crate) fn choose_reference(&mut self) {
        match self.host.dialogs.open_picture() {
            Choice::Chosen(path) => self.place_picture(&path),
            Choice::Cancelled | Choice::Later => {}
            Choice::Failed(why) => self.warn(trf("Nothing was opened: {why}", &[("why", &why)])),
        }
    }

    /// Lays the picture at `path` on the map, in place of the one there.
    pub fn place_picture(&mut self, path: &str) {
        if let Some(laid) = self.edit("paper.place_reference", json!({ "path": path })) {
            let name = laid["reference"]["name"].as_str().unwrap_or_default().to_owned();
            self.say_edit(trf("{name} is laid on the map to trace. It is never exported.", &[("name", &name)]));
            self.reference.refocus = true;
        }
    }

    /// Stores where the canvas's drag or keys left the picture.
    pub(crate) fn place_reference_at(&mut self, commit: Commit) {
        let place = commit.place;
        let (x, y) = place.centre.to_mu();
        let (position, width) = (json!({ "x": x.0, "y": y.0 }), json!({ "width": place.width_mu }));
        let turn = json!({ "rotation": degrees(&place) });
        let (params, said) = match commit.what {
            What::Moved => (position, tr("Reference picture moved.").to_owned()),
            What::Sized => (width, trf("Reference picture {n} map units wide.", &[("n", &number(place.width_mu))])),
            What::Turned => (turn, trf("Reference picture turned to {n}°.", &[("n", &number(degrees(&place)))])),
            What::Placed => {
                let mut all = serde_json::Map::new();
                for part in [position, width, turn] {
                    if let Value::Object(part) = part {
                        all.extend(part);
                    }
                }
                (Value::Object(all), tr("Reference picture moved.").to_owned())
            }
        };
        if self.edit(ADJUST, params).is_some() {
            self.say_edit(said);
        }
    }

    /// The context bar with the Reference picture tool in hand: what the picture takes on the map, or why it takes nothing.
    pub(super) fn reference_bar(&mut self, ui: &mut Ui, t: &Tokens) {
        ui.label(RichText::new(tr("Reference picture")).strong());
        let place = self.session.view().0.and_then(|m| m.reference()).map(|r| r.place);
        let hint = match place {
            None => tr("Choose a picture to lay on the map and draw over."),
            Some(place) if place.locked => tr("The picture is locked in place: untick Lock it in place to move it."),
            Some(place) if !place.visible => tr("The picture is hidden: tick Show it to move it."),
            Some(_) => tr("Drag the picture to move it, a corner to resize it, the round handle to turn it."),
        };
        let away = super::put_away(ui, tr("Puts the tool away; the picture stays. Escape on the map does the same."));
        if self.take_focus(Focus::ContextBar) {
            away.request_focus();
        }
        if away.has_focus() {
            self.canvas.region_focus = Some(Focus::ContextBar);
        }
        self.bar_hint(ui, hint, t.text_dim, hint, self.about_room(ui));
        if away.clicked() {
            self.choose_select();
        }
    }

    pub(super) fn reference_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("Reference picture"));
        ui.label(RichText::new(tr("Never exported")).strong());
        let now = self.session.view().0.and_then(|m| m.reference()).map(|r| (r.file.hash(), r.name.clone(), r.size_px, r.place));
        let of = now.as_ref().map(|n| n.0);
        if self.reference.of != of {
            self.reference = ReferenceForm { of, refocus: self.reference.refocus, ..Default::default() };
        }
        let Some((_, name, [w, h], place)) = now else {
            ui.label(tr("Lay a sketch or a scan on the map and draw over it. It is kept in the map's file, and no export or preview shows it."));
            let r = ui.button(tr("Choose a picture…")).on_hover_text(tr("A PNG or JPEG of at most 16 MiB."));
            self.sheet_first(ui, &r);
            if std::mem::take(&mut self.reference.refocus) {
                r.request_focus();
            }
            if r.clicked() {
                self.choose_reference();
            }
            return;
        };
        ui.label(trf("{name} · {w} × {h} pixels", &[("name", &name), ("w", &w.to_string()), ("h", &h.to_string())]));
        if let Some(why) = self.canvas.reference.failed() {
            let why = trf("The picture can't be shown: {why}", &[("why", why)]);
            ui.label(RichText::new(why).color(t.danger));
        }

        ui.add_space(8.0);
        self.reference_opacity(ui, place.opacity);
        let mut shown = place.visible;
        if ui.checkbox(&mut shown, tr("Show it")).changed() && self.edit(ADJUST, json!({ "visible": shown })).is_some() {
            self.say_edit(tr(if shown { "Reference picture shown." } else { "Reference picture hidden." }));
        }
        let mut locked = place.locked;
        let lock = ui.checkbox(&mut locked, tr("Lock it in place"));
        // Of a locked picture's controls the one that is there whatever was pressed.
        if place.locked && std::mem::take(&mut self.reference.refocus) {
            lock.request_focus();
        }
        if lock.changed() && self.edit(ADJUST, json!({ "locked": locked })).is_some() {
            self.say_edit(tr(if locked { "Reference picture locked in place." } else { "Reference picture unlocked." }));
        }

        ui.add_space(8.0);
        ui.label(RichText::new(tr("Placement")).strong());
        let (x, y) = place.centre.to_mu();
        let mut form = std::mem::take(&mut self.reference);
        form.x.follow(number(x.0));
        form.y.follow(number(y.0));
        form.width.follow(number(place.width_mu));
        form.turn.follow(number(degrees(&place)));
        let mut params = serde_json::Map::new();
        ui.add_enabled_ui(!place.locked, |ui| {
            let mut set = field(ui, tr("Middle, across (map units)"), &mut form.x, "").1;
            set |= field(ui, tr("Middle, down (map units)"), &mut form.y, "").1;
            set |= field(ui, tr("Width (map units)"), &mut form.width, "").1;
            set |= field(ui, tr("Turned (degrees)"), &mut form.turn, "").1;
            set |= ui.button(tr("Set")).clicked();
            if !set {
                return;
            }
            // Only what was typed is sent; a position goes whole.
            if form.x.edited().or(form.y.edited()).is_some() {
                let typed_or = |f: &Typed, now: f64| f.edited().map_or_else(|| json!(now), typed);
                params.insert("x".to_owned(), typed_or(&form.x, x.0));
                params.insert("y".to_owned(), typed_or(&form.y, y.0));
            }
            params.extend(form.width.edited().map(|n| ("width".to_owned(), typed(n))));
            params.extend(form.turn.edited().map(|n| ("rotation".to_owned(), typed(n))));
            if params.is_empty() {
                self.say(tr("Nothing changed: the map has it so already."));
            }
        });
        self.reference = form;
        if !params.is_empty() && self.edit(ADJUST, Value::Object(params)).is_some() {
            self.say_edit(tr("Reference picture moved."));
        }
        let hint = if place.locked {
            tr("It is locked in place: unlock it to move, replace or remove it.")
        } else {
            tr("On the map: drag it to move it, a corner to resize it, the round handle to turn it. The arrow keys move it too.")
        };
        ui.label(RichText::new(hint).color(t.text_dim).small());

        ui.add_space(8.0);
        let private = of.is_some_and(|file| self.canvas.reference.is_private(&file));
        let refocus = !place.locked && std::mem::take(&mut self.reference.refocus);
        // Private data can be taken out of a picture that is locked in place.
        let buttons = [(tr("Replace picture…"), !place.locked, true), (tr("Remove private data"), true, private), (tr("Remove picture"), !place.locked, true)];
        match button_row(ui, &buttons, refocus) {
            Some(0) => self.choose_reference(),
            Some(1) if self.edit(ADJUST, json!({ "remove_private_data": true })).is_some() => {
                self.say_edit(tr("Private data removed from the picture. Undo and the recovery copy still hold it until the map is saved and closed."));
                self.reference.refocus = true;
            }
            Some(2) if self.edit("paper.remove_reference", json!({})).is_some() => {
                self.say_edit(trf("{name} removed.", &[("name", &name)]));
                self.reference.refocus = true;
            }
            _ => {}
        }
        if private {
            let what = tr(
                "The picture's file may tell more than you see: where and when it was taken, with which camera or screen, by whom, and a small copy of it. Whoever gets the map gets that too. The picture looks the same without it.",
            );
            ui.label(RichText::new(what).color(t.text_dim).small());
        }
    }

    /// The picture's opacity: a slider and a typed percent, drawn as they are held and sent as one
    /// step when the pointer or the arrow key lets go.
    fn reference_opacity(&mut self, ui: &mut Ui, now: u8) {
        let t = Tokens::get(ui.ctx());
        let shown = self.canvas.reference.opacity.unwrap_or(now);
        let mut value = shown;
        let (slider, typed) = ui
            .horizontal(|ui| {
                ui.label(tr("Opacity"));
                // A rail and a fill from theme tokens, 3:1 against the sheet (rule 21).
                ui.visuals_mut().widgets.inactive.bg_fill = t.field_border;
                ui.visuals_mut().selection.bg_fill = t.marker;
                let slider = ui.add(egui::Slider::new(&mut value, 0..=100).show_value(false).trailing_fill(true));
                let typed = ui.add(egui::DragValue::new(&mut value).range(0..=100).suffix(" %").update_while_editing(false));
                (slider, typed)
            })
            .inner;
        ui.ctx().accesskit_node_builder(slider.id, |b| {
            b.set_label(tr("Opacity of the reference picture"));
            b.set_value(format!("{value} %"));
        });
        ui.ctx().accesskit_node_builder(typed.id, |b| b.set_label(tr("Opacity of the reference picture in percent")));
        self.sheet_first(ui, &slider);
        if slider.has_focus() || typed.has_focus() {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if value != shown {
            self.canvas.reference.opacity = Some(value);
            ui.ctx().request_repaint();
        }
        let keys = slider.has_focus() && ui.input(|i| i.key_down(egui::Key::ArrowLeft) || i.key_down(egui::Key::ArrowRight));
        if keys || [&slider, &typed].iter().any(|r| r.is_pointer_button_down_on() || r.dragged()) {
            return;
        }
        if let Some(value) = self.canvas.reference.opacity.take().filter(|v| *v != now)
            && self.edit(ADJUST, json!({ "opacity": value })).is_some()
        {
            self.say_edit(trf("Reference picture at {n} % opacity.", &[("n", &value.to_string())]));
        }
    }
}

/// The buttons that are shown of `buttons` (words, whether it can be pressed, whether it is there), on as many rows as their words
/// need; the first takes the keyboard when asked. Which was pressed.
fn button_row(ui: &mut Ui, buttons: &[(&str, bool, bool)], focus_first: bool) -> Option<usize> {
    let mut pressed = None;
    ui.horizontal_wrapped(|ui| {
        for (i, (words, enabled, _)) in buttons.iter().enumerate().filter(|(_, b)| b.2) {
            let r = ui.add_enabled(*enabled, egui::Button::new(*words));
            if focus_first && i == 0 {
                r.request_focus();
            }
            if r.clicked() {
                pressed = Some(i);
            }
        }
    });
    pressed
}

#[cfg(test)]
mod word_tests {
    use egui_kittest::kittest::Queryable;

    const NAMES: [&str; 3] = ["Referenzbild ersetzen…", "Private Angaben entfernen", "Referenzbild entfernen"];

    #[test]
    fn words_reference_actions_wrap_long_translations_inside_the_panel() {
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(280.0, 200.0)).build_ui(|ui| {
            super::button_row(ui, &NAMES.map(|name| (name, true, true)), false);
        });
        h.run_steps(2);
        for name in NAMES {
            let rect = h.get_by_role_and_label(egui::accesskit::Role::Button, name).rect();
            assert!(rect.left() >= 0.0 && rect.right() <= 280.0, "{name}: {rect:?}");
        }
    }
}
