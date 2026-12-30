//! River mouths and a look's coast treatment (R5 CO1b part B2, D189): a mouth cuts the inked
//! lines (water line, ripples, hatching) and leaves the shallows whole, with or without a water
//! line, and never across a narrow bay to the far shore of its own coast. The looks below are our
//! own.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_derive::{Built, Item, Notice, PathStyle};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LineEnd, LineSide, Map};
use fantasymapcraft_geom::{GridRect, MultiPolygon, Polygon, Ring};

use super::coast::{build_given, given_for};
use super::lines::{LOOK, MU, along, inside, p, preset, river};
use super::{add, build, build_in, look, new_map, region, square};

/// Ripples, shallows and hatching (the coast tests' table).
const COAST: &str = r##"
[styles."world.land".coast]
smoothing = 0.5
ripples = { count = 3, first = 3.0, spacing = 2.5, growth = 1.25, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.1 } }
shallows = { distance = 8.0, bands = 4, opacity = 0.6, colour = "#a8d3d6" }
hatching = { near = 2.5, far = 6.0, spacing = 1.0, jitter = 0.5, pen = { width = 0.25, swell = 0.3, wobble = 0.1, breaks = 0.0 } }
"##;

const WATER_LINE: &str = "water_line = { distance = 1.5, width = 0.15 }\n";

/// One consequence group of a region: its paths' geometry (areas filled, or a stroke's line),
/// whether it strokes (the water line), its clip.
struct Consequence {
    paths: Vec<Arc<MultiPolygon>>,
    strokes: bool,
    clip: Option<Arc<MultiPolygon>>,
}

/// The consequence groups of `id` in `built`, in drawing order.
fn consequences(built: &Built, id: ObjectId) -> Vec<Consequence> {
    fn walk(built: &Built, items: &[Item], id: ObjectId, out: &mut Vec<Consequence>) {
        for item in items {
            let Item::Group { object, consequence, clip, items, .. } = item else { continue };
            if *object == Some(id) && *consequence {
                let mut c = Consequence { paths: Vec::new(), strokes: false, clip: clip.and_then(|c| built.list.defs().clip(c)).cloned() };
                for i in items {
                    if let Item::Path { geom, style, .. } = i {
                        c.paths.push(Arc::clone(geom));
                        c.strokes |= *style != PathStyle::Fill;
                    }
                }
                out.push(c);
            } else {
                walk(built, items, id, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(built, built.list.items(), id, &mut out);
    out
}

/// Whether the group's clip lets `(x, y)` (quanta) show.
fn shows(clip: &Option<Arc<MultiPolygon>>, x: f64, y: f64) -> bool {
    clip.as_ref().is_none_or(|c| inside(c, x, y))
}

/// `COAST` without the lines starting with any of `drop`.
fn coast_without(drop: &[&str]) -> String {
    COAST.lines().filter(|l| !drop.iter().any(|d| l.starts_with(d))).collect::<Vec<_>>().join("\n") + "\n"
}

/// A polygon through `points` (map units).
fn poly(points: &[(f64, f64)]) -> Polygon {
    Polygon::new(Ring::new(points.iter().map(|&(x, y)| p(x, y)), &Limits::default()).unwrap(), [])
}

/// A map with one land region of `polygons`, and its id.
fn land_of(polygons: Vec<Polygon>, bk: &mut Bookkeeping) -> (Map, ObjectId) {
    let map = new_map(bk);
    add(&map, CoreKind::WorldLand, region(bk, MultiPolygon::new(polygons)), bk)
}

/// Whether a mouth of `built` is reported left partly unbroken.
fn unbroken(built: &Built) -> bool {
    built.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { .. }))
}

/// Every point of `group`'s ink (map units) with its clip's verdict, where `keep` takes it.
fn verdicts(group: &Consequence, keep: impl Fn(f64, f64) -> bool) -> Vec<(f64, f64, bool)> {
    let mu = MU as f64;
    group.paths.iter().flat_map(|a| along(a)).filter(|&(x, y)| keep(x / mu, y / mu)).map(|(x, y)| (x / mu, y / mu, shows(&group.clip, x, y))).collect()
}

/// A mouth on a look with a coast table and no water line cuts its ripples and hatching, in a
/// clipped group of their own: no ink across the mouth, ink beside it; the shallows stay whole in
/// an unclipped group below, across the mouth too: the same items in the same order as without the
/// river. An island off the mouth, within the cut's reach, is not cut (the cut is per coast).
#[test]
fn a_mouth_cuts_the_ripples_and_hatching_of_a_look_without_a_water_line() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, land) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 100 * MU), &mut bk);
    let (map, island) = add(&map, CoreKind::WorldLand, square(&mut bk, 106 * MU, 40 * MU, 20 * MU), &mut bk);
    let coast_only = look(&format!("{}{COAST}", LOOK.replace(WATER_LINE, "")));
    let plain = consequences(&build(&map, &coast_only), land);
    let r = river(vec![p(50.0, 50.0), p(101.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &coast_only);
    let groups = consequences(&built, land);
    let ([whole], [shallows, lines]) = (plain.as_slice(), groups.as_slice()) else { panic!("one group without the river, two with it: {}", groups.len()) };
    let split: Vec<_> = shallows.paths.iter().chain(&lines.paths).collect();
    assert_eq!(whole.paths.iter().collect::<Vec<_>>(), split, "the split keeps the treatment's items and their order");
    assert!(shallows.clip.is_none() && whole.paths.len() > lines.paths.len(), "the shallows come first, unclipped");
    assert!(lines.clip.is_some(), "the mouth cuts no ripple or hatch mark");
    let gap = verdicts(lines, |x, y| x > 100.5 && (y - 50.0).abs() < 1.0);
    let beside = verdicts(lines, |x, y| x > 100.5 && (y - 50.0).abs() > 8.0);
    assert!(!gap.is_empty() && gap.iter().all(|v| !v.2), "a ripple or hatch mark is drawn across the mouth: {:?}", gap.iter().find(|v| v.2));
    assert!(!beside.is_empty() && beside.iter().all(|v| v.2), "a ripple or hatch mark is cut away from the mouth: {:?}", beside.iter().find(|v| !v.2));
    // The shallows run on across the mouth: out along the river's line to their outer band.
    let outer = shallows.paths.first().expect("no shallows");
    assert!((1..15).all(|k| inside(outer, (100.0 + f64::from(k) / 2.0) * MU as f64, 50.0 * MU as f64)), "the shallows are cut at the mouth");
    assert!(consequences(&built, island).iter().all(|g| g.clip.is_none()), "the island off the mouth is cut");
}

/// A river meeting the coast at 45° on a look without a water line: the cap flares from the coast
/// and still covers the mouth's whole width out past the outer ripple and the hatching.
#[test]
fn a_slanting_mouth_cuts_the_ripples_across_its_whole_width() {
    let mut bk = Bookkeeping::default();
    let (map, land) = land_of(vec![poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)])], &mut bk);
    let r = river(vec![p(60.0, 20.0), p(100.5, 60.5)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(&format!("{}{COAST}", LOOK.replace(WATER_LINE, ""))));
    let groups = consequences(&built, land);
    let lines = groups.last().expect("no treatment");
    // How far off the river's line, which runs through (60, 20) at 45°.
    let off = |x: f64, y: f64| ((x - 60.0) - (y - 20.0)).abs() / 2f64.sqrt();
    let gap = verdicts(lines, |x, y| x > 100.2 && off(x, y) < 1.4);
    let beside = verdicts(lines, |x, y| x > 100.2 && off(x, y) > 16.0);
    assert!(!gap.is_empty() && gap.iter().all(|v| !v.2), "ink across the slanting mouth: {:?}", gap.iter().find(|v| v.2));
    assert!(!beside.is_empty() && beside.iter().all(|v| v.2), "ink cut away from the slanting mouth: {:?}", beside.iter().find(|v| !v.2));
}

