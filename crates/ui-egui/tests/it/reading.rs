//! The order controls are reached in, and the View menu's choices of how the editor looks and moves (R8 A1).

use egui::{Key, Modifiers, Rect, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_ui_egui::Editor;

use crate::{Machine, click, focused_label, new_world, press, set_up, until_committed, until_drawn};

fn focused(h: &Harness<'_, Editor>) -> Option<(String, Rect)> {
    let r = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id))?;
    Some((focused_label(h).unwrap_or_default(), r.rect))
}

/// Tab goes along each row from left to right, in every mode (WCAG 2.4.3).
#[test]
fn tab_goes_along_a_row_as_it_is_read() {
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut m = Machine::new();
        m.size = Vec2::new(1280.0, 800.0);
        let mut h = m.editor();
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        until_drawn(&mut h);
        press(&mut h, Modifiers::NONE, Key::F10);
        h.run_steps(2);
        let first = focused(&h).expect("F10 gives the menus the keyboard");
        assert_eq!(first.0, "File", "{kind:?}");
        let (mut last, mut along) = (first.clone(), 0);
        for _ in 0..150 {
            press(&mut h, Modifiers::NONE, Key::Tab);
            h.run_steps(2);
            let Some(next) = focused(&h) else { continue };
            if next.0 == first.0 {
                break;
            }
            if (next.1.center().y - last.1.center().y).abs() < 2.0 {
                assert!(next.1.left() > last.1.left(), "{kind:?}: from {last:?} Tab goes back to {next:?}");
                along += 1;
            }
            last = next;
        }
        assert!(along > 15, "{kind:?}: {along} controls beside another");
    }
}

/// The menus are a menu bar: while one is open the pointer and Left and Right go to the one beside it, round the ends, and
/// Down opens the one with the keyboard on its first entry; the arrows of a menu within a menu stay its own.
#[test]
fn an_open_menu_leads_to_the_one_beside_it() {
    let mut h = Machine::new().editor();
    new_world(&mut h);
    let open = |h: &Harness<'_, Editor>| {
        let shown = |label: &str| h.query_by_label_contains(label).is_some();
        [("File", "New map…"), ("Edit", "All commands…"), ("View", "Fit the map"), ("Help", "Keyboard shortcuts…")]
            .iter()
            .filter(|m| shown(m.1))
            .map(|m| m.0)
            .collect::<Vec<_>>()
    };
    let key = |h: &mut Harness<'_, Editor>, key: Key| {
        press(h, Modifiers::NONE, key);
        h.run_steps(3);
    };
    click(&mut h, "File");
    h.run_steps(2);
    assert_eq!(open(&h), ["File"]);
    h.get_by_label("View").hover();
    h.run_steps(4);
    assert_eq!(open(&h), ["View"], "the pointer leads from an open menu to the next");
    key(&mut h, Key::Escape);
    h.get_by_label("Edit").hover();
    h.run_steps(4);
    assert!(open(&h).is_empty(), "none opens by the pointer alone: {:?}", open(&h));

    key(&mut h, Key::F10);
    key(&mut h, Key::ArrowDown);
    assert!(open(&h) == ["File"] && focused(&h).is_some_and(|f| f.0.starts_with("New map…")), "{:?} {:?}", open(&h), focused(&h));
    for menu in ["Edit", "View", "Help", "File"] {
        key(&mut h, Key::ArrowRight);
        assert!(open(&h) == [menu] && focused(&h).is_some_and(|f| f.0 == menu), "{:?} {:?}", open(&h), focused(&h));
    }
    key(&mut h, Key::ArrowLeft);
    key(&mut h, Key::ArrowLeft);
    assert_eq!(open(&h), ["View"]);
    for _ in 0..30 {
        if focused(&h).is_some_and(|f| f.0 == "Text size") {
            break;
        }
        key(&mut h, Key::ArrowDown);
    }
    key(&mut h, Key::ArrowRight);
    assert!(open(&h) == ["View"] && focused(&h).is_some_and(|f| f.0.contains('%')), "{:?} {:?}", open(&h), focused(&h));
    key(&mut h, Key::ArrowLeft);
    assert!(open(&h) == ["View"] && focused(&h).is_some_and(|f| f.0 == "Text size"), "{:?} {:?}", open(&h), focused(&h));
    key(&mut h, Key::Escape);
    assert!(open(&h).is_empty());

    // Tab reaches a menu within a menu without opening it: Right opens it, and leads no further.
    key(&mut h, Key::F10);
    key(&mut h, Key::ArrowRight);
    key(&mut h, Key::ArrowRight);
    key(&mut h, Key::ArrowDown);
    for _ in 0..30 {
        if focused(&h).is_some_and(|f| f.0 == "Text size") {
            break;
        }
        key(&mut h, Key::Tab);
    }
    assert!(h.query_by_label("150 %").is_none(), "Tab opens nothing");
    key(&mut h, Key::ArrowRight);
    assert!(open(&h) == ["View"] && focused(&h).is_some_and(|f| f.0.contains('%')), "{:?} {:?}", open(&h), focused(&h));
    key(&mut h, Key::Escape);

    // With the keyboard on the map, the arrows are the map's.
    click(&mut h, "File");
    key(&mut h, Key::F6);
    let on_map = |h: &Harness<'_, Editor>| h.get_all_by_role(egui::accesskit::Role::Canvas).any(|n| n.accesskit_node().is_focused());
    for _ in 0..12 {
        if on_map(&h) {
            break;
        }
        key(&mut h, Key::F6);
    }
    assert!(on_map(&h) && open(&h) == ["File"], "{:?} {:?}", open(&h), focused(&h));
    key(&mut h, Key::ArrowRight);
    assert!(on_map(&h) && open(&h) == ["File"], "{:?} {:?}", open(&h), focused(&h));
}

