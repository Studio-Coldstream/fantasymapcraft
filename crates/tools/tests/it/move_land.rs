//! Moving land and water whole (R5 CO2b, E2.7): `object.move` of a painted stack, what is done to
//! the land after it, its undo, and its record.

use fantasymapcraft_base::{Limits, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_brush_model::Painted;
use fantasymapcraft_doc::Payload;
use fantasymapcraft_geom::GridPoint;

use super::*;

const OFFSET: [f64; 2] = [-83.25, 41.0];

fn by() -> GridPoint {
    let [x, y] = OFFSET.map(|v| (v * QUANTA_PER_MU as f64) as i64);
    GridPoint::new(x, y)
}

fn stroke(target: Option<u64>, mode: &str, (x, y): (f64, f64), (dx, dy): (f64, f64)) -> Value {
    let samples: Vec<Value> = (0..30).map(|i| json!({"t_ms":8.0 * i as f64,"x":x + dx * i as f64,"y":y + dy * i as f64,"scale":0.5})).collect();
    let mut p = json!({"brush":{"id":"land-rough","version":1},"mode":mode,"input":{"device":"mouse","samples":samples}});
    match target {
        Some(id) => p["target"] = json!(id),
        None => p["new"] = json!({"kind":"region","core":"world.land"}),
    }
    p
}

fn painted(s: &Session, land: u64) -> Painted {
    match s.map().unwrap().object(ObjectId::from_raw(land).unwrap()).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => panic!("expected land"),
    }
}

/// Land of crossing strokes, some taking away.
fn land(r: &Registry) -> (Session, u64) {
    let mut s = symbol_session();
    let land = call(r, &mut s, "brush.stroke", stroke(None, "add", (300.0, 300.0), (1.5, 0.0))).unwrap().value["ids"]["object"].as_u64().unwrap();
    for (k, mode) in ["add", "remove", "add", "add", "remove"].into_iter().enumerate() {
        let at = (300.0 + 7.0 * k as f64, 285.0 + 5.0 * k as f64);
        call(r, &mut s, "brush.stroke", stroke(Some(land), mode, at, (0.4, 1.1))).unwrap();
    }
    (s, land)
}

fn shift(r: &Registry, s: &mut Session, land: u64) {
    let out = call(r, s, "object.move", json!({"ids":[land],"offset":OFFSET})).unwrap();
    assert_eq!(out.value["changed"], true);
}

/// Every stroke and the outline move by the step, and undoing gives the land as it was. What is
/// done to the land afterwards gives what doing it first and then moving would: a stroke taken
/// out from under others, one drawn larger, the oldest settled, and (its coast) a new one.
#[test]
fn moving_a_landmass_moves_every_entry_and_its_outline_exactly() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, id) = land(&r);
    let before = painted(&s, id);
    let under = before.entries[1].id().raw();
    let start = hash(&s);
    shift(&r, &mut s, id);
    let moved = painted(&s, id);
    assert_eq!(moved, before.moved(by(), &Limits::default()).unwrap());
    let there = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), start);
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), there);

    for (name, params) in [
        ("stroke.delete", json!({"object":id,"stroke":under})),
        ("stroke.restyle", json!({"object":id,"stroke":under,"size_scale":1.5})),
        ("painted.settle", json!({"object":id,"keep_latest":2})),
    ] {
        call(&r, &mut s, name, params.clone()).unwrap();
        let after = painted(&s, id);
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), start);
        call(&r, &mut s, name, params).unwrap();
        shift(&r, &mut s, id);
        assert!(painted(&s, id) == after, "{name} before the move or after it");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        shift(&r, &mut s, id);
    }

    let line = |(x, y): (f64, f64)| stroke(Some(id), "add", (x, y), (1.2, 0.3));
    call(&r, &mut s, "brush.stroke", line((290.0 + OFFSET[0], 310.0 + OFFSET[1]))).unwrap();
    let after = painted(&s, id);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    call(&r, &mut s, "brush.stroke", line((290.0, 310.0))).unwrap();
    shift(&r, &mut s, id);
    let region = |p: &Painted| p.outline.to_region();
    assert!(region(&painted(&s, id)) == region(&after), "a stroke on moved land joins it as it would have");
}

