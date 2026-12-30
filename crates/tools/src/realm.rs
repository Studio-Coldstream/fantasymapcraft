//! `realm.draw`, `realm.split` and `realm.merge`: realms and their provinces (N-W-11), kept as
//! their intent shape (r5-plan R13, model P). What a realm shows, intent ∩ land, is derived (LI3),
//! so no land edit ever needs a realm edit.
//!
//! **Draw.** A name, a colour role (`realm_1` to `realm_8`, the World palettes' realm roles), an
//! optional parent realm and the intent: rings in map units, non-zero winding (a ring inside
//! another that runs the other way is a hole), none crossing itself or another.
//!
//! **Split** ([`cut`]): a cut line across the intent (its ends may lie inside it; D101) gives two
//! realms whose shared border is the same, vertex for vertex, on the grid, and whose intents
//! together are the intent, noded where the cut crosses it. A realm left in several parts is named
//! in a notice. The realm keeps the larger part (by area; the left of the cut on a tie) with its
//! id, name, colour and parent; the new realm takes the other, in the same layer, with
//! the same parent, and the name and colour given (the realm's name, and the realm role after its
//! own, when left out). Direct provinces whose entire intent lies in the new part move to it;
//! touching the cut along the boundary counts as on that side. Straddling provinces stay with
//! the kept realm and are not split. The result reports the count as `provinces_moved`.
//!
//! **Merge**: `with` is folded into `realm`, whose intent becomes their union. `realm` keeps its
//! id, name and colour; its parent stays, unless it was `with`, when it takes `with`'s. `with`'s
//! provinces become `realm`'s. Realms apart (no shared border) may merge: the realm then has
//! several parts, as a realm over islands does, and the outcome says so. A merge that would make a
//! realm its own ancestor is refused, and so is one whose union would cross too often to keep.
//!
//! **Provinces** nest at most 64 deep: a draw or merge that would nest them deeper is refused.
//!
//! Each command is one transaction, so one undo step; a locked realm, a locked province a split or merge
//! would re-parent, or a locked layer refuses (D54).

pub mod cut;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_doc::realm::MAX_REALM_VERTICES;
use fantasymapcraft_doc::{CoreKind, Map, ObjectContent, Payload, Realm, RefId};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_pack::Role;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{Point, check_name, check_point, failed, grid, lit, target_layer};
use crate::object::{id, locate};
use crate::symbol::check_unlocked;

pub use cut::MAX_CUT_STEPS;

/// The most rings of a drawn intent.
pub const MAX_RINGS: usize = 64;
/// The most points of a drawn intent, all rings together.
pub const MAX_DRAW_POINTS: usize = 4096;

/// A merge or province containment works within this budget: its two inputs hold at most twice a realm's vertices,
/// and at most 8 pairs of edges per vertex a realm may keep may overlap, so two realms crossing
/// each other at every edge are refused before the boolean is built, not after.
fn merge_budget() -> BooleanBudget {
    let most = usize::try_from(MAX_REALM_VERTICES).unwrap_or(usize::MAX);
    BooleanBudget { max_vertices: 2 * most, max_segment_pairs: 8 * most, ..BooleanBudget::default() }
}

/// How deep provinces may nest, checked when parents change.
const MAX_DEPTH: usize = 64;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "realm.draw",
        title: "Draw realm",
        summary: "Draws a named realm or province as a shape in a realm colour; it shows only where there is land.",
        beginner: "Outline a kingdom or province.",
        area: Area::Realm,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<DrawRealm>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: draw_deps,
        run: draw,
    },
    ToolSpec {
        id: "realm.merge",
        title: "Merge realms",
        summary: "Folds one realm into another: one realm covering both, keeping the first's name, colour and parent; the other's provinces move to it.",
        beginner: "Join two realms into one.",
        area: Area::Realm,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<MergeRealms>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: merge_deps,
        run: merge,
    },
    ToolSpec {
        id: "realm.split",
        title: "Split realm",
        summary: "Cuts a realm in two along a line across it; the two share their border exactly, and the larger part keeps the realm.",
        beginner: "Divide a realm in two with a line.",
        area: Area::Realm,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<SplitRealm>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: split_deps,
        run: split,
    },
];

