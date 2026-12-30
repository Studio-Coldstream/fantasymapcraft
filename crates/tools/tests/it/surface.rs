//! `surface.draw` (R6 C2): an outline to a stored area, where each kind goes, and what reads it.

use super::*;
use crate::facing::town;
use fantasymapcraft_doc::{CoreKind, Payload, Surface};
use fantasymapcraft_geom::GridRect;

fn draw(s: &mut Session, params: Value) -> (u64, Surface) {
    let id = call(&fantasymapcraft_tools::registry().unwrap(), s, "surface.draw", params).unwrap().value["ids"]["object"].as_u64().unwrap();
    (id, stored(s, id))
}

fn stored(s: &Session, id: u64) -> Surface {
    let Payload::Surface(surface) = s.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap().payload() else {
        panic!("an area")
    };
    surface.clone()
}

/// Twice the area, in square map units.
fn size(s: &Surface) -> f64 {
    s.area.rings().map(|r| r.twice_area() as f64).sum::<f64>().abs() / (1024.0 * 1024.0)
}

const BOX: [[i64; 2]; 4] = [[0, 0], [100, 0], [100, 60], [0, 60]];

#[test]
fn each_kind_goes_into_its_own_layer_and_a_wrong_layer_is_refused() {
    let mut s = town();
    for (kind, core) in [
        ("square", CoreKind::CityStreets),
        ("garden", CoreKind::CityGround),
        ("field", CoreKind::CityGround),
        ("water", CoreKind::CityWater),
        ("quay", CoreKind::CityWater),
    ] {
        let (id, _) = draw(&mut s, json!({"kind":kind,"outline":BOX}));
        let map = s.map().unwrap();
        let holds = map.layer(core).unwrap().nodes.iter().any(|n| n.objects().iter().any(|o| o.raw() == id));
        assert!(holds, "{kind}");
    }
    let r = fantasymapcraft_tools::registry().unwrap();
    for bad in [
        json!({"kind":"water","outline":BOX,"core":"city.buildings"}),
        json!({"kind":"water","outline":[[0,0],[10,0],[20,0]]}),
        json!({"kind":"water","outline":BOX,"holes":[[[-10,-10],[200,-10],[200,200],[-10,200]]]}),
    ] {
        let before = s.map().unwrap().semantic_hash();
        assert!(call(&r, &mut s, "surface.draw", bad.clone()).is_err(), "{bad}");
        assert_eq!(s.map().unwrap().semantic_hash(), before);
    }
}

/// A smooth ring is round everywhere, its first point included, goes through its points whichever
/// comes first, and a hole is taken out whichever way its points run.
#[test]
fn a_smooth_outline_has_no_corner_and_holes_are_taken_out_either_way_round() {
    let mut s = town();
    let round = [[0, -50], [50, 0], [0, 50], [-50, 0]];
    let straight = size(&draw(&mut s, json!({"kind":"garden","outline":round})).1);
    let (_, smooth) = draw(&mut s, json!({"kind":"garden","outline":round,"curve":"smooth"}));
    assert!(size(&smooth) > straight * 1.05, "it bulges out");
    let turned = [[50, 0], [0, 50], [-50, 0], [0, -50]];
    assert_eq!(draw(&mut s, json!({"kind":"garden","outline":turned,"curve":"smooth"})).1, smooth, "whichever point is first");

    let hole = [[10, 10], [40, 10], [40, 40], [10, 40]];
    let reversed: Vec<_> = hole.iter().rev().collect();
    let with = |s: &mut Session, hole: Value| draw(s, json!({"kind":"field","outline":BOX,"holes":[hole]})).1;
    let one = with(&mut s, json!(hole));
    assert_eq!(one, with(&mut s, json!(reversed)));
    assert!((size(&one) - (2.0 * 100.0 * 60.0 - 2.0 * 30.0 * 30.0)).abs() < 1e-6);
}

/// Symbols that keep off the water layer keep off a drawn harbour.
#[test]
fn a_fill_keeps_off_drawn_water_and_an_area_moves_and_joins_a_group() {
    let mut s = town();
    let r = fantasymapcraft_tools::registry().unwrap();
    let fill = |s: &mut Session| {
        let params =
            json!({"polygon":[[[0,0],[200,0],[200,200],[0,200]]],"mix":[{"slot":"town.tree"}],"avoid":[{"core":"city.water"}],"seed":3,"core":"city.ground"});
        let id = call(&r, s, "scatter.fill", params).unwrap().value["ids"]["object"].as_u64().unwrap();
        let map = s.map().unwrap();
        let at = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { xform, area: Some((f, _)), .. } if f.raw() == id => Some(xform.point().to_mu()),
            _ => None,
        };
        map.objects().iter().filter_map(|o| at(o)).filter(|p| p.0.0 < 100.0).count()
    };
    assert!(fill(&mut s) > 0);
    let (water, before) = draw(&mut s, json!({"kind":"water","outline":[[-10,-10],[100,-10],[100,210],[-10,210]]}));
    assert_eq!(fill(&mut s), 0, "none stands in the water");

    call(&r, &mut s, "object.move", json!({"ids":[water],"offset":[50,-20]})).unwrap();
    let after = stored(&s, water);
    let (a, b) = (before.area.bounds().unwrap().min(), after.area.bounds().unwrap().min());
    assert_eq!((b.x - a.x, b.y - a.y, size(&after)), (50 * 1024, -20 * 1024, size(&before)));
    let (quay, _) = draw(&mut s, json!({"kind":"quay","outline":BOX}));
    call(&r, &mut s, "layer.group", json!({"ids":[water,quay],"name":"Harbour"})).unwrap();
}

/// An area in two far parts is inside a lasso only when both are, though an index made round one
/// part holds only that one.
#[test]
fn an_area_in_two_far_parts_is_inside_only_when_both_are() {
    let mut s = town();
    // Two squares, joined by a line gone along both ways.
    let outline = json!([[-900, 0], [-850, 0], [-850, 50], [-850, 0], [850, 0], [900, 0], [900, 50], [850, 50], [850, 0], [-850, 0], [-850, 50], [-900, 50]]);
    let (id, area) = draw(&mut s, json!({"kind":"garden","outline":outline}));
    assert_eq!(area.area.polygons().len(), 2);
    let near = [[-950.0, -50.0], [-800.0, -50.0], [-800.0, 100.0], [-950.0, 100.0]];
    let both = [[-950.0, -50.0], [950.0, -50.0], [950.0, 100.0], [-950.0, 100.0]];
    for (ring, inside) in [(near, vec![]), (both, vec![id])] {
        let area = GridRect::bounding(ring.map(|[x, y]| super::select::grid_point(x, y))).unwrap();
        let shape = super::select::ring_shape(&s, &ring);
        assert_eq!(super::select::canvas_within(&s, area, &shape)[0], inside, "{ring:?}");
    }
}
