//! The ground of a Battle map outdoors (D338): soft edges, what stands on a bog, and what a pick finds of each.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, QUANTA_PER_MU};
use fantasymapcraft_derive::{
    Budget, Built, CancelToken, Fonts, InOrder, Item, LeaveOut, Lod, NoProgress, Paint, Partition, PathStyle, View, ViewId, Work, build_display_list,
    build_display_list_leaving_out,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, ObjectContent, Payload, Surface, SurfaceKind as K};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, boolean};

use super::biomes::square;
use super::surfaces::drawn;
use super::wall_plans::{LOOK, battle};
use super::{add, extent, look};

const Q: i64 = QUANTA_PER_MU;

fn map_of(kind: K, softness: u32, area: MultiPolygon) -> fantasymapcraft_doc::Map {
    let mut bk = Bookkeeping::default();
    let map = battle(&mut bk);
    add(&map, CoreKind::BattleGround, ObjectContent::new("", Payload::Surface(Surface { softness, ..Surface::new(kind, area) })), &mut bk).0
}

fn built(map: &fantasymapcraft_doc::Map, region: GridRect) -> Built {
    let cancel = CancelToken::new();
    let view = View { id: ViewId(1), map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
    build_display_list(view, &look(LOOK), Lod::FULL, region, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
}

/// Everything filled among `items`, what lies in clips too.
fn inner(items: &[Item], out: &mut Vec<(Arc<MultiPolygon>, Paint)>) {
    for item in items {
        match item {
            Item::Group { items, .. } => inner(items, out),
            Item::Path { geom, paint, style: PathStyle::Fill } => out.push((geom.clone(), *paint)),
            _ => {}
        }
    }
}

fn past(m: &MultiPolygon, of: &MultiPolygon) -> bool {
    !boolean(m, of, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap().is_empty()
}

/// A soft edge fades outside the stored area, no farther than it is wide, each band wider and fainter than the next, with no line round it;
/// the area itself is drawn first and whole. A hard edge has the line and no fade, and a list to pick from has no fade either.
#[test]
fn a_soft_edge_fades_outside_the_area_and_has_no_line() {
    let area = square(-100.0, -100.0, 200.0);
    for kind in [K::Grass, K::Dirt, K::Bog, K::Stone, K::DeepWater] {
        let map = map_of(kind, 16 << 10, area.clone());
        let faint = |p: &Paint| if let Paint::Solid(c) = p { c.0[3] } else { panic!("a colour") };
        let soft = drawn(&built(&map, extent()));
        assert!(*soft[0].1 == area && soft[0].2 == PathStyle::Fill && faint(&soft[0].3) == 255, "{kind:?}");
        let fade: Vec<(i64, u8)> =
            soft.iter().filter_map(|(_, _, s, p)| if let PathStyle::Stroke { width } = s { Some((width.0, faint(p))) } else { None }).collect();
        assert!(fade.len() > 2 && fade.is_sorted_by(|a, b| a.0 > b.0 && a.1 < b.1), "{kind:?}: {fade:?}");
        // Half of each line lies inside the area.
        assert!(fade[0].0 / 2 <= 16 << 10 && fade[0].1 < 90, "{kind:?}: {fade:?}");

        let hard = drawn(&built(&map_of(kind, 0, area.clone()), extent()));
        assert!(hard.iter().all(|(_, _, _, p)| faint(p) == 255), "{kind:?}");
        // Deep water lies in water, which has the bank.
        assert_eq!(hard.iter().any(|(_, _, s, _)| *s != PathStyle::Fill), kind != K::DeepWater, "{kind:?}");

        let cancel = CancelToken::new();
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let picked = build_display_list_leaving_out(view, &look(LOOK), LeaveOut::PICKING, Lod::FULL, extent(), &Partition::none(), &mut work).unwrap();
        assert!(drawn(&picked).iter().all(|(_, _, s, _)| *s == PathStyle::Fill), "{kind:?}");
    }
}

/// How light the topmost thing drawn at `at` is.
fn light(map: &fantasymapcraft_doc::Map, at: [f64; 2]) -> u32 {
    let spot = square(at[0], at[1], 1.0);
    let mut all = Vec::new();
    inner(built(map, extent()).list.items(), &mut all);
    let mut tops = all.iter().filter(|(g, _)| !past(&spot, g));
    let Some((_, Paint::Solid(c))) = tops.next_back() else { panic!("nothing there") };
    c.0[..3].iter().map(|v| u32::from(*v)).sum()
}

/// Water runs through rock that says so: what is drawn of the rock ends at the water, all along it, and is whole again where the water is
/// hidden. Rock that does not say it, as a map from before has it, is drawn over the water, exactly as where there is none.
#[test]
fn water_runs_through_the_rock_that_says_so() {
    let made = |water_through: bool, shown: bool| {
        let mut bk = Bookkeeping::default();
        let mut map = battle(&mut bk);
        for core in [CoreKind::BattleWater, CoreKind::BattleTerrain] {
            map = map.with_core(core, fantasymapcraft_doc::LayerId(bk.ids.allocate().unwrap())).unwrap();
        }
        let ground = |s: Surface| ObjectContent::new("", Payload::Surface(s));
        let map = add(&map, CoreKind::BattleWater, ground(Surface::new(K::Water, square(-100.0, -100.0, 400.0))), &mut bk).0;
        let map = map.with_visible(fantasymapcraft_doc::LayerTarget::Core(CoreKind::BattleWater), shown).unwrap();
        let rock = Surface { water_through, ..Surface::new(K::Rock, square(-500.0, -500.0, 600.0)) };
        add(&map, CoreKind::BattleTerrain, ground(rock), &mut bk)
    };
    let drawn_of = |(map, id): &(fantasymapcraft_doc::Map, _)| drawn(&built(map, extent())).into_iter().filter(|d| d.0 == *id).collect::<Vec<_>>();
    let (through, hidden, over, alone) = (made(true, true), made(true, false), made(false, true), made(false, false));
    let area =
        |of: &(fantasymapcraft_doc::Map, _)| drawn_of(of).into_iter().find(|d| d.2 == PathStyle::Fill && !past(&square(-400.0, -400.0, 1.0), &d.1)).unwrap().1;
    let water = square(-100.0, -100.0, 400.0);
    let left = boolean(&square(-500.0, -500.0, 600.0), &water, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
    // Its shadow comes first, wherever it falls; the rock itself is what is left of it.
    assert!(drawn_of(&through).iter().any(|d| *d.1 == left) && !drawn_of(&through).iter().any(|d| *d.1 == square(-500.0, -500.0, 600.0)));
    assert!(!past(&square(-400.0, -400.0, 1.0), &area(&through)));
    assert_eq!(drawn_of(&hidden), drawn_of(&alone));
    assert_eq!(drawn_of(&over), drawn_of(&alone));
}

/// Two short pieces of cliff that touch are no outcrops, be they two objects or in two layers, if only along an edge; apart, or where the other
/// is hidden, each is one.
#[test]
fn pieces_of_cliff_that_touch_are_a_mass() {
    let rock = |x: f64, y: f64| ObjectContent::new("", Payload::Surface(Surface::new(K::Rock, square(x, y, 192.0))));
    let made = |x: f64, core: CoreKind| {
        let mut bk = Bookkeeping::default();
        let map = add(&battle(&mut bk), CoreKind::BattleGround, rock(-900.0, -900.0), &mut bk).0;
        let map = if core.is_later() { map.with_core(core, fantasymapcraft_doc::LayerId(bk.ids.allocate().unwrap())).unwrap() } else { map };
        add(&map, core, rock(x, -900.0), &mut bk).0
    };
    let at = [-800.0, -800.0];
    for core in [CoreKind::BattleGround, CoreKind::BattleTerrain] {
        let (apart, beside, over) = (light(&made(-700.0, core), at), light(&made(-708.0, core), at), light(&made(-750.0, core), at));
        assert!(apart > beside + 60 && beside == over, "{core:?}: {apart} {beside} {over}");
    }
    let mut hidden = made(-708.0, CoreKind::BattleTerrain);
    hidden = hidden.with_visible(fantasymapcraft_doc::LayerTarget::Core(CoreKind::BattleTerrain), false).unwrap();
    assert_eq!(light(&hidden, at), light(&made(-700.0, CoreKind::BattleGround), at));
}

/// A dab of the cliff brush is an outcrop, whose top is as pale as stone; a mass beside it in the same area keeps its dark top, drawn as if the
/// dab were not there.
#[test]
fn a_dab_of_rock_is_an_outcrop_and_a_mass_stays_as_it_is() {
    let (dab, mass) = (square(-900.0, -900.0, 100.0), square(100.0, 100.0, 500.0));
    let light = |area: &MultiPolygon, at: [f64; 2]| light(&map_of(K::Rock, 0, area.clone()), at);
    let both = boolean(&dab, &mass, BoolOp::Union, &Limits::default(), &BooleanBudget::default()).unwrap();
    let (on_dab, on_mass) = ([-850.0, -850.0], [300.0, 300.0]);
    assert!(light(&both, on_dab) > light(&both, on_mass) + 60);
    assert_eq!((light(&both, on_dab), light(&both, on_mass)), (light(&dab, on_dab), light(&mass, on_mass)));
}

/// Rocks of three cells on a map of before are drawn as they were; with the mark their tops rise: lighter towards the light at the upper left
/// than away from it. A small one and a mass are the same on both.
#[test]
fn a_larger_outcrop_has_height_on_top_on_a_map_made_since() {
    use fantasymapcraft_doc::MapSettings;
    let with = |map: &fantasymapcraft_doc::Map, raised_rocks| map.with_settings(MapSettings { raised_rocks, ..map.settings().clone() }).unwrap();
    let list = |map: &fantasymapcraft_doc::Map| built(map, extent()).list;
    let square_of = |side: f64| map_of(K::Rock, 0, square(-side / 2.0, -side / 2.0, side));
    for (side, rises) in [(100.0, false), (200.0, true), (230.0, true), (500.0, false)] {
        let map = square_of(side);
        assert_eq!(list(&with(&map, true)) != list(&with(&map, false)), rises, "{side}");
    }
    // Over many places, for each has edges of its own.
    let (mut lit, mut dim) = (0, 0);
    for n in 0..6 {
        let (x, y) = (-900.0 + 300.0 * f64::from(n), -700.0);
        let map = with(&map_of(K::Rock, 0, square(x, y, 200.0)), true);
        (lit, dim) = (lit + light(&map, [x + 40.0, y + 40.0]), dim + light(&map, [x + 150.0, y + 150.0]));
    }
    assert!(lit > dim + 60, "{lit} towards the light, {dim} away from it");
}

/// The height on a rock is drawn whole in each tile the rock lies in: worked out from the rock and not from what is shown, so tiles agree.
#[test]
fn a_rock_across_tiles_is_one_rock() {
    use fantasymapcraft_doc::MapSettings;
    let map = map_of(K::Rock, 0, square(-110.0, -110.0, 220.0));
    let raised = map.with_settings(MapSettings { raised_rocks: true, ..map.settings().clone() }).unwrap();
    let shapes = |map: &fantasymapcraft_doc::Map, region| {
        let mut all = Vec::new();
        inner(built(map, region).list.items(), &mut all);
        all
    };
    let (whole, plain) = (shapes(&raised, extent()), shapes(&map, extent()));
    let height: Vec<_> = whole.iter().filter(|s| !plain.contains(s)).collect();
    assert!(height.len() > 10, "{} shapes", height.len());
    let tile = |x: i64, y: i64| GridRect::new(GridPoint::new(x * Q, y * Q), GridPoint::new((x + 128) * Q, (y + 128) * Q));
    for (x, y) in [(-128, -128), (0, -128), (-128, 0), (0, 0)] {
        let here = shapes(&raised, tile(x, y));
        assert!(height.iter().all(|s| here.contains(s)) && here.iter().all(|s| whole.contains(s)), "{x}, {y}");
    }
}

/// A bog's pools, mud and reeds stand wholly inside it, whatever its shape; so none is cut in half by its edge.
#[test]
fn nothing_of_a_bog_is_cut_by_its_edge() {
    let limits = Limits::default();
    let mu = |x: i64, y: i64| GridPoint::new(x * Q, y * Q);
    // A slanted area with a hole.
    let outline = vec![mu(-420, -300), mu(380, -410), mu(460, 250), mu(-60, 440), mu(-390, 180)];
    let hole = vec![mu(-40, -60), mu(90, -30), mu(70, 110), mu(-60, 70)];
    let whole = |ring| MultiPolygon::from_loops(&[ring], &limits, &BooleanBudget::default()).unwrap();
    let area = boolean(&whole(outline), &whole(hole), BoolOp::Difference, &limits, &BooleanBudget::default()).unwrap();
    let built = built(&map_of(K::Bog, 8 << 10, area.clone()), extent());
    let mut all = Vec::new();
    inner(built.list.items(), &mut all);
    let opaque: Vec<_> = all.into_iter().filter(|(g, p)| **g != area && matches!(p, Paint::Solid(c) if c.0[3] == 255)).collect();
    assert!(opaque.len() > 5, "a bog has things in it: {}", opaque.len());
    for (shapes, _) in &opaque {
        assert!(!past(shapes, &area), "something stands past the edge");
    }
}

/// A page of soft ground took seconds: each step of a fade was an area of its own, worked out over the whole outline. A fade adds next to
/// nothing to the list now, in work as in memory, however many corners the area has, so it asks for no room and is never left out.
#[test]
fn a_soft_edge_costs_the_list_next_to_nothing() {
    // A comb: many corners for each step of the fade.
    let mu = |x: i64, y: i64| GridPoint::new(x * Q, y * Q);
    let teeth: Vec<GridPoint> = (0..400).map(|i| mu(400 - i * 2, if i % 2 == 0 { 300 } else { 100 })).chain([mu(-400, -300), mu(400, -300)]).collect();
    let area = MultiPolygon::from_loops(&[teeth], &Limits::default(), &BooleanBudget::default()).unwrap();
    let cancel = CancelToken::new();
    let made = |softness: u32| {
        let map = map_of(K::DeepWater, softness, area.clone());
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        let built = build_display_list(view, &look(LOOK), Lod::FULL, extent(), &Partition::none(), &mut work).unwrap();
        (drawn(&built).len(), work.spent(), built.list.retained_bytes().unwrap())
    };
    let ((plain, steps, bytes), (soft, soft_steps, soft_bytes)) = (made(0), made(32 << 10));
    assert!(soft > plain + 5, "{soft} paths, {plain} without");
    assert!(soft_steps < 30 * steps && soft_bytes < 4 * bytes, "{soft_steps} steps for {steps}, {soft_bytes} bytes for {bytes}");
}

/// A screen that shows a fade's bands thinner than it is worth draws fewer, as wide and as strong together; a list for an export keeps all.
#[test]
fn a_fade_seen_small_has_fewer_bands_of_the_same_strength() {
    let built = built(&map_of(K::Bog, 32 << 10, square(-100.0, -100.0, 200.0)), extent());
    let bands = |list: &fantasymapcraft_derive::DisplayList| -> Vec<(i64, f64)> {
        fn of(items: &[Item], out: &mut Vec<(i64, f64)>) {
            for item in items {
                match item {
                    Item::Group { items, .. } => of(items, out),
                    Item::Path { style: PathStyle::Stroke { width }, paint: Paint::Solid(c), .. } => out.push((width.0, f64::from(c.0[3]) / 255.0)),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        of(list.items(), &mut out);
        out
    };
    let all = bands(&built.list);
    let mut last = all.len();
    for pixel in [128, 2000, 4000, 1 << 20] {
        let mut list = built.list.clone();
        list.thin_fades(fantasymapcraft_base::Quanta(pixel));
        let some = bands(&list);
        // Close by, all are drawn; seen smaller, fewer.
        assert!(if [2000, 4000].contains(&pixel) { some.len() < last } else { some.len() == last }, "{pixel}: {} of {}", some.len(), all.len());
        assert!(some.len() >= 4 && some.is_sorted_by(|a, b| a.0 > b.0) && some[0].0 <= all[0].0);
        // At the edge all of them lie over one another.
        let through = |bands: &[(i64, f64)]| bands.iter().map(|(_, a)| 1.0 - a).product::<f64>();
        assert!((through(&some) - through(&all)).abs() < 0.02, "{pixel}: {some:?}");
        last = some.len();
    }
}

/// Each square of the map drawn by itself has the same pools, stones and cracks as the whole, so no seam shows between tiles.
#[test]
fn the_ground_is_the_same_whichever_part_is_drawn() {
    for kind in [K::Bog, K::Stone, K::Rock] {
        let map = map_of(kind, 0, square(-700.0, -700.0, 1400.0));
        let laid = |region: GridRect| -> Vec<_> {
            let mut out = Vec::new();
            inner(built(&map, region).list.items(), &mut out);
            out
        };
        let whole = laid(extent());
        let part = laid(GridRect::new(GridPoint::new(-60 * Q, -60 * Q), GridPoint::new(60 * Q, 60 * Q)));
        assert!(part.len() > 3 && part.len() < whole.len(), "{kind:?}: {} of {}", part.len(), whole.len());
        assert!(part.iter().all(|(g, p)| whole.iter().any(|(h, q)| g == h && format!("{p:?}") == format!("{q:?}"))), "{kind:?}");
    }
}

/// Codex on #1061: a part of the ground smaller than the fade's outline is drawn to, and a hole as small, fades as the rest does.
#[test]
fn the_smallest_part_and_hole_fade_too() {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let run = |a: &MultiPolygon, b: &MultiPolygon, op| boolean(a, b, op, &limits, &budget).unwrap();
    let area = run(&run(&square(-200.0, -200.0, 300.0), &square(0.0, 0.0, 1.0), BoolOp::Difference), &square(300.0, 300.0, 1.0), BoolOp::Union);
    let whole = (area.polygons().len(), area.polygons().iter().map(|p| p.holes().len()).sum::<usize>());
    assert_eq!(whole, (2, 1));
    let drawn = drawn(&built(&map_of(K::Grass, 64 << 10, area), extent()));
    let bands: Vec<_> = drawn.iter().filter(|(_, _, s, _)| *s != PathStyle::Fill).collect();
    assert!(!bands.is_empty());
    for (_, outline, ..) in bands {
        assert_eq!((outline.polygons().len(), outline.polygons().iter().map(|p| p.holes().len()).sum::<usize>()), whole);
    }
}
