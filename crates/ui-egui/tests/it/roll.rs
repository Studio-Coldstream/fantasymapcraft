//! The rolled paper on the canvas (D239 RP2e): laid over the flat tiles where the roll moved the
//! paper, as an export of the map draws it; drawn again after an edit; gone
//! when the sheet lies flat; not drawn, said, when there is too little memory.

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, Machine, click_at, drag, new_world, press, read, tab, until_committed, until_drawn, wait_for_job};

/// A new World whose top edge is rolled, drawn, and runs into the roll.
fn rolled(h: &mut Harness<'_, Editor>) -> GridRect {
    roll(h, false)
}

fn roll(h: &mut Harness<'_, Editor>, whole: bool) -> GridRect {
    new_world(h);
    h.state_mut().keep_canvas_tile_copies(true);
    h.state_mut().run("paper.roll", serde_json::json!({ "edges": ["top"], "turns": 1.2, "whole_map": whole }));
    until_committed(h);
    until_drawn(h);
    h.state().session().map().unwrap().meta().extent
}

/// The picture's premultiplied colour at the middle of the page's width, `down` of its height.
fn at(h: &Harness<'_, Editor>, page: GridRect, down: f64) -> Option<[u8; 4]> {
    let (area, p, _) = h.state().rolled_picture()?;
    let (x, y) = ((page.min().x + page.max().x) / 2, page.min().y + ((page.max().y - page.min().y) as f64 * down) as i64);
    let on = |v: i64, lo: i64, hi: i64, n: u32| (v >= lo && v < hi).then(|| ((v - lo) as i128 * i128::from(n) / i128::from(hi - lo)) as usize);
    let (px, py) = (on(x, area.min().x, area.max().x, p.width())?, on(y, area.min().y, area.max().y, p.height())?);
    p.rgba().get((py * p.width() as usize + px) * 4..)?.first_chunk().copied()
}

#[test]
fn the_canvas_shows_the_roll_the_export_draws_and_lays_it_flat_again() {
    let m = Machine::new();
    let mut h = m.editor();
    let page = rolled(&mut h);
    let (area, _, drawn) = h.state().rolled_picture().map(|(a, p, n)| (a, p.width(), n)).expect("the roll is drawn");
    assert!(area.max().y < (page.min().y + page.max().y) / 2, "only the rolled edge is drawn over: {area:?} of {page:?}");
    assert_eq!(at(&h, page, 0.01).map(|c| c[3]), Some(255), "where the paper was, the table hides the flat sheet");
    assert!(!h.state().canvas_notices().iter().any(|n| n.contains("roll")), "nothing is left to say: {:?}", h.state().canvas_notices());

    // The export of the whole map: what the canvas lays opaque is what it shows there.
    press(&mut h, CMD, Key::E);
    m.answers.push("rolled.png");
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_for_job(&mut h);
    let png = read(&m.fs, "rolled.png").expect("the map is exported");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    let (ew, eh) = (i64::from(info.width), i64::from(info.height));
    let (area, p, _) = h.state().rolled_picture().unwrap();
    let (mut paper, mut far) = (0u32, 0u32);
    for py in 0..i64::from(p.height()) {
        for px in 0..i64::from(p.width()) {
            let c = &p.rgba()[((py * i64::from(p.width()) + px) * 4) as usize..][..4];
            let x = area.min().x + (area.max().x - area.min().x) * (2 * px + 1) / (2 * i64::from(p.width()));
            let y = area.min().y + (area.max().y - area.min().y) * (2 * py + 1) / (2 * i64::from(p.height()));
            let (ex, ey) = ((x - page.min().x) * ew / (page.max().x - page.min().x), (y - page.min().y) * eh / (page.max().y - page.min().y));
            if !(0..ew).contains(&ex) || !(0..eh).contains(&ey) {
                continue;
            }
            let e = &rgba[((ey * ew + ex) * 4) as usize..][..4];
            if c[3] == 255 && e[3] == 255 {
                paper += 1;
                far += u32::from((0..3).any(|k| c[k].abs_diff(e[k]) > 40));
            }
        }
    }
    assert!(paper > 500 && far * 20 < paper, "the curled paper is the export's: {far} of {paper} pixels differ");

    // An edit draws it again; the sheet laid flat takes it away and lets its memory go.
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-300.0, -300.0], [300.0, -300.0], [300.0, 300.0], [-300.0, 300.0]]] }));
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().rolled_picture().unwrap().2 > drawn, "an edit draws the roll again");
    h.state_mut().run("paper.roll", serde_json::json!({ "edges": [] }));
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(h.state().rolled_picture().is_none() && h.state().rolled_bytes() == 0, "a flat sheet has no roll to show");
}

