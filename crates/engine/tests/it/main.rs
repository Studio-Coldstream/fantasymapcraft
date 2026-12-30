//! Integration tests of `fantasymapcraft-engine` (one binary, AGENTS.md rule 30).
//!
//! The look and pack texts below are our own, written for these tests.

mod dependents;
mod durability;
mod edit;
mod export;
mod fonts;
mod history;
mod invoke;
mod looks;
mod outline;
mod panic_hunt;
mod registry;
mod rekey;
mod save;
mod schedule;
mod schema;
mod sequencer;
mod settle;
mod stroke;
mod txn;

use fantasymapcraft_base::{InvocationId, Limits, MapId, ObjectId, Seed};
use fantasymapcraft_brush_model::outline::OwnerInterval;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Owner, OwnerSpan, Painted, PolygonEntry};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_engine::{Admission, Authority, Call, Caller, Outcome, Refusal, Registry, Session};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
use fantasymapcraft_pack::{Look, PackLimits, read_look};
use serde_json::Value;

/// A World look with fills for paper, land and water.
pub const WORLD_LOOK: &str = r##"
id = "plain"
name = "Plain"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"

[styles."world.water"]
fill = "#9fb8b0"
"##;

/// A City look with no styles at all.
pub const CITY_LOOK: &str = r##"
id = "bare"
name = "Bare"
mode = "city"
"##;

/// The land colour of [`WORLD_LOOK`].
pub const LAND: [u8; 4] = [0xd8, 0xc4, 0x9a, 0xff];

pub fn look(text: &str) -> Look {
    read_look(text.as_bytes(), &PackLimits::default()).unwrap()
}

/// ±1024 map units.
pub fn extent() -> GridRect {
    GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, 1 << 20))
}

pub fn new_map(kind: MapKind, bk: &mut Bookkeeping) -> Map {
    let meta = MapMeta {
        id: MapId::from_bytes([7; 16]),
        kind,
        title: "Test map".into(),
        extent: extent(),
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    Map::new(meta, bk).unwrap()
}

/// A square region of `side` quanta at (`x`, `y`), painted as one polygon fill.
pub fn square(bk: &mut Bookkeeping, x: i64, y: i64, side: i64) -> ObjectContent {
    let ring = Ring::new([(x, y), (x + side, y), (x + side, y + side), (x, y + side)].map(|(x, y)| GridPoint::new(x, y)), &Limits::default()).unwrap();
    let body = MultiPolygon::new([Polygon::new(ring, [])]);
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .enumerate()
                .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill =
        PolygonEntry { id: entry, brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 }, seed: Seed(9), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted })
}

/// The bytes an object keeps alive that the memory walk charges to it: its own node and, for a
/// painted object, every node its outlines hold (each once).
pub fn object_bytes(o: &fantasymapcraft_doc::Object) -> u64 {
    use fantasymapcraft_brush_model::outline::NodeVisit;
    let mut seen = std::collections::BTreeSet::new();
    let mut total = o.heap_bytes();
    if let Payload::Painted { painted, .. } = o.payload() {
        for outline in std::iter::once(&painted.outline).chain(painted.base.as_ref().map(|b| &b.outline)) {
            outline.visit_nodes(&mut |n| {
                if !seen.insert(n.addr()) {
                    return NodeVisit::Skip;
                }
                total += n.bytes();
                NodeVisit::Descend
            });
        }
    }
    total
}

pub fn add(map: &Map, core: CoreKind, content: ObjectContent, bk: &mut Bookkeeping) -> (Map, ObjectId) {
    map.with_new_object(core, None, content, bk).unwrap()
}

/// The manifest of the test pack.
pub const PACK_MANIFEST: &str = r#"
format = 1
id = "test-engine"
version = 1
name = "Engine test pack"
licence = "MIT OR Apache-2.0"
modes = ["world"]
"#;

/// A paper preset of the test pack.
pub const PAPER_PRESET: &str = r#"
id = "rough"
name = "Rough"
recipe_version = 1

