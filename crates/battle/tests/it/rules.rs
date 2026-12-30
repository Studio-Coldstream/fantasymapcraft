//! HP-10's rules on small plans: test 2 (host removal and undo), and the cases the corpus reaches only by chance.

use fantasymapcraft_battle::grid::length;
use fantasymapcraft_battle::ops;
use fantasymapcraft_battle::{Gone, OpeningKind, Plan, RoomId, SUB, Said, Side, Style, WallId};
use fantasymapcraft_geom::GridPoint;

use crate::support::{cell, independent, rect};

/// Two 4-cell rooms side by side, the left one drawn first.
fn pair() -> (Plan, RoomId, RoomId) {
    let (plan, _, a) = ops::draw_room(&Plan::new(), &rect(0, 0, 4, 4), Style(1), 0).unwrap();
    let (plan, _, b) = ops::draw_room(&plan, &rect(4, 0, 8, 4), Style(2), 1).unwrap();
    (plan, a, b)
}

fn shared(plan: &Plan) -> WallId {
    *plan.walls().iter().find(|(_, w)| w.left.is_some() && w.right.is_some()).unwrap().0
}

/// HP-10 rule 3.2: rooms that touch share one wall there, naming both; the shared wall keeps the first room's id.
#[test]
fn rooms_that_touch_share_one_wall_naming_both() {
    let (plan, a, b) = pair();
    let both: Vec<_> = plan.walls().values().filter(|w| w.left.is_some() && w.right.is_some()).collect();
    assert_eq!(both.len(), 1);
    assert!([both[0].left, both[0].right].contains(&Some(a)) && [both[0].left, both[0].right].contains(&Some(b)));
    independent(&plan);
    // Partly touching (edge case 1): only the shared part is one wall; the rest of the long wall is its own.
    let (plan, rep, _) = ops::draw_room(&plan, &rect(8, 2, 12, 6), Style(3), 2).unwrap();
    assert_eq!(rep.split.len(), 1, "the long wall is split where the new room's wall ends: {rep:?}");
    independent(&plan);
}

/// HP-10 §5 test 2: a door on the wall between two rooms goes with a merge, said, and undo (the plan before)
/// has it again, on the same wall with the same id.
#[test]
fn a_door_on_a_shared_wall_goes_with_a_merge_said_and_comes_back_with_undo() {
    let (plan, a, b) = pair();
    let wall = shared(&plan);
    let (plan, placed) = ops::place_opening(&plan, wall, SUB, SUB, OpeningKind::Door).unwrap();
    let door = placed.placed.unwrap();
    let before = plan.clone();
    let (merged, rep) = ops::merge(&plan, a, b, None).unwrap();
    assert!(!merged.openings().contains_key(&door) && !merged.walls().contains_key(&wall));
    assert!(rep.said.contains(&Said::OpeningGone { opening: door, why: Gone::HostRemoved }), "{rep:?}");
    assert_eq!(merged.rooms().len(), 1);
    assert!(merged.rooms().contains_key(&a.min(b)));
    // Undo is the plan before, untouched by the merge.
    assert_eq!(plan, before);
    assert_eq!(plan.openings()[&door].host, wall);
    // And the merge is the same each time.
    assert_eq!(ops::merge(&plan, a, b, None).unwrap().0, merged);
}

/// Edge case 8: deleting one of two rooms keeps the shared wall and its door, bounding the other room.
#[test]
fn deleting_a_room_keeps_a_shared_wall_and_its_door() {
    let (plan, a, b) = pair();
    let wall = shared(&plan);
    let (plan, placed) = ops::place_opening(&plan, wall, SUB, SUB, OpeningKind::Door).unwrap();
    let (after, rep) = ops::delete_room(&plan, b).unwrap();
    assert!(after.walls().contains_key(&wall) && after.openings().contains_key(&placed.placed.unwrap()), "{rep:?}");
    assert!(after.rooms().contains_key(&a) && !after.rooms().contains_key(&b));
    assert!(after.walls().len() < plan.walls().len());
}