#[test]
fn a_roll_with_too_little_memory_is_not_drawn_and_says_so() {
    let mut m = Machine::new();
    let budget = 40 << 20;
    m.memory = fantasymapcraft_engine::MemoryLimits { budget, history_cap: 4 << 20, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("paper.roll", serde_json::json!({ "edges": ["top", "bottom", "left", "right"] }));
    until_committed(&mut h);
    for i in 0.. {
        h.step();
        let a = h.state_mut().memory_now();
        assert!(a.caches <= budget.saturating_sub(a.held()), "the roll is drawn within the allowance: {a:?}");
        if i >= 12 && h.state().canvas_settled().is_ok() {
            break;
        }
        assert!(i < 100_000, "the canvas settled: {:?}", h.state().canvas_settled());
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(h.state().canvas_tiles() > 0 && h.state().rolled_bytes() == 0, "the sheet is shown flat");
    assert!(
        h.state().canvas_notices().iter().any(|n| n.starts_with("The rolled paper could not be drawn here")),
        "what is missing is said: {:?}",
        h.state().canvas_notices()
    );
}

/// D26: nothing is changed where the roll hides it, by pointer or by keyboard, and the canvas says how
/// to reach it; looking under the roll shows and edits the flat sheet, until it is turned off again.
#[test]
fn what_the_roll_hides_is_edited_only_while_looking_under_it() {
    let m = Machine::new();
    let mut h = m.editor();
    let page = rolled(&mut h);
    let mu = |q: i64| q as f64 / 1024.0;
    let under = [(mu(page.min().x) + mu(page.max().x)) / 2.0, mu(page.min().y) + mu(page.max().y - page.min().y) * 0.03];
    let edits = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let said = |h: &Harness<'_, Editor>| h.state().said().unwrap_or_default().to_owned();
    tab(&mut h, "Land");
    press(&mut h, Modifiers::NONE, Key::B);
    assert!(h.state().brush().is_some(), "{}", said(&h));
    let before = edits(&h);

    let pos = h.state().screen_of(under);
    click_at(&mut h, pos);
    until_committed(&mut h);
    assert_eq!(edits(&h), before, "a press on the roll paints nothing under it");
    assert!(said(&h).starts_with("The rolled paper hides the map here."), "{}", said(&h));
    // The same at the keyboard cursor; the canvas has the keyboard from the press.
    for _ in 0..200 {
        press(&mut h, Modifiers::SHIFT, Key::ArrowUp);
    }
    until_drawn(&mut h);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(edits(&h), before, "nor does Space: {}", said(&h));
    assert!(said(&h).starts_with("The rolled paper hides the map here."), "{}", said(&h));
    let pos = h.state().screen_of(under);

    // A stroke from the flat sheet ends where it goes under the roll: its samples stay in sight.
    let down = |share: f64| [under[0], mu(page.min().y) + mu(page.max().y - page.min().y) * share];
    let path: Vec<[f64; 2]> = (0..=20).map(|i| down(0.6 - 0.57 * f64::from(i) / 20.0)).collect();
    drag(&mut h, &path, |_| false);
    until_committed(&mut h);
    assert!(edits(&h) > before, "the stroke's part in sight is painted: {}", said(&h));
    let highest = h.state().stroke_records().last().unwrap().samples.iter().map(|s| s.y).fold(f64::MAX, f64::min);
    assert!(highest > under[1] + 1.0 && highest < down(0.5)[1], "it ended at the roll: {highest}");
    until_drawn(&mut h);

    let before = edits(&h);
    let peek = Modifiers { shift: true, ..CMD };
    press(&mut h, peek, Key::L);
    assert!(said(&h).contains("laid flat to look under it"), "{}", said(&h));
    click_at(&mut h, pos);
    until_committed(&mut h);
    assert!(edits(&h) > before, "the flat sheet is painted: {}", said(&h));
    press(&mut h, peek, Key::L);
    assert!(h.state().rolled_picture().is_none(), "the picture from before the edit does not come back");
    until_drawn(&mut h);
    let after = edits(&h);
    click_at(&mut h, pos);
    until_committed(&mut h);
    assert_eq!(edits(&h), after, "rolled again, it hides the map again: {}", said(&h));
}

/// D330: beside a map that lies whole the roll is drawn past the page, in the window with it, and hides nothing: the map is painted up to
/// its edge, and there is nothing to look under. The Paper sheet's tick runs the map into the roll, in one step, and back.
#[test]
fn beside_a_whole_map_the_roll_stands_past_the_page_and_hides_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    let page = roll(&mut h, true);
    let area = h.state().rolled_picture().expect("the roll is drawn").0;
    assert!(area.min().y < page.min().y, "past the page's upper edge: {area:?} of {page:?}");
    let canvas = h.state().canvas_rect();
    let beyond = fantasymapcraft_derive::rolled::beyond(h.state().session().map().unwrap()).unwrap();
    let mu = |q: i64| q as f64 / 1024.0;
    let (lo, hi) =
        (h.state().screen_of([mu(beyond.seen.min().x), mu(beyond.seen.min().y)]), h.state().screen_of([mu(beyond.seen.max().x), mu(beyond.seen.max().y)]));
    assert!(canvas.contains(lo) && canvas.contains(hi), "all of it is in sight: {lo:?} to {hi:?} in {canvas:?}");

    let edits = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let said = |h: &Harness<'_, Editor>| h.state().said().unwrap_or_default().to_owned();
    let at = [(mu(page.min().x) + mu(page.max().x)) / 2.0, mu(page.min().y) + mu(page.max().y - page.min().y) * 0.01];
    tab(&mut h, "Land");
    press(&mut h, Modifiers::NONE, Key::B);
    let before = edits(&h);
    let pos = h.state().screen_of(at);
    click_at(&mut h, pos);
    until_committed(&mut h);
    assert!(edits(&h) > before, "the map is painted at its edge: {}", said(&h));
    press(&mut h, Modifiers { shift: true, ..CMD }, Key::L);
    assert!(said(&h).contains("hide nothing"), "{}", said(&h));

    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let whole = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().paper().unwrap().surface.clone().unwrap().whole_map;
    for want in [false, true] {
        let before = edits(&h);
        crate::tab_to(&mut h, "The map runs into the rolls");
        press(&mut h, Modifiers::NONE, Key::Space);
        until_committed(&mut h);
        h.run_steps(2);
        assert_eq!((whole(&h), edits(&h)), (want, before + 1), "{}", said(&h));
    }
}
