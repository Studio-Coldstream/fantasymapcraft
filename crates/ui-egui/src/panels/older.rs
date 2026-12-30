//! The questions about a map file made with an older version ([`crate::app::OlderFile`]) or a newer one ([`crate::app::NewerFile`]).

use egui::{RichText, Ui};

use super::prompts::{question_naming, ways_on};
use crate::app::{Editor, NewerFile, OlderChoice, OlderFile, stem};

impl Editor {
    /// Draws the question about a newer program's file and takes its answer: Escape cancels.
    pub(super) fn newer_question(&mut self, ui: &mut Ui, file: &NewerFile) {
        let unsaved = self.has_unsaved_edits();
        let (title, text) = file.asks(unsaved);
        question_naming(ui, &title, &text, &[stem(&file.path)]);
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape)).then_some(false);
        let ways = file.ways(unsaved).map(|(way, label, does)| (way, RichText::new(label), does));
        if let Some(elsewhere) = ways_on(ui, ways.into(), &[]).or(escape) {
            self.answer_newer(elsewhere);
            if self.closed {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Draws the question and takes its answer: Escape cancels, and the first way on has the keyboard.
    pub(super) fn older_question(&mut self, ui: &mut Ui, file: &OlderFile, danger: egui::Color32) {
        let unsaved = self.has_unsaved_edits();
        let (title, text) = file.asks(unsaved);
        question_naming(ui, &title, &text, &[stem(&file.path)]);
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape)).then_some(OlderChoice::Cancel);
        let new = file.new.as_ref().map_or("", |(name, _)| name.as_str());
        let ways = file.ways(unsaved).into_iter().map(|(way, label, does)| {
            let label = RichText::new(label);
            (way, if way == OlderChoice::Replace { label.color(danger) } else { label }, does)
        });
        if let Some(choice) = ways_on(ui, ways.collect(), &[new, stem(&file.path)]).or(escape) {
            self.answer_older(choice);
            if self.closed {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
