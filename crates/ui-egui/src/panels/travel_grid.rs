//! The "Travel grid" sheet of the Finish tab (N-W-16): squares or hexes over a World map's page to
//! count journeys by (`finish.travel_grid`): none, or one of the shapes, then a cell's size, whether
//! the cells are numbered and how dark the lines are, each change one command and one undo step.
//!
//! The fields follow the map and keep what is typed as the "Scale bar and frame" sheet's do
//! ([`super::finish`]). A size is typed and shown as a distance in the map's unit, or in map units
//! while the map measures nothing, and so is how far the grid is moved to the right and down (D333), which changes the map as
//! soon as its field is left; a button puts a whole cell into the frame's corner, where there is a frame.

use egui::{RichText, Ui};
use fantasymapcraft_doc::{GridShape, Map, TravelGrid};
use serde_json::{Value, json};

use super::finish::{Typed, field, number, typed};
use super::form;
use crate::app::{Editor, Focus};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

/// The grid the map has, and its unit with how much of it one map unit measures.
struct Stored {
    grid: Option<TravelGrid>,
    measure: Option<(String, f64)>,
}

impl Stored {
    fn of(map: &Map) -> Stored {
        let settings = map.settings();
        Stored { grid: settings.travel_grid, measure: settings.distance.as_deref().map(|d| (d.unit.clone(), d.per_mu)) }
    }
}

/// The sheet's fields as typed.
#[derive(Clone, Debug, Default)]
pub(crate) struct TravelGridForm {
    size: Typed,
    opacity: Typed,
    right: Typed,
    down: Typed,
}

fn shape_name(shape: GridShape) -> (&'static str, &'static str) {
    match shape {
        GridShape::Square => ("Squares", "square"),
        GridShape::HexPointed => ("Hexes on a point", "hex_pointed"),
        GridShape::HexFlat => ("Hexes on a side", "hex_flat"),
    }
}

/// A distance as the sheet shows it: to a thousandth, finer than anybody lays a grid.
fn short(n: f64) -> String {
    number((n * 1000.0).round() / 1000.0)
}

impl Editor {
    pub(super) fn travel_grid_sheet(&mut self, ui: &mut Ui) {
        let t = Tokens::get(ui.ctx());
        let Some(now) = self.session.view().0.map(Stored::of) else { return };
        self.sheet_header(ui, tr("Travel grid"));
        let mut fields = std::mem::take(&mut self.travel_grid);
        form::begin(ui);
        let per_mu = now.measure.as_ref().map_or(1.0, |m| m.1);
        fields.size.follow(now.grid.map(|g| number(g.cell_mu * per_mu)).unwrap_or_default());
        fields.opacity.follow(now.grid.map(|g| format!("{} %", g.opacity)).unwrap_or_default());
        let offset = now.grid.map(|g| g.offset_mu.unwrap_or_default().map(|n| short(n * per_mu)));
        let [right, down] = offset.unwrap_or_default();
        fields.right.follow(right);
        fields.down.follow(down);

        let mut call = None;
        let shapes: Vec<(Option<GridShape>, &str)> =
            std::iter::once((None, tr("None"))).chain(GridShape::ALL.map(|shape| (Some(shape), tr(shape_name(shape).0)))).collect();
        let had = now.grid.map(|g| g.shape);
        let mut shape = had;
        // The keyboard starts on what the map has.
        let start = self.take_focus(Focus::SheetStart);
        if form::row(ui, &t, tr("Cells"), |ui, _| form::strip(ui, &t, ("Cells", "cells"), None, &shapes, &mut shape, start)) {
            self.canvas.region_focus = Some(Focus::SheetStart);
        }
        if shape != had {
            call = Some(match shape.map(shape_name) {
                None => (json!({ "remove": true }), tr("Travel grid removed.").to_owned()),
                Some((name, id)) => (json!({ "shape": id }), trf("Travel grid: {shape}.", &[("shape", tr(name))])),
            });
        }
        if let Some(grid) = now.grid {
            ui.add_space(8.0);
            let unit = now.measure.as_ref().map_or_else(|| tr("map units").to_owned(), |(unit, _)| unit.clone());
            let mut change = field(ui, trf("A cell across, in {unit}", &[("unit", &unit)]).as_str(), &mut fields.size, "").1;
            change |= field(ui, tr("How dark its lines are"), &mut fields.opacity, "").1;
            change |= form::row(ui, &t, "", |ui, _| ui.button(tr("Apply to the travel grid")).clicked());
            if change {
                let mut params = serde_json::Map::new();
                let size = if now.measure.is_some() { "distance" } else { "size" };
                params.extend(fields.size.edited().map(|n| (size.to_owned(), typed(n))));
                params.extend(fields.opacity.edited().map(|n| ("opacity".to_owned(), super::finish::whole(form::bare(n, "%")))));
                call = Some((Value::Object(params), tr("Travel grid changed.").to_owned()));
            }
            ui.add_space(4.0);
            let mut left = field(ui, trf("Moved to the right, in {unit}", &[("unit", &unit)]).as_str(), &mut fields.right, "").0.lost_focus();
            left |= field(ui, trf("Moved down, in {unit}", &[("unit", &unit)]).as_str(), &mut fields.down, "").0.lost_focus();
            if left && (fields.right.edited().is_some() || fields.down.edited().is_some()) {
                let offset = if now.measure.is_some() { "offset_distance" } else { "offset" };
                let [x, y] = grid.offset_mu.unwrap_or_default().map(|n| n * per_mu);
                // The one not typed stays exactly as it is, whatever its field shows of it.
                let to = |field: &Typed, is: f64| field.edited().map_or_else(|| json!(is), typed);
                call = Some((json!({ offset: [to(&fields.right, x), to(&fields.down, y)] }), tr("Travel grid moved.").to_owned()));
            }
            let framed = self.session.view().0.is_some_and(|map| fantasymapcraft_derive::frame_inside(map).is_some());
            let start = form::row(ui, &t, "", |ui, _| ui.add_enabled(framed, egui::Button::new(tr("Start at the frame"))));
            let start = start.on_hover_text(tr("The first whole cell stands in the corner within the frame."));
            if start.on_disabled_hover_text(tr("The map has no frame: add one under Scale bar and frame.")).clicked() {
                call = Some((json!({ "at_frame": true }), tr("The travel grid starts at the frame.").to_owned()));
            }
            let mut numbers = grid.numbers;
            let note = Some(tr("A number is the cell's column, then its row: 0304 is the fourth cell of the third column."));
            if form::row(ui, &t, form::Row { note, ..Default::default() }, |ui, _| ui.checkbox(&mut numbers, tr("Number the cells")).changed()) {
                let said = if numbers { tr("The cells are numbered.") } else { tr("The cells' numbers are taken away.") };
                call = Some((json!({ "numbers": numbers }), said.to_owned()));
            }
        } else {
            ui.label(RichText::new(tr("Cells to count a journey by, beneath the map's names.")).color(t.text_dim).small());
        }
        if now.measure.is_none() {
            ui.label(
                RichText::new(tr("To give a cell's size in miles or days, say what the map measures first, under Scale bar and frame."))
                    .color(t.text_dim)
                    .small(),
            );
        }
        self.travel_grid = fields;
        // Said when it is done; a refusal is said by the command.
        if let Some((params, said)) = call {
            match self.edit("finish.travel_grid", params) {
                Some(done) if done["changed"] == false => self.say_edit(tr("Nothing changed: the map has it so already.")),
                Some(_) => self.say_edit(said),
                None => {}
            }
        }
    }
}
