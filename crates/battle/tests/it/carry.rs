//! Rooms moved, stretched and copied (D334): each keeps what it had, whatever it shared, and the plan stays one that holds.

use fantasymapcraft_battle::carry::{How, To, carry, put};
use fantasymapcraft_battle::{BattleError, Gone, OpeningKind, OpeningState, Plan, RoomId, SUB, Said, Style, WallId, ops};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use crate::support::{Rng, cell, fixture, independent, random_op, rect};

const MOVE: How = How { copy: false, inside: true };
const COPY: How = How { copy: true, inside: true };

fn by(x: i64, y: i64) -> To {
    To::By(cell(x, y))
}

fn room(plan: &Plan, points: &[GridPoint]) -> (Plan, RoomId) {
    let (plan, _, id) = ops::draw_room(plan, points, Style(1), 7).unwrap();
    (plan, id)
}

/// The box round `room`, in cells.
fn cells(plan: &Plan, room: RoomId) -> [i64; 4] {
    let b = plan.room_region(room).unwrap().bounds().unwrap();
    [b.min().x, b.min().y, b.max().x, b.max().y].map(|v| v / SUB)
}

fn wall_between(plan: &Plan, a: Option<RoomId>, b: Option<RoomId>) -> Vec<WallId> {
    plan.walls().iter().filter(|(_, w)| (w.left, w.right) == (a, b) || (w.left, w.right) == (b, a)).map(|(&id, _)| id).collect()
}

/// Where each opening beside `room` stands: its middle, in sub-cells, and its kind.
fn doors(plan: &Plan, room: RoomId) -> Vec<(i64, i64, OpeningKind)> {
    let mut all: Vec<_> = plan
        .openings()
        .values()
        .filter_map(|o| {
            let w = plan.walls()[&o.host];
            let len = fantasymapcraft_battle::grid::length(w.a, w.b);
            let mid = |a: i64, b: i64| a + (b - a) * (2 * o.at + o.width) / (2 * len);
            [w.left, w.right].contains(&Some(room)).then(|| (mid(w.a.x, w.b.x), mid(w.a.y, w.b.y), o.kind))
        })
        .collect();
    all.sort_by_key(|d| (d.0, d.1));
    all
}

