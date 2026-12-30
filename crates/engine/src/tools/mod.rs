//! The first commands (roadmap §10.1 P0c), one module per area, and what their parameters share.
//!
//! Queries read the newest view; the P0c edits stage patches in their transaction (see
//! the [crate docs](crate)). Undo and redo go through the session's history, and the strokes a
//! crash caught through its recovery folder. The exports are jobs
//! on the committed map that write through the caller's file authority. Settings are the app's, in the registry.

use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Limits, Message, ObjectId};
use fantasymapcraft_doc::LayerId;
use fantasymapcraft_geom::{GridPoint, GridRect};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::error::{RegistryError, ToolError};
use crate::registry::Registry;
use crate::tool::Area;
use crate::tx::Tx;

pub mod brush;
pub mod export;
pub mod history;
pub mod land;
pub mod layer;
pub mod map;
pub mod paper;
pub mod recovery;
pub mod render;
pub mod save;
pub mod settings;
pub mod settle;
pub mod stroke;

/// The display list of the map `tx` reads, over `area`, as previews and exports draw it: painted
/// objects with their brushes (land with its rough edge and water line, marks with their dry ink),
/// each resolved among the loaded packs beside the map's pinned ones (`pack::resolve_brush`), or
/// plain when no loaded pack has brushes (and said so in the notices).
pub(crate) fn display_list(
    tx: &Tx<'_>,
    map: &fantasymapcraft_doc::Map,
    look: &fantasymapcraft_pack::Look,
    area: GridRect,
    work: &mut fantasymapcraft_derive::Work<'_>,
) -> Result<fantasymapcraft_derive::Built, fantasymapcraft_derive::DeriveError> {
    use fantasymapcraft_derive::{Brushes, Lod, Partition, View, build_display_list, build_painted_list};
    // Commands run on the session's thread, so the paper sheet is made in order on it.
    let view = View { id: tx.view(), map, packs: tx.packs(), fonts: tx.fonts()?, workers: &fantasymapcraft_derive::InOrder };
    if tx.packs().iter().any(|p| p.brushes().next().is_some()) {
        let pinned = fantasymapcraft_derive::pinned_packs(map);
        let brushes = Brushes {
            packs: tx.packs(),
            pinned: &pinned,
            edge_lod: fantasymapcraft_region::Lod::FULL,
            compose: fantasymapcraft_geom::BooleanBudget::default(),
        };
        build_painted_list(view, look, &brushes, Lod::FULL, area, &Partition::none(), work)
    } else {
        build_display_list(view, look, Lod::FULL, area, &Partition::none(), work)
    }
}

/// The steps one drawing of a map may take (`derive::Budget`): an export's or a preview's whole
/// list. Room for every coast's ripples on the largest worlds (R5 plan §5), 64 times `derive`'s
/// default, which a few long coasts filled: then the whole drawing was refused. What its coasts'
/// treatments may hold is bounded apart, all together (`derive::COAST_MAX_BYTES`), and one past it
/// is left out alone and said; a long drawing reports progress and can be cancelled.
const LIST_STEPS: u64 = 1 << 30;

/// The budget of one drawing: [`LIST_STEPS`].
pub(crate) fn list_budget() -> fantasymapcraft_derive::Budget {
    fantasymapcraft_derive::Budget::new(LIST_STEPS).unwrap_or_default()
}

/// Registers every area's commands: one line per area's module.
pub fn register_all(r: &mut Registry) -> Result<(), RegistryError> {
    r.register(Area::Map, map::SPECS)?;
    r.register(Area::Layer, layer::SPECS)?;
    r.register(Area::Paper, paper::SPECS)?;
    r.register(Area::Land, land::SPECS)?;
    r.register(Area::History, history::SPECS)?;
    r.register(Area::Settings, settings::SPECS)?;
    r.register(Area::Export, export::SPECS)?;
    r.register(Area::Render, render::SPECS)?;
    r.register(Area::Brush, brush::SPECS)?;
    r.register(Area::Brush, recovery::SPECS)?;
    r.register(Area::Stroke, stroke::SPECS)?;
    r.register(Area::Edge, stroke::EDGE_SPECS)?;
    r.register(Area::Painted, stroke::PAINTED_SPECS)?;
    Ok(())
}

