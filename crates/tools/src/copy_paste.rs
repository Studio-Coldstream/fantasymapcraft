//! `object.copy` and `object.paste`: objects taken out of a map as an *arrangement*, data of its own, and placed from it
//! in the same map or another (N-S-35, N-B-08).
//!
//! **An arrangement** ([`Arrangement`]) holds the objects' contents, bottom first, each with the core layer it was in, placed
//! round their middle; where that middle was and how large they lie are beside it. It names no object of the map it came from:
//! a province names its realm, and a label what its pointer line runs to, by their place in the arrangement, or nothing when
//! that was not copied. So it can be kept, and placed when that map is long gone.
//!
//! **What copies** is what `object.duplicate` copies ([`crate::object_edit::copy_of`]), by the same rules: a fill's symbol
//! becomes one placed by hand, a line's joins are left. What cannot be copied is left out and named; only a copy of nothing at
//! all is refused.
//!
//! **Pasting reads it as a stranger's.** Every content is checked as a stored one is, passed through the same copying rules
//! (so none comes with an owner, a join or a finished wall of another map), and its symbols must be ones this map can draw.
//! A name whose text style this map's look has not takes the look's first, which is said.
//! It goes into the layer new content goes into, or one named for it, in the core layer it came from, so a map takes arrangements of maps of its
//! own kind. On a Battle map the middle is kept on a cell's corner at both ends, so what stood on the grid does again.
//! All of it is placed or none, as one undo step.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Arg, Explain, Message, ObjectId, units::Mu};
use fantasymapcraft_doc::layer::MAX_NAME;
use fantasymapcraft_doc::{CoreKind, LabelAnchor, LayerId, Map, MapKind, NodeKind, Object, ObjectContent, Payload, RefId, SymbolChoice};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, EditCost, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::battle::{Snap, snapped};
use crate::label::{styles, text_style};
use crate::line::Point;
use crate::object::{MAX_IDS, id, ids, is_tombstone};
use crate::object_edit::{Said, copy_of, one_a_map, places};
use crate::realm::depth;
use crate::symbol::{check_choice, mode_of};
use crate::transform::within;

/// Said of an arrangement whose rivers or roads met something.
pub const UNJOINED: &str = "The copies of rivers and roads meet nothing at their ends: their joins and junctions were not copied.";

/// The version of [`Arrangement`] written and read.
pub const VERSION: u32 = 1;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "object.copy",
        title: "Copy objects",
        summary: "Returns objects as an arrangement: data that object.paste places in this map or another of the same kind, also after this map is closed. What object.duplicate copies is copied; the rest is left out and named.",
        beginner: "Take a copy of objects to place in another map.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<Copy>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: copy,
    },
    ToolSpec {
        id: "object.paste",
        title: "Paste objects",
        summary: "Places an arrangement from object.copy with its middle at a point, in one undo step, returning the new ids. Each object goes on top of the layer new content goes into, or of the one of `layers` there, in the core layer it came from. Refused as a whole for a map of another kind, a locked layer, a symbol this map has no pack for, or a place outside the map's limits.",
        beginner: "Place copied objects on this map.",
        area: Area::Object,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Paste>(),
        limits: ParamLimits { max_bytes: 4 << 20, max_depth: 24 },
        status: Status::Ready,
        deps: paste_deps,
        run: paste,
    },
];

/// `object.copy`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Copy {
    /// 1 to 1024 objects.
    pub ids: Vec<u64>,
}

impl ParamType for Copy {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)
    }
}

/// One object of an [`Arrangement`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Thing {
    /// The core layer it was in.
    pub core: String,
    /// The object as a map stores it, placed round the arrangement's middle.
    pub content: Value,
}

/// Objects taken out of a map (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arrangement {
    /// 1.
    pub version: u32,
    /// The kind of map it came from, and goes into: `world`, `city` or `battle`.
    pub map: String,
    /// Where its middle was, in map units.
    pub at: Point,
    /// How wide and high its points lie, in map units.
    pub size: Point,
    /// A Battle map's cell, in map units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<f64>,
    /// 1 to 1024 objects, bottom first.
    pub things: Vec<Thing>,
}

