//! Rivers and routes in the list (R5 LI3): drawn from `lines`' geometry by the recipe each river
//! stores, clipped to land, mouths that break the coast's line, casings under fills, dashes that
//! stay put outside an edit, hostile lines reported. The look below is our own.

use std::sync::Arc;

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Explain, Limits, ObjectId, Seed};
use fantasymapcraft_derive::build::{lines_budget, river_mouth, river_preset, route_style};
use fantasymapcraft_derive::{Built, Item, Notice, PLACEHOLDER_SIDE, Paint, PathStyle};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, DashPattern, LayerTarget, Line, LineEnd, LineShape, LineSide, Map, ObjectContent, Payload, PayloadKind, RiverPreset, RouteClass,
    RouteCurve, RouteStyle,
};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};

use super::{add, build, look, new_map, region, square};

/// A World look with a water line round land, and inks for water and places.
pub const LOOK: &str = r##"
id = "lines"
name = "Lines"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"
ink = "#3b2f22"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"

[styles."world.places"]
fill = "#f4ecd8"
ink = "#4a3a2a"

[styles."world.realms"]
ink = "#5a4632"
"##;

pub const MU: i64 = 1024;

pub fn p(x: f64, y: f64) -> GridPoint {
    GridPoint::new((x * MU as f64).round() as i64, (y * MU as f64).round() as i64)
}

/// A straight river (no meander, smooth banks) of recipe 1 `mouth_mu` wide at its mouth.
pub fn preset(amplitude: f64, mouth_mu: f64) -> RiverPreset {
    RiverPreset { amplitude_mu: amplitude, wavelength_mu: 12.0, mouth_width_mu: mouth_mu, taper: 0.4, jaggedness: 0.0, irregularity: 0.0, bank_mu: None }
}

pub fn river(steps: Vec<GridPoint>, preset: RiverPreset, recipe: u32, mouth: LineSide, ends: [LineEnd; 2]) -> ObjectContent {
    let line = Line {
        shape: LineShape::River { preset, mouth, recipe_version: recipe },
        steps,
        seed: Seed(11),
        ends,
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    ObjectContent::new("River", Payload::Line(line))
}

pub fn route(steps: Vec<GridPoint>, class: RouteClass, style: RouteStyle) -> ObjectContent {
    let line = Line {
        shape: LineShape::Route { class, style, curve: None },
        steps,
        seed: Seed(3),
        ends: [LineEnd::Free, LineEnd::Free],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    ObjectContent::new("Route", Payload::Line(line))
}

/// A route through the interpolating curve (`RouteCurve::Smooth`, D179).
pub fn smooth_route(steps: Vec<GridPoint>, class: RouteClass, style: RouteStyle) -> ObjectContent {
    let line = Line {
        shape: LineShape::Route { class, style, curve: Some(RouteCurve::Smooth) },
        steps,
        seed: Seed(3),
        ends: [LineEnd::Free, LineEnd::Free],
        junctions: Vec::new(),
        houses: None,
        bridges: None,
    };
    ObjectContent::new("Route", Payload::Line(line))
}

pub fn road() -> RouteStyle {
    RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: None }
}

pub fn trail() -> RouteStyle {
    RouteStyle { casing_mu: 0.0, fill_mu: 0.0, dash: Some(DashPattern { width_mu: 0.45, on_mu: 1.6, off_mu: 1.0 }) }
}

/// Every group of `object` in the list, depth first, with its clip region.
pub fn groups_of(built: &Built, object: ObjectId) -> Vec<(&Item, Option<Arc<MultiPolygon>>)> {
    let mut out = Vec::new();
    let mut stack: Vec<&Item> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        if let Item::Group { object: o, clip, items, .. } = item {
            if *o == Some(object) {
                out.push((item, clip.and_then(|c| built.list.defs().clip(c)).cloned()));
            }
            stack.extend(items.iter());
        }
    }
    out
}

/// The paths directly in a group.
pub fn paths(group: &Item) -> Vec<(&Arc<MultiPolygon>, PathStyle, Paint)> {
    let Item::Group { items, .. } = group else { return Vec::new() };
    items
        .iter()
        .filter_map(|i| match i {
            Item::Path { geom, style, paint } => Some((geom, *style, *paint)),
            _ => None,
        })
        .collect()
}

/// Whether `(x, y)` (quanta) lies in `region`: its rings' winding number there is not zero.
pub fn inside(region: &MultiPolygon, x: f64, y: f64) -> bool {
    let mut winding = 0i64;
    for ring in region.rings() {
        for (a, b) in ring.edges() {
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let side = (bx - ax) * (y - ay) - (x - ax) * (by - ay);
            if ay <= y && by > y && side > 0.0 {
                winding += 1;
            } else if ay > y && by <= y && side < 0.0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

/// Points every tenth of a map unit along the rings of `line`.
pub fn along(line: &MultiPolygon) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for ring in line.rings() {
        for (a, b) in ring.edges() {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let n = ((dx * dx + dy * dy).sqrt() / (MU as f64 / 10.0)).ceil().max(1.0) as i64;
            for k in 0..n {
                let t = k as f64 / n as f64;
                out.push((a.x as f64 + dx * t, a.y as f64 + dy * t));
            }
        }
    }
    out
}

/// The land's water line and the clip it is drawn in.
pub fn water_line(built: &Built, land: ObjectId) -> (Arc<MultiPolygon>, Option<Arc<MultiPolygon>>) {
    let (group, clip) = groups_of(built, land).into_iter().find(|(g, _)| matches!(g, Item::Group { consequence: true, .. })).expect("no water line");
    let (geom, _, _) = paths(group).into_iter().next().expect("an empty water line group");
    (Arc::clone(geom), clip)
}

/// Whether the coast's line shows ink at `(x, y)`, a point on it.
pub fn inked(clip: &Option<Arc<MultiPolygon>>, x: f64, y: f64) -> bool {
    clip.as_ref().is_none_or(|c| inside(c, x, y))
}

/// Checks that the water line is broken where the line from `from` to `mouth` (map units) crosses
/// it, `half` map units either side, and unbroken farther than `far` map units from that line.
pub fn broken_at(built: &Built, land: ObjectId, from: (f64, f64), mouth: (f64, f64), half: f64, far: f64) {
    let (line, clip) = water_line(built, land);
    let (fx, fy, mx, my) = (from.0 * MU as f64, from.1 * MU as f64, mouth.0 * MU as f64, mouth.1 * MU as f64);
    let len = ((mx - fx) * (mx - fx) + (my - fy) * (my - fy)).sqrt();
    let (ux, uy) = ((mx - fx) / len, (my - fy) / len);
    let (mut gap, mut ink) = (0, 0);
    for (x, y) in along(&line) {
        let s = (x - fx) * ux + (y - fy) * uy;
        let off = ((x - fx) * uy - (y - fy) * ux).abs() / MU as f64;
        if s > 0.0 && off < half {
            assert!(!inked(&clip, x, y), "the coast's line is drawn across the mouth at ({x}, {y})");
            gap += 1;
        } else if off > far {
            assert!(inked(&clip, x, y), "the coast's line is broken away from any mouth at ({x}, {y})");
            ink += 1;
        }
    }
    assert!(gap > 0 && ink > 0, "the water line was not sampled at the mouth ({gap}) and away from it ({ink})");
}

/// An island from (0, 0) to (100, 100) map units.
fn island(bk: &mut Bookkeeping) -> (Map, ObjectId) {
    let map = new_map(bk);
    add(&map, CoreKind::WorldLand, square(bk, 0, 0, 100 * MU), bk)
}

#[test]
fn a_mouth_breaks_the_coast_ink() {
    let mut bk = Bookkeeping::default();
    let (map, land) = island(&mut bk);
    let before = build(&map, &look(LOOK));
    assert!(water_line(&before, land).1.is_none(), "a coast with no river is clipped");
    // Inland to just past the coast, short of the water line (1.5 map units out).
    let r = river(vec![p(50.0, 50.0), p(101.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, id) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(LOOK));
    broken_at(&built, land, (50.0, 50.0), (101.0, 50.0), 1.0, 6.0);
    // The river is drawn, clipped to the land: water and banks.
    let (group, clip) = groups_of(&built, id).into_iter().next().expect("the river is not drawn");
    assert!(clip.is_some(), "the river is not clipped to land");
    let styles: Vec<PathStyle> = paths(group).into_iter().map(|(_, s, _)| s).collect();
    assert!(styles.contains(&PathStyle::Fill) && styles.iter().any(|s| matches!(s, PathStyle::Stroke { .. })), "{styles:?}");
    // A river that ends inland breaks nothing.
    let inland = river(vec![p(20.0, 20.0), p(60.0, 30.0)], preset(0.0, 3.0), 1, LineSide::First, [LineEnd::Free, LineEnd::Free]);
    let (only, _) = add(&island(&mut bk).0, CoreKind::WorldWater, inland, &mut bk);
    let quiet = build(&only, &look(LOOK));
    assert!(
        quiet.list.items().iter().all(|i| !matches!(i, Item::Group { layer: CoreKind::WorldLand, items, .. } if items.iter().any(|g| matches!(g, Item::Group { consequence: true, clip: Some(_), .. })))),
        "a river that ends inland cut the coast"
    );
}

#[test]
fn the_mouth_breaks_the_coast_ink_at_every_angle() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    // A round island of radius 40 about (50, 50), and a river to just past its coast every 30°,
    // at its sea end (the first step) or its inland end.
    let ring: Vec<GridPoint> = (0..96)
        .map(|k| {
            let (s, c) = canon_sin_cos(k as f64 / 96.0);
            p(50.0 + 40.0 * c, 50.0 + 40.0 * s)
        })
        .collect();
    let disc = MultiPolygon::new([Polygon::new(Ring::new(ring, &Limits::default()).unwrap(), [])]);
    let (mut map, land) = add(&map, CoreKind::WorldLand, region(&mut bk, disc), &mut bk);
    let mut mouths = Vec::new();
    for k in 0..12 {
        let (s, c) = canon_sin_cos(k as f64 / 12.0);
        let inland = (50.0 + 15.0 * c, 50.0 + 15.0 * s);
        let sea = (50.0 + 41.0 * c, 50.0 + 41.0 * s);
        let r = if k % 2 == 0 {
            river(vec![p(inland.0, inland.1), p(sea.0, sea.1)], preset(0.0, 2.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast])
        } else {
            river(vec![p(sea.0, sea.1), p(inland.0, inland.1)], preset(0.0, 2.0), 2, LineSide::First, [LineEnd::Coast, LineEnd::Free])
        };
        map = add(&map, CoreKind::WorldWater, r, &mut bk).0;
        mouths.push((inland, sea));
    }
    let built = build(&map, &look(LOOK));
    for (inland, sea) in mouths {
        // Away from each mouth: farther than a sixth of the circle's arc between two rivers.
        broken_at_one(&built, land, inland, sea, 0.6, 10.0);
    }
}

/// [`broken_at`] for one of several rivers: only near its mouth (from 10 map units before it to
/// `ahead` past it, along its line), the gap across it and ink beside it.
pub fn broken_at_one(built: &Built, land: ObjectId, from: (f64, f64), mouth: (f64, f64), half: f64, ahead: f64) {
    let (line, clip) = water_line(built, land);
    let (fx, fy, mx, my) = (from.0 * MU as f64, from.1 * MU as f64, mouth.0 * MU as f64, mouth.1 * MU as f64);
    let len = ((mx - fx) * (mx - fx) + (my - fy) * (my - fy)).sqrt();
    let (ux, uy) = ((mx - fx) / len, (my - fy) / len);
    let (mut gap, mut ink) = (0, 0);
    for (x, y) in along(&line) {
        let s = (x - fx) * ux + (y - fy) * uy;
        let off = ((x - fx) * uy - (y - fy) * ux).abs() / MU as f64;
        // Only near this mouth: past it, the line may meet other coasts.
        if s <= 0.0 || s - len > ahead * MU as f64 || len - s > 10.0 * MU as f64 {
            continue;
        }
        if off < half {
            assert!(!inked(&clip, x, y), "the coast's line is drawn across the mouth toward {mouth:?} at ({x}, {y})");
            gap += 1;
        } else if (4.0..8.0).contains(&off) {
            assert!(inked(&clip, x, y), "the coast's line is broken beside the mouth toward {mouth:?} at ({x}, {y})");
            ink += 1;
        }
    }
    assert!(gap > 0 && ink > 0, "toward {mouth:?}: {gap} points in the gap, {ink} beside it");
}

#[test]
fn rivers_are_drawn_from_the_recipe_they_store() {
    let mut bk = Bookkeeping::default();
    let (mut map, _) = island(&mut bk);
    let steps = vec![p(20.0, 80.0), p(40.0, 50.0), p(70.0, 40.0), p(90.0, 10.0)];
    let mut ids = Vec::new();
    for (recipe, irregularity) in [(1, 0.0), (2, 0.0), (2, 0.8)] {
        let preset = RiverPreset { irregularity, ..preset(3.0, 2.5) };
        let (m, id) = add(&map, CoreKind::WorldWater, river(steps.clone(), preset, recipe, LineSide::Last, [LineEnd::Free, LineEnd::Free]), &mut bk);
        map = m;
        ids.push((id, preset, recipe));
    }
    let built = build(&map, &look(LOOK));
    let mut bodies = Vec::new();
    for (id, preset, recipe) in ids {
        let (group, _) = groups_of(&built, id).into_iter().next().unwrap();
        let (body, _, _) = paths(group).into_iter().find(|(_, s, _)| *s == PathStyle::Fill).unwrap();
        let made =
            fantasymapcraft_lines::river(&steps, river_mouth(LineSide::Last), &river_preset(&preset, Seed(11), recipe), &Limits::default(), &lines_budget())
                .unwrap();
        assert_eq!(**body, made.outline, "recipe {recipe} is not drawn as lines builds it");
        bodies.push(Arc::clone(body));
    }
    assert!(bodies[0] != bodies[2] && bodies[1] != bodies[2], "an irregular river is drawn as a regular one");
}

/// A look that gives its inland water a line draws rivers' banks as wide as its lakes' shores, and still opens the coast's
/// line at the mouth past them; one that gives none draws them as thin as ever.
#[test]
fn a_rivers_banks_are_as_wide_as_the_looks_lakeshores() {
    let mut bk = Bookkeeping::default();
    let (map, land) = island(&mut bk);
    let r = river(vec![p(20.0, 50.0), p(101.0, 50.0)], preset(0.0, 6.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, id) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let bank = |look: &fantasymapcraft_pack::Look| {
        let built = build(&map, look);
        broken_at(&built, land, (20.0, 50.0), (101.0, 50.0), 1.0, 8.0);
        let (group, _) = groups_of(&built, id).into_iter().next().unwrap();
        paths(group).into_iter().find_map(|(_, s, _)| if let PathStyle::Stroke { width } = s { Some(width.0) } else { None }).unwrap()
    };
    let lined = |width: &str| look(&LOOK.replace("ink = \"#3d6470\"", &format!("ink = \"#3d6470\"\nwater_line = {{ distance = 1.0, width = {width} }}")));
    assert_eq!(bank(&lined("2.0")), 2 * MU);
    assert_eq!(bank(&look(LOOK)), (fantasymapcraft_derive::build::BANK_MU * MU as f64).round() as i64);
}

#[test]
fn a_river_shows_only_over_land() {
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    // A lake in the land, and a river from the land into it and on out to sea.
    let (map, _) = add(&map, CoreKind::WorldWater, square(&mut bk, 40 * MU, 40 * MU, 20 * MU), &mut bk);
    let r = river(vec![p(10.0, 50.0), p(50.0, 50.0), p(130.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, id) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(LOOK));
    let (_, clip) = groups_of(&built, id).into_iter().next().unwrap();
    let clip = clip.expect("not clipped");
    for (x, show) in [(20.0, true), (35.0, true), (50.0, false), (70.0, true), (110.0, false)] {
        assert_eq!(inside(&clip, x * MU as f64, 50.0 * MU as f64), show, "at x = {x}");
    }
    // A hidden lake cuts nothing: the river shows across it.
    let (map, layer) = map.with_new_node(CoreKind::WorldWater, None, "Lakes", false, &mut bk).unwrap();
    let (map, _) = map.with_new_object(CoreKind::WorldWater, Some(layer), square(&mut bk, 20 * MU, 70 * MU, 20 * MU), &mut bk).unwrap();
    let r = river(vec![p(10.0, 80.0), p(50.0, 80.0)], preset(0.0, 2.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
    let (map, across) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let hidden = map.with_visible(LayerTarget::Node(layer), false).unwrap();
    for (map, shown) in [(&map, false), (&hidden, true)] {
        let built = build(map, &look(LOOK));
        let (_, clip) = groups_of(&built, across).into_iter().next().unwrap();
        assert_eq!(inside(&clip.unwrap(), 30.0 * MU as f64, 80.0 * MU as f64), shown, "a lake shown: {}", !shown);
    }
}

#[test]
fn a_river_with_no_land_under_it_is_reported() {
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let r = river(vec![p(130.0, 20.0), p(160.0, 60.0)], preset(1.0, 2.0), 2, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
    let (map, id) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(LOOK));
    assert!(groups_of(&built, id).is_empty(), "a river at sea is drawn");
    assert!(built.notices.iter().any(|n| matches!(n, Notice::RiversAtSea { count: 1, .. })), "{:?}", built.notices);
}

/// A river without an amplitude runs in a wide curve past its steps. A list made in a room leaves out what lies far from its region: not
/// such a river whose curve comes there while every step lies far away.
#[test]
fn a_smooth_river_is_drawn_in_a_room_where_its_curve_leaves_its_steps_behind() {
    use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
    let mut bk = Bookkeeping::default();
    let steps = vec![p(-800.0, 1800.0), p(-800.0, 0.0), p(800.0, 0.0), p(800.0, 1800.0)];
    let r = river(steps, preset(0.0, 3.0), fantasymapcraft_lines::river::SMOOTH_RECIPE, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
    let (map, id) = add(&new_map(&mut bk), CoreKind::WorldWater, r, &mut bk);
    let made = |y: f64, room: Option<u64>| {
        let region = fantasymapcraft_geom::GridRect::new(p(-4.0, y - 4.0), p(4.0, y + 4.0));
        let cancel = CancelToken::new();
        let work = Work::new(Budget::default(), &cancel, &NoProgress);
        let mut work = if let Some(room) = room { work.in_room(room) } else { work };
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        build_display_list(view, &look(LOOK), Lod::FULL, region, &Partition::none(), &mut work).unwrap()
    };
    // The farthest it comes from its steps, midway between two of them.
    let y = (12..32).map(|i| -8.0 * f64::from(i)).rfind(|y| !groups_of(&made(*y, None), id).is_empty()).expect("drawn");
    assert!(y < -150.0, "its curve leaves its steps behind: {y}");
    assert_eq!(groups_of(&made(y, Some(1 << 32)), id).len(), 1);
    assert!(groups_of(&made(y - 1000.0, Some(1 << 32)), id).is_empty(), "and is left out far from its curve");
}

/// #1013: a list that leaves out what it has no room for draws all else, in what room it has, says how many of what it left out, and
/// draws them in as much room as it then says it needs, as a list without a room does.
#[test]
fn a_list_leaves_out_only_the_river_it_has_no_room_to_make() {
    use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, Fonts, InOrder, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
    let mut bk = Bookkeeping::default();
    let ends = [LineEnd::Free, LineEnd::Free];
    let short = river(vec![p(-90.0, 90.0), p(-60.0, 90.0)], preset(1.0, 2.0), 1, LineSide::Last, ends);
    let zigzag = (0..60).map(|i| p(f64::from(i) * 3.0 - 90.0, if i % 2 == 0 { -80.0 } else { 80.0 })).collect();
    let (map, first) = add(&new_map(&mut bk), CoreKind::WorldWater, short.clone(), &mut bk);
    let (map, long) = add(&map, CoreKind::WorldWater, river(zigzag, preset(1.0, 2.0), 2, LineSide::Last, ends), &mut bk);
    let (map, last) = add(&map, CoreKind::WorldWater, short, &mut bk);
    let cancel = CancelToken::new();
    let made = |work: &mut Work<'_>| {
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        build_display_list(view, &look(LOOK), Lod::FULL, map.meta().extent, &Partition::none(), work)
    };
    let meter = || Work::new(Budget::default(), &cancel, &NoProgress);
    let free = made(&mut meter()).unwrap();
    let room = 1 << 20;
    assert!(matches!(made(&mut meter().in_room(room)), Err(DeriveError::OutOfRoom { .. })), "a list that leaves nothing out stops");
    let mut work = meter().in_room(room).leaving_out();
    let part = made(&mut work).unwrap();
    assert_eq!([first, long, last].map(|id| groups_of(&part, id).len()), [1, 0, 1]);
    assert!(part.list.retained_bytes().unwrap() <= room);
    let said = |built: &fantasymapcraft_derive::Built| built.notices.iter().filter(|n| matches!(n, Notice::NoRoom { count: 1, .. })).count();
    assert_eq!((said(&part), said(&free)), (1, 0), "{:?}", part.notices);
    let needed = work.room_needed();
    let mut work = meter().in_room(needed).leaving_out();
    let whole = made(&mut work).unwrap();
    assert!(needed > room && work.room_needed() == needed, "{needed}, then {}", work.room_needed());
    assert_eq!((&whole.list, &whole.notices), (&free.list, &free.notices));
}

/// With no land region at all, a river is drawn whole and unclipped, and is not reported at sea.
#[test]
fn a_river_with_no_land_at_all_is_drawn_whole_and_unclipped() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let steps = vec![p(10.0, 10.0), p(60.0, 30.0)];
    let made_preset = preset(1.0, 2.0);
    let r = river(steps.clone(), made_preset, 1, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
    let (map, id) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(LOOK));
    let (group, clip) = groups_of(&built, id).into_iter().next().expect("a river with no land is not drawn");
    assert!(clip.is_none(), "a river with no land is clipped");
    let made = fantasymapcraft_lines::river(&steps, river_mouth(LineSide::Last), &river_preset(&made_preset, Seed(11), 1), &Limits::default(), &lines_budget())
        .unwrap();
    let drawn_paths = paths(group);
    assert!(drawn_paths.iter().any(|(_, s, _)| *s == PathStyle::Fill), "the river draws no fill");
    assert!(drawn_paths.iter().all(|(geom, _, _)| Arc::as_ref(geom) == &made.outline), "the river is not drawn whole");
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::RiversAtSea { .. })), "a river with no land is reported at sea: {:?}", built.notices);
}

#[test]
fn a_slanting_mouth_breaks_the_coast_ink_across_its_whole_width() {
    // The coast at x = 200; the mouth just past it; the river reaching it at an angle to the coast.
    for degrees in [60.0, 45.0, 30.0, 20.0, 10.0] {
        let mut bk = Bookkeeping::default();
        let map = new_map(&mut bk);
        let (map, land) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 200 * MU), &mut bk);
        let (s, c) = canon_sin_cos(degrees / 360.0);
        let mouth = (200.5, 100.0);
        let from = (mouth.0 - 40.0 * s, mouth.1 - 40.0 * c);
        let r = river(vec![p(from.0, from.1), p(mouth.0, mouth.1)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
        let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
        let built = build(&map, &look(LOOK));
        assert!(!built.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { .. })), "{degrees}°: {:?}", built.notices);
        // Within the mouth's half width (1.5) of its line: no ink; well beside it: ink.
        broken_at(&built, land, from, mouth, 1.4, 3.0);
    }
}

