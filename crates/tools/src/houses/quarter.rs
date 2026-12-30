//! `houses.quarter` (R6 C7, HP-09): a part of a town that fills itself (`doc::Quarter`): its ground, and how
//! the houses, the buildings behind them and the trees in it stand.
//!
//! The command stores the quarter and nothing else. What fills it follows as the edit commits
//! ([`super::adapt`]), as a street's rows do: houses along every side of a street that looks onto the
//! quarter and has no row of its own, back buildings in the yards behind, trees in what is left.
//!
//! **The roof colour** is the quarter's own style override of the role [`ROOF`], which its houses and
//! back buildings are given as theirs. Drawings without tiles (slate) have nothing it could colour. A building whose
//! colours are neither the quarter's nor none was recoloured by hand and keeps them; one whose colours were reset takes the
//! quarter's again.

use fantasymapcraft_base::{Message, Seed};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_doc::{
    BackBuildings, CoreKind, HouseStyle, Map, MixItem, ObjectContent, Payload, Quarter, QuarterTrees, RefId, StyleOverrides, SymbolChoice,
};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_pack::{Colour, Role};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Settings, check_kinds, range, share, town, unlocked_home, usual, usual_mix, walled};
use crate::line::{Point, check_name, failed, lit};
use crate::object::id;
use crate::route::{Curve, MU_PER_M};
use crate::scatter::{MixParam, mix_of};
use crate::surface::{check_outline, outlined};

/// The colour role of a tiled roof.
pub const ROOF: Role = Role::RoofTile;

pub(super) const SPEC: ToolSpec = ToolSpec {
    id: "houses.quarter",
    title: "Fill a quarter",
    summary: "Draws a part of a town that fills itself, or changes one: houses along its streets, in the blocks that streets and walls enclose, smaller buildings in the yards behind them, and trees. A setting left out of a change stays as it is; the defaults are a new quarter's. What stands there follows when streets, water or the quarter change. Streets with rows of their own keep them.",
    beginner: "Fill a part of the town with houses.",
    area: Area::Houses,
    modes: ModeSet::CITY,
    effects: Effects::EDITS,
    params: Params::of::<FillQuarter>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: quarter_deps,
    run: fill,
};

/// `houses.quarter`'s parameters. A setting left out stays as it is in a quarter that is there.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FillQuarter {
    /// The quarter to change; a new one is drawn when left out.
    #[serde(default)]
    pub quarter: Option<u64>,
    /// Its ground: 3 to 4000 points in map units, the last joined to the first. A new quarter needs it. It
    /// need not follow the streets: a house belongs to it when the house's middle lies in it.
    #[serde(default)]
    pub outline: Option<Vec<Point>>,
    /// `straight` (the one when left out) joins the points with straight edges, `smooth` with a curve through them.
    #[serde(default)]
    pub curve: Option<Curve>,
    /// At most 256 bytes; `Quarter` when left out of a new one.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The kinds of house, at most 16: for a new quarter, the map's small, medium and large houses.
    #[serde(default)]
    pub mix: Option<Vec<MixParam>>,
    /// The share of places along the streets that hold a house, 0 to 1; 0.9 for a new quarter. Raising it only adds houses.
    #[serde(default)]
    pub density: Option<f64>,
    /// How much neighbours differ in kind and size, 0 to 1; 0.8 for a new quarter.
    #[serde(default)]
    pub variety: Option<f64>,
    /// The share of houses that stand back behind a front yard, 0 to 1; 0.15 for a new quarter.
    #[serde(default)]
    pub yards: Option<f64>,
    /// How deep a front yard is, at the least and at the most, in map units, 0 to 1024; the equivalent of 3 to 8 metres for a new quarter.
    #[serde(default)]
    pub yard_depth: Option<[f64; 2]>,
    /// The least and the greatest gap between neighbours, in map units, 0 to 1024; most are near the least.
    #[serde(default)]
    pub gap: Option<[f64; 2]>,
    /// From the street's edge to the fronts, in map units, 0 to 1024.
    #[serde(default)]
    pub set_back: Option<f64>,
    /// How much farther back than that a front may stand, in map units, 0 to 1024.
    #[serde(default)]
    pub stagger: Option<f64>,
    /// Whether the houses stand wall to wall, as a terrace: each on ground as wide as its walls, its shadow falling on its
    /// neighbour, and the fronts on one line (stagger does not apply). With a gap of 0 the walls touch. Left out of a new
    /// quarter: on in the town's core (a quarter at least half inside a closed town wall that does not cross itself), off
    /// elsewhere; an existing quarter keeps its own.
    #[serde(default)]
    pub terraced: Option<bool>,
    /// How full of smaller buildings the yards behind the houses are, 0 (none) to 1; 0.5 for a new quarter. Raising it only adds some.
    #[serde(default)]
    pub backs: Option<f64>,
    /// The kinds of building behind the houses, at most 16: small houses for a new quarter. One wider than the house before it is not used there.
    #[serde(default)]
    pub back_mix: Option<Vec<MixParam>>,
    /// How deep the yard before one of them is, at the least and at the most, in map units, 0 to 1024; the equivalent of 1 to 6 metres for a new quarter.
    #[serde(default)]
    pub back_yard: Option<[f64; 2]>,
    /// The share of open places in the blocks that hold a tree, 0 (none) to 1; 0.3 for a new quarter. Raising it only adds trees.
    #[serde(default)]
    pub trees: Option<f64>,
    /// The colour of tiled roofs here, `#rrggbb`; `look` gives them the look's own again.
    #[serde(default)]
    pub roof: Option<String>,
    /// What every draw comes from: another seed gives other houses. A new one when left out of a new quarter.
    #[serde(default)]
    pub seed: Option<u64>,
}

