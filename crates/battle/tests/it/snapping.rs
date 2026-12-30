//! Snap rounding and the review's cases (#881): ratchets, crossings near ends, T-junctions, outlines that touch
//! themselves, rooms that collapse, coordinates at the edge, openings on a wall moved through another, and a room
//! with a hole split in two.

use fantasymapcraft_battle::grid::length;
use fantasymapcraft_battle::{BattleError, OpeningKind, Plan, SUB, Said, Style, WallId, ops};
use fantasymapcraft_geom::GridPoint;

use crate::support::{cell, independent, rect};

fn p(x: i64, y: i64) -> GridPoint {
    GridPoint::new(x, y)
}

/// The squared distance from `q` to the line through `a` and `b`.
fn off2(a: GridPoint, b: GridPoint, q: GridPoint) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let c = dx * (q.y - a.y) as f64 - dy * (q.x - a.x) as f64;
    c * c / (dx * dx + dy * dy)
}

/// The farthest a wall of `style` lies from the line `a`–`b`, squared.
fn worst(plan: &Plan, style: Style, a: GridPoint, b: GridPoint) -> f64 {
    plan.walls().values().filter(|w| w.style == style).flat_map(|w| [off2(a, b, w.a), off2(a, b, w.b)]).fold(0.0, f64::max)
}

/// The review's ratchet: a long diagonal wall crossed by a thousand-point zigzag that runs along it, each stroke
/// crossing the parts the last ones bent. Every part stays within half a sub-cell of the line on each axis (√½
/// from it), whether the zigzag comes as one operation or as many; before snap rounding one descendant ended 223.6
/// sub-cells off.
#[test]
fn a_zigzag_along_a_wall_bends_it_no_farther_than_half_a_sub_cell() {
    let (a, b) = (p(0, 0), p(1000, 2000));
    let (plan, _) = ops::draw_wall(&Plan::new(), &[a, b], Style(7)).unwrap();
    let zigzag: Vec<GridPoint> = (1..=500).flat_map(|k| [p(500, 1000 + k), p(501, 999 + k)]).collect();
    let (once, rep) = ops::draw_wall(&plan, &zigzag, Style(1)).unwrap();
    assert_eq!(rep.stray_crossings, 0);
    assert!(worst(&once, Style(7), a, b) <= 0.5, "bent {} sub-cells² off", worst(&once, Style(7), a, b));
    independent(&once);
    let mut many = plan;
    for k in 1..=120 {
        many = ops::draw_wall(&many, &[p(500, 1000 + k), p(501, 999 + k)], Style(1)).unwrap().0;
    }
    assert!(worst(&many, Style(7), a, b) <= 0.5, "bent {} sub-cells² off", worst(&many, Style(7), a, b));
    independent(&many);
}

/// Crossings at and next to the ends of walls, and ends on other walls (T-junctions): the wall met is split
/// there, keeping its id on the part at its start, and nothing crosses.
#[test]
fn crossings_near_ends_and_t_junctions_split_the_wall_met() {
    let (plan, _) = ops::draw_wall(&Plan::new(), &[p(0, 0), p(300, 101)], Style(1)).unwrap();
    let first = *plan.walls().keys().next().unwrap();
    // An end exactly on it, one a sub-cell short of it, one just past it, and one through its far end's pixel.
    let mut plan = plan;
    for stroke in [[p(150, 200), p(150, 50)], [p(60, 200), p(60, 21)], [p(90, -50), p(91, 31)], [p(299, 150), p(301, 100)]] {
        let (next, rep) = ops::draw_wall(&plan, &stroke, Style(2)).unwrap();
        assert_eq!(rep.stray_crossings, 0);
        independent(&next);
        plan = next;
    }
    assert_eq!(plan.walls()[&first].a, p(0, 0), "the part at the start keeps the id");
    assert!(worst(&plan, Style(1), p(0, 0), p(300, 101)) <= 0.5);
    // A T-junction on a room's wall splits it, and the room stays whole.
    let (plan, _, room) = ops::draw_room(&Plan::new(), &rect(0, 0, 6, 4), Style(0), 0).unwrap();
    let (plan, rep) = ops::draw_wall(&plan, &[cell(3, 4), cell(3, 8)], Style(5)).unwrap();
    assert_eq!(rep.split.len(), 1, "{rep:?}");
    assert_eq!(plan.rooms().len(), 1);
    assert!(plan.room_region(room).is_ok());
    independent(&plan);
}

