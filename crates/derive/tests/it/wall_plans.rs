//! A Battle map's wall plan in the list (R7 §3): its rooms' floors, its walls as bands on their lines and its
//! openings as gaps in them, in the look's Floors and Walls colours, one group for the plan's object.

use fantasymapcraft_base::{Limits, MapId, Seed};
use fantasymapcraft_battle::{OpeningKind, OpeningState, Plan, Style, ops, stored};
use fantasymapcraft_derive::{Notice, Paint};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, Payload, WallPlan};
use fantasymapcraft_geom::GridPoint;

use super::lines::inside;
use super::surfaces::drawn;
use super::{add, build, extent, look};

pub const LOOK: &str = r##"
id = "battle"
name = "Battle"
mode = "battle"

[styles."battle.floors"]
fill = "#e4ddcc"

[styles."battle.walls"]
ink = "#2e2a24"
"##;

/// A plan's cell: `2^16` quanta, so a sub-cell is `2^12` quanta.
pub const CELL_LOG2: u32 = 16;
const SUB_Q: f64 = 4096.0;

pub fn battle(bk: &mut Bookkeeping) -> Map {
    let meta = MapMeta {
        id: MapId::from_bytes([9; 16]),
        kind: MapKind::Battle,
        title: "Untitled".into(),
        extent: extent(),
        seed: Seed(1),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    Map::new(meta, bk).unwrap()
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<GridPoint> {
    vec![GridPoint::new(x0, y0), GridPoint::new(x1, y0), GridPoint::new(x1, y1), GridPoint::new(x0, y1)]
}

/// Two rooms side by side sharing a wall, with a door on it: the plan and the door's middle, in sub-cells.
pub fn two_rooms() -> (Plan, (f64, f64)) {
    let (plan, _, _) = ops::draw_room(&Plan::new(), &rect(0, 0, 64, 64), Style(0), 0).unwrap();
    let (plan, _, _) = ops::draw_room(&plan, &rect(64, 0, 128, 64), Style(1), 1).unwrap();
    let (id, w) = plan.walls().iter().find(|(_, w)| w.left.is_some() && w.right.is_some()).map(|(id, w)| (*id, *w)).unwrap();
    let (plan, _) = ops::place_opening(&plan, id, 16, 16, OpeningKind::Door).unwrap();
    let t = 24.0 / fantasymapcraft_battle::grid::length(w.a, w.b) as f64;
    let mid = (w.a.x as f64 + (w.b.x - w.a.x) as f64 * t, w.a.y as f64 + (w.b.y - w.a.y) as f64 * t);
    (plan, mid)
}

fn mapped(stored: WallPlan) -> Map {
    let mut bk = Bookkeeping::default();
    let map = battle(&mut bk);
    add(&map, CoreKind::BattleWalls, ObjectContent::new("Rooms and walls", Payload::WallPlan(stored)), &mut bk).0
}

fn solid(p: Paint) -> fantasymapcraft_pack::Colour {
    match p {
        Paint::Solid(c) => c,
        Paint::Pattern(_) => panic!("a solid paint"),
    }
}

#[test]
fn rooms_are_floored_their_walls_drawn_on_their_lines_and_a_door_opens_a_gap() {
    let (plan, door) = two_rooms();
    let map = mapped(stored::write(&plan, CELL_LOG2).unwrap());
    let built = build(&map, &look(LOOK));
    assert!(built.notices.contains(&Notice::PlainPlan), "the list says the plan is drawn plainly (rule 15)");
    assert!(!built.notices.contains(&Notice::PlanSimplified), "nothing past the budget");
    let paths = drawn(&built);
    let q = |(x, y): (f64, f64)| (x * SUB_Q, y * SUB_Q);
    let paint_at = |(x, y): (f64, f64)| paths.iter().rev().find(|(_, g, _, _)| inside(g, x, y)).map(|(_, _, _, p)| solid(*p));
    // The middle of each room shows its floor; a point on the outer wall shows the wall's ink, on top.
    let (west, east) = (paint_at(q((32.0, 32.0))).unwrap(), paint_at(q((96.0, 32.0))).unwrap());
    let wall = paint_at(q((32.0, 0.0))).unwrap();
    assert_eq!(west, east, "both floors in the Floors colour");
    assert_ne!(wall, west, "walls in an ink of their own");
    // The shared wall is drawn away from the door, and the door is a gap in it, showing the floor.
    assert_eq!(paint_at(q((64.0, 56.0))), Some(wall));
    assert_eq!(paint_at(q(door)), Some(west), "the door opens a gap in its wall");
    // A wall's band is thin: a point under a quarter cell (three and a half sub-cells) off the wall is floor.
    assert_eq!(paint_at(q((32.0, 3.5))), Some(west));
    // Outside every room nothing of the plan is drawn.
    assert_eq!(paint_at(q((32.0, -8.0))), None);
}

/// The core layers whose top groups draw a filled path over `at`.
fn layer_of(built: &fantasymapcraft_derive::Built, at: (f64, f64)) -> Vec<CoreKind> {
    use fantasymapcraft_derive::Item;
    fn covers(items: &[Item], at: (f64, f64)) -> bool {
        items.iter().any(|item| match item {
            Item::Path { geom, .. } => inside(geom, at.0, at.1),
            Item::Group { items, .. } => covers(items, at),
            _ => false,
        })
    }
    built
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Group { layer, items, .. } if covers(items, at) => Some(*layer),
            _ => None,
        })
        .collect()
}

