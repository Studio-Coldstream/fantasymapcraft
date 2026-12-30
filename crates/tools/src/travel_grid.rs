//! `finish.travel_grid` (N-W-16): hexes or squares of one size over a World map's page, to count a
//! journey by. A setting of the map (`Key::Settings`), not an object: its lines catch no click, and
//! the Finish layer shows and hides them. Drawn by `derive` (its `build/travel_grid.rs`).
//!
//! A cell's size is stored in map units. Given or chosen as a distance, it is worked out from what
//! one map unit measures then (`map.set_distance`), as a scale bar's length is; a later change of
//! that changes how far a cell is, not how large. Its offset (D333) is given and told in the same two ways, any number either
//! way, and stored as `doc` holds one grid's one place ([`TravelGrid::moved`]); another shape or size keeps it as far as it is another.

use fantasymapcraft_base::{Arg, Message, QUANTA_PER_MU};
use fantasymapcraft_doc::{GridShape, MAX_GRID_CELLS, MIN_GRID_CELL_MU, Map, TravelGrid};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "finish.travel_grid",
    title: "Travel grid",
    summary: "Lays a grid of squares or hexes over a World map's page to count journeys by, or changes the one there, in one undo step. A cell's size is the distance between the middles of two cells side by side, given in the map's unit (`distance`, once map.set_distance has said what the map measures) or in map units (`size`); the page takes at most 99 cells each way, and a cell is no larger than the page. With `numbers` each cell shows its column and row, such as 0304, counted from 0101 where numbers are whole on the page or in a frame that ends the map. What is left out stays as the grid has it; a new one is of hexes standing on a point, unnumbered, 10 to 25 over the page's longer side. `offset` moves it to the right and down from the page's upper left corner (by a whole cell it is the same grid, so the answer's may be less); `at_frame: true` puts a whole cell into the frame's inner corner. It is drawn beneath the map's names and shown with the Finish layer. `remove: true` alone takes it away.",
    beginner: "Lay hexes or squares over the map to count journeys by.",
    area: Area::Finish,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<SetTravelGrid>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run,
}];

/// The shape of a travel grid's cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Square,
    /// Hexes standing on a point: their rows are straight.
    HexPointed,
    /// Hexes lying on a side: their columns are straight.
    HexFlat,
}

/// `finish.travel_grid`'s parameters. Each left out stays as the map's grid has it, or is chosen for a
/// new one.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTravelGrid {
    /// Grid shape: square, hex_pointed or hex_flat; omitted, keep the current shape, or hex_pointed for a new grid.
    #[serde(default)]
    pub shape: Option<Shape>,
    /// From one cell's middle to the next one's, in the map's unit (map.set_distance). Give this or
    /// `size`.
    #[serde(default)]
    pub distance: Option<f64>,
    /// From one cell's middle to the next one's, in map units. Give this or `distance`.
    #[serde(default)]
    pub size: Option<f64>,
    /// Whether each cell shows its number: its column, then its row.
    #[serde(default)]
    pub numbers: Option<bool>,
    /// How opaque its lines are, in percent: 1 to 100. Its numbers are more so.
    #[serde(default)]
    pub opacity: Option<u8>,
    /// How far to the right and down of the page's upper left corner the first cell stands, in map units; [0, 0] puts it there. Give
    /// one of this, `offset_distance` and `at_frame`.
    #[serde(default)]
    pub offset: Option<[f64; 2]>,
    /// As `offset`, in the map's unit (map.set_distance).
    #[serde(default)]
    pub offset_distance: Option<[f64; 2]>,
    /// `true` puts the first whole cell into the upper left corner within the map's frame (finish.frame).
    #[serde(default)]
    pub at_frame: Option<bool>,
    /// `true` alone takes the grid away.
    #[serde(default)]
    pub remove: Option<bool>,
}

