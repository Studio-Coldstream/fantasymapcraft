//! `battle.describe` (R7's exit check): the rooms, walls, openings and caves of a Battle map with their ids and places,
//! and what is at a point: what an agent needs to put a door in the wall it means, which the editor finds by a click.

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_doc::{CoreKind, Map, Payload, PlanWall, Surface, SurfaceKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{Point, check_point};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "battle.describe",
    title: "Describe rooms and walls",
    summary: "Gives the rooms, walls, openings and caves of a Battle map with their ids, in map units: each room's floor, size in cells and walls, each wall's ends, length and the rooms beside it, each opening's wall, place along it, kind and state. With a point, also the room it is in and the wall nearest it with how far along that wall it is, as battle.opening takes them.",
    beginner: "List a Battle map's rooms, walls and doors.",
    area: Area::Battle,
    modes: ModeSet::BATTLE,
    effects: Effects::READ_ONLY,
    params: Params::of::<DescribePlan>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: ReadWriteSet::reads_map,
    run: describe,
}];

/// `battle.describe`'s parameters.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DescribePlan {
    /// A point in map units to say what is at.
    #[serde(default)]
    pub at: Option<Point>,
}

impl ParamType for DescribePlan {
    fn check(&self) -> Result<(), ToolError> {
        self.at.map_or(Ok(()), |p| check_point("at", p))
    }
}

fn describe(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DescribePlan>(params)?;
    let map = tx.map()?;
    let q = QUANTA_PER_MU as f64;
    let mut value = json!({ "cell": map.cell_side() as f64 / q, "rooms": [], "walls": [], "openings": [], "caves": caves(map) });
    let plan = crate::rooms::plan_object(map).and_then(|id| match map.object(id)?.payload() {
        Payload::WallPlan(plan) => Some(plan),
        _ => None,
    });
    let seen = crate::rooms::seen(map).unwrap_or_default();
    if let Some(plan) = plan {
        let sub = plan.sub_quanta() as f64 / q;
        let mu = |p: GridPoint| [p.x as f64 * sub, p.y as f64 * sub];
        let rooms = plan.rooms.iter().map(|r| {
            // A wall with the room on both its sides stands inside it.
            let round: Vec<&PlanWall> = plan.walls.iter().filter(|w| (w.left == Some(r.id)) != (w.right == Some(r.id))).collect();
            let inner: Vec<u64> = plan.walls.iter().filter(|w| w.left == Some(r.id) && w.right == Some(r.id)).map(|w| w.id).collect();
            let twice: i128 = round
                .iter()
                .map(|w| {
                    let by = i128::from(w.a.x) * i128::from(w.b.y) - i128::from(w.b.x) * i128::from(w.a.y);
                    if w.left == Some(r.id) { by } else { -by }
                })
                .sum();
            let ends = || round.iter().flat_map(|w| [mu(w.a), mu(w.b)]);
            let (least, most) = ends()
                .fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
            let subs = fantasymapcraft_battle::SUB as f64;
            json!({
                "room": r.id, "floor": r.floor, "cells": twice.unsigned_abs() as f64 / (2.0 * subs * subs), "bounds": [least, most],
                "walls": round.iter().map(|w| w.id).collect::<Vec<_>>(), "walls_inside": inner,
            })
        });
        value["rooms"] = rooms.collect();
        let walls = plan.walls.iter().zip(&seen.walls).map(|(w, s)| {
            json!({
                "wall": w.id, "line": [s.a, s.b], "length": s.length(), "material": w.material, "blocks": w.blocks, "freestanding": w.free,
                "rooms": w.left.into_iter().chain(w.right.filter(|r| Some(*r) != w.left)).collect::<Vec<_>>(),
            })
        });
        value["walls"] = walls.collect();
        let openings = seen.openings.iter().map(
            |o| json!({ "opening": o.id, "wall": o.wall, "at": o.at, "width": o.width, "kind": o.kind, "state": o.state, "toward": seen.before(o.id, false) }),
        );
        value["openings"] = openings.collect();
    }
    if let Some(p) = p.at {
        let near = seen.wall_near(p, f64::INFINITY).map(|(w, along)| json!({ "wall": w.id, "along": along, "away": w.along(p).1.sqrt() }));
        value["here"] = json!({ "room": seen.room_at(p), "nearest_wall": near });
    }
    Ok(Outcome::value(value))
}

/// The map's caves, in the order they are drawn.
fn caves(map: &Map) -> Value {
    let objects = map.layer(CoreKind::BattleGround).into_iter().flat_map(|c| c.nodes.iter()).flat_map(|n| n.objects().iter());
    let caves = objects.filter_map(|&id| {
        let object = map.object(id)?;
        let Payload::Surface(Surface { kind: SurfaceKind::Cave, area, .. }) = object.payload() else { return None };
        let mu = |p: GridPoint| p.to_mu();
        let bounds = area.bounds().map(|b| [mu(b.min()), mu(b.max())].map(|(x, y)| [x.0, y.0]));
        Some(json!({ "object": id.raw(), "name": object.name(), "bounds": bounds }))
    });
    caves.collect()
}