/// A rectangle in map units, corners included.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MapRect {
    /// Left edge in map units; less than x1.
    pub x0: f64,
    /// Top edge in map units; less than y1, y down.
    pub y0: f64,
    /// Right edge in map units; greater than x0.
    pub x1: f64,
    /// Bottom edge in map units; greater than y0.
    pub y1: f64,
}

impl MapRect {
    /// Finite, with `x0 < x1` and `y0 < y1`.
    pub(crate) fn check(&self) -> Result<(), ToolError> {
        if ![self.x0, self.y0, self.x1, self.y1].iter().all(|v| v.is_finite()) {
            return Err(crate::invalid!("area", "must have finite corners"));
        }
        if self.x0 >= self.x1 || self.y0 >= self.y1 {
            return Err(crate::invalid!("area", "must have x0 < x1 and y0 < y1"));
        }
        Ok(())
    }

    /// On the grid, inside `limits`.
    pub(crate) fn to_grid(self, limits: &Limits) -> Result<GridRect, ToolError> {
        self.check()?;
        let point = |x: f64, y: f64| -> Result<GridPoint, ToolError> {
            let p = GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| ToolError::from_explain(&e))?;
            p.check(limits).map_err(|e| ToolError::from_explain(&e))?;
            Ok(p)
        };
        let (a, b) = (point(self.x0, self.y0)?, point(self.x1, self.y1)?);
        if a.x >= b.x || a.y >= b.y {
            return Err(crate::invalid!("area", "is smaller than the grid"));
        }
        Ok(GridRect::new(a, b))
    }
}

/// A rectangle on the grid as JSON, in map units.
pub fn rect_json(r: GridRect) -> Value {
    let ((x0, y0), (x1, y1)) = (r.min().to_mu(), r.max().to_mu());
    serde_json::json!({ "x0": x0.0, "y0": y0.0, "x1": x1.0, "y1": y1.0 })
}

/// The English text of a message, for JSON results.
pub(crate) fn english(m: &Message) -> String {
    m.english()
}

/// A user layer or group id given as a number (its parameter check refuses 0).
pub fn layer_id(field: &'static str, raw: u64) -> Result<LayerId, ToolError> {
    ObjectId::from_raw(raw).map(LayerId).ok_or(crate::invalid!(field, "must be a layer id, which is never 0"))
}

/// Checks a text parameter: not empty after trimming, at most `max` bytes.
pub fn check_text(field: &'static str, s: &str, max: u64) -> Result<(), ToolError> {
    if s.trim().is_empty() {
        return Err(crate::invalid!(field, "must not be empty"));
    }
    if u64::try_from(s.len()).unwrap_or(u64::MAX) > max {
        return Err(crate::invalid!(field, "is too long"));
    }
    Ok(())
}

/// The shared character policy published for name and title parameters.
pub const NAME_CHARACTER_POLICY: &str = "Control characters, bidi controls and line or paragraph separators are refused.";

/// Adds the shared character policy to a name or title parameter's schema description.
pub fn describe_name(schema: &mut schemars::Schema) {
    let description = schema.get("description").and_then(serde_json::Value::as_str).unwrap_or_default();
    let description = if description.is_empty() { NAME_CHARACTER_POLICY.to_owned() } else { format!("{description}\n{NAME_CHARACTER_POLICY}") };
    schema.insert("description".to_owned(), serde_json::Value::String(description));
}

/// Checks controls and line or paragraph separators before trimming, then bounds the name or title
/// as its command stores it. Stored legacy text and label text are unaffected.
pub fn check_name(field: &'static str, name: &str, trim: bool, max: u64) -> Result<(), ToolError> {
    if let Some(c) = name.chars().find(|&c| fantasymapcraft_doc::unwritable(c)) {
        let key = if c.is_control() {
            "The parameters do not fit this command: `{field}` must not contain control character {code}"
        } else if matches!(c, '\u{2028}' | '\u{2029}') {
            "The parameters do not fit this command: `{field}` must not contain line or paragraph separator {code}"
        } else {
            "The parameters do not fit this command: `{field}` must not contain bidirectional control character {code}"
        };
        return Err(ToolError::BadParams {
            detail: fantasymapcraft_base::Message::new(key)
                .with("field", fantasymapcraft_base::Arg::Literal(field.to_owned()))
                .with("code", fantasymapcraft_base::Arg::Literal(format!("U+{:04X}", u32::from(c)))),
        });
    }
    let name = if trim { name.trim() } else { name };
    check_text(field, name, max)
}