/// Decision D-f (proposal): a freestanding wall across a room leaves it one room, and stays when the room goes.
#[test]
fn a_freestanding_wall_across_a_room_splits_nothing() {
    let (plan, _, a) = ops::draw_room(&Plan::new(), &rect(0, 0, 6, 6), Style(0), 0).unwrap();
    let (plan, _) = ops::draw_wall(&plan, &[cell(-1, 3), cell(7, 3)], Style(5)).unwrap();
    assert_eq!(plan.rooms().len(), 1);
    assert_eq!(plan.room_region(a).unwrap().twice_area(), plan.room_region(a).unwrap().twice_area());
    let whole = 2 * (6 * SUB as i128) * (6 * SUB as i128);
    assert_eq!(plan.room_region(a).unwrap().twice_area(), whole, "the room keeps all its ground");
    let (gone, _) = ops::delete_room(&plan, a).unwrap();
    assert!(gone.walls().values().all(|w| w.free) && !gone.walls().is_empty());
}

/// HP-10 rule 3.7 and edge case 6: cutting a band across a room leaves two rooms; the larger part keeps the id
/// and the cut's walls are new.
#[test]
fn a_cut_across_a_room_leaves_two_rooms_the_larger_keeping_its_id() {
    let (plan, _, a) = ops::draw_room(&Plan::new(), &rect(0, 0, 10, 4), Style(0), 0).unwrap();
    let (after, rep) = ops::cut(&plan, a, &rect(3, -1, 4, 5), Style(9)).unwrap();
    assert_eq!(after.rooms().len(), 2);
    let other = *after.rooms().keys().find(|&&r| r != a).unwrap();
    assert!(after.room_region(a).unwrap().twice_area() > after.room_region(other).unwrap().twice_area());
    assert!(rep.rooms_new.contains(&other));
    assert!(after.walls().values().any(|w| w.style == Style(9)), "the cut's walls are there");
}

/// A split along a line gives two rooms whose ground adds up to the room's.
#[test]
fn a_split_divides_a_room_and_keeps_its_ground() {
    let (plan, _, a) = ops::draw_room(&Plan::new(), &rect(0, 0, 6, 4), Style(0), 0).unwrap();
    let whole = plan.room_region(a).unwrap().twice_area();
    let (after, rep) = ops::split(&plan, a, &[GridPoint::new(-SUB, -SUB), GridPoint::new(7 * SUB, 5 * SUB + 3)], Style(4)).unwrap();
    assert_eq!(after.rooms().len(), 2);
    let sum: i128 = after.rooms().keys().map(|&r| after.room_region(r).unwrap().twice_area()).sum();
    assert_eq!(sum, whole);
    assert_eq!(rep.rooms_new.len(), 1);
    // A line that does not cross the room changes nothing.
    assert!(ops::split(&plan, a, &[cell(10, 0), cell(10, 4)], Style(4)).is_err());
}