/// A mouth into a bay 12 map units wide of its own region, on a look with a water line, ripples
/// and hatching: the lines of the shore it leaves are cut, the far shore's are not, hatch marks
/// included (they run out from their own shore past the middle of the bay); the cut stops short, and as nothing
/// crosses the mouth for it, nothing is said.
#[test]
fn a_mouth_into_a_narrow_bay_does_not_cut_the_far_shore() {
    let mut bk = Bookkeeping::default();
    let bay = [(0.0, 0.0), (100.0, 0.0), (100.0, 46.0), (40.0, 46.0), (40.0, 58.0), (100.0, 58.0), (100.0, 100.0), (0.0, 100.0)];
    let (map, land) = land_of(vec![poly(&bay)], &mut bk);
    // From the north into the bay, its mouth half a map unit past the north shore.
    let r = river(vec![p(70.0, 10.0), p(70.0, 46.5)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(&format!("{LOOK}{COAST}")));
    let groups = consequences(&built, land);
    let [_, lines, water] = groups.as_slice() else { panic!("shallows, marks and ripples, water line: {} groups", groups.len()) };
    assert!(water.strokes && !lines.strokes, "the marks and ripples, then the water line");
    for (name, group) in [("ripples and hatching", lines), ("water line", water)] {
        let near = verdicts(group, |x, y| (x - 70.0).abs() < 1.0 && (46.0..50.0).contains(&y));
        let far = verdicts(group, |x, y| (x - 70.0).abs() < 1.0 && (51.5..58.0).contains(&y));
        assert!(!near.is_empty() && near.iter().all(|v| !v.2), "the {name} of the shore the river leaves cross its mouth: {:?}", near.iter().find(|v| v.2));
        assert!(!far.is_empty() && far.iter().all(|v| v.2), "the {name} of the far shore of the bay are cut: {:?}", far.iter().find(|v| !v.2));
    }
    assert!(!unbroken(&built), "a cut that leaves nothing across the mouth is reported: {:?}", built.notices);
}

/// The far shore slanting at 45° across the river's line, 20 map units out, on a look whose water
/// line (7.8 map units out) reaches past its one ripple, so the cut does not flare: it stops where
/// a point is nearer the far shore than the near one by its lines' margin, not halfway along the
/// line, so the far shore's water line, which crosses the line before halfway, is not cut; the
/// near shore's ripple is.
#[test]
fn a_mouth_facing_a_slanting_shore_of_its_own_coast_stops_short_of_its_lines() {
    let mut bk = Bookkeeping::default();
    let (map, land) = land_of(vec![poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 70.0), (150.0, 20.0), (150.0, 100.0), (0.0, 100.0)])], &mut bk);
    let r = river(vec![p(50.0, 50.0), p(100.5, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let ripple = "[styles.\"world.land\".coast]\nsmoothing = 0.5\nripples = { count = 1, first = 3.0, spacing = 2.5, growth = 1.0, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.0 } }\n";
    let text = format!("{}{ripple}", LOOK.replace(WATER_LINE, "water_line = { distance = 7.8, width = 0.15 }\n"));
    let built = build(&map, &look(&text));
    let groups = consequences(&built, land);
    let [ripples, water] = groups.as_slice() else { panic!("the ripple's group and the water line's: {} groups", groups.len()) };
    let near = verdicts(ripples, |x, y| (y - 50.0).abs() < 1.0 && (100.5..105.0).contains(&x));
    // The far shore's water line (7.8 map units off the slanting shore, farther than that from the
    // near one) crosses the river's line about 9 map units past the coast.
    let far = verdicts(water, |x, y| (y - 50.0).abs() < 1.0 && x > 108.0 && ((170.0 - x - y) / 2f64.sqrt() - 7.8).abs() < 0.4);
    assert!(!near.is_empty() && near.iter().all(|v| !v.2), "the near shore's ripple crosses the mouth: {:?}", near.iter().find(|v| v.2));
    assert!(!far.is_empty() && far.iter().all(|v| v.2), "the slanting shore's water line is cut: {:?}", far.iter().find(|v| !v.2));
}

/// A river into a lake 10 map units wide (a region whose water is inside its rings): the lake's
/// water line is cut where the river enters, not across the lake, though the look's ripples give
/// the cut a reach past the far shore.
#[test]
fn a_mouth_into_a_narrow_lake_does_not_cut_its_far_shore() {
    let mut bk = Bookkeeping::default();
    let (map, _) = land_of(vec![poly(&[(0.0, 0.0), (120.0, 0.0), (120.0, 120.0), (0.0, 120.0)])], &mut bk);
    let lake_body = MultiPolygon::new([poly(&[(40.0, 46.0), (100.0, 46.0), (100.0, 56.0), (40.0, 56.0)])]);
    let (map, lake) = add(&map, CoreKind::WorldWater, region(&mut bk, lake_body), &mut bk);
    let r = river(vec![p(70.0, 10.0), p(70.0, 46.5)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Joins(lake)]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let text =
        LOOK.replace("ink = \"#3d6470\"", "ink = \"#3d6470\"\nwater_line = { distance = 1.0, width = 0.15 }") + &coast_without(&["shallows", "hatching"]);
    let built = build(&map, &look(&text));
    let groups = consequences(&built, lake);
    let water = groups.iter().find(|g| g.strokes).expect("no water line round the lake");
    let near = verdicts(water, |x, y| (x - 70.0).abs() < 1.0 && y < 50.0);
    let far = verdicts(water, |x, y| (x - 70.0).abs() < 1.0 && y > 52.0);
    assert!(!near.is_empty() && near.iter().all(|v| !v.2), "the lake's line is drawn across the river's mouth: {:?}", near.iter().find(|v| v.2));
    assert!(!far.is_empty() && far.iter().all(|v| v.2), "the lake's far shore is cut: {:?}", far.iter().find(|v| !v.2));
}

/// `LOOK` with a line drawn right along its shores, land's and lakes', as wide as its rivers' banks.
fn lined() -> String {
    let edge = "water_line = { distance = 0.4, width = 0.8 }\n";
    LOOK.replace(WATER_LINE, edge).replace("ink = \"#3d6470\"\n", &format!("ink = \"#3d6470\"\n{edge}"))
}

/// The water of river `id` as `built` draws it: its outline.
fn water_of(built: &Built, id: ObjectId) -> Arc<MultiPolygon> {
    fn find(items: &[Item], id: ObjectId) -> Option<Arc<MultiPolygon>> {
        items.iter().find_map(|item| match item {
            Item::Group { object, items, .. } if *object == Some(id) => {
                items.iter().find_map(|i| if let Item::Path { geom, style: PathStyle::Fill, .. } = i { Some(Arc::clone(geom)) } else { None })
            }
            Item::Group { items, .. } => find(items, id),
            _ => None,
        })
    }
    find(built.list.items(), id).expect("the river is not drawn")
}

/// A lake on land, a winding river into it and another out of it to the sea, each widening: the map, the land, the lake and
/// the two rivers.
fn through_a_lake() -> (Map, ObjectId, ObjectId, [ObjectId; 2]) {
    let mut bk = Bookkeeping::default();
    let (map, land) = land_of(vec![poly(&[(0.0, 0.0), (200.0, 0.0), (200.0, 160.0), (0.0, 160.0)])], &mut bk);
    let shore = MultiPolygon::new([poly(&[(70.0, 56.0), (90.0, 46.0), (120.0, 50.0), (130.0, 70.0), (112.0, 86.0), (80.0, 80.0)])]);
    let (map, lake) = add(&map, CoreKind::WorldWater, region(&mut bk, shore), &mut bk);
    // Both round a bend just before the shore and wider at their mouths, which lie well inside the water.
    let into = vec![p(20.0, 14.0), p(48.0, 22.0), p(62.0, 40.0), p(84.0, 44.0), p(92.0, 62.0)];
    let (map, a) = add(&map, CoreKind::WorldWater, river(into, preset(4.0, 7.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Joins(lake)]), &mut bk);
    let out = vec![p(108.0, 78.0), p(118.0, 92.0), p(108.0, 112.0), p(124.0, 134.0), p(112.0, 154.0), p(128.0, 172.0)];
    let (map, b) = add(&map, CoreKind::WorldWater, river(out, preset(4.0, 9.0), 1, LineSide::Last, [LineEnd::Joins(lake), LineEnd::Coast]), &mut bk);
    (map, land, lake, [a, b])
}

/// In a look that draws a line along its shores, a shore's line runs right up to the banks of a river that enters the water or
/// leaves it, and no further: where the river's water crosses the line it is cut, and where the bank's own line ends beside the
/// water the shore's begins, with no gap, though the river winds and widens to its mouth.
#[test]
fn bank_and_shore_meet_in_a_look_that_draws_its_shores() {
    let (map, land, lake, rivers) = through_a_lake();
    let built = build(&map, &look(&lined()));
    let waters = rivers.map(|id| water_of(&built, id));
    // Beyond half the bank's line and a hair from the river's water.
    let clear = |x: f64, y: f64| {
        let r = 0.45 * MU as f64;
        (0..16).map(|k| fantasymapcraft_base::canon::canon_sin_cos(f64::from(k) / 16.0)).all(|(s, c)| waters.iter().all(|w| !inside(w, x + r * c, y + r * s)))
    };
    for (name, id) in [("lake", lake), ("sea", land)] {
        let group = consequences(&built, id).into_iter().find(|g| g.strokes).expect("no line along the shore");
        let (mut cut, mut beside) = (0, 0);
        for (x, y) in group.paths.iter().flat_map(|a| along(a)) {
            let (mx, my) = (x / MU as f64, y / MU as f64);
            if waters.iter().any(|w| inside(w, x, y)) {
                assert!(!shows(&group.clip, x, y), "the {name}'s line crosses a river at ({mx}, {my})");
                cut += 1;
            } else if clear(x, y) {
                assert!(shows(&group.clip, x, y), "the {name}'s line stops short of the river's bank at ({mx}, {my})");
                beside += 1;
            }
        }
        assert!(cut > 0 && beside > 0, "{name}: {cut} points in a river, {beside} beside one");
    }
}

/// A tile over a mouth in such a look cuts the shores as the whole map does, so neighbours agree at their seam.
#[test]
fn tiles_cut_a_drawn_shore_as_the_whole_map_does() {
    let (map, land, lake, _) = through_a_lake();
    let look = look(&lined());
    let whole = build(&map, &look);
    // Seams through both mouths and the place the second river leaves the lake.
    for (x0, y0) in [(66.0, 36.0), (88.0, 36.0), (96.0, 70.0), (112.0, 70.0), (100.0, 150.0), (121.0, 150.0)] {
        let (x1, y1) = (x0 + 22.0, y0 + 20.0);
        let tile = build_in(&map, &look, GridRect::new(p(x0, y0), p(x1, y1)), &fantasymapcraft_derive::Partition::none());
        for id in [land, lake] {
            let ink = |b: &Built| {
                let groups = consequences(b, id);
                groups.iter().flat_map(|g| verdicts(g, |x, y| (x0..=x1).contains(&x) && (y0..=y1).contains(&y))).collect::<Vec<_>>()
            };
            assert_eq!(ink(&tile), ink(&whole), "the tile at ({x0}, {y0})");
        }
    }
}

/// A look that inks its coasts but draws no line right along them, or one out in the water, is cut as it was: across the mouth's whole width from where
/// the river comes to the shore, wider than the river itself is there.
#[test]
fn a_look_without_a_shore_line_is_cut_as_wide_as_the_mouth() {
    let (map, land, _, [_, out]) = through_a_lake();
    let cut_beside = |text: &str| {
        let built = build(&map, &look(text));
        let water = water_of(&built, out);
        let clip = consequences(&built, land).into_iter().find_map(|g| g.clip).expect("the mouth cuts nothing");
        // Just inland of the shore, beside the river's water there.
        (1000..1400).map(|x| f64::from(x) / 10.0).any(|x| {
            let (x, y) = (x * MU as f64, 159.5 * MU as f64);
            !inside(&water, x, y) && !inside(&clip, x, y)
        })
    };
    // The last draws a line right along its lakes alone; the sea's stays out in the water.
    let lakes = LOOK.replace("ink = \"#3d6470\"\n", "ink = \"#3d6470\"\nwater_line = { distance = 0.4, width = 0.8 }\n");
    assert_ne!(lakes, LOOK);
    for text in [format!("{}{COAST}", LOOK.replace(WATER_LINE, "")), LOOK.to_owned(), lakes] {
        assert!(cut_beside(&text), "the cut of a look without a line along its shores has changed");
    }
    assert!(!cut_beside(&lined()), "the cut of a look with one is wider than the river where they meet");
}

/// A long, slanting cut whose stop is set by another polygon of its own region far down its line
/// (past the land a tile keeps around itself): a tile beside the cut's line, past that stop, draws
/// the coast's ripples as the whole map does, uncut.
#[test]
fn a_tile_cuts_a_mouth_as_the_whole_map_does() {
    let mut bk = Bookkeeping::default();
    let mainland = poly(&[(-100.0, -100.0), (100.0, -100.0), (100.0, 400.0), (-100.0, 400.0)]);
    // Its east face nearly along the cut's line, which crosses it about 260 map units out.
    let island = poly(&[(140.0, 255.0), (160.0, 255.0), (210.0, 373.0), (140.0, 373.0)]);
    let (map, land) = land_of(vec![mainland, island], &mut bk);
    // Out to sea at about 17° to the coast.
    let r = river(vec![p(88.5, 11.84), p(100.5, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let far = "[styles.\"world.land\".coast]\nsmoothing = 0.5\nripples = { count = 3, first = 10.0, spacing = 10.0, growth = 1.0, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.0 } }\n";
    let look = look(&format!("{}{far}", LOOK.replace(WATER_LINE, "")));
    // About 100 map units down the cut's line: the outer ripple, 30 map units off the coast.
    let tile = GridRect::new(p(126.5, 141.4), p(134.5, 149.4));
    let inside_tile = |x: f64, y: f64| (126.5..134.5).contains(&x) && (141.4..149.4).contains(&y);
    let whole = build(&map, &look);
    let tiled = build_in(&map, &look, tile, &fantasymapcraft_derive::Partition::none());
    let ink = |b: &Built| consequences(b, land).pop().map(|g| verdicts(&g, inside_tile)).unwrap_or_default();
    let (a, b) = (ink(&whole), ink(&tiled));
    assert!(!a.is_empty() && a.iter().all(|v| v.2), "the whole map cuts the ripple past the cut's stop: {:?}", a.iter().find(|v| !v.2));
    assert!(!b.is_empty() && b.iter().all(|v| v.2), "the tile cuts the ripple the whole map draws: {:?}", b.iter().find(|v| !v.2));
}

/// A river reaching the sea at about 6° to the coast, whose cut runs on for hundreds of map units
/// (#512): a tile on the cut's line, farther from the river than the land a tile keeps around
/// itself, draws the outer ripple cut as the whole map does. A tile as far off beside the line
/// draws as if there were no river.
#[test]
fn a_tile_far_down_a_slanted_mouths_cut_draws_it() {
    let mut bk = Bookkeeping::default();
    let (map, land) = land_of(vec![poly(&[(-100.0, -100.0), (100.0, -100.0), (100.0, 600.0), (-100.0, 600.0)])], &mut bk);
    let dry = map.clone();
    // 0.11 map units out to sea a map unit along the coast.
    let r = river(vec![p(96.1, 10.0), p(100.5, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let far = "[styles.\"world.land\".coast]\nsmoothing = 0.5\nripples = { count = 3, first = 10.0, spacing = 10.0, growth = 1.0, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.0 } }\n";
    let look = look(&format!("{}{far}", LOOK.replace(WATER_LINE, "")));
    let whole = build(&map, &look);
    let none = fantasymapcraft_derive::Partition::none();
    // The outer ripple, 30 map units off the coast, where the cut's line crosses it and well past.
    for (y, cut) in [(318.0, true), (560.0, false)] {
        let tile = GridRect::new(p(126.0, y - 4.0), p(134.0, y + 4.0));
        let inside_tile = |x: f64, at: f64| (126.0..134.0).contains(&x) && (y - 4.0..y + 4.0).contains(&at);
        let ink = |b: &Built| consequences(b, land).pop().map(|g| verdicts(&g, inside_tile)).unwrap_or_default();
        let tiled = build_in(&map, &look, tile, &none);
        let (a, b) = (ink(&whole), ink(&tiled));
        assert!(!a.is_empty() && a.iter().all(|v| v.2 != cut), "the whole map at y = {y}: {:?}", a.iter().find(|v| v.2 == cut));
        assert!(!b.is_empty() && b.iter().all(|v| v.2 != cut), "the tile at y = {y} draws what the whole map does not: {:?}", b.iter().find(|v| v.2 == cut));
        if !cut {
            let dry = build_in(&dry, &look, tile, &none);
            assert_eq!(consequences(&tiled, land).len(), consequences(&dry, land).len());
            assert_eq!(tiled.notices, dry.notices, "a river whose cut misses the tile is reported there");
        }
    }
}

/// The same river where a headland of its own coast stops the cut halfway: a tile past the
/// headland, on the line the cut was planned along, draws its ripples whole and does not report
/// the cut.
#[test]
fn a_tile_past_the_shore_that_stops_a_cut_does_not_report_it() {
    let mut bk = Bookkeeping::default();
    let coast = poly(&[(-100.0, -100.0), (100.0, -100.0), (100.0, 250.0), (200.0, 250.0), (200.0, 290.0), (100.0, 290.0), (100.0, 600.0), (-100.0, 600.0)]);
    let (map, land) = land_of(vec![coast], &mut bk);
    let dry = map.clone();
    let r = river(vec![p(96.1, 10.0), p(100.5, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let far = "[styles.\"world.land\".coast]\nsmoothing = 0.5\nripples = { count = 3, first = 10.0, spacing = 10.0, growth = 1.0, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.0 } }\n";
    let look = look(&format!("{}{far}", LOOK.replace(WATER_LINE, "")));
    // Stopped where the headland's own ripples begin, it leaves none of its shore's across the mouth: nothing is said.
    assert!(!unbroken(&build(&map, &look)), "a cut that leaves nothing across the mouth is reported");
    let none = fantasymapcraft_derive::Partition::none();
    let tile = GridRect::new(p(126.0, 314.0), p(134.0, 326.0));
    let [wet, dry] = [&map, &dry].map(|m| build_in(m, &look, tile, &none));
    let paths = |b: &Built| consequences(b, land).into_iter().map(|g| (g.paths, g.clip.is_some())).collect::<Vec<_>>();
    assert!(!paths(&dry).is_empty(), "the tile shows the headland's ripples");
    assert!(paths(&wet) == paths(&dry), "the cut does not reach the tile");
    assert_eq!(wet.notices, dry.notices, "the tile reports a cut that does not reach it");
}

/// A tile on the upper course of a long river that ends in a lake far from it: the mouth's shore is
/// looked for where the mouth is, so the tile does not report a mouth the whole map cuts (#512).
#[test]
fn a_tile_far_up_a_river_does_not_report_its_mouth_uncut() {
    let mut bk = Bookkeeping::default();
    let (map, _) = land_of(vec![poly(&[(0.0, 0.0), (400.0, 0.0), (400.0, 100.0), (0.0, 100.0)])], &mut bk);
    let (map, lake) = add(&map, CoreKind::WorldWater, square(&mut bk, 300 * MU, 30 * MU, 40 * MU), &mut bk);
    let r = river(vec![p(10.0, 50.0), p(301.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Joins(lake)]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let look = look(LOOK);
    assert!(!unbroken(&build(&map, &look)), "the whole map leaves the mouth uncut");
    // Its coast in view, so its mouths are looked for.
    let tile = GridRect::new(p(0.0, 0.0), p(60.0, 60.0));
    let tiled = build_in(&map, &look, tile, &fantasymapcraft_derive::Partition::none());
    assert!(!unbroken(&tiled), "the tile reports a mouth the whole map cuts: {:?}", tiled.notices);
}

/// On a look with a coast table and no water line, a river that reaches no water changes neither
/// the coast's drawing nor the notices.
#[test]
fn a_river_short_of_the_water_leaves_a_coast_only_look_as_it_was() {
    let mut bk = Bookkeeping::default();
    let (map, land) = land_of(vec![poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)])], &mut bk);
    let coast_only = look(&format!("{}{COAST}", LOOK.replace(WATER_LINE, "")));
    let before = build(&map, &coast_only);
    let r = river(vec![p(20.0, 20.0), p(60.0, 30.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let after = build(&map, &coast_only);
    let paths = |b: &Built| consequences(b, land).into_iter().map(|g| (g.paths, g.clip.is_some())).collect::<Vec<_>>();
    assert_eq!(paths(&before), paths(&after), "a river short of the water changed the coast's drawing");
    assert_eq!(before.notices, after.notices, "a river short of the water changed the notices");
}

/// A mouth at 45° through a sawtoothed stretch of coast (teeth 4 map units deep): the
/// cap's lines re-enter the teeth just past where they leave the coast, which is the coast's own stray,
/// not a shore across the water, so the ripples and hatching are cut across the mouth and nothing
/// is reported.
#[test]
fn a_mouth_through_a_jagged_coast_takes_no_tooth_for_a_far_shore() {
    let mut bk = Bookkeeping::default();
    let mut points = vec![(0.0, 0.0), (100.0, 0.0)];
    points.extend((30..=70).map(|y| (if y % 2 == 0 { 100.0 } else { 104.0 }, f64::from(y))));
    points.extend([(100.0, 100.0), (0.0, 100.0)]);
    let (map, land) = land_of(vec![poly(&points)], &mut bk);
    // At 45° to the coast, so its sides cross the teeth more than once.
    let r = river(vec![p(60.0, 12.5), p(104.0, 56.5)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let built = build(&map, &look(&format!("{}{COAST}", LOOK.replace(WATER_LINE, ""))));
    let groups = consequences(&built, land);
    let lines = groups.last().expect("no treatment");
    let gap = verdicts(lines, |x, y| x > 104.5 && (x - y - 47.5).abs() / 2f64.sqrt() < 1.0);
    assert!(!gap.is_empty() && gap.iter().all(|v| !v.2), "ink across the mouth: {:?}", gap.iter().find(|v| v.2));
    assert!(!unbroken(&built), "a tooth was taken for a far shore: {:?}", built.notices);
}

/// The slanting shore of `a_mouth_facing_a_slanting_shore_of_its_own_coast_stops_short_of_its_lines`
/// with one wide ripple `r` map units out: the far shore's ripple, whose centre crosses the
/// river's line short of where it is as near the far shore as the near one but whose ink reaches
/// past it, is not cut (the stop keeps a margin for the pen's reach and the smoothing).
#[test]
fn a_mouth_cut_short_keeps_a_margin_for_the_far_shores_ink() {
    let r = 7.0;
    let mut bk = Bookkeeping::default();
    let (map, land) = land_of(vec![poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 70.0), (150.0, 20.0), (150.0, 100.0), (0.0, 100.0)])], &mut bk);
    let river_line = river(vec![p(50.0, 50.0), p(100.5, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, river_line, &mut bk);
    let ripple = format!(
        "[styles.\"world.land\".coast]\nsmoothing = 0.5\nripples = {{ count = 1, first = {r}, spacing = 2.5, growth = 1.0, fade = 0.4, pen = {{ width = 1.2, swell = 0.0, wobble = 0.0, breaks = 0.0 }} }}\n"
    );
    let built = build(&map, &look(&format!("{}{ripple}", LOOK.replace(WATER_LINE, ""))));
    let groups = consequences(&built, land);
    let lines = groups.last().expect("no ripple");
    let far = verdicts(lines, |x, y| (y - 50.0).abs() < 3.0 && x > 103.0 && ((170.0 - x - y) / 2f64.sqrt() - r).abs() < 1.0);
    assert!(!far.is_empty() && far.iter().all(|v| v.2), "the slanting shore's ripple is cut: {:?}", far.iter().find(|v| !v.2));
    assert!(lines.clip.is_some() && !unbroken(&built), "the mouth is not cut, or a cut that leaves nothing across it reported: {:?}", built.notices);
}

/// A mouth into a bay 12 map units wide on a look whose only lines are hatch marks from 2 to 9
/// map units out: a mark runs out from its own shore until it meets the other shore's band, so
/// the far shore's marks cross the middle of the bay into the mouth's way. No hatching within the
/// far shore's reach is cut; the cut stopping short is reported.
#[test]
fn a_mouth_into_a_narrow_bay_does_not_cut_the_far_shores_hatching() {
    let mut bk = Bookkeeping::default();
    let bay = [(0.0, 0.0), (100.0, 0.0), (100.0, 46.0), (40.0, 46.0), (40.0, 58.0), (100.0, 58.0), (100.0, 100.0), (0.0, 100.0)];
    let (map, land) = land_of(vec![poly(&bay)], &mut bk);
    let r = river(vec![p(70.0, 10.0), p(70.0, 46.5)], preset(0.0, 6.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let hatching = "[styles.\"world.land\".coast]\nsmoothing = 0.5\nhatching = { near = 2.0, far = 9.0, spacing = 1.5, jitter = 0.0, pen = { width = 0.25, swell = 0.3, wobble = 0.1, breaks = 0.0 } }\n";
    let built = build(&map, &look(&format!("{}{hatching}", LOOK.replace(WATER_LINE, ""))));
    let groups = consequences(&built, land);
    let marks = groups.last().expect("no hatching");
    // Within 9 map units of the far (south) shore, short of the middle of the bay, in the mouth's way.
    let far = verdicts(marks, |x, y| (x - 70.0).abs() < 3.0 && (49.0..52.0).contains(&y));
    assert!(!far.is_empty(), "no hatching past the middle of the bay in the mouth's way");
    assert!(marks.clip.is_some() && far.iter().all(|v| v.2), "hatching within the far shore's reach is cut: {:?}", far.iter().find(|v| !v.2));
    assert!(unbroken(&built), "the cut stopping short of the far shore is not reported: {:?}", built.notices);
}

/// Two mouths on opposite sides of a large round coast cost about twice one: the coast's edges are
/// looked for near each river and each cap, not over the box that holds them all.
#[test]
fn two_mouths_far_apart_cost_about_twice_one() {
    use fantasymapcraft_base::canon::canon_sin_cos;
    use fantasymapcraft_derive::{Budget, CancelToken, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
    let coast: Vec<_> = (0..4_000)
        .map(|k| {
            let (s, c) = canon_sin_cos(f64::from(k) / 4_000.0);
            p(1000.0 * c, 1000.0 * s)
        })
        .collect();
    let disc = MultiPolygon::new([Polygon::new(Ring::new(coast, &Limits::default()).unwrap(), [])]);
    let look = look(&format!("{LOOK}{COAST}"));
    let spent = |at: &[f64]| {
        let mut bk = Bookkeeping::default();
        let map = new_map(&mut bk);
        let (mut map, _) = add(&map, CoreKind::WorldLand, region(&mut bk, disc.clone()), &mut bk);
        for &turn in at {
            let (s, c) = canon_sin_cos(turn);
            let r = river(vec![p(980.0 * c, 980.0 * s), p(1000.5 * c, 1000.5 * s)], preset(0.0, 2.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
            map = add(&map, CoreKind::WorldWater, r, &mut bk).0;
        }
        let cancel = CancelToken::new();
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let view = View { id: ViewId(1), map: &map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder };
        build_display_list(view, &look, Lod::FULL, super::extent(), &Partition::none(), &mut work).unwrap();
        work.spent()
    };
    let (none, one, two) = (spent(&[]), spent(&[0.125]), spent(&[0.125, 0.625]));
    assert!(one > none, "a mouth costs nothing");
    assert!(two - none < 3 * (one - none), "two mouths far apart cost {} steps, one {}", two - none, one - none);
}

/// A mouth into a bay whose far shore, 12 map units across, is a comb of teeth 2 map units deep,
/// their sides nearly along the river, one of them where the river's line strikes it: the cap
/// takes that shore's direction over a stretch, not the one edge's, so it is not stopped at once.
/// It still cuts the near shore's water line and inner ripple across the mouth's whole width, and
/// stops short of the far shore's lines, which are not cut; the stop is reported.
#[test]
fn a_mouth_into_a_bay_with_a_jagged_far_shore_is_cut_across() {
    let mut bk = Bookkeeping::default();
    let mut bay = vec![(0.0, 0.0), (100.0, 0.0), (100.0, 46.0), (40.0, 46.0), (40.0, 60.0)];
    for j in 0..30 {
        let x = 40.0 + 2.0 * f64::from(j);
        bay.extend([(x + 0.1, 58.0), (x + 1.0, 58.0), (x + 1.1, 60.0), (x + 2.0, 60.0)]);
    }
    bay.extend([(100.0, 100.0), (0.0, 100.0)]);
    let (map, land) = land_of(vec![poly(&bay)], &mut bk);
    // Its line meets the side of a tooth, from x = 70 to 70.1.
    let r = river(vec![p(70.05, 10.0), p(70.05, 46.5)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let ripples = "[styles.\"world.land\".coast]\nsmoothing = 0.5\nripples = { count = 2, first = 3.0, spacing = 3.0, growth = 1.0, fade = 0.4, pen = { width = 0.3, swell = 0.4, wobble = 0.2, breaks = 0.0 } }\n";
    let built = build(&map, &look(&format!("{LOOK}{ripples}")));
    let groups = consequences(&built, land);
    let [lines, water] = groups.as_slice() else { panic!("ripples, water line: {} groups", groups.len()) };
    for (name, group) in [("ripples", lines), ("water line", water)] {
        // The water line 1.5 out, the inner ripple 3 out of the north shore; the far shore's
        // lines 1.5, 3 and 6 out of its teeth's tips (58).
        let near = verdicts(group, |x, y| (x - 70.05).abs() < 1.0 && (46.5..50.0).contains(&y));
        let far = verdicts(group, |x, y| (x - 70.05).abs() < 3.0 && (51.5..58.0).contains(&y));
        assert!(!near.is_empty() && near.iter().all(|v| !v.2), "the {name} cross the mouth: {:?}", near.iter().find(|v| v.2));
        assert!(!far.is_empty() && far.iter().all(|v| v.2), "the {name} of the jagged far shore are cut: {:?}", far.iter().find(|v| !v.2));
    }
    assert!(!unbroken(&built), "a cut that leaves nothing across the mouth is reported: {:?}", built.notices);
}

/// R5 CO1b B2 step 5a-i: treatments given ahead draw the list working them out draws, bit for bit,
/// where a river's mouth cuts a long coast (the shallows' group unclipped, the lines' clipped) and
/// an island lies off it: on the whole map (the whole coast, uncut), and on a tile at the mouth and
/// one on the far shore, where `treat_in` works from the coast near the tile and the given
/// treatment is cut to what the tile keeps; notices included. They are the same here because this
/// land never coarsens: a given treatment's `coarsened` is the whole coast's, so on land that
/// coarsens somewhere a tile far from it would say "drawn coarser" where working it out would not.
#[test]
fn given_treatments_draw_what_working_them_out_draws_at_a_mouth() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    // 2000 map units tall: farther than an edit's change reach past either tile.
    let (map, land) = add(
        &map,
        CoreKind::WorldLand,
        region(&mut bk, MultiPolygon::new([poly(&[(0.0, -1000.0), (100.0, -1000.0), (100.0, 1000.0), (0.0, 1000.0)])])),
        &mut bk,
    );
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 106 * MU, 40 * MU, 20 * MU), &mut bk);
    let r = river(vec![p(50.0, 50.0), p(101.0, 50.0)], preset(0.0, 3.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
    let (map, _) = add(&map, CoreKind::WorldWater, r, &mut bk);
    let coast = look(&format!("{LOOK}{COAST}"));
    let given = given_for(&map, &coast, map.meta().seed, fantasymapcraft_region::Lod::FULL);
    assert_eq!(given.len(), 2, "both coasts given");
    let mouth = GridRect::new(p(96.0, 42.0), p(112.0, 58.0));
    let far_shore = GridRect::new(p(-9.0, 20.0), p(-1.0, 28.0));
    for area in [super::extent(), mouth, far_shore] {
        let worked = build_in(&map, &coast, area, &fantasymapcraft_derive::Partition::none());
        let (Ok(built), _) = build_given(&map, &coast, &given, area, fantasymapcraft_derive::Budget::default().steps()) else { panic!("given, it builds") };
        let groups = consequences(&worked, land);
        assert!(groups.iter().any(|g| !g.strokes), "the treatment is drawn in {area:?}");
        if area != super::extent() {
            let near = |b: GridRect| b.min().y > -200 * MU && b.max().y < 200 * MU;
            // The treatment's areas (the water line, a stroke, is the whole coast's).
            let bounds = groups.iter().filter(|g| !g.strokes).flat_map(|g| &g.paths).filter_map(|a| a.rings().map(Ring::bounds).reduce(GridRect::union));
            assert!(bounds.into_iter().all(near), "the tile keeps the treatment near it, cut, in {area:?}");
        }
        assert!(built == worked, "given, the list differs in {area:?}");
    }
    let at_mouth = consequences(&build_in(&map, &coast, mouth, &fantasymapcraft_derive::Partition::none()), land);
    assert!(
        at_mouth.iter().any(|g| g.clip.is_some()) && at_mouth.iter().any(|g| g.clip.is_none() && !g.strokes),
        "the mouth's tile cuts the lines and not the shallows"
    );
}

/// A mouth far out in its water, farther from the shore than its search looks at first, opens the shore where the river crosses it, of a
/// lake and of the sea; one as far inland of a lake is told, with what to do, and opens nothing.
#[test]
fn a_mouth_deep_in_its_water_opens_the_shore_it_crossed() {
    let lakes = look(&LOOK.replace("ink = \"#3d6470\"", "ink = \"#3d6470\"\nwater_line = { distance = 1.0, width = 0.15 }"));
    let crossed = |built: &Built, shore: ObjectId, (x, y): (f64, f64)| {
        let groups = consequences(built, shore);
        verdicts(groups.last().expect("a line"), |a, b| (a - x).abs() < 1.2 && (b - y).abs() < 3.0)
    };
    for (deep, opens) in [(true, true), (false, false)] {
        let mut bk = Bookkeeping::default();
        let (map, land) = land_of(vec![poly(&[(-400.0, -400.0), (400.0, -400.0), (400.0, 400.0), (-400.0, 400.0)])], &mut bk);
        let (map, lake) = add(&map, CoreKind::WorldWater, square(&mut bk, -100 * MU, -100 * MU, 200 * MU), &mut bk);
        let to = if deep { p(0.0, 0.0) } else { p(0.0, -190.0) };
        let r = river(vec![p(0.0, -300.0), to], preset(0.0, 16.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Joins(lake)]);
        let built = build(&add(&map, CoreKind::WorldWater, r, &mut bk).0, &lakes);
        let line = crossed(&built, lake, (0.0, -101.0));
        assert!(!line.is_empty() && line.iter().all(|v| v.2 != opens) && unbroken(&built) != opens, "the lake: {:?} {:?}", line.first(), built.notices);
        let r = river(vec![p(300.0, 0.0), p(if deep { 520.0 } else { 320.0 }, 0.0)], preset(0.0, 16.0), 1, LineSide::Last, [LineEnd::Free, LineEnd::Coast]);
        let built = build(&add(&map, CoreKind::WorldWater, r, &mut bk).0, &lakes);
        let groups = consequences(&built, land);
        let line = verdicts(groups.last().expect("a line"), |a, b| (a - 401.0).abs() < 3.0 && b.abs() < 1.2);
        assert!(!line.is_empty() && line.iter().all(|v| v.2 != opens) && unbroken(&built) != opens, "the sea: {:?} {:?}", line.first(), built.notices);
    }
}