/// A mouth meeting the coast at about 3° (past `MIN_MOUTH_SINE`) is cut for a bounded stretch
/// only, and reported as too slantwise for its whole width.
#[test]
fn a_mouth_at_three_degrees_is_cut_partly_and_reported_slantwise() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, land) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 200 * MU), &mut bk);
    let (s, c) = canon_sin_cos(3.0 / 360.0);
    let mouth = (200.5, 100.0);
    let from = (mouth.0 - 40.0 * s, mouth.1 - 40.0 * c);
    let r = river(vec![p(from.0, from.1), p(mouth.0, mouth.1)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, id) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(LOOK));
    // And its river is named.
    let of = |rivers: &[fantasymapcraft_derive::NamedLabel]| rivers.iter().map(|r| r.id).eq([id]);
    assert!(
        built.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { count: 1, reason, rivers } if reason.contains("too slantwise") && of(rivers))),
        "a 3° mouth is not reported slantwise: {:?}",
        built.notices
    );
    // Cut across the mouth's width, and only for a bounded stretch: the coast's line is inked
    // again well either side of the mouth along the coast.
    broken_at(&built, land, from, mouth, 0.6, 6.0);
    let (_, clip) = water_line(&built, land);
    for y in [70.0, 130.0] {
        assert!(inked(&clip, 200.0 * MU as f64, y * MU as f64), "the cut runs on unboundedly to y = {y}");
    }
}

#[test]
fn a_mouth_cuts_only_its_own_coast() {
    // Two islands across a strait 3.5 map units wide; a river reaches the strait from the west one.
    let mut bk = Bookkeeping::default();
    let (map, west) = island(&mut bk);
    let (map, east) = add(&map, CoreKind::WorldLand, square(&mut bk, 103 * MU + MU / 2, 0, 50 * MU), &mut bk);
    let r = river(vec![p(60.0, 25.0), p(100.5, 25.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(LOOK));
    assert!(water_line(&built, west).1.is_some(), "the river's own coast is not cut");
    assert!(water_line(&built, east).1.is_none(), "the coast across the strait is cut");
}

/// The dash regions of route `id` in `built`.
fn dashes(built: &Built, id: ObjectId) -> Vec<Polygon> {
    groups_of(built, id).into_iter().flat_map(|(g, _)| paths(g)).flat_map(|(geom, _, _)| geom.polygons().to_vec()).collect()
}

#[test]
fn an_edit_leaves_the_drawn_dashes_outside_it_unchanged() {
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let steps = vec![p(10.0, 10.0), p(30.0, 12.0), p(50.0, 30.0), p(70.0, 32.0), p(90.0, 10.0)];
    let (map, id) = add(&map, CoreKind::WorldPlaces, route(steps.clone(), RouteClass::Trail, trail()), &mut bk);
    let before = dashes(&build(&map, &look(LOOK)), id);
    let mut moved = steps.clone();
    moved[2] = p(52.0, 45.0);
    let map = map.with_object(id, route(moved, RouteClass::Trail, trail()), &mut bk).unwrap();
    let after = dashes(&build(&map, &look(LOOK)), id);
    assert_ne!(before, after, "moving a step changed no dash");
    // Dashes of the first and last segments (outside the two that meet at the moved step).
    let outside = |d: &&Polygon| {
        let b = d.outer().bounds();
        b.max().x < 30 * MU || b.min().x > 70 * MU
    };
    let kept: Vec<&Polygon> = before.iter().filter(outside).collect();
    assert!(!kept.is_empty());
    assert_eq!(kept, after.iter().filter(outside).collect::<Vec<_>>(), "dashes outside the edit moved");
}

#[test]
fn every_casing_lies_below_every_routes_fill() {
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, a) = add(&map, CoreKind::WorldPlaces, route(vec![p(10.0, 50.0), p(90.0, 50.0)], RouteClass::Road, road()), &mut bk);
    let (map, b) = add(&map, CoreKind::WorldPlaces, route(vec![p(50.0, 10.0), p(50.0, 90.0)], RouteClass::Road, road()), &mut bk);
    let built = build(&map, &look(LOOK));
    let places = built.list.items().iter().find_map(|i| match i {
        Item::Group { layer: CoreKind::WorldPlaces, object: None, items, .. } => Some(items),
        _ => None,
    });
    let order: Vec<(ObjectId, bool)> = places
        .unwrap()
        .iter()
        .filter_map(|g| match g {
            Item::Group { object: Some(o), .. } => Some((*o, paths(g).len() == 1 && paths(g)[0].0.twice_area() > 0 && is_casing(&built, *o, g))),
            _ => None,
        })
        .collect();
    assert_eq!(order.iter().map(|(o, _)| *o).collect::<Vec<_>>(), vec![a, b, a, b], "{order:?}");
    assert_eq!(order.iter().map(|(_, c)| *c).collect::<Vec<_>>(), vec![true, true, false, false], "casings are not below the fills");
}

/// Whether `group` of route `o` is its casing: the wider of its two bands.
fn is_casing(built: &Built, o: ObjectId, group: &Item) -> bool {
    let areas: Vec<i128> = groups_of(built, o).iter().flat_map(|(g, _)| paths(g)).map(|(geom, _, _)| geom.twice_area()).collect();
    paths(group).first().is_some_and(|(geom, _, _)| Some(geom.twice_area()) == areas.iter().copied().max())
}

/// D179: a smooth route is drawn as `lines::curved_route` lays it out with the curve on: its
/// casing, fill and dashes are that route's, and not the straight route's bands.
#[test]
fn a_smooth_route_is_drawn_as_curved_route_draws_it() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let steps = vec![p(10.0, 60.0), p(35.0, 25.0), p(60.0, 70.0), p(90.0, 40.0)];
    let style = RouteStyle { casing_mu: 1.6, fill_mu: 1.0, dash: Some(DashPattern { width_mu: 0.3, on_mu: 2.0, off_mu: 1.0 }) };
    let (map, id) = add(&map, CoreKind::WorldPlaces, smooth_route(steps.clone(), RouteClass::Road, style), &mut bk);
    let built = build(&map, &look(LOOK));
    let made = fantasymapcraft_lines::curved_route(&steps, true, &route_style(&style), &Limits::default(), &lines_budget()).unwrap();
    assert!(!made.dashes.is_empty(), "the smooth route laid out no dashes");
    let straight = fantasymapcraft_lines::curved_route(&steps, false, &route_style(&style), &Limits::default(), &lines_budget()).unwrap();
    assert_ne!(made.fill, straight.fill, "the curved route is the straight one");
    let drawn: Vec<Arc<MultiPolygon>> = groups_of(&built, id).into_iter().flat_map(|(g, _)| paths(g)).map(|(geom, _, _)| Arc::clone(geom)).collect();
    assert!(drawn.iter().any(|geom| **geom == made.casing), "the casing is not the curved route's");
    assert!(drawn.iter().any(|geom| **geom == made.fill), "the fill is not the curved route's");
    assert!(drawn.iter().all(|geom| **geom != straight.fill), "the straight fill is drawn for a smooth route");
    let dashes = MultiPolygon::new(made.dashes.iter().flat_map(|d| d.region.polygons().iter().cloned()));
    assert!(drawn.iter().any(|geom| **geom == dashes), "the dashes are not the curved route's");
}

/// The list of one hostile line alone on the island, and the line's id.
fn hostile_alone(content: ObjectContent, core: CoreKind) -> (Built, ObjectId) {
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, id) = add(&map, core, content, &mut bk);
    (build(&map, &look(LOOK)), id)
}

/// Asserts a hostile line on its own was refused by name and drawn nothing.
fn assert_refused(content: ObjectContent, core: CoreKind) {
    let (built, id) = hostile_alone(content, core);
    assert!(groups_of(&built, id).is_empty(), "a refused line is drawn: {:?}", built.notices);
    assert!(
        built.notices.iter().any(|n| matches!(n, Notice::Undrawable { what: PayloadKind::Line, count: 1, .. })),
        "a refused line is not reported: {:?}",
        built.notices
    );
}

#[test]
fn a_river_of_an_unknown_recipe_is_refused_and_reported() {
    assert_refused(river(vec![p(10.0, 10.0), p(40.0, 40.0)], preset(1.0, 1.0), 99, LineSide::First, [LineEnd::Free, LineEnd::Free]), CoreKind::WorldWater);
}

#[test]
fn bands_past_the_maps_edge_are_refused_and_reported() {
    let edge = Limits::default().max_extent_quanta() as f64 / MU as f64;
    assert_refused(
        route(vec![p(edge - 1.0, 0.0), p(edge - 1.0, 50.0)], RouteClass::Road, RouteStyle { casing_mu: 1000.0, fill_mu: 1000.0, dash: None }),
        CoreKind::WorldPlaces,
    );
}

#[test]
fn a_river_needing_too_many_points_is_refused_and_reported() {
    let edge = Limits::default().max_extent_quanta() as f64 / MU as f64;
    assert_refused(
        river(vec![p(50.0, 50.0), p(edge - 1.0, 50.0)], preset(10_000.0, 5_000.0), 2, LineSide::Last, [LineEnd::Free, LineEnd::Coast]),
        CoreKind::WorldWater,
    );
}

#[test]
fn dashes_past_the_budget_are_refused_and_reported() {
    let edge = Limits::default().max_extent_quanta() as f64 / MU as f64;
    assert_refused(
        route(
            vec![p(-edge + 1.0, -edge + 1.0), p(edge - 1.0, edge - 1.0)],
            RouteClass::SeaRoute,
            RouteStyle { casing_mu: 0.0, fill_mu: 0.0, dash: Some(DashPattern { width_mu: 0.01, on_mu: 0.05, off_mu: 0.05 }) },
        ),
        CoreKind::WorldPlaces,
    );
}

#[test]
fn a_degenerate_river_is_drawn_and_never_a_panic() {
    let (built, id) = hostile_alone(
        river(vec![GridPoint::new(0, 0), GridPoint::new(1, 0)], preset(0.0, 1.0), 1, LineSide::First, [LineEnd::Coast, LineEnd::Free]),
        CoreKind::WorldWater,
    );
    let groups = groups_of(&built, id);
    assert!(!groups.is_empty(), "a degenerate river is not drawn: {:?}", built.notices);
    assert!(groups.iter().flat_map(|(g, _)| paths(g)).any(|(_, s, _)| s == PathStyle::Fill), "a degenerate river draws no fill");
}

#[test]
fn a_route_doubling_back_on_itself_is_drawn_and_never_a_panic() {
    let (built, id) = hostile_alone(route(vec![p(10.0, 10.0), p(20.0, 10.0), p(10.0, 10.0)], RouteClass::Road, road()), CoreKind::WorldPlaces);
    let groups = groups_of(&built, id);
    assert!(!groups.is_empty(), "a doubling route is not drawn: {:?}", built.notices);
    let areas: Vec<i128> =
        groups.iter().flat_map(|(g, _)| paths(g)).filter(|(_, s, _)| *s == PathStyle::Fill).map(|(geom, _, _)| geom.twice_area()).filter(|a| *a > 0).collect();
    assert!(areas.len() >= 2 && areas.iter().min() < areas.iter().max(), "a doubling route draws no casing and fill: {areas:?}");
}

