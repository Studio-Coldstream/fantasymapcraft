//! `surface.pier` (R6 C8, D256's piers): a pier or jetty from the shore out into a town's water,
//! a quay (`doc::SurfaceKind::Quay`) of the Water layer named Pier, as ordinary as any quay drawn by
//! its outline: moved, reshaped, deleted and undone like one.
//!
//! **Along points.** The pier runs along its points, [`DEFAULT_WIDTH_M`] wide unless asked, from the
//! shore out to its last point, its head; a head across that end, as long as asked, makes a T. It
//! starts on the shore: where its first point is on land, it starts a width before the water, so it
//! joins the bank (or the quay or pier it branches from, which count as land); where it is in the
//! water within [`SHORE_M`] of the shore, it is drawn back to it. The water is the town's
//! (`derive::build::town_water`: water areas, rivers and painted water of the Water layer, less quays
//! and piers), so a pier may branch from another.
//!
//! **Refused**, saying why: with no water on the map, when its points never reach the water, when
//! its first point is farther out than [`SHORE_M`], and when it comes ashore again (a street across
//! the water gets its bridge by itself, `derive`'s bridges).

use fantasymapcraft_base::{Message, Mu, QUANTA_PER_MU};
use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, NoProgress, Work};
use fantasymapcraft_doc::{CoreKind, Map, ObjectContent, Payload, Surface, SurfaceKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_lines::bridge::{strip, wet_runs};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{Point, budget, check_name, check_point, failed, grid, target_layer};
use crate::object::id;
use crate::route::MU_PER_M;

/// A pier's width when none is asked, in metres.
pub const DEFAULT_WIDTH_M: f64 = 4.0;
/// The narrowest and widest pier, in metres.
pub const WIDTH_M: (f64, f64) = (1.0, 40.0);
/// The longest head, in metres.
pub const MAX_HEAD_M: f64 = 200.0;
/// A pier whose first point is in the water this close to the shore, in metres, is drawn back to it.
pub const SHORE_M: f64 = 5.0;
/// The most points of a pier.
pub const MAX_POINTS: usize = 64;

const Q: f64 = QUANTA_PER_MU as f64;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "surface.pier",
    title: "Build pier",
    summary: "Builds a pier from the shore out into the town's water along its points, optionally with a head across its end: a quay named Pier in the Water layer.",
    beginner: "Build a pier from the shore into the water.",
    area: Area::Surface,
    modes: ModeSet::CITY,
    effects: Effects::EDITS,
    params: Params::of::<BuildPier>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run,
}];

/// `surface.pier`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildPier {
    /// 2 to 64 points in map units: on the shore first, out in the water last.
    pub steps: Vec<Point>,
    /// How wide the pier is, in metres: 1 to 40; 4 when left out.
    #[serde(default)]
    pub width: Option<f64>,
    /// How long a head across its end is, in metres: 0 (none, as when left out) or the pier's width
    /// to 200.
    #[serde(default)]
    pub head: Option<f64>,
    /// At most 256 bytes; Pier when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The user layer of the Water layer to build in; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl BuildPier {
    fn width(&self) -> f64 {
        self.width.unwrap_or(DEFAULT_WIDTH_M)
    }
}

impl ParamType for BuildPier {
    fn check(&self) -> Result<(), ToolError> {
        if self.steps.len() < 2 || self.steps.len() > MAX_POINTS {
            return Err(fantasymapcraft_engine::invalid!("steps", "must have 2 to 64 points"));
        }
        self.steps.iter().try_for_each(|&p| check_point("steps", p))?;
        let w = self.width();
        if !(WIDTH_M.0..=WIDTH_M.1).contains(&w) {
            return Err(fantasymapcraft_engine::invalid!("width", "must be 1 to 40 metres"));
        }
        if let Some(h) = self.head
            && h != 0.0
            && !(w..=MAX_HEAD_M).contains(&h)
        {
            return Err(fantasymapcraft_engine::invalid!("head", "must be 0, or the pier's width to 200 metres"));
        }
        check_name(self.name.as_deref(), false)?;
        self.layer.map(id).transpose()?;
        Ok(())
    }
}

fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::CityWater)]), 1)
}

fn refused(text: &'static str) -> ToolError {
    ToolError::Failed(Message::new(text))
}