/// Outlines that cross or touch themselves are refused; so is a corner moved to collapse a room onto a line, and
/// a room shrunk to nothing goes with it said in the report.
#[test]
fn self_touching_outlines_and_collapsing_rooms_are_refused() {
    // A figure of eight, and a ring whose corner touches its own far side.
    assert_eq!(ops::draw_room(&Plan::new(), &[cell(0, 0), cell(4, 4), cell(4, 0), cell(0, 6)], Style(0), 0).err(), Some(BattleError::NotSimple));
    assert_eq!(ops::draw_room(&Plan::new(), &[cell(0, 0), cell(4, 0), cell(4, 4), cell(2, 0), cell(0, 4)], Style(0), 0).err(), Some(BattleError::NotSimple));
    // A triangle's apex moved onto its base: the room would have no ground, so the move is refused (a corner move
    // never removes a room; review of #881, round 3).
    let (plan, _, _) = ops::draw_room(&Plan::new(), &[cell(0, 0), cell(4, 0), cell(2, 3)], Style(0), 0).unwrap();
    let e = ops::move_vertex(&plan, cell(2, 3), cell(2, 0)).unwrap_err();
    assert!(matches!(e, BattleError::Folds | BattleError::Unchanged | BattleError::Collapses { .. }), "{e:?}");
    // Past the base: folded.
    assert!(ops::move_vertex(&plan, cell(2, 3), cell(2, -2)).is_err());
}

/// A room with ground whose walls round onto each other on the grid is refused, never reported drawn and then
/// missing (review of #881, round 3): the triangle (0, 0), (11, 1), (10, 1) has ground, but its long side's line
/// passes through the pixel of (10, 1), so rounding sends it through that corner and its two sides fold onto each
/// other. Every draw either leaves its room present with ground or is refused.
#[test]
fn a_room_its_walls_round_onto_each_other_is_refused_not_drawn_missing() {
    let sliver = [p(0, 0), p(11, 1), p(10, 1)];
    assert!(matches!(ops::draw_room(&Plan::new(), &sliver, Style(0), 0), Err(BattleError::Collapses { .. })));
    // The same beside a room already there leaves that room as it was.
    let (plan, _, _) = ops::draw_room(&Plan::new(), &rect(-4, -4, -1, -1), Style(0), 0).unwrap();
    assert!(matches!(ops::draw_room(&plan, &sliver, Style(0), 0), Err(BattleError::Collapses { .. })));
    // Thin triangles of every slope near the grid: drawn with ground, or refused.
    for dx in 2..24 {
        for dy in 1..4 {
            for back in 1..3 {
                let pts = [p(0, 0), p(dx, dy), p(dx - back, dy)];
                match ops::draw_room(&Plan::new(), &pts, Style(0), 0) {
                    Ok((after, _, room)) => {
                        assert!(after.room_region(room).unwrap().twice_area() > 0, "{pts:?}: room {room:?} has no ground");
                        independent(&after);
                    }
                    Err(e) => assert!(matches!(e, BattleError::Collapses { .. } | BattleError::TooFewPoints | BattleError::Folds), "{pts:?}: {e:?}"),
                }
            }
        }
    }
}

/// A cut that would leave its room only a sliver that rounds away is refused, not taken as a cut of the whole room
/// (review of #881, round 3): the shape takes all of the rectangle (0, 0)–(11, 1) but the triangle (0, 0), (11, 1),
/// (10, 1), which has ground but folds on the grid: neither removed nor left with ground the shape covers. Only a
/// cut that takes all of the room's ground removes it.
#[test]
fn a_cut_that_leaves_its_room_a_sliver_is_refused_and_a_whole_cut_removes_it() {
    let (plan, _, room) = ops::draw_room(&Plan::new(), &[p(0, 0), p(11, 0), p(11, 1), p(0, 1)], Style(0), 0).unwrap();
    let shape = [p(-1, -1), p(12, -1), p(12, 2), p(11, 2), p(11, 1), p(0, 0), p(10, 1), p(10, 2), p(-1, 2)];
    let e = ops::cut(&plan, room, &shape, Style(0)).unwrap_err();
    assert!(matches!(e, BattleError::Collapses { room: r } if r == room.0), "{e:?}");
    let (after, rep) = ops::cut(&plan, room, &[p(-1, -1), p(12, -1), p(12, 2), p(-1, 2)], Style(0)).unwrap();
    assert!(after.room_region(room).unwrap().is_empty() && rep.rooms_gone.contains(&room), "a cut over all of it removes it");
}