/// Whether every corner of `a` lies on the edge of `b`, but for the part of a sub-cell a slanted wall bends by where another now ends on it.
fn lies_on(a: &MultiPolygon, b: &MultiPolygon) -> bool {
    let near = |p: GridPoint, (q, r): (GridPoint, GridPoint)| {
        let [px, py, qx, qy, rx, ry] = [p.x, p.y, q.x, q.y, r.x, r.y].map(|v| v as f64);
        let (dx, dy) = (rx - qx, ry - qy);
        let t = (((px - qx) * dx + (py - qy) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let (x, y) = (qx + t * dx - px, qy + t * dy - py);
        x * x + y * y < 1.5 * 1.5
    };
    a.rings().flat_map(|r| r.points()).all(|&p| b.rings().flat_map(|r| r.edges()).any(|e| near(p, e)))
}

/// Two rooms with a door between them, and one of the second's own.
fn pair() -> (Plan, RoomId, RoomId) {
    let (plan, a) = room(&Plan::new(), &rect(0, 0, 4, 4));
    let (plan, b) = room(&plan, &rect(4, 0, 9, 4));
    let shared = wall_between(&plan, Some(a), Some(b))[0];
    let plan = ops::place_opening(&plan, shared, SUB, SUB, OpeningKind::Door).unwrap().0;
    let own = *wall_between(&plan, Some(b), None).iter().max().unwrap();
    (ops::place_opening(&plan, own, 0, SUB, OpeningKind::Window).unwrap().0, a, b)
}

#[test]
fn rooms_pulled_apart_keep_a_door_each_and_are_as_they_were_when_put_back() {
    let (plan, a, b) = pair();
    let (before_a, before_b) = (doors(&plan, a), doors(&plan, b));
    let (apart, rep, _) = carry(&plan, &[b], by(3, 2), MOVE).unwrap();
    independent(&apart);
    assert!(rep.said.is_empty(), "{:?}", rep.said);
    assert_eq!((cells(&apart, a), cells(&apart, b)), ([0, 0, 4, 4], [7, 2, 12, 6]));
    // The room that stays has its wall and door under their ids; the other has a door like it where it now is.
    assert_eq!(doors(&apart, a), before_a);
    assert!(plan.openings().iter().all(|(id, o)| apart.openings().get(id).is_some_and(|n| n.host == o.host)), "both openings keep their ids and walls");
    assert_eq!(doors(&apart, b), before_b.iter().map(|&(x, y, k)| (x + 3 * SUB, y + 2 * SUB, k)).collect::<Vec<_>>());
    assert!(wall_between(&apart, Some(a), Some(b)).is_empty());

    let (back, rep, _) = carry(&apart, &[b], by(-3, -2), MOVE).unwrap();
    independent(&back);
    assert!(rep.said.is_empty(), "the two doors are one again: {:?}", rep.said);
    assert_eq!((doors(&back, a), doors(&back, b), back.walls().len()), (before_a, before_b, plan.walls().len()));
    assert_eq!(back.openings().keys().collect::<Vec<_>>(), plan.openings().keys().collect::<Vec<_>>());
}

/// Against another room the walls are one, with the openings of both; where two would stand in one place the one there stays, said.
#[test]
fn a_room_put_against_another_shares_its_wall_with_the_openings_of_both() {
    let (plan, a) = room(&Plan::new(), &rect(0, 0, 4, 6));
    let (plan, b) = room(&plan, &rect(8, 0, 12, 6));
    let side = |plan: &Plan, r, x: i64| {
        *wall_between(plan, Some(r), None).iter().find(|id| plan.walls()[id].a.x == x * SUB && plan.walls()[id].b.x == x * SUB).unwrap()
    };
    let open = |plan: &Plan, wall, y: i64, kind| {
        let w = plan.walls()[&wall];
        let at = if w.a.y < w.b.y { y * SUB } else { 5 * SUB - y * SUB };
        ops::place_opening(plan, wall, at, SUB, kind).unwrap().0
    };
    let (east, west) = (side(&plan, a, 4), side(&plan, b, 8));
    let plan = open(&plan, east, 1, OpeningKind::Door);
    let apart = open(&open(&plan, west, 4, OpeningKind::Arch), west, 1, OpeningKind::Window);
    let (joined, rep, _) = carry(&apart, &[b], by(-4, 0), MOVE).unwrap();
    independent(&joined);
    assert_eq!(wall_between(&joined, Some(a), Some(b)), [east], "the wall that was there");
    let kinds: Vec<OpeningKind> = doors(&joined, a).iter().map(|d| d.2).collect();
    assert_eq!(kinds, [OpeningKind::Door, OpeningKind::Arch], "the window was where the door is");
    assert!(matches!(rep.said[..], [Said::OpeningGone { why: Gone::InTheWay, .. }]), "{:?}", rep.said);
}

#[test]
fn a_room_is_not_carried_onto_another_and_one_inside_it_goes_along() {
    let (plan, _, b) = pair();
    assert_eq!(carry(&plan, &[b], by(-1, 0), MOVE).unwrap_err(), BattleError::Overlap);
    assert_eq!(carry(&plan, &[b], by(0, 0), MOVE).unwrap_err(), BattleError::Unchanged);
    // A cell in the middle of a hall, and a freestanding wall in the hall.
    let (hall, outer) = room(&Plan::new(), &rect(0, 0, 9, 9));
    let hall = ops::cut(&hall, outer, &rect(3, 3, 6, 6), Style(1)).unwrap().0;
    let (hall, inner) = room(&hall, &rect(3, 3, 6, 6));
    let hall = ops::draw_wall(&hall, &[cell(1, 1), cell(1, 7)], Style(2)).unwrap().0;
    let free = *hall.walls().iter().find(|(_, w)| w.free).unwrap().0;
    let (moved, _, now) = carry(&hall, &[outer], by(20, 0), MOVE).unwrap();
    independent(&moved);
    assert_eq!((cells(&moved, outer), cells(&moved, inner)), ([20, 0, 29, 9], [23, 3, 26, 6]));
    assert_eq!((moved.walls()[&free].a.x, now.len(), moved.walls().len()), (21 * SUB, 2, hall.walls().len()));
    // Left behind, the cell is in the way of nothing, and the hall keeps a hole as large.
    let (alone, ..) = carry(&hall, &[outer], by(20, 0), How { inside: false, ..MOVE }).unwrap();
    independent(&alone);
    assert_eq!((cells(&alone, inner), alone.walls()[&free].a.x), ([3, 3, 6, 6], SUB));
}

/// A side of a room taken elsewhere: an L keeps its shape, a wall shared on another side stays shared, a door stays where it was as far
/// as its wall lets it, and one the neighbour has stays the neighbour's.
#[test]
fn a_stretched_room_moves_the_walls_of_that_side_alone() {
    let l = [cell(0, 0), cell(6, 0), cell(6, 3), cell(3, 3), cell(3, 6), cell(0, 6)];
    let (plan, r) = room(&Plan::new(), &l);
    let (plan, north) = room(&plan, &rect(0, -3, 3, 0));
    let shared = wall_between(&plan, Some(r), Some(north));
    let box_of = |x0, y0, x1, y1| To::Box(GridRect::new(cell(x0, y0), cell(x1, y1)));
    let (wide, rep, _) = carry(&plan, &[r], box_of(0, 0, 9, 6), MOVE).unwrap();
    independent(&wide);
    assert_eq!((cells(&wide, r), wall_between(&wide, Some(r), Some(north))), ([0, 0, 9, 6], shared), "{rep:?}");
    let points = wide.room_region(r).unwrap().polygons()[0].outer().points().to_vec();
    assert!(points.contains(&cell(3, 3)) && points.contains(&cell(9, 3)) && !points.contains(&cell(6, 3)), "{points:?}");
    // Past its own inner corner it would fold.
    assert!(carry(&plan, &[r], box_of(0, 0, 2, 6), MOVE).is_err());

    // A door on a wall that gets longer at its start, and one too far along a wall that gets shorter.
    let (plan, a, b) = pair();
    let was = doors(&plan, a);
    let (taller, ..) = carry(&plan, &[b], box_of(4, -2, 9, 4), MOVE).unwrap();
    independent(&taller);
    assert_eq!(doors(&taller, a), was);
    assert!(was.iter().all(|d| doors(&taller, b).contains(d)), "the door between them is still one: {:?}", doors(&taller, b));
    assert_eq!(taller.openings().len(), plan.openings().len());
    // Any other shape is drawn larger as a whole.
    let (diamond, d) = room(&Plan::new(), &[cell(2, 0), cell(4, 2), cell(2, 4), cell(0, 2)]);
    let (large, ..) = carry(&diamond, &[d], box_of(0, 0, 8, 8), MOVE).unwrap();
    assert_eq!(large.room_region(d).unwrap().twice_area(), 4 * diamond.room_region(d).unwrap().twice_area());
}

#[test]
fn a_copy_is_another_room_with_all_the_first_has() {
    let (plan, a, b) = pair();
    let (both, rep, now) = carry(&plan, &[a, b], by(0, 5), COPY).unwrap();
    independent(&both);
    assert!(plan.walls().iter().all(|(id, w)| both.walls()[id] == *w) && plan.openings().iter().all(|(id, o)| both.openings()[id] == *o));
    let [(_, a2), (_, b2)] = now[..] else { panic!("{now:?}") };
    assert_eq!((rep.rooms_new.len(), both.rooms()[&b2].floor, both.walls().len()), (2, 7, 2 * plan.walls().len()));
    for (r, r2) in [(a, a2), (b, b2)] {
        assert_eq!(doors(&both, r2), doors(&plan, r).iter().map(|&(x, y, k)| (x, y + 5 * SUB, k)).collect::<Vec<_>>());
    }
    assert_eq!(wall_between(&both, Some(a2), Some(b2)).len(), 1, "they share a wall as the two do");
}

/// Rooms of another plan come with all they have, against a wall that is there as rooms do that are moved.
#[test]
fn rooms_of_another_plan_are_put_in_whole() {
    let (from, a, _) = pair();
    let (plan, there) = room(&Plan::new(), &rect(-20, 0, -10, 6));
    let (both, rep, now) = put(&plan, &from, GridPoint::new(0, 0)).unwrap();
    independent(&both);
    assert_eq!((both.rooms().len(), rep.rooms_new.len(), both.openings().len()), (3, 2, from.openings().len()));
    let a2 = now.iter().find(|(r, _)| *r == a).unwrap().1;
    assert_eq!(doors(&both, a2), doors(&from, a));
    assert_eq!(cells(&both, there), cells(&plan, there));
    assert_eq!(put(&both, &from, GridPoint::new(0, 0)).unwrap_err(), BattleError::Overlap);
}

/// A door laid on one that is just like it is it; one that differs, if only in that it is locked, goes and is said.
#[test]
fn a_door_laid_on_another_in_another_state_is_said() {
    let (plan, a, b) = pair();
    let (apart, ..) = carry(&plan, &[b], by(3, 0), MOVE).unwrap();
    let door = |plan: &Plan| {
        *plan
            .openings()
            .iter()
            .find(|(_, o)| o.kind == OpeningKind::Door && [plan.walls()[&o.host].left, plan.walls()[&o.host].right].contains(&Some(b)))
            .unwrap()
            .0
    };
    let gone = |plan: &Plan| {
        let (_, rep, _) = carry(plan, &[b], by(-3, 0), MOVE).unwrap();
        rep.said.iter().filter(|s| matches!(s, Said::OpeningGone { why: Gone::InTheWay, .. })).count()
    };
    assert_eq!(gone(&apart), 0);
    let (locked, _) = ops::set_opening_state(&apart, door(&apart), OpeningState::Locked).unwrap();
    assert_eq!(gone(&locked), 1);
    assert!(plan.rooms().contains_key(&a));
}

/// Among all the other operations, at any place on the grid: every plan holds, nothing of the rooms left alone changes, and what is
/// refused changes nothing.
#[test]
fn whatever_is_carried_among_other_edits_every_plan_holds() {
    let mut done = [0; 3];
    for seed in 0..6 {
        let mut rng = Rng::new(0xCA44 + seed);
        let mut plan = fixture(seed);
        for step in 0..60 {
            if let (_, _, Ok((next, _))) = random_op(&plan, &mut rng) {
                plan = next;
            }
            let rooms: Vec<RoomId> = plan.rooms().keys().copied().collect();
            let Some(first) = rng.pick(&rooms) else { continue };
            let mut some = vec![first];
            some.extend(rng.pick(&rooms).filter(|r| *r != first && step % 3 == 0));
            let kind = (step % 3) as usize;
            let b = plan.room_region(first).unwrap().bounds().unwrap();
            let far = |rng: &mut Rng| GridPoint::new(rng.range(-30 * SUB, 30 * SUB), rng.range(-30 * SUB, 30 * SUB));
            let (to, how) = match kind {
                0 => (To::By(far(&mut rng)), MOVE),
                1 => {
                    some.truncate(1);
                    let to = GridPoint::new(b.max().x + rng.range(-SUB, 3 * SUB), b.max().y + rng.range(-SUB, 3 * SUB));
                    if to.x <= b.min().x || to.y <= b.min().y {
                        continue;
                    }
                    (To::Box(GridRect::new(b.min(), to)), How { inside: false, ..MOVE })
                }
                _ => (To::By(far(&mut rng)), COPY),
            };
            let Ok((next, rep, now)) = carry(&plan, &some, to, how) else { continue };
            independent(&next);
            next.check().unwrap();
            assert_eq!(rep.stray_crossings, 0);
            for (&r, _) in plan.rooms().iter().filter(|(r, _)| !now.iter().any(|(c, _)| c == *r)) {
                let (is, was) = (next.room_region(r).unwrap(), plan.room_region(r).unwrap());
                assert!(lies_on(&is, &was) && lies_on(&was, &is), "{r:?} was left alone: {was:?} {is:?}");
            }
            done[kind] += 1;
            // A plan grown by its copies would be all this test does.
            if next.rooms().len() < 30 {
                plan = next;
            }
        }
    }
    assert!(done.iter().all(|&n| n > 20), "{done:?}");
}