/// Refuses a colour that is not a realm role.
pub(crate) fn colour(s: &str) -> Result<RefId, ToolError> {
    let role = Role::parse(s)
        .ok()
        .filter(|r| REALM_ROLES.contains(r))
        .ok_or(fantasymapcraft_engine::invalid!("colour", "must be a realm colour, realm_1 to realm_8"))?;
    RefId::new(role.as_str()).map_err(|_| fantasymapcraft_engine::invalid!("colour", "cannot be stored in a map"))
}

const REALM_ROLES: [Role; 8] = [Role::Realm1, Role::Realm2, Role::Realm3, Role::Realm4, Role::Realm5, Role::Realm6, Role::Realm7, Role::Realm8];

/// The realm role after `c` (`realm_8` is followed by `realm_1`); `c` itself when it is not one.
fn next_colour(c: &RefId) -> RefId {
    let at = REALM_ROLES.iter().position(|r| r.as_str() == c.as_str());
    at.and_then(|i| REALM_ROLES.get((i + 1) % REALM_ROLES.len())).and_then(|r| RefId::new(r.as_str()).ok()).unwrap_or_else(|| c.clone())
}

/// `realm.draw`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawRealm {
    /// 1 to 256 bytes.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub name: String,
    /// A realm colour role, `realm_1` to `realm_8`.
    pub colour: String,
    /// The realm this one is a province of.
    #[serde(default)]
    pub parent: Option<u64>,
    /// 1 to 64 rings of at least 3 points, 4096 points in all, in map units; none may cross itself
    /// or another.
    pub rings: Vec<Vec<Point>>,
    /// The user layer of `world.realms` to draw into; its current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for DrawRealm {
    fn check(&self) -> Result<(), ToolError> {
        check_name(Some(&self.name), true)?;
        colour(&self.colour)?;
        if !(1..=MAX_RINGS).contains(&self.rings.len()) {
            return Err(fantasymapcraft_engine::invalid!("rings", "must hold 1 to 64 rings"));
        }
        let mut total = 0usize;
        for ring in &self.rings {
            if ring.len() < 3 {
                return Err(fantasymapcraft_engine::invalid!("rings", "must have at least 3 points each"));
            }
            total = total.saturating_add(ring.len());
            ring.iter().try_for_each(|&p| check_point("rings", p))?;
        }
        if total > MAX_DRAW_POINTS {
            return Err(fantasymapcraft_engine::invalid!("rings", "must have at most 4096 points in all"));
        }
        for raw in [self.parent, self.layer].into_iter().flatten() {
            id(raw)?;
        }
        Ok(())
    }
}

/// `realm.split`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SplitRealm {
    /// The realm.
    pub id: u64,
    /// The cut: 2 to 256 points in map units across the realm, not crossing itself. It is continued
    /// straight past both ends until it leaves the realm, so its ends may lie inside it.
    pub cut: Vec<Point>,
    /// The new realm's name, at most 256 bytes; the realm's when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The new realm's colour role; the realm role after the realm's when left out.
    #[serde(default)]
    pub colour: Option<String>,
}

impl ParamType for SplitRealm {
    fn check(&self) -> Result<(), ToolError> {
        id(self.id)?;
        if !(2..=MAX_CUT_STEPS).contains(&self.cut.len()) {
            return Err(fantasymapcraft_engine::invalid!("cut", "must hold 2 to 256 points"));
        }
        self.cut.iter().try_for_each(|&p| check_point("cut", p))?;
        check_name(self.name.as_deref(), false)?;
        self.colour.as_deref().map(colour).transpose()?;
        Ok(())
    }
}

/// `realm.merge`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeRealms {
    /// The realm that stays.
    pub realm: u64,
    /// The realm folded into it.
    pub with: u64,
}

impl ParamType for MergeRealms {
    fn check(&self) -> Result<(), ToolError> {
        if id(self.realm)? == id(self.with)? {
            return Err(fantasymapcraft_engine::invalid!("with", "must be another realm"));
        }
        Ok(())
    }
}

// ---- helpers -----------------------------------------------------------------------------------

/// The realm `raw` names with its content, unlocked.
fn realm_of(map: &Map, raw: u64) -> Result<(ObjectId, ObjectContent, Realm), ToolError> {
    let object = id(raw)?;
    let content =
        map.object(object).ok_or_else(|| ToolError::Failed(Message::new("Object {id} does not exist.").with("id", lit(raw.to_string()))))?.content().clone();
    let Payload::Realm(realm) = &content.payload else {
        return Err(ToolError::Failed(Message::new("Object {id} is not a realm.").with("id", lit(raw.to_string()))));
    };
    let realm = realm.clone();
    check_unlocked(map, object)?;
    Ok((object, content, realm))
}

