//! A display list refitted for a close view (R5 CO2c).

use fantasymapcraft_base::{Limits, Mu, Quanta};
use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, DisplayList, Item, NoProgress, Partition, PathStyle, Work, refit_area, refit_list};
use fantasymapcraft_doc::{Bookkeeping, CoreKind};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring, disc};

use crate::{LOOK, add, build, build_in, extent, look, new_map, region};

/// How many points the land's fill and its water line are drawn through.
fn points(list: &DisplayList) -> [usize; 2] {
    let mut n = [0; 2];
    let mut stack: Vec<&Item> = list.items().iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Path { geom, style, .. } => {
                n[usize::from(matches!(style, PathStyle::Stroke { .. }))] += geom.rings().map(|r| r.points().len()).sum::<usize>()
            }
            Item::Group { items, .. } => stack.extend(items),
            _ => {}
        }
    }
    n
}

/// E2.8: past the zoom the land was drawn at, its fill and its water line are drawn as curves;
/// a view of the whole map draws what is stored, and a cancel ends the work.
#[test]
fn a_close_view_draws_coasts_as_curves_and_a_far_one_as_stored() {
    let mut bk = Bookkeeping::default();
    let island = disc(GridPoint::new(0, 0), Mu(20.0), Mu(0.25), 4096, &Limits::default()).unwrap();
    let content = region(&mut bk, MultiPolygon::new([Polygon::new(island, [])]));
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let lined = LOOK.replace("fill = \"#d8c49a\"", "fill = \"#d8c49a\"\nink = \"#3b2f22\"\nwater_line = { distance = 1.5, width = 0.15 }");
    let stored = build(&map, &look(&lined)).list;
    let refit =
        |pixel: i64, cancel: &CancelToken| refit_list(stored.clone(), extent(), Quanta(pixel), &map, &mut Work::new(Budget::default(), cancel, &NoProgress));
    let go = CancelToken::new();
    assert_eq!(refit(2048, &go).unwrap(), stored, "a screen showing the whole map");
    let (before, after) = (points(&stored), points(&refit(64, &go).unwrap()));
    assert!(after[0] > 2 * before[0] && after[1] > before[1], "{before:?} {after:?}");
    let stop = CancelToken::new();
    stop.cancel();
    assert_eq!(refit(64, &stop), Err(DeriveError::Cancelled));
}

/// A curve may go past where its land is stored: the part of it there is drawn by a view that
/// shows none of the stored land.
#[test]
fn a_view_beside_the_stored_land_draws_the_curve_that_reaches_it() {
    let mut bk = Bookkeeping::default();
    let round = disc(GridPoint::new(0, 0), Mu(5.0), Mu(0.25), 4096, &Limits::default()).unwrap();
    // Turned so that a side, not a corner, is the farthest right.
    let points = round.points();
    let flat = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| GridPoint::new(a.x + b.x, a.y + b.y));
    let land = MultiPolygon::new([Polygon::new(Ring::new(flat, &Limits::default()).unwrap(), [])]);
    let stored = land.bounds().unwrap().max().x;
    let content = region(&mut bk, land);
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, content, &mut bk);
    let pixel = Quanta(16);
    let beside = GridRect::new(GridPoint::new(stored + 4, -4096), GridPoint::new(stored + 4096, 4096));
    let (cancel, look) = (CancelToken::new(), look(LOOK));
    let built = build_in(&map, &look, refit_area(beside, pixel, &map), &Partition::none()).list;
    let drawn = refit_list(built, beside, pixel, &map, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let mut stack: Vec<&Item> = drawn.items().iter().collect();
    let mut reaches = Vec::new();
    while let Some(item) = stack.pop() {
        match item {
            Item::Path { geom, .. } => reaches.push(geom.bounds().unwrap().max().x),
            Item::Group { items, .. } => stack.extend(items),
            _ => {}
        }
    }
    // The sheet's reaches the map's own edge.
    assert!(reaches.iter().any(|x| (beside.min().x..extent().max().x).contains(x)), "{reaches:?} {stored}");
}