/// A look is chosen without losing the text's size, and less motion stops what moves.
#[test]
fn a_look_keeps_the_text_size_and_less_motion_stops_the_rest() {
    let mut h = Machine::new().editor();
    assert!(h.ctx.global_style().animation_time == 0.0, "a window given no motion is left so");
    h.ctx.all_styles_mut(|s| (s.animation_time, s.visuals.text_cursor.blink) = (0.1, false));
    let pick = |h: &mut Harness<'_, Editor>, path: &[&str]| {
        for label in path {
            click(h, label);
            h.run_steps(3);
        }
    };
    let dark = |h: &Harness<'_, Editor>| h.ctx.global_style().visuals.dark_mode;
    pick(&mut h, &["View", "Text size", "150 %"]);
    pick(&mut h, &["View", "High contrast (dark)"]);
    assert!(dark(&h) && (h.ctx.zoom_factor() - 1.5).abs() < 0.01, "dark, with the text as large: {}", h.ctx.zoom_factor());
    let moves = |h: &Harness<'_, Editor>| h.ctx.global_style().animation_time > 0.0;
    assert!(moves(&h));
    pick(&mut h, &["View", "Less motion"]);
    assert!(!moves(&h) && !h.ctx.global_style().visuals.text_cursor.blink && dark(&h));
    click(&mut h, "View");
    h.run_steps(3);
    assert_eq!(h.get_by_label("Less motion").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    click(&mut h, "Less motion");
    h.run_steps(3);
    assert!(moves(&h) && !h.ctx.global_style().visuals.text_cursor.blink, "what moved before moves again, and nothing else");
}

