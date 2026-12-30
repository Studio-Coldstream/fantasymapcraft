//! A Battle map's wall plan and its grid's units (R7 §3): what doc checks of a plan's shape (the geometry is
//! `battle`'s, run by `format`), that both are additive (maps from before keep their bytes and hashes), and that
//! what they hold is in the map's hash.

use fantasymapcraft_doc::{
    Bookkeeping, CellGrid, CoreKind, DocError, FloorKind, GridUnits, LengthUnit, LoadedMap, Map, MapKind, ObjectContent, OpeningKind, OpeningState, Payload,
    PlanOpening, PlanRoom, PlanWall, WallMaterial, WallPlan,
};
use fantasymapcraft_geom::{CellSize, GridPoint};

use crate::meta;

fn wall(id: u64, a: (i64, i64), b: (i64, i64), left: Option<u64>, right: Option<u64>) -> PlanWall {
    let (a, b) = (GridPoint::new(a.0, a.1), GridPoint::new(b.0, b.1));
    PlanWall { drawn_as: None, id, a, b, support: [a, b], material: WallMaterial::Stone, blocks: true, left, right, free: left.is_none() && right.is_none() }
}

/// Two rooms side by side sharing a wall, with a door on it, and a freestanding wall: a plan `battle` would make.
pub fn two_rooms() -> WallPlan {
    let mut p = WallPlan::empty(16);
    p.walls = vec![
        wall(1, (0, 0), (64, 0), Some(1), None),
        wall(2, (64, 0), (64, 64), Some(1), Some(2)),
        wall(3, (64, 64), (0, 64), Some(1), None),
        wall(4, (0, 64), (0, 0), Some(1), None),
        wall(5, (64, 0), (128, 0), Some(2), None),
        wall(6, (128, 0), (128, 64), Some(2), None),
        wall(7, (128, 64), (64, 64), Some(2), None),
        PlanWall { material: WallMaterial::Timber, blocks: false, ..wall(8, (0, 96), (128, 96), None, None) },
    ];
    p.rooms = vec![PlanRoom { drawn_as: None, id: 1, floor: FloorKind::Flagstone }, PlanRoom { drawn_as: None, id: 2, floor: FloorKind::Planks }];
    p.openings = vec![PlanOpening { id: 1, host: 2, at: 16, width: 16, kind: OpeningKind::Door, state: OpeningState::Locked, faces: None }];
    (p.next_wall, p.next_room, p.next_opening) = (9, 3, 2);
    p
}

/// A Battle map, with a grid of `units` when given, holding `plan`.
pub fn battle(bk: &mut Bookkeeping, units: Option<GridUnits>, plan: Option<WallPlan>) -> Map {
    let grid = CellGrid { size: CellSize::new(10).unwrap(), units };
    let map = Map::new(fantasymapcraft_doc::MapMeta { grid: Some(grid), ..meta(MapKind::Battle) }, bk).unwrap();
    match plan {
        Some(p) => map.with_new_object(CoreKind::BattleWalls, None, ObjectContent::new("Rooms and walls", Payload::WallPlan(p)), bk).unwrap().0,
        None => map,
    }
}

