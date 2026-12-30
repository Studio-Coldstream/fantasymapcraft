//! Re-keying provisional ids through road junction references (R5 LI5a): the engine's one remap
//! table reaches the junctions a route names through `doc`'s id walk, with no engine change.
//!
//! An object never takes a provisional id (a patch refuses a derived object id), so the junction
//! here is only named: a transaction tags a road's step with a provisional id, and a later pending
//! one copies that tag onto another road. Both must name the final id once the first commits.

use fantasymapcraft_base::{ObjectId, Seed};
use fantasymapcraft_doc::{CoreKind, Line, LineEnd, LineShape, ObjectContent, Payload, RouteClass, RouteStyle, StepJunction};
use fantasymapcraft_engine::{
    Area, Authority, Effects, Key, Keys, ModeSet, Outcome, ParamLimits, ParamType, Params, ReadWriteSet, Settled, Status, ToolError, ToolSpec, Tx, parse_params,
};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{add, admit, new_map};

#[derive(Deserialize, JsonSchema)]
struct Roads {
    from: u64,
    to: u64,
}

impl ParamType for Roads {}

fn route_of(tx: &Tx<'_>, raw: u64) -> Result<(ObjectId, ObjectContent, Line), ToolError> {
    let id = ObjectId::from_raw(raw).ok_or(fantasymapcraft_engine::invalid!("id", "must be nonzero"))?;
    let content = tx.map()?.object(id).ok_or(fantasymapcraft_engine::invalid!("id", "no such road"))?.content().clone();
    let Payload::Line(line) = &content.payload else { return Err(fantasymapcraft_engine::invalid!("id", "not a road")) };
    let line = line.clone();
    Ok((id, content, line))
}

fn deps(p: &Value, _: Option<&fantasymapcraft_doc::Map>) -> ReadWriteSet {
    let ids = ["from", "to"].map(|k| p[k].as_u64().and_then(ObjectId::from_raw));
    ReadWriteSet::edits(Keys::of(ids.into_iter().flatten().map(Key::Object)), 0)
}

/// Tags `to`'s first step with a provisional junction id derived from `from`.
fn tag(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Roads>(params)?;
    let (from, _, _) = route_of(tx, p.from)?;
    let (to, mut content, mut line) = route_of(tx, p.to)?;
    let node = tx.provisional_id(from, 0)?;
    line.junctions = vec![StepJunction { step: 0, node }];
    content.payload = Payload::Line(line);
    tx.apply(Patch::ObjectReplace { id: to, content })?;
    tx.report_id("junction", node)?;
    Ok(Outcome::value(Value::Null))
}

/// Copies `from`'s junction tags onto `to`, as a later route edit would name the same junction.
fn copy(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Roads>(params)?;
    let (_, _, source) = route_of(tx, p.from)?;
    let (to, mut content, mut line) = route_of(tx, p.to)?;
    line.junctions = source.junctions;
    content.payload = Payload::Line(line);
    tx.apply(Patch::ObjectReplace { id: to, content })?;
    Ok(Outcome::value(Value::Null))
}

fn spec(id: &'static str, run: fn(&mut Tx<'_>, &Authority, &Value) -> Result<Outcome, ToolError>) -> ToolSpec {
    ToolSpec {
        id,
        title: "Test",
        summary: "A route command for the re-keying test.",
        beginner: "Test.",
        area: Area::Route,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Roads>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run,
    }
}

fn road(x: i64) -> ObjectContent {
    let line = Line {
        shape: LineShape::Route { curve: None, class: RouteClass::Road, style: RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: None } },
        steps: vec![GridPoint::new(x, 0), GridPoint::new(x, 8192)],
        seed: Seed(3),
        ends: [LineEnd::Free, LineEnd::Free],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    ObjectContent::new("Road", Payload::Line(line))
}

fn tags(map: &fantasymapcraft_doc::Map, id: ObjectId) -> Vec<ObjectId> {
    match map.object(id).unwrap().payload() {
        Payload::Line(l) => l.junctions.iter().map(|t| t.node).collect(),
        _ => panic!("not a road"),
    }
}

#[test]
fn a_pending_route_edit_naming_a_provisional_junction_is_rekeyed_on_commit() {
    let mut r = crate::registry();
    r.register(Area::Route, &[spec("route.test_copy", copy), spec("route.test_tag", tag)]).unwrap();
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let map = new_map(fantasymapcraft_doc::MapKind::World, &mut bk);
    let (map, a) = add(&map, CoreKind::WorldPlaces, road(0), &mut bk);
    let (map, b) = add(&map, CoreKind::WorldPlaces, road(4096), &mut bk);
    let (map, c) = add(&map, CoreKind::WorldPlaces, road(8192), &mut bk);
    let mut session = fantasymapcraft_engine::Session::with_map(map, None).unwrap();
    let first = admit(&r, &mut session, "route.test_tag", json!({"from": a.raw(), "to": b.raw()})).unwrap().value;
    let provisional = ObjectId::from_raw(first["ids"]["junction"].as_u64().unwrap()).unwrap();
    assert!(provisional.is_derived());
    // The later edit is computed on the view that holds the provisional id, and copies it.
    admit(&r, &mut session, "route.test_copy", json!({"from": b.raw(), "to": c.raw()})).unwrap();
    assert_eq!(tags(session.view().0.unwrap(), c), vec![provisional]);

    let settled = session.settle();
    let [Settled::Committed(c1), Settled::Committed(c2)] = &settled[..] else { panic!("{settled:?}") };
    let final_id = ObjectId::derived(a, c1.command, 0);
    assert_ne!(final_id, provisional);
    assert_eq!(c1.outcome.value["ids"]["junction"].as_u64(), Some(final_id.raw()), "the outcome is re-keyed");
    let map = session.map().unwrap();
    assert_eq!((tags(map, b), tags(map, c)), (vec![final_id], vec![final_id]), "both roads name the final id");
    // The patches the journal gets name it too: the first's and the later pending one's.
    for c in [c1, c2] {
        let named: Vec<ObjectId> = c
            .patches
            .iter()
            .flat_map(|p| match p {
                Patch::ObjectReplace { content, .. } => content.payload.named_ids().collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        assert!(!named.is_empty() && named.iter().all(|&n| n == final_id), "{named:?}");
    }
}