[params]
age = 0.5
edge_jaggedness = 0.25
edge_wear = 0.1
stains = 0.0
foxing = 0.0
burn = 0.0
tint = 0.25
grain = 0.5
folds = { cols = 1, rows = 1 }
"#;

pub fn test_pack() -> fantasymapcraft_pack::Pack {
    let files: [(&str, &[u8]); 2] = [("pack.toml", PACK_MANIFEST.as_bytes()), ("papers/rough.toml", PAPER_PRESET.as_bytes())];
    fantasymapcraft_pack::Pack::load(&files, &PackLimits::default()).unwrap()
}

/// The empty user layer [`world_session`]'s water layer has besides its first.
pub const EXTRA_LAYER: u64 = 11;

/// A World map with a land square from (0, 0) to (256, 256) map units and an empty extra layer in
/// the water layer, in the plain look, with the test pack loaded.
pub fn world_session() -> (Session, Map) {
    let mut bk = Bookkeeping::default();
    let map = new_map(MapKind::World, &mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 256 << 10), &mut bk);
    let (map, extra) = map.with_new_node(CoreKind::WorldWater, None, "Extra", false, &mut bk).unwrap();
    assert_eq!(extra.0.raw(), EXTRA_LAYER);
    (Session::with_map(map.clone(), Some(look(WORLD_LOOK))).unwrap().with_packs([test_pack()]), map)
}

/// Admits `name` with `params` without settling, as an automation caller.
pub fn admit(r: &Registry, session: &mut Session, name: &str, params: Value) -> Result<fantasymapcraft_engine::Admitted, Refusal> {
    admit_as(r, session, None, name, params)
}

/// [`admit`] with an invocation id.
pub fn admit_as(
    r: &Registry,
    session: &mut Session,
    id: Option<&InvocationId>,
    name: &str,
    params: Value,
) -> Result<fantasymapcraft_engine::Admitted, Refusal> {
    let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    match r.admit(session, name, params, &Call { invocation: id, authority: &authority, cancel: &cancel, progress: &NoProgress })? {
        Admission::Pending { admitted, .. } => Ok(admitted),
        Admission::Done(o) => panic!("{name} is not an edit: {:?}", o.value),
    }
}

/// Runs `name` with an invocation id, settling.
pub fn submit(r: &Registry, session: &mut Session, id: &InvocationId, name: &str, params: Value) -> Result<Outcome, Refusal> {
    let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    r.submit(session, name, params, &Call { invocation: Some(id), authority: &authority, cancel: &cancel, progress: &NoProgress })
}

/// Parameters that pass every check, for every spec: the deterministic cases beside the panic
/// hunt's generated ones.
pub fn valid_cases() -> Vec<(&'static str, Value)> {
    let ring = serde_json::json!([[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]]);
    let stroke = serde_json::json!({
        "new": { "kind": "mark_group", "core": "world.land" },
        "brush": { "id": "solid-rough", "version": 1 },
        "mode": "add",
        "input": { "device": "mouse", "samples": [{ "t_ms": 0.0, "x": 1.0, "y": 1.0, "scale": 0.5 }, { "t_ms": 16.0, "x": 9.0, "y": 4.0, "scale": 0.5 }] },
    });
    vec![
        ("brush.list", serde_json::json!({})),
        ("brush.preview", stroke.clone()),
        ("brush.recovered", serde_json::json!({})),
        ("brush.stroke", stroke),
        ("export.again", serde_json::json!({})),
        ("export.glb", serde_json::json!({ "out": "map.glb", "width": 64 })),
        ("export.pdf", serde_json::json!({ "out": "map.pdf" })),
        ("export.png", serde_json::json!({ "out": "map.png", "width": 256 })),
        ("export.svg", serde_json::json!({ "out": "map.svg", "area": { "x0": 0, "y0": 0, "x1": 10, "y1": 10 } })),
        ("export.vtt", serde_json::json!({ "out": "map.uvtt", "px_per_cell": 8, "area": { "x0": 0, "y0": 0, "x1": 10, "y1": 10 } })),
        ("export.vtt_preview", serde_json::json!({ "secret_doors": "door" })),
        ("history.redo", serde_json::json!({})),
        ("history.undo", serde_json::json!({})),
        ("land.fill_polygon", serde_json::json!({ "rings": [ring] })),
        ("layer.add", serde_json::json!({ "core": "world.land", "name": "Islands" })),
        ("layer.move", serde_json::json!({ "layer": 3, "to": 1 })),
        ("layer.remove", serde_json::json!({ "layer": EXTRA_LAYER })),
        ("layer.set_locked", serde_json::json!({ "layer": 3, "on": true })),
        ("layer.set_visible", serde_json::json!({ "core": "world.water", "on": false })),
        ("map.describe", serde_json::json!({})),
        ("map.new", serde_json::json!({ "kind": "world" })),
        ("map.save", serde_json::json!({ "out": "map.fmap", "replace": true })),
        ("map.set_title", serde_json::json!({ "title": "Isles" })),
        ("paper.list", serde_json::json!({})),
        ("paper.set", serde_json::json!({ "pack": "test-engine", "preset": "rough" })),
        ("render.preview", serde_json::json!({ "max_side": 16 })),
        ("stroke.at", serde_json::json!({ "x": 0.5, "y": 100.0 })),
        ("edge.at", serde_json::json!({ "x": 0.5, "y": 100.0, "reach": 8.0 })),
        ("settings.set", serde_json::json!({ "key": "appearance.less_motion", "value": true })),
    ]
}