/// `object.paste`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Paste {
    /// What object.copy returned as `arrangement`.
    pub arrangement: Arrangement,
    /// Where its middle goes, `[x, y]` in map units; where it was when left out.
    #[serde(default)]
    pub at: Option<Point>,
    /// User layers to place into, at most one in each core layer; where none is named, the one new content goes into.
    #[serde(default)]
    #[schemars(length(max = MAX_LAYERS))]
    pub layers: Vec<u64>,
}

/// The most core layers a map has, and more.
const MAX_LAYERS: usize = 16;

impl ParamType for Paste {
    fn check(&self) -> Result<(), ToolError> {
        let a = &self.arrangement;
        if a.version != VERSION {
            return Err(ToolError::Failed(
                Message::new("This arrangement is of version {version}, which this version of the app cannot read.").with("version", i64::from(a.version)),
            ));
        }
        if !(1..=MAX_IDS).contains(&a.things.len()) {
            return Err(fantasymapcraft_engine::invalid!("arrangement", "must have 1 to 1024 things"));
        }
        if self.layers.len() > MAX_LAYERS {
            return Err(fantasymapcraft_engine::invalid!("layers", "must be at most 16"));
        }
        if !self.to().iter().all(|&v| within(v)) {
            return Err(fantasymapcraft_engine::invalid!("at", "must be finite and within the widest map"));
        }
        Ok(())
    }
}

impl Paste {
    fn to(&self) -> Point {
        self.at.unwrap_or(self.arrangement.at)
    }
}

/// The points that say where an object lies.
fn points(payload: &Payload) -> Vec<GridPoint> {
    let region = |r: &MultiPolygon| r.bounds().map(|b| vec![b.min(), b.max()]).unwrap_or_default();
    match payload {
        Payload::Instance { xform, .. } => vec![xform.point()],
        Payload::Line(l) => l.steps.clone(),
        Payload::Label(l) => match &l.anchor {
            LabelAnchor::Point(p) => vec![*p],
            LabelAnchor::Curve(c) => c.clone(),
        },
        Payload::Realm(r) => region(&r.intent),
        Payload::Biome(b) => region(&b.area),
        Payload::Surface(s) => region(&s.area),
        Payload::Quarter(q) => region(&q.area),
        Payload::Wall(w) => w.steps.clone(),
        _ => Vec::new(),
    }
}

/// `p` on a cell's corner of a Battle map, itself on another.
fn on_grid(map: &Map, p: GridPoint) -> GridPoint {
    snapped(map, p, if map.kind() == MapKind::Battle { Snap::Corner } else { Snap::Off })
}

/// A Battle map's cell, in map units.
fn cell(map: &Map) -> Option<f64> {
    (map.kind() == MapKind::Battle).then(|| GridPoint::new(map.cell_side(), 0).to_mu().0.0)
}

/// Refuses provinces that no realm command would make: of what is not a realm, of each other in a ring, or nested deeper than
/// they may be. The arrangement's own references are read, before they become the map's.
fn check_provinces(things: &[(CoreKind, ObjectContent)]) -> Result<(), ToolError> {
    let payload = |id: ObjectId| usize::try_from(id.raw()).ok().and_then(|i| things.get(i.checked_sub(1)?)).map(|t| &t.1.payload);
    let parent = |id: ObjectId| match payload(id) {
        // One it does not hold is dropped.
        Some(Payload::Realm(r)) => r.parent.filter(|&p| payload(p).is_some()),
        _ => None,
    };
    for n in 0..things.len() {
        let place = id(n as u64 + 1)?;
        if parent(place).and_then(payload).is_some_and(|p| !matches!(p, Payload::Realm(_))) {
            return Err(refused(n, &ToolError::Failed(Message::new("It is a province of something that is not a realm."))));
        }
        if depth(&parent, place).is_none() {
            return Err(refused(n, &ToolError::Failed(Message::new("Its provinces are nested too deeply, or in a ring."))));
        }
    }
    Ok(())
}

/// The objects `content` names, by `of`: a province's realm and what a label's pointer line runs to.
fn relink(payload: &mut Payload, of: impl Fn(ObjectId) -> Option<ObjectId>) {
    match payload {
        Payload::Realm(r) => r.parent = r.parent.and_then(of),
        Payload::Label(l) => l.leader = l.leader.and_then(of),
        _ => {}
    }
}

