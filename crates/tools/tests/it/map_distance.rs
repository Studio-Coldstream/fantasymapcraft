//! Real-world map distance setting (R5 EX3) through the production registry.
use super::*;
use fantasymapcraft_doc::MapDistance;

fn fields(v: &Value) -> (&Value, &Value, &Value, &Value) {
    (&v["unit"], &v["per_mu"], &v["across"], &v["changed"])
}

fn world_with_half(r: &Registry, half_extent_mu: u32) -> Session {
    let mut s = Session::new();
    call(r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": half_extent_mu})).unwrap();
    s
}

#[test]
fn set_distance_by_per_mu_and_by_across_agree_and_undo_and_noop_are_exact() {
    let r = fantasymapcraft_tools::registry().unwrap();
    // Width is 1024 map units: 512 miles across is 0.5 miles per map unit.
    let mut by_across = world_with_half(&r, 512);
    let mut by_per_mu = world_with_half(&r, 512);
    assert_eq!(by_across.map().unwrap().settings().distance, None);
    let initial = hash(&by_across);
    let depth0 = by_across.history().undo_steps().count();

    let out_across = call(&r, &mut by_across, "map.set_distance", json!({"unit": " miles ", "across": 512.0})).unwrap();
    let out_per_mu = call(&r, &mut by_per_mu, "map.set_distance", json!({"unit": "miles", "per_mu": 0.5})).unwrap();

    assert_eq!(fields(&out_across.value), (&json!("miles"), &json!(0.5), &json!(512.0), &json!(true)));
    assert_eq!(fields(&out_per_mu.value), fields(&out_across.value), "setting by per_mu and by across agree");
    let expected = Some(std::sync::Arc::new(MapDistance { unit: "miles".into(), per_mu: 0.5 }));
    assert_eq!(by_across.map().unwrap().settings().distance, expected);
    assert_eq!(by_per_mu.map().unwrap().settings().distance, expected);
    assert_eq!(hash(&by_across), hash(&by_per_mu), "both routes yield the same map content");
    assert_ne!(hash(&by_across), initial);
    assert_eq!(by_across.history().undo_steps().count(), depth0 + 1);

    // Repeating the same setting (even via the other parameter form or untrimmed) adds no undo step.
    let again = call(&r, &mut by_across, "map.set_distance", json!({"unit": "miles", "per_mu": 0.5})).unwrap();
    assert_eq!(fields(&again.value), (&json!("miles"), &json!(0.5), &json!(512.0), &json!(false)));
    assert_eq!(by_across.history().undo_steps().count(), depth0 + 1, "no-op adds no undo step");

    // One undo takes the setting back; redo restores it.
    let after = hash(&by_across);
    call(&r, &mut by_across, "history.undo", json!({})).unwrap();
    assert_eq!(by_across.map().unwrap().settings().distance, None);
    assert_eq!(hash(&by_across), initial);
    call(&r, &mut by_across, "history.redo", json!({})).unwrap();
    assert_eq!(by_across.map().unwrap().settings().distance, expected);
    assert_eq!(hash(&by_across), after);
}

/// The width the command gives back can be given again: it changes nothing, though dividing it
/// does not give the stored number back exactly.
#[test]
fn the_width_read_back_is_no_edit() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = world_with_half(&r, 3);
    let set = call(&r, &mut s, "map.set_distance", json!({"unit": "miles", "per_mu": 0.1})).unwrap();
    let (before, steps) = (hash(&s), s.history().undo_steps().count());
    let again = call(&r, &mut s, "map.set_distance", json!({"unit": "miles", "across": set.value["across"]})).unwrap();
    assert_eq!(again.value["changed"], json!(false));
    assert_eq!((hash(&s), s.history().undo_steps().count()), (before, steps));
}