impl ParamType for SetTravelGrid {
    fn check(&self) -> Result<(), ToolError> {
        let places = [self.offset.is_some(), self.offset_distance.is_some(), self.at_frame.is_some()].into_iter().filter(|given| *given).count();
        let rest = self.shape.is_some() || self.distance.is_some() || self.size.is_some() || self.numbers.is_some() || self.opacity.is_some() || places > 0;
        if self.remove.is_some_and(|r| !r || rest) {
            return Err(fantasymapcraft_engine::invalid!("remove", "must be given alone, as `remove: true`"));
        }
        if self.distance.is_some() && self.size.is_some() {
            return Err(fantasymapcraft_engine::invalid!("distance", "cannot be given with `size`: give one of them"));
        }
        if places > 1 {
            return Err(fantasymapcraft_engine::invalid!("offset", "is one of `offset`, `offset_distance` and `at_frame`: give one of them"));
        }
        if self.at_frame == Some(false) {
            return Err(fantasymapcraft_engine::invalid!("at_frame", "must be `true` when given"));
        }
        // Past any page, and exact in grid steps.
        let far = |by: Option<[f64; 2]>| by.is_some_and(|by| by.iter().any(|n| !n.is_finite() || n.abs() > MOST_OFFSET));
        if far(self.offset) {
            return Err(fantasymapcraft_engine::invalid!("offset", "is too far"));
        }
        if far(self.offset_distance) {
            return Err(fantasymapcraft_engine::invalid!("offset_distance", "is too far"));
        }
        let bad = |n: Option<f64>| n.is_some_and(|n| !n.is_finite() || n <= 0.0);
        if bad(self.distance) {
            return Err(fantasymapcraft_engine::invalid!("distance", "must be more than 0"));
        }
        if bad(self.size) {
            return Err(fantasymapcraft_engine::invalid!("size", "must be more than 0"));
        }
        if self.opacity.is_some_and(|o| !(1..=100).contains(&o)) {
            return Err(fantasymapcraft_engine::invalid!("opacity", "must be a whole number from 1 to 100"));
        }
        Ok(())
    }
}

/// The farthest offset taken, in map units or the map's: any is the same grid as one less than a cell.
const MOST_OFFSET: f64 = 1e9;
/// The opacity of a new grid's lines, in percent: seen when looked for.
const NEW_OPACITY: u8 = 45;
/// The most cells a new grid lays along the page's longer side.
const NEW_CELLS: f64 = 25.0;

fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Settings]), 0)
}

/// The page's longer side, in map units.
fn longer_side(map: &Map) -> f64 {
    let (lo, hi) = (map.meta().extent.min(), map.meta().extent.max());
    hi.x.saturating_sub(lo.x).max(hi.y.saturating_sub(lo.y)) as f64 / QUANTA_PER_MU as f64
}

