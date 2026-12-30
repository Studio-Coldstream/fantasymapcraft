//! A command's argument sheet, generated from its schema.

use egui::{RichText, Ui};

use crate::app::{Editor, english};
use crate::i18n::{tr, trf};
use crate::schema_form;
use crate::theme::Tokens;

impl Editor {
    pub(super) fn command_sheet(&mut self, ui: &mut Ui, id: &'static str) {
        let t = Tokens::get(ui.ctx());
        let Some(spec) = self.registry.get(id).copied() else { return };
        self.sheet_header(ui, tr(spec.title));
        ui.label(RichText::new(tr(spec.beginner)).color(t.text_dim));
        if let Some(note) = spec.status.note() {
            ui.label(RichText::new(trf("Not finished: {what}", &[("what", &english(&note))])).color(t.pending));
        }
        ui.add_space(6.0);
        let schema = spec.params.schema().to_value();
        let fields = schema_form::fields(&schema);
        let values = self.forms.entry(id).or_default();
        let first = schema_form::show(ui, id, &fields, values);
        let r = ui.button(tr("Run"));
        self.sheet_first(ui, first.as_ref().unwrap_or(&r));
        if r.clicked() {
            match schema_form::build(&fields, self.forms.get(id).unwrap_or(&Default::default())) {
                Ok(params) => self.run(id, params),
                Err(e) => self.warn(e),
            }
        }
    }
}