pub(crate) fn copy(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Copy>(params)?;
    let map = tx.map()?;
    let mut found: Vec<_> = places(map, &p.ids)?.into_iter().map(|(id, (order, core, _))| (order, id, core.kind)).collect();
    found.sort_unstable_by_key(|f| f.0);
    // What can be copied, bottom first, and what cannot, with why.
    let mut taken: Vec<(CoreKind, &Object)> = Vec::new();
    let mut left: Vec<(ObjectId, ToolError)> = Vec::new();
    for (_, id, core) in found {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let Some(o) = map.object(id).filter(|o| !is_tombstone(o)) else { continue };
        match one_a_map(id, o.payload()).and_then(|()| copy_of(map, id, o.content(), GridPoint::new(0, 0))) {
            Ok(_) => taken.push((core, o)),
            Err(why) => left.push((id, why)),
        }
    }
    let ends = taken.iter().flat_map(|(_, o)| points(o.payload())).fold(None, |b: Option<(GridPoint, GridPoint)>, p| {
        let (min, max) = b.unwrap_or((p, p));
        Some((GridPoint::new(min.x.min(p.x), min.y.min(p.y)), GridPoint::new(max.x.max(p.x), max.y.max(p.y))))
    });
    let Some((min, max)) = ends else {
        return Err(left.into_iter().next().map_or_else(|| ToolError::Failed(Message::new("None of these objects can be copied.")), |(_, why)| why));
    };
    let middle = on_grid(map, GridPoint::new(min.x + (max.x - min.x) / 2, min.y + (max.y - min.y) / 2));
    let place = |id: ObjectId| taken.iter().position(|(_, o)| o.id() == id).and_then(|i| ObjectId::from_raw(i as u64 + 1));
    let mut things = Vec::with_capacity(taken.len());
    let mut unjoined = 0u64;
    for (core, o) in &taken {
        let (mut content, said) = copy_of(map, o.id(), o.content(), GridPoint::new(-middle.x, -middle.y))?;
        unjoined += u64::from(said == Said::Unjoined);
        relink(&mut content.payload, place);
        let content = serde_json::to_value(&content).map_err(|_| ToolError::Failed(Message::new("The objects could not be written as an arrangement.")))?;
        things.push(Thing { core: core.id().to_owned(), content });
    }
    let mu = |p: GridPoint| {
        let (x, y) = p.to_mu();
        [x.0, y.0]
    };
    let kind = mode_of(map.kind()).id().to_owned();
    let arrangement =
        Arrangement { version: VERSION, map: kind, at: mu(middle), size: mu(GridPoint::new(max.x - min.x, max.y - min.y)), cell: cell(map), things };
    let mut out = Outcome::value(json!({
        "arrangement": arrangement,
        "unjoined": unjoined,
        "copied": taken.iter().map(|(_, o)| o.id().raw()).collect::<Vec<_>>(),
        "left_out": left.iter().map(|(id, _)| id.raw()).collect::<Vec<_>>(),
    }));
    if unjoined > 0 {
        out.notices.push(Message::new(UNJOINED));
    }
    if let Some((_, why)) = left.first() {
        let text = Message::plural("One object was left out: {why}", "{n} objects were left out, the first since: {why}", left.len() as u64);
        out.notices.push(text.with("why", why.message().english()));
    }
    Ok(out)
}

fn paste_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<Paste>(p) else { return ReadWriteSet::default() };
    let cores: BTreeSet<CoreKind> = p.arrangement.things.iter().filter_map(|t| CoreKind::from_id(&t.core)).collect();
    // The cell of a Battle map's grid.
    let made: u32 = cores.iter().map(|&c| fantasymapcraft_engine::tx::core_ids(c)).sum();
    let ids = (p.arrangement.things.len() as u32).saturating_add(made);
    let near = crate::surface::paint::rocks_and_waters(map, cores.iter().copied());
    let mut set = ReadWriteSet::edits(Keys::of(cores.into_iter().map(Key::Core).chain(near.iter().copied())), ids);
    set.reads.insert(Key::Settings);
    // A pack the map does not list yet is listed with it.
    let packs = p.arrangement.things.iter().filter_map(|t| t.content["payload"]["surface"]["drawn_as"]["pack"].as_str());
    let new = |map: &Map| packs.into_iter().any(|id| !map.packs().iter().any(|r| r.id.as_str() == id));
    if map.is_some_and(new) {
        set.writes = Keys::whole_map();
    }
    set
}