pub fn registry() -> Registry {
    Registry::with_all_tools().unwrap()
}

pub use fantasymapcraft_testkit::hunt::{call, call_text};

/// A test's dependents (R5 AD1a): every placed symbol in the terrain layer named "follower..." is
/// due whenever the land layer changes; its plan renames it after the number of land objects and
/// places `spawn` new symbols with the edit's dependent ids. Switched off, it is named "frozen".
/// With `fail`, every plan is refused for its budget; with `always`, every edit makes it due. `plans` counts the plans made.
#[derive(Debug, Default)]
pub struct Followers {
    pub spawn: u64,
    pub fail: bool,
    /// Due after every edit, not only the land's.
    pub always: bool,
    /// Its plan removes every symbol named "spawned" instead of placing more: small forward,
    /// large undo.
    pub sweep: bool,
    /// Its plan names it after the plans made so far instead: a write whatever the edit was.
    pub tick: bool,
    pub plans: std::sync::atomic::AtomicU64,
}

/// A placed symbol named `name`, standing at the origin.
pub fn follower(name: &str) -> ObjectContent {
    use fantasymapcraft_doc::{PlacementOverrides, RefId, SymbolChoice, Xform};
    let choice = SymbolChoice::Slot { slot: RefId::new("test-follower").unwrap(), variant_seed: Seed(1) };
    ObjectContent::new(name, Payload::Instance { choice, xform: Xform::at(GridPoint::new(0, 0)), area: None, placement: PlacementOverrides::default() })
}

/// The objects of `map`'s land layer.
pub fn land_objects(map: &Map) -> Vec<ObjectId> {
    map.layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects().iter().copied()).collect()
}

/// What a follower is named on `map` once it has followed.
pub fn followed(map: &Map) -> String {
    format!("follower after {}", land_objects(map).len())
}

impl fantasymapcraft_engine::Dependents for Followers {
    fn discover(
        &self,
        before: &Map,
        after: &Map,
        _: &[std::sync::Arc<fantasymapcraft_pack::Pack>],
        _: &mut fantasymapcraft_engine::dependents::Work,
    ) -> Result<Vec<fantasymapcraft_engine::dependents::Candidate>, fantasymapcraft_engine::ToolError> {
        let changed = before.objects().changed_ids(after.objects());
        let direct = self.always || land_objects(before) != land_objects(after) || land_objects(after).iter().any(|o| changed.contains(o));
        let terrain = after.layer(CoreKind::WorldTerrain).unwrap();
        let mut ids: Vec<ObjectId> =
            terrain.nodes.iter().flat_map(|n| n.objects().iter().copied()).filter(|&o| after.object(o).unwrap().name().starts_with("follower")).collect();
        ids.sort();
        Ok(ids
            .into_iter()
            .map(|id| fantasymapcraft_engine::dependents::Candidate {
                id,
                direct,
                upstream: Vec::new(),
                cycle: None,
                locked: after.object(id).unwrap().locked(),
                overflow: false,
                dirty: None,
                stale: false,
                later: false,
            })
            .collect())
    }

