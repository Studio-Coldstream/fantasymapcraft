//! A plan as a Battle map stores it (R7 §3): every plan the operations make is stored and read back whole, and a
//! stored plan the operations could not have made is refused, saying so, without a panic.

use fantasymapcraft_battle::{BattleError, OpeningId, OpeningKind, OpeningState, Plan, Style, ops, stored};
use fantasymapcraft_geom::GridPoint;

use crate::support::{Rng, cell, fixture, random_op, rect};

/// Every state of a seeded run of operations is stored, read back as a plan `battle` takes, and stored again to
/// the same plan: what is stored is all a plan is.
#[test]
fn every_plan_the_operations_make_is_stored_and_read_back_whole() {
    for seed in [4, 5] {
        let mut plan = fixture(seed);
        let mut rng = Rng::new(seed);
        let mut read = 0;
        for _ in 0..200 {
            if let (_, _, Ok((next, _))) = random_op(&plan, &mut rng) {
                plan = next;
            }
            let first = stored::write(&plan, 16).unwrap();
            let back = stored::read(&first).unwrap_or_else(|e| panic!("seed {seed}: a plan the operations made is refused: {e:?}"));
            assert_eq!(stored::write(&back, 16).unwrap(), first, "seed {seed}: stored again, it differs");
            assert_eq!((back.walls().len(), back.rooms().len(), back.openings().len()), (plan.walls().len(), plan.rooms().len(), plan.openings().len()));
            read += 1;
        }
        assert!(read > 0);
    }
}

