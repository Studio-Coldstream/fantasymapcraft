//! `map.measure` (N-W-12, N-B-10): how long a way is, how large what it goes round is, and how large
//! a realm is, in what the map measures. It changes nothing.
//!
//! **In what.** Always in map units; then in the map's own unit ([`Scale`]): a Battle map's cells and
//! what a cell stands for (its grid's units, else `map.set_distance`'s, else 5 feet, D13), another
//! map's `map.set_distance`, when it has one.
//!
//! **A realm** is measured as it shows: the part of its shape on land, without the map's painted water.

use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::{LengthUnit, Map, MapKind, Payload};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{Point, check_point};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "map.measure",
    title: "Measure",
    summary: "Says how long the way through the points of `steps` is, with each leg; with `closed`, how far it is round them and how large the area inside is; or, given the `id` of a realm, how large the realm is on land, without the map's painted water. In map units and in what the map measures: its own unit (map.set_distance), or on a Battle map cells and what a cell stands for, 5 feet if the map says nothing else. Changes nothing.",
    beginner: "Measure a distance or an area on the map.",
    area: Area::Map,
    modes: ModeSet::ALL,
    effects: Effects::READ_ONLY,
    params: Params::of::<Measure>(),
    limits: ParamLimits { max_bytes: 512 << 10, max_depth: 8 },
    status: Status::Ready,
    deps: ReadWriteSet::reads_map,
    run,
}];

/// The most points of a way to measure.
const MAX_STEPS: usize = 4096;

/// `map.measure`'s parameters: `steps`, or the `id` of a realm.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    /// The points of the way, in map units: 2 to 4,096, or at least 3 to go round an area.
    #[serde(default)]
    pub steps: Option<Vec<Point>>,
    /// Whether the way goes back to where it began, round an area.
    #[serde(default)]
    pub closed: bool,
    /// A realm to measure, by its id. Given without `steps`.
    #[serde(default)]
    pub id: Option<u64>,
}

impl ParamType for Measure {
    fn check(&self) -> Result<(), ToolError> {
        match (&self.steps, self.id) {
            (Some(steps), None) => {
                let least = if self.closed { 3 } else { 2 };
                if !(least..=MAX_STEPS).contains(&steps.len()) {
                    return Err(fantasymapcraft_engine::invalid!("steps", "must have 2 to 4096 points, or at least 3 to go round an area"));
                }
                steps.iter().try_for_each(|p| check_point("steps", *p))
            }
            (None, Some(id)) if !self.closed => crate::object::id(id).map(|_| ()),
            _ => Err(fantasymapcraft_engine::invalid!("steps", "or the `id` of a realm must be given, not both; `closed` goes with `steps`")),
        }
    }
}

/// What a map's lengths are said in besides map units.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    /// Its unit and how many of them a map unit is.
    pub unit: Option<(String, f64)>,
    /// On a Battle map, how many cells a map unit is.
    pub cells: Option<f64>,
}

/// What a cell of a Battle map stands for when the map does not say (D13), in feet.
const CELL_FEET: f64 = 5.0;

impl Scale {
    pub fn of(map: &Map) -> Scale {
        let distance = map.settings().distance.as_deref().map(|d| (d.unit.clone(), d.per_mu));
        if map.kind() != MapKind::Battle {
            return Scale { unit: distance, cells: None };
        }
        let per_cell = QUANTA_PER_MU as f64 / map.cell_side().max(1) as f64;
        let stored = map.meta().grid.and_then(|g| g.units).map(|u| {
            let unit = match u.unit {
                LengthUnit::Feet => "feet",
                LengthUnit::Metres => "metres",
            };
            (unit.to_owned(), u.amount * per_cell)
        });
        let unit = stored.or(distance).unwrap_or_else(|| ("feet".to_owned(), CELL_FEET * per_cell));
        Scale { unit: Some(unit), cells: Some(per_cell) }
    }

    /// `length` and, when there is one, `area`, in map units, as the result says them.
    fn said(&self, length: Option<f64>, area: Option<f64>) -> Value {
        let mut out = json!({ "map_units": { "length": length, "area": area } });
        if let Some((unit, per_mu)) = &self.unit {
            out["unit"] = json!(unit);
            out["length"] = json!(length.map(|l| l * per_mu));
            out["area"] = json!(area.map(|a| a * per_mu * per_mu));
        }
        if let Some(per_mu) = self.cells {
            out["cells"] = json!({ "length": length.map(|l| l * per_mu), "area": area.map(|a| a * per_mu * per_mu) });
        }
        out
    }
}

/// The legs of the way through `steps`, the one back to the first with them when it is `closed`, in
/// map units.
pub fn legs(steps: &[Point], closed: bool) -> Vec<f64> {
    let back = closed.then(|| steps.last().zip(steps.first())).flatten();
    let leg = |(a, b): (&Point, &Point)| ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
    steps.iter().zip(steps.iter().skip(1)).chain(back).map(leg).collect()
}

/// What working out one area may take, so that the editor can ask for one: a way that crosses itself
/// without end is refused, not drawn out.
fn budget() -> BooleanBudget {
    BooleanBudget { max_segment_pairs: 1 << 19, max_bytes: 512 << 20, ..BooleanBudget::default() }
}

/// The area inside the closed way through `steps`, in square map units, each part of it once
/// however often the way goes round it.
pub fn inside(map: &Map, steps: &[Point]) -> Result<f64, ToolError> {
    let limits = &map.meta().limits;
    let ring: Vec<GridPoint> = steps
        .iter()
        .map(|p| GridPoint::from_mu(fantasymapcraft_base::Mu(p[0]), fantasymapcraft_base::Mu(p[1])).map_err(|e| ToolError::from_explain(&e)))
        .collect::<Result<_, _>>()?;
    let region = MultiPolygon::from_loops(&[ring], limits, &budget()).map_err(|e| ToolError::from_explain(&e))?;
    Ok(square_mu(&region))
}

fn square_mu(region: &MultiPolygon) -> f64 {
    let q = QUANTA_PER_MU as f64;
    region.twice_area().unsigned_abs() as f64 / (2.0 * q * q)
}

/// How large realm `id` shows on `map`, in square map units; `None` when it is no realm there.
pub fn realm(cancel: &CancelToken, map: &Map, id: ObjectId) -> Result<Option<f64>, ToolError> {
    let Some(Payload::Realm(realm)) = map.object(id).map(|o| o.payload()) else { return Ok(None) };
    let land = crate::dress::dry_land(cancel, map, realm.intent.bounds(), &budget())?;
    let shown = boolean(&realm.intent, &land, BoolOp::Intersection, &map.meta().limits, &budget()).map_err(|e| ToolError::from_explain(&e))?;
    Ok(Some(square_mu(&shown)))
}

fn run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Measure>(params)?;
    let map = tx.map()?;
    let scale = Scale::of(map);
    if let Some(id) = p.id {
        let area = realm(tx.cancel(), map, crate::object::id(id)?)?;
        let Some(area) = area else { return Err(fantasymapcraft_engine::invalid!("id", "is not a realm on this map")) };
        return Ok(Outcome::value(scale.said(None, Some(area))));
    }
    let steps = p.steps.unwrap_or_default();
    let legs = legs(&steps, p.closed);
    let area = if p.closed { Some(inside(map, &steps)?) } else { None };
    let mut out = scale.said(Some(legs.iter().sum()), area);
    out["map_units"]["legs"] = json!(legs);
    if let Some((_, per_mu)) = &scale.unit {
        out["legs"] = json!(legs.iter().map(|l| l * per_mu).collect::<Vec<_>>());
    }
    Ok(Outcome::value(out))
}