    fn plan(
        &self,
        at: &fantasymapcraft_engine::dependents::PlanAt<'_>,
        c: &fantasymapcraft_engine::dependents::Candidate,
        ids: fantasymapcraft_engine::dependents::IdBlock,
        _: &mut fantasymapcraft_engine::dependents::Work,
    ) -> fantasymapcraft_engine::dependents::Planned {
        use fantasymapcraft_engine::dependents::{Adapted, Planned, Reason};
        self.plans.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.fail {
            return Planned::NotAdapted { reason: Reason::Budget, detail: None };
        }
        if self.spawn > ids.remaining() {
            return Planned::NotAdapted { reason: Reason::Ids, detail: None };
        }
        let old = at.map.object(c.id).unwrap().content().clone();
        let name = if self.tick { format!("follower {}", self.plans.load(std::sync::atomic::Ordering::SeqCst)) } else { followed(at.map) };
        let mut patches = vec![fantasymapcraft_format::Patch::ObjectReplace { id: c.id, content: ObjectContent { name, ..old } }];
        if self.sweep {
            patches.extend(at.map.objects().iter().filter(|o| o.name() == "spawned").map(|o| fantasymapcraft_format::Patch::ObjectRemove { id: o.id() }));
            return Planned::Adapted(Adapted {
                patches,
                ids: 0,
                shape_changed: false,
                report: serde_json::json!({ "follower": c.id.raw() }),
                notices: Vec::new(),
            });
        }
        for k in 0..self.spawn {
            patches.push(fantasymapcraft_format::Patch::ObjectInsert {
                core: CoreKind::WorldTerrain,
                layer: None,
                id: ids.id(k).unwrap(),
                content: follower("spawned"),
            });
        }
        Planned::Adapted(Adapted { patches, ids: self.spawn, shape_changed: false, report: serde_json::json!({ "follower": c.id.raw() }), notices: Vec::new() })
    }

    fn leave(
        &self,
        map: &Map,
        id: ObjectId,
        _: fantasymapcraft_engine::dependents::Reason,
    ) -> Result<Vec<fantasymapcraft_format::Patch>, fantasymapcraft_engine::ToolError> {
        let old = map.object(id).unwrap().content().clone();
        Ok(vec![fantasymapcraft_format::Patch::ObjectReplace { id, content: ObjectContent { name: "frozen".into(), ..old } }])
    }

    fn binding(&self, map: &Map, _: &[std::sync::Arc<fantasymapcraft_pack::Pack>]) -> [u8; 32] {
        let mut h = fantasymapcraft_base::blake3::Hasher::new();
        for o in land_objects(map) {
            h.update(&o.raw().to_le_bytes()).update(&map.object(o).unwrap().generation().get().to_le_bytes());
        }
        h.finalize()
    }

    fn not_adapted(
        &self,
        _: &fantasymapcraft_doc::Map,
        id: ObjectId,
        reason: fantasymapcraft_engine::dependents::Reason,
        _: Option<&fantasymapcraft_base::Message>,
    ) -> (Value, fantasymapcraft_base::Message) {
        (serde_json::json!({ "follower": id.raw(), "reason": reason.id() }), fantasymapcraft_base::Message::new("A follower was switched off."))
    }
}

/// [`world_session`] with one follower in its terrain layer, named as having followed.
pub fn following_session(dependents: std::sync::Arc<Followers>) -> Session {
    let mut bk = Bookkeeping::default();
    let (_, map) = world_session();
    bk.ids.raise_floor(map.max_id().unwrap().raw() + 1);
    let (map, _) = add(&map, CoreKind::WorldTerrain, follower(&followed(&map)), &mut bk);
    Session::with_map(map, Some(look(WORLD_LOOK))).unwrap().with_packs([test_pack()]).with_dependents(dependents)
}