/// HP-10 rule 3.3: a wall crossed by another is split, the part at its start keeping the id and every part the
/// style; walls in line that come to meet alone (the wall between two merged rooms gone) join, keeping the lower
/// id, but only when their styles agree, so styles stay on their walls.
#[test]
fn walls_split_and_join_by_the_id_rules_and_keep_their_styles() {
    let (plan, _, _) = ops::draw_room(&Plan::new(), &rect(0, 0, 6, 4), Style(0), 0).unwrap();
    let ids: Vec<WallId> = plan.walls().keys().copied().collect();
    let (plan, _) = ops::restyle(&plan, ids[0], Style(7)).unwrap();
    let (crossed, rep) = ops::draw_wall(&plan, &[cell(3, -2), cell(3, 6)], Style(1)).unwrap();
    assert!(rep.split.iter().any(|&(p, _)| p == ids[0]), "{rep:?}");
    for &(p, c) in &rep.split {
        if let Some(old) = plan.walls().get(&p) {
            assert_eq!(crossed.walls()[&c].style, old.style);
            assert_eq!(crossed.walls()[&p].a, old.a, "the part at the start keeps the id");
        }
    }
    for same in [true, false] {
        // The two rooms' top walls, in line: the second room's (style 2) given the first's style (1), or not.
        let (plan, a, b) = pair();
        let top = |p: &Plan| -> Vec<WallId> { p.walls().iter().filter(|(_, w)| w.a.y == 4 * SUB && w.b.y == 4 * SUB).map(|(&id, _)| id).collect() };
        let tops = top(&plan);
        assert_eq!(tops.len(), 2);
        let plan = if same { ops::restyle(&plan, tops[1], Style(1)).unwrap().0 } else { plan };
        let (merged, rep) = ops::merge(&plan, a, b, None).unwrap();
        if same {
            assert_eq!(top(&merged), vec![tops[0].min(tops[1])], "{rep:?}");
            assert!(rep.joined.contains(&(tops[0].min(tops[1]), tops[0].max(tops[1]))));
        } else {
            assert_eq!(top(&merged), tops, "walls of two styles stay two");
            for id in tops {
                assert_eq!(merged.walls()[&id].style, plan.walls()[&id].style);
            }
        }
    }
}

/// HP-10 rule 3.4 and edge case 7: a door on a wall turned by a moved corner keeps its offset from the wall's
/// start, moved back onto the wall if it would stick out, said; on a wall shorter than it is wide it goes, said.
#[test]
fn a_door_on_a_shortened_wall_is_clamped_or_goes_said() {
    let (plan, _, _) = ops::draw_room(&Plan::new(), &rect(0, 0, 4, 4), Style(0), 0).unwrap();
    let (&bottom, _) = plan.walls().iter().find(|(_, w)| w.a == cell(0, 0) && w.b == cell(4, 0)).unwrap();
    let (plan, placed) = ops::place_opening(&plan, bottom, 3 * SUB, SUB, OpeningKind::Door).unwrap();
    let door = placed.placed.unwrap();
    let (shorter, rep) = ops::move_vertex(&plan, cell(4, 0), cell(2, 1)).unwrap();
    let o = shorter.openings()[&door];
    let host = shorter.walls()[&o.host];
    assert_eq!(o.host, bottom);
    assert!(o.at < 3 * SUB && o.at + o.width == length(host.a, host.b), "pushed back to the wall's end: {o:?}");
    assert!(rep.said.contains(&Said::OpeningClamped { opening: door }), "{rep:?}");
    let (stub, rep) = ops::move_vertex(&plan, cell(4, 0), GridPoint::new(SUB / 2, 3)).unwrap();
    assert!(!stub.openings().contains_key(&door));
    assert!(rep.said.contains(&Said::OpeningGone { opening: door, why: Gone::TooShort }), "{rep:?}");
}

/// A room may not be drawn over another's ground, and a corner may not be moved to fold a room.
#[test]
fn overlapping_and_folding_are_refused_and_change_nothing() {
    let (plan, _, _) = pair();
    assert!(ops::draw_room(&plan, &rect(2, 2, 6, 6), Style(0), 0).is_err());
    assert!(ops::draw_room(&plan, &rect(1, 1, 2, 2), Style(0), 0).is_err(), "inside another room");
    assert!(ops::draw_room(&plan, &rect(-1, -1, 9, 5), Style(0), 0).is_err(), "round the others");
    // The top-left corner pulled across the room's far wall.
    assert!(ops::move_vertex(&plan, cell(0, 4), cell(6, -2)).is_err());
    // A diagonal room beside them, crossing nothing, is fine.
    let diamond = [GridPoint::new(12 * SUB, 2 * SUB), GridPoint::new(10 * SUB + 3, 4 * SUB), GridPoint::new(9 * SUB, 2 * SUB - 5), GridPoint::new(10 * SUB, 0)];
    let (plan, _, _) = ops::draw_room(&plan, &diamond, Style(0), 0).unwrap();
    independent(&plan);
}