/// The refusal of the arrangement's `n`th thing.
fn refused(n: usize, why: &ToolError) -> ToolError {
    ToolError::Failed(
        Message::new("Thing {n} of the arrangement cannot be placed: {why}").with("n", (n + 1) as i64).with("why", Arg::Text(why.message().english())),
    )
}

/// The symbols `payload` names.
fn choices(payload: &Payload) -> Vec<&SymbolChoice> {
    match payload {
        Payload::Instance { choice, .. } => vec![choice],
        Payload::Wall(w) => vec![&w.tower, &w.gate],
        Payload::Quarter(q) => q.style.mix.iter().chain(&q.backs.mix).chain(&q.trees.mix).map(|m| &m.symbol).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn paste(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Paste>(params)?;
    let [x, y] = p.to();
    let mut restyled = 0u64;
    let limit = tx.edit_limit();
    let map = tx.map()?;
    if p.arrangement.map != mode_of(map.kind()).id() {
        let text = "These come from a {from} map and this is a {to} map: they can only go into a map of the same kind.";
        return Err(ToolError::Failed(
            Message::new(text).with("from", Arg::Literal(p.arrangement.map.clone())).with("to", Arg::Literal(mode_of(map.kind()).id().to_owned())),
        ));
    }
    let at = on_grid(map, GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| ToolError::from_explain(&e))?);
    let named = named_layers(map, &p.layers)?;
    let other_grid = p.arrangement.cell.is_some_and(|c| cell(map) != Some(c));
    // Every thing read, checked and placed before anything is staged.
    let mut things = Vec::with_capacity(p.arrangement.things.len());
    for (n, thing) in p.arrangement.things.iter().enumerate() {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let mut thing = read(tx, map, n, thing, (at, &named)).map_err(|why| refused(n, &why))?;
        if let Payload::Label(l) = &mut thing.1.payload {
            restyled += u64::from(style_here(tx, map, &mut l.style).map_err(|why| refused(n, &why))?);
        }
        things.push(thing);
    }
    check_provinces(&things)?;
    // What is drawn as a thing of a pack brings the pack along; where that is not here it is what is named beside it.
    let drawn: BTreeSet<&str> = things.iter().flat_map(|(_, c)| c.payload.drawing_refs()).map(|item| item.pack.as_str()).collect();
    let packs = crate::take::packs_with(map, tx.loaded(), drawn)?;
    let mut plain = 0u64;
    for (_, content) in &mut things {
        let of_a_pack = content.payload.drawing_refs().count();
        content.payload.clear_unlisted_drawings(&packs);
        plain += u64::from(content.payload.drawing_refs().count() < of_a_pack);
    }
    let packs = (packs != map.packs()).then_some(packs);
    for core in things.iter().map(|(core, _)| *core).collect::<BTreeSet<_>>() {
        tx.map_with(core)?;
    }
    if let Some(packs) = packs {
        let look = tx.map()?.look().clone();
        tx.apply(Patch::Look { look, packs })?;
    }
    let new = things.iter().map(|_| tx.allocate()).collect::<Result<Vec<_>, _>>()?;
    let of = |id: ObjectId| id.raw().checked_sub(1).and_then(|i| new.get(usize::try_from(i).ok()?)).copied();
    let mut cost = EditCost::new();
    let mut patches = Vec::with_capacity(things.len());
    for ((core, mut content), &id) in things.into_iter().zip(&new) {
        relink(&mut content.payload, |other| of(other).filter(|o| *o != id));
        let patch = Patch::ObjectInsert { core, layer: named.get(&core).copied(), id, content };
        cost.add(&patch).check(limit)?;
        patches.push(patch);
    }
    let before = tx.map()?.clone();
    for patch in patches {
        tx.apply(patch)?;
    }
    crate::surface::paint::run_through(tx, &before, &new.iter().map(|&id| (id, None)).collect(), &mut cost)?;
    let (x, y) = at.to_mu();
    let mut out = Outcome::value(json!({ "pasted": new.iter().map(|i| i.raw()).collect::<Vec<_>>(), "at": [x.0, y.0] }));
    if other_grid {
        out.notices.push(Message::new("They come from a map with cells of another size, so they may stand off this map's grid."));
    }
    if plain > 0 {
        let one = "One ground is of a package that is not here, and took the program's own drawing of its kind.";
        let more = "{n} grounds are of packages that are not here, and took the program's own drawings of their kinds.";
        out.notices.push(Message::plural(one, more, plain));
    }
    if restyled > 0 {
        let one = "One name has a text style this map's look has not, and took the look's own.";
        out.notices.push(Message::plural(one, "{n} names have text styles this map's look has not, and took the look's own.", restyled));
    }
    Ok(out)
}

/// Gives a name the look's first text style where the look and the map's packs have not its own; whether it did.
fn style_here(tx: &Tx<'_>, map: &Map, style: &mut RefId) -> Result<bool, ToolError> {
    let look = tx.look()?;
    if text_style(tx, style).is_some() {
        return Ok(false);
    }
    let packs = fantasymapcraft_derive::map_text_packs(map, tx.packs(), Some(look));
    let first = styles(look, &packs).into_iter().next().and_then(|s| RefId::new(s).ok());
    *style = first.ok_or_else(|| ToolError::Failed(Message::new("The look and the loaded packages have no text style for a name.")))?;
    Ok(true)
}

/// The user layers `raw` of `map`, each by the core layer it is in.
fn named_layers(map: &Map, raw: &[u64]) -> Result<BTreeMap<CoreKind, LayerId>, ToolError> {
    let mut named = BTreeMap::new();
    for &raw in raw {
        let layer = LayerId(id(raw)?);
        let core = map.layers().iter().find(|c| matches!(c.node(layer).map(|n| &n.kind), Some(NodeKind::Layer { .. })));
        let core = core.ok_or(fantasymapcraft_engine::invalid!("layers", "must be user layers of this map"))?;
        if named.insert(core.kind, layer).is_some() {
            return Err(fantasymapcraft_engine::invalid!("layers", "must be at most one in each core layer"));
        }
    }
    Ok(named)
}

/// The arrangement's `n`th thing as this map would hold it, its middle at `at`, and the core layer it goes into, in the layer `named` for it.
fn read(
    tx: &Tx<'_>,
    map: &Map,
    n: usize,
    thing: &Thing,
    (at, named): (GridPoint, &BTreeMap<CoreKind, LayerId>),
) -> Result<(CoreKind, ObjectContent), ToolError> {
    let core = CoreKind::from_id(&thing.core).ok_or(fantasymapcraft_engine::invalid!("core", "is not a core layer"))?;
    if core.map_kind() != map.kind() {
        return Err(fantasymapcraft_engine::invalid!("core", "is not in this map"));
    }
    // One the map lacks is empty and not locked, and comes with the paste.
    let locked = map.layer(core).is_some_and(|c| c.is_locked(named.get(&core).copied().unwrap_or(c.insert_into)));
    if locked {
        return Err(ToolError::Failed(Message::new("Layer {layer} is locked.").with("layer", Arg::Literal(core.id().to_owned()))));
    }
    let content: ObjectContent = serde_json::from_value(thing.content.clone())
        .map_err(|e| ToolError::Failed(Message::new("It is not an object a map can hold: {why}").with("why", Arg::Literal(e.to_string()))))?;
    if content.payload.has_former() {
        return Err(fantasymapcraft_engine::invalid!("arrangement", "has a settled stroke of a kind that is no more"));
    }
    if !core.accepts(content.payload.kind()) {
        return Err(ToolError::Failed(Message::new("The {core} layer does not take this kind of object.").with("core", Arg::Literal(core.id().to_owned()))));
    }
    fantasymapcraft_engine::tools::check_name("name", &content.name, false, MAX_NAME)?;
    let place = id(n as u64 + 1)?;
    one_a_map(place, &content.payload)?;
    match &content.payload {
        Payload::Surface(s) if !s.kind.is_of(map.kind()) => return Err(ToolError::Failed(Message::new("This kind of map has no such ground."))),
        Payload::Realm(r) => drop(crate::realm::colour(r.colour.as_str())?),
        Payload::Label(l) => crate::label::text(&l.text)?,
        Payload::Biome(b) => drop(crate::biome::colour(b.colour.as_str())?),
        _ => {}
    }
    let (content, _) = copy_of(map, place, &content, at)?;
    choices(&content.payload).into_iter().try_for_each(|c| check_choice(map, tx.packs(), c))?;
    content.validate(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
    Ok((core, content))
}
