//! The reference picture in the editor (R5 RI): its sheet on the Paper tab, its place on the map
//! by pointer and by keyboard, and that its tool comes and goes as the others do.
use super::*;
use egui::accesskit::Role;
use fantasymapcraft_base::io::write_durable;
use fantasymapcraft_doc::ReferencePlace;

/// A picture of 60 × 30 pixels, see-through on its right half, in the user's folder as `name`.
fn sketch(m: &Machine, name: &str, red: u8) {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, 60, 30);
    e.set_color(png::ColorType::Rgba);
    let rgba: Vec<u8> = (0..60 * 30).flat_map(|i| [red, 40, 90, if i % 60 < 30 { 255 } else { 0 }]).collect();
    e.write_header().unwrap().write_image_data(&rgba).unwrap();
    write_durable(&m.fs.dir("user"), &Name::new(name).unwrap(), &out).unwrap();
}

fn place(h: &Harness<'_, Editor>) -> Option<ReferencePlace> {
    h.state().session().view().0.unwrap().reference().map(|r| r.place)
}

/// The undo steps once every edit is written.
fn undos(h: &mut Harness<'_, Editor>) -> usize {
    until_committed(h);
    h.state().session().history().undo_steps().count()
}

/// Takes the tool on a new World map's Paper tab and lays `sketch.png`, shown.
fn laid(m: &Machine, h: &mut Harness<'_, Editor>) {
    sketch(m, "sketch.png", 200);
    new_world(h);
    let before = undos(h);
    tab(h, "Paper");
    click(h, "Reference picture, tool");
    m.answers.push("sketch.png");
    click(h, "Choose a picture…");
    shown(h);
    assert_eq!(undos(h), before + 1);
}

/// Steps until the picture is read and drawn.
fn shown(h: &mut Harness<'_, Editor>) -> [Pos2; 4] {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    loop {
        h.step();
        if let Some(at) = h.state().reference_shown() {
            return at;
        }
        assert!(fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN, "{:?}", h.state().said());
        std::thread::yield_now();
    }
}

fn drag_to(h: &mut Harness<'_, Editor>, from: Pos2, to: Pos2) {
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 4.0)));
        h.step();
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

fn middle(at: [Pos2; 4]) -> Pos2 {
    at[0] + (at[2] - at[0]) / 2.0
}

/// A drag from the picture moves it, from a corner resizes it about its middle and from the round
/// handle turns it, each one undo step that undo takes back.
#[test]
fn a_picture_is_moved_resized_and_turned_on_the_map_one_step_each() {
    let m = Machine::new();
    let mut h = m.editor();
    laid(&m, &mut h);
    let first = place(&h).unwrap();
    let (before, at) = (undos(&mut h), shown(&mut h));

    let mid = middle(at);
    drag_to(&mut h, mid, mid + Vec2::new(40.0, 20.0));
    let moved = place(&h).unwrap();
    assert!(moved.centre.x > first.centre.x && moved.centre.y > first.centre.y, "{moved:?}");
    assert_eq!(ReferencePlace { centre: first.centre, ..moved }, first);
    let now = shown(&mut h);
    assert!((middle(now) - mid - Vec2::new(40.0, 20.0)).length() < 1.5, "it went where the pointer did");

    // Half way in from its bottom right corner: half as wide, about the same middle.
    drag_to(&mut h, now[2], now[2] + (middle(now) - now[2]) / 2.0);
    let sized = place(&h).unwrap();
    assert!((sized.width_mu / first.width_mu - 0.5).abs() < 0.03, "{} of {}", sized.width_mu, first.width_mu);
    assert_eq!(ReferencePlace { width_mu: moved.width_mu, ..sized }, moved);

    // The handle above it, taken a quarter turn round to its right.
    let now = shown(&mut h);
    let knob = h.get_by_label("Turn the picture").rect().center();
    let mid = middle(now);
    drag_to(&mut h, knob, mid + Vec2::new(mid.y - knob.y, 0.0));
    let turned = place(&h).unwrap();
    assert!((f64::from(turned.rotation) / 65536.0 - 0.25).abs() < 0.01, "{turned:?}");
    assert_eq!(undos(&mut h), before + 3);
    for was in [sized, moved, first] {
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
        assert_eq!(place(&h), Some(was));
    }
}