/// Every realm of the map with its content.
fn realms(map: &Map) -> impl Iterator<Item = (ObjectId, &ObjectContent, &Realm)> {
    map.layer(CoreKind::WorldRealms).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter())).filter_map(|&id| {
        let content = map.object(id)?.content();
        match &content.payload {
            Payload::Realm(r) => Some((id, content, r)),
            _ => None,
        }
    })
}

/// The realms layer, refused on maps without one.
fn realms_layer(map: &Map) -> Result<CoreKind, ToolError> {
    match map.layer(CoreKind::WorldRealms) {
        Some(_) => Ok(CoreKind::WorldRealms),
        None => Err(ToolError::Failed(Message::new("{kind} maps have no realms.").with("kind", lit(map.kind().english())))),
    }
}

/// Reads and writes the realms layer and every realm in it (a split or merge may re-parent any).
fn realm_keys(map: Option<&Map>) -> Keys {
    let mut keys = Keys::of([Key::Core(CoreKind::WorldRealms)]);
    for (id, _, _) in map.into_iter().flat_map(realms) {
        keys.insert(Key::Object(id));
    }
    keys
}

/// Refuses an intent past the map's limits or the vertex cap.
fn check_intent(map: &Map, intent: &MultiPolygon) -> Result<(), ToolError> {
    let vertices: usize = intent.rings().map(|r| r.points().len()).sum();
    if vertices as u64 > MAX_REALM_VERTICES {
        return Err(ToolError::Failed(
            Message::new("The realm would have {count} vertices; a realm keeps at most {max}.")
                .with("count", lit(vertices.to_string()))
                .with("max", lit(MAX_REALM_VERTICES.to_string())),
        ));
    }
    let limits = map.meta().limits;
    intent.rings().flat_map(|r| r.points()).try_for_each(|p| p.check(&limits)).map_err(|e| failed(&e))
}

/// The notice of a realm left in several parts.
fn several(id: u64, parts: usize) -> Message {
    Message::new("Realm {id} now has {parts} separate parts.").with("id", lit(id.to_string())).with("parts", lit(parts.to_string()))
}

fn done(value: Value) -> Outcome {
    Outcome::value(value)
}

// ---- realm.draw --------------------------------------------------------------------------------

fn draw_deps(p: &Value, _: Option<&Map>) -> ReadWriteSet {
    let mut set = ReadWriteSet::edits(Keys::of([Key::Core(CoreKind::WorldRealms)]), 1);
    if let Ok(parent) = parse_params::<DrawRealm>(p).map(|p| p.parent.and_then(|raw| id(raw).ok())) {
        set.reads.extend(&Keys::of(parent.map(Key::Object)));
    }
    set
}

/// Refuses rings that cross themselves or each other, or run back over themselves.
fn check_rings(rings: &[Vec<GridPoint>]) -> Result<(), ToolError> {
    // Every edge, with its ring and index; sorted by left end so only overlapping spans meet.
    let mut edges: Vec<(usize, usize, GridPoint, GridPoint)> = Vec::new();
    for (r, ring) in rings.iter().enumerate() {
        let n = ring.len();
        for i in 0..n {
            edges.push((r, i, ring[i], ring[(i + 1) % n]));
        }
    }
    edges.sort_by_key(|&(_, _, a, b)| a.x.min(b.x));
    let crossing =
        |r: usize| ToolError::Failed(Message::new("Ring {ring} of the realm crosses itself or another ring.").with("ring", lit((r + 1).to_string())));
    for (k, &(r, i, a, b)) in edges.iter().enumerate() {
        let right = a.x.max(b.x);
        for &(s, j, c, d) in edges.iter().skip(k + 1).take_while(|&&(_, _, c, d)| c.x.min(d.x) <= right) {
            let n = rings.get(r).map_or(0, Vec::len);
            let adjacent = r == s && (i + 1) % n == j || r == s && (j + 1) % n == i;
            let meets = if adjacent {
                // Neighbours share a vertex; they may not run back over each other.
                if (i + 1) % n == j { cut::folds(a, b, d) } else { cut::folds(c, d, b) }
            } else {
                cut::touch(a, b, c, d)
            };
            if meets {
                return Err(crossing(r));
            }
        }
    }
    Ok(())
}

