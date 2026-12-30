//! `route.restyle`: how wide several rivers and roads are, the class of the roads among them, the banks of the rivers among them and the bridges of the roads, in one
//! undo step. Each line is changed as `river.edit` or `route.edit` changes it, so what one of them refuses, the whole command
//! refuses, with nothing changed; the road network is read once for all of them and settled once. A setting goes to the lines that have it (banks to rivers, bridges to a World map's roads and
//! trails); one that none of them has is refused, and the answer says to how many each went.

use fantasymapcraft_doc::{LineShape, Map, MapKind, Payload, RouteClass};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, ReadWriteSet, ToolError, Tx};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::junction::network_keys;
use crate::line::line_keys;
use crate::river::{self, Bank, NamedBank};
use crate::route::{self, BridgeSize, NamedBridge};

/// The most lines one call changes.
pub const MAX_LINES: usize = 1024;
/// The widths a line may be given, in percent of what is usual.
const PERCENT: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "route.restyle",
    title: "Restyle rivers and roads",
    summary: "Changes the width of one or several rivers, roads, trails and sea routes, in percent of what is usual for each on the map, the class of the roads, trails, sea routes and streets among them, whether the rivers among them are one width all along, the width of their banks, and the size of the bridges the roads among them make by themselves, in one undo step. Each setting goes to the lines that have it; the answer says to how many.",
    beginner: "Make several rivers and roads wider or narrower at once.",
    area: Area::Route,
    modes: ModeSet::WORLD.union(ModeSet::CITY),
    effects: Effects::EDITS,
    params: Params::of::<RestyleLines>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps,
    run,
}];

/// `route.restyle`'s parameters: at least one change.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestyleLines {
    /// 1 to 1024 rivers, roads, trails, sea routes and streets.
    pub ids: Vec<u64>,
    /// How wide each is, in percent of the usual width of its kind on this map, 1 to 10000: 100 as it is drawn when no width is
    /// given. A river's is that of its mouth.
    #[serde(default)]
    pub width: Option<f64>,
    /// The class the roads, trails, sea routes and streets take, as route.edit's; a width given with it is of the new class.
    #[serde(default)]
    pub class: Option<route::Class>,
    /// Whether the rivers are as wide all along as at their mouth, or widen towards it.
    #[serde(default)]
    pub even: Option<bool>,
    /// How wide the rivers' banks are drawn, as river.edit's `preset.bank`: map units, 0 for none, or `look`.
    #[serde(default)]
    pub bank: Option<Bank>,
    /// How large the bridges are that the roads and trails of a World map make by themselves, as route.edit's: 0.25 to 8 times
    /// as made, `none` or `usual`.
    #[serde(default)]
    pub bridges: Option<BridgeSize>,
}

impl RestyleLines {
    /// What `river.edit` is given for one of the rivers, as it is drawn `usual` map units wide at its mouth and narrowing by `taper`;
    /// none for nothing.
    fn river(&self, usual: f64, taper: f64) -> Option<Value> {
        let mut preset = serde_json::Map::new();
        if let Some(width) = self.width {
            preset.insert("mouth_width".to_owned(), json!(usual * width / 100.0));
        }
        if let Some(even) = self.even {
            preset.insert("taper".to_owned(), json!(if even { river::EVEN } else { taper }));
        }
        match self.bank {
            Some(Bank::Width(w)) => drop(preset.insert("bank".to_owned(), json!(w))),
            Some(Bank::Named(NamedBank::Look)) => drop(preset.insert("bank".to_owned(), json!("look"))),
            None => {}
        }
        (!preset.is_empty()).then(|| json!({ "preset": preset }))
    }

    /// What `route.edit` is given for one of the routes, usually `usual` map units wide, that makes bridges or not.
    fn route(&self, usual: f64, bridged: bool) -> Option<Value> {
        let mut out = serde_json::Map::new();
        if let Some(class) = self.class {
            out.insert("class".to_owned(), json!(class));
        }
        if let Some(width) = self.width {
            out.insert("width".to_owned(), json!(usual * width / 100.0));
        }
        if let Some(size) = self.bridges.filter(|_| bridged) {
            let size = match size {
                BridgeSize::Times(times) => json!(times),
                BridgeSize::Named(NamedBridge::None) => json!("none"),
                BridgeSize::Named(NamedBridge::Usual) => json!("usual"),
            };
            out.insert("bridges".to_owned(), json!([{ "size": size }]));
        }
        (!out.is_empty()).then_some(Value::Object(out))
    }
}