fn run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetTravelGrid>(params)?;
    let map = tx.map()?;
    let was = map.settings().clone();
    let had = was.travel_grid;
    let per_mu = was.distance.as_ref().map(|d| d.per_mu);
    let grid = if p.remove == Some(true) {
        None
    } else {
        let cell_mu = match (p.distance, p.size, had) {
            (Some(distance), ..) => {
                let Some(per_mu) = per_mu else {
                    return Err(ToolError::Failed(Message::new(
                        "Say what the map measures first (map.set_distance), or give the cell's size in map units (`size`).",
                    )));
                };
                // The distance the grid already has leaves it as it is, whatever a division's last bits.
                had.filter(|g| g.cell_mu * per_mu == distance).map_or(distance / per_mu, |g| g.cell_mu)
            }
            (None, Some(size), _) => size,
            (None, None, Some(grid)) => grid.cell_mu,
            (None, None, None) => {
                let per_mu = per_mu.unwrap_or(1.0);
                // The least round distance that lays no more cells than asked.
                crate::finish::round_up((longer_side(map) / NEW_CELLS).max(MIN_GRID_CELL_MU) * per_mu) / per_mu
            }
        };
        let shape = match (p.shape, had) {
            (Some(Shape::Square), _) => GridShape::Square,
            (Some(Shape::HexPointed), _) => GridShape::HexPointed,
            (Some(Shape::HexFlat), _) => GridShape::HexFlat,
            (None, Some(g)) => g.shape,
            (None, None) => GridShape::HexPointed,
        };
        let numbers = p.numbers.or(had.map(|g| g.numbers)).unwrap_or(false);
        let opacity = p.opacity.or(had.map(|g| g.opacity)).unwrap_or(NEW_OPACITY);
        let grid = TravelGrid { shape, cell_mu, numbers, opacity, offset_mu: None };
        let offset = match (p.offset, p.offset_distance, p.at_frame) {
            (Some(offset), ..) => offset,
            (None, Some([right, down]), _) => {
                let Some(per_mu) = per_mu else {
                    return Err(ToolError::Failed(Message::new(
                        "Say what the map measures first (map.set_distance), or give the grid's offset in map units (`offset`).",
                    )));
                };
                [right / per_mu, down / per_mu]
            }
            (None, None, Some(_)) => {
                let Some(inside) = fantasymapcraft_derive::frame_inside(map) else {
                    return Err(ToolError::Failed(Message::new("The map shows no frame to start the grid at: add one first (finish.frame).")));
                };
                let (corner, page) = (inside.min().to_mu(), map.meta().extent.min().to_mu());
                [corner.0.0 - page.0.0, corner.1.0 - page.1.0]
            }
            (None, None, None) => had.and_then(|g| g.offset_mu).unwrap_or_default(),
        };
        let grid = grid.moved(offset);
        grid.validate().map_err(|e| ToolError::from_explain(&e))?;
        // As the size was given.
        let in_unit = |n: f64| match (&was.distance, p.size) {
            (Some(d), None) => (n * d.per_mu, d.unit.clone()),
            _ => (n, "map units".to_owned()),
        };
        // A cell larger than the page may have no edge on it to see.
        if cell_mu > longer_side(map) && had.is_none_or(|g| g.cell_mu != cell_mu) {
            let (n, unit) = in_unit(longer_side(map));
            return Err(ToolError::Failed(
                Message::new("A cell cannot be larger than the page: make it at most {size} {unit}.")
                    .with("size", Arg::Number(n))
                    .with("unit", Arg::Text(unit)),
            ));
        }
        // Said here, where another size can be given; the drawing would leave the grid out.
        if grid.cells_on(map.meta().extent).is_none() {
            let least = longer_side(map) / f64::from(MAX_GRID_CELLS - 1) / 0.85;
            let least = least.max(MIN_GRID_CELL_MU);
            let (n, unit) = in_unit(least);
            return Err(ToolError::Failed(
                Message::new("Cells this small are more than 99 across or down the page: make them at least {size} {unit}.")
                    .with("size", Arg::Number(crate::finish::round_up(n)))
                    .with("unit", Arg::Text(unit)),
            ));
        }
        Some(grid)
    };
    let mut settings = was.clone();
    settings.travel_grid = grid;
    let changed = settings != was;
    if changed {
        tx.apply(Patch::Settings { settings })?;
    }
    let map = tx.map()?;
    Ok(Outcome::value(match grid {
        None => json!({ "grid": Value::Null, "changed": changed }),
        Some(g) => {
            let cells = g.cells_on(map.meta().extent);
            json!({
                "grid": {
                    "shape": g.shape,
                    "size": g.cell_mu,
                    "distance": per_mu.map(|per_mu| g.cell_mu * per_mu),
                    "numbers": g.numbers,
                    "opacity": g.opacity,
                    "offset": g.offset_mu.unwrap_or_default(),
                    "offset_distance": per_mu.map(|per_mu| g.offset_mu.unwrap_or_default().map(|n| n * per_mu)),
                    "columns": cells.map(|c| c.0),
                    "rows": cells.map(|c| c.1),
                },
                "changed": changed,
            })
        }
    }))
}