fn draw(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DrawRealm>(params)?;
    let map = tx.map()?;
    let core = realms_layer(map)?;
    let layer = target_layer(map, core, p.layer)?;
    if let Some(raw) = p.parent {
        let parent = realm_parent(map, raw)?;
        if depth(&|id| stored_parent(map, id), parent).is_none_or(|d| d + 1 > MAX_DEPTH) {
            return Err(too_deep());
        }
    }
    let mut rings = Vec::with_capacity(p.rings.len());
    for ring in &p.rings {
        let mut points = ring.iter().map(|&q| grid(map, q)).collect::<Result<Vec<_>, _>>()?;
        points.dedup();
        while points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() < 3 {
            return Err(fantasymapcraft_engine::invalid!("rings", "must have at least 3 points apart each"));
        }
        rings.push(points);
    }
    check_rings(&rings)?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let intent = MultiPolygon::from_loops(&rings, &map.meta().limits, &BooleanBudget::default()).map_err(|e| failed(&e))?;
    if intent.is_empty() {
        return Err(fantasymapcraft_engine::invalid!("rings", "enclose no area"));
    }
    check_intent(map, &intent)?;
    let parts = intent.polygons().len();
    let realm = Realm { colour: colour(&p.colour)?, parent: p.parent.map(id).transpose()?, intent };
    let object = tx.allocate()?;
    tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id: object, content: ObjectContent::new(p.name, Payload::Realm(realm)) })?;
    tx.report_id("object", object)?;
    Ok(done(json!({ "parts": parts })))
}

/// Refuses a parent that is not a realm of the map.
fn realm_parent(map: &Map, raw: u64) -> Result<ObjectId, ToolError> {
    let parent = id(raw)?;
    match map.object(parent).map(|o| o.payload()) {
        Some(Payload::Realm(_)) => Ok(parent),
        _ => Err(ToolError::Failed(Message::new("The parent, object {id}, is not a realm.").with("id", lit(raw.to_string())))),
    }
}

// ---- realm.split -------------------------------------------------------------------------------

fn split_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(realm_keys(map), 1)
}

fn split(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SplitRealm>(params)?;
    let map = tx.map()?;
    realms_layer(map)?;
    let (object, mut content, realm) = realm_of(map, p.id)?;
    let (_, node, _) = locate(map, object)?;
    let layer = node.id;
    let cut = p.cut.iter().map(|&q| grid(map, q)).collect::<Result<Vec<_>, _>>()?;
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let halves = cut::split(&realm.intent, &cut, p.id, &BooleanBudget::default())?;
    // The larger part stays the realm; the left one on a tie.
    let (kept, other) = if halves.right.twice_area() > halves.left.twice_area() { (halves.right, halves.left) } else { (halves.left, halves.right) };
    check_intent(map, &kept)?;
    check_intent(map, &other)?;
    let (kept_parts, other_parts) = (kept.polygons().len(), other.polygons().len());
    // Difference measures area, so a shared boundary does not leave intent outside the new part.
    // Stage only direct provinces: their own provinces keep following them through their parent.
    let mut provinces = Vec::new();
    for (id, content, province) in realms(map).filter(|(_, _, r)| r.parent == Some(object)) {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if !province.intent.is_empty()
            && boolean(&province.intent, &other, BoolOp::Difference, &map.meta().limits, &merge_budget()).map_err(|e| failed(&e))?.is_empty()
        {
            check_unlocked(map, id)?;
            provinces.push((id, content.clone(), province.clone()));
        }
    }
    let provinces_moved = provinces.len();
    let new_colour = match p.colour.as_deref() {
        Some(c) => colour(c)?,
        None => next_colour(&realm.colour),
    };
    let name = p.name.unwrap_or_else(|| content.name.clone());
    let created = ObjectContent::new(name, Payload::Realm(Realm { colour: new_colour, parent: realm.parent, intent: other }));
    content.payload = Payload::Realm(Realm { intent: kept, ..realm });
    let new = tx.allocate()?;
    tx.apply(Patch::ObjectReplace { id: object, content })?;
    tx.apply(Patch::ObjectInsert { core: CoreKind::WorldRealms, layer: Some(layer), id: new, content: created })?;
    for (id, mut content, province) in provinces {
        content.payload = Payload::Realm(Realm { parent: Some(new), ..province });
        tx.apply(Patch::ObjectReplace { id, content })?;
    }
    tx.report_id("object", new)?;
    let mut outcome = done(json!({ "kept": p.id, "new": new.raw(), "parts": [kept_parts, other_parts], "provinces_moved": provinces_moved }));
    for (id, parts) in [(p.id, kept_parts), (new.raw(), other_parts)] {
        if parts > 1 {
            outcome.notices.push(several(id, parts));
        }
    }
    Ok(outcome)
}