/// The pier along `steps` on `map`, `width` and with a head `head` long (metres), and its length in
/// metres from the shore.
pub fn pier(map: &Map, steps: &[GridPoint], width: f64, head: f64, cancel: &CancelToken) -> Result<(MultiPolygon, f64), ToolError> {
    let limits = map.meta().limits;
    let check = || if cancel.is_cancelled() { Err(ToolError::Cancelled) } else { Ok(()) };
    // The town's water, charged and stopped by `cancel` as it is worked out, object by object.
    let mut work = Work::new(Budget::default(), cancel, &NoProgress);
    let water = fantasymapcraft_derive::build::town_water(map, &mut work).map_err(|e| match e {
        DeriveError::Cancelled => ToolError::Cancelled,
        e => failed(&e),
    })?;
    check()?;
    if water.is_empty() {
        return Err(refused("There is no water on this map to build a pier into: draw water or a river first."));
    }
    let wet = wet_runs(steps, &water, &budget()).map_err(|e| failed(&e))?;
    let Some(first) = wet.runs.first() else {
        return Err(refused("This pier does not reach the water: start it on the shore and end it out in the water."));
    };
    // In the water at its first point: back to the shore, if it is near.
    let mut steps = steps.to_vec();
    let mut runs = wet.runs.clone();
    let mut length = wet.length;
    if first.enter.is_none() {
        let (a, b) = (steps[0], steps[1]);
        let d = [(a.x - b.x) as f64, (a.y - b.y) as f64];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let back = SHORE_M * MU_PER_M * Q;
        let start = GridPoint::new(a.x + (d[0] / l * back).round() as i64, a.y + (d[1] / l * back).round() as i64);
        let mut longer = vec![start];
        longer.extend_from_slice(&steps);
        let again = wet_runs(&longer, &water, &budget()).map_err(|e| failed(&e))?;
        if again.runs.first().is_none_or(|r| r.enter.is_none()) {
            return Err(refused("This pier starts out in the water: start it on the shore, or within 5 metres of it."));
        }
        (steps, runs, length) = (longer, again.runs, again.length);
    }
    check()?;
    let [run] = runs.as_slice() else {
        return Err(refused("This pier comes ashore again: a street across the water gets its bridge by itself."));
    };
    if run.leave.is_some() {
        return Err(refused("This pier comes ashore again: a street across the water gets its bridge by itself."));
    }
    let w = width * MU_PER_M;
    let from = (run.from - w * Q).max(0.0);
    let mut area = strip(&steps, from, length, Mu(w), &limits, &budget()).map_err(|e| failed(&e))?;
    if head > 0.0 {
        let (Some(&end), Some(&before)) = (steps.last(), steps.iter().rev().find(|&&p| p != steps[steps.len() - 1])) else {
            return Ok((area, (length - run.from) / Q / MU_PER_M));
        };
        let d = [(end.x - before.x) as f64, (end.y - before.y) as f64];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let half = head * MU_PER_M * Q / 2.0;
        let n = [-d[1] / l * half, d[0] / l * half];
        let across = [
            GridPoint::new(end.x + n[0].round() as i64, end.y + n[1].round() as i64),
            GridPoint::new(end.x - n[0].round() as i64, end.y - n[1].round() as i64),
        ];
        let bar = strip(&across, 0.0, f64::INFINITY, Mu(w), &limits, &budget()).map_err(|e| failed(&e))?;
        check()?;
        area = boolean(&area, &bar, BoolOp::Union, &limits, &budget().boolean).map_err(|e| failed(&e))?;
    }
    Ok((area, (length - run.from) / Q / MU_PER_M))
}

fn run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<BuildPier>(params)?;
    let map = tx.map()?;
    let layer = target_layer(map, CoreKind::CityWater, p.layer)?;
    let mut steps = p.steps.iter().map(|&q| grid(map, q)).collect::<Result<Vec<_>, _>>()?;
    steps.dedup();
    if steps.len() < 2 {
        return Err(fantasymapcraft_engine::invalid!("steps", "must have 2 different points"));
    }
    let (area, metres) = pier(map, &steps, p.width(), p.head.unwrap_or(0.0), tx.cancel())?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let name = p.name.unwrap_or_else(|| "Pier".to_owned());
    let object = tx.allocate()?;
    let surface = Surface::new(SurfaceKind::Quay, area);
    tx.apply(Patch::ObjectInsert { core: CoreKind::CityWater, layer: Some(layer), id: object, content: ObjectContent::new(name, Payload::Surface(surface)) })?;
    tx.report_id("object", object)?;
    let metres = (metres * 10.0).round() / 10.0;
    Ok(Outcome::value(json!({ "out_m": metres, "core": CoreKind::CityWater.id() })))
}