#[test]
fn a_list_without_rivers_at_the_sea_draws_its_land_as_before() {
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let plain = build(&map, &look(LOOK));
    let land = |b: &Built| b.list.items().iter().find(|i| matches!(i, Item::Group { layer: CoreKind::WorldLand, .. })).cloned();
    let inland = river(vec![p(20.0, 20.0), p(60.0, 30.0)], preset(2.0, 2.0), 2, LineSide::First, [LineEnd::Free, LineEnd::Free]);
    let (map, _) = add(&map, CoreKind::WorldWater, inland, &mut bk);
    let (map, _) = add(&map, CoreKind::WorldPlaces, route(vec![p(10.0, 90.0), p(90.0, 90.0)], RouteClass::Road, road()), &mut bk);
    let with = build(&map, &look(LOOK));
    assert_eq!(land(&plain), land(&with), "rivers that do not reach the sea changed the land's drawing");
    assert_eq!(plain.list.defs().clips().len() + 1, with.list.defs().clips().len(), "more than the land clip was defined");
}

#[test]
fn every_overlapping_regions_coast_is_cut_at_a_mouth() {
    // Two land regions (two fills) whose coasts both run past the mouth, half a map unit apart.
    let mut bk = Bookkeeping::default();
    let (map, a) = island(&mut bk);
    let (map, b) = add(&map, CoreKind::WorldLand, region(&mut bk, poly(&[(50.0, 0.0), (100.5, 0.0), (100.5, 100.0), (50.0, 100.0)])), &mut bk);
    let r = river(vec![p(60.0, 50.0), p(101.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(LOOK));
    broken_at(&built, a, (60.0, 50.0), (101.0, 50.0), 1.0, 6.0);
    broken_at(&built, b, (60.0, 50.0), (101.0, 50.0), 1.0, 6.0);
}

#[test]
fn finding_mouths_does_not_scan_the_coast_once_per_river() {
    use fantasymapcraft_derive::{Budget, CancelToken, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
    // A round coast of 20 000 vertices, radius 1000 map units, and 0 or 200 rivers to its sea.
    let coast: Vec<GridPoint> = (0..20_000)
        .map(|k| {
            let (s, c) = canon_sin_cos(k as f64 / 20_000.0);
            p(1000.0 * c, 1000.0 * s)
        })
        .collect();
    let disc = MultiPolygon::new([Polygon::new(Ring::new(coast, &Limits::default()).unwrap(), [])]);
    let spent = |rivers: usize| {
        let mut bk = Bookkeeping::default();
        let map = new_map(&mut bk);
        let (mut map, _) = add(&map, CoreKind::WorldLand, region(&mut bk, disc.clone()), &mut bk);
        for k in 0..rivers {
            let (s, c) = canon_sin_cos((k as f64 + 0.5) / rivers as f64);
            let r = river(vec![p(980.0 * c, 980.0 * s), p(1000.5 * c, 1000.5 * s)], preset(0.0, 2.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
            map = add(&map, CoreKind::WorldWater, r, &mut bk).0;
        }
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let built = build_display_list(
            View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
            &look(LOOK),
            Lod::FULL,
            super::extent(),
            &Partition::none(),
            &mut work,
        )
        .unwrap();
        assert!(!built.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { .. })), "{:?}", built.notices);
        work.spent()
    };
    let (none, many) = (spent(0), spent(200));
    // Scanning the coast once per river would cost 200 × 20 000 steps.
    assert!(many - none < 200 * 20_000 / 10, "200 mouths cost {} steps over the map without them", many - none);
    assert!(many < Budget::default().steps() / 8, "{many} steps of {}", Budget::default().steps());
}

fn poly(points: &[(f64, f64)]) -> MultiPolygon {
    MultiPolygon::new([Polygon::new(Ring::new(points.iter().map(|&(x, y)| p(x, y)), &Limits::default()).unwrap(), [])])
}

#[test]
fn a_mouth_short_of_its_water_cuts_nothing_and_is_reported() {
    // Lakes with a water line of their own, so a wrong cut on a lake would show.
    let lake_look = LOOK.replace("ink = \"#3d6470\"", "ink = \"#3d6470\"\nwater_line = { distance = 1.0, width = 0.15 }");
    let unbroken = |b: &Built| b.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { .. }));
    // Ending 6 map units inland of the coast, its end still marked at the coast.
    let mut bk = Bookkeeping::default();
    let (map, land) = island(&mut bk);
    let r = river(vec![p(50.0, 50.0), p(94.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let built = build(&add(&map, CoreKind::WorldWater, r, &mut bk).0, &look(LOOK));
    assert!(unbroken(&built) && water_line(&built, land).1.is_none(), "a river 6 map units inland cut the coast: {:?}", built.notices);
    // Ending 6 map units short of the lake it joins.
    let (map, lake) = add(&map, CoreKind::WorldWater, square(&mut bk, 60 * MU, 40 * MU, 20 * MU), &mut bk);
    let r = river(vec![p(20.0, 50.0), p(54.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Joins(lake)]);
    let built = build(&add(&map, CoreKind::WorldWater, r, &mut bk).0, &look(&lake_look));
    assert!(unbroken(&built) && water_line(&built, lake).1.is_none(), "a river short of its lake cut the lake's line: {:?}", built.notices);
    // At sea, 10 map units short of the island.
    let r = river(vec![p(150.0, 50.0), p(110.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let built = build(&add(&island(&mut bk).0, CoreKind::WorldWater, r, &mut bk).0, &look(LOOK));
    let island_line = built.list.items().iter().any(|i| matches!(i, Item::Group { layer: CoreKind::WorldLand, items, .. } if items.iter().any(|g| matches!(g, Item::Group { consequence: true, clip: Some(_), .. }))));
    assert!(unbroken(&built) && !island_line, "a river at sea short of the island cut its line: {:?}", built.notices);
}

/// Lakes with a water line of their own (on the land, 1 map unit out from the shore).
fn lake_look() -> fantasymapcraft_pack::Look {
    look(&LOOK.replace("ink = \"#3d6470\"", "ink = \"#3d6470\"\nwater_line = { distance = 1.0, width = 0.15 }"))
}

fn mouths_unbroken(b: &Built) -> bool {
    b.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { .. }))
}

fn sources_unbroken(b: &Built) -> bool {
    b.notices.iter().any(|n| matches!(n, Notice::SourcesUnbroken { .. }))
}

/// #301: a river that leaves a lake breaks the lake's line across its width at its source, as its
/// mouth breaks the sea's, and its mouth's cut is the one it was with a free source.
#[test]
fn a_river_leaving_a_lake_breaks_the_lakes_line_at_its_source() {
    let lake_look = lake_look();
    let mut bk = Bookkeeping::default();
    let (map, land) = island(&mut bk);
    // A lake from (60, 40) to (80, 60).
    let (map, lake) = add(&map, CoreKind::WorldWater, square(&mut bk, 60 * MU, 40 * MU, 20 * MU), &mut bk);
    // From inside the lake out across its shore (x = 80) and on to the sea.
    let steps = vec![p(62.0, 50.0), p(101.0, 50.0)];
    let leaving = river(steps.clone(), preset(0.0, 6.0), 1, LineSide::Last, [LineEnd::Joins(lake), LineEnd::Coast]);
    let built = build(&add(&map, CoreKind::WorldWater, leaving, &mut bk).0, &lake_look);
    assert!(!mouths_unbroken(&built) && !sources_unbroken(&built), "{:?}", built.notices);
    // The lake's line is broken where the river crosses it (x = 81), and drawn beside the river.
    broken_at_one(&built, lake, (91.0, 50.0), (81.0, 50.0), 0.5, 5.0);
    // The mouth breaks the sea's line as it did when the source was free.
    broken_at(&built, land, (62.0, 50.0), (101.0, 50.0), 1.0, 6.0);
    let free = river(steps, preset(0.0, 6.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let before = build(&add(&map, CoreKind::WorldWater, free, &mut bk).0, &lake_look);
    assert_eq!(water_line(&built, land), water_line(&before, land), "the source changed the mouth's cut");
    assert!(water_line(&before, lake).1.is_none(), "a free source cut the lake's line");
    // A source short of the lake it names cuts nothing, not even the sea's coast its centreline
    // crosses walking down, and is reported as a source, not as a mouth.
    let short = river(vec![p(86.0, 50.0), p(101.0, 50.0)], preset(0.0, 6.0), 1, LineSide::Last, [LineEnd::Joins(lake), LineEnd::Coast]);
    let built = build(&add(&map, CoreKind::WorldWater, short, &mut bk).0, &lake_look);
    let free = river(vec![p(86.0, 50.0), p(101.0, 50.0)], preset(0.0, 6.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let before = build(&add(&map, CoreKind::WorldWater, free, &mut bk).0, &lake_look);
    assert!(water_line(&built, lake).1.is_none(), "a source short of its lake cut its line");
    assert!(sources_unbroken(&built) && !mouths_unbroken(&built), "the failed source is not reported as one: {:?}", built.notices);
    assert_eq!(water_line(&built, land), water_line(&before, land), "a source short of its lake cut the sea's line");
}

/// A river that runs into a lake that is not shown, or out of one, has no line of it to break there, and nothing is said of it (#1014).
#[test]
fn a_hidden_lakes_missing_line_is_not_reported_at_a_river() {
    let mut bk = Bookkeeping::default();
    let (map, land) = island(&mut bk);
    let (map, layer) = map.with_new_node(CoreKind::WorldWater, None, "Lakes", false, &mut bk).unwrap();
    let (map, lake) = map.with_new_object(CoreKind::WorldWater, Some(layer), square(&mut bk, 60 * MU, 40 * MU, 20 * MU), &mut bk).unwrap();
    let into = river(vec![p(20.0, 50.0), p(65.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Joins(lake)]);
    let (map, _) = add(&map, CoreKind::WorldWater, into, &mut bk);
    let out = river(vec![p(75.0, 50.0), p(101.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Joins(lake), LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, out, &mut bk);
    let shown = build(&map, &lake_look());
    assert!(!mouths_unbroken(&shown) && !sources_unbroken(&shown) && water_line(&shown, lake).1.is_some(), "{:?}", shown.notices);
    for hidden in [map.with_visible(LayerTarget::Node(layer), false).unwrap(), map.with_node_opacity(layer, 0).unwrap()] {
        let built = build(&hidden, &lake_look());
        assert!(!mouths_unbroken(&built) && !sources_unbroken(&built), "{:?}", built.notices);
        assert_eq!(water_line(&built, land), water_line(&shown, land), "the sea's line is broken at the river's mouth as before");
    }
}

/// #301: a source cuts only the water it names, however many other coasts its river crosses
/// first, and only as wide as the river is there.
#[test]
fn a_source_cuts_only_the_water_it_names_and_only_as_wide_as_the_river() {
    let lake_look = lake_look();
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    // Short of lake A, its river crossing lake B on its way to the sea: B is not cut.
    let (with_a, a) = add(&map, CoreKind::WorldWater, square(&mut bk, 60 * MU, 40 * MU, 20 * MU), &mut bk);
    let (with_b, b) = add(&with_a, CoreKind::WorldWater, region(&mut bk, poly(&[(84.0, 40.0), (90.0, 40.0), (90.0, 60.0), (84.0, 60.0)])), &mut bk);
    let r = river(vec![p(82.0, 50.0), p(101.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Joins(a), LineEnd::Coast]);
    let built = build(&add(&with_b, CoreKind::WorldWater, r, &mut bk).0, &lake_look);
    assert!(water_line(&built, b).1.is_none() && water_line(&built, a).1.is_none(), "a source cut a lake it does not name");
    assert!(sources_unbroken(&built), "a source short of its lake is not reported: {:?}", built.notices);
    // From lake C across an islet in it (a coast it does not name, crossed first) and out over
    // C's shore far past it: C is cut where the river leaves it.
    let (with_c, c) = add(&map, CoreKind::WorldWater, square(&mut bk, 40 * MU, 30 * MU, 40 * MU), &mut bk);
    let (with_islet, _) = add(&with_c, CoreKind::WorldLand, square(&mut bk, 50 * MU, 46 * MU, 4 * MU), &mut bk);
    let r = river(vec![p(45.0, 50.0), p(101.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Joins(c), LineEnd::Coast]);
    let built = build(&add(&with_islet, CoreKind::WorldWater, r, &mut bk).0, &lake_look);
    assert!(!sources_unbroken(&built), "{:?}", built.notices);
    broken_at_one(&built, c, (91.0, 50.0), (81.0, 50.0), 0.5, 5.0);
    // A source exactly on the coast, leaving the sea inland: the river is a point there, so the
    // coast's line out at sea beside it is kept whole, and nothing is reported.
    let wide = RiverPreset { wavelength_mu: 1000.0, taper: 0.0, ..preset(0.0, 40.0) };
    let (map, land) = island(&mut bk);
    let r = river(vec![p(36.0, 50.0), p(100.0, 50.0)], wide, 1, LineSide::First, [LineEnd::Free, LineEnd::Coast]);
    let built = build(&add(&map, CoreKind::WorldWater, r, &mut bk).0, &look(LOOK));
    assert!(!sources_unbroken(&built), "{:?}", built.notices);
    let (line, clip) = water_line(&built, land);
    let near: Vec<(f64, f64)> = along(&line).into_iter().filter(|&(x, y)| x > 100.0 * MU as f64 && (y / MU as f64 - 50.0).abs() < 3.0).collect();
    assert!(!near.is_empty() && near.iter().all(|&(x, y)| inked(&clip, x, y)), "the coast's line beside a point source is cut");
}

/// R5 LI5a: a road junction draws nothing of its own and is no gap to report; the roads that meet
/// there draw from their steps as they did before they were joined (LI5b draws joins clean).
#[test]
fn a_junction_draws_nothing_and_is_not_reported() {
    use fantasymapcraft_doc::{Junction, StepJunction};
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, a) = add(&map, CoreKind::WorldPlaces, route(vec![p(10.0, 50.0), p(50.0, 50.0), p(90.0, 50.0)], RouteClass::Road, road()), &mut bk);
    let (map, b) = add(&map, CoreKind::WorldPlaces, route(vec![p(50.0, 10.0), p(50.0, 50.0)], RouteClass::Road, road()), &mut bk);
    let apart = build(&map, &look(LOOK));
    let (map, j) = add(&map, CoreKind::WorldPlaces, ObjectContent::new("Junction", Payload::Junction(Junction { at: p(50.0, 50.0) })), &mut bk);
    let mut joined = map.clone();
    for (r, step) in [(a, 1), (b, 1)] {
        let mut c = joined.object(r).unwrap().content().clone();
        if let Payload::Line(l) = &mut c.payload {
            l.junctions = vec![StepJunction { step, node: j }];
        }
        joined = joined.with_object(r, c, &mut bk).unwrap();
    }
    assert!(joined.check_network().is_ok());
    let built = build(&joined, &look(LOOK));
    assert_eq!(built.list.items(), apart.list.items(), "the junction changed the drawing");
    assert_eq!(built.notices, apart.notices, "the junction was reported");
}

// R5 LI5b: road junctions drawn clean, in one composed group and across them (plan note
// road-networks §6, §8; HP-06 §5.4). The checks read the list as a back end draws it: at sample
// points, the weight of each colour in the composed result, groups at their opacity.

use std::collections::BTreeMap;

use fantasymapcraft_doc::{Junction, LayerId, StepJunction};

/// A point in map units, and a road: its steps and the step that meets the junction.
type Pt = (f64, f64);
type Road = (Vec<Pt>, u32);

const PLACES_FILL: [u8; 4] = [0xf4, 0xec, 0xd8, 0xff];
const PLACES_INK: [u8; 4] = [0x4a, 0x3a, 0x2a, 0xff];

/// Each colour's weight at `(x, y)` (quanta) in `items` composed over nothing, as the back ends
/// compose them (source over, a group composed alone, then over at its opacity, inside its clip).
pub fn weights(built: &Built, items: &[Item], x: f64, y: f64) -> BTreeMap<[u8; 4], f64> {
    let mut w: BTreeMap<[u8; 4], f64> = BTreeMap::new();
    let over = |w: &mut BTreeMap<[u8; 4], f64>, top: BTreeMap<[u8; 4], f64>, alpha: f64| {
        let cover: f64 = top.values().sum::<f64>() * alpha;
        w.values_mut().for_each(|v| *v *= 1.0 - cover);
        for (c, v) in top {
            *w.entry(c).or_default() += v * alpha;
        }
    };
    for item in items {
        match item {
            Item::Path { geom, style: PathStyle::Fill, paint: Paint::Solid(c) } if inside(geom, x, y) => {
                over(&mut w, BTreeMap::from([(c.0, 1.0)]), f64::from(c.0[3]) / 255.0);
            }
            Item::Group { opacity, clip, items, .. } => {
                if clip.and_then(|c| built.list.defs().clip(c)).is_some_and(|c| !inside(c, x, y)) {
                    continue;
                }
                let inner = weights(built, items, x, y);
                over(&mut w, inner, opacity.get());
            }
            _ => {}
        }
    }
    w
}

/// How much of the places layer's ink (the casings') shows at `(x, y)` (map units).
fn ink(built: &Built, x: f64, y: f64) -> f64 {
    let w = weights(built, built.list.items(), x * MU as f64, y * MU as f64);
    w.get(&PLACES_INK).copied().unwrap_or(0.0)
}

/// Every edge of every path in the places layer's group.
fn places_edges(built: &Built) -> Vec<(GridPoint, GridPoint)> {
    let mut out = Vec::new();
    let mut stack: Vec<&Item> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { layer: CoreKind::WorldPlaces, items, .. } => stack.extend(items.iter()),
            Item::Path { geom, .. } => out.extend(geom.rings().flat_map(|r| r.edges().collect::<Vec<_>>())),
            _ => {}
        }
    }
    out
}

/// Whether `(x, y)` (quanta) lies within `d` quanta of any of `edges`: a sample there could fall in
/// a sliver of the grid's rounding, which no back end shows.
fn near_edge(edges: &[(GridPoint, GridPoint)], x: f64, y: f64, d: f64) -> bool {
    edges.iter().any(|&(a, b)| {
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let (vx, vy) = (bx - ax, by - ay);
        let len2 = vx * vx + vy * vy;
        let t = if len2 > 0.0 { (((x - ax) * vx + (y - ay) * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let (px, py) = (ax + vx * t - x, ay + vy * t - y);
        px * px + py * py < d * d
    })
}

/// Sample points (map units) inside the fill of a road `fill_mu` wide, along its stretch from `j`
/// toward `to`, up to `reach` from `j`: across its width, every tenth of a map unit along it.
fn fill_samples(j: (f64, f64), to: (f64, f64), fill_mu: f64, reach: f64) -> Vec<(f64, f64)> {
    let (dx, dy) = (to.0 - j.0, to.1 - j.1);
    let len = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = (dx / len, dy / len);
    let half = fill_mu / 2.0 * 0.8;
    let mut out = Vec::new();
    let mut s = 0.05;
    while s < reach.min(len) {
        for k in -2..=2 {
            let off = half * f64::from(k) / 2.0;
            out.push((j.0 + ux * s - uy * off, j.1 + uy * s + ux * off));
        }
        s += 0.1;
    }
    out
}

/// The most ink at the deep samples (more than 4 quanta from any edge drawn in the places layer).
fn most_ink(built: &Built, samples: &[(f64, f64)]) -> f64 {
    let edges = places_edges(built);
    samples.iter().filter(|&&(x, y)| !near_edge(&edges, x * MU as f64, y * MU as f64, 4.0)).map(|&(x, y)| ink(built, x, y)).fold(0.0, f64::max)
}

/// A user layer of the places core layer at `opacity` percent, on top.
fn places_layer(map: &Map, name: &str, opacity: u8, bk: &mut Bookkeeping) -> (Map, LayerId) {
    let (map, layer) = map.with_new_node(CoreKind::WorldPlaces, None, name, false, bk).unwrap();
    (map.with_node_opacity(layer, opacity).unwrap(), layer)
}

fn road_in(map: &Map, layer: Option<LayerId>, steps: &[(f64, f64)], style: RouteStyle, bk: &mut Bookkeeping) -> (Map, ObjectId) {
    let class = if style.casing_mu > 0.0 { RouteClass::Road } else { RouteClass::Trail };
    map.with_new_object(CoreKind::WorldPlaces, layer, route(steps.iter().map(|&(x, y)| p(x, y)).collect(), class, style), bk).unwrap()
}

/// `map` with a junction at `at` that each road of `members` meets at its step.
fn joined(map: &Map, at: (f64, f64), members: &[(ObjectId, u32)], bk: &mut Bookkeeping) -> Map {
    let (mut map, j) = add(map, CoreKind::WorldPlaces, ObjectContent::new("Junction", Payload::Junction(Junction { at: p(at.0, at.1) })), bk);
    for &(r, step) in members {
        let mut c = map.object(r).unwrap().content().clone();
        if let Payload::Line(l) = &mut c.payload {
            l.junctions.push(StepJunction { step, node: j });
            l.junctions.sort();
        }
        map = map.with_object(r, c, bk).unwrap();
    }
    map
}

/// Whether the list has a patch: a group of an object that is none of `routes`, in the places
/// layer.
fn has_patch(built: &Built, routes: &[ObjectId]) -> bool {
    let mut stack: Vec<&Item> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        if let Item::Group { layer: CoreKind::WorldPlaces, object, items, .. } = item {
            if object.is_some_and(|o| !routes.contains(&o)) {
                return true;
            }
            stack.extend(items.iter());
        }
    }
    false
}

fn seams(built: &Built) -> Vec<&Notice> {
    built.notices.iter().filter(|n| matches!(n, Notice::JunctionSeam { .. })).collect()
}

/// The point `len` map units from `from` at `degrees` (counter-clockwise from +x).
fn at_angle(from: (f64, f64), degrees: f64, len: f64) -> (f64, f64) {
    let (s, c) = canon_sin_cos(degrees / 360.0);
    (from.0 + len * c, from.1 + len * s)
}

/// The shapes of HP-06 §5.4, about (50, 50): each road's steps, the step that meets the junction,
/// and the far points of its stretches from it.
fn shapes() -> Vec<(&'static str, Vec<Road>)> {
    let j = (50.0, 50.0);
    let end = |deg: f64| (vec![at_angle(j, deg, 30.0), j], 1);
    let through = |deg: f64| (vec![at_angle(j, deg, 30.0), j, at_angle(j, deg + 180.0, 30.0)], 1);
    vec![
        ("a T", vec![through(0.0), end(90.0)]),
        ("a joined X", vec![through(0.0), through(70.0)]),
        ("five ways", (0..5).map(|k| end(f64::from(k) * 72.0 + 10.0)).collect()),
        ("a shallow merge", vec![through(0.0), end(10.0)]),
    ]
}

/// The samples inside every road's fill of `roads` near `j`.
fn samples_of(roads: &[Road], j: (f64, f64), reach: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for (steps, at) in roads {
        let at = *at as usize;
        for n in [at.checked_sub(1), Some(at + 1)].into_iter().flatten() {
            if let Some(&to) = steps.get(n) {
                out.extend(fill_samples(j, to, road().fill_mu, reach));
            }
        }
    }
    out
}

/// The map of `roads` (the first in `lower`, the rest in `upper`, each `None` for the places
/// layer's own), joined at (50, 50) or not.
fn junction_map(roads: &[Road], lower: Option<u8>, upper: Option<u8>, join: bool, bk: &mut Bookkeeping) -> (Map, Vec<ObjectId>) {
    let (mut map, _) = island(bk);
    let mut layers = [None, None];
    for (slot, opacity) in [lower, upper].into_iter().enumerate() {
        if let Some(o) = opacity {
            let (m, l) = places_layer(&map, if slot == 0 { "Lower" } else { "Upper" }, o, bk);
            map = m;
            layers[slot] = Some(l);
        }
    }
    let mut ids = Vec::new();
    for (k, (steps, _)) in roads.iter().enumerate() {
        let (m, id) = road_in(&map, layers[usize::from(k > 0)], steps, road(), bk);
        map = m;
        ids.push(id);
    }
    if join {
        let members: Vec<(ObjectId, u32)> = ids.iter().zip(roads).map(|(&id, (_, at))| (id, *at)).collect();
        map = joined(&map, (50.0, 50.0), &members, bk);
        assert!(map.check_network().is_ok());
    }
    (map, ids)
}

#[test]
fn a_junction_draws_as_one_surface() {
    // A T, a joined X, five ways and a shallow merge: in one layer; across two opaque layers; and
    // with the first road in a layer at half opacity below the others. No casing shows through a
    // fill anywhere the roads meet.
    for (name, roads) in shapes() {
        let samples = samples_of(&roads, (50.0, 50.0), 20.0);
        for (lower, upper) in [(None, None), (Some(100), Some(100)), (Some(50), Some(100))] {
            let mut bk = Bookkeeping::default();
            let (map, _) = junction_map(&roads, lower, upper, true, &mut bk);
            let built = build(&map, &look(LOOK));
            let worst = most_ink(&built, &samples);
            assert!(worst < 1e-9, "{name}, layers {lower:?} {upper:?}: a casing shows through a fill ({worst})");
            assert!(seams(&built).is_empty(), "{name}: {:?}", built.notices);
            if lower == Some(50) {
                // Unjoined, the upper casings cross the faded road's fill.
                let (apart, _) = junction_map(&roads, lower, upper, false, &mut bk);
                let unjoined = most_ink(&build(&apart, &look(LOOK)), &samples);
                assert!(unjoined > 0.5, "{name}: the unjoined roads already looked joined ({unjoined})");
            }
        }
    }
}

/// `map` with `rgba` as the own colour of `role` of the line `id`.
pub fn recoloured(map: &Map, id: ObjectId, role: &str, rgba: [u8; 4], bk: &mut Bookkeeping) -> Map {
    let mut content = map.object(id).unwrap().content().clone();
    content.style.colours.push(fantasymapcraft_doc::RoleColour { role: fantasymapcraft_doc::RefId::new(role).unwrap(), rgba });
    map.with_object(id, content, bk).unwrap()
}

/// D272: two roads of colours of their own meet one of a layer above: each keeps its colour over that road's casing, up to
/// its fill.
#[test]
fn a_junction_across_layers_keeps_each_roads_own_colour() {
    let mut bk = Bookkeeping::default();
    let j = (50.0, 50.0);
    let (red, green) = ([200, 20, 20, 255], [20, 160, 20, 255]);
    let (map, _) = island(&mut bk);
    let arms = [at_angle(j, 40.0, 30.0), at_angle(j, 140.0, 30.0)];
    let (map, first) = road_in(&map, None, &[arms[0], j, at_angle(j, 220.0, 30.0)], road(), &mut bk);
    let (map, second) = road_in(&map, None, &[arms[1], j], road(), &mut bk);
    let (map, above) = places_layer(&map, "Above", 50, &mut bk);
    let (map, upper) = road_in(&map, Some(above), &[(20.0, 50.0), j, (80.0, 50.0)], road(), &mut bk);
    let map = recoloured(&recoloured(&map, first, "paper", red, &mut bk), second, "paper", green, &mut bk);
    let map = joined(&map, j, &[(first, 1), (second, 1), (upper, 1)], &mut bk);
    let built = build(&map, &look(LOOK));
    assert!(has_patch(&built, &[first, second, upper]));
    let edges = places_edges(&built);
    for (k, colour) in [red, green].into_iter().enumerate() {
        let (arm, other) = (arms[k], arms[1 - k]);
        // Clear of the other arm, and past the upper road's fill, along its casing and beyond.
        let apart = |x: f64, y: f64| ((x - j.0) * (other.1 - j.1) - (y - j.1) * (other.0 - j.0)).abs() / 30.0 > 0.55;
        let samples =
            fill_samples(j, arm, road().fill_mu, 6.0).into_iter().filter(|&(x, y)| (y - j.1).abs() > 0.5 && (x - j.0) * (arm.0 - j.0) > 0.0 && apart(x, y));
        let mut checked = 0;
        for (x, y) in samples.filter(|&(x, y)| !near_edge(&edges, x * MU as f64, y * MU as f64, 4.0)) {
            let w = weights(&built, built.list.items(), x * MU as f64, y * MU as f64);
            assert!(w.get(&colour).is_some_and(|w| *w > 0.999), "({x}, {y}): {w:?}");
            checked += 1;
        }
        assert!(checked > 50, "{checked}");
    }
}

#[test]
fn roads_meeting_across_layers_join_clean_down_to_a_shallow_angle() {
    // A road through (50, 50) in an opaque layer, and one ending there from above, in a layer at
    // half opacity, at every angle down to 4°.
    for degrees in [90.0, 60.0, 30.0, 15.0, 8.0, 4.0] {
        let roads = vec![(vec![(0.0, 50.0), (50.0, 50.0), (100.0, 50.0)], 1), (vec![at_angle((50.0, 50.0), 180.0 - degrees, 60.0), (50.0, 50.0)], 1)];
        let lower = samples_of(&roads[..1], (50.0, 50.0), 40.0);
        let upper = samples_of(&roads[1..], (50.0, 50.0), 40.0);
        let mut bk = Bookkeeping::default();
        let (map, ids) = junction_map(&roads, None, Some(50), true, &mut bk);
        let built = build(&map, &look(LOOK));
        assert!(has_patch(&built, &ids), "{degrees}°: no patch across the layers");
        assert!(seams(&built).is_empty(), "{degrees}°: {:?}", built.notices);
        let worst = most_ink(&built, &lower);
        assert!(worst < 1e-9, "{degrees}°: the upper casing shows through the lower road's fill ({worst})");
        // Through the faded road's fill only the lower casing shows, at most as faint as the layer.
        let faint = most_ink(&built, &upper);
        assert!(faint <= 0.5 + 1e-9, "{degrees}°: {faint}");
        let (apart, _) = junction_map(&roads, None, Some(50), false, &mut bk);
        let unjoined = most_ink(&build(&apart, &look(LOOK)), &lower);
        assert!(unjoined > 0.4, "{degrees}°: unjoined, the upper casing did not cross the lower fill ({unjoined})");
    }
}

#[test]
fn a_hidden_road_at_a_junction_leaves_no_stub() {
    // A road and a trail through (50, 50) in an opaque layer, a road ending there from above in a
    // layer at half opacity, and one more ending there in a layer of its own: that layer hidden,
    // or at 0 %, draws as if its road were gone (no stub in the patch, no gap in the dashes).
    let j = (50.0, 50.0);
    let lists = |second: Option<bool>, upper: u8| {
        let mut bk = Bookkeeping::default();
        let (map, _) = island(&mut bk);
        let (map, low) = places_layer(&map, "Low", 100, &mut bk);
        let (map, side) = places_layer(&map, "Side", 100, &mut bk);
        let (map, high) = places_layer(&map, "High", upper, &mut bk);
        let (map, a) = road_in(&map, Some(low), &[(0.0, 50.0), j, (100.0, 50.0)], road(), &mut bk);
        let (map, b) = road_in(&map, Some(high), &[at_angle(j, 120.0, 40.0), j], road(), &mut bk);
        // A trail through the junction close along the second road, whose fill would cut its dashes.
        let (map, t) = road_in(&map, Some(low), &[at_angle(j, 245.0, 40.0), j, at_angle(j, 65.0, 40.0)], trail(), &mut bk);
        let mut members = vec![(a, 1), (b, 1), (t, 1)];
        let (m, c) = road_in(&map, Some(side), &[at_angle(j, 250.0, 40.0), j], road(), &mut bk);
        let map = match second {
            // Drawn and gone, the ids are the same.
            None => m.without_object(c).unwrap(),
            Some(shown) => {
                members.push((c, 1));
                if shown { m } else { m.with_visible(LayerTarget::Node(side), false).unwrap() }
            }
        };
        let map = joined(&map, j, &members, &mut bk);
        build(&map, &look(LOOK))
    };
    let gone = lists(None, 50);
    let hidden = lists(Some(false), 50);
    let shown = lists(Some(true), 50);
    assert_eq!(hidden.list.items(), gone.list.items(), "a hidden road at the junction changed what is drawn");
    assert_ne!(shown.list.items(), gone.list.items(), "a shown road at the junction changed nothing");
    // At 0 % the same: the layer at 0 % draws as hidden.
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, low) = places_layer(&map, "Low", 100, &mut bk);
    let (map, side) = places_layer(&map, "Side", 0, &mut bk);
    let (map, high) = places_layer(&map, "High", 50, &mut bk);
    let (map, a) = road_in(&map, Some(low), &[(0.0, 50.0), j, (100.0, 50.0)], road(), &mut bk);
    let (map, b) = road_in(&map, Some(high), &[at_angle(j, 120.0, 40.0), j], road(), &mut bk);
    let (map, t) = road_in(&map, Some(low), &[at_angle(j, 245.0, 40.0), j, at_angle(j, 65.0, 40.0)], trail(), &mut bk);
    let (map, c) = road_in(&map, Some(side), &[at_angle(j, 250.0, 40.0), j], road(), &mut bk);
    let zero = build(&joined(&map, j, &[(a, 1), (b, 1), (t, 1), (c, 1)], &mut bk), &look(LOOK));
    assert_eq!(zero.list.items(), gone.list.items(), "a road at 0 % at the junction changed what is drawn");
}

#[test]
fn partial_opacity_at_a_junction_across_layers_is_reported() {
    let t = |y: f64| vec![(vec![(0.0, y), (50.0, y), (100.0, y)], 1), (vec![(50.0, y + 30.0), (50.0, y)], 1)];
    let faint = |b: &Built| b.notices.iter().filter(|n| matches!(n, Notice::JunctionOpacity { .. })).cloned().collect::<Vec<_>>();
    // An opaque road over one in a layer at 60 % (the patch a block of full fill in the faded
    // road), or both faded: said once, counting the junctions.
    for (lower, upper) in [(Some(60), Some(100)), (Some(60), Some(50))] {
        let mut bk = Bookkeeping::default();
        let (map, _) = junction_map(&t(50.0), lower, upper, true, &mut bk);
        assert_eq!(faint(&build(&map, &look(LOOK))), [Notice::JunctionOpacity { layer: CoreKind::WorldPlaces, count: 1 }], "{lower:?} {upper:?}");
        let mut map = map;
        let named = |name: &str| map.layer(CoreKind::WorldPlaces).unwrap().nodes.iter().find(|n| n.name == name).unwrap().id;
        let (low, high) = (named("Lower"), named("Upper"));
        let mut ids = Vec::new();
        for (k, (steps, _)) in t(10.0).iter().enumerate() {
            let (m, id) = road_in(&map, Some(if k > 0 { high } else { low }), steps, road(), &mut bk);
            map = m;
            ids.push(id);
        }
        let map = joined(&map, (50.0, 10.0), &[(ids[0], 1), (ids[1], 1)], &mut bk);
        assert_eq!(faint(&build(&map, &look(LOOK))), [Notice::JunctionOpacity { layer: CoreKind::WorldPlaces, count: 2 }], "not said once per build");
    }
    // A faded road over an opaque one is drawn clean (note v2.2 §6, #196): nothing to say.
    let mut bk = Bookkeeping::default();
    let (map, _) = junction_map(&t(50.0), None, Some(60), true, &mut bk);
    let built = build(&map, &look(LOOK));
    assert!(faint(&built).is_empty(), "{:?}", built.notices);
    // Opaque layers, or both roads in one faded layer: one composed group, nothing to say.
    for (lower, upper) in [(Some(100), Some(100)), (Some(60), None)] {
        let mut bk = Bookkeeping::default();
        let roads = t(50.0);
        let (map, ids) = if upper.is_none() {
            let (map, _) = island(&mut bk);
            let (map, l) = places_layer(&map, "Faded", 60, &mut bk);
            let (map, a) = road_in(&map, Some(l), &roads[0].0, road(), &mut bk);
            let (map, b) = road_in(&map, Some(l), &roads[1].0, road(), &mut bk);
            (joined(&map, (50.0, 50.0), &[(a, 1), (b, 1)], &mut bk), vec![a, b])
        } else {
            junction_map(&roads, lower, upper, true, &mut bk)
        };
        let built = build(&map, &look(LOOK));
        assert!(faint(&built).is_empty(), "{lower:?} {upper:?}: {:?}", built.notices);
        assert!(!has_patch(&built, &ids), "{lower:?} {upper:?}: a patch in one composed group");
    }
}

#[test]
fn a_faded_road_over_an_opaque_one_shows_no_casing_through_it() {
    // A road through (50, 50) in an opaque layer and one meeting it from a layer at half opacity
    // above, at every angle down to 4° and in HP-06's shapes (note v2.2 §6, #196): the lower
    // casing under the faded road's fill is patched in the lower layer, so the faded road shows
    // none through it, the lower fill shows no upper casing, and nothing is reported.
    let j = (50.0, 50.0);
    let mut cases: Vec<(String, Vec<Road>)> = [90.0, 60.0, 30.0, 15.0, 8.0, 4.0]
        .into_iter()
        .map(|deg: f64| (format!("{deg}°"), vec![(vec![(0.0, 50.0), j, (100.0, 50.0)], 1), (vec![at_angle(j, 180.0 - deg, 60.0), j], 1)]))
        .collect();
    cases.extend(shapes().into_iter().map(|(name, roads)| (name.to_owned(), roads)));
    for (name, roads) in cases {
        let lower = samples_of(&roads[..1], j, 20.0);
        let upper = samples_of(&roads[1..], j, 20.0);
        for below in [None, Some(100)] {
            let mut bk = Bookkeeping::default();
            let (map, _) = junction_map(&roads, below, Some(50), true, &mut bk);
            let built = build(&map, &look(LOOK));
            assert!(seams(&built).is_empty(), "{name}, {below:?}: {:?}", built.notices);
            assert!(!built.notices.iter().any(|n| matches!(n, Notice::JunctionOpacity { .. })), "{name}, {below:?}: {:?}", built.notices);
            let through = most_ink(&built, &upper);
            assert!(through < 1e-9, "{name}, {below:?}: the lower casing shows through the faded road's fill ({through})");
            let worst = most_ink(&built, &lower);
            assert!(worst < 1e-9, "{name}, {below:?}: the upper casing shows through the lower road's fill ({worst})");
            let (apart, _) = junction_map(&roads, below, Some(50), false, &mut bk);
            let unjoined = most_ink(&build(&apart, &look(LOOK)), &upper);
            assert!(unjoined > 0.4, "{name}, {below:?}: unjoined, no lower casing showed through the faded road ({unjoined})");
        }
    }
    // The opaque road's casing drawn below the faded layer and its fill above it (another opaque
    // road drawn first places the opaque casings there): patched too.
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, first) = places_layer(&map, "First", 100, &mut bk);
    let (map, faded) = places_layer(&map, "Faded", 50, &mut bk);
    let (map, last) = places_layer(&map, "Last", 100, &mut bk);
    let (map, _) = road_in(&map, Some(first), &[(0.0, 20.0), (100.0, 20.0)], road(), &mut bk);
    let upper: Road = (vec![(50.0, 80.0), j], 1);
    let (map, b) = road_in(&map, Some(faded), &upper.0, road(), &mut bk);
    let (map, a) = road_in(&map, Some(last), &[(0.0, 50.0), j, (100.0, 50.0)], road(), &mut bk);
    let built = build(&joined(&map, j, &[(a, 1), (b, 1)], &mut bk), &look(LOOK));
    assert!(seams(&built).is_empty(), "{:?}", built.notices);
    let through = most_ink(&built, &samples_of(std::slice::from_ref(&upper), j, 20.0));
    assert!(through < 1e-9, "the opaque casing under the faded layer shows through its road's fill ({through})");
}

/// The dash polygons of route `id`: its paths in the places ink, but its casing's (the first of
/// its two groups, when it has one).
fn dash_polygons(built: &Built, id: ObjectId) -> Vec<Polygon> {
    let mut groups = Vec::new();
    let mut stack: Vec<&Item> = built.list.items().iter().rev().collect();
    while let Some(item) = stack.pop() {
        if let Item::Group { object, items, .. } = item {
            if *object == Some(id) {
                groups.push(item);
            } else {
                stack.extend(items.iter().rev());
            }
        }
    }
    let skip = usize::from(groups.len() == 2);
    groups
        .into_iter()
        .skip(skip)
        .flat_map(paths)
        .filter(|(_, _, paint)| *paint == Paint::Solid(fantasymapcraft_derive::pack::Colour(PLACES_INK)))
        .flat_map(|(geom, _, _)| geom.polygons().to_vec())
        .collect()
}

/// The fill of route `id` (its path in the places fill).
fn fill_of(built: &Built, id: ObjectId) -> Arc<MultiPolygon> {
    groups_of(built, id)
        .into_iter()
        .flat_map(|(g, _)| paths(g))
        .find(|(_, _, paint)| *paint == Paint::Solid(fantasymapcraft_derive::pack::Colour(PLACES_FILL)))
        .map(|(geom, _, _)| Arc::clone(geom))
        .expect("no fill")
}

/// How many deep points of `dashes` (a twentieth of a map unit apart, more than 4 quanta from the
/// edges of the dashes and of `fill`) lie inside `fill`.
fn dash_points_in(dashes: &[Polygon], fill: &MultiPolygon) -> usize {
    dash_points_where(dashes, fill, |_, _| true)
}

/// As [`dash_points_in`], counting only the points (quanta) `keep` takes.
fn dash_points_where(dashes: &[Polygon], fill: &MultiPolygon, keep: impl Fn(f64, f64) -> bool) -> usize {
    let edges: Vec<(GridPoint, GridPoint)> = fill.rings().chain(dashes.iter().flat_map(|d| d.rings())).flat_map(|r| r.edges().collect::<Vec<_>>()).collect();
    let mut n = 0;
    for d in dashes {
        let one = MultiPolygon::new([d.clone()]);
        let b = d.outer().bounds();
        let step = MU as f64 / 20.0;
        let mut x = b.min().x as f64 + step / 2.0;
        while x < b.max().x as f64 {
            let mut y = b.min().y as f64 + step / 2.0;
            while y < b.max().y as f64 {
                if inside(&one, x, y) && inside(fill, x, y) && !near_edge(&edges, x, y, 4.0) && keep(x, y) {
                    n += 1;
                }
                y += step;
            }
            x += step;
        }
    }
    n
}

#[test]
fn dashes_stay_off_the_other_roads_at_a_junction() {
    // A trail ending at a wide road, one crossing it, one merging at 20°, and a highway's centre
    // dashes at a T with it: in one layer, and with the dashed road in a layer at half opacity.
    // (A step falls in a gap, so a trail meets a narrow road's fill without crossing it.)
    let j = (50.0, 50.0);
    let highway = RouteStyle { casing_mu: 2.2, fill_mu: 1.5, dash: Some(DashPattern { width_mu: 0.25, on_mu: 1.2, off_mu: 0.9 }) };
    let cases: [(&str, RouteStyle, Vec<Pt>); 4] = [
        ("a trail ending", trail(), vec![(50.0, 90.0), j]),
        ("a trail crossing", trail(), vec![(30.0, 90.0), j, (70.0, 10.0)]),
        ("a trail merging", trail(), vec![at_angle(j, 160.0, 40.0), j]),
        ("a highway ending", highway, vec![(50.0, 10.0), j]),
    ];
    for (name, style, steps) in cases {
        for faded in [None, Some(50)] {
            let make = |join: bool| {
                let mut bk = Bookkeeping::default();
                let (map, _) = island(&mut bk);
                let (map, layer) = match faded {
                    Some(o) => {
                        let (m, l) = places_layer(&map, "Paths", o, &mut bk);
                        (m, Some(l))
                    }
                    None => (map, None),
                };
                let wide = RouteStyle { casing_mu: 3.2, fill_mu: 2.4, dash: None };
                let (map, a) = road_in(&map, None, &[(0.0, 50.0), j, (100.0, 50.0)], wide, &mut bk);
                let (map, t) = road_in(&map, layer, &steps, style, &mut bk);
                let at = steps.iter().position(|&s| s == j).unwrap() as u32;
                let map = if join { joined(&map, j, &[(a, 1), (t, at)], &mut bk) } else { map };
                (build(&map, &look(LOOK)), a, t)
            };
            let (built, a, t) = make(true);
            let (apart, ..) = make(false);
            let fill = fill_of(&built, a);
            assert!(dash_points_in(&dash_polygons(&apart, t), &fill) > 0, "{name}, {faded:?}: unjoined, no dash crossed the road");
            assert_eq!(dash_points_in(&dash_polygons(&built, t), &fill), 0, "{name}, {faded:?}: a dash runs across the road");
            assert!(seams(&built).is_empty(), "{name}, {faded:?}: {:?}", built.notices);
            // Dashes beyond the road's reach are as they were.
            let far = |d: &&Polygon| {
                let b = d.outer().bounds();
                let (cx, cy) = ((b.min().x + b.max().x) as f64 / 2.0 / MU as f64, (b.min().y + b.max().y) as f64 / 2.0 / MU as f64);
                (cx - 50.0).abs().max((cy - 50.0).abs()) > 8.0
            };
            let (before, after) = (dash_polygons(&apart, t), dash_polygons(&built, t));
            let (before, after): (Vec<&Polygon>, Vec<&Polygon>) = (before.iter().filter(far).collect(), after.iter().filter(far).collect());
            assert!(!before.is_empty());
            assert_eq!(before, after, "{name}, {faded:?}: dashes away from the junction changed");
        }
    }
}

#[test]
fn a_join_past_its_reach_or_budget_is_drawn_unjoined_and_reported() {
    let j = (50.0, 50.0);
    // A merge at 1° across layers: the overlap runs past the reach (32 casings, 51.2 map units).
    // It is joined as far as the reach, the rest is a seam, and it says so.
    let roads = vec![(vec![(-50.0, 50.0), j, (150.0, 50.0)], 1), (vec![at_angle(j, 179.0, 120.0), j], 1)];
    let mut bk = Bookkeeping::default();
    let (map, _) = junction_map(&roads, None, Some(50), true, &mut bk);
    let built = build(&map, &look(LOOK));
    assert!(matches!(seams(&built)[..], [Notice::JunctionSeam { count: 1, .. }]), "{:?}", built.notices);
    let near = samples_of(&roads[..1], j, 45.0).into_iter().filter(|s| s.0 < 50.0).collect::<Vec<_>>();
    let past: Vec<(f64, f64)> = fill_samples(j, (-50.0, 50.0), 1.0, 80.0).into_iter().filter(|s| s.0 < -5.0).collect();
    assert!(most_ink(&built, &near) < 1e-9, "not joined within the reach");
    assert!(most_ink(&built, &past) > 0.4, "joined past the reach");
    // A dashed trail merging into a road at half a degree, in one layer: its dashes are cut as far
    // as the reach, and those still over the road past it are a seam, reported.
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, a) = road_in(&map, None, &[(-50.0, 50.0), j, (150.0, 50.0)], road(), &mut bk);
    let (map, t) = road_in(&map, None, &[at_angle(j, 179.5, 120.0), j], trail(), &mut bk);
    let merge = build(&joined(&map, j, &[(a, 1), (t, 1)], &mut bk), &look(LOOK));
    assert!(matches!(seams(&merge)[..], [Notice::JunctionSeam { count: 1, .. }]), "{:?}", merge.notices);

    // Unjoined: more arms than a junction may have (a map mid-edit), or arms past the vertex
    // budget. Each is drawn as its roads were unjoined, and reported.
    let crowded = |trails: usize, ends: usize| {
        let mut bk = Bookkeeping::default();
        let (map, _) = island(&mut bk);
        let (mut map, a) = road_in(&map, None, &[(0.0, 50.0), j, (100.0, 50.0)], road(), &mut bk);
        let mut members = vec![(a, 1)];
        for k in 0..trails {
            let deg = 10.0 + 170.0 * k as f64 / trails as f64;
            let (m, t) = road_in(&map, None, &[at_angle(j, deg, 30.0), j, at_angle(j, deg + 180.0, 30.0)], trail(), &mut bk);
            map = m;
            members.push((t, 1));
        }
        // Roads a kilometre wide ending at the junction, a trail crossing them.
        for k in 0..ends {
            let wide = RouteStyle { casing_mu: 1000.0, fill_mu: 600.0, dash: None };
            let (m, w) = road_in(&map, None, &[at_angle(j, 5.0 + 360.0 * k as f64 / ends as f64, 30.0), j], wide, &mut bk);
            map = m;
            members.push((w, 1));
        }
        let apart = build(&map, &look(LOOK));
        (build(&joined(&map, j, &members, &mut bk), &look(LOOK)), apart)
    };
    // Seven crossing trails and the road: sixteen arms, joined; eight: eighteen, not.
    let (within, apart) = crowded(7, 0);
    assert!(seams(&within).is_empty() && within.list.items() != apart.list.items(), "sixteen arms are not joined: {:?}", within.notices);
    let (over, apart) = crowded(8, 0);
    assert_eq!(over.list.items(), apart.list.items(), "eighteen arms are joined");
    assert!(matches!(seams(&over)[..], [Notice::JunctionSeam { count: 1, .. }]), "{:?}", over.notices);
    // A crossing trail and roads a kilometre wide: two of them joined, twelve (sixteen arms) past the budget.
    let (few, apart) = crowded(1, 2);
    assert!(seams(&few).is_empty() && few.list.items() != apart.list.items(), "two wide roads are not joined: {:?}", few.notices);
    let (wide, apart) = crowded(1, 12);
    assert_eq!(wide.list.items(), apart.list.items(), "arms past the budget are joined");
    let reason = seams(&wide).first().map(|n| n.message().english()).unwrap_or_default();
    assert!(reason.contains(&fantasymapcraft_derive::build::MAX_JOIN_VERTICES.to_string()), "{:?}", wide.notices);
}

#[test]
fn roads_in_three_or_more_faded_groups_join_clean() {
    // A road through (50, 50) in a layer at half opacity, and roads meeting it from layers above,
    // each faded separately or opaque (note v2.2 §6, #195): every casing that crosses a lower
    // road's fill is joined, not only the topmost's. No casing shows through any road's fill, and
    // nothing is reported.
    let j = (50.0, 50.0);
    let lowest: Road = (vec![(0.0, 50.0), j, (100.0, 50.0)], 1);
    let through = |deg: f64| -> Road { (vec![at_angle(j, deg + 180.0, 30.0), j, at_angle(j, deg, 30.0)], 1) };
    let end = |deg: f64| -> Road { (vec![at_angle(j, deg, 30.0), j], 1) };
    // Each case: the layers above the lowest, bottom up (opacity), and their roads.
    let cases: [(&str, Vec<(u8, Road)>); 4] = [
        ("a T, an opaque road on top", vec![(70, end(90.0)), (100, end(225.0))]),
        ("a road through at 30° between", vec![(70, through(30.0)), (100, end(120.0))]),
        ("three faded groups", vec![(70, through(30.0)), (80, end(150.0))]),
        ("four groups", vec![(70, through(30.0)), (80, through(150.0)), (100, end(100.0))]),
    ];
    for (name, above) in cases {
        let mut bk = Bookkeeping::default();
        let (map, _) = island(&mut bk);
        let (mut map, low) = places_layer(&map, "Low", 50, &mut bk);
        let (m, a) = road_in(&map, Some(low), &lowest.0, road(), &mut bk);
        map = m;
        let mut members = vec![(a, 1)];
        for (k, (opacity, (steps, at))) in above.iter().enumerate() {
            let (m, layer) = places_layer(&map, &format!("Layer {k}"), *opacity, &mut bk);
            let (m, id) = road_in(&m, Some(layer), steps, road(), &mut bk);
            map = m;
            members.push((id, *at));
        }
        let built = build(&joined(&map, j, &members, &mut bk), &look(LOOK));
        assert!(seams(&built).is_empty(), "{name}: {:?}", built.notices);
        let worst = most_ink(&built, &samples_of(std::slice::from_ref(&lowest), j, 20.0));
        assert!(worst < 1e-9, "{name}: a casing shows through the lowest road's fill ({worst})");
        // A faded road's fill shows no casing under it either: each lower group's casing under it
        // has its reverse patch (#196), faded groups' included.
        for (opacity, road) in &above {
            let shown = most_ink(&built, &samples_of(std::slice::from_ref(road), j, 20.0));
            assert!(shown < 1e-9, "{name}: a casing shows through the fill of the road at {opacity}, no reverse patch under it ({shown})");
        }
    }
    // With no casing in the middle layer (a road drawn as its fill alone), under an opaque top
    // layer: clean, and not reported.
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, low) = places_layer(&map, "Low", 50, &mut bk);
    let (map, mid) = places_layer(&map, "Middle", 70, &mut bk);
    let (map, top) = places_layer(&map, "Top", 100, &mut bk);
    let (map, a) = road_in(&map, Some(low), &lowest.0, road(), &mut bk);
    let (map, b) = road_in(&map, Some(mid), &[(50.0, 90.0), j], RouteStyle { casing_mu: 0.0, fill_mu: 1.0, dash: None }, &mut bk);
    let (map, c) = road_in(&map, Some(top), &[at_angle(j, 225.0, 40.0), j], road(), &mut bk);
    let three = build(&joined(&map, j, &[(a, 1), (b, 1), (c, 1)], &mut bk), &look(LOOK));
    assert!(seams(&three).is_empty(), "{:?}", three.notices);
    assert!(most_ink(&three, &samples_of(std::slice::from_ref(&lowest), j, 20.0)) < 1e-9, "a casing shows through the lowest road's fill");
}

/// A town's symbol at `at` (a placeholder: the list's packs are none).
fn town(at: (f64, f64)) -> ObjectContent {
    let choice = fantasymapcraft_doc::SymbolChoice::Slot { slot: fantasymapcraft_doc::RefId::new("settlement.town").unwrap(), variant_seed: Seed(1) };
    ObjectContent::new(
        "Town",
        Payload::Instance {
            choice,
            xform: fantasymapcraft_doc::Xform::at(p(at.0, at.1)),
            area: None,
            placement: fantasymapcraft_doc::PlacementOverrides::default(),
        },
    )
}

#[test]
fn a_patch_never_paints_over_what_is_drawn_between_the_layers() {
    // A town on a crossroads (note v2.1 §6): a road through (50, 50) in a layer at half opacity, a
    // town's symbol, and a road ending there in an opaque layer on top. Where the town is drawn
    // after the lower road (in a layer of its own between, or in the lower layer after the road)
    // and over the join, no road fill is painted over it: the roads are drawn as unjoined. That is
    // reported only where the upper casing then crosses the lower fill beside the town (#197's
    // round): not for a town covering the whole join, but for one covering a part of it. Under
    // both roads, or away from the join, the town does not stop the patch.
    let j = (50.0, 50.0);
    #[derive(Clone, Copy, Debug)]
    enum Town {
        Between,
        InLower,
        Partly,
        River,
        Below,
        Away,
    }
    let make = |town_at: Option<Town>, join: bool| {
        let mut bk = Bookkeeping::default();
        let (map, _) = island(&mut bk);
        let (map, under) = places_layer(&map, "Under", 100, &mut bk);
        let (map, low) = places_layer(&map, "Low", 50, &mut bk);
        let (map, between) = places_layer(&map, "Town", 100, &mut bk);
        let (map, high) = places_layer(&map, "High", 100, &mut bk);
        let (map, a) = road_in(&map, Some(low), &[(0.0, 50.0), j, (100.0, 50.0)], road(), &mut bk);
        let at = match town_at {
            Some(Town::Between) => Some((between, j)),
            Some(Town::InLower) => Some((low, j)),
            Some(Town::Partly) => Some((between, (51.2, 50.0))),
            Some(Town::River) => None,
            Some(Town::Below) => Some((under, j)),
            Some(Town::Away) => Some((between, (20.0, 20.0))),
            None => None,
        };
        let map = match town_at {
            Some(Town::River) => {
                map.with_new_object(
                    CoreKind::WorldPlaces,
                    Some(between),
                    river(vec![p(20.0, 20.0), p(80.0, 80.0)], preset(0.0, 0.3), 1, LineSide::Last, [LineEnd::Free, LineEnd::Free]),
                    &mut bk,
                )
                .unwrap()
                .0
            }
            _ => map,
        };
        let map = match at {
            Some((layer, at)) => map.with_new_object(CoreKind::WorldPlaces, Some(layer), town(at), &mut bk).unwrap().0,
            None => map,
        };
        let (map, b) = road_in(&map, Some(high), &[(50.0, 90.0), j], road(), &mut bk);
        let map = if join { joined(&map, j, &[(a, 1), (b, 1)], &mut bk) } else { map };
        (build(&map, &look(LOOK)), vec![a, b])
    };
    for covered in [Town::Between, Town::InLower, Town::Partly] {
        let (built, _) = make(Some(covered), true);
        let (apart, _) = make(Some(covered), false);
        assert_eq!(built.list.items(), apart.list.items(), "{covered:?}: road fill was painted over the town");
        if matches!(covered, Town::Partly) {
            assert!(matches!(seams(&built)[..], [Notice::JunctionSeam { count: 1, .. }]), "{covered:?}: {:?}", built.notices);
        } else {
            assert!(seams(&built).is_empty(), "{covered:?}: the town covers the whole join, yet {:?}", built.notices);
        }
        // No patch is drawn, so no faint seam of one is said either (#196).
        assert!(!built.notices.iter().any(|n| matches!(n, Notice::JunctionOpacity { .. })), "{covered:?}: {:?}", built.notices);
    }
    // A river drawn between across the join: a stroke (its bank) is known only by its bounds, so
    // nothing is taken as covered: the patch is left out and that is reported.
    let (built, _) = make(Some(Town::River), true);
    let (apart, _) = make(Some(Town::River), false);
    assert_eq!(built.list.items(), apart.list.items(), "road fill was painted over the river");
    assert!(matches!(seams(&built)[..], [Notice::JunctionSeam { count: 1, .. }]), "a river between: {:?}", built.notices);
    for clear in [None, Some(Town::Below), Some(Town::Away)] {
        let (built, ids) = make(clear, true);
        assert!(has_patch(&built, &ids), "{clear:?}: the town stopped the patch");
        assert!(seams(&built).is_empty(), "{clear:?}: {:?}", built.notices);
    }
    // A town beside a shallow merge, clear of both roads but inside the patch's bounding box (the
    // lower road on a diagonal): it is tested against the patch itself, so the join stays.
    for (degrees, along) in [(10.0, 2.0), (10.0, 3.0), (20.0, 2.0)] {
        let mut bk = Bookkeeping::default();
        let (map, _) = island(&mut bk);
        let (map, low) = places_layer(&map, "Low", 50, &mut bk);
        let (map, between) = places_layer(&map, "Town", 100, &mut bk);
        let (map, high) = places_layer(&map, "High", 100, &mut bk);
        let (map, a) = road_in(&map, Some(low), &[at_angle(j, 225.0, 40.0), j, at_angle(j, 45.0, 40.0)], road(), &mut bk);
        let (map, _) = map.with_new_object(CoreKind::WorldPlaces, Some(between), town(at_angle(at_angle(j, 45.0, along), -45.0, 2.5)), &mut bk).unwrap();
        let (map, b) = road_in(&map, Some(high), &[at_angle(j, 45.0 + degrees, 40.0), j], road(), &mut bk);
        let built = build(&joined(&map, j, &[(a, 1), (b, 1)], &mut bk), &look(LOOK));
        assert!(has_patch(&built, &[a, b]), "{degrees}°, {along} along: a town clear of the join stopped the patch");
        assert!(seams(&built).is_empty(), "{degrees}°, {along} along: {:?}", built.notices);
    }
    // In the lower layer: a town on the crossroads drawn after the lower road's casing but under its
    // fill, and a road whose fill is drawn after the lower road's and whose bounds meet the patch's,
    // but not the patch. Neither lies between the lower fill and the host's casing over the join.
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, low) = places_layer(&map, "Low", 50, &mut bk);
    let (map, high) = places_layer(&map, "High", 100, &mut bk);
    let (map, _) = road_in(&map, Some(low), &[(0.0, 20.0), (100.0, 20.0)], road(), &mut bk);
    let (map, _) = map.with_new_object(CoreKind::WorldPlaces, Some(low), town(j), &mut bk).unwrap();
    let (map, a) = road_in(&map, Some(low), &[(0.0, 50.0), j, (100.0, 50.0)], road(), &mut bk);
    let (map, _) = road_in(&map, Some(low), &[(53.0, 40.0), (40.0, 53.0)], road(), &mut bk);
    let (map, b) = road_in(&map, Some(high), &[(50.0, 90.0), j], road(), &mut bk);
    let built = build(&joined(&map, j, &[(a, 1), (b, 1)], &mut bk), &look(LOOK));
    assert!(has_patch(&built, &[a, b]), "something under the lower fill, or beside the join, stopped the patch");
    assert!(seams(&built).is_empty(), "{:?}", built.notices);
}

/// Whether `(x, y)` (quanta) lies inside (`true`) or outside (`false`) the placeholder box of a
/// town at `at` (map units), at least a tenth of a map unit clear of its edge.
fn in_town(at: (f64, f64), x: f64, y: f64, inside: bool) -> bool {
    let half = PLACEHOLDER_SIDE as f64 / 2.0 + if inside { -0.1 } else { 0.1 } * MU as f64;
    let within = (x - at.0 * MU as f64).abs() < half && (y - at.1 * MU as f64).abs() < half;
    within == inside
}

#[test]
fn a_dash_cut_never_opens_a_gap_over_what_is_drawn_between() {
    // A road through (50, 50), a town's symbol, and a trail crossing the road there, joined (note
    // v2.2 §6, #197). Where the town is drawn after the road's fill and before the trail's dashes
    // (in a layer of its own between, or in the road's layer after it), its box is taken out of
    // what the road cuts: the trail's dashes run on over the town, and stay off the road where it
    // shows. Covering the whole crossing or a part of it, nothing visible is wrong, so nothing is
    // reported. Under the road (also drawn after the road's casing, under its fill), on top of the
    // trail, or on the road away from the crossing, the town does not change the cut. The same
    // with the trail in a faded layer.
    let j = (50.0, 50.0);
    #[derive(Clone, Copy, Debug)]
    enum Town {
        Between,
        InLower,
        Partly,
        River,
        Below,
        UnderFill,
        Above,
        Along,
    }
    for faded in [100, 50] {
        let make = |town_at: Option<Town>, join: bool| {
            let mut bk = Bookkeeping::default();
            let (map, _) = island(&mut bk);
            let (map, under) = places_layer(&map, "Under", 100, &mut bk);
            let (map, low) = places_layer(&map, "Low", 100, &mut bk);
            let (map, between) = places_layer(&map, "Town", 100, &mut bk);
            let (map, high) = places_layer(&map, "Paths", faded, &mut bk);
            let (map, over) = places_layer(&map, "Over", 100, &mut bk);
            // A road far off first, so the low layer's casings are placed there, below the town.
            let (map, _) = road_in(&map, Some(low), &[(0.0, 20.0), (100.0, 20.0)], road(), &mut bk);
            let at = match town_at {
                Some(Town::Between) => Some((between, j)),
                Some(Town::InLower) => Some((low, j)),
                Some(Town::Partly) => Some((between, (50.0, 50.9))),
                Some(Town::Below) => Some((under, j)),
                Some(Town::Above) => Some((over, j)),
                Some(Town::Along) => Some((between, (60.0, 50.0))),
                Some(Town::UnderFill | Town::River) | None => None,
            };
            let map = match town_at {
                // After the low layer's casings, before the crossing road's fill.
                Some(Town::UnderFill) => map.with_new_object(CoreKind::WorldPlaces, Some(low), town(j), &mut bk).unwrap().0,
                _ => map,
            };
            let (map, a) = road_in(&map, Some(low), &[(0.0, 50.0), j, (100.0, 50.0)], road(), &mut bk);
            let map = match at {
                Some((layer, at)) => map.with_new_object(CoreKind::WorldPlaces, Some(layer), town(at), &mut bk).unwrap().0,
                None => map,
            };
            let map = match town_at {
                Some(Town::River) => {
                    map.with_new_object(
                        CoreKind::WorldPlaces,
                        Some(between),
                        river(vec![p(20.0, 20.0), p(80.0, 80.0)], preset(0.0, 0.3), 1, LineSide::Last, [LineEnd::Free, LineEnd::Free]),
                        &mut bk,
                    )
                    .unwrap()
                    .0
                }
                _ => map,
            };
            let (map, t) = road_in(&map, Some(high), &[(40.0, 80.0), j, (60.0, 20.0)], trail(), &mut bk);
            let map = if join { joined(&map, j, &[(a, 1), (t, 1)], &mut bk) } else { map };
            (build(&map, &look(LOOK)), a, t)
        };
        for (covered, at) in [(Town::Between, j), (Town::InLower, j), (Town::Partly, (50.0, 50.9))] {
            let (built, a, t) = make(Some(covered), true);
            let (apart, ..) = make(Some(covered), false);
            let fill = fill_of(&built, a);
            let (over_town, over_road) = (|x: f64, y: f64| in_town(at, x, y, true), |x: f64, y: f64| in_town(at, x, y, false));
            let case = format!("{faded} %, {covered:?}");
            // Unjoined, the trail's dashes cross the road over the town (and, partly, beside it).
            assert!(dash_points_where(&dash_polygons(&apart, t), &fill, over_town) > 0, "{case}: unjoined, no dash over the town");
            let beside = dash_points_where(&dash_polygons(&apart, t), &fill, over_road);
            assert_eq!(beside > 0, matches!(covered, Town::Partly), "{case}: the town does not cover what it should ({beside})");
            // Joined: no gap over the town, no dash across the road where it shows, nothing said.
            assert_eq!(
                dash_points_where(&dash_polygons(&built, t), &fill, over_town),
                dash_points_where(&dash_polygons(&apart, t), &fill, over_town),
                "{case}: the trail's dashes are cut over the town"
            );
            assert_eq!(dash_points_where(&dash_polygons(&built, t), &fill, over_road), 0, "{case}: a dash runs across the road beside the town");
            assert!(seams(&built).is_empty(), "{case}: {:?}", built.notices);
        }
        // A river drawn between across the crossing: its bank is a stroke, known only by its
        // bounds, so the road's fill is left out of the cut, and that is reported.
        let (built, ..) = make(Some(Town::River), true);
        assert!(matches!(seams(&built)[..], [Notice::JunctionSeam { count: 1, .. }]), "{faded} %, a river between: {:?}", built.notices);
        for clear in [None, Some(Town::Below), Some(Town::UnderFill), Some(Town::Above), Some(Town::Along)] {
            let (built, a, t) = make(clear, true);
            let (apart, ..) = make(clear, false);
            let fill = fill_of(&built, a);
            assert!(dash_points_in(&dash_polygons(&apart, t), &fill) > 0, "{faded} %, {clear:?}: unjoined, no dash crossed the road");
            assert_eq!(dash_points_in(&dash_polygons(&built, t), &fill), 0, "{faded} %, {clear:?}: a dash runs across the road");
            assert!(seams(&built).is_empty(), "{faded} %, {clear:?}: {:?}", built.notices);
        }
    }
    // A trail running inside a wide road's fill, cut away whole: it draws no group at all, as a
    // trail with no dash draws none.
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let wide = RouteStyle { casing_mu: 3.2, fill_mu: 2.4, dash: None };
    let (map, a) = road_in(&map, None, &[(0.0, 50.0), j, (100.0, 50.0)], wide, &mut bk);
    let (map, t) = road_in(&map, None, &[(46.0, 50.0), j, (54.0, 50.0)], trail(), &mut bk);
    assert!(!groups_of(&build(&map, &look(LOOK)), t).is_empty(), "unjoined, the trail draws nothing");
    let built = build(&joined(&map, j, &[(a, 1), (t, 1)], &mut bk), &look(LOOK));
    assert!(groups_of(&built, t).is_empty(), "a trail cut away whole leaves a group");
}

#[test]
fn arms_follow_a_roads_steps_to_the_reach() {
    // A road through (50, 50) in an opaque layer, and one ending there from a layer at half
    // opacity with a step near the junction (note v2.1 §6): the arm goes on past that step to the
    // reach, so the join is as clean as without it, and nothing is reported.
    let j = (50.0, 50.0);
    let through = (vec![(0.0, 50.0), j, (100.0, 50.0)], 1);
    // (angle, the near step's distance, how far the road turns there: away from the through road,
    // or back across it)
    for (degrees, near, turn) in [(15.0, 3.0, 0.0), (30.0, 1.0, 0.0), (90.0, 0.3, 0.0), (15.0, 2.0, 40.0), (30.0, 1.0, 60.0), (15.0, 2.0, -40.0)] {
        let step = at_angle(j, 180.0 - degrees, near);
        let roads = vec![through.clone(), (vec![at_angle(step, 180.0 - degrees - turn, 60.0), step, j], 2)];
        let lower = samples_of(&roads[..1], j, 40.0);
        let mut bk = Bookkeeping::default();
        let (map, _) = junction_map(&roads, None, Some(50), true, &mut bk);
        let built = build(&map, &look(LOOK));
        let case = format!("{degrees}°, a step {near} away, turning {turn}°");
        assert!(seams(&built).is_empty(), "{case}: {:?}", built.notices);
        let worst = most_ink(&built, &lower);
        assert!(worst < 1e-9, "{case}: the upper casing shows through the lower road's fill ({worst})");
        let (apart, _) = junction_map(&roads, None, Some(50), false, &mut bk);
        assert!(most_ink(&build(&apart, &look(LOOK)), &lower) > 0.4, "{case}: unjoined, the upper casing did not cross the lower fill");
    }
    // A road from a layer at half opacity that ends at the junction and, 35 map units back along
    // its steps, crosses the through road again with no junction there: that crossing is drawn as
    // unjoined as the same crossing past the reach (at x = 95), its casing over the lower fill.
    let crossing = |x: f64| {
        let roads = vec![through.clone(), (vec![(x, 30.0), (x, 60.0), (50.0, 60.0), j], 3)];
        let (map, ids) = junction_map(&roads, None, Some(50), true, &mut Bookkeeping::default());
        let built = build(&map, &look(LOOK));
        assert!(has_patch(&built, &ids) && seams(&built).is_empty(), "x = {x}: {:?}", built.notices);
        let samples: Vec<Pt> = [-0.65, 0.65].into_iter().flat_map(|dx| [-0.3, -0.15, 0.0, 0.15, 0.3].map(|dy| (x + dx, 50.0 + dy))).collect();
        most_ink(&built, &samples)
    };
    let (within, past) = (crossing(65.0), crossing(95.0));
    assert!(past > 0.4, "past the reach, the crossing shows no casing over the lower fill ({past})");
    assert!((within - past).abs() < 1e-9, "a crossing within the reach with no junction is drawn joined ({within} against {past})");
    // A road drawn with a step every tenth of a map unit, wavering, through the junction: its arms,
    // to the reach, pass the vertex budget, so it is drawn unjoined and reported for it.
    let wavering: Vec<Pt> = (0..=900)
        .map(|k| {
            let x = 5.0 + f64::from(k) * 0.1;
            (x, 50.0 + 0.3 * canon_sin_cos(x / 2.0).0)
        })
        .collect();
    let roads = vec![(wavering, 450), (vec![(50.0, 90.0), j], 1)];
    let (map, _) = junction_map(&roads, None, Some(50), true, &mut Bookkeeping::default());
    let (apart, _) = junction_map(&roads, None, Some(50), false, &mut Bookkeeping::default());
    let (built, apart) = (build(&map, &look(LOOK)), build(&apart, &look(LOOK)));
    assert_eq!(built.list.items(), apart.list.items(), "arms past the budget are joined");
    let reason = seams(&built).first().map(|n| n.message().english()).unwrap_or_default();
    assert!(reason.contains(&fantasymapcraft_derive::build::MAX_JOIN_VERTICES.to_string()), "{:?}", built.notices);
}

#[test]
fn a_list_without_junctions_is_the_same_as_before() {
    // Roads, trails and a highway meeting and crossing across layers, one faded, joined by none:
    // each drawn as `lines` lays it out, nothing else in the places layer, nothing reported.
    let mut bk = Bookkeeping::default();
    let (map, _) = island(&mut bk);
    let (map, faded) = places_layer(&map, "Faded", 40, &mut bk);
    let highway = RouteStyle { casing_mu: 2.2, fill_mu: 1.5, dash: Some(DashPattern { width_mu: 0.25, on_mu: 1.2, off_mu: 0.9 }) };
    let lines: [(Option<LayerId>, Vec<Pt>, RouteStyle); 4] = [
        (None, vec![(0.0, 50.0), (50.0, 50.0), (100.0, 50.0)], road()),
        (Some(faded), vec![(50.0, 90.0), (50.0, 50.0)], road()),
        (Some(faded), vec![(30.0, 90.0), (50.0, 50.0), (70.0, 10.0)], trail()),
        (None, vec![(10.0, 10.0), (50.0, 50.0)], highway),
    ];
    let mut map = map;
    let mut ids = Vec::new();
    for (layer, steps, style) in &lines {
        let (m, id) = road_in(&map, *layer, steps, *style, &mut bk);
        map = m;
        ids.push(id);
    }
    let built = build(&map, &look(LOOK));
    assert!(!has_patch(&built, &ids), "something but the roads is drawn in the places layer");
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::JunctionSeam { .. } | Notice::JunctionOpacity { .. })), "{:?}", built.notices);
    for ((_, steps, style), id) in lines.iter().zip(&ids) {
        let steps: Vec<GridPoint> = steps.iter().map(|&(x, y)| p(x, y)).collect();
        let made = fantasymapcraft_lines::route(&steps, &fantasymapcraft_derive::build::route_style(style), &Limits::default(), &lines_budget()).unwrap();
        let laid: Vec<Polygon> = made.dashes.iter().flat_map(|d| d.region.polygons().to_vec()).collect();
        assert_eq!(dash_polygons(&built, *id).len(), laid.len(), "dashes are not as lines lays them out");
        if !laid.is_empty() {
            assert_eq!(dash_polygons(&built, *id), laid, "dashes are not as lines lays them out");
        }
    }
}

/// D179: a junction with an arm on a smooth route joins clean across groups: the arm follows
/// the flattened spans of the curve, so its patch covers the curved casing where it crosses
/// the lower road's fill (unjoined, that casing shows through the fill).
#[test]
fn a_junction_arm_on_a_smooth_route_joins_clean_across_layers() {
    // A shallow V at the junction: the curve leaves it along the horizontal bisector, over the
    // through road's fill, where either chord arm has already left that fill.
    let smooth: Vec<Pt> = vec![(10.0, 20.0), (50.0, 50.0), (90.0, 20.0)];
    let make = |join: bool, bk: &mut Bookkeeping| -> (Map, Vec<ObjectId>) {
        let (map, _) = island(bk);
        let (map, upper) = places_layer(&map, "Upper", 50, bk);
        let (map, lower) = road_in(&map, None, &[(5.0, 50.0), (50.0, 50.0), (95.0, 50.0)], road(), bk);
        let steps: Vec<GridPoint> = smooth.iter().map(|&(x, y)| p(x, y)).collect();
        let content = smooth_route(steps, RouteClass::Road, road());
        let (map, up) = map.with_new_object(CoreKind::WorldPlaces, Some(upper), content, bk).unwrap();
        let map = if join { joined(&map, (50.0, 50.0), &[(lower, 1), (up, 1)], bk) } else { map };
        (map, vec![lower, up])
    };
    let mut bk = Bookkeeping::default();
    let (joined_map, ids) = make(true, &mut bk);
    assert!(joined_map.check_network().is_ok());
    let built = build(&joined_map, &look(LOOK));
    assert!(has_patch(&built, &ids), "no patch at a junction with a smooth arm: {:?}", built.notices);
    assert!(seams(&built).is_empty(), "a junction with a smooth arm is reported: {:?}", built.notices);
    let mut samples = fill_samples((50.0, 50.0), (5.0, 50.0), road().fill_mu, 15.0);
    samples.extend(fill_samples((50.0, 50.0), (95.0, 50.0), road().fill_mu, 15.0));
    let worst = most_ink(&built, &samples);
    assert!(worst < 1e-9, "the smooth road's casing shows through the lower fill ({worst})");
    let (apart_map, _) = make(false, &mut bk);
    let unjoined = most_ink(&build(&apart_map, &look(LOOK)), &samples);
    assert!(unjoined > 0.4, "unjoined, the smooth casing already shows nothing ({unjoined})");
}

/// #337: builds given one `Sheets` lay a road, a river and a water line out once, a tile
/// as the whole page, and draw what builds that make their own draw. Whatever a line is made from
/// changed, it is made anew.
#[test]
fn builds_given_sheets_make_lines_once_and_draw_the_same_list() {
    use fantasymapcraft_derive::{
        Budget, CancelToken, Fonts, GivenCoasts, InOrder, Lod, NoProgress, Partition, Sheets, View, ViewId, Work, build_display_list_given,
    };
    use fantasymapcraft_geom::GridRect;
    let mut bk = Bookkeeping::default();
    let roads: Vec<Road> = vec![(vec![(20.0, 50.0), (50.0, 50.0), (80.0, 55.0)], 1), (vec![(50.0, 20.0), (50.0, 50.0)], 1)];
    let (map, ids) = junction_map(&roads, Some(100), Some(60), true, &mut bk);
    let (map, alone) = road_in(&map, None, &[(20.0, 30.0), (30.0, 38.0), (40.0, 35.0)], road(), &mut bk);
    let (map, stream) =
        add(&map, CoreKind::WorldWater, river(vec![p(20.0, 22.0), p(42.0, 25.0)], preset(1.0, 1.5), 2, LineSide::First, [LineEnd::Free; 2]), &mut bk);
    let given = GivenCoasts::new().with_sheets(Arc::new(Sheets::default()));
    let look = look(LOOK);
    let over_as = |look: &fantasymapcraft_pack::Look, map: &Map, region: GridRect, given: &GivenCoasts| {
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        build_display_list_given(view, look, given, Lod::FULL, region, &Partition::none(), &mut work).unwrap()
    };
    let over = |map: &Map, region: GridRect, given: &GivenCoasts| over_as(&look, map, region, given);
    // The geometry each object's paths hold: the road's bands, the land's water line and fill.
    let held = |b: &Built, id: ObjectId| -> Vec<Arc<MultiPolygon>> {
        groups_of(b, id).into_iter().flat_map(|(g, _)| paths(g)).map(|(geom, ..)| Arc::clone(geom)).collect()
    };
    let shared = |a: &[Arc<MultiPolygon>], b: &[Arc<MultiPolygon>]| !a.is_empty() && a.iter().all(|x| b.iter().any(|y| Arc::ptr_eq(x, y)));
    let line = |b: &Built| -> Vec<Arc<MultiPolygon>> {
        fn walk(items: &[Item], inside: bool, out: &mut Vec<Arc<MultiPolygon>>) {
            for item in items {
                match item {
                    Item::Group { items, consequence, .. } => walk(items, inside || *consequence, out),
                    Item::Path { geom, style: PathStyle::Stroke { .. }, .. } if inside => out.push(Arc::clone(geom)),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(b.list.items(), false, &mut out);
        out
    };
    let (page, own) = (map.meta().extent, GivenCoasts::new());
    let tile = GridRect::new(p(15.0, 15.0), p(45.0, 45.0));
    let (first, part) = (over(&map, page, &given), over(&map, tile, &given));
    assert_eq!(first, over(&map, page, &own), "as builds that make their own draw");
    assert_eq!(part, over(&map, tile, &own), "a tile too");
    assert!(shared(&held(&part, alone), &held(&first, alone)) && shared(&line(&over(&map, page, &given)), &line(&first)), "found, not made");
    assert!(shared(&held(&part, stream), &held(&first, stream)), "the river too");
    assert!(!shared(&line(&over(&map, page, &own)), &line(&first)));

    // The road moved: it alone is made anew.
    let changed = |id: ObjectId, change: &dyn Fn(&mut Line)| {
        let mut content = map.object(id).unwrap().content().clone();
        let Payload::Line(line) = &mut content.payload else { panic!("a line") };
        change(line);
        map.with_object(id, content, &mut Bookkeeping::default()).unwrap()
    };
    let moved = changed(alone, &|l| l.steps[1] = p(40.0, 25.0));
    let then = over(&moved, page, &given);
    assert!(shared(&held(&then, ids[1])[..1], &held(&first, ids[1])) && shared(&line(&then), &line(&first)));

    // Each thing a line is made from changed: drawn as a build that makes its own draws it.
    let land = map.layers().iter().find(|c| c.kind == CoreKind::WorldLand).and_then(|c| match &c.nodes[0].kind {
        fantasymapcraft_doc::NodeKind::Layer { objects } => objects.first().copied(),
        _ => None,
    });
    let shrunk = map.with_object(land.unwrap(), super::square(&mut bk, 5 * MU, 5 * MU, 85 * MU), &mut bk).unwrap();
    let shape = |change: &'static dyn Fn(&mut LineShape)| changed(stream, &|l| change(&mut l.shape));
    let maps = [
        ("the road's steps", moved),
        (
            "its smoothness",
            changed(alone, &|l| {
                if let LineShape::Route { curve, .. } = &mut l.shape {
                    *curve = Some(RouteCurve::Smooth)
                }
            }),
        ),
        (
            "its style",
            changed(alone, &|l| {
                if let LineShape::Route { style, .. } = &mut l.shape {
                    style.fill_mu *= 0.5
                }
            }),
        ),
        ("the river's steps", changed(stream, &|l| l.steps[1] = p(42.0, 28.0))),
        (
            "its preset",
            shape(&|s| {
                if let LineShape::River { preset, .. } = s {
                    preset.mouth_width_mu = 2.5
                }
            }),
        ),
        (
            "its mouth",
            shape(&|s| {
                if let LineShape::River { mouth, .. } = s {
                    *mouth = LineSide::Last
                }
            }),
        ),
        ("its seed", changed(stream, &|l| l.seed = Seed(12))),
        ("the land", shrunk),
    ];
    for (what, map) in &maps {
        let anew = over(map, page, &own);
        assert_ne!(anew, first, "{what}: nothing changed, so this checks nothing");
        assert_eq!(over(map, page, &given), anew, "{what}");
    }
    for water in ["{ distance = 2.5, width = 0.15 }", "{ distance = 1.5, width = 0.3 }"] {
        let look = super::look(&LOOK.replace("{ distance = 1.5, width = 0.15 }", water));
        let anew = over_as(&look, &map, page, &own);
        assert_ne!(anew.list, first.list, "{water}: nothing changed, so this checks nothing");
        assert_eq!(over_as(&look, &map, page, &given), anew, "{water}");
    }
}

/// Two rivers that join are one water: the banks of each are drawn only outside the other, whichever joins and whichever is drawn first, and
/// one of another colour has the other's water over its own where they meet. Two that cross without joining are drawn over each other, and a
/// river joined to one that is hidden has all its banks.
#[test]
fn rivers_that_join_have_no_bank_across_their_meeting() {
    let end = |id| LineEnd::Joins(id);
    for (joins, first, own) in [(true, false, false), (true, true, false), (true, false, true), (false, false, false)] {
        let mut bk = Bookkeeping::default();
        let map = new_map(&mut bk);
        let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 200 * MU), &mut bk);
        let big = river(
            vec![p(10.0, 100.0), p(190.0, 100.0)],
            RiverPreset { taper: -1.0, jaggedness: 0.0, ..preset(0.0, 20.0) },
            3,
            LineSide::Last,
            [LineEnd::Free; 2],
        );
        let (mut map, main) = add(&map, CoreKind::WorldWater, big, &mut bk);
        let even = RiverPreset { taper: -1.0, jaggedness: 0.0, ..preset(0.0, 8.0) };
        let mut beck =
            river(vec![p(100.0, 20.0), p(100.0, 100.0)], even, 3, LineSide::Last, [LineEnd::Free, if joins && !first { end(main) } else { LineEnd::Free }]);
        if own {
            beck.style = fantasymapcraft_doc::StyleOverrides {
                colours: vec![fantasymapcraft_doc::RoleColour { role: fantasymapcraft_doc::RefId::new("sea").unwrap(), rgba: [200, 30, 30, 255] }],
            };
        }
        let (next, side) = add(&map, CoreKind::WorldWater, beck, &mut bk);
        map = next;
        if joins && first {
            let mut content = map.object(main).unwrap().content().clone();
            let Payload::Line(l) = &mut content.payload else { unreachable!() };
            l.ends[0] = end(side);
            map = map.with_object(main, content, &mut bk).unwrap();
        }
        // The last solid colour there: a stroke's where it is within half its width of the outline.
        let built = build(&map, &look(LOOK));
        let seen = |x: f64, y: f64| {
            fn walk(built: &Built, items: &[Item], at: (f64, f64), out: &mut Option<(Paint, bool)>) {
                for item in items {
                    match item {
                        Item::Group { layer: CoreKind::WorldWater, clip, items, .. }
                            if clip.is_none_or(|c| inside(built.list.defs().clip(c).unwrap(), at.0, at.1)) =>
                        {
                            walk(built, items, at, out);
                        }
                        Item::Path { geom, style: PathStyle::Fill, paint } if inside(geom, at.0, at.1) => *out = Some((*paint, false)),
                        Item::Path { geom, style: PathStyle::Stroke { width }, paint } => {
                            let edges = geom.rings().flat_map(Ring::edges);
                            let near = edges
                                .map(|(a, b)| {
                                    let (ax, ay, dx, dy) = (a.x as f64, a.y as f64, (b.x - a.x) as f64, (b.y - a.y) as f64);
                                    let t = (((at.0 - ax) * dx + (at.1 - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                                    let (ex, ey) = (at.0 - ax - dx * t, at.1 - ay - dy * t);
                                    (ex * ex + ey * ey).sqrt()
                                })
                                .fold(f64::INFINITY, f64::min);
                            if near * 2.0 <= width.0 as f64 {
                                *out = Some((*paint, true));
                            }
                        }
                        _ => {}
                    }
                }
            }
            let (q, mut out) = (p(x, y), None);
            walk(&built, built.list.items(), (q.x as f64, q.y as f64), &mut out);
            out
        };
        let is_bank = |x, y| seen(x, y).is_some_and(|s| s.1);
        assert!(is_bank(60.0, 90.0) && is_bank(60.0, 110.0) && is_bank(96.0, 60.0) && is_bank(104.0, 60.0), "each has its banks");
        assert!(!is_bank(100.0, 90.0), "the big river's bank across the beck's mouth");
        assert!(is_bank(96.0, 96.0) != joins, "the beck's bank inside the big river");
        let [inside, big] = [seen(100.0, 97.0), seen(60.0, 100.0)];
        assert_eq!(inside, big, "one water where they meet");
        assert!(!own || seen(100.0, 60.0) != big, "and the beck its own above it");
    }
}

/// A river's banks are as wide as it says, and none at 0.
#[test]
fn a_river_has_banks_as_wide_as_it_says() {
    let width = |bank_mu| {
        let mut bk = Bookkeeping::default();
        let r = river(vec![p(20.0, 50.0), p(80.0, 50.0)], RiverPreset { bank_mu, ..preset(0.0, 6.0) }, 3, LineSide::Last, [LineEnd::Free; 2]);
        let (map, id) = add(&island(&mut bk).0, CoreKind::WorldWater, r, &mut bk);
        let built = build(&map, &look(LOOK));
        let widths: Vec<i64> = groups_of(&built, id)
            .iter()
            .flat_map(|(g, _)| paths(g))
            .filter_map(|(_, s, _)| if let PathStyle::Stroke { width } = s { Some(width.0) } else { None })
            .collect();
        widths
    };
    assert_eq!(width(Some(2.0)), [2 * MU]);
    assert!(width(Some(0.0)).is_empty() && width(None).len() == 1);
}

/// A map with a river from west to east at y = 100, `wide` at its mouth in the east with its `taper`, and one along `steps` into it, 24 wide,
/// their banks as wide as `banks` says: the map, the two, and how each is drawn.
fn meeting((wide, taper): (f64, f64), steps: Vec<GridPoint>, own: RiverPreset, banks: [f64; 2]) -> (Map, [ObjectId; 2], [fantasymapcraft_lines::River; 2]) {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 200 * MU), &mut bk);
    let preset_of = |taper: f64, wide: f64, bank: f64| RiverPreset { taper, bank_mu: Some(bank), ..preset(0.0, wide) };
    let big = river(vec![p(10.0, 100.0), p(190.0, 100.0)], preset_of(taper, wide, banks[0]), 3, LineSide::Last, [LineEnd::Free; 2]);
    let (map, main) = add(&map, CoreKind::WorldWater, big, &mut bk);
    let side = river(steps, RiverPreset { bank_mu: Some(banks[1]), ..own }, 3, LineSide::Last, [LineEnd::Free, LineEnd::Joins(main)]);
    let (map, side) = add(&map, CoreKind::WorldWater, side, &mut bk);
    let drawn = [main, side].map(|id| fantasymapcraft_derive::build::river_of(&map, line_of(&map, id), &lines_budget()).unwrap());
    (map, [main, side], drawn)
}

fn line_of(map: &Map, id: ObjectId) -> &Line {
    let Some(Payload::Line(line)) = map.object(id).map(|o| o.payload()) else { panic!("no line") };
    line
}

/// The river `id` of `map` as it would be drawn with its ends in nothing.
fn alone(map: &Map, id: ObjectId) -> fantasymapcraft_lines::River {
    let line = Line { ends: [LineEnd::Free; 2], ..line_of(map, id).clone() };
    fantasymapcraft_derive::build::river_of(map, &line, &lines_budget()).unwrap()
}

/// A river that ends in a narrower one narrows into it: nothing of its water, nor of its banks, stands past the other's far bank, from
/// either side, slanting, and near the other's source; its end is no wider than the other there, and farther up it is as it was. Every
/// part of the map draws the same.
#[test]
fn a_river_ending_in_a_narrower_one_stays_inside_its_far_bank() {
    let own = RiverPreset { taper: 0.4, jaggedness: 0.6, irregularity: 0.6, ..preset(2.0, 24.0) };
    for (what, main, from, end) in [
        ("from the north", (8.0, -1.0), [p(60.0, 20.0), p(75.0, 70.0)], p(100.0, 100.0)),
        ("from the south", (8.0, -1.0), [p(140.0, 190.0), p(125.0, 135.0)], p(100.0, 100.0)),
        ("slanting", (8.0, -1.0), [p(20.0, 40.0), p(60.0, 80.0)], p(110.0, 100.0)),
        ("near its source", (12.0, 0.6), [p(70.0, 190.0), p(52.0, 135.0)], p(32.0, 100.0)),
    ] {
        for banks in [[0.5, 0.5], [0.5, 6.0]] {
            let (map, [main, side], [theirs, drawn]) = meeting(main, vec![from[0], from[1], end], own, banks);
            let south = from[0].y > end.y;
            let far = |q: GridPoint| if south { end.y - q.y } else { q.y - end.y };
            let plain = alone(&map, side);
            let past = |r: &fantasymapcraft_lines::River| {
                r.outline.rings().flat_map(|ring| ring.points().to_vec()).filter(|q| far(*q) > 4 && !region_holds(&theirs.outline, *q)).count()
            };
            assert!(past(&plain) > 0, "{what}: by itself it does stand past it");
            assert_eq!(past(&drawn), 0, "{what}: its water is inside the far bank");
            let near = theirs.centreline.iter().zip(&theirs.half_widths).min_by_key(|(c, _)| (c.x - end.x).abs()).unwrap().1;
            assert!(drawn.half_widths[0] <= *near, "{what}: {:?} of {near:?}", drawn.half_widths[0]);
            // As it was, up from its last stretch, and wide again with its end elsewhere: only the drawing changed.
            let half = drawn.centreline.len() / 2;
            assert_eq!((&drawn.left[half..], &drawn.right[half..]), (&plain.left[half..], &plain.right[half..]), "{what}");
            assert!(plain.half_widths[0] > drawn.half_widths[0] && line_of(&map, side).steps.last() == Some(&end));

            // Its banks: none past the other's, however wide.
            let whole = build(&map, &look(LOOK));
            let reach = near.0 + (banks[0] * MU as f64 / 2.0) as i64 + MU / 4;
            let beyond = |x: i64, on: i64| GridPoint::new(end.x + x * MU, if south { end.y - reach - on } else { end.y + reach + on });
            let mut stroked = 0;
            for (item, clip) in groups_of(&whole, side) {
                let Item::Group { items, .. } = item else { continue };
                for path in items {
                    let Item::Path { geom, style: PathStyle::Stroke { width }, .. } = path else { continue };
                    stroked += 1;
                    for (x, on) in (-14..=14).flat_map(|x| [0, MU, 2 * MU].map(|on| (x, on))) {
                        let q = beyond(x, on);
                        let inked = geom.rings().flat_map(Ring::edges).any(|(a, b)| distance(q, a, b) * 2.0 <= width.0 as f64);
                        let shown = clip.as_ref().is_none_or(|c| region_holds(c, q));
                        assert!(!(inked && shown), "{what}, banks {banks:?}: a bank past the far one at {x}, {on}");
                    }
                }
            }
            assert!(stroked > 0);

            // A part of the map where they meet, and one up the river, draw what the whole does.
            for at in [end, from[1]] {
                let part = fantasymapcraft_geom::GridRect::new(GridPoint::new(at.x - 9 * MU, at.y - 9 * MU), GridPoint::new(at.x + 9 * MU, at.y + 9 * MU));
                let tile = crate::build_in(&map, &look(LOOK), part, &fantasymapcraft_derive::Partition::none());
                for id in [main, side] {
                    let water = |b: &Built| {
                        groups_of(b, id).iter().find_map(|(g, _)| {
                            let Item::Group { items, .. } = g else { return None };
                            items.iter().find_map(|i| if let Item::Path { geom, style: PathStyle::Fill, .. } = i { Some(geom.clone()) } else { None })
                        })
                    };
                    if let Some(shown) = water(&tile) {
                        assert_eq!(Some(shown), water(&whole), "{what}");
                    }
                }
            }
        }
    }
}

/// A river narrower than the one it ends in, or that ends in the sea or in nothing, is drawn as it is by itself, to the bit; so is every
/// one of rivers that go round, whichever is asked for first.
#[test]
fn a_river_that_fits_the_water_it_ends_in_is_drawn_as_it_was() {
    let own = RiverPreset { taper: -1.0, jaggedness: 0.0, ..preset(0.0, 8.0) };
    let (map, [main, side], [_, drawn]) = meeting((20.0, -1.0), vec![p(100.0, 20.0), p(100.0, 100.0)], own, [0.5; 2]);
    assert_eq!(drawn, alone(&map, side));
    // The wider one with its end in the narrower instead: not a river's end that lies in the other, so as it was too.
    let mut bk = Bookkeeping::default();
    let mut content = map.object(main).unwrap().content().clone();
    let Payload::Line(l) = &mut content.payload else { unreachable!() };
    l.ends = [LineEnd::Joins(side), LineEnd::Coast];
    let round = map.with_object(main, content, &mut bk).unwrap();
    let draw = |id: ObjectId| fantasymapcraft_derive::build::river_of(&round, line_of(&round, id), &lines_budget()).unwrap();
    assert_eq!((draw(main), draw(side)), (alone(&round, main), alone(&round, side)));
}

fn region_holds(region: &MultiPolygon, q: GridPoint) -> bool {
    let mut winding = 0;
    for (a, b) in region.rings().flat_map(Ring::edges) {
        let turn = i128::from(b.x - a.x) * i128::from(q.y - a.y) - i128::from(b.y - a.y) * i128::from(q.x - a.x);
        if turn == 0 && q.x >= a.x.min(b.x) && q.x <= a.x.max(b.x) && q.y >= a.y.min(b.y) && q.y <= a.y.max(b.y) {
            return true;
        }
        winding += i32::from(a.y <= q.y && b.y > q.y && turn > 0) - i32::from(b.y <= q.y && a.y > q.y && turn < 0);
    }
    winding != 0
}

fn distance(q: GridPoint, a: GridPoint, b: GridPoint) -> f64 {
    let (ax, ay, dx, dy) = (a.x as f64, a.y as f64, (b.x - a.x) as f64, (b.y - a.y) as f64);
    let (px, py) = (q.x as f64 - ax, q.y as f64 - ay);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
    let (ex, ey) = (px - dx * t, py - dy * t);
    (ex * ex + ey * ey).sqrt()
}

/// Rivers that end in one another close together, each narrower than the one before: every one is fitted to the next as that is drawn,
/// however many are on from it, and whichever is asked for first; ones that go round are each drawn the same too.
#[test]
fn each_of_a_chain_of_rivers_fits_the_next_as_it_is_drawn() {
    let even = |wide: f64| RiverPreset { taper: -1.0, ..preset(0.0, wide) };
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    // The last runs east along y = 100; each of the others comes down onto the one before it a little farther up.
    let mut ids: Vec<ObjectId> = Vec::new();
    for (k, wide) in [3.0, 12.0, 20.0, 28.0, 34.0].into_iter().enumerate() {
        let at = 100.0 - 5.0 * k as f64;
        let (steps, ends) = match ids.last() {
            None => (vec![p(10.0, 100.0), p(190.0, 100.0)], [LineEnd::Free; 2]),
            Some(on) if k % 2 == 1 => (vec![p(100.0, 10.0), p(100.0, at + 5.0)], [LineEnd::Free, LineEnd::Joins(*on)]),
            Some(on) => (vec![p(10.0, at), p(100.0, at)], [LineEnd::Free, LineEnd::Joins(*on)]),
        };
        let (next, id) = add(&map, CoreKind::WorldWater, river(steps, even(wide), 3, LineSide::Last, ends), &mut bk);
        map = next;
        ids.push(id);
    }
    let drawn: Vec<_> = ids.iter().map(|id| fantasymapcraft_derive::build::river_of(&map, line_of(&map, *id), &lines_budget()).unwrap()).collect();
    for (k, pair) in drawn.windows(2).enumerate() {
        // As fitted to the next drawn: nothing of its end is wider than the room there.
        let line = line_of(&map, ids[k + 1]);
        let LineShape::River { preset, mouth, recipe_version } = &line.shape else { panic!("a river") };
        let of = river_preset(preset, line.seed, *recipe_version);
        let into = [Some(&pair[0]), None];
        let (fitted, _) = fantasymapcraft_lines::river_into(&line.steps, river_mouth(*mouth), &of, into, &Limits::default(), &lines_budget()).unwrap();
        assert_eq!(pair[1], fitted, "river {} of the chain", k + 1);
        assert!(pair[1].half_widths[0] < alone(&map, ids[k + 1]).half_widths[0]);
    }
    // The build shares what it lays out: it draws the same.
    let whole = build(&map, &look(LOOK));
    for (id, drawn) in ids.iter().zip(&drawn) {
        let shown = groups_of(&whole, *id).into_iter().find_map(|(g, _)| {
            let Item::Group { items, .. } = g else { return None };
            items.iter().find_map(|i| if let Item::Path { geom, style: PathStyle::Fill, .. } = i { Some((**geom).clone()) } else { None })
        });
        assert_eq!(shown.as_ref(), Some(&drawn.outline));
    }

    // The last made to end in the first: they go round, and each is fitted to the next as that is by itself.
    let mut content = map.object(ids[0]).unwrap().content().clone();
    let Payload::Line(l) = &mut content.payload else { unreachable!() };
    l.ends[1] = LineEnd::Joins(*ids.last().unwrap());
    let round = map.with_object(ids[0], content, &mut bk).unwrap();
    for (k, id) in ids.iter().enumerate().skip(1) {
        let line = line_of(&round, *id);
        let LineShape::River { preset, mouth, recipe_version } = &line.shape else { panic!("a river") };
        let of = river_preset(preset, line.seed, *recipe_version);
        let next = alone(&round, ids[k - 1]);
        let (fitted, _) =
            fantasymapcraft_lines::river_into(&line.steps, river_mouth(*mouth), &of, [Some(&next), None], &Limits::default(), &lines_budget()).unwrap();
        assert_eq!(fantasymapcraft_derive::build::river_of(&round, line, &lines_budget()).unwrap(), fitted);
    }
}

/// A short river that lies in the one it ends in, all its middle inside that one's banks, has none of its water or banks outside them,
/// with one end in it or both.
#[test]
fn a_short_river_inside_the_one_it_ends_in_stays_inside_it() {
    let own = RiverPreset { taper: -1.0, ..preset(0.0, 24.0) };
    for both in [false, true] {
        let (map, [main, side], _) = meeting((8.0, -1.0), vec![p(90.0, 99.0), p(100.0, 101.0)], own, [0.5, 6.0]);
        let mut bk = Bookkeeping::default();
        let mut content = map.object(side).unwrap().content().clone();
        let Payload::Line(l) = &mut content.payload else { unreachable!() };
        l.ends[0] = if both { LineEnd::Joins(main) } else { LineEnd::Free };
        let map = map.with_object(side, content, &mut bk).unwrap();
        let drawn = |id: ObjectId| fantasymapcraft_derive::build::river_of(&map, line_of(&map, id), &lines_budget()).unwrap();
        let (theirs, own) = (drawn(main), drawn(side));
        assert!(alone(&map, side).outline.rings().flat_map(|r| r.points().to_vec()).any(|q| !region_holds(&theirs.outline, q)));
        assert!(own.outline.rings().flat_map(|r| r.points().to_vec()).all(|q| region_holds(&theirs.outline, q)), "both ends joined: {both}");
        let whole = build(&map, &look(LOOK));
        for (item, clip) in groups_of(&whole, side) {
            let Item::Group { items, .. } = item else { continue };
            for path in items {
                let Item::Path { geom, style: PathStyle::Stroke { width }, .. } = path else { continue };
                for q in (84..108).flat_map(|x| [92.0, 94.5, 105.5, 108.0].map(|y| p(f64::from(x), y))) {
                    let inked = geom.rings().flat_map(Ring::edges).any(|(a, b)| distance(q, a, b) * 2.0 <= width.0 as f64);
                    assert!(!(inked && clip.as_ref().is_none_or(|c| region_holds(c, q))), "a bank outside at {q:?}, both {both}");
                }
            }
        }
    }
}