/// A cut whose remainder has corners between grid points keeps that remainder's ground in mind (review of #881,
/// round 4): the shape leaves the rectangle (0, 0)–(10, 10) only the triangle (0, 0), (1/3, 0), (0, 1/4), which a
/// rounded difference loses. The room is not removed: the cut is refused, or a room keeps ground there.
#[test]
fn a_cut_leaving_a_remainder_with_fractional_corners_does_not_remove_its_room() {
    let (plan, _, room) = ops::draw_room(&Plan::new(), &[p(0, 0), p(10, 0), p(10, 10), p(0, 10)], Style(0), 0).unwrap();
    let shape = [p(-1, 1), p(3, -2), p(12, -2), p(12, 12), p(-1, 12)];
    match ops::cut(&plan, room, &shape, Style(0)) {
        Err(e) => assert!(matches!(e, BattleError::Collapses { room: r } if r == room.0), "{e:?}"),
        Ok((after, rep)) => assert!(!rep.rooms_gone.contains(&room) && !after.room_region(room).unwrap().is_empty(), "{rep:?}"),
    }
}

/// Coordinates at the edge of the plane are refused, not overflowed (review finding 2).
#[test]
fn coordinates_past_the_edge_are_refused_without_overflow() {
    let max = fantasymapcraft_battle::MAX_COORD;
    for bad in [p(i64::MIN, 0), p(0, i64::MIN), p(i64::MAX, 0), p(max + 1, 0), p(0, -max - 1)] {
        assert!(matches!(ops::draw_wall(&Plan::new(), &[bad, p(0, 0)], Style(0)), Err(BattleError::Coordinate { .. })), "{bad:?}");
        assert!(matches!(ops::draw_room(&Plan::new(), &[bad, p(0, 0), p(10, 10)], Style(0), 0), Err(BattleError::Coordinate { .. })));
    }
    let (plan, _) = ops::draw_wall(&Plan::new(), &[p(-max, -max), p(max, max)], Style(0)).unwrap();
    assert!(matches!(ops::move_vertex(&plan, p(max, max), p(i64::MIN, 0)), Err(BattleError::Coordinate { .. })));
}

/// A wall whose corner is moved through another wall keeps its opening at the same offset from its start, on
/// whichever part now holds that offset (review finding 3).
#[test]
fn an_opening_on_a_wall_moved_through_another_keeps_its_offset() {
    let (plan, _) = ops::draw_wall(&Plan::new(), &[p(0, 0), p(100, 0)], Style(1)).unwrap();
    let wall: WallId = *plan.walls().keys().next().unwrap();
    let (plan, placed) = ops::place_opening(&plan, wall, 80, 4, OpeningKind::Door).unwrap();
    let door = placed.placed.unwrap();
    let (plan, _) = ops::draw_wall(&plan, &[p(50, 10), p(50, 30)], Style(2)).unwrap();
    let (after, rep) = ops::move_vertex(&plan, p(100, 0), p(100, 40)).unwrap();
    assert!(!rep.split.is_empty(), "the moved wall is split where it crosses: {rep:?}");
    let o = after.openings()[&door];
    let host = after.walls()[&o.host];
    // Its middle, 82 along the wall from (0, 0) towards (100, 40).
    let f = (o.at as f64 + 2.0) / length(host.a, host.b) as f64;
    let (mx, my) = (host.a.x as f64 + (host.b.x - host.a.x) as f64 * f, host.a.y as f64 + (host.b.y - host.a.y) as f64 * f);
    let along = (mx * 100.0 + my * 40.0) / (100.0f64 * 100.0 + 40.0 * 40.0).sqrt();
    assert!((along - 82.0).abs() <= 1.5, "its middle is {along} along the wall, not 82: {o:?} on {host:?}");
    assert!(!rep.said.contains(&Said::OpeningClamped { opening: door }), "it fits where it was: {rep:?}");
}

/// A room with a hole split in two: the part with more ground keeps the id, counting the hole out (review
/// finding 4).
#[test]
fn a_split_room_with_a_hole_keeps_its_id_on_the_part_with_more_ground() {
    let (plan, _, room) = ops::draw_room(&Plan::new(), &rect(0, 0, 20, 10), Style(0), 0).unwrap();
    let (plan, _) = ops::cut(&plan, room, &rect(1, 1, 11, 9), Style(0)).unwrap();
    let (after, _) = ops::split(&plan, room, &[cell(12, -1), cell(12, 11)], Style(0)).unwrap();
    let other = *after.rooms().keys().find(|&&r| r != room).unwrap();
    let ground = |r| after.room_region(r).unwrap().twice_area();
    assert!(ground(room) > ground(other), "kept {} against {}", ground(room), ground(other));
    assert!(after.room_region(room).unwrap().bounds().unwrap().min().x >= 12 * SUB, "the right part keeps the id");
    independent(&after);
}