/// What `roof` asks for.
enum Roof {
    Look,
    Painted([u8; 4]),
}

impl FillQuarter {
    fn settings(&self) -> Settings<'_> {
        Settings {
            mix: self.mix.as_ref(),
            density: self.density,
            variety: self.variety,
            yards: self.yards,
            yard_depth: self.yard_depth,
            gap: self.gap,
            set_back: self.set_back,
            stagger: self.stagger,
            terraced: self.terraced,
        }
    }

    fn roof(&self) -> Result<Option<Roof>, ToolError> {
        let of = |r: &String| match r.as_str() {
            "look" => Ok(Roof::Look),
            c => Colour::parse(c).map(|c| Roof::Painted(c.0)).map_err(|_| fantasymapcraft_engine::invalid!("roof", "must be #rrggbb, or look")),
        };
        self.roof.as_ref().map(of).transpose()
    }
}

impl ParamType for FillQuarter {
    fn check(&self) -> Result<(), ToolError> {
        self.quarter.map(id).transpose()?;
        match &self.outline {
            Some(outline) => check_outline(outline, &[])?,
            None if self.quarter.is_none() => return Err(fantasymapcraft_engine::invalid!("outline", "must be given for a new quarter")),
            None => {}
        }
        check_name(self.name.as_deref(), false)?;
        self.settings().check()?;
        check_kinds("back_mix", self.back_mix.as_ref())?;
        if !share(self.backs) {
            return Err(fantasymapcraft_engine::invalid!("backs", "must be 0 to 1"));
        }
        if !range(self.back_yard) {
            return Err(fantasymapcraft_engine::invalid!("back_yard", "must be two lengths from 0 to 1024, the least first"));
        }
        if !share(self.trees) {
            return Err(fantasymapcraft_engine::invalid!("trees", "must be 0 to 1"));
        }
        self.roof().map(|_| ())
    }
}

fn quarter_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let there = p.get("quarter").and_then(Value::as_u64).and_then(|raw| id(raw).ok()).map(Key::Object);
    let edits = ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::CityBuildings)].into_iter().chain(there)), 1);
    // A new quarter whose `terraced` is left out reads the town's walls, wherever they are (D262):
    // a change to any of them before it is committed works it out again.
    let infers = p.get("quarter").is_none_or(Value::is_null) && p.get("terraced").is_none_or(Value::is_null);
    let set = if infers { ReadWriteSet { reads: Keys::whole_map(), ..edits } } else { edits };
    crate::take::naming(set, map, super::packs_in(p.get("mix")).chain(super::packs_in(p.get("back_mix"))))
}

fn one(slot: &str) -> Result<Vec<MixItem>, ToolError> {
    let slot = RefId::new(slot).map_err(|e| failed(&e))?;
    Ok(vec![MixItem { symbol: SymbolChoice::Slot { slot, variant_seed: Seed(0) }, weight: 1, style: Default::default() }])
}

/// Whether a quarter of `area` on `map` is in the town's core (D262): at least half of it inside a closed town wall, the
/// old town a wall goes round ([`walled`]). A town without a closed wall has no core.
fn in_core(map: &Map, area: &MultiPolygon, cancel: &CancelToken) -> Result<bool, ToolError> {
    let walls = map.objects().iter().filter_map(|object| match object.payload() {
        Payload::Wall(wall) if wall.closed => Some(wall.steps.as_slice()),
        _ => None,
    });
    walled::in_core(area, walls, &map.meta().limits, &mut walled::Allowance::new(walled::MAX_CORE_WORK, cancel))
}