#[test]
fn clearing_distance_removes_it_in_one_undo_step_and_absent_clear_adds_no_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let initial = hash(&s);
    let depth0 = s.history().undo_steps().count();

    // Clearing when already unset changes nothing and adds no undo step.
    let noop = call(&r, &mut s, "map.set_distance", json!({"clear": true})).unwrap();
    assert_eq!(fields(&noop.value), (&json!(null), &json!(null), &json!(null), &json!(false)));
    assert_eq!(hash(&s), initial);
    assert_eq!(s.history().undo_steps().count(), depth0);

    call(&r, &mut s, "map.set_distance", json!({"unit": "days on foot", "per_mu": 0.125})).unwrap();
    let set_hash = hash(&s);
    assert_eq!(s.history().undo_steps().count(), depth0 + 1);

    let cleared = call(&r, &mut s, "map.set_distance", json!({"clear": true})).unwrap();
    assert_eq!(fields(&cleared.value), (&json!(null), &json!(null), &json!(null), &json!(true)));
    assert_eq!(s.map().unwrap().settings().distance, None);
    assert_eq!(hash(&s), initial);
    assert_eq!(s.history().undo_steps().count(), depth0 + 2);

    // Clearing again adds no step.
    let again = call(&r, &mut s, "map.set_distance", json!({"clear": true})).unwrap();
    assert_eq!(again.value["changed"], false);
    assert_eq!(s.history().undo_steps().count(), depth0 + 2);

    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), set_hash);
    assert_eq!(s.map().unwrap().settings().distance, Some(std::sync::Arc::new(MapDistance { unit: "days on foot".into(), per_mu: 0.125 })));
}

#[test]
fn wrong_distance_parameter_mixes_and_bad_values_are_refused_without_changing_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let before = hash(&s);
    let depth = s.history().undo_steps().count();

    let wrong_mixes = [
        json!({}),
        json!({"clear": false}),
        json!({"clear": true, "unit": "miles"}),
        json!({"clear": true, "per_mu": 1.0}),
        json!({"clear": true, "across": 100.0}),
        json!({"clear": true, "unit": "miles", "per_mu": 1.0}),
        json!({"clear": false, "unit": "miles", "per_mu": 1.0}),
        json!({"unit": "miles"}),
        json!({"per_mu": 1.0}),
        json!({"across": 100.0}),
        json!({"per_mu": 1.0, "across": 100.0}),
        json!({"unit": "miles", "per_mu": 1.0, "across": 100.0}),
    ];
    for params in wrong_mixes {
        let err = call(&r, &mut s, "map.set_distance", params.clone()).unwrap_err();
        let text = format!("{err:?}");
        assert!(text.contains("clear: true") && text.contains("per_mu") && text.contains("across"), "{params}: {text}");
        assert_eq!(hash(&s), before, "{params}");
        assert_eq!(s.history().undo_steps().count(), depth, "{params}");
    }

    let bad_values = [
        json!({"unit": "", "per_mu": 1.0}),
        json!({"unit": "   ", "per_mu": 1.0}),
        json!({"unit": "a\nb", "per_mu": 1.0}),
        json!({"unit": "miles\n", "per_mu": 1.0}),
        json!({"unit": "a\tb", "per_mu": 1.0}),
        json!({"unit": "a\u{2028}b", "per_mu": 1.0}),
        json!({"unit": "a\u{202e}b", "per_mu": 1.0}),
        json!({"unit": "x".repeat(25), "per_mu": 1.0}),
        json!({"unit": "miles", "per_mu": 0.0}),
        json!({"unit": "miles", "per_mu": -1.0}),
        json!({"unit": "miles", "per_mu": 1e-7}),
        json!({"unit": "miles", "per_mu": 1e6 + 1.0}),
        json!({"unit": "miles", "across": 0.0}),
        json!({"unit": "miles", "across": -10.0}),
        // Default extent is 2048 mu wide: these divide outside 1e-6..=1e6.
        json!({"unit": "miles", "across": 1e-4}),
        json!({"unit": "miles", "across": 1e10}),
    ];
    for params in bad_values {
        assert!(call(&r, &mut s, "map.set_distance", params.clone()).is_err(), "{params}");
        assert_eq!(hash(&s), before, "{params}");
        assert_eq!(s.history().undo_steps().count(), depth, "{params}");
    }
}

#[test]
fn distance_change_replays_from_the_journal() {
    use fantasymapcraft_testkit::memfs::MemFs;
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let fs = MemFs::new();
    s.attach(super::durability::owned(&fs), super::durability::options()).unwrap();
    call(&r, &mut s, "map.set_distance", json!({"unit": "km", "across": 2048.0})).unwrap();
    let after = hash(&s);
    drop(s);
    fs.reboot();
    let (recovered, _) = Session::recover(super::durability::owned(&fs), None, super::durability::options()).unwrap();
    assert_eq!(hash(&recovered), after);
    assert_eq!(recovered.map().unwrap().settings().distance, Some(std::sync::Arc::new(MapDistance { unit: "km".into(), per_mu: 1.0 })));
}