/// By keyboard alone: the tool, the arrows on the map (held: one step), R and +, the sheet's
/// fields, and a lock that stops them all and says so.
#[test]
fn a_picture_is_placed_and_locked_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    laid(&m, &mut h);
    let first = place(&h).unwrap();
    h.get_by_role(Role::Canvas).focus();
    h.run_steps(2);
    let before = undos(&mut h);
    for _ in 0..3 {
        h.event(Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        h.step();
    }
    assert_eq!(place(&h), Some(first), "nothing is stored while the key is held");
    h.event(Event::Key { key: Key::ArrowRight, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    let one = place(&h).unwrap().centre.x - first.centre.x;
    assert!(one > 0 && undos(&mut h) == before + 1);
    press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    let ten = place(&h).unwrap().centre.x - first.centre.x - one;
    assert!(ten > one, "Shift goes farther: {ten} past {one}");
    press(&mut h, Modifiers::NONE, Key::R);
    press(&mut h, Modifiers::NONE, Key::Plus);
    let now = place(&h).unwrap();
    assert!(now.rotation > 0 && now.width_mu > first.width_mu, "{now:?}");

    // A number typed in the sheet and Enter.
    h.get_by_role_and_label(Role::TextInput, "Width (map units)").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("512".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(place(&h).unwrap().width_mu, 512.0);

    click(&mut h, "Lock it in place");
    let locked = place(&h).unwrap();
    assert!(locked.locked && h.get_by_label("Remove picture").accesskit_node().is_disabled());
    h.get_by_role(Role::Canvas).focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert!(h.state().said().unwrap().contains("locked in place"), "{:?}", h.state().said());
    let at = shown(&mut h);
    drag_to(&mut h, middle(at), middle(at) + Vec2::new(30.0, 0.0));
    assert_eq!(place(&h), Some(locked));

    click(&mut h, "Lock it in place");
    click(&mut h, "Remove picture");
    h.step();
    assert!(place(&h).is_none() && h.state().reference_shown().is_none());
    assert!(h.get_by_label("Choose a picture…").is_focused(), "the keyboard is not left on a button that went");
}

/// The picture stays in sight while the map is drawn on with other tools, which are not stopped by
/// it; Escape on the map drops a drag, then puts its tool away for Select.
#[test]
fn the_picture_stays_in_sight_under_other_tools_and_escape_leaves_its_own() {
    let m = Machine::new();
    let mut h = m.editor();
    laid(&m, &mut h);
    assert!(h.query_all_by_label_contains("Drag the picture to move it").next().is_some(), "the bar is about the picture");
    let (first, before, at) = (place(&h), undos(&mut h), shown(&mut h));
    let mid = middle(at);
    h.event(Event::PointerMoved(mid));
    h.step();
    h.event(Event::PointerButton { pos: mid, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(mid + Vec2::new(50.0, 0.0)));
    h.run_steps(2);
    assert!((middle(h.state().reference_shown().unwrap()) - mid).x > 40.0, "it follows the pointer");
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.event(Event::PointerButton { pos: mid, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    assert_eq!((place(&h), undos(&mut h)), (first, before));
    assert!(h.query_by_label("Turn the picture").is_some(), "the tool is still in hand");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Turn the picture").is_none(), "{:?}", h.state().said());
    let select = h.get_by_role_and_label(Role::Button, "Select, selects objects on the map");
    assert_eq!(select.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));

    tab(&mut h, "Land");
    let at = shown(&mut h);
    assert!(h.query_by_label("Reference picture, sketch.png").is_some());
    // With Select in hand a drag on the picture is the map's: it draws a box.
    drag_to(&mut h, middle(at), middle(at) + Vec2::new(30.0, 30.0));
    assert_eq!(place(&h), first);
}

fn pointer(h: &mut Harness<'_, Editor>, pos: Pos2, pressed: bool) {
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    h.step();
}

fn key(h: &mut Harness<'_, Editor>, key: Key, pressed: bool) {
    h.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
    h.step();
}

/// A change never outlives what makes it: Space in a drag and another picture laid under it drop
/// it, and keys still held when the keyboard leaves the map store it as it shows, once.
#[test]
fn a_change_ends_with_its_drag_its_picture_and_the_maps_focus() {
    let m = Machine::new();
    let mut h = m.editor();
    laid(&m, &mut h);
    let first = place(&h).unwrap();
    h.get_by_role(Role::Canvas).focus();
    h.run_steps(2);

    // Space held past the release: the drag's end is not seen as the picture's.
    let mid = middle(shown(&mut h));
    h.event(Event::PointerMoved(mid));
    h.step();
    pointer(&mut h, mid, true);
    h.event(Event::PointerMoved(mid + Vec2::new(40.0, 0.0)));
    h.step();
    assert!((middle(h.state().reference_shown().unwrap()) - mid).x > 30.0);
    key(&mut h, Key::Space, true);
    pointer(&mut h, mid + Vec2::new(40.0, 0.0), false);
    key(&mut h, Key::Space, false);
    h.run_steps(2);
    assert_eq!(place(&h), Some(first));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let nudged = place(&h).unwrap();
    assert!(nudged.centre.x > first.centre.x, "the keys still work after it");

    // Another file laid in the same place in mid drag.
    sketch(&m, "another.png", 61);
    let mid = middle(shown(&mut h));
    h.event(Event::PointerMoved(mid));
    h.step();
    pointer(&mut h, mid, true);
    h.event(Event::PointerMoved(mid + Vec2::new(40.0, 0.0)));
    h.step();
    h.state_mut().run("paper.place_reference", serde_json::json!({ "path": "another.png" }));
    h.run_steps(2);
    let another = place(&h).unwrap();
    pointer(&mut h, mid + Vec2::new(40.0, 0.0), false);
    h.run_steps(2);
    assert_eq!(place(&h), Some(another), "the drag was of the picture before");

    // An arrow held while F6 takes the keyboard to the sheet.
    shown(&mut h);
    h.get_by_role(Role::Canvas).focus();
    h.run_steps(2);
    let before = undos(&mut h);
    key(&mut h, Key::ArrowRight, true);
    assert_eq!(place(&h), Some(another));
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(place(&h).unwrap().centre.x > another.centre.x, "stored as it showed");
    key(&mut h, Key::ArrowRight, false);
    assert_eq!(undos(&mut h), before + 1);
}

/// What was typed for one picture and never set is not sent to the next.
#[test]
fn a_field_typed_for_one_picture_is_not_kept_for_another() {
    let m = Machine::new();
    let mut h = m.editor();
    laid(&m, &mut h);
    let now = h.get_by_role_and_label(Role::TextInput, "Width (map units)").value();
    h.get_by_role_and_label(Role::TextInput, "Width (map units)").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("77".into()));
    h.run_steps(2);
    assert_ne!(h.get_by_role_and_label(Role::TextInput, "Width (map units)").value(), now);
    sketch(&m, "another.png", 61);
    m.answers.push("another.png");
    click(&mut h, "Replace picture…");
    h.run_steps(2);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Width (map units)").value(), now);
}

/// Another layer entered closes the sheet: an opacity typed there and not yet entered is taken, and a place typed and not yet set is
/// there when the sheet is opened again.
#[test]
fn what_was_typed_for_the_picture_is_kept_when_another_layer_is_entered() {
    let m = Machine::new();
    let mut h = m.editor();
    laid(&m, &mut h);
    let type_in = |h: &mut Harness<'_, Editor>, what: &str, text: &str| {
        h.get_by_label(what).focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(Event::Text(text.into()));
        h.run_steps(2);
    };
    type_in(&mut h, "Width (map units)", "77");
    type_in(&mut h, "Opacity of the reference picture in percent", "35");
    assert_ne!(place(&h).unwrap().opacity, 35);
    let width = place(&h).unwrap().width_mu;
    tab(&mut h, "Terrain");
    h.run_steps(3);
    until_committed(&mut h);
    assert_eq!(place(&h).unwrap().opacity, 35);
    assert_eq!(place(&h).unwrap().width_mu, width, "a place waits for Set");
    assert!(h.query_by_label("Replace picture…").is_none(), "the sheet is closed");
    tab(&mut h, "Paper");
    click(&mut h, "Reference picture, tool");
    h.run_steps(3);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Width (map units)").value().as_deref(), Some("77"));
}

/// A map of before holds a picture with a comment in its file: the sheet says so and offers to take it
/// out, also while the picture is locked, in one step that undo takes back; then there is nothing to
/// take out, and nothing is offered. Saved and closed, no copy with the comment is left.
#[test]
fn a_picture_that_tells_more_than_it_shows_is_cleaned_from_its_sheet() {
    use fantasymapcraft_format::{Build, BundleLimits, bundle};
    let (m, limits) = (Machine::new(), BundleLimits::default());
    let mut h = m.editor();
    laid(&m, &mut h);
    assert!(h.query_by_label("Remove private data").is_none(), "one laid now has none");
    m.answers.push("maps/a.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert!(h.state_mut().request_quit());
    drop(h);
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let opened = bundle::read(&m.disk.read("a.fmap").unwrap(), &limits, Build::CURRENT, &mut bk).unwrap();
    let mut picture = opened.map.reference().unwrap().clone();
    let clean = picture.file.bytes().to_vec();
    // A comment after the header (its checksum is wrong, which its reader passes over).
    let comment = b"\0\0\0\x0FtEXtComment\0private\0\0\0\0";
    picture.file = Arc::new(fantasymapcraft_doc::PictureFile::new([&clean[..33], comment, &clean[33..]].concat()).unwrap());
    picture.place.locked = true;
    let map = opened.map.with_reference(Some(picture)).unwrap();
    let stamp = fantasymapcraft_format::Stamp::new("test", 0, 0).unwrap();
    let old = bundle::write(&map, &bk, opened.floors.seq_high_water, &stamp, &limits, Build::CURRENT).unwrap();
    m.fs.plant("maps", &Name::new("a.fmap").unwrap(), &old);

    let mut h = m.editor();
    m.answers.push("maps/a.fmap");
    press(&mut h, CMD, Key::O);
    h.run_steps(2);
    let file = |h: &Harness<'_, Editor>| h.state().session().view().0.unwrap().reference().unwrap().file.bytes().to_vec();
    assert_ne!(file(&h), clean, "opening leaves it as it is");
    tab(&mut h, "Paper");
    click(&mut h, "Reference picture, tool");
    shown(&mut h);
    h.step();
    let steps = undos(&mut h);
    h.get_by_label("Remove private data").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!((file(&h), undos(&mut h)), (clean.clone(), steps + 1));
    assert!(said(&h).contains("until the map is saved and closed"), "{}", said(&h));
    shown(&mut h);
    h.run_steps(2);
    assert!(h.query_by_label("Remove private data").is_none());
    assert!(h.get_by_label("Lock it in place").is_focused(), "the keyboard is not lost with the button");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_ne!(file(&h), clean);
    shown(&mut h);
    h.step();
    click(&mut h, "Remove private data");
    until_committed(&mut h);

    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert!(h.state_mut().request_quit(), "{}", said(&h));
    let kept = bundle::read(&m.disk.read("a.fmap").unwrap(), &limits, Build::CURRENT, &mut fantasymapcraft_doc::Bookkeeping::default()).unwrap();
    assert_eq!(kept.map.reference().unwrap().file.bytes(), clean);
    for folder in m.made.borrow().iter() {
        let left = fantasymapcraft_base::io::DirCap::list(&m.fs.dir(folder)).unwrap();
        assert!(left.iter().all(|e| e.name.as_str() == fantasymapcraft_engine::KEPT_NAME), "{folder}: {left:?}");
    }
}
