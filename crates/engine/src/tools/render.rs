//! `render.preview`: a small image of the committed map, through `derive`'s display list and the
//! CPU reference back end, with what it does not draw yet.

use fantasymapcraft_base::Explain;
use fantasymapcraft_derive::Work;
use fantasymapcraft_render::{CpuBackend, MAX_PREVIEW_SIDE};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{MapRect, english, rect_json};
use crate::error::ToolError;
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, ReadWriteSet, Tx};

/// The longer side of a preview when the caller gives none.
pub const DEFAULT_SIDE: u32 = 512;

/// A picture of the map for whoever asks.
pub const PREVIEW: &str = "render.preview";

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: PREVIEW,
    title: "Preview",
    summary: "Draws the map, or an area of it, as a small image whose longer side is at most 1024 pixels, and lists what is not drawn as the finished map would be.",
    beginner: "See a small picture of the map.",
    area: Area::Render,
    modes: ModeSet::ALL,
    effects: Effects::READ_ONLY,
    params: Params::of::<Preview>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::reads_map,
    run: preview,
}];

/// `render.preview`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    /// Rectangle to preview, in map units: `{"x0": -100, "y0": -100, "x1": 100, "y1": 100}`. Coordinates use the map's origin, x right and y down. Omit this field for the map's extent. This parameter is an object, not a four-number array.
    #[serde(default)]
    pub area: Option<MapRect>,
    /// The image's longer side in pixels, 1 to 1024; 512 when left out.
    #[serde(default)]
    pub max_side: Option<u32>,
}

impl ParamType for Preview {
    fn check(&self) -> Result<(), ToolError> {
        if let Some(side) = self.max_side
            && !(1..=MAX_PREVIEW_SIDE).contains(&side)
        {
            return Err(crate::invalid!("max_side", "must be from 1 to 1024"));
        }
        self.area.as_ref().map_or(Ok(()), MapRect::check)
    }
}

fn failed(e: &dyn Explain) -> ToolError {
    ToolError::from_explain(e)
}

fn preview(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Preview>(params)?;
    let map = tx.map()?;
    let look = tx.look()?;
    let area = match p.area {
        Some(r) => r.to_grid(&map.meta().limits)?,
        None => map.meta().extent,
    };
    let side = p.max_side.unwrap_or(DEFAULT_SIDE);
    let built = {
        let mut work = Work::new(super::list_budget(), tx.cancel(), tx.progress());
        super::display_list(tx, map, look, area, &mut work).map_err(|e| failed(&e))?
    };
    let pixels = CpuBackend.preview(&built.list, area, side, tx.cancel(), tx.progress()).map_err(|e| failed(&e))?;
    let notices: Vec<_> = built.notices.iter().map(Explain::message).collect();
    let value = json!({
        "width": pixels.width(),
        "height": pixels.height(),
        "area": rect_json(area),
        "notices": notices.iter().map(english).collect::<Vec<_>>(),
    });
    Ok(Outcome { value, image: Some(pixels), notices, status: Status::Ready })
}