// ---- realm.merge -------------------------------------------------------------------------------

fn merge_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    ReadWriteSet::edits(realm_keys(map), 0)
}

/// Whether `ancestor` is `of` or above it, following parents in `parents`; `None` when the walk
/// passes [`MAX_DEPTH`] first.
fn descends(parents: &dyn Fn(ObjectId) -> Option<ObjectId>, of: ObjectId, ancestor: ObjectId) -> Option<bool> {
    let mut at = Some(of);
    for _ in 0..=MAX_DEPTH + 1 {
        match at {
            Some(a) if a == ancestor => return Some(true),
            Some(a) => at = parents(a),
            None => return Some(false),
        }
    }
    None
}

/// How many realms are above `of`, following `parents`; `None` past [`MAX_DEPTH`].
pub(crate) fn depth(parents: &dyn Fn(ObjectId) -> Option<ObjectId>, of: ObjectId) -> Option<usize> {
    let mut at = parents(of);
    let mut d = 0;
    while let Some(a) = at {
        d += 1;
        if d > MAX_DEPTH {
            return None;
        }
        at = parents(a);
    }
    Some(d)
}

/// A realm's parent as the map has it.
fn stored_parent(map: &Map, id: ObjectId) -> Option<ObjectId> {
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Realm(r)) => r.parent,
        _ => None,
    }
}

fn too_deep() -> ToolError {
    ToolError::Failed(Message::new("Provinces may nest at most {max} deep.").with("max", lit(MAX_DEPTH.to_string())))
}

fn merge(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<MergeRealms>(params)?;
    let map = tx.map()?;
    realms_layer(map)?;
    let (keep, mut content, realm) = realm_of(map, p.realm)?;
    let (gone, _, other) = realm_of(map, p.with)?;
    let parent = if realm.parent == Some(gone) { other.parent } else { realm.parent };
    // `with`'s provinces become `realm`'s; each must be unlocked.
    let provinces: Vec<ObjectId> = realms(map).filter(|(id, _, r)| r.parent == Some(gone) && *id != keep).map(|(id, _, _)| id).collect();
    for &province in &provinces {
        check_unlocked(map, province)?;
    }
    // The parents after the merge, which must not loop.
    let after = |id: ObjectId| -> Option<ObjectId> {
        let was = if id == keep { parent } else { stored_parent(map, id) };
        if was == Some(gone) { Some(keep) } else { was }
    };
    let looped = match parent.map(|up| descends(&after, up, keep)) {
        Some(None) => return Err(too_deep()),
        Some(Some(looped)) => looped,
        None => false,
    };
    if looped {
        return Err(ToolError::Failed(
            Message::new("Merging realm {with} into realm {id} would make realm {id} a province of itself.")
                .with("with", lit(p.with.to_string()))
                .with("id", lit(p.realm.to_string())),
        ));
    }
    // No loop now, so every walk ends; `with`'s provinces may now nest too deep under `realm`.
    if realms(map).any(|(id, _, _)| id != gone && depth(&after, id).is_none()) {
        return Err(too_deep());
    }
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let intent = boolean(&realm.intent, &other.intent, BoolOp::Union, &map.meta().limits, &merge_budget()).map_err(|e| failed(&e))?;
    check_intent(map, &intent)?;
    let parts = intent.polygons().len();
    let mut staged = Vec::with_capacity(provinces.len());
    for province in provinces {
        if let Some(o) = map.object(province)
            && let Payload::Realm(r) = o.payload()
        {
            let mut c = o.content().clone();
            c.payload = Payload::Realm(Realm { parent: Some(keep), ..r.clone() });
            staged.push((province, c));
        }
    }
    content.payload = Payload::Realm(Realm { parent, intent, ..realm });
    tx.apply(Patch::ObjectRemove { id: gone })?;
    tx.apply(Patch::ObjectReplace { id: keep, content })?;
    for (id, c) in staged {
        tx.apply(Patch::ObjectReplace { id, content: c })?;
    }
    let mut outcome = done(json!({ "realm": p.realm, "parts": parts }));
    if parts > 1 {
        outcome.notices.push(several(p.realm, parts));
    }
    Ok(outcome)
}
