//! `surface.pier` (R6 C8): a pier from the shore into a town's water, an ordinary quay named Pier;
//! one that misses the water, starts far out or comes ashore again is refused and says why.

use super::*;
use crate::facing::town;
use fantasymapcraft_base::Explain;
use fantasymapcraft_doc::{CoreKind, Payload, Surface, SurfaceKind};
use fantasymapcraft_geom::MultiPolygon;

fn run(s: &mut Session, tool: &str, p: Value) -> Result<Outcome, String> {
    call(&fantasymapcraft_tools::registry().unwrap(), s, tool, p).map_err(|e| e.message().english())
}

/// A town with a harbour: water from x = 0 to 200, y = 0 to 200.
fn harbour() -> Session {
    let mut s = town();
    run(&mut s, "surface.draw", json!({"kind":"water","outline":[[0,0],[200,0],[200,200],[0,200]]})).unwrap();
    s
}

fn pier(s: &Session, id: u64) -> (String, Surface, CoreKind) {
    let map = s.map().unwrap();
    let o = map.object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap();
    let core = map.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&o.id()))).unwrap().kind;
    let Payload::Surface(sf) = o.payload() else { panic!("a surface") };
    (o.name().to_owned(), sf.clone(), core)
}

fn has(area: &MultiPolygon, x: f64, y: f64) -> bool {
    super::landmarks::inside(area, [x, y])
}

/// A pier from the bank runs out along its points, joined to the bank, with a head across its end;
/// it is a quay of the Water layer named Pier, and one undo takes it away. A pier begun just off the
/// shore is drawn back to it, and one may branch from another.
#[test]
fn a_pier_runs_from_the_shore_into_the_water_and_is_one_undo_step() {
    let mut s = harbour();
    let out = run(&mut s, "surface.pier", json!({"steps":[[-20,100],[120,100]],"head":30})).unwrap();
    let id = out.value["ids"]["object"].as_u64().unwrap();
    let (name, sf, core) = pier(&s, id);
    assert_eq!((name.as_str(), sf.kind, core), ("Pier", SurfaceKind::Quay, CoreKind::CityWater));
    assert!(has(&sf.area, 60.0, 100.0) && has(&sf.area, -2.0, 100.0), "out over the water and onto the bank");
    assert!(!has(&sf.area, -18.0, 100.0), "it starts a width before the water, not at its first point");
    assert!(has(&sf.area, 120.0, 125.0) && has(&sf.area, 120.0, 75.0) && !has(&sf.area, 60.0, 125.0), "a head across its end only");
    assert!(out.value["out_m"].as_f64().unwrap() > 50.0);
    run(&mut s, "history.undo", json!({})).unwrap();
    assert!(s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).is_none());

    let near = run(&mut s, "surface.pier", json!({"steps":[[3,50],[60,50]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    assert!(has(&pier(&s, near).1.area, -2.0, 50.0), "drawn back to the shore");
    let branch = run(&mut s, "surface.pier", json!({"steps":[[30,50],[30,120]],"width":2})).unwrap().value["ids"]["object"].as_u64().unwrap();
    assert!(has(&pier(&s, branch).1.area, 30.0, 100.0), "a branch from the pier");
}

/// A pier needs water, must reach it, start on its shore and not come ashore again: each refused, and
/// nothing changed.
#[test]
fn a_pier_that_misses_the_water_starts_far_out_or_crosses_it_is_refused() {
    let mut dry = town();
    assert!(run(&mut dry, "surface.pier", json!({"steps":[[0,0],[50,0]]})).unwrap_err().contains("no water"));
    let mut s = harbour();
    let before = s.map().unwrap().objects().len();
    for (steps, why) in [
        (json!([[-80, 100], [-20, 100]]), "does not reach the water"),
        (json!([[100, 100], [150, 100]]), "starts out in the water"),
        (json!([[-20, 100], [220, 100]]), "comes ashore again"),
    ] {
        let e = run(&mut s, "surface.pier", json!({"steps":steps})).unwrap_err();
        assert!(e.contains(why), "{steps}: {e}");
    }
    assert_eq!(s.map().unwrap().objects().len(), before);
}

/// A pier into a locked Water layer is refused, saying it is locked, and nothing changes.
#[test]
fn a_pier_on_a_locked_layer_is_refused() {
    let mut s = harbour();
    run(&mut s, "layer.set_locked", json!({"core":"city.water","on":true})).unwrap();
    let before = s.map().unwrap().objects().len();
    let e = run(&mut s, "surface.pier", json!({"steps":[[-20,100],[120,100]]})).unwrap_err();
    assert!(e.to_lowercase().contains("locked"), "{e}");
    assert_eq!(s.map().unwrap().objects().len(), before);
}

/// A pier asked for with its cancel already set answers Cancelled, not a failure, though the water's preparation is
/// what stops it now; that the preparation stops between objects is `derive`'s to show (`build::bridges::tests`).
#[test]
fn a_pier_already_cancelled_stops() {
    let s = harbour();
    let cancel = fantasymapcraft_derive::CancelToken::new();
    cancel.cancel();
    let steps = [fantasymapcraft_geom::GridPoint::new(-20 * 1024, 100 * 1024), fantasymapcraft_geom::GridPoint::new(120 * 1024, 100 * 1024)];
    let r = fantasymapcraft_tools::surface::pier::pier(s.map().unwrap(), &steps, 4.0, 0.0, &cancel);
    assert!(matches!(r, Err(fantasymapcraft_engine::ToolError::Cancelled)), "{:?}", r.map(|_| ()));
}