/// R7 B2: a wall changes its style or whether it blocks alone; a room its floor, its walls all round, or both, its
/// neighbour's other walls as they were; walls in line that are then alike join; nothing changed is refused.
#[test]
fn a_wall_changes_alone_and_a_room_changes_its_floor_and_every_wall_round_it() {
    let (plan, a, b) = pair();
    let round = |p: &Plan, room| -> Vec<WallId> { p.walls().iter().filter(|(_, w)| [w.left, w.right].contains(&Some(room))).map(|(&id, _)| id).collect() };
    let one = round(&plan, a)[0];
    let (alone, rep) = ops::change_wall(&plan, one, Some(Style(9)), Some(false)).unwrap();
    assert_eq!(rep.restyled, [one]);
    for (id, w) in alone.walls() {
        let was = plan.walls()[id];
        assert_eq!((w.style, w.blocks), if *id == one { (Style(9), false) } else { (was.style, was.blocks) });
    }
    let (changed, _) = ops::change_room(&plan, a, Some(7), Some(Style(9))).unwrap();
    assert_eq!(changed.rooms()[&a].floor, 7);
    assert_eq!(changed.rooms()[&b], plan.rooms()[&b]);
    assert!(round(&changed, a).iter().all(|id| changed.walls()[id].style == Style(9)));
    let others: Vec<WallId> = round(&plan, b).into_iter().filter(|id| !round(&plan, a).contains(id)).collect();
    assert!(!others.is_empty() && others.iter().all(|id| changed.walls()[id] == plan.walls()[id]));
    assert!(ops::change_room(&changed, a, Some(7), Some(Style(9))).is_err());
    assert!(ops::change_wall(&alone, one, Some(Style(9)), Some(false)).is_err());
    assert!(ops::change_room(&plan, fantasymapcraft_battle::RoomId(99), Some(7), None).is_err());

    // Two freestanding walls end to end become one once they are alike.
    let (line, _) = ops::draw_wall(&Plan::new(), &[cell(0, 0), cell(4, 0)], Style(1)).unwrap();
    let only = *line.walls().keys().next().unwrap();
    let (longer, rep) = ops::draw_wall(&line, &[cell(4, 0), cell(8, 0)], Style(2)).unwrap();
    let (joined, done) = ops::restyle(&longer, rep.added[0], Style(1)).unwrap();
    assert_eq!((longer.walls().len(), joined.walls().keys().copied().collect::<Vec<_>>()), (2, vec![only]));
    assert_eq!(done.joined, [(only, rep.added[0])]);
}

/// A door told which side to face faces it still when its wall becomes one with a wall that runs the other way.
#[test]
fn a_door_faces_the_side_chosen_when_its_wall_joins_one_that_runs_the_other_way() {
    let (plan, _) = ops::draw_wall(&Plan::new(), &[cell(4, 0), cell(0, 0)], Style(0)).unwrap();
    let (plan, rep) = ops::draw_wall(&plan, &[cell(6, 0), cell(10, 0)], Style(0)).unwrap();
    let (plan, rep) = ops::place_opening(&plan, rep.added[0], SUB, SUB, OpeningKind::Door).unwrap();
    let door = rep.placed.unwrap();
    // Whether it faces down the page, along +y: its wall's left when that runs along +x.
    let down = |plan: &Plan| {
        let o = plan.openings()[&door];
        let w = plan.walls()[&o.host];
        (o.facing(&w) == Side::Left) == (w.b.x > w.a.x)
    };
    for side in [Side::Left, Side::Right] {
        let (before, _) = ops::face_opening(&plan, door, side).unwrap();
        let (after, rep) = ops::draw_wall(&before, &[cell(4, 0), cell(6, 0)], Style(0)).unwrap();
        assert_ne!(after.openings()[&door].host, before.openings()[&door].host, "the walls became one: {rep:?}");
        assert_eq!(down(&after), down(&before), "{side:?}");
    }
}
