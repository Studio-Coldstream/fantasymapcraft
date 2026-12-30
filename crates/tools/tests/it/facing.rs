//! `symbol.place`'s `face_street` (R6 C3): a building beside a street turns its front to it and
//! stands at its edge.

use super::*;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Explain, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::object::ROTATION_STEPS;
use fantasymapcraft_doc::{CoreKind, MapKind, Payload, Xform};
use fantasymapcraft_tools::facing::{REACH_MU, SET_BACK_MU, SNAP_MU};
use fantasymapcraft_tools::packs::{city_market_town_pack, host_look, host_packs};

const HOUSE: &str = "house-medium.1";

pub fn town() -> Session {
    let mut s = Session::new().with_look(host_look(MapKind::City).unwrap()).with_packs(host_packs().unwrap());
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "map.new", json!({"kind":"city","seed":4})).unwrap();
    s
}

pub fn street(s: &mut Session, class: &str, steps: Value) -> u64 {
    let params = json!({"class":class,"curve":"straight","steps":steps});
    call(&fantasymapcraft_tools::registry().unwrap(), s, "route.draw", params).unwrap().value["ids"]["object"].as_u64().unwrap()
}

/// Places a house at `at` facing the street: its transform and the street it faces.
fn house(s: &mut Session, at: [f64; 2]) -> (Xform, Option<u64>) {
    let params = json!({"item":HOUSE,"x":at[0],"y":at[1],"face_street":true});
    let value = call(&fantasymapcraft_tools::registry().unwrap(), s, "symbol.place", params).unwrap().value;
    let id = ObjectId::from_raw(value["ids"]["object"].as_u64().unwrap()).unwrap();
    let Payload::Instance { xform, .. } = s.map().unwrap().object(id).unwrap().payload() else { panic!("a symbol") };
    (*xform, value["faces"].as_u64())
}

/// The house's footprint corners on the map (map units), back left first, clockwise: the last two
/// are its front.
fn corners(s: &Session, x: &Xform) -> Vec<[f64; 2]> {
    let pack = city_market_town_pack().unwrap();
    let symbol = pack.symbols().find(|i| i.id().as_str() == HOUSE).unwrap();
    let map = s.map().unwrap();
    let layer = map.layer(CoreKind::CityBuildings).unwrap().insert_into;
    let k = symbol.info().default_size as f64 / symbol.size().x as f64 * map.effective_scale(layer, false) / QUANTA_PER_MU as f64;
    let points: Vec<_> = symbol.footprint().rings().flat_map(|r| r.points()).collect();
    let (x0, x1) = (points.iter().map(|p| p.x).min().unwrap(), points.iter().map(|p| p.x).max().unwrap());
    let (y0, y1) = (points.iter().map(|p| p.y).min().unwrap(), points.iter().map(|p| p.y).max().unwrap());
    let (sin, cos) = canon_sin_cos(f64::from(x.rotation) / f64::from(ROTATION_STEPS));
    let at = x.point().to_mu();
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        .map(|p| [(p[0] - symbol.anchor().x) as f64 * k, (p[1] - symbol.anchor().y) as f64 * k])
        .map(|[dx, dy]| [at.0.0 + dx * cos - dy * sin, at.1.0 + dx * sin + dy * cos])
        .to_vec()
}

/// A house put in a street or just beside it, on either side and at any angle, stands with its whole front
/// along the street's edge and the rest of it away from the street; one put on the street's very
/// middle too. An alley's edge is nearer its middle than a main street's.
#[test]
fn a_house_by_a_street_turns_to_it_and_stands_at_its_edge() {
    for (class, half) in [("main_street", 12.0 * 1.024), ("alley", 3.5 * 1.024)] {
        for angle in [0.0f64, 17.0, 90.0, 133.0, 201.5] {
            let (sin, cos) = canon_sin_cos(angle / 360.0);
            let mut s = town();
            let id = street(&mut s, class, json!([[-300.0 * cos, -300.0 * sin], [300.0 * cos, 300.0 * sin]]));
            for (along, away) in [(0.0, 12.0), (40.0, -12.0), (-90.0, 4.0), (-60.0, -9.0), (100.0, 0.0)] {
                let (x, faces) = house(&mut s, [along * cos - away * sin, along * sin + away * cos]);
                assert_eq!(faces, Some(id));
                let off: Vec<f64> = corners(&s, &x).iter().map(|p| p[1] * cos - p[0] * sin).collect();
                let side = off[0].signum();
                assert!(away == 0.0 || side == away.signum(), "{class} {angle} {away}: on the side it was put: {off:?}");
                for front in &off[2..] {
                    assert!((front * side - half - SET_BACK_MU).abs() < 0.05, "{class} {angle} {away}: front at the edge: {off:?}");
                }
                assert!(off[0] * side > off[3] * side + 5.0, "{class} {angle} {away}: its back is away from the street: {off:?}");
            }
        }
    }
}