/// What the View menu chose is there the next time the editor starts; a settings file that cannot be read is said and kept.
#[test]
fn the_looks_chosen_are_kept_for_the_next_start() {
    let folder = fantasymapcraft_testkit::kill::process::TempFolder(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("settings-{:x}", u128::from_le_bytes(fantasymapcraft_platform::authority::session_nonce()))),
    );
    let mut m = Machine::new();
    // Removed with what is in it when the test ends.
    m.data = Some(std::sync::Arc::new(fantasymapcraft_platform::authority::AppPrivate::at(folder.0.clone()).unwrap()));
    let mut h = m.editor();
    for label in ["View", "High contrast (dark)", "View", "Text size", "150 %", "View", "Less motion"] {
        click(&mut h, label);
        h.run_steps(3);
    }
    drop(h);
    let looks = |h: &Harness<'_, Editor>| (h.ctx.global_style().visuals.dark_mode, (h.ctx.zoom_factor() * 100.0).round());
    let mut h = m.editor();
    assert_eq!(looks(&h), (true, 150.0));
    click(&mut h, "View");
    h.run_steps(3);
    assert_eq!(h.get_by_label("Less motion").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    drop(h);

    let dir = fantasymapcraft_platform::fs::NativeDir::open(&folder.0).unwrap();
    let file = fantasymapcraft_base::io::Name::new("config.toml").unwrap();
    fantasymapcraft_base::io::write_durable(&dir, &file, b"not = = settings").unwrap();
    let mut h = m.editor();
    assert_eq!(looks(&h), (false, 100.0));
    assert!(h.state().said().unwrap_or_default().contains("settings could not be read"), "{:?}", h.state().said());
    click(&mut h, "View");
    click(&mut h, "Studio (dark)");
    h.run_steps(3);
    drop(h);
    assert_eq!(looks(&m.editor()), (true, 100.0), "kept again");

    // Two windows: each writes what was changed in it, not what it still has of the other's.
    let choose = |h: &mut Harness<'_, Editor>, labels: &[&str]| {
        for label in labels {
            click(h, label);
            h.run_steps(3);
        }
    };
    let (mut one, mut two) = (m.editor(), m.editor());
    choose(&mut one, &["View", "Paper (light)"]);
    choose(&mut two, &["View", "Text size", "200 %"]);
    drop((one, two));
    assert_eq!(looks(&m.editor()), (false, 200.0));

    // A newer version's file is left as it is, and a change is said to hold for now only.
    let newer = b"schema_version = 99\n[appearance]\ntheme = \"paper\"\n";
    fantasymapcraft_base::io::write_durable(&dir, &file, newer).unwrap();
    let mut h = m.editor();
    choose(&mut h, &["View", "Studio (dark)"]);
    assert!(looks(&h).0 && h.state().said().unwrap_or_default().contains("cannot be saved"), "{:?}", h.state().said());
    drop(h);
    assert!(!looks(&m.editor()).0, "not written over");
}

/// Until a look is chosen the editor is dark or light with the system, and follows it while it runs; one that is chosen stays,
/// whichever of egui's own two styles the window library takes; choosing the system's where it does not say is answered with that.
#[test]
fn the_look_follows_the_system_until_one_is_chosen() {
    use egui::Theme::{Dark, Light};
    let system = std::sync::Arc::new(std::sync::RwLock::new(Some(Dark)));
    let ask = system.clone();
    let m = Machine::new();
    let mut h = m.editor_then(true, |e| e.set_system_theme(Box::new(move |_| *ask.read().unwrap())));
    let dark = |h: &Harness<'_, Editor>| [Dark, Light].map(|t| h.ctx.style_of(t).visuals.dark_mode);
    let turn = |h: &mut Harness<'_, Editor>, to: Option<egui::Theme>| {
        *system.write().unwrap() = to;
        h.run_steps(2);
    };
    assert_eq!(dark(&h), [true; 2]);
    turn(&mut h, Some(Light));
    assert_eq!(dark(&h), [false; 2]);
    click(&mut h, "View");
    click(&mut h, "Paper (light)");
    turn(&mut h, Some(Dark));
    assert_eq!(dark(&h), [false; 2], "chosen");
    turn(&mut h, None);
    click(&mut h, "View");
    click(&mut h, "Same as the system");
    assert!(h.state().said().unwrap_or_default().contains("does not say whether it is light or dark"), "{:?}", h.state().said());
    turn(&mut h, Some(Dark));
    assert_eq!(dark(&h), [true; 2]);
}
