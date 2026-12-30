//! The "Arrangements" sheet (Edit, Properties; N-B-08): keeps the selection under a name, and lists what was kept, to place
//! on this map or remove ([`crate::app::arrangements`]).

use egui::{RichText, Ui};

use crate::app::Editor;
use crate::app::arrangements::Kept;
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

impl Editor {
    pub(super) fn arrangements_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("Arrangements"));
        if let Some(why) = &self.arrangements.refused {
            ui.label(RichText::new(why).color(t.danger));
        }
        let refocus = std::mem::take(&mut self.arrangements.refocus);
        let label = ui.label(tr("Name"));
        let mut name = std::mem::take(&mut self.arrangements.name);
        let field = crate::theme::add_field(ui, crate::theme::text_field(&mut name).hint_text(tr("e.g. Farm with a mill")).desired_width(f32::INFINITY))
            .labelled_by(label.id);
        self.arrangements.name = name;
        self.sheet_first(ui, &field);
        if refocus {
            field.request_focus();
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let any = !self.canvas.select.is_empty();
        if ui.add_enabled(any, egui::Button::new(tr("Keep what is selected"))).clicked() || enter && any {
            self.keep_arrangement();
            // Kept, for the next name; refused, for another.
            self.arrangements.refocus = true;
        }
        let how = if any {
            tr("Kept for all your maps of this kind, after this one is closed too.")
        } else {
            tr("Select things on the map to keep them as an arrangement.")
        };
        ui.label(RichText::new(how).color(t.text_dim).small());
        ui.separator();

        let (here, others) = self.arrangements_here();
        if here.is_empty() {
            ui.label(RichText::new(tr("Nothing kept for this kind of map yet.")).color(t.text_dim));
        }
        let mut place: Option<Kept> = None;
        for kept in here {
            ui.push_id(kept.file.as_str(), |ui| {
                ui.label(RichText::new(&kept.name).strong());
                let n = crate::i18n::integer(kept.things as u64);
                ui.label(RichText::new(if kept.things == 1 { tr("1 thing").to_owned() } else { trf("{n} things", &[("n", &n)]) }).color(t.text_dim).small());
                let named = |r: &egui::Response, text: String| r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text.clone()));
                ui.horizontal_wrapped(|ui| {
                    if self.arrangements.removing.as_ref().is_some_and(|(file, there)| *file == kept.file && *there == kept.there) {
                        ui.label(tr("Remove it for good?"));
                        let yes = ui.button(tr("Remove"));
                        named(&yes, trf("Remove {name} for good", &[("name", &kept.name)]));
                        if yes.clicked() {
                            self.remove_kept(&kept);
                        }
                        let no = ui.button(tr("Cancel"));
                        if refocus {
                            no.request_focus();
                        }
                        if no.clicked() {
                            self.arrangements.removing = None;
                            self.arrangements.refocus = true;
                        }
                    } else {
                        let r = ui.button(tr("Place"));
                        named(&r, trf("Place {name}", &[("name", &kept.name)]));
                        if r.clicked() {
                            place = Some(kept.clone());
                        }
                        let r = ui.button(tr("Remove…"));
                        named(&r, trf("Remove… {name}", &[("name", &kept.name)]));
                        if r.clicked() {
                            self.arrangements.removing = Some((kept.file.clone(), kept.there));
                            self.arrangements.refocus = true;
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }
        if let Some(kept) = place {
            self.place_kept(&kept);
        }
        for aside in &self.arrangements.aside {
            ui.add(egui::Label::new(RichText::new(aside).color(t.text)).wrap());
        }
        let mut notes = Vec::new();
        if others > 0 {
            notes.push(crate::i18n::message(&fantasymapcraft_base::Message::plural(
                "One more is for another kind of map.",
                "{n} more are for other kinds of map.",
                others as u64,
            )));
        }
        if self.arrangements.unread > 0 {
            let unread = self.arrangements.unread as u64;
            notes.push(crate::i18n::message(&fantasymapcraft_base::Message::plural(
                "One file could not be read and was left alone.",
                "{n} files could not be read and were left alone.",
                unread,
            )));
        }
        for note in notes {
            ui.label(RichText::new(note).color(t.text_dim).small());
        }
    }
}
