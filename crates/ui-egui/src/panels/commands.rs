//! The All commands sheet: every registered command.

use egui::{RichText, Ui};
use fantasymapcraft_engine::ToolSpec;

use crate::app::{Editor, ExportFormat, Sheet};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

impl Editor {
    /// Starts a registered command exactly as the All commands sheet starts it (shared with Ctrl K
    /// command search).
    pub(super) fn start_command(&mut self, id: &'static str) {
        let spec = self.registry.all().copied().find(|s| s.id == id);
        if let Some((spec, kind)) = spec.and_then(|s| Some((s, self.not_for(&s)?))) {
            return self.warn(trf("{command} does not work on {kind} maps.", &[("command", tr(spec.title)), ("kind", tr(kind))]));
        }
        match id {
            "symbol.place" | "route.draw" | "river.draw" | "realm.draw" | "scatter.fill" | "surface.draw" | "world.generate" | "world.dress"
            | "land.outline" => self.open_sheet(Sheet::Command(id)),
            "map.new" => self.open_screen(),
            "map.save" => {
                self.close_sheet();
                self.save(false);
            }
            // Its question comes in the sheet's place.
            "map.crop" => {
                self.close_sheet();
                self.ask_crop();
            }
            "export.glb" | "export.png" | "export.svg" | "export.pdf" | "export.vtt" | "export.vtt_preview" => {
                self.export.format = match id {
                    "export.glb" => ExportFormat::Glb,
                    "export.png" => ExportFormat::Png,
                    "export.pdf" => ExportFormat::Pdf,
                    "export.vtt" | "export.vtt_preview" => ExportFormat::Vtt,
                    _ => ExportFormat::Svg,
                };
                if id == "export.vtt_preview" {
                    self.export.vtt.show = true;
                }
                self.open_sheet(Sheet::Export);
            }
            other => self.activate_tool(other),
        }
    }

    /// The open map's kind, when `spec` does not work on it. A new map can be made over any.
    pub(super) fn not_for(&self, spec: &ToolSpec) -> Option<&'static str> {
        self.kind().filter(|k| spec.id != "map.new" && !spec.modes.contains(*k)).map(fantasymapcraft_doc::MapKind::english)
    }

    /// What the lists of commands call `spec`: its title, and why it cannot be used now.
    pub(super) fn command_title(&self, spec: &ToolSpec) -> String {
        let title = tr(spec.title);
        if !spec.status.is_ready() {
            format!("{title} ({})", tr("not finished"))
        } else if let Some(kind) = self.not_for(spec) {
            trf("{command} (not for {kind} maps)", &[("command", title), ("kind", tr(kind))])
        } else {
            title.to_owned()
        }
    }

    pub(super) fn commands_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        self.sheet_header(ui, tr("All commands"));
        let close = self
            .keys
            .button(ui, self.session.map().is_some(), RichText::new(tr("Close map")), "file.close")
            .on_hover_text(tr("Close the open map and return to the start screen."));
        self.sheet_first(ui, &close);
        ui.label(RichText::new("file.close").color(t.text_dim).small());
        if close.clicked() {
            self.command("file.close");
        }
        ui.separator();
        let specs: Vec<_> = self.registry.all().copied().collect();
        for spec in specs {
            let usable = (self.session.map().is_some() || spec.id == "map.new") && self.not_for(&spec).is_none();
            let r = ui.add_enabled(usable, egui::Button::new(self.command_title(&spec))).on_hover_text(tr(spec.beginner));
            ui.label(RichText::new(spec.id).color(t.text_dim).small());
            if r.clicked() {
                self.start_command(spec.id);
            }
        }
    }
}
