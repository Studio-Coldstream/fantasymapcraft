//! The Export sheet: format, size, area and the running export.
//! Explicit scopes keep keyboard focus when conditional width, DPI or crop fields appear.
//! An egui child id salt alone still includes its position in the parent's widget sequence.

use egui::{RichText, Ui};
use fantasymapcraft_engine::tools::export::{MAX_DPI, MAX_PX_PER_CELL, MIN_PX_PER_CELL, Preset};

use crate::app::{Editor, ExportFormat, Sheet};
use crate::i18n::{message, tr, trf};
use crate::theme::Tokens;

impl Editor {
    pub(super) fn export_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let battle = self.on_battle_map();
        self.sheet_header(ui, tr("Export"));
        let running = self.job.is_some();
        let r = ui.add_enabled(!running, egui::Button::new(tr("Export to a file…")));
        self.sheet_first(ui, &r);
        if r.clicked() {
            self.export();
        }
        if ui.add_enabled(!running && self.export.last.is_some(), egui::Button::new(tr("Export again"))).clicked() {
            self.run("export.again", serde_json::json!({}));
        }
        self.export_failure(ui);
        if let Some((format, file)) = &self.export.last {
            ui.label(trf("Repeat {format}: {file}", &[("format", format), ("file", file)]));
        }
        ui.label(tr("Format"));
        ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-format")), |ui| {
            let model = tr("The map on its sheet of paper, rolled as the paper is, as a .glb file for 3D programs and game engines.");
            let table = tr("The picture with its walls, doors and windows, as a Universal VTT file (.uvtt) that most virtual tabletops read.");
            let mut formats =
                vec![(ExportFormat::Png, tr("PNG")), (ExportFormat::Svg, tr("SVG")), (ExportFormat::Pdf, tr("PDF")), (ExportFormat::Glb, tr("3D model"))];
            if self.on_battle_map() {
                formats.push((ExportFormat::Vtt, tr("Virtual tabletop")));
            }
            let mut about = |_: &Ui, format: ExportFormat| super::kind_pictures::About {
                told: match format {
                    ExportFormat::Glb => Some(model.to_owned()),
                    ExportFormat::Vtt => Some(table.to_owned()),
                    _ => None,
                },
                picture: None,
                missing: false,
                beside: false,
            };
            super::form::told_strip(ui, &t, ("Format", "format"), (None, Some(&mut about)), &formats, &mut self.export.format, false);
        });
        let vtt = self.export_format() == ExportFormat::Vtt;
        ui.label(tr("Size"));
        if self.on_battle_map() && !vtt && self.export.format != ExportFormat::Glb {
            ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-cells")), |ui| {
                if ui.radio(self.export.by_cell, tr("Pixels per cell")).clicked() {
                    self.export.by_cell = true;
                }
            });
        }
        let by_cell = self.export_by_cell();
        if by_cell {
            self.export_per_cell(ui);
        }
        if self.export.format.takes_preset() {
            let native = if self.export.format == ExportFormat::Png { tr("Width in pixels") } else { tr("Map units") };
            ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-native")), |ui| {
                if ui.radio(!by_cell && self.export.preset.is_none(), native).clicked() {
                    (self.export.preset, self.export.by_cell) = (None, false);
                }
            });
        }
        if self.export.format == ExportFormat::Glb || (self.export_format() == ExportFormat::Png && self.export.preset.is_none() && !by_cell) {
            ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-width")), |ui| {
                let l = ui.label(if self.export.format == ExportFormat::Glb { tr("Width of the map's picture in pixels") } else { tr("Width in pixels") });
                ui.add(crate::theme::text_field(&mut self.export.width)).labelled_by(l.id);
            });
        }
        if self.export.format.takes_preset() {
            self.export_presets(ui, by_cell);
        }
        ui.label(tr("Area"));
        ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-area")), |ui| {
            let areas = [(false, tr("Whole map")), (true, tr("Crop"))];
            super::form::strip(ui, &t, ("Area", "area"), None, &areas, &mut self.export.crop, false)
        });
        self.seed_export_crop();
        if ui
            .scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-current-view")), |ui| ui.button(tr("Use the current view")))
            .inner
            .clicked()
        {
            self.export_current_view();
        }
        if self.export.crop {
            for (name, value) in ["X (map units)", "Y (map units)", "Width (map units)", "Height (map units)"].into_iter().zip(&mut self.export.area) {
                ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id(name)), |ui| {
                    ui.horizontal(|ui| {
                        let l = ui.label(tr(name));
                        ui.add(crate::theme::text_field(value).desired_width(ui.available_width())).labelled_by(l.id);
                    })
                });
            }
        }
        if vtt {
            self.export_tabletop(ui);
        } else {
            ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-text")), |ui| {
                ui.checkbox(&mut self.export.text, tr(if battle { "Include room numbers and notes" } else { "Include names" }))
            });
            if !self.on_battle_map() {
                ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-decorations")), |ui| {
                    ui.checkbox(&mut self.export.decorations, tr("Include decorations"))
                });
            }
        }
        if let Some(result) = &self.export.result {
            ui.label(result);
        }
        if let Some(job) = &self.job {
            ui.add_space(ui.spacing().item_spacing.y);
            ui.label(trf("{job}…", &[("job", tr(job.title))]));
            let bar = match job.fraction() {
                Some(f) => egui::ProgressBar::new(f).show_percentage(),
                None => egui::ProgressBar::new(0.0).animate(true),
            };
            ui.add(bar);
            if ui.add_enabled(!job.is_cancelled(), egui::Button::new(tr("Cancel export"))).clicked() {
                job.cancel();
            }
        }
        ui.add_space(ui.spacing().item_spacing.y);
        ui.label(
            RichText::new(tr("Exports draw the map as it is now, also before you save it. A stroke still being drawn is left out."))
                .color(Tokens::get(ui.ctx()).text_dim)
                .small(),
        );
    }

    /// What a virtual tabletop's file holds, and what it will see: counted and warned of in words, drawn on the map.
    fn export_tabletop(&mut self, ui: &mut Ui) {
        ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-tabletop")), |ui| {
            let of = &mut self.export.vtt;
            ui.checkbox(&mut of.notes, tr("Include room numbers and notes"));
            ui.checkbox(&mut of.grid, tr("Include the grid")).on_hover_text(tr("Off for most virtual tabletops: they draw a grid of their own."));
            ui.checkbox(&mut of.secret_doors, tr("Show secret doors")).on_hover_text(tr("Off, a secret door is plain wall, for the players. On, it is a door with its mark, for the game master."));
            ui.checkbox(&mut of.show, tr("Show on the map what the tabletop will see"));
            let Some(seen) = self.sighted() else { return };
            match &seen.of {
                Ok(told) => {
                    let sight = &told.sight;
                    let (walls, ways) = (sight.walls.len().to_string(), sight.ways.len().to_string());
                    ui.label(trf("Stretches of wall: {walls}. Doors and windows: {ways}.", &[("walls", &walls), ("ways", &ways)]));
                    if !sight.rock.is_empty() {
                        ui.label(trf("Faces of rock round caves: {rock}.", &[("rock", &sight.rock.len().to_string())]));
                    }
                    if self.export.vtt.show {
                        ui.label(
                            RichText::new(tr("On the map: solid lines block sight, thick bars are shut doors, dashes are seen through, and a ring marks a wall end that light goes round, two rings one just short of another wall."))
                                .color(Tokens::get(ui.ctx()).text_dim)
                                .small(),
                        );
                    }
                    for w in &told.warnings {
                        ui.label(message(w));
                    }
                }
                Err(why) => {
                    ui.label(message(why));
                }
            }
        });
    }

    /// Pixels a cell of a Battle map's grid: the sizes virtual tabletops commonly take, or any typed.
    fn export_per_cell(&mut self, ui: &mut Ui) {
        ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-per-cell")), |ui| {
            ui.horizontal(|ui| {
                for common in ["70", "100", "140"] {
                    ui.selectable_value(&mut self.export.px_per_cell, common.to_owned(), common);
                }
            });
            let l = ui.label(trf("Pixels per cell ({min}–{max})", &[("min", &MIN_PX_PER_CELL.to_string()), ("max", &MAX_PX_PER_CELL.to_string())]));
            ui.add(crate::theme::text_field(&mut self.export.px_per_cell)).labelled_by(l.id);
        });
    }

    /// The screens and sheets of paper an export can be made to the size of; none is chosen while the export is
    /// sized in pixels a cell (`by_cell`).
    fn export_presets(&mut self, ui: &mut Ui, by_cell: bool) {
        let mut radio = |ui: &mut Ui, preset: Preset, label: &str| {
            if ui.radio(!by_cell && self.export.preset == Some(preset), label).clicked() {
                (self.export.preset, self.export.by_cell) = (Some(preset), false);
            }
        };
        ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-screens")), |ui| {
            ui.horizontal(|ui| {
                radio(ui, Preset::ScreenHd, tr("Screen HD"));
                radio(ui, Preset::Screen4k, tr("Screen 4K"));
            })
        });
        ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-paper")), |ui| {
            ui.horizontal(|ui| {
                radio(ui, Preset::PrintA4, tr("A4"));
                radio(ui, Preset::PrintA3, tr("A3"));
                radio(ui, Preset::PrintLetter, tr("Letter"));
            })
        });
        if !by_cell && self.export.format == ExportFormat::Png && self.export.preset.is_some_and(Preset::is_print) {
            ui.scope_builder(egui::UiBuilder::new().scope_id(ui.make_persistent_id("export-dpi")), |ui| {
                let l = ui.label(trf("Dots per inch (1–{max})", &[("max", &MAX_DPI.to_string())]));
                ui.add(crate::theme::text_field(&mut self.export.dpi)).labelled_by(l.id);
            });
        }
    }

    /// Why the last export failed, beneath the buttons that start one, so that it is on screen
    /// wherever the sheet was scrolled to.
    fn export_failure(&mut self, ui: &mut Ui) {
        let Some(why) = self.export.failed.clone() else { return };
        let t = Tokens::get(ui.ctx());
        let shown = egui::Frame::new().inner_margin(8.0).stroke(egui::Stroke::new(1.0, t.danger)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(tr("Export failed")).strong().color(t.danger));
            ui.label(RichText::new(why).color(t.text));
        });
        if std::mem::take(&mut self.export.failed_fresh) {
            shown.response.scroll_to_me(Some(egui::Align::Center));
        }
    }

    /// A failed export stays in the status line while its sheet is not open: the announcement
    /// there is replaced by the next one.
    pub(super) fn export_failed_button(&mut self, ui: &mut Ui) {
        if self.sheet == Some(Sheet::Export) {
            return;
        }
        if let Some(why) = self.export.failed.clone()
            && ui.button(tr("Export failed: show why")).clicked()
        {
            self.open_sheet(Sheet::Export);
            self.export.failed_fresh = true;
            self.warn(why);
        }
    }
}