/// A named change to a stored plan.
type Case = (&'static str, Box<dyn Fn(&mut fantasymapcraft_doc::WallPlan)>);

/// A stored plan the operations could not have made is refused: walls that cross, overlap or end inside one another,
/// a corner off its wall's line, a room on two faces, an opening that sticks out of its wall. Each is refused alone,
/// from a plan that reads.
#[test]
fn stored_plans_the_operations_could_not_make_are_refused() {
    let (plan, _, _) = ops::draw_room(&Plan::new(), &rect(0, 0, 4, 4), Style(0), 0).unwrap();
    let (plan, _, _) = ops::draw_room(&plan, &rect(4, 0, 8, 4), Style(1), 1).unwrap();
    let (plan, _) = ops::draw_wall(&plan, &[cell(0, 6), cell(8, 6)], Style(0)).unwrap();
    let shared = plan.walls().iter().find(|(_, w)| w.left.is_some() && w.right.is_some()).map(|(id, _)| *id).unwrap();
    let (plan, _) = ops::place_opening(&plan, shared, 8, 16, OpeningKind::Door).unwrap();
    let good = stored::write(&plan, 16).unwrap();
    assert!(stored::read(&good).is_ok());
    let free = good.walls.iter().position(|w| w.free && w.left.is_none() && w.right.is_none()).unwrap();
    let cases: [Case; 6] = [
        (
            "a free wall across both rooms",
            Box::new(move |p| {
                let w = &mut p.walls[free];
                (w.a, w.b) = (cell(2, -2), cell(2, 8));
                w.support = [w.a, w.b];
            }),
        ),
        (
            "a free wall along a room's wall",
            Box::new(move |p| {
                let w = &mut p.walls[free];
                (w.a, w.b) = (cell(1, 0), cell(3, 0));
                w.support = [w.a, w.b];
            }),
        ),
        ("a corner off its line", Box::new(move |p| p.walls[free].b = GridPoint::new(8 * 16, 6 * 16 + 2))),
        (
            "a room on no face",
            Box::new(|p| {
                for w in &mut p.walls {
                    if w.right.is_some() && w.left.is_some() {
                        w.right = None;
                    }
                }
            }),
        ),
        ("an opening past its wall's end", Box::new(|p| p.openings[0].at = 60)),
        ("an opening as wide as anything doc takes", Box::new(|p| p.openings[0].width = 1 << 17)),
    ];
    for (what, change) in cases {
        let mut bad = good.clone();
        change(&mut bad);
        let e = stored::read(&bad).err().unwrap_or_else(|| panic!("{what}: read"));
        assert!(!matches!(e, BattleError::Unchanged), "{what}: {e:?}");
    }
}

/// Deleting a freestanding wall takes its openings, said; a wall of a room's outline is refused; an opening is
/// deleted alone; and setting an opening's state changes it alone, refused when it changes nothing.
#[test]
fn walls_and_openings_are_deleted_and_states_set_as_asked() {
    let (plan, _, room) = ops::draw_room(&Plan::new(), &rect(0, 0, 4, 4), Style(0), 0).unwrap();
    let (plan, rep) = ops::draw_wall(&plan, &[cell(0, 6), cell(8, 6)], Style(0)).unwrap();
    let free = rep.added[0];
    let bounding = plan.walls().iter().find(|(_, w)| w.left == Some(room)).map(|(id, _)| *id).unwrap();
    let (plan, rep) = ops::place_opening(&plan, free, 16, 16, OpeningKind::Window).unwrap();
    let window = rep.placed.unwrap();
    let (plan, rep) = ops::place_opening(&plan, bounding, 16, 16, OpeningKind::Door).unwrap();
    let door = rep.placed.unwrap();

    assert_eq!(ops::delete_wall(&plan, bounding).err(), Some(BattleError::BoundsRoom { wall: bounding.0, room: room.0 }));
    let (after, rep) = ops::delete_wall(&plan, free).unwrap();
    assert!(!after.walls().contains_key(&free) && !after.openings().contains_key(&window));
    assert!(rep.said.iter().any(|s| matches!(s, fantasymapcraft_battle::Said::OpeningGone { opening, .. } if *opening == window)));
    assert_eq!(after.openings().get(&door), plan.openings().get(&door), "the other opening stays as it was");
    assert!(matches!(ops::delete_wall(&after, free), Err(BattleError::Missing { .. })));

    let (after, _) = ops::delete_opening(&plan, door).unwrap();
    assert_eq!(after.walls(), plan.walls(), "its wall stays whole");
    assert!(!after.openings().contains_key(&door) && after.openings().contains_key(&window));
    assert!(matches!(ops::delete_opening(&after, door), Err(BattleError::Missing { .. })));

    let (after, _) = ops::set_opening_state(&plan, door, OpeningState::Locked).unwrap();
    assert_eq!(after.openings()[&door].state, OpeningState::Locked);
    assert_eq!(after.openings()[&window], plan.openings()[&window]);
    assert_eq!(ops::set_opening_state(&after, door, OpeningState::Locked).err(), Some(BattleError::Unchanged));
    assert!(matches!(ops::set_opening_state(&plan, OpeningId(99), OpeningState::Open), Err(BattleError::Missing { .. })));
}

/// A stored plan's next ids may be anything from 1 to `doc`'s largest (review of #883): read at the largest, every
/// edit that would make an id is refused (`Exhausted`), never wrapping or panicking, and edits that make none go on;
/// one below it, one more id is made and then the same refusal. Counters outside the range are refused on reading.
#[test]
fn a_plan_at_its_largest_ids_refuses_new_ones_and_reads_none_past_them() {
    use fantasymapcraft_doc::wall_plan::MAX_PLAN_ID;
    let (plan, _, room) = ops::draw_room(&Plan::new(), &rect(0, 0, 4, 4), Style(0), 0).unwrap();
    let good = stored::write(&plan, 16).unwrap();
    let wall = plan.walls().keys().next().copied().unwrap();
    let exhausted = |r: Result<_, BattleError>, what: &str| assert!(matches!(r, Err(BattleError::Exhausted { .. })), "{what}: {:?}", r.err());
    let mut at_max = good.clone();
    (at_max.next_wall, at_max.next_room, at_max.next_opening) = (MAX_PLAN_ID, MAX_PLAN_ID, MAX_PLAN_ID);
    let full = stored::read(&at_max).unwrap();
    exhausted(ops::place_opening(&full, wall, 0, 16, OpeningKind::Door).map(|_| ()), "a door");
    exhausted(ops::draw_room(&full, &rect(6, 0, 8, 2), Style(0), 0).map(|_| ()), "a room");
    exhausted(ops::draw_wall(&full, &[cell(0, 6), cell(4, 6)], Style(0)).map(|_| ()), "a wall");
    exhausted(ops::split(&full, room, &[cell(2, -1), cell(2, 5)], Style(0)).map(|_| ()), "a split");
    // Edits that make no id go on, and what they store reads back.
    let (moved, _) = ops::move_vertex(&full, cell(0, 0), cell(-1, 0)).unwrap();
    assert!(stored::read(&stored::write(&moved, 16).unwrap()).is_ok());
    // One below the largest: one more door, then none.
    let mut near = good.clone();
    near.next_opening = MAX_PLAN_ID - 1;
    let (one, _) = ops::place_opening(&stored::read(&near).unwrap(), wall, 0, 16, OpeningKind::Door).unwrap();
    let stored_one = stored::write(&one, 16).unwrap();
    assert_eq!(stored_one.next_opening, MAX_PLAN_ID);
    exhausted(ops::place_opening(&stored::read(&stored_one).unwrap(), wall, 16, 16, OpeningKind::Window).map(|_| ()), "a second door");
    for bad in [0, MAX_PLAN_ID + 1, u64::MAX] {
        let mut p = good.clone();
        p.next_opening = bad;
        assert!(stored::read(&p).is_err(), "a next id of {bad}");
        let mut p = good.clone();
        p.next_wall = bad;
        assert!(stored::read(&p).is_err(), "a next wall id of {bad}");
    }
}

/// Future drawings survive storage, walls split by a neighbour, and room copies/ID remapping.
#[test]
fn stored_package_drawings_survive_topology_and_carrying() {
    use fantasymapcraft_battle::carry::{self, How, To};
    use fantasymapcraft_doc::{PackItemRef, RefId};
    let item = PackItemRef { pack: RefId::new("tests.drawings").unwrap(), id: RefId::new("later").unwrap() };
    let (plan, _, room) = ops::draw_room(&Plan::new(), &rect(0, 0, 64, 64), Style(0), 0).unwrap();
    let mut saved = stored::write(&plan, 16).unwrap();
    for w in &mut saved.walls {
        w.drawn_as = Some(item.clone());
    }
    saved.rooms[0].drawn_as = Some(item.clone());
    let plan = stored::read(&saved).unwrap();
    assert_eq!(stored::write(&plan, 16).unwrap(), saved);
    let (neighbour, report, _) = ops::draw_room(&plan, &rect(64, 16, 96, 48), Style(0), 0).unwrap();
    let changed = stored::write(&neighbour, 16).unwrap();
    assert!(!report.split.is_empty());
    for (_, child) in report.split {
        if let Some(w) = changed.walls.iter().find(|w| w.id == child.0) {
            assert_eq!(w.drawn_as.as_ref(), Some(&item));
        }
    }
    let (copy, _, ids) = carry::carry(&plan, &[room], To::By(cell(192, 0)), How { copy: true, inside: false }).unwrap();
    let saved = stored::write(&copy, 16).unwrap();
    assert!(saved.walls.len() > plan.walls().len());
    assert!(saved.walls.iter().all(|w| w.drawn_as.as_ref() == Some(&item)));
    let copied = ids[0].1;
    assert_eq!(saved.rooms.iter().find(|r| r.id == copied.0).unwrap().drawn_as.as_ref(), Some(&item));
}

/// A floor or a material that is chosen takes the place of what a pack drew there, also where it is the one that stood beside it; what is not
/// chosen, and a wall that is only made to block or not, keeps its own.
#[test]
fn a_chosen_floor_or_material_takes_the_place_of_a_packs() {
    use fantasymapcraft_doc::{PackItemRef, RefId};
    let item = PackItemRef { pack: RefId::new("tests.drawings").unwrap(), id: RefId::new("later").unwrap() };
    let (plan, _, room) = ops::draw_room(&Plan::new(), &rect(0, 0, 64, 64), Style(0), 0).unwrap();
    let mut saved = stored::write(&plan, 16).unwrap();
    saved.walls.iter_mut().for_each(|w| w.drawn_as = Some(item.clone()));
    saved.rooms[0].drawn_as = Some(item);
    let plan = stored::read(&saved).unwrap();
    let drawn = |plan: &Plan| {
        let p = stored::write(plan, 16).unwrap();
        (p.rooms.iter().filter(|r| r.drawn_as.is_some()).count(), p.walls.iter().filter(|w| w.drawn_as.is_some()).count())
    };
    let (rooms, walls) = drawn(&plan);
    let wall = *plan.walls().keys().next().unwrap();
    let (floored, _) = ops::change_room(&plan, room, Some(0), None).unwrap();
    assert_eq!(drawn(&floored), (0, walls));
    let (walled, _) = ops::change_room(&plan, room, None, Some(Style(0))).unwrap();
    assert_eq!(drawn(&walled), (rooms, 0));
    let (one, _) = ops::restyle(&plan, wall, Style(0)).unwrap();
    assert_eq!(drawn(&one), (rooms, walls - 1));
    let (low, _) = ops::change_wall(&plan, wall, None, Some(false)).unwrap();
    assert_eq!(drawn(&low), (rooms, walls));
}

/// A room and a wall that are split keep what a pack draws there in every part; two rooms made one have what the larger one had; and a wall in line with
/// another joins it only where both are drawn alike.
#[test]
fn split_and_joined_rooms_and_walls_keep_what_a_pack_draws() {
    use fantasymapcraft_doc::{PackItemRef, RefId};
    let item = |id: &str| Some(PackItemRef { pack: RefId::new("tests.drawings").unwrap(), id: RefId::new(id).unwrap() });
    let (plan, _, room) = ops::draw_room(&Plan::new(), &rect(0, 0, 64, 64), Style(0), 0).unwrap();
    let mut saved = stored::write(&plan, 16).unwrap();
    saved.walls.iter_mut().for_each(|w| w.drawn_as = item("wall"));
    saved.rooms[0].drawn_as = item("floor");
    let (cut, report) = ops::split(&stored::read(&saved).unwrap(), room, &[cell(16, -1), cell(16, 65)], Style(0)).unwrap();
    let mut parts = stored::write(&cut, 16).unwrap();
    assert_eq!(parts.rooms.len(), 2);
    assert!(parts.rooms.iter().all(|r| r.drawn_as == item("floor")));
    let outer = parts.walls.iter().filter(|w| w.left.is_none() || w.right.is_none());
    assert!(!report.split.is_empty() && outer.clone().count() > saved.walls.len() && outer.clone().all(|w| w.drawn_as == item("wall")));

    // The room that kept its id is the larger one.
    parts.rooms.iter_mut().for_each(|r| r.drawn_as = item(if r.id == room.0 { "larger" } else { "smaller" }));
    let [a, b] = [0, 1].map(|i| fantasymapcraft_battle::RoomId(parts.rooms[i].id));
    let (one, _) = ops::merge(&stored::read(&parts).unwrap(), b, a, None).unwrap();
    assert_eq!(stored::write(&one, 16).unwrap().rooms.iter().map(|r| r.drawn_as.clone()).collect::<Vec<_>>(), [item("larger")]);

    let (first, _) = ops::draw_wall(&Plan::new(), &[cell(0, 0), cell(4, 0)], Style(0)).unwrap();
    let mut saved = stored::write(&first, 16).unwrap();
    saved.walls[0].drawn_as = item("wall");
    let both = |plan: &Plan| ops::draw_wall(plan, &[cell(4, 0), cell(8, 0)], Style(0)).unwrap().0.walls().len();
    assert_eq!((both(&stored::read(&saved).unwrap()), both(&first)), (2, 1));
}