fn digest(bytes: &[u8]) -> String {
    fantasymapcraft_base::blake3::hash(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn reread(map: &Map) -> Map {
    serde_json::from_slice::<LoadedMap>(&serde_json::to_vec(map).unwrap()).unwrap().into_map(&mut Bookkeeping::default()).unwrap()
}

/// Grid units are additive: a Battle map whose grid has none reads and writes back to the bytes and semantic hash
/// it had before they existed. The digests were printed once by the commit this change starts from (a throwaway
/// test on `battle-spike`, a326908b's doc: the same map's `serde_json` bytes' BLAKE3 and semantic hash). Exact
/// values, as a byte compatibility contract is (a departure from rule 28, like the scale numbers' goldens).
#[test]
fn battle_grids_from_before_units_keep_their_bytes_and_hashes() {
    let map = battle(&mut Bookkeeping::default(), None, None);
    let bytes = serde_json::to_vec(&map).unwrap();
    assert_eq!(digest(&crate::as_before(&bytes)), "380608a349e4449c7cfa9716f70859b88a5c6ffa725b40e115e45a543db0f0db");
    assert_eq!(map.semantic_hash().to_string(), "33be193c59f6b2a6d2413dab27dd4907dde1a88d4a8cf53179fceae58fbec508");
    let again = reread(&map);
    assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);
    assert_eq!(again.semantic_hash(), map.semantic_hash());
}

/// What a grid's units and a plan hold is in the hash: each change of one changes it, and the map reads back the same.
#[test]
fn a_grid_s_units_and_every_part_of_a_plan_are_in_the_hash_and_read_back() {
    let five_feet = Some(GridUnits { amount: 5.0, unit: LengthUnit::Feet });
    let base = battle(&mut Bookkeeping::default(), five_feet, Some(two_rooms()));
    assert_eq!(reread(&base).semantic_hash(), base.semantic_hash(), "it reads back");
    let mut variants: Vec<Map> = vec![
        battle(&mut Bookkeeping::default(), None, Some(two_rooms())),
        battle(&mut Bookkeeping::default(), Some(GridUnits { amount: 1.5, unit: LengthUnit::Metres }), Some(two_rooms())),
        battle(&mut Bookkeeping::default(), Some(GridUnits { amount: 5.0, unit: LengthUnit::Metres }), Some(two_rooms())),
        battle(&mut Bookkeeping::default(), five_feet, None),
    ];
    let changes: [fn(&mut WallPlan); 9] = [
        |p| p.walls[7].material = WallMaterial::Stone,
        |p| p.walls[7].blocks = true,
        |p| p.walls[1].right = None,
        |p| p.walls[0].b = GridPoint::new(65, 0),
        |p| p.walls[0].support = [GridPoint::new(0, 0), GridPoint::new(32, 0)],
        |p| p.rooms[1].floor = FloorKind::Grass,
        |p| p.openings[0].state = OpeningState::Open,
        |p| p.openings[0].at = 17,
        |p| p.next_wall = 10,
    ];
    for change in changes {
        let mut plan = two_rooms();
        change(&mut plan);
        variants.push(battle(&mut Bookkeeping::default(), five_feet, Some(plan)));
    }
    for (i, v) in variants.iter().enumerate() {
        assert_ne!(v.semantic_hash(), base.semantic_hash(), "change {i} is not in the hash");
    }
}

/// A named change to a good plan.
type Case = (&'static str, fn(&mut WallPlan));

/// doc refuses plans whose shape is wrong, saying what (the geometry is `battle`'s): each case alone, from a good plan.
#[test]
fn plans_of_the_wrong_shape_are_refused() {
    assert!(two_rooms().validate().is_ok());
    let cases: [Case; 12] = [
        ("a cell too small", |p| p.cell_log2 = 3),
        ("ids out of order", |p| p.walls.swap(0, 1)),
        ("an id not below the next", |p| p.next_room = 2),
        ("an id of 0", |p| p.openings[0].id = 0),
        ("a wall of no length", |p| p.walls[0].b = p.walls[0].a),
        ("one room on both sides", |p| p.walls[1].right = Some(1)),
        ("a wall beside no room, not free", |p| p.walls[0].left = None),
        ("a room the plan lacks", |p| p.walls[0].left = Some(9)),
        ("an opening on no wall", |p| p.openings[0].host = 99),
        ("an opening of no width", |p| p.openings[0].width = 0),
        ("an opening past every wall", |p| p.openings[0].width = i64::MAX),
        ("a point past the plan's reach", |p| p.walls[7].b = GridPoint::new(1 << 40, 0)),
    ];
    for (what, change) in cases {
        let mut plan = two_rooms();
        change(&mut plan);
        let e = plan.validate().unwrap_err();
        assert!(matches!(e, DocError::WallPlan { .. } | DocError::OutOfRange { .. }), "{what}: {e:?}");
        // And a map that holds it is not read.
        let mut json = serde_json::to_value(battle(&mut Bookkeeping::default(), None, Some(two_rooms()))).unwrap();
        let objects = json["objects"].as_array_mut().unwrap();
        objects[0]["content"]["payload"]["wall_plan"] = serde_json::to_value(&plan).unwrap();
        assert!(serde_json::from_value::<LoadedMap>(json).is_err(), "{what}: read");
    }
    // Units out of range are refused too.
    for amount in [0.0, -1.0, 1000.5, f64::NAN] {
        let mut json = serde_json::to_value(battle(&mut Bookkeeping::default(), Some(GridUnits { amount: 5.0, unit: LengthUnit::Feet }), None)).unwrap();
        json["meta"]["grid"]["units"]["amount"] = serde_json::json!(amount);
        assert!(serde_json::from_value::<LoadedMap>(json).is_err(), "units of {amount}");
    }
}

/// A plan's next ids run from 1 to `MAX_PLAN_ID` (review of #883): at the largest the plan is taken, and a map that
/// holds it reads back; 0, one past it and `u64::MAX` are refused, alone and in a map read.
#[test]
fn a_plan_s_next_ids_run_from_one_to_the_largest() {
    use fantasymapcraft_doc::wall_plan::MAX_PLAN_ID;
    let set: [fn(&mut WallPlan, u64); 3] = [|p, n| p.next_wall = n, |p, n| p.next_room = n, |p, n| p.next_opening = n];
    for (i, put) in set.iter().enumerate() {
        let mut top = two_rooms();
        put(&mut top, MAX_PLAN_ID);
        assert!(top.validate().is_ok(), "counter {i} at the largest");
        let map = battle(&mut Bookkeeping::default(), None, Some(top));
        assert_eq!(reread(&map).semantic_hash(), map.semantic_hash(), "counter {i} at the largest reads back");
        let mut empty = WallPlan::empty(16);
        put(&mut empty, MAX_PLAN_ID);
        assert!(empty.validate().is_ok(), "counter {i} at the largest, nothing made");
        for bad in [0, MAX_PLAN_ID + 1, u64::MAX] {
            let mut plan = WallPlan::empty(16);
            put(&mut plan, bad);
            assert!(matches!(plan.validate(), Err(DocError::OutOfRange { .. })), "counter {i} of {bad}");
            let mut json = serde_json::to_value(battle(&mut Bookkeeping::default(), None, Some(two_rooms()))).unwrap();
            json["objects"][0]["content"]["payload"]["wall_plan"] = serde_json::to_value(&plan).unwrap();
            assert!(serde_json::from_value::<LoadedMap>(json).is_err(), "counter {i} of {bad}: read");
        }
    }
}

/// A map holds one wall plan at most (review of #883): a second is refused on reading, inserting (alone or among
/// others), replacing another object with one, and restoring one, each leaving the map as it was.
#[test]
fn a_map_holds_one_wall_plan_at_most() {
    let mut bk = Bookkeeping::default();
    let one = battle(&mut bk, None, Some(two_rooms()));
    let second = || ObjectContent::new("More rooms", Payload::WallPlan(WallPlan::empty(16)));
    let refused = |r: Result<Map, DocError>, what: &str| assert!(matches!(r, Err(DocError::WallPlan { .. })), "{what}: {:?}", r.map(|_| ()));
    refused(one.with_new_object(CoreKind::BattleWalls, None, second(), &mut bk).map(|(m, _)| m), "inserted");
    refused(one.with_new_objects(CoreKind::BattleWalls, None, vec![second()], &mut bk).map(|(m, _)| m), "inserted among others");
    let none = battle(&mut bk, None, None);
    refused(none.with_new_objects(CoreKind::BattleWalls, None, vec![second(), second()], &mut bk).map(|(m, _)| m), "two at once");
    // The plan replaced by a plan is an edit; another object replaced by a plan is a second.
    let plan_id = one.objects().iter().find(|o| matches!(o.payload(), Payload::WallPlan(_))).unwrap().id();
    assert!(one.with_object(plan_id, second(), &mut bk).is_ok(), "the plan edited");
    let symbol = crate::instance(0, None);
    let (two, other) = one.with_new_object(CoreKind::BattleWalls, None, symbol, &mut bk).unwrap();
    refused(two.with_object(other, second(), &mut bk), "another object made a plan");
    // Restoring a deleted plan while another stands.
    let layer = two.layer(CoreKind::BattleWalls).unwrap().insert_into;
    let gone = two.without_object(plan_id).unwrap();
    let (back, _) = gone.with_new_object(CoreKind::BattleWalls, None, second(), &mut bk).unwrap();
    refused(back.with_object_restored(layer, 0, plan_id, ObjectContent::new("Rooms and walls", Payload::WallPlan(two_rooms())), &mut bk), "restored");
    // Several restored at once: a second beside the map's, and two of the batch's own; what went before the refusal is told, as one by one.
    let plan = || ObjectContent::new("Rooms and walls", Payload::WallPlan(two_rooms()));
    let mut taken = 0;
    let batch = vec![(0, other, crate::instance(0, None)), (1, plan_id, plan())];
    let mut told = |map: &Map, batch| map.with_objects_restored_tracked(layer, batch, &mut bk, &mut taken).map_err(|e| (e, taken));
    let bare = back.without_object(other).unwrap();
    assert!(matches!(told(&bare, batch.clone()), Err((DocError::WallPlan { .. }, 1))), "a second plan restored among others");
    let bare = gone.without_object(other).unwrap();
    assert!(told(&bare, batch.clone()).is_ok(), "the plan restored among others");
    let twice = [batch, vec![(2, fantasymapcraft_base::ObjectId::from_raw(900).unwrap(), second())]].concat();
    assert!(matches!(told(&bare, twice), Err((DocError::WallPlan { .. }, 2))), "two plans restored at once");
    // And a map that holds two is not read.
    let mut json = serde_json::to_value(&two).unwrap();
    let objects = json["objects"].as_array_mut().unwrap();
    let i = objects.iter().position(|o| o["id"] == serde_json::json!(other.raw())).unwrap();
    objects[i]["content"]["payload"] = serde_json::json!({ "wall_plan": serde_json::to_value(WallPlan::empty(16)).unwrap() });
    assert!(serde_json::from_value::<LoadedMap>(json).is_err(), "a map of two plans is read");
}

/// The fixed kind remains behavioural data; optional future drawings are retained content,
/// admitted only with a listed package, and absent references preserve all existing encodings.
#[test]
fn future_floor_wall_surface_and_ground_drawings_are_content_with_pinned_packages() {
    use fantasymapcraft_doc::{PackItemRef, PackRef, RefId, Surface, SurfaceKind};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let item = |name| PackItemRef { pack: RefId::new("tests.drawings").unwrap(), id: RefId::new(name).unwrap() };
    let reference = PackRef { id: RefId::new("tests.drawings").unwrap(), version: 1, content_hash: [9; 32], name: Some("Drawings".into()) };
    let mut bk = Bookkeeping::default();
    let base = battle(&mut bk, None, None).with_look(Default::default(), vec![reference]).unwrap();
    let plan = two_rooms();
    let content = |p| ObjectContent::new("Rooms", Payload::WallPlan(p));
    let (base, id) = base.with_new_object(CoreKind::BattleWalls, None, content(plan.clone()), &mut bk).unwrap();
    let mut wall = plan.clone();
    wall.walls[0].drawn_as = Some(item("wall.later"));
    let mut floor = plan.clone();
    floor.rooms[0].drawn_as = Some(item("floor.later"));
    let mut seen = std::collections::BTreeSet::from([base.semantic_hash()]);
    // Another drawing, and the same one elsewhere, is another map.
    let (mut other_wall, mut other_floor, mut next_floor) = (wall.clone(), floor.clone(), plan.clone());
    other_wall.walls[0].drawn_as = Some(item("wall.other"));
    other_floor.rooms[0].drawn_as = Some(item("floor.other"));
    next_floor.rooms[1].drawn_as = Some(item("floor.later"));
    for plan in [wall, floor, other_wall, other_floor, next_floor] {
        let map = base.with_object(id, content(plan.clone()), &mut bk).unwrap();
        assert!(seen.insert(map.semantic_hash()));
        let json = serde_json::to_vec(&map).unwrap();
        let again = reread(&map);
        assert_eq!(again.semantic_hash(), map.semantic_hash());
        assert_eq!(serde_json::to_vec(&again).unwrap(), json);
        assert!(matches!(map.with_look(Default::default(), vec![]), Err(DocError::DrawingPack { .. })));
        let mut bad = serde_json::to_value(&map).unwrap();
        bad["packs"] = serde_json::json!([]);
        assert!(serde_json::from_value::<LoadedMap>(bad).is_err());
    }
    let area = MultiPolygon::new([Polygon::new(
        Ring::new([GridPoint::new(0, 0), GridPoint::new(4096, 0), GridPoint::new(4096, 4096), GridPoint::new(0, 4096)], &Default::default()).unwrap(),
        [],
    )]);
    let mut surface = Surface::new(SurfaceKind::Dirt, area);
    let (map, sid) = base.with_new_object(CoreKind::BattleGround, None, ObjectContent::new("Ground", Payload::Surface(surface.clone())), &mut bk).unwrap();
    surface.drawn_as = Some(item("ground.later"));
    let changed = map.with_object(sid, ObjectContent::new("Ground", Payload::Surface(surface)), &mut bk).unwrap();
    assert_ne!(map.semantic_hash(), changed.semantic_hash());
    let mut settings = base.settings().clone();
    settings.ground_drawn_as = Some(item("map-ground.later"));
    let ground = base.with_settings(settings.clone()).unwrap();
    assert!(seen.insert(ground.semantic_hash()));
    assert_eq!(reread(&ground).semantic_hash(), ground.semantic_hash());
    assert!(matches!(ground.with_look(Default::default(), vec![]), Err(DocError::DrawingPack { .. })));
    let mut bad = serde_json::to_value(&ground).unwrap();
    bad["packs"] = serde_json::json!([]);
    assert!(serde_json::from_value::<LoadedMap>(bad).is_err());
    settings.ground_drawn_as.as_mut().unwrap().pack = RefId::new("not.listed").unwrap();
    assert!(base.with_settings(settings).is_err());
    let absent = battle(&mut Bookkeeping::default(), None, None);
    assert!(!serde_json::to_string(&absent).unwrap().contains("drawn_as"));
}