/// A plan's floors are drawn in the Floors layer, its walls in Walls and its door's gap in Openings, though the plan
/// is one object of Walls: hiding a layer hides its part, and only it.
#[test]
fn floors_walls_and_openings_are_each_drawn_in_their_own_layer_and_hide_with_it() {
    let (plan, door) = two_rooms();
    let map = mapped(stored::write(&plan, CELL_LOG2).unwrap());
    let q = |(x, y): (f64, f64)| (x * SUB_Q, y * SUB_Q);
    let built = build(&map, &look(LOOK));
    assert_eq!(layer_of(&built, q((32.0, 32.0))), [CoreKind::BattleFloors], "a room's middle: its floor");
    assert_eq!(layer_of(&built, q((32.0, -0.5))), [CoreKind::BattleWalls], "an outer wall, outside its room");
    let at_door = layer_of(&built, q(door));
    assert!(at_door.ends_with(&[CoreKind::BattleWalls, CoreKind::BattleOpenings]), "the door's gap over its wall: {at_door:?}");
    for (hidden, gone) in [(CoreKind::BattleFloors, q((32.0, 32.0))), (CoreKind::BattleWalls, q((32.0, -0.5))), (CoreKind::BattleOpenings, q(door))] {
        let built = build(&map.with_visible(fantasymapcraft_doc::LayerTarget::Core(hidden), false).unwrap(), &look(LOOK));
        assert!(!layer_of(&built, gone).contains(&hidden), "{hidden:?} hidden");
        let kept: Vec<CoreKind> = [CoreKind::BattleFloors, CoreKind::BattleWalls].into_iter().filter(|k| *k != hidden).collect();
        assert!(
            kept.iter().all(|k| layer_of(&built, q((32.0, 32.0))).contains(k) || layer_of(&built, q((32.0, -0.5))).contains(k)),
            "{hidden:?} hidden, the others drawn"
        );
    }
}