impl ParamType for RestyleLines {
    fn check(&self) -> Result<(), ToolError> {
        if !(1..=MAX_LINES).contains(&self.ids.len()) {
            return Err(fantasymapcraft_engine::invalid!("ids", "must name 1 to 1024 rivers and roads"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for &raw in &self.ids {
            crate::object::id(raw)?;
            if !seen.insert(raw) {
                return Err(fantasymapcraft_engine::invalid!("ids", "must name each river or road once"));
            }
        }
        if self.width.is_some_and(|w| !(w.is_finite() && PERCENT.contains(&w))) {
            return Err(fantasymapcraft_engine::invalid!("width", "must be from 1 to 10000 percent of the usual width"));
        }
        river::check_bank(self.bank)?;
        self.bridges.map_or(Ok(()), route::check_bridge_size)?;
        if self.width.is_none() && self.class.is_none() && self.even.is_none() && self.bank.is_none() && self.bridges.is_none() {
            return Err(fantasymapcraft_engine::invalid!("width", "or another change must be given"));
        }
        Ok(())
    }
}

/// What a line of the map is, for this command.
enum Of {
    River { usual: f64, taper: f64 },
    Route { usual: f64, bridged: bool },
}

/// Whether the roads of `class` on a map of `kind` make bridges by themselves.
pub fn makes_bridges(kind: MapKind, class: RouteClass) -> bool {
    kind == MapKind::World && matches!(class, RouteClass::Road | RouteClass::Trail)
}

/// What the line `raw` of `map` is, once its route has the class `new`, if one is given.
fn of(map: &Map, raw: u64, new: Option<RouteClass>) -> Result<Of, ToolError> {
    let object = map.object(crate::object::id(raw)?).ok_or(fantasymapcraft_engine::invalid!("ids", "names an object the map does not have"))?;
    match object.payload() {
        Payload::Line(line) => Ok(match &line.shape {
            LineShape::River { .. } => Of::River { usual: river::usual_width(map), taper: river::usual_taper(map, line) },
            LineShape::Route { class, .. } => {
                let class = new.unwrap_or(*class);
                Of::Route { usual: route::usual_width(map, class), bridged: makes_bridges(map.kind(), class) }
            }
        }),
        _ => Err(fantasymapcraft_engine::invalid!("ids", "must name rivers and roads alone")),
    }
}

/// The calls of `p` on `map`: for each line its command's parameters, a river's first of the pair.
fn calls(map: &Map, p: &RestyleLines) -> Result<Vec<(bool, Value)>, ToolError> {
    let mut out = Vec::with_capacity(p.ids.len());
    for &raw in &p.ids {
        let (river, asked) = match of(map, raw, p.class.map(route::Class::stored))? {
            Of::River { usual, taper } => (true, p.river(usual, taper)),
            Of::Route { usual, bridged } => (false, p.route(usual, bridged)),
        };
        if let Some(mut asked) = asked {
            asked["id"] = json!(raw);
            out.push((river, asked));
        }
    }
    Ok(out)
}

/// The lines; and, where one of them meets a junction, the road network, which is settled with it.
fn deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<RestyleLines>(p) else { return ReadWriteSet::default() };
    let mut set = ReadWriteSet::edits(line_keys(&p.ids, map), 0);
    let meets = |raw: &u64| {
        let object = crate::object::id(*raw).ok().and_then(|id| map?.object(id));
        object.is_some_and(|o| matches!(o.payload(), Payload::Line(l) if !l.junctions.is_empty()))
    };
    if p.ids.iter().any(meets) {
        let keys = network_keys(map);
        set.reads.extend(&keys);
        set.writes.extend(&keys);
    }
    set
}

fn run(tx: &mut Tx<'_>, authority: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<RestyleLines>(params)?;
    let map = tx.map()?.clone();
    let calls = calls(&map, &p)?;
    let count = |has: &dyn Fn(&Of) -> bool| p.ids.iter().filter(|&&raw| of(&map, raw, p.class.map(route::Class::stored)).is_ok_and(|of| has(&of))).count();
    let (rivers, bridged) = (count(&|of| matches!(of, Of::River { .. })), count(&|of| matches!(of, Of::Route { bridged: true, .. })));
    if p.even.is_some() && rivers == 0 {
        return Err(fantasymapcraft_engine::invalid!("even", "is for rivers, and none of these is one"));
    }
    if p.bank.is_some() && rivers == 0 {
        return Err(fantasymapcraft_engine::invalid!("bank", "is for rivers, and none of these is one"));
    }
    if p.class.is_some() && rivers == p.ids.len() {
        return Err(fantasymapcraft_engine::invalid!("class", "is for roads, trails, sea routes and streets, and none of these is one"));
    }
    if p.bridges.is_some() && bridged == 0 {
        return Err(fantasymapcraft_engine::invalid!("bridges", "is for the roads and trails of a World map, and none of these is one"));
    }
    let mut notices = Vec::new();
    let changed: Vec<u64> = calls.iter().filter_map(|(_, asked)| asked["id"].as_u64()).collect();
    let (rivers_asked, routes): (Vec<_>, Vec<_>) = calls.into_iter().partition(|(is_river, _)| *is_river);
    for (_, asked) in &rivers_asked {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        notices.extend(river::edit(tx, authority, asked)?.notices);
    }
    let routes: Vec<Value> = routes.into_iter().map(|(_, asked)| asked).collect();
    if !routes.is_empty() {
        notices.extend(route::edit_all(tx, &routes)?.into_iter().flat_map(|done| done.notices));
    }
    if let Some(size) = p.bridges
        && size.stored() != Some(0.0)
    {
        let roads: Vec<_> =
            p.ids.iter().filter(|&&raw| matches!(of(&map, raw, p.class.map(route::Class::stored)), Ok(Of::Route { bridged: true, .. }))).collect();
        let roads = roads.into_iter().map(|&raw| crate::object::id(raw)).collect::<Result<Vec<_>, _>>()?;
        notices.extend(route::unbridged(tx, &roads)?);
    }
    let mut value = json!({ "restyled": changed });
    if p.width.is_some() {
        value["width"] = json!(p.ids.len());
    }
    if p.class.is_some() {
        value["class"] = json!(p.ids.len() - rivers);
    }
    for (asked, field, n) in [(p.even.is_some(), "even", rivers), (p.bank.is_some(), "bank", rivers), (p.bridges.is_some(), "bridges", bridged)] {
        if asked {
            value[field] = json!(n);
        }
    }
    Ok(Outcome { notices, ..Outcome::value(value) })
}
