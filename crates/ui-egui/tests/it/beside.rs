//! What the canvas works out beside the frames takes its memory from the open map's session: the hit index's build (#344) and the
//! Biome brush's rough edge (#1002).

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::Pen;

use crate::biome::{biomes, land_and_brush};
use crate::{Machine, click, fill_triangle_by_clicks, new_world, press, until_committed, until_drawn, until_index};

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

/// Gives the Biome brush in hand a rough edge.
fn rough(h: &mut Harness<'_, Editor>) {
    h.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Roughness").focus();
    h.step();
    h.event(egui::Event::Text("60".to_owned()));
    press(h, Modifiers::NONE, Key::Enter);
}

/// A machine whose session has room for what `made` leaves of a map and what its canvas keeps on screen, and little more.
fn tight(made: impl Fn(&mut Harness<'static, Editor>)) -> Machine {
    let limits = fantasymapcraft_engine::MemoryLimits { history_cap: 64 << 10, ..Default::default() };
    let mut roomy = Machine::new();
    roomy.memory = limits;
    let mut h = roomy.editor();
    made(&mut h);
    until_drawn(&mut h);
    until_none_beside(&mut h);
    let a = h.state().session().memory();
    let on_screen = a.caches - h.state().canvas_listed_bytes() - h.state().canvas_select_bytes();
    let mut m = Machine::new();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: a.held() - a.reserved + on_screen + (16 << 10), ..limits };
    m
}

/// Steps until nothing is worked out beside the frames.
fn until_none_beside(h: &mut Harness<'_, Editor>) {
    let ended = crate::step_until(h, |h| h.state().work_beside() == (0, 0));
    assert!(ended, "{:?}", h.state().work_beside());
}

/// #1002: a rough edge is made in memory reserved before it starts, which a stroke given up keeps until its worker has ended;
/// two run at most, and the next stroke's waits. With another map open, what the closed one's still holds is counted all the same.
#[test]
fn a_rough_edge_reserves_its_memory_until_its_worker_ends() {
    let m = Machine::new();
    let mut h = m.editor();
    land_and_brush(&mut h);
    rough(&mut h);
    until_none_beside(&mut h);
    h.state_mut().hold_index_builds(true);
    let mut held = Vec::new();
    for k in 0..4 {
        let y = f64::from(k) * 40.0;
        h.state_mut().paint_pens(&[Pen::Down([-100.0, y]), Pen::Move([0.0, y]), Pen::Move([100.0, y])]);
        h.run_steps(2);
        held.push(h.state().work_beside());
        h.state_mut().paint_pens(&[Pen::Cancel]);
        h.run_steps(2);
    }
    let [(1, one), (2, two), third, fourth] = held[..] else { panic!("{held:?}") };
    assert!(one > 0 && two > one && third == (2, two) && fourth == (2, two), "{held:?}");
    let caches = h.state().session().memory().caches;
    h.state_mut().start_map(fantasymapcraft_ui_egui::StartRecipe::empty(fantasymapcraft_doc::MapKind::World, None));
    h.run_steps(2);
    click(&mut h, "Don't save");
    crate::set_up(&mut h);
    assert!(h.state().work_beside().0 >= 2, "{:?}", h.state().work_beside());
    assert!(h.state().session().memory().caches >= two, "{} beside {caches} before", h.state().session().memory().caches);
    h.state_mut().hold_index_builds(false);
    until_none_beside(&mut h);
}

/// What the preview keeps of a rough edge is counted from the frame the memory it was made in is given back: no frame counts
/// neither, and none both.
#[test]
fn what_is_kept_of_a_rough_edge_is_counted_once_its_reservation_ends() {
    let stroke = |h: &mut Harness<'_, Editor>| {
        let to_and_fro = (0..40).map(|i| Pen::Move([if i % 2 == 0 { 250.0 } else { -250.0 }, f64::from(i) * 8.0 - 160.0]));
        h.state_mut().paint_pens(&std::iter::once(Pen::Down([-250.0, -160.0])).chain(to_and_fro).collect::<Vec<_>>());
        h.step();
    };
    // Reserved, and what the caches hold beside the canvas's own.
    let counted = |h: &Harness<'_, Editor>| {
        let (a, state) = (h.state().session().memory(), h.state());
        (state.work_beside().1, a.caches - state.canvas_listed_bytes() - state.canvas_select_bytes())
    };
    let run = |m: &Machine| {
        let mut h = m.editor();
        land_and_brush(&mut h);
        rough(&mut h);
        until_drawn(&mut h);
        until_none_beside(&mut h);
        let (_, before) = counted(&h);
        h.state_mut().hold_index_builds(true);
        stroke(&mut h);
        h.step();
        let (reserved, round) = counted(&h);
        h.state_mut().hold_index_builds(false);
        assert!(reserved > 0 && round > before, "{reserved}, {before} to {round}: {}", said(&h));
        assert!(h.state_mut().wait_for_biome_edges(std::time::Duration::from_secs(60)));
        h.step();
        let (left, kept) = counted(&h);
        assert_eq!((left, h.state().session().memory().reserved), (0, 0), "{}", said(&h));
        assert!(h.state().biome_edges_made());
        h.state_mut().paint_pens(&[Pen::Cancel]);
        h.run_steps(2);
        let (_, after) = counted(&h);
        assert!(after < kept && kept - after > 100 << 10, "{before} before, {round} drawn round, {kept} with its edge, {after} after");
        (h.state().session().memory().held() + kept + reserved, h.state().session().memory().held() + kept)
    };
    let (making, _) = run(&Machine::new());
    // The same with room for that and little more.
    let mut m = Machine::new();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: making + (2 << 20), history_cap: 64 << 10, ..m.memory };
    run(&m);
}

