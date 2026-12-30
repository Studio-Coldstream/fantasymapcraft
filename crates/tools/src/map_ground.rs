//! `map.set_ground` (R6 C10, D256): what covers a City map's open ground, or the stone a Battle map's rooms are cut from
//! (D263 6a) or the grass it lies on outdoors (D338), under everything drawn on it. A setting of the map, not an object: there is nothing to select or move by accident, and
//! houses stand on it.

use fantasymapcraft_base::Message;
use fantasymapcraft_doc::{GroundCover, Map, MapKind};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "map.set_ground",
    title: "Set the ground",
    summary: "Covers a City map's open ground in grass, or a Battle map's in the look's stone (the rock its rooms are cut from) or in grass (a map outdoors), or leaves it bare. Stone is for Battle maps alone. What is drawn lies on it, and ground erased shows it again.",
    beginner: "Choose grass or bare paper round the town, or stone, grass or nothing under a Battle map.",
    area: Area::Map,
    modes: ModeSet::CITY.union(ModeSet::BATTLE),
    effects: Effects::EDITS,
    params: Params::of::<SetGround>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run,
}];

/// What covers the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cover {
    /// A City map's, and a Battle map's outdoors.
    Grass,
    /// A Battle map's: the look's stone.
    Stone,
    /// The paper itself.
    Bare,
}

/// `map.set_ground`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetGround {
    /// Ground cover: grass, stone or bare paper; limited to the map kinds described by each value.
    pub cover: Cover,
}

impl ParamType for SetGround {
    fn check(&self) -> Result<(), ToolError> {
        Ok(())
    }
}

fn deps(_: &Value, _: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(Keys::of([Key::Settings]), 0)
}

fn run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetGround>(params)?;
    let map = tx.map()?;
    let cover = match (p.cover, map.kind()) {
        (Cover::Grass, MapKind::City | MapKind::Battle) => Some(GroundCover::Grass),
        (Cover::Stone, MapKind::Battle) => Some(GroundCover::Stone),
        (Cover::Bare, _) => None,
        (Cover::Grass, _) => return Err(fantasymapcraft_engine::invalid!("cover", "grass is for City and Battle maps")),
        (Cover::Stone, _) => return Err(fantasymapcraft_engine::invalid!("cover", "stone is for Battle maps; give `bare`, or `grass` on a City map")),
    };
    let mut settings = map.settings().clone();
    // One of ours was chosen: what a pack drew in its place goes.
    let changed = settings.ground != cover || settings.ground_drawn_as.is_some();
    if changed {
        settings.ground = cover;
        settings.ground_drawn_as = None;
        tx.apply(Patch::Settings { settings })?;
    }
    let mut out = Outcome::value(
        json!({ "cover": match cover { Some(GroundCover::Grass) => "grass", Some(GroundCover::Stone) => "stone", None => "bare" }, "changed": changed }),
    );
    if !changed {
        out.notices.push(Message::new("The ground is that already."));
    }
    Ok(out)
}
