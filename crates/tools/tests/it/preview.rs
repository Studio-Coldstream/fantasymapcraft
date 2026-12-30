//! §3.4's stamp: Keep commits what was previewed while its stamp holds, and is refused with
//! `base_changed` when what it read changed, or as a bad parameter for other parameters.
use super::*;
use crate::world::{ids, quick};
use fantasymapcraft_engine::ToolError;

#[test]
fn a_keep_after_the_generated_land_changed_is_refused_with_base_changed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let (object, _) = ids(&call(&r, &mut s, "world.generate", quick(json!({"seed":1}))).unwrap());
    let ask = quick(json!({"seed":2,"replace":true}));
    let shown = call(&r, &mut s, "world.preview", ask.clone()).unwrap().value;
    let keep = |shown: &Value| {
        let mut p = ask.clone();
        p["stamp"] = shown["stamp"].clone();
        p
    };
    // The generated land it would replace changes in between: land made on top of it.
    call(&r, &mut s, "land.outline", json!({"sketch":[[-90,-90],[90,-90],[90,90],[-90,90]],"band":10,"seed":3,"into":object})).unwrap();
    let before = hash(&s);
    let refusal = call(&r, &mut s, "world.generate", keep(&shown)).unwrap_err();
    assert_eq!(refusal.error, ToolError::BaseChanged);
    assert_eq!(hash(&s), before, "nothing is committed over the change");
    // Previewed again, it is kept.
    let shown = call(&r, &mut s, "world.preview", ask.clone()).unwrap().value;
    call(&r, &mut s, "world.generate", keep(&shown)).unwrap();
    assert_ne!(hash(&s), before);
}

#[test]
fn a_stamp_kept_with_other_parameters_is_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let shown = call(&r, &mut s, "world.preview", quick(json!({"seed":2}))).unwrap().value;
    let before = hash(&s);
    let mut other = quick(json!({"roughness":0.9}));
    other["stamp"] = shown["stamp"].clone();
    assert!(matches!(call(&r, &mut s, "world.generate", other).unwrap_err().error, ToolError::BadParams { .. }));
    let mut seed = quick(json!({"seed":3}));
    seed["stamp"] = shown["stamp"].clone();
    assert!(matches!(call(&r, &mut s, "world.generate", seed).unwrap_err().error, ToolError::BadParams { .. }));
    // A stamp of another recipe version is another base.
    let mut older = quick(json!({}));
    older["stamp"] = shown["stamp"].clone();
    older["stamp"]["recipe_version"] = json!(1);
    assert_eq!(call(&r, &mut s, "world.generate", older).unwrap_err().error, ToolError::BaseChanged);
    assert_eq!(hash(&s), before);
}

#[test]
fn a_keep_on_another_map_is_refused_with_base_changed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut a = session();
    let shown = call(&r, &mut a, "world.preview", quick(json!({"seed":2}))).unwrap().value;
    // Another map, of another extent: the same parameters and seed would make other land.
    let mut b = Session::new();
    call(&r, &mut b, "map.new", json!({"kind":"world","half_extent_mu":512})).unwrap();
    let before = hash(&b);
    let mut keep = quick(json!({}));
    keep["stamp"] = shown["stamp"].clone();
    assert_eq!(call(&r, &mut b, "world.generate", keep).unwrap_err().error, ToolError::BaseChanged);
    let sketch = json!({"sketch":[[0,0],[100,0],[100,80],[0,80]],"band":5,"seed":1});
    let shown = call(&r, &mut a, "land.outline_preview", sketch.clone()).unwrap().value;
    let mut keep = sketch;
    keep["stamp"] = shown["stamp"].clone();
    assert_eq!(call(&r, &mut b, "land.outline", keep).unwrap_err().error, ToolError::BaseChanged);
    assert_eq!(hash(&b), before);
}

#[test]
fn a_keep_after_its_target_was_deleted_or_locked_is_refused_with_base_changed() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let sketch = json!({"sketch":[[0,0],[100,0],[100,80],[0,80]],"band":5,"seed":1});
    let changes: [fn(&Registry, &mut Session, u64); 2] = [
        |r, s, id| drop(call(r, s, "object.delete", json!({"ids":[id]})).unwrap()),
        |r, s, _| drop(call(r, s, "layer.set_locked", json!({"core":"world.land","on":true})).unwrap()),
    ];
    for change in changes {
        for (preview, edit, params) in [("world.preview", "world.generate", quick(json!({"seed":2}))), ("land.outline_preview", "land.outline", sketch.clone())]
        {
            let mut s = session();
            let target = square(&mut s);
            let mut params = params;
            params["into"] = json!(target);
            let shown = call(&r, &mut s, preview, params.clone()).unwrap().value;
            change(&r, &mut s, target);
            let before = hash(&s);
            params["stamp"] = shown["stamp"].clone();
            assert_eq!(call(&r, &mut s, edit, params).unwrap_err().error, ToolError::BaseChanged, "{edit}");
            assert_eq!(hash(&s), before);
        }
    }
}

/// E3.3 (SC4): a scatter edit's Keep after the land under it changed (a stroke painted more of
/// it, or land erased) is refused with `base_changed`, for fills, sprays and re-derivations kept
/// on land; previewed again, it is kept.
#[test]
fn a_keep_after_the_land_changed_is_refused_with_base_changed() {
    use crate::scatter::{forest, island, rect, stroke};
    let r = fantasymapcraft_tools::registry().unwrap();
    let (mut s, _, _) = island();
    let fill = call(&r, &mut s, "scatter.fill", forest(json!([rect(0.0, 0.0, 300.0, 200.0)]), 2)).unwrap().value["fill"].as_u64().unwrap();
    let edits = [
        ("scatter.fill", "fill", forest(json!([rect(-50.0, -50.0, 300.0, 250.0)]), 3)),
        ("scatter.spray", "spray", stroke([10.0, 30.0], [190.0, 150.0], 4)),
        ("scatter.rederive", "rederive", json!({"fill":fill})),
        ("scatter.update", "update", json!({"fill":fill,"spacing":7})),
    ];
    let land_changes: [fn(&Registry, &mut Session); 2] = [
        |r, s| drop(call(r, s, "land.fill_polygon", json!({"rings":[rect(200.0, 0.0, 300.0, 200.0)]})).unwrap()),
        |r, s| {
            drop(
                call(r, s, "layer.add", json!({"core":"world.land","name":"Shoals"}))
                    .and_then(|out| {
                        let layer = out.value["ids"]["layer"].clone();
                        call(r, s, "land.fill_polygon", json!({"rings":[rect(20.0, 20.0, 40.0, 40.0)],"layer":layer}))
                    })
                    .unwrap(),
            )
        },
    ];
    for change in land_changes {
        for (edit, kind, params) in &edits {
            let mut s = s.clone();
            let shown = call(&r, &mut s, "scatter.preview", json!({ *kind: params })).unwrap().value;
            change(&r, &mut s);
            let before = hash(&s);
            let mut keep = params.clone();
            keep["stamp"] = shown["stamp"].clone();
            assert_eq!(call(&r, &mut s, edit, keep.clone()).unwrap_err().error, ToolError::BaseChanged, "{edit}");
            assert_eq!(hash(&s), before, "nothing is committed over the change");
            let shown = call(&r, &mut s, "scatter.preview", json!({ *kind: params })).unwrap().value;
            keep["stamp"] = shown["stamp"].clone();
            let made = call(&r, &mut s, edit, keep).unwrap().value;
            assert_eq!(made["digest"], shown["digest"], "{edit}: kept as previewed again");
        }
    }
}
