//! `finish.travel_grid` (N-W-16) through the production registry.
use super::*;
use fantasymapcraft_doc::GridShape;

fn grid(s: &Session) -> Option<fantasymapcraft_doc::TravelGrid> {
    s.map().unwrap().settings().travel_grid
}

/// A map has one grid, changed in place, each time one step; taking it away gives the map it was.
#[test]
fn a_map_has_one_travel_grid_that_keeps_what_it_is_not_told() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new();
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    let without = hash(&s);
    let steps = |s: &Session| s.history().undo_steps().count();
    let before = steps(&s);
    // A new one is of a round size, and covers the page with cells to count.
    let out = call(&r, &mut s, "finish.travel_grid", json!({})).unwrap().value;
    let columns = out["grid"]["columns"].as_u64().unwrap();
    assert!((8..=26).contains(&columns) && out["grid"]["distance"].is_null(), "{out}");
    let new = grid(&s).unwrap();
    assert!(new.shape == GridShape::HexPointed && !new.numbers);
    // With a unit its size is a distance in it, and stays what it is as other things change.
    call(&r, &mut s, "map.set_distance", json!({"unit": "miles", "across": 700})).unwrap();
    let out = call(&r, &mut s, "finish.travel_grid", json!({"distance": 35, "numbers": true})).unwrap().value;
    assert_eq!((&out["grid"]["columns"], &out["grid"]["distance"]), (&json!(20), &json!(35.0)));
    let sized = grid(&s).unwrap();
    assert_eq!(call(&r, &mut s, "finish.travel_grid", json!({"distance": 35})).unwrap().value["changed"], false);
    call(&r, &mut s, "finish.travel_grid", json!({"shape": "square", "opacity": 80})).unwrap();
    let last = grid(&s).unwrap();
    assert_eq!((last.shape, last.opacity, last.cell_mu, last.numbers), (GridShape::Square, 80, sized.cell_mu, true));
    call(&r, &mut s, "map.set_distance", json!({"clear": true})).unwrap();
    assert_eq!(call(&r, &mut s, "finish.travel_grid", json!({"remove": true})).unwrap().value["changed"], true);
    assert_eq!((hash(&s), steps(&s) - before), (without, 6));
    assert_eq!(call(&r, &mut s, "finish.travel_grid", json!({"remove": true})).unwrap().value["changed"], false);
}

/// A grid too fine for the page is refused with a size that is taken; a distance needs a unit; and
/// only a World map has a travel grid.
#[test]
fn a_travel_grid_that_would_not_be_drawn_is_refused_with_one_that_would() {
    let r = fantasymapcraft_tools::registry().unwrap();
    for half in [100, 512, 3000] {
        for shape in ["square", "hex_pointed", "hex_flat"] {
            let mut s = Session::new();
            call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": half})).unwrap();
            let refused = call(&r, &mut s, "finish.travel_grid", json!({"shape": shape, "size": 0.5})).unwrap_err().to_string();
            assert!(grid(&s).is_none() && refused.contains("map units"), "{refused}");
            let least: f64 = refused.split("at least ").nth(1).unwrap().split(' ').next().unwrap().replace(',', "").parse().unwrap();
            call(&r, &mut s, "finish.travel_grid", json!({"shape": shape, "size": least})).unwrap();
            assert!(call(&r, &mut s, "finish.travel_grid", json!({"distance": 20})).is_err(), "nothing measured yet");
            assert!(call(&r, &mut s, "finish.travel_grid", json!({"size": half * 2 + 1})).is_err(), "larger than the page");
            call(&r, &mut s, "finish.travel_grid", json!({"size": half * 2})).unwrap();
        }
    }
    let mut s = Session::new();
    call(&r, &mut s, "map.new", json!({"kind": "city"})).unwrap();
    assert!(call(&r, &mut s, "finish.travel_grid", json!({})).is_err());
}

/// A grid is moved by map units or by the map's own, either way, and by a whole cell more it is where it was; at the frame a
/// whole cell stands in its inner corner. It stays moved as other things change, and one put back is the grid it was.
#[test]
fn a_travel_grid_is_moved_and_started_at_the_frame() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = Session::new();
    call(&r, &mut s, "map.new", json!({"kind": "world", "half_extent_mu": 512})).unwrap();
    let set = |s: &mut Session, params: Value| call(&r, s, "finish.travel_grid", params).unwrap().value;
    set(&mut s, json!({"shape": "square", "size": 64}));
    let still = hash(&s);
    assert!(call(&r, &mut s, "finish.travel_grid", json!({"offset_distance": [1, 1]})).is_err(), "nothing measured yet");
    assert!(call(&r, &mut s, "finish.travel_grid", json!({"at_frame": true})).is_err(), "no frame");
    assert_eq!(set(&mut s, json!({"offset": [80, -16]}))["grid"]["offset"], json!([16.0, 48.0]));
    let moved = grid(&s).unwrap();
    assert_eq!(set(&mut s, json!({"offset": [-48, 112]}))["changed"], false);
    call(&r, &mut s, "map.set_distance", json!({"unit": "miles", "across": 2048})).unwrap();
    let out = set(&mut s, json!({"offset_distance": [32, 96]}));
    assert_eq!((&out["changed"], &out["grid"]["offset_distance"]), (&json!(false), &json!([32.0, 96.0])));
    set(&mut s, json!({"numbers": true}));
    assert_eq!(grid(&s).unwrap().offset_mu, moved.offset_mu);
    set(&mut s, json!({"numbers": false, "offset": [0, 0]}));
    call(&r, &mut s, "map.set_distance", json!({"clear": true})).unwrap();
    assert_eq!(hash(&s), still);

    call(&r, &mut s, "finish.frame", json!({"style": "double", "inset": 20})).unwrap();
    for shape in ["square", "hex_pointed", "hex_flat"] {
        set(&mut s, json!({"shape": shape, "at_frame": true}));
        let (map, grid) = (s.map().unwrap(), grid(&s).unwrap());
        let inside = fantasymapcraft_derive::frame_inside(map).unwrap().min();
        let corner = (inside.x - map.meta().extent.min().x, inside.y - map.meta().extent.min().y);
        // The corner is a step or none from the first cell's.
        let (x, y) = (corner.0 as f64 - grid.offset().0, corner.1 as f64 - grid.offset().1);
        assert!(x.abs() < 2.0 && y.abs() < 2.0, "{shape}: {x} {y}");
    }
    // Two places at once, or one past all pages, are refused.
    for bad in
        [json!({"offset": [1, 1], "at_frame": true}), json!({"offset": [1e300, 0]}), json!({"at_frame": false}), json!({"remove": true, "offset": [1, 1]})]
    {
        assert!(call(&r, &mut s, "finish.travel_grid", bad.clone()).is_err(), "{bad}");
    }
}