/// Without room for it no rough edge is begun, which is said, and the stroke is painted with it all the same.
#[test]
fn without_memory_for_its_rough_edge_a_stroke_says_so_and_is_painted() {
    let m = tight(land_and_brush);
    let mut h = m.editor();
    land_and_brush(&mut h);
    until_drawn(&mut h);
    rough(&mut h);
    // To and fro, so that its edge would take more than is left.
    let to_and_fro = (0..60).map(|i| Pen::Move([if i % 2 == 0 { 250.0 } else { -250.0 }, f64::from(i) * 4.0 - 120.0]));
    h.state_mut().paint_pens(&std::iter::once(Pen::Down([-250.0, -120.0])).chain(to_and_fro).collect::<Vec<_>>());
    h.run_steps(2);
    assert!(said(&h).contains("too little memory") && h.state().work_beside() == (0, 0), "{} {:?}", said(&h), h.state().work_beside());
    assert_eq!(h.state().biome_previews(), 1, "the stroke shows, round");
    h.state_mut().paint_pens(&[Pen::Move([60.0, 0.0]), Pen::Up(Some([100.0, 0.0]))]);
    until_committed(&mut h);
    assert_eq!(biomes(&h).len(), 1, "{}", said(&h));
}

/// #344: each build of the hit index reserves its memory before it starts, and one an edit made useless keeps it until its worker
/// has ended; two run at most, and the newest view's waits and is built once there is room for it.
#[test]
fn a_build_of_the_hit_index_reserves_its_memory_until_its_worker_ends() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_none_beside(&mut h);
    h.state_mut().hold_index_builds(true);
    press(&mut h, Modifiers::NONE, Key::V);
    let mut held = Vec::new();
    for k in 0..4 {
        h.state_mut().run("symbol.place", serde_json::json!({ "slot": "terrain.mountain", "x": k * 40, "y": 0 }));
        until_committed(&mut h);
        h.run_steps(2);
        held.push(h.state().work_beside());
    }
    assert!(held.iter().all(|(n, _)| (1..=2).contains(n)) && held.last().is_some_and(|(n, bytes)| *n == 2 && *bytes > 0), "{held:?}");
    assert!(h.state().selecting_status().is_some_and(|s| s.contains("Finding objects")), "{:?}", h.state().selecting_status());
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_none_beside(&mut h);
}

/// A river to and fro across the map: little on the map, much in the index, as its bends are made when it is drawn.
fn long_river(h: &mut Harness<'_, Editor>) {
    let steps: Vec<_> = (0..60).map(|i| [f64::from(i) * 15.0 - 450.0, if i % 2 == 0 { -300.0 } else { 300.0 }]).collect();
    h.state_mut().run("river.draw", serde_json::json!({ "steps": steps }));
    until_committed(h);
}

/// An index never holds more than was reserved for it, however much the map grew since the last: where that was too little its
/// build stops and is begun again with more, and without more room selecting pauses, said, until there is.
#[test]
fn a_hit_index_keeps_to_its_reservation_as_the_map_grows() {
    let start = |h: &mut Harness<'_, Editor>| {
        new_world(h);
        fill_triangle_by_clicks(h);
        until_committed(h);
        press(h, Modifiers::NONE, Key::V);
        until_index(h);
        until_none_beside(h);
    };
    let mut h = Machine::new().editor();
    start(&mut h);
    let small = h.state().canvas_select_bytes();
    long_river(&mut h);
    let mut most = 0;
    let ended = crate::step_until(&mut h, |h| {
        most = most.max(h.state().work_beside().1);
        h.state().canvas_select_bytes() > small
    });
    assert!(ended && most >= h.state().canvas_select_bytes(), "{small} to {}, reserved {most}", h.state().canvas_select_bytes());
    assert!(most > 5 << 20, "what a river takes in the making is reserved too: {most}");
    // At rest: a coast being worked out alone takes half a gigabyte meanwhile, and a list of tiles as much as the index is to lack.
    until_drawn(&mut h);
    until_none_beside(&mut h);
    assert_eq!(h.state().canvas_making_bytes(), (0, 0));

    let mut m = Machine::new();
    let held = h.state().session().memory();
    let on_screen = held.caches - h.state().canvas_listed_bytes() - h.state().canvas_select_bytes();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: held.held() - held.reserved + on_screen + most / 2, history_cap: 64 << 10, ..m.memory };
    let mut h = m.editor();
    start(&mut h);
    long_river(&mut h);
    let paused = |h: &Harness<'_, Editor>| h.state().selecting_status().is_some_and(|s| s.contains("too little memory"));
    let ended = crate::step_until(&mut h, |h| paused(h));
    assert!(ended, "{:?} {:?}", h.state().selecting_status(), h.state().session().memory());
    h.state_mut().run("history.undo", serde_json::json!({}));
    until_committed(&mut h);
    until_index(&mut h);
    assert!(!paused(&h));
}

