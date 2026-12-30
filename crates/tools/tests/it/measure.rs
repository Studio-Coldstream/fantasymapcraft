//! `map.measure` (N-W-12, N-B-10) through the production registry.
use super::*;

fn measured(r: &Registry, s: &mut Session, params: Value) -> Value {
    call(r, s, "map.measure", params).unwrap().value
}

fn near(v: &Value, want: f64) -> bool {
    v.as_f64().is_some_and(|v| (v - want).abs() <= want.abs() * 1e-3)
}

/// A way's legs add up to its length, going round also back to its start; what it says in the map's
/// unit is what the map measures, an area by its square; and ground it goes round twice, or in
/// either direction, counts once.
#[test]
fn a_way_and_an_area_are_measured_in_what_the_map_measures() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new();
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 500})).unwrap();
    let before = hash(&s);
    let way = json!([[0, 0], [300, 0], [300, 400]]);
    let open = measured(&r, &mut s, json!({"steps": way}));
    assert!(near(&open["map_units"]["length"], 700.0) && open["map_units"]["area"].is_null() && open["unit"].is_null(), "{open}");
    assert_eq!(open["map_units"]["legs"], json!([300.0, 400.0]));
    call(&r, &mut s, "map.set_distance", json!({"unit": "miles", "across": 500})).unwrap();
    let round = measured(&r, &mut s, json!({"steps": way, "closed": true}));
    assert_eq!(round["unit"], "miles");
    assert!(near(&round["length"], 600.0) && near(&round["area"], 15_000.0) && near(&round["map_units"]["area"], 60_000.0), "{round}");
    for same in [json!([[300, 400], [300, 0], [0, 0]]), json!([[0, 0], [300, 0], [300, 400], [0, 0], [300, 0], [300, 400]])] {
        assert!(near(&measured(&r, &mut s, json!({"steps": same, "closed": true}))["area"], 15_000.0), "{same}");
    }
    call(&r, &mut s, "map.set_distance", json!({"clear": true})).unwrap();
    assert_eq!(hash(&s), before, "measuring changes nothing");
    for bad in [
        json!({}),
        json!({"steps": [[0, 0]]}),
        json!({"steps": [[0, 0], [1, 1]], "closed": true}),
        json!({"steps": way, "id": 1}),
        json!({"id": 1, "closed": true}),
        json!({"id": 999}),
    ] {
        assert!(call(&r, &mut s, "map.measure", bad.clone()).is_err(), "{bad}");
    }
}

/// A way that crosses itself over and over is refused, not worked out at any cost; as many points
/// round one area are measured.
#[test]
fn a_way_that_crosses_itself_without_end_is_refused_and_a_long_one_measured() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new();
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 500})).unwrap();
    let ring = |turns: f64| -> Vec<[f64; 2]> {
        (0..4096)
            .map(|i| fantasymapcraft_base::canon::canon_sin_cos(f64::from(i) * turns * std::f64::consts::TAU / 4096.0))
            .map(|(y, x)| [400.0 * x, 400.0 * y])
            .collect()
    };
    let round = measured(&r, &mut s, json!({"steps": ring(1.0), "closed": true}));
    assert!(near(&round["map_units"]["area"], std::f64::consts::PI * 160_000.0), "{}", round["map_units"]);
    // Each step goes nearly across, so each leg crosses nearly every other.
    assert!(call(&r, &mut s, "map.measure", json!({"steps": ring(2047.0), "closed": true})).is_err());
}

/// A Battle map's way is said in its cells, and in the feet they stand for.
#[test]
fn a_battle_map_measures_in_cells_and_feet() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new();
    call(&r, &mut s, "map.new", json!({"kind": "battle"})).unwrap();
    let cell = s.map().unwrap().cell_side() as f64 / 1024.0;
    let room = json!([[0, 0], [4.0 * cell, 0], [4.0 * cell, 3.0 * cell], [0, 3.0 * cell]]);
    let out = measured(&r, &mut s, json!({"steps": room, "closed": true}));
    assert!(near(&out["cells"]["length"], 14.0) && near(&out["cells"]["area"], 12.0), "{out}");
    assert!(out["unit"] == "feet" && near(&out["length"], 70.0) && near(&out["area"], 300.0), "{out}");
}

/// A realm is as large as it shows: not where its shape lies on the sea or on a lake.
#[test]
fn a_realm_is_measured_on_land_without_its_lakes() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new();
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 500})).unwrap();
    let square = |x0: f64, y0: f64, x1: f64, y1: f64| json!([[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]]);
    call(&r, &mut s, "land.fill_polygon", json!({"rings": square(-200.0, -200.0, 0.0, 200.0)})).unwrap();
    // An island the realm does not reach.
    call(&r, &mut s, "land.fill_polygon", json!({"rings": square(300.0, 300.0, 400.0, 400.0)})).unwrap();
    let id = call(&r, &mut s, "realm.draw", json!({"name": "Half at sea", "colour": "realm_1", "rings": square(-100.0, -100.0, 100.0, 100.0)})).unwrap();
    let id = id.value["ids"]["object"].as_u64().unwrap();
    let area = |s: &mut Session| measured(&r, s, json!({"id": id}));
    let dry = area(&mut s);
    assert!(near(&dry["map_units"]["area"], 20_000.0) && dry["map_units"]["length"].is_null(), "{dry}");
    // Land beside it, and it is as much larger.
    call(&r, &mut s, "land.fill_polygon", json!({"rings": square(0.0, -200.0, 50.0, 200.0)})).unwrap();
    assert!(near(&area(&mut s)["map_units"]["area"], 30_000.0));
    // An island of 200 by 200 with a lake of 40 by 40 on it, all of it a realm.
    let (mut s, ..) = crate::scatter::island();
    let id = call(&r, &mut s, "realm.draw", json!({"name": "Round the lake", "colour": "realm_1", "rings": square(-50.0, -50.0, 250.0, 250.0)})).unwrap();
    let id = id.value["ids"]["object"].as_u64().unwrap();
    assert!(near(&measured(&r, &mut s, json!({"id": id}))["map_units"]["area"], 40_000.0 - 1_600.0));
}