/// The opacities of the top groups each core layer draws over `at`, its plan's groups and any group around them.
fn opacities_at(built: &fantasymapcraft_derive::Built, kind: CoreKind, at: (f64, f64)) -> Vec<f64> {
    use fantasymapcraft_derive::Item;
    fn walk(items: &[Item], at: (f64, f64), out: &mut Vec<f64>, faded: f64) {
        for item in items {
            match item {
                Item::Path { geom, .. } if inside(geom, at.0, at.1) => out.push(faded),
                Item::Group { items, opacity, .. } => walk(items, at, out, faded * opacity.get()),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for item in built.list.items() {
        if let fantasymapcraft_derive::Item::Group { layer, items, .. } = item
            && *layer == kind
        {
            walk(items, at, &mut out, 1.0);
        }
    }
    out
}

/// The user layer the plan is in, and a group around it, govern its floors and openings too (review of #885): hidden,
/// or at 0 %, nothing of the plan is drawn; at half, its floors and openings are faded to half as its walls are.
#[test]
fn the_plans_user_layer_and_its_group_hide_and_fade_its_floors_and_openings() {
    let (plan, door) = two_rooms();
    let mut bk = Bookkeeping::default();
    let map = battle(&mut bk);
    let (map, group) = map.with_new_node(CoreKind::BattleWalls, None, "Keep", true, &mut bk).unwrap();
    let (map, layer) = map.with_new_node(CoreKind::BattleWalls, Some(group), "Rooms", false, &mut bk).unwrap();
    let content = ObjectContent::new("Rooms and walls", Payload::WallPlan(stored::write(&plan, CELL_LOG2).unwrap()));
    let (map, _) = map.with_new_object(CoreKind::BattleWalls, Some(layer), content, &mut bk).unwrap();
    let q = |(x, y): (f64, f64)| (x * SUB_Q, y * SUB_Q);
    let (room, wall, door) = (q((32.0, 32.0)), q((32.0, -0.5)), q(door));
    let built = build(&map, &look(LOOK));
    assert_eq!(layer_of(&built, room), [CoreKind::BattleFloors]);
    assert!(!opacities_at(&built, CoreKind::BattleOpenings, door).is_empty());
    for target in [layer, group] {
        let hidden = map.with_visible(fantasymapcraft_doc::LayerTarget::Node(target), false).unwrap();
        let zero = map.with_node_opacity(target, 0).unwrap();
        for map in [hidden, zero] {
            let built = build(&map, &look(LOOK));
            for at in [room, wall, door] {
                assert!(layer_of(&built, at).is_empty(), "{target:?} hidden or at 0 %: nothing at {at:?}");
            }
        }
        let half = build(&map.with_node_opacity(target, 50).unwrap(), &look(LOOK));
        for (kind, at) in [(CoreKind::BattleFloors, room), (CoreKind::BattleWalls, wall), (CoreKind::BattleOpenings, door)] {
            let seen = opacities_at(&half, kind, at);
            assert!(!seen.is_empty() && seen.iter().all(|o| (o - 0.5).abs() < 1e-9), "{kind:?} at half under {target:?}: {seen:?}");
        }
    }
}

/// A corner where very many walls meet (a fan of 1,500, under the plan's 4,096) goes past the boolean budget for
/// joining the walls' outlines (review of #887: they once vanished, unsaid): the work is bounded before the union
/// runs, every wall is still drawn, each piece plain, and the list says so.
#[test]
fn a_corner_where_very_many_walls_meet_still_draws_every_wall_and_says_it_is_simplified() {
    use fantasymapcraft_doc::{PlanWall, WallMaterial};
    let mut plan = WallPlan::empty(CELL_LOG2);
    let o = GridPoint::new(0, 0);
    let n = 1500u64;
    for k in 0..n {
        let b = GridPoint::new(1000, k as i64 - 750);
        plan.walls.push(PlanWall {
            drawn_as: None,
            id: k + 1,
            a: o,
            b,
            support: [o, b],
            material: WallMaterial::Stone,
            blocks: true,
            left: None,
            right: None,
            free: true,
        });
    }
    plan.next_wall = n + 1;
    plan.validate().unwrap();
    let built = build(&mapped(plan), &look(LOOK));
    assert!(built.notices.contains(&Notice::PlanSimplified), "{:?}", built.notices);
    let q = |(x, y): (f64, f64)| (x * SUB_Q, y * SUB_Q);
    // Far out along the first, the middle and the last wall, each is drawn in Walls.
    for k in [0.0, 750.0, 1499.0] {
        let at = q((900.0, (k - 750.0) * 0.9));
        assert!(layer_of(&built, at).contains(&CoreKind::BattleWalls), "wall {k} drawn at {at:?}");
    }
}

/// An opening in a state drawn as another is said, and only then (rule 15): without the look's colours, any not shut.
/// With them, `cli/it::reference`'s dungeon has an open door, and nothing is said of it.
#[test]
fn an_openings_state_is_said_not_to_show_only_when_it_does_not() {
    let says = |plan: &Plan| {
        let built = build(&mapped(stored::write(plan, CELL_LOG2).unwrap()), &look(LOOK));
        built.notices.contains(&Notice::OpeningStateNotShown)
    };
    let (shut, _) = two_rooms();
    let door = *shut.openings().keys().next().unwrap();
    let (open, _) = ops::set_opening_state(&shut, door, OpeningState::Open).unwrap();
    let (window, _) = ops::set_opening_kind(&open, door, OpeningKind::Window).unwrap();
    assert_eq!([says(&shut), says(&open), says(&window)], [false, true, true]);
}

#[test]
fn future_drawings_keep_fixed_geometry_and_report_every_fallback() {
    use fantasymapcraft_derive::DrawnAs;
    use fantasymapcraft_doc::{GroundCover, PackItemRef, PackRef, RefId, Surface, SurfaceKind};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let mut bk = Bookkeeping::default();
    let reference = |id| PackItemRef { pack: RefId::new("tests.drawings").unwrap(), id: RefId::new(id).unwrap() };
    let map = battle(&mut bk)
        .with_look(Default::default(), vec![PackRef { id: RefId::new("tests.drawings").unwrap(), version: 1, content_hash: [7; 32], name: None }])
        .unwrap();
    let mut settings = map.settings().clone();
    settings.ground = Some(GroundCover::Grass);
    let map = map.with_settings(settings).unwrap();
    let (plan, _) = two_rooms();
    let plan = stored::write(&plan, CELL_LOG2).unwrap();
    let (map, id) = map.with_new_object(CoreKind::BattleWalls, None, ObjectContent::new("Rooms", Payload::WallPlan(plan.clone())), &mut bk).unwrap();
    let area = MultiPolygon::new([Polygon::new(Ring::new(rect(0, 0, 4096, 4096), &Default::default()).unwrap(), [])]);
    let surface = Surface::new(SurfaceKind::Dirt, area);
    let (plain, sid) = map.with_new_object(CoreKind::BattleGround, None, ObjectContent::new("Surface", Payload::Surface(surface.clone())), &mut bk).unwrap();
    let mut plan = plan;
    plan.walls[0].drawn_as = Some(reference("wall.later"));
    plan.rooms[0].drawn_as = Some(reference("floor.later"));
    let changed = plain.with_object(id, ObjectContent::new("Rooms", Payload::WallPlan(plan)), &mut bk).unwrap();
    let surface = Surface { drawn_as: Some(reference("surface.later")), ..surface };
    let changed = changed.with_object(sid, ObjectContent::new("Surface", Payload::Surface(surface)), &mut bk).unwrap();
    let mut settings = changed.settings().clone();
    settings.ground_drawn_as = Some(reference("ground.later"));
    let changed = changed.with_settings(settings).unwrap();
    let (before, after) = (build(&plain, &look(LOOK)), build(&changed, &look(LOOK)));
    assert_eq!(drawn(&before), drawn(&after));
    for kind in [DrawnAs::Wall, DrawnAs::Floor, DrawnAs::Ground, DrawnAs::MapGround] {
        assert!(after.notices.iter().any(|n| matches!(n, Notice::DrawingFallback { what, .. } if *what == kind)), "{kind:?}");
    }
    assert_ne!(plain.semantic_hash(), changed.semantic_hash());
}