/// Without room for its build selecting by pointer pauses and says why; the map is drawn all the same, but for the river, which
/// takes as much in the making for the tiles as for the index and is said to be left out.
#[test]
fn without_memory_for_the_hit_index_selecting_pauses_and_says_so() {
    let made = |h: &mut Harness<'static, Editor>| {
        new_world(h);
        long_river(h);
    };
    let m = tight(made);
    let mut h = m.editor();
    made(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    let ended = crate::step_until(&mut h, |h| h.state().selecting_status().is_some_and(|s| s.contains("too little memory")));
    assert!(ended, "{:?}", h.state().selecting_status());
    until_drawn(&mut h);
    assert_eq!(h.state().work_beside(), (0, 0));
    assert!(h.query_by_label_contains("Part of the map is not drawn").is_none());
    let notices = h.state().canvas_notices();
    assert!(notices.iter().any(|n| n.contains("rivers and roads") && n.contains("too little memory")), "{notices:?}");
}

/// #1053: the hit index is given its memory while a list of tiles that will need more than was set aside for it is still to be made: the
/// two never have more than there is, and what the list then has no room for is drawn once the index has given it back.
#[test]
fn a_list_of_tiles_does_not_grow_into_what_the_hit_index_was_given() {
    let start = |h: &mut Harness<'_, Editor>| {
        new_world(h);
        fill_triangle_by_clicks(h);
        until_committed(h);
        // The index knows what a river takes; the lists know no longer.
        long_river(h);
        press(h, Modifiers::NONE, Key::V);
        until_index(h);
        press(h, Modifiers::NONE, Key::B);
        h.state_mut().run("history.undo", serde_json::json!({}));
        until_committed(h);
        until_drawn(h);
        until_none_beside(h);
        h.state_mut().hold_canvas_lists(true);
        h.state_mut().hold_index_builds(true);
        long_river(h);
        press(h, Modifiers::NONE, Key::V);
        let given = crate::step_until(h, |h| h.state().work_beside().1 > 0);
        assert!(given, "the index is given its memory");
        // What a coast is worked out in is given back before anything is measured.
        let coasts = crate::step_until(h, |h| h.state_mut().wait_for_coasts(crate::DRAWN_WITHIN) && h.state().canvas_coast_working() == 0);
        assert!(coasts, "{}", h.state().canvas_coast_working());
        h.run_steps(2);
    };
    // All there is, with what the tiles under way will take.
    let taken = |h: &mut Harness<'_, Editor>| h.state_mut().memory_now().total() + h.state().canvas_making_bytes().1;
    // What there is beside the two, and what the index was given.
    let mut m = Machine::new();
    m.memory.history_cap = 64 << 10;
    let mut h = m.editor();
    start(&mut h);
    let index = h.state().work_beside().1;
    let without = taken(&mut h) - h.state().canvas_making_bytes().0;
    h.state_mut().hold_canvas_lists(false);
    let mut list = 0;
    assert!(crate::step_until(&mut h, |h| {
        list = list.max(h.state().canvas_making_bytes().0);
        h.state().canvas_drawn().is_ok()
    }));
    h.state_mut().hold_index_builds(false);
    until_none_beside(&mut h);
    // Room for a list as large as is set aside at first, and less than this one takes.
    let least = 8 << 20;
    assert!(list > least + (2 << 20) && index > list - least, "a list of {list} beside an index of {index}");

    let mut m = Machine::new();
    let budget = without + least + (1 << 20);
    m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 64 << 10, ..m.memory };
    let mut h = m.editor();
    start(&mut h);
    let river_left_out = |h: &Harness<'_, Editor>| h.state().canvas_notices().iter().any(|n| n.contains("too little memory"));
    h.state_mut().hold_canvas_lists(false);
    let mut most = 0;
    assert!(crate::step_until(&mut h, |h| {
        most = most.max(taken(h));
        river_left_out(h) || h.state().canvas_drawn().is_ok()
    }));
    assert!(most <= budget && river_left_out(&h), "{most} of {budget}, {index} the index's: {:?}", h.state().canvas_notices());
    h.state_mut().hold_index_builds(false);
    until_none_beside(&mut h);
    let whole = crate::step_until(&mut h, |h| h.state().canvas_drawn().is_ok() && !river_left_out(h));
    assert!(whole, "{:?}", h.state().canvas_notices());
}