/// Land goes with what is named beside it, and leaves what is not; a move that would take any of
/// it past the map's limits changes nothing.
#[test]
fn land_moves_with_the_selection_or_not_at_all() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, id) = land(&r);
    let mountain = |s: &mut Session, x: f64| place(s, json!({"slot":"terrain.mountain","x":x,"y":300}));
    let (with, left) = (mountain(&mut s, 310.0), mountain(&mut s, 320.0));
    let at = |s: &Session, raw: u64| match s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap().payload() {
        Payload::Instance { xform, .. } => xform.point(),
        _ => panic!("expected a symbol"),
    };
    let (with_at, left_at, before) = (at(&s, with), at(&s, left), painted(&s, id));
    let start = hash(&s);
    let refused = call(&r, &mut s, "object.move", json!({"ids":[with,id],"offset":[1_000_000,0]})).unwrap_err();
    assert!(fantasymapcraft_base::Explain::message(&refused).english().contains("outside the map's limits"));
    assert_eq!(hash(&s), start);
    call(&r, &mut s, "object.move", json!({"ids":[with,id],"offset":OFFSET})).unwrap();
    assert_eq!(at(&s, with), GridPoint::new(with_at.x + by().x, with_at.y + by().y));
    assert_eq!(at(&s, left), left_at);
    assert!(painted(&s, id) == before.moved(by(), &Limits::default()).unwrap());
}

/// An eraser that reaches past the land it left counts too: its body is made again when an older
/// stroke is edited, so land moves only as far as that still works.
#[test]
fn land_moves_only_where_its_strokes_can_still_be_edited() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = symbol_session();
    let id = call(&r, &mut s, "brush.stroke", stroke(None, "add", (300.0, 300.0), (1.5, 0.0))).unwrap().value["ids"]["object"].as_u64().unwrap();
    call(&r, &mut s, "brush.stroke", stroke(Some(id), "remove", (320.0, 300.0), (2.0, 0.0))).unwrap();
    let p = painted(&s, id);
    let under = p.entries[0].id().raw();
    let stored = p.extent().unwrap();
    let limit = s.map().unwrap().meta().limits.max_extent_quanta();
    let mu = |q: i64| q as f64 / QUANTA_PER_MU as f64;
    let before = hash(&s);
    let edge = mu(limit - stored.max().x);
    assert!(call(&r, &mut s, "object.move", json!({"ids":[id],"offset":[edge,0]})).is_err());
    assert_eq!(hash(&s), before);
    // As near as it goes, the stroke under the eraser can be edited.
    let mut short = 1.0;
    while call(&r, &mut s, "object.move", json!({"ids":[id],"offset":[edge - short,0]})).is_err() {
        short *= 1.5;
    }
    assert!(short < 1000.0, "{short}");
    call(&r, &mut s, "stroke.restyle", json!({"object":id,"stroke":under,"seed":9})).unwrap();
    call(&r, &mut s, "painted.settle", json!({"object":id,"keep_latest":1})).unwrap();
}

mod durability {
    use super::*;

    /// Moved land, put back, and moved again: each comes back after a crash.
    #[test]
    fn a_moved_land_its_undo_and_its_redo_survive_a_crash() {
        let r = fantasymapcraft_tools::registry().unwrap();
        let mut states = Vec::new();
        for steps in 0..3 {
            let (mut s, id) = land(&r);
            let fs = fantasymapcraft_testkit::memfs::MemFs::new();
            s.attach(crate::durability::owned(&fs), crate::durability::options()).unwrap();
            shift(&r, &mut s, id);
            for step in ["history.undo", "history.redo"].into_iter().take(steps) {
                call(&r, &mut s, step, json!({})).unwrap();
            }
            let left = hash(&s);
            drop(s);
            fs.reboot();
            let (recovered, _) = Session::recover(crate::durability::owned(&fs), None, crate::durability::options()).unwrap();
            assert_eq!(hash(&recovered), left);
            states.push(left);
        }
        assert!(states[0] != states[1] && states[0] == states[2]);
    }
}