/// The unlocked quarter `raw` names, with its content.
fn quarter_of(map: &Map, raw: u64) -> Result<(fantasymapcraft_base::ObjectId, ObjectContent, Quarter), ToolError> {
    let quarter = id(raw)?;
    let named = |text| ToolError::Failed(Message::new(text).with("id", lit(raw.to_string())));
    let object = map.object(quarter).ok_or_else(|| named("Object {id} does not exist."))?;
    let Payload::Quarter(q) = object.payload() else { return Err(named("Object {id} is not a quarter.")) };
    if let Some(refused) = crate::object_edit::lock_on(map, quarter) {
        return Err(refused);
    }
    Ok((quarter, object.content().clone(), q.clone()))
}

fn fill(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<FillQuarter>(params)?;
    let map = tx.map()?;
    let layer = unlocked_home(map)?;
    let there = p.quarter.map(|raw| quarter_of(map, raw)).transpose()?;
    let drawn = p.seed.map_or_else(|| tx.transaction_seed(), |s| Ok(Seed(s)))?;
    // A quarter goes on with what it has.
    let held: Vec<MixItem> = there.iter().flat_map(|(_, _, q)| q.style.mix.iter().chain(&q.backs.mix).chain(&q.trees.mix)).cloned().collect();
    let stored = |m: &Option<Vec<MixParam>>| m.as_ref().map(|m| mix_of(map, tx.loaded(), m, Seed(0), &held)).transpose();
    let (mix, back_mix) = (stored(&p.mix)?, stored(&p.back_mix)?);
    let area = p.outline.as_ref().map(|o| outlined(map, o, &[], p.curve)).transpose()?;
    let (content, was) = match &there {
        Some((_, content, q)) => (content.clone(), q.clone()),
        None => {
            let area = area.clone().ok_or(fantasymapcraft_engine::invalid!("outline", "must be given for a new quarter"))?;
            let backs = BackBuildings { mix: one("town.house.small")?, yard_mu: [1.0 * MU_PER_M, 6.0 * MU_PER_M], full: 0.5 };
            let trees = QuarterTrees { mix: one("town.tree")?, share: 0.3 };
            // D262: the town's core is terraced unless asked otherwise; asked, the core is not looked for.
            let terraced = match p.terraced {
                Some(terraced) => terraced,
                None => in_core(map, &area, tx.cancel())?,
            };
            let style = HouseStyle { terraced, ..usual(usual_mix()?, drawn) };
            let q = Quarter { area, style, backs, trees };
            (ObjectContent::new("Quarter", Payload::Quarter(q.clone())), q)
        }
    };
    let seed = if p.seed.is_some() { drawn } else { was.style.seed };
    let now = Quarter {
        area: area.unwrap_or(was.area),
        style: p.settings().applied(was.style, mix.as_ref(), seed),
        backs: BackBuildings {
            mix: back_mix.unwrap_or(was.backs.mix),
            yard_mu: p.back_yard.unwrap_or(was.backs.yard_mu),
            full: p.backs.unwrap_or(was.backs.full),
        },
        trees: QuarterTrees { share: p.trees.unwrap_or(was.trees.share), ..was.trees },
    };
    // Refused here by name, so a quarter is never stored that no pack can fill.
    town::check_mix(map, tx.packs(), &town::drawn_in(&now))?;
    let key = RefId::new(ROOF.as_str()).map_err(|e| failed(&e))?;
    let style: StyleOverrides = match p.roof()? {
        None => content.style.clone(),
        Some(Roof::Look) => content.style.without_colour(&key),
        Some(Roof::Painted(rgba)) => content.style.with_colour(key, rgba).map_err(|e| failed(&e))?,
    };
    let name = p.name.clone().unwrap_or_else(|| content.name.clone());
    let now = ObjectContent { name, style, payload: Payload::Quarter(now), ..content };
    let mut changed = true;
    let raw = match there {
        Some((quarter, was, _)) => {
            changed = now != was;
            // Its buildings that wear its colours wear the new ones; one recoloured by hand keeps its own.
            let recoloured = if now.style == was.style { Vec::new() } else { town::wearing(map, quarter, &was.style) };
            let look = now.style.clone();
            if changed {
                tx.apply(Patch::ObjectReplace { id: quarter, content: now })?;
            }
            for id in recoloured {
                tx.apply(Patch::ObjectStyle { id, style: look.clone() })?;
            }
            quarter.raw()
        }
        None => {
            let quarter = tx.allocate()?;
            tx.apply(Patch::ObjectInsert { core: CoreKind::CityBuildings, layer: Some(layer), id: quarter, content: now })?;
            tx.report_id("object", quarter)?;
            quarter.raw()
        }
    };
    for mix in [&p.mix, &p.back_mix].into_iter().flatten() {
        crate::take::list_packs(tx, crate::scatter::packs_named(mix))?;
    }
    tx.report_seed(seed)?;
    Ok(Outcome::value(json!({ "quarter": raw, "changed": changed })))
}