/// With room for a front yard (D249) a house stays where it was put and only turns; past the reach it
/// is placed as given, as it is beside a trail or with no street at all.
#[test]
fn a_house_with_a_front_yard_only_turns_and_a_far_one_is_placed_as_given() {
    let mut s = town();
    assert_eq!(house(&mut s, [0.0, 0.0]), (Xform::at(fantasymapcraft_geom::GridPoint::new(0, 0)), None));
    street(&mut s, "trail", json!([[-300, 5], [300, 5]]));
    assert_eq!(house(&mut s, [0.0, 0.0]).1, None, "a trail is no street");
    let id = street(&mut s, "street", json!([[-300, -200], [300, -200]]));
    let half = 7.0 * 1.024;
    let front = {
        let (x, _) = house(&mut s, [20.0, -200.0 + half]);
        x.point().to_mu().1.0 - corners(&s, &x)[2][1]
    };
    let yard = 2.0 * SNAP_MU;
    for (gap, kept) in [(yard, true), (SNAP_MU / 2.0, false)] {
        let y = -200.0 + half + SET_BACK_MU + gap + front;
        let (x, faces) = house(&mut s, [20.0, y]);
        assert_eq!((x.point().to_mu().1.0 - y).abs() < 0.01, kept, "a gap of {gap}");
        assert_eq!((u32::from(x.rotation), faces), (ROTATION_STEPS / 2, Some(id)), "its front looks up to the street");
    }
    let far = -200.0 + REACH_MU + 20.0;
    assert_eq!(
        house(&mut s, [20.0, far]),
        (Xform { x: 20 * QUANTA_PER_MU, ..Xform::at(fantasymapcraft_geom::GridPoint::new(0, (far * 1024.0) as i64)) }, None)
    );
}

/// Between two streets the nearer edge wins, not the nearer middle; a smooth street is faced along
/// the curve it is drawn with.
#[test]
fn the_nearest_edge_is_faced_along_the_curve_as_drawn() {
    let mut s = town();
    let main = street(&mut s, "main_street", json!([[-300, 0], [300, 0]]));
    let alley = street(&mut s, "alley", json!([[-300, 40], [300, 40]]));
    assert_eq!(house(&mut s, [0.0, 21.0]).1, Some(main));
    assert_eq!(house(&mut s, [0.0, 28.0]).1, Some(alley));

    let mut s = town();
    let params = json!({"class":"street","steps":[[-200, 0], [0, -120], [200, 0]]});
    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "route.draw", params).unwrap();
    let (top, _) = house(&mut s, [0.0, -150.0]);
    let (left, _) = house(&mut s, [-110.0, -110.0]);
    assert!(top.rotation < 400 || u32::from(top.rotation) > ROTATION_STEPS - 400, "square to the top of the bend: {}", top.rotation);
    assert!(u32::from(left.rotation) > ROTATION_STEPS * 3 / 4 && u32::from(left.rotation) < ROTATION_STEPS - 400, "turned with the slope: {}", left.rotation);
}

#[test]
fn facing_a_street_and_a_rotation_are_not_both_taken() {
    let mut s = town();
    let params = json!({"item":HOUSE,"x":0,"y":0,"face_street":true,"rotation":10});
    let refused = call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "symbol.place", params).unwrap_err().error.message().english();
    assert!(refused.contains("rotation") && refused.contains("face_street"), "{refused}");
}

/// D272: houses placed together along a street each stand as one placed alone does, and the answer says where.
#[test]
fn houses_placed_together_each_face_their_street() {
    let mut s = town();
    street(&mut s, "street", json!([[-200, 0], [200, 0]]));
    street(&mut s, "alley", json!([[0, -200], [0, 0]]));
    let at = [[-60.0, 9.0], [40.0, -9.0], [-6.0, -80.0], [0.0, 900.0]];
    let mut alone = s.clone();
    let each: Vec<(Xform, Option<u64>)> = at.iter().map(|&p| house(&mut alone, p)).collect();
    let more: Vec<Value> = at[1..].iter().map(|p| json!({"x":p[0],"y":p[1]})).collect();
    let params = json!({"item":HOUSE,"x":at[0][0],"y":at[0][1],"face_street":true,"more":more});
    let value = call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "symbol.place", params).unwrap().value;
    let map = s.map().unwrap();
    let ids = value["ids"]["objects"].as_array().unwrap();
    let said: Vec<&Value> = std::iter::once(&value).chain(value["more"].as_array().unwrap()).collect();
    assert_eq!((ids.len(), said.len()), (at.len(), at.len()));
    for ((id, said), (x, faces)) in ids.iter().zip(said).zip(each) {
        let Payload::Instance { xform, .. } = map.object(ObjectId::from_raw(id.as_u64().unwrap()).unwrap()).unwrap().payload() else { panic!("a symbol") };
        assert_eq!((*xform, said["faces"].as_u64()), (x, faces));
        assert_eq!(said["at"], json!([x.point().to_mu().0.0, x.point().to_mu().1.0]));
    }
}
