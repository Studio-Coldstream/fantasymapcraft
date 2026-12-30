//! The panic hunt (architecture §3.1): every registered spec is called with adversarial parameters
//! generated from its own schema, against several sessions, each case under a deadline. A call
//! never panics or hangs; it succeeds, or it is refused with a message; a partial command never
//! succeeds. The text form also goes through the hostile-input sweep.

use std::time::Duration;

use fantasymapcraft_doc::{Bookkeeping, MapKind};
use fantasymapcraft_engine::Session;
use serde_json::{Value, json};

use crate::{CITY_LOOK, call, look, new_map, registry, valid_cases, world_session};

/// A land object of two strokes, in the development look and pack, and the deep-edit commands'
/// and coast queries' valid cases on it (P1b-T3).
fn stroked() -> (Session, Vec<(&'static str, serde_json::Value)>) {
    use crate::edit::{dev_session, land_line, painted};
    let r = registry();
    let mut s = dev_session();
    let out = call(&r, &mut s, "brush.stroke", land_line(None, "add", (300.0, 300.0), (1.5, 0.0), 40)).unwrap();
    let id = fantasymapcraft_base::ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
    call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (330.0, 280.0), (0.0, 1.5), 40)).unwrap();
    let first = painted(&s, id).entries[0].id().raw();
    let o = id.raw();
    let cases = vec![
        ("stroke.delete", json!({ "object": o, "stroke": first })),
        ("stroke.restyle", json!({ "object": o, "stroke": first, "seed": 7 })),
        ("stroke.reshape", json!({ "object": o, "stroke": first, "offset": [1.0, 0.5] })),
        ("painted.budget", json!({ "object": o })),
        ("painted.settle", json!({ "object": o, "keep_latest": 1 })),
    ];
    (s, cases)
}

/// Cases per spec.
const CASES: usize = 120;

/// The sessions, and the command number of the one edit of two of them: done in one, undone in the
/// other.
fn sessions() -> (Vec<Session>, Value) {
    let (stroked, _) = stroked();
    let mut bk = Bookkeeping::default();
    // With a step to undo, and with one undone to redo, so the hunt reaches history's staging.
    let r = registry();
    let mut edited = world_session().0;
    let step = call(&r, &mut edited, "layer.add", json!({ "core": "world.water", "name": "Shoals" })).unwrap().value["command"].take();
    let mut undone = edited.clone();
    call(&r, &mut undone, "history.undo", json!({})).unwrap();
    let sessions = vec![
        world_session().0,
        Session::new(),
        Session::with_map(new_map(MapKind::City, &mut bk), Some(look(CITY_LOOK))).unwrap(),
        Session::with_map(new_map(MapKind::Battle, &mut bk), None).unwrap(),
        edited,
        undone,
        stroked,
    ];
    (sessions, step)
}

#[test]
fn every_spec_survives_adversarial_parameters_from_its_schema() {
    let (sessions, step) = sessions();
    fantasymapcraft_testkit::hunt::every_spec_survives_adversarial_parameters_from_its_schema(
        &registry(),
        sessions,
        valid_cases()
            .into_iter()
            .chain(stroked().1)
            // No stroke is offered in these sessions: a restore or discard is refused, by its run
            // (restored and discarded strokes: tests/it/durability/strokes.rs).
            .chain([("brush.discard", json!({ "tx": 1 })), ("brush.restore", json!({ "tx": 1 }))])
            .chain([("history.undo_to", json!({ "command": step })), ("history.redo_to", json!({ "command": step }))])
            .collect(),
        CASES,
        Duration::from_secs(20),
    )
    .unwrap();
}

#[test]
fn hostile_parameter_text_is_refused_or_handled() {
    let r = registry();
    let (session, _) = world_session();
    let seeds = [
        ("render.preview", r#"{"area":{"x0":-10.5,"y0":-10,"x1":20,"y1":30.25},"max_side":32}"#),
        ("land.fill_polygon", r#"{"rings":[[[0,0],[10,0],[10,10],[0,10]],[[2,2],[4,2],[4,4]]],"layer":7}"#),
        ("layer.add", r#"{"core":"world.land","name":"a\nb\u0007\u202e"}"#),
        ("layer.set_locked", r#"{"core":"world.land","on":true}"#),
    ];
    fantasymapcraft_testkit::hunt::hostile_parameter_text_is_refused_or_handled(&r, session, seeds, 400, craft_testkit::hostile::DEFAULT_TIMEOUT);
}

#[test]
fn adding_a_layer_refuses_control_names_without_changing_the_document() {
    let r = registry();
    let (base, _) = world_session();
    for group in [false, true] {
        for (name, code_point) in [("a\nb", "U+000A"), ("a\u{7}b", "U+0007"), ("a\u{202e}b", "U+202E"), ("Ålborg 北", "")] {
            let mut s = base.clone();
            let before = serde_json::to_value(s.map().unwrap()).unwrap();
            let result = call(&r, &mut s, "layer.add", json!({"core":"world.land","name":name,"group":group}));
            if name == "Ålborg 北" {
                result.unwrap();
                assert_ne!(serde_json::to_value(s.map().unwrap()).unwrap(), before);
            } else {
                let error = result.unwrap_err();
                assert!(format!("{error:?}").contains("control character"));
                assert!(format!("{error:?}").contains(code_point), "{error:?}");
                assert_eq!(serde_json::to_value(s.map().unwrap()).unwrap(), before);
            }
        }
    }
}
