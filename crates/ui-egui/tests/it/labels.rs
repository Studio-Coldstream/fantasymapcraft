//! The Label tool and labels on the canvas (D166 J7b, R5 V7 lean):
//! - the Label tool on a World map's Names layer: a click and typed text and Enter add one label,
//!   drawn on the canvas's tile; one undo removes it; Escape adds nothing; Space places by keyboard;
//! - the canvas's tiles draw labels in the session's faces, and a click on a label selects it, a
//!   drag moves it in one undo step and Properties changes its text.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::list::Item;
use fantasymapcraft_derive::{Budget, CancelToken, InOrder, Lod, NoProgress, Partition, View, Work, build_display_list};
use fantasymapcraft_doc::{CoreKind, LabelAnchor, Payload};
use fantasymapcraft_ui_egui::Editor;
use serde_json::json;

use crate::{CMD, Machine, asked, click, click_at, drag_map, focused_label, new_world, press, step_until, tab, until_committed, until_index};

/// The labels in the Names layer: id and text, in layer order.
pub(crate) fn labels(h: &Harness<'_, Editor>) -> Vec<(ObjectId, String)> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldNames) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|id| match map.object(*id)?.payload() {
            Payload::Label(l) => Some((*id, l.text.clone())),
            _ => None,
        })
        .collect()
}

/// Frames until the canvas is drawn (`Editor::canvas_drawn`), as `crate::until_drawn` steps.
fn until_drawn(h: &mut Harness<'_, Editor>) {
    crate::until_drawn(h);
}

/// Zooms in about the centre (the canvas without the keyboard) until a map unit is at least 8
/// points on screen, so a label is large enough to point at.
fn zoom_in(h: &mut Harness<'_, Editor>) {
    for _ in 0..12 {
        let (a, b) = (h.state().screen_of([0.0, 0.0]), h.state().screen_of([1.0, 0.0]));
        if b.x - a.x >= 8.0 {
            return;
        }
        click(h, "+, zoom in");
    }
}

/// The map's centre, in map units.
pub(crate) fn centre(h: &Harness<'_, Editor>) -> [f64; 2] {
    let e = h.state().session().map().unwrap().meta().extent;
    let ((x0, y0), (x1, y1)) = (e.min().to_mu(), e.max().to_mu());
    [(x0.0 + x1.0) / 2.0, (y0.0 + y1.0) / 2.0]
}

/// The box label `id`'s glyphs are drawn in, in map units, as the session draws it.
pub(crate) fn ink_box(h: &Harness<'_, Editor>, id: ObjectId) -> [f64; 4] {
    let s = h.state().session();
    let (map, view) = s.view();
    let map = map.unwrap();
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id: view, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        s.look().unwrap(),
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    let mut stack: Vec<(&Item, bool)> = built.list.items().iter().map(|i| (i, false)).collect();
    while let Some((item, ours)) = stack.pop() {
        match item {
            Item::Group { object, items, .. } => stack.extend(items.iter().map(|i| (i, ours || *object == Some(id)))),
            Item::Glyphs { run } if ours => {
                let b = run.ink().bounds().unwrap();
                let ((x0, y0), (x1, y1)) = (b.min().to_mu(), b.max().to_mu());
                return [x0.0, y0.0, x1.0, y1.0];
            }
            _ => {}
        }
    }
    panic!("label {id:?} draws no glyphs");
}

/// Whether two tiles' pixels differ anywhere inside `area` (map units) of the tile `tile` covers.
fn differ_inside(tile: fantasymapcraft_geom::GridRect, a: &fantasymapcraft_derive::Pixels, b: &fantasymapcraft_derive::Pixels, area: [f64; 4]) -> bool {
    let ((x0, y0), (x1, y1)) = (tile.min().to_mu(), tile.max().to_mu());
    let (w, hgt) = (a.width() as usize, a.height() as usize);
    let px = |x: f64, y: f64| (((x - x0.0) / (x1.0 - x0.0) * w as f64) as isize, ((y - y0.0) / (y1.0 - y0.0) * hgt as f64) as isize);
    let (lo, hi) = (px(area[0], area[1]), px(area[2], area[3]));
    (lo.1.max(0)..=hi.1.min(hgt as isize - 1)).any(|y| {
        (lo.0.max(0)..=hi.0.min(w as isize - 1)).any(|x| {
            let i = (y as usize * w + x as usize) * 4;
            a.rgba()[i..i + 4] != b.rgba()[i..i + 4]
        })
    })
}

/// The Label tool on a World map's Names layer: a click opens a text field there with the keyboard,
/// typed text and Enter add one label (drawn on the canvas tile inside its box), one undo removes
/// it; Escape in the field adds nothing; Space at the keyboard cursor opens the field too.
#[test]
fn the_label_tool_adds_a_typed_name_in_one_undo_step_and_escape_adds_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    zoom_in(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    until_drawn(&mut h);
    let at = centre(&h);
    let (_, before) = h.state().canvas_tile_at(at).expect("a tile holds the place");

    tab(&mut h, "Names");
    assert!(h.query_by_label_contains("No tools on this layer yet.").is_none(), "Names offers a tool");
    click(&mut h, "Name, tool");
    let pos = h.state().screen_of(at);
    click_at(&mut h, pos);
    assert_eq!(h.state().label_draft(), Some(""), "a click opens the field: {:?}", h.state().said());
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "the field has the keyboard");
    let field = h.get_by_role_and_label(Role::TextInput, "Name");
    assert_eq!(field.accesskit_node().role(), Role::TextInput);
    h.event(Event::Text("Harrowmere".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let added = labels(&h);
    assert_eq!(added.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["Harrowmere"], "{:?}", h.state().said());
    assert!(h.state().label_draft().is_none(), "Enter closes the field");

    // Drawn on the canvas's tile, inside its box.
    until_drawn(&mut h);
    let (tile, after) = h.state().canvas_tile_at(at).expect("a tile holds the label");
    assert!(differ_inside(tile, &before, &after, ink_box(&h, added[0].0)), "the tile shows the label inside its box");

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(labels(&h).is_empty(), "one undo removes the label");

    // Escape closes the field and adds nothing; the canvas has the keyboard again.
    click_at(&mut h, pos);
    h.event(Event::Text("Nowhere".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Escape);
    until_committed(&mut h);
    assert!(labels(&h).is_empty(), "Escape adds nothing");
    assert!(h.state().label_draft().is_none(), "Escape closes the field");
    assert!(h.get_all_by_role(Role::Canvas).any(|n| n.accesskit_node().is_focused()), "the canvas has the keyboard back");

    // The outline picked on the bar, the name being typed left as it is, is the next name's.
    h.set_size(egui::Vec2::new(1700.0, 900.0));
    h.run_steps(4);
    let pos = h.state().screen_of(at);
    click_at(&mut h, pos);
    h.event(Event::Text("Thinly".into()));
    h.run_steps(2);
    h.get_by_role_and_label(Role::ComboBox, "Outline").click();
    h.run_steps(3);
    click(&mut h, "Thin");
    h.run_steps(3);
    assert_eq!(h.state().label_draft(), Some("Thinly"), "{:?}", h.state().said());
    h.get_by_role_and_label(Role::TextInput, "Name").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let added = labels(&h)[0].0;
    let own = match h.state().session().map().unwrap().object(added).unwrap().payload() {
        Payload::Label(l) => l.overrides.halo,
        _ => None,
    };
    assert_eq!(own, Some(fantasymapcraft_tools::label::THIN_HALO), "{:?}", h.state().said());
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);

    // By keyboard: Space at the cursor opens the field there.
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "Space opens the field with the keyboard");
    h.event(Event::Text("Ash Fell".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(labels(&h).iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["Ash Fell"]);

    // The bar has it in narrower windows too, on its second row in a narrow one, and Properties among the tool's settings, as it was left.
    for width in [1280.0, 900.0] {
        h.set_size(egui::Vec2::new(width, 820.0));
        h.run_steps(4);
        let bar = h.get_by_role_and_label(Role::ComboBox, "Outline").rect();
        assert!(bar.right() < width && h.get_by_label("Put away").rect().right() < width, "at {width}: {bar:?}");
    }
    click(&mut h, "Properties ›");
    let marked = |h: &Harness<'_, Editor>, name: &str| h.get_by_label(name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(marked(&h, "Thin, outline"));
    click(&mut h, "Wide, outline");
    assert!(marked(&h, "Wide, outline") && h.state().said().is_some_and(|s| s.contains("Wide")), "{:?}", h.state().said());
    // With a colour for the next one, beside its width; without an outline there is none to colour.
    h.get_by_role_and_label(Role::TextInput, "Outline colour").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("#206068".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert!(h.state().said().is_some_and(|s| s.contains("#206068")), "{:?}", h.state().said());
    click(&mut h, "None, outline");
    assert!(h.query_by_role_and_label(Role::TextInput, "Outline colour").is_none());
    click(&mut h, "Wide, outline");
    h.set_size(egui::Vec2::new(1600.0, 900.0));
    h.run_steps(4);
    let pos = h.state().screen_of(at) + egui::vec2(0.0, 120.0);
    click_at(&mut h, pos);
    h.event(Event::Text("Mere".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let mere = labels(&h).into_iter().find(|(_, t)| t == "Mere").expect("added").0;
    let Some(Payload::Label(l)) = h.state().session().map().unwrap().object(mere).map(|o| o.payload()) else { panic!("a name") };
    assert!(l.overrides.halo_colour == Some([32, 96, 104, 255]) && l.overrides.halo.is_some());
}

/// A label added at the map's centre through `label.add`, as an agent would, and the canvas drawn.
fn with_label(m: &Machine) -> (Harness<'static, Editor>, ObjectId, [f64; 2]) {
    let mut h = m.editor();
    new_world(&mut h);
    zoom_in(&mut h);
    let at = centre(&h);
    h.state_mut().run("label.add", json!({ "text": "Harrowmere", "style": "names.default", "anchor": { "point": at } }));
    until_committed(&mut h);
    let id = labels(&h)[0].0;
    h.state_mut().keep_canvas_tile_copies(true);
    until_drawn(&mut h);
    (h, id, at)
}

/// The undo steps the session holds.
fn undo_steps(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

/// A point label's anchor x, in map units.
fn anchor_x(h: &Harness<'_, Editor>, id: ObjectId) -> f64 {
    match h.state().session().map().unwrap().object(id).map(|o| o.payload().clone()) {
        Some(Payload::Label(l)) => match l.anchor {
            LabelAnchor::Point(p) => p.to_mu().0.0,
            LabelAnchor::Curve(_) => panic!("a point label"),
        },
        _ => panic!("still a label"),
    }
}

/// A primary press at screen `from`, moves through `path` (screen points), then `before_release`,
/// then the release at the last point.
fn drag_screen(h: &mut Harness<'_, Editor>, from: egui::Pos2, path: &[egui::Pos2], before_release: impl FnOnce(&mut Harness<'_, Editor>)) {
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for p in path {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    before_release(h);
    let end = path.last().copied().unwrap_or(from);
    h.event(Event::PointerButton { pos: end, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    h.run_steps(2);
}

/// The canvas draws labels in the session's faces, and draws again when they change: the same
/// editor's tile differs inside the label's box once faces are given; a click on the label then
/// selects it (the hit index reads the new faces); a drag from it moves it, one undo step; Escape
/// during a drag cancels only the drag (the label where it was, still selected, no undo step); a
/// drag that ends where it began to within the grid adds no undo step; Properties' Text field
/// changes its text.
#[test]
fn a_canvas_label_is_drawn_in_the_sessions_faces_selected_moved_and_retyped() {
    let mut bare = Machine::new();
    bare.fonts = fantasymapcraft_derive::Fonts::none();
    let (mut h, id, at) = with_label(&bare);
    let (_, without) = h.state().canvas_tile_at(at).expect("a tile without faces");
    h.state_mut().use_fonts(crate::stand_in_fonts());
    until_drawn(&mut h);
    let (tile, with) = h.state().canvas_tile_at(at).expect("a tile with faces");
    let b = ink_box(&h, id);
    assert!(differ_inside(tile, &without, &with, b), "the tile is drawn again in the session's new faces");

    // A click on its letters selects it.
    let mid = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    until_index(&mut h);
    let pos = h.state().screen_of(mid);
    click_at(&mut h, pos);
    assert_eq!(h.state().selection(), [id], "a click on the label selects it: {:?}", h.state().said());

    // A drag from it moves it, in one undo step.
    let x0 = anchor_x(&h, id);
    let steps = undo_steps(&h);
    drag_map(&mut h, &[mid, [mid[0] + 2.0, mid[1]], [mid[0] + 6.0, mid[1]]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(anchor_x(&h, id) > x0 + 3.0, "the drag moved the label right: {x0} to {} ({:?})", anchor_x(&h, id), h.state().said());
    assert_eq!(labels(&h).len(), 1, "moved, not copied");
    assert_eq!(undo_steps(&h), steps + 1, "one undo step");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(anchor_x(&h, id), x0, "one undo puts it back");

    // Escape during a drag: the label stays, no undo step. (The press hits the label in the hit
    // index rebuilt after the undo; frames no longer wait for tiles.)
    until_index(&mut h);
    let steps = undo_steps(&h);
    let far = h.state().screen_of([mid[0] + 6.0, mid[1]]);
    drag_screen(&mut h, pos, &[pos + egui::vec2(10.0, 0.0), far], |h| press(h, Modifiers::NONE, Key::Escape));
    until_committed(&mut h);
    assert_eq!(anchor_x(&h, id), x0, "Escape left the label where it was: {:?}", h.state().said());
    assert_eq!(undo_steps(&h), steps, "a cancelled drag adds no undo step");
    assert_eq!(h.state().selection(), [id], "Escape cancelled the drag, not the selection");

    // A drag that comes back to where it began, to within a grid step: no move, no undo step.
    drag_screen(&mut h, pos, &[pos + egui::vec2(30.0, 0.0), pos + egui::vec2(0.0001, 0.0)], |_| {});
    until_committed(&mut h);
    assert_eq!(anchor_x(&h, id), x0, "the label stays");
    assert_eq!(undo_steps(&h), steps, "a move that rounds to nothing adds no undo step: {:?}", h.state().said());

    // Properties: its text, typed.
    click(&mut h, "Properties ›");
    h.get_by_label("Text").click();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("Isles".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(labels(&h)[0].1, "Isles", "{:?}", h.state().said());
}

/// Opens the Label tool's field at the map's centre and types `text` into it.
fn type_at_centre(h: &mut Harness<'_, Editor>, text: &str) {
    tab(h, "Names");
    click(h, "Name, tool");
    let pos = h.state().screen_of(centre(h));
    click_at(h, pos);
    assert_eq!(focused_label(h).as_deref(), Some("Name"), "the field has the keyboard");
    h.event(Event::Text(text.into()));
    h.run_steps(2);
}

/// A typed name is added however the field is left but by Escape: Tab out of it, a click
/// elsewhere, another layer entered by a chord while it has the keyboard, another tool taken; each
/// says it was added.
#[test]
fn a_typed_name_is_added_when_the_field_or_the_tool_is_left() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    zoom_in(&mut h);
    let mut want = Vec::new();
    let mut check = |h: &mut Harness<'_, Editor>, name: &str, how: &str| {
        until_committed(h);
        want.push(name.to_owned());
        assert_eq!(labels(h).into_iter().map(|(_, t)| t).collect::<Vec<_>>(), want, "{how}: {:?}", h.state().said());
        assert!(h.state().said().is_some_and(|s| s.contains(name)), "{how} says the label was added: {:?}", h.state().said());
    };

    type_at_centre(&mut h, "Ash Fell");
    press(&mut h, Modifiers::NONE, Key::Tab);
    check(&mut h, "Ash Fell", "Tab");

    type_at_centre(&mut h, "Brightwater");
    tab(&mut h, "Names");
    check(&mut h, "Brightwater", "a click elsewhere");

    type_at_centre(&mut h, "Cold Harbour");
    press(&mut h, Modifiers::ALT, Key::Num1);
    check(&mut h, "Cold Harbour", "another layer");

    type_at_centre(&mut h, "Dunmere");
    press(&mut h, CMD, Key::PageDown);
    check(&mut h, "Dunmere", "the next layer");

    type_at_centre(&mut h, "Eastwold");
    click(&mut h, "Pan, moves the view");
    check(&mut h, "Eastwold", "another tool");
}

/// Both save paths must commit the focused field before taking the file's snapshot.
fn save_typed_name(as_new: bool) {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/original.fmap");
    press(&mut h, CMD, Key::S);
    crate::written(&mut h);
    zoom_in(&mut h);

    type_at_centre(&mut h, "Brightwater");
    if as_new {
        m.answers.push("maps/names.fmap");
    }
    let modifiers = if as_new { CMD | Modifiers::SHIFT } else { CMD };
    press(&mut h, modifiers, Key::S);
    crate::written(&mut h);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
    assert!(h.state().label_draft().is_none(), "saving finishes the typed name");
    assert_eq!(labels(&h).into_iter().map(|(_, text)| text).collect::<Vec<_>>(), ["Brightwater"]);

    // Space starts the next name without having to take the tool again. Saving an empty
    // field must neither duplicate the previous label nor leave an edit after the save.
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"));
    let before = h.state().session().map().unwrap().semantic_hash();
    if as_new {
        m.answers.push("maps/names.fmap");
    }
    press(&mut h, modifiers, Key::S);
    crate::written(&mut h);
    h.run_steps(3);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before, "empty field adds nothing");

    let path = if as_new { "maps/names.fmap" } else { "maps/original.fmap" };
    h.state_mut().close();
    h.run_steps(2);
    assert!(h.state().session().map().is_none(), "a saved map closes without a prompt");
    h.state_mut().open_path(path);
    h.run_steps(3);
    assert_eq!(labels(&h).into_iter().map(|(_, text)| text).collect::<Vec<_>>(), ["Brightwater"], "the reopened file holds the typed name");
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
}

#[test]
fn ctrl_s_saves_the_name_being_typed_and_an_empty_field_adds_nothing() {
    save_typed_name(false);
}

#[test]
fn save_as_saves_the_name_being_typed_and_an_empty_field_adds_nothing() {
    save_typed_name(true);
}

fn replace_with_typed_name(new: bool) {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/names.fmap");
    h.state_mut().save(false);
    crate::written(&mut h);
    type_at_centre(&mut h, "Brightwater");
    if new {
        h.state_mut().new_map();
    } else {
        h.state_mut().close();
    }
    h.run_steps(2);
    assert!(asked(&h, "Save changes?"), "the typed name counts as unsaved edits (New: {new})");
    until_committed(&mut h);
    assert_eq!(labels(&h).into_iter().map(|(_, text)| text).collect::<Vec<_>>(), ["Brightwater"]);
    h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::Save);
    h.run_steps(2);
    // The departing map's saved file must hold the name, including when New replaces it.
    let mut reopened = m.editor();
    reopened.state_mut().open_path("maps/names.fmap");
    reopened.run_steps(2);
    assert_eq!(labels(&reopened).into_iter().map(|(_, text)| text).collect::<Vec<_>>(), ["Brightwater"]);
}

#[test]
fn close_adds_the_typed_name_before_asking_about_unsaved_edits() {
    replace_with_typed_name(false);
}

#[test]
fn new_adds_the_typed_name_before_asking_about_unsaved_edits() {
    replace_with_typed_name(true);
}

/// A World map whose Names layer is locked, so `label.add` refuses every typed name.
fn names_locked(m: &Machine) -> Harness<'static, Editor> {
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("layer.set_locked", json!({ "core": "world.names", "on": true }));
    until_committed(&mut h);
    h
}

/// The refused name is still in its field, the field has egui's keyboard focus, the warning says
/// why, and nothing was added.
fn kept_with_the_keyboard(h: &mut Harness<'_, Editor>, name: &str, how: &str) {
    until_committed(h);
    h.run_steps(2);
    assert_eq!(h.state().label_draft(), Some(name), "{how}: the refused name stays in its field: {:?}", h.state().said());
    assert_eq!(focused_label(h).as_deref(), Some("Name"), "{how}: the field takes the keyboard back");
    assert!(h.state().said().is_some_and(|s| s.to_lowercase().contains("lock")), "{how}: the warning says why: {:?}", h.state().said());
    assert!(labels(h).is_empty(), "{how}: nothing was added");
}

/// A name `label.add` refuses (#406) stays in its field with the keyboard, whether Enter, Tab or a
/// click elsewhere on the map left it; the click opens no new field.
#[test]
fn a_refused_name_keeps_its_text_and_the_keyboard() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    type_at_centre(&mut h, "Brightwater");
    press(&mut h, Modifiers::NONE, Key::Enter);
    kept_with_the_keyboard(&mut h, "Brightwater", "Enter");
}

#[test]
fn a_refused_name_keeps_its_text_and_the_keyboard_after_tab() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    type_at_centre(&mut h, "Brightwater");
    press(&mut h, Modifiers::NONE, Key::Tab);
    kept_with_the_keyboard(&mut h, "Brightwater", "Tab");
}

#[test]
fn a_refused_name_keeps_its_text_and_the_keyboard_after_a_map_click() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    type_at_centre(&mut h, "Brightwater");
    // A click elsewhere on the map, away from the field's card: no new field, the same text.
    let c = centre(&h);
    let pos = h.state().screen_of([c[0] - 8.0, c[1] - 8.0]);
    click_at(&mut h, pos);
    kept_with_the_keyboard(&mut h, "Brightwater", "a click on the map");
}

/// A refused name survives tool and layer switches until corrected or explicitly cancelled.
#[test]
fn a_refused_name_survives_a_tool_or_layer_switch() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    type_at_centre(&mut h, "Eastwold");
    click(&mut h, "Pan, moves the view");
    kept_with_the_keyboard(&mut h, "Eastwold", "another tool");
    assert!(h.state().said().is_some_and(|s| s.contains("Escape")), "it is said how to go on without it: {:?}", h.state().said());
    press(&mut h, Modifiers::ALT, Key::Num1);
    kept_with_the_keyboard(&mut h, "Eastwold", "another layer");
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.state().label_draft().is_none(), "Escape explicitly discards the draft");
    click(&mut h, "Pan, moves the view");
    assert!(labels(&h).is_empty());
}

/// On a busy computer a name is refused before it is known that the map cannot show it: how to go on without it stays said.
#[test]
fn how_to_leave_a_refused_name_is_not_talked_over_by_its_preview() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    h.state_mut().hold_proposals(true);
    type_at_centre(&mut h, "Eastwold");
    click(&mut h, "Pan, moves the view");
    let said = h.state().said().unwrap().to_owned();
    assert!(said.contains("Escape"), "{said}");
    h.state_mut().hold_proposals(false);
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(1);
    }
    assert_eq!(h.state().said(), Some(said.as_str()));
}

/// Nor does a name refused so and thrown away keep the next one from being told.
#[test]
fn a_name_after_a_refused_one_is_told_that_the_map_cannot_show_it() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    h.state_mut().hold_proposals(true);
    type_at_centre(&mut h, "Eastwold");
    click(&mut h, "Pan, moves the view");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().label_draft().is_none());
    type_at_centre(&mut h, "Westwold");
    h.state_mut().hold_proposals(false);
    let told = step_until(&mut h, |h| h.state().said().is_some_and(|s| s.contains("cannot be shown")));
    assert!(told, "{:?}", h.state().said());
}

/// Taken by Enter or Space from the tray, first or again while it is in hand, the tool gives the map the keyboard and says how to
/// go on; that press puts nothing on the map.
#[test]
fn the_name_tool_taken_again_goes_on() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Names");
    let mut first = None;
    for key in [Key::Enter, Key::Space, Key::Enter] {
        h.get_by_label_contains("Name, tool").focus();
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, key);
        h.run_steps(2);
        assert!(crate::canvas_focused(&h) && h.state().label_draft().is_none(), "{key:?}: {:?}", focused_label(&h));
        let said = h.state().said().map(str::to_owned);
        assert_eq!(&said, first.get_or_insert(said.clone()));
        assert!(said.is_some_and(|s| s.starts_with("Name: click")));
    }
}

/// Why a name cannot be shown while it is typed is said once, not at every letter over what else is said.
#[test]
fn why_a_typed_name_is_not_shown_is_said_once() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    type_at_centre(&mut h, "E");
    let told = |h: &mut Harness<'_, Editor>| {
        assert!(h.state_mut().wait_for_proposal(std::time::Duration::from_secs(5)));
        h.run_steps(2);
        h.state().said().unwrap_or_default().to_owned()
    };
    assert!(told(&mut h).to_lowercase().contains("lock"), "{:?}", h.state().said());
    h.state_mut().run("map.describe", serde_json::json!({}));
    let since = h.state().said().map(str::to_owned);
    h.event(Event::Text("a".into()));
    h.run_steps(2);
    told(&mut h);
    assert_eq!(h.state().said().map(str::to_owned), since);
}

#[test]
fn a_refused_name_can_be_corrected_before_switching_tools() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    type_at_centre(&mut h, "Brightwater");
    click(&mut h, "Pan, moves the view");
    kept_with_the_keyboard(&mut h, "Brightwater", "Pan");
    click(&mut h, "Name, tool");
    assert_eq!(h.state().label_draft(), Some("Brightwater"), "taking Name again keeps the refused draft");
    h.state_mut().run("layer.set_locked", json!({ "core": "world.names", "on": false }));
    until_committed(&mut h);
    click(&mut h, "Pan, moves the view");
    until_committed(&mut h);
    assert!(h.state().label_draft().is_none());
    assert_eq!(labels(&h).into_iter().map(|(_, text)| text).collect::<Vec<_>>(), ["Brightwater"]);
}

#[test]
fn opening_another_map_keeps_a_refused_name_until_discard_is_chosen() {
    let m = Machine::new();
    let mut other = m.editor();
    new_world(&mut other);
    m.answers.push("maps/other.fmap");
    other.state_mut().save(false);
    crate::written(&mut other);
    other.state_mut().close();
    drop(other);
    let mut h = names_locked(&m);
    m.answers.push("maps/names.fmap");
    h.state_mut().save(false);
    crate::written(&mut h);
    type_at_centre(&mut h, "Dunmere");
    h.state_mut().open_path("maps/other.fmap");
    h.run_steps(2);
    assert_eq!(h.state().label_draft(), Some("Dunmere"));
    assert!(h.state().session().map().unwrap().layer(CoreKind::WorldNames).unwrap().locked, "the original map stays open while discard is unanswered");
}

#[test]
fn a_refused_label_add_stops_saving_and_keeps_the_typed_name() {
    let m = Machine::new();
    let mut h = names_locked(&m);
    m.answers.push("maps/names.fmap");
    h.state_mut().save(false);
    crate::written(&mut h);
    let before = m.disk.read("names.fmap").unwrap();
    // Make a write observable even if refusing the name leaves the stored labels unchanged.
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Unsaved layer" }));
    until_committed(&mut h);
    type_at_centre(&mut h, "Brightwater");
    h.state_mut().save(false);
    assert_eq!(h.state().label_draft(), Some("Brightwater"), "refusal keeps the field");
    h.run_steps(2);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "the field takes the keyboard back");
    assert!(h.state().said().is_some_and(|s| s.to_lowercase().contains("lock")), "the warning explains the refusal: {:?}", h.state().said());
    h.state_mut().wait_for_file(std::time::Duration::from_secs(5));
    assert_eq!(m.disk.read("names.fmap").unwrap(), before, "refusal leaves the file unchanged");
}

#[test]
fn label_text_names_the_layer_row_properties_and_selection() {
    let m = Machine::new();
    let (mut h, id, _) = with_label(&m);
    tab(&mut h, "Names");
    click(&mut h, "Layers ›");
    // Expand the Names core and its user layer using the tree's keyboard.
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    let row = h
        .get_all_by_role(Role::TreeItem)
        .find(|n| n.accesskit_node().label().is_some_and(|s| s.starts_with("Harrowmere, name")))
        .expect("the layer row is named by the label text");
    row.click();
    h.run_steps(3);
    assert_eq!(h.state().selection(), [id]);
    assert!(h.state().said().unwrap_or_default().contains("Harrowmere"));
    click(&mut h, "Properties ›");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Name").accesskit_node().value().as_deref(), Some("Harrowmere"));
    // Leaving the untouched name field must not turn its derived value into a manual name.
    h.get_by_label("Text").click();
    h.run_steps(2);
    until_committed(&mut h);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("Silver Isles".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    click(&mut h, "Close");
    click(&mut h, "Properties ›");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Name").accesskit_node().value().as_deref(), Some("Silver Isles"));
}

/// Enter in the name field keeps the name shown, though it is the text's and nothing was typed: the
/// text changed later leaves it alone. It is one edit, said, and Enter again changes nothing. The
/// word that stands for no name can't be kept: that is said, with no edit (#442).
#[test]
fn enter_keeps_an_untouched_name() {
    let m = Machine::new();
    let (mut h, id, _) = with_label(&m);
    tab(&mut h, "Names");
    let b = ink_box(&h, id);
    until_index(&mut h);
    let pos = h.state().screen_of([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
    click_at(&mut h, pos);
    click(&mut h, "Properties ›");
    let stored = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().object(id).unwrap().name().to_owned();
    let followed = stored(&h);
    assert!(matches!(followed.as_str(), "" | "Label"), "{followed:?}");
    h.get_by_role_and_label(Role::TextInput, "Name").click();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(stored(&h), "Harrowmere", "Enter keeps the name shown");
    assert!(h.state().said().unwrap_or_default().contains("Kept the name “Harrowmere”"), "{:?}", h.state().said());
    let view = h.state().session().view().1;
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(h.state().session().view().1, view, "a name already kept is not stored again");
    h.get_by_label("Text").click();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("Silver Isles".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Name").accesskit_node().value().as_deref(), Some("Harrowmere"));
    for _ in 0..2 {
        h.state_mut().undo();
        until_committed(&mut h);
    }
    assert_eq!(stored(&h), followed, "one undo step for the text, one for the name");
    // A text that is the word for no name of its own can't be kept: said each time, never an edit.
    h.get_by_label("Text").click();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("Label".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let before = undo_steps(&h);
    h.get_by_role_and_label(Role::TextInput, "Name").click();
    h.run_steps(2);
    for _ in 0..2 {
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
        assert!(h.state().said().unwrap_or_default().contains("“Label” can't be kept as a name"), "{:?}", h.state().said());
    }
    assert_eq!((undo_steps(&h), stored(&h)), (before, followed), "and nothing is edited");
}

#[test]
fn leaving_name_after_editing_text_keeps_following_text() {
    let m = Machine::new();
    let (mut h, id, _) = with_label(&m);
    tab(&mut h, "Names");
    let b = ink_box(&h, id);
    until_index(&mut h);
    let pos = h.state().screen_of([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
    click_at(&mut h, pos);
    click(&mut h, "Properties ›");
    h.get_by_label("Text").click();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("Silver Isles".into()));
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "Name").click();
    h.run_steps(2);
    until_committed(&mut h);
    click(&mut h, "Close");
    until_committed(&mut h);
    assert!(matches!(h.state().session().map().unwrap().object(id).unwrap().name(), "" | "Label"));
    click(&mut h, "Properties ›");
    h.get_by_label("Text").click();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("Ash Fell".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Name").accesskit_node().value().as_deref(), Some("Ash Fell"));
    click(&mut h, "Close");
    click(&mut h, "Properties ›");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Name").accesskit_node().value().as_deref(), Some("Ash Fell"));
}

/// #490: a label whose commit brings a drawing warning (no faces to draw it in here) is said as
/// added first, the warning after it in the same message, instead of the warning alone.
#[test]
fn an_added_label_is_said_before_the_warning_its_commit_brings() {
    let mut bare = Machine::new();
    bare.fonts = fantasymapcraft_derive::Fonts::none();
    let mut h = bare.editor();
    new_world(&mut h);
    zoom_in(&mut h);
    type_at_centre(&mut h, "Harrowmere");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(labels(&h).len(), 1, "{:?}", h.state().said());
    let said = h.state().said().unwrap_or_default();
    let (added, warned) = (said.find("Added “Harrowmere”"), said.find("not drawn"));
    assert!(added == Some(0) && warned > added, "{said}");
}

/// #490: in a map kept in memory only, a rename is said with the notice its commit brings after
/// it. A rename that changes nothing (a label keeps the stored name "Label" and shows its text)
/// is said by its notice alone: "Renamed" would not be true.
#[test]
fn a_rename_is_said_with_its_commits_notice_and_one_that_changes_nothing_by_the_notice_alone() {
    use fantasymapcraft_engine::session::NOT_SAVED;
    let m = Machine::new();
    let mut h = crate::kept_in_memory(&m);
    zoom_in(&mut h);
    let at = centre(&h);
    h.state_mut().run("label.add", json!({ "text": "Harrowmere", "style": "names.default", "anchor": { "point": at } }));
    until_committed(&mut h);
    let id = labels(&h)[0].0;
    let name = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().object(id).unwrap().name().to_owned();
    h.state_mut().keep_canvas_tile_copies(true);
    until_drawn(&mut h);
    until_index(&mut h);
    let b = ink_box(&h, id);
    let pos = h.state().screen_of([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
    click_at(&mut h, pos);
    assert_eq!(h.state().selection(), [id], "{:?}", h.state().said());

    let rename = |h: &mut Harness<'_, Editor>, to: &str| {
        press(h, Modifiers::NONE, Key::F2);
        assert!(focused_label(h).is_some_and(|l| l.starts_with("Name")), "{:?}", focused_label(h));
        press(h, CMD, Key::A);
        h.event(Event::Text(to.into()));
        h.run_steps(2);
        press(h, Modifiers::NONE, Key::Enter);
        until_committed(h);
        h.state().said().unwrap_or_default().to_owned()
    };
    let said = rename(&mut h, "Label");
    assert_eq!(name(&h), "Label");
    assert!(said.contains("already has that name") && said.ends_with(NOT_SAVED) && !said.contains("Renamed"), "{said}");
    let said = rename(&mut h, "Mirewood");
    assert_eq!(name(&h), "Mirewood", "{said}");
    assert!(said.starts_with("Renamed") && said.contains("Mirewood") && said.ends_with(NOT_SAVED), "{said}");
}

/// Fix round 3 (Ember 4): Ctrl S with a name being typed, while an edit waits for an engine batch
/// out, says it waits and goes on two frames later. A name cancelled meanwhile (Escape) leaves
/// nothing for that save to add, and it is dropped: no plain save of the file follows that the
/// user did not ask for this way.
#[test]
fn a_save_said_to_wait_is_dropped_when_its_typed_name_is_cancelled() {
    use std::sync::atomic::Ordering;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/original.fmap");
    press(&mut h, CMD, Key::S);
    crate::written(&mut h);
    // A land stroke whose stored result is held on the bulk lane.
    let hold = h.state().engine_lane_hold();
    let taken = h.state().engine_lane_counts().taken[1];
    crate::paint_land(&mut h, &crate::wave([-100.0, -250.0], [150.0, -420.0], 12, 20.0), |h| {
        for _ in 0..8 {
            h.step();
            assert!(h.state_mut().wait_for_engine(crate::DRAWN_WITHIN));
        }
        hold.store(true, Ordering::SeqCst);
    });
    for _ in 0..50 {
        if h.state().engine_lane_counts().taken[1] > taken {
            break;
        }
        h.step();
    }
    assert!(h.state().engine_busy(), "the stored result is not out");
    type_at_centre(&mut h, "Brightwater");
    // Ctrl S: said, and armed for the frame after the next.
    // Save (as Ctrl S does; a step can run several frames, and the name must be cancelled on the
    // first after it): said, and to go on the frame after the next.
    h.state_mut().save(false);
    assert!(h.state().said().is_some_and(|s| s.contains("Finishing the map's work")), "{:?}", h.state().said());
    assert!(h.state().label_draft().is_some());
    // The name cancelled on the next frame, before the save goes on.
    h.key_press(Key::Escape);
    h.step();
    assert!(h.state().label_draft().is_none(), "Escape did not cancel the name");
    let mut saved = false;
    for _ in 0..10 {
        h.step();
        saved |= h.state().said().is_some_and(|s| s.contains("Saved to"));
        h.state_mut().wait_for_file(std::time::Duration::from_millis(1));
    }
    hold.store(false, Ordering::SeqCst);
    assert!(!saved, "a plain save followed the cancelled name's");
}

/// The points of the one label on the map, in map units, when it follows a line.
fn the_line(h: &Harness<'_, Editor>) -> Vec<[f64; 2]> {
    let map = h.state().session().map().unwrap();
    let [(id, _)] = labels(h)[..] else { panic!("one label: {:?}", labels(h)) };
    match map.object(id).map(|o| o.payload()) {
        Some(Payload::Label(l)) => match &l.anchor {
            LabelAnchor::Curve(points) => points.iter().map(|p| p.to_mu()).map(|(x, y)| [x.0, y.0]).collect(),
            LabelAnchor::Point(_) => panic!("the label follows no line"),
        },
        _ => panic!("still a label"),
    }
}

/// A drag with the Label tool draws the line a name follows (E5.2): the field opens with the
/// keyboard, and the name is added along what was drawn, without the hand's wobble, in one undo
/// step. Escape during the drag adds nothing and keeps
/// the tool; a drag no longer than a click's wobble is a click.
#[test]
fn a_drag_with_the_label_tool_draws_the_line_the_name_follows() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [cx, cy] = centre(&h);
    let reach = {
        let (a, b) = (h.state().screen_of([cx, cy]), h.state().screen_of([cx + 1.0, cy]));
        150.0 / f64::from(b.x - a.x)
    };
    // A hill, 300 points wide on screen and 100 high, drawn with a hand that shakes by a point.
    let hill: Vec<[f64; 2]> = (0..=40)
        .map(|i| {
            let t = f64::from(i) / 20.0 - 1.0;
            let shake = if i % 2 == 0 { reach / 150.0 } else { 0.0 };
            [cx + t * reach, cy - (1.0 - t * t) * reach * 2.0 / 3.0 + shake]
        })
        .collect();
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");

    let on_screen: Vec<egui::Pos2> = hill.iter().map(|p| h.state().screen_of(*p)).collect();
    drag_screen(&mut h, on_screen[0], &on_screen[1..], |h| press(h, Modifiers::NONE, Key::Escape));
    assert!(h.state().label_draft().is_none(), "Escape drops the line: {:?}", h.state().said());
    assert!(h.query_by_label("Put away").is_some(), "and the tool stays in hand");

    let steps = undo_steps(&h);
    drag_map(&mut h, &hill, Modifiers::NONE);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "the field opens at the line: {:?}", h.state().said());
    h.event(Event::Text("The Long Hill".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let line = the_line(&h);
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) < reach / 10.0;
    assert!(near(line[0], hill[0]) && near(line[line.len() - 1], hill[40]), "it runs from where the drag began to where it ended");
    assert!(line.iter().any(|p| near(*p, hill[20])), "over the top: {line:?}");
    assert!(line.len() < hill.len() / 2, "the wobble is gone: {} points", line.len());
    assert_eq!(undo_steps(&h), steps + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(labels(&h).is_empty(), "one undo takes the name away");

    drag_map(&mut h, &[[cx, cy], [cx + reach * 8.0 / 150.0, cy]], Modifiers::NONE);
    assert_eq!(h.state().label_draft(), Some(""), "a small slip is a click");
    h.event(Event::Text("Dot".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!((anchor_x(&h, labels(&h)[0].0) - cx).abs() < reach / 10.0, "placed where it began");
}

/// A drag with the Label tool ends only at its own release: one under way when Space
/// starts a pan, when the window loses focus or when another layer is taken opens no field, adds
/// no label and leaves no line to another tool.
#[test]
fn a_names_line_interrupted_is_dropped() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [cx, cy] = centre(&h);
    let path: Vec<[f64; 2]> = (0..20).map(|i| [cx + 20.0 * f64::from(i), cy + 5.0 * f64::from(i)]).collect();
    tab(&mut h, "Names");
    for how in ["pan", "lost", "another layer"] {
        click(&mut h, "Name, tool");
        let on_screen: Vec<egui::Pos2> = path.iter().map(|p| h.state().screen_of(*p)).collect();
        drag_screen(&mut h, on_screen[0], &on_screen[1..], |h| match how {
            "pan" => h.key_down(Key::Space),
            "lost" => h.event(Event::WindowFocused(false)),
            _ => press(h, Modifiers::ALT, Key::Num5),
        });
        h.key_up(Key::Space);
        h.run_steps(3);
        assert!(h.state().label_draft().is_none(), "{how}: {:?}", h.state().said());
        assert!(h.state().steps_points().is_empty(), "{how}: another tool takes no line");
        assert!(labels(&h).is_empty(), "{how}");
        if how == "another layer" {
            tab(&mut h, "Names");
        } else {
            click(&mut h, "Put away");
        }
    }
}

/// The line by keyboard (rule 21): Enter puts points at the cursor, Backspace takes the last back,
/// Space ends the line and opens the field; Escape drops the line first, then puts the tool away.
#[test]
fn a_names_line_is_drawn_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    h.run_steps(2);
    let go = |h: &mut Harness<'_, Editor>, key: Key| {
        for _ in 0..4 {
            press(h, Modifiers::NONE, key);
        }
    };
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Put away").is_some(), "the first Escape drops the line only: {:?}", h.state().said());

    press(&mut h, Modifiers::NONE, Key::Enter);
    go(&mut h, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Backspace);
    go(&mut h, Key::ArrowUp);
    press(&mut h, Modifiers::NONE, Key::Enter);
    go(&mut h, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "{:?}", h.state().said());
    h.event(Event::Text("Ridge".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let line = the_line(&h);
    let [a, b, c] = line[..] else { panic!("three points: {line:?}") };
    assert!(a[0] < b[0] && b[0] < c[0] && b[1] < a[1] && b[1] == c[1], "where the cursor was: {line:?}");
}

/// Properties' Alignment (R5.5): a radio group for one label, moved by the arrows with egui's
/// focus; each choice is one `label.edit`, drawn at once on the side of the point it names and
/// said, and keeps the label's size and place.
#[test]
fn a_labels_alignment_is_chosen_in_properties() {
    let m = Machine::new();
    let (mut h, id, at) = with_label(&m);
    h.state_mut().run("label.edit", json!({ "id": id.raw(), "overrides": { "size_scale": 1.5 } }));
    until_committed(&mut h);
    tab(&mut h, "Names");
    until_index(&mut h);
    let pos = h.state().screen_of(at);
    click_at(&mut h, pos);
    click(&mut h, "Properties ›");
    let steps = undo_steps(&h);
    let centred = h.get_by_label("Centre, alignment");
    assert_eq!(centred.accesskit_node().role(), Role::RadioButton);
    assert_eq!(centred.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    centred.focus();
    h.run_steps(2);

    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_committed(&mut h);
    assert_eq!(focused_label(&h).as_deref(), Some("End, alignment"));
    assert!(ink_box(&h, id)[2] <= at[0] + 1.0, "it ends at its point");
    assert_eq!(h.state().said(), Some("Alignment changed to End."));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_committed(&mut h);
    assert!(ink_box(&h, id)[0] >= at[0] - 1.0, "round to Start: it starts there");
    assert_eq!(undo_steps(&h), steps + 2);
    match h.state().session().map().unwrap().object(id).map(|o| o.payload().clone()) {
        Some(Payload::Label(l)) => assert_eq!(l.overrides.size_scale, Some(1.5), "its size is kept"),
        _ => panic!("still a label"),
    }
}

/// A name's text style (R5.5): chosen on the Label tool's bar for the name being typed and those
/// added next, and in Properties for a selected one, where it is one `label.restyle` that keeps the name's own size.
#[test]
fn a_names_style_is_chosen_for_the_next_name_and_changed_in_properties() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    zoom_in(&mut h);
    let stored = |h: &Harness<'_, Editor>| match h.state().session().map().unwrap().object(labels(h)[0].0).map(|o| o.payload().clone()) {
        Some(Payload::Label(l)) => l,
        _ => panic!("still a label"),
    };
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    let place = h.get_by_label("Place, style");
    assert_eq!(place.accesskit_node().role(), Role::RadioButton);
    assert_eq!(place.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "names are places until told otherwise");
    click(&mut h, "Region, style");
    let at = centre(&h);
    let pos = h.state().screen_of(at);
    click_at(&mut h, pos);
    // Three stems, so that the middle of the name is on a letter.
    h.event(Event::Text("III".into()));
    h.run_steps(2);
    let water = h.get_by_label("Water, style").rect().center();
    click_at(&mut h, water);
    h.run_steps(2);
    assert_eq!(h.state().label_draft(), Some("III"), "a style chosen while a name is typed is that name's: {:?}", h.state().said());
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "and typing goes on");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let water = stored(&h);
    assert_eq!(fantasymapcraft_tools::label::style_name(water.style.as_str()), "Water");
    let id = labels(&h)[0].0;
    h.state_mut().run("label.edit", json!({ "id": id.raw(), "overrides": { "size_scale": 2.0 } }));
    until_committed(&mut h);

    click(&mut h, "Put away");
    until_index(&mut h);
    let b = ink_box(&h, id);
    let pos = h.state().screen_of([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
    click_at(&mut h, pos);
    click(&mut h, "Properties ›");
    let (steps, before) = (undo_steps(&h), ink_box(&h, id));
    h.get_by_label("Water, style").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    until_committed(&mut h);
    assert_eq!(focused_label(&h).as_deref(), Some("Small place, style"));
    assert_eq!(h.state().said(), Some("Style changed to Small place."));
    let small = stored(&h);
    assert_ne!(small.style, water.style);
    assert_eq!(small.overrides.size_scale, Some(2.0), "its own size is kept");
    assert!(ink_box(&h, id)[3] - ink_box(&h, id)[1] < before[3] - before[1], "and it is drawn in the new style");
    assert_eq!(undo_steps(&h), steps + 1);
}

/// D272: every selected name's letters are made bold in one step, and one of them its style's again.
#[test]
fn the_letters_of_several_names_are_made_bold_in_one_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for (text, x) in [("Ashford", -300.0), ("Hythe", 300.0)] {
        h.state_mut().run("label.add", json!({ "text": text, "style": "names.default", "anchor": { "point": [x, 0.0] } }));
        until_committed(&mut h);
    }
    let ids: Vec<_> = labels(&h).iter().map(|l| l.0).collect();
    let weights = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        ids.iter().map(|id| if let Some(Payload::Label(l)) = map.object(*id).map(|o| o.payload()) { l.overrides.weight } else { None }).collect::<Vec<_>>()
    };
    let (thin, steps) = (ink_box(&h, ids[0]), undo_steps(&h));
    tab(&mut h, "Names");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    press(&mut h, Modifiers::COMMAND, Key::A);
    click(&mut h, "Properties ›");
    h.get_by_label("As the style, letters").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_committed(&mut h);
    assert_eq!(h.state().said(), Some("Weight: Bold."));
    assert!(weights(&h).iter().all(|w| w.is_some_and(|w| w > 0.0)), "{:?}", weights(&h));
    let bold = ink_box(&h, ids[0]);
    assert!(bold[2] - bold[0] > thin[2] - thin[0] && undo_steps(&h) == steps + 1, "{thin:?} {bold:?}");
    h.state_mut().run("label.restyle", json!({ "id": ids[0].raw(), "weight": "style" }));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(weights(&h)[0].is_none() && weights(&h)[1].is_some());
    let marked = |h: &Harness<'_, Editor>, label| h.get_by_label(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(!marked(&h, "Bold, letters") && !marked(&h, "As the style, letters"), "where they differ none is marked");
    assert!(h.query_all_by_label("Weight: mixed").next().is_some() && h.query_by_label("Mixed, letters").is_none(), "the heading says so");
    // And with a thin band of ground cleared behind them, or none, each choice one step for both.
    let halos = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let of = |id: &ObjectId| {
            if let Some(Payload::Label(l)) = map.object(*id).map(|o| o.payload()) { (l.overrides.bare, l.overrides.halo) } else { panic!("no label") }
        };
        ids.iter().map(of).collect::<Vec<_>>()
    };
    assert!(marked(&h, "As the style, outline"));
    let before = undo_steps(&h);
    click(&mut h, "Thin, outline");
    until_committed(&mut h);
    assert!(halos(&h).iter().all(|(bare, width)| !bare && width.is_some()) && marked(&h, "Thin, outline"), "{:?}", h.state().said());
    // In a colour of their own, typed, and in their style's again.
    let colours = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        ids.iter().map(|id| if let Some(Payload::Label(l)) = map.object(*id).map(|o| o.payload()) { l.overrides.halo_colour } else { None }).collect::<Vec<_>>()
    };
    h.get_by_role_and_label(Role::TextInput, "Outline colour").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("#206068".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(colours(&h).iter().all(|c| *c == Some([32, 96, 104, 255])) && undo_steps(&h) == before + 2, "{:?}", h.state().said());
    click(&mut h, "Reset Outline colour: Back to the style's");
    until_committed(&mut h);
    assert!(colours(&h).iter().all(Option::is_none) && undo_steps(&h) == before + 3, "{:?}", h.state().said());
    let before = before + 2;
    click(&mut h, "None, outline");
    until_committed(&mut h);
    assert!(h.query_by_role_and_label(Role::TextInput, "Outline colour").is_none(), "none to colour");
    assert!(halos(&h).iter().all(|now| *now == (true, None)) && undo_steps(&h) == before + 2, "{:?}", h.state().said());
    // And every other name in their style takes it, by the map: they follow it then, and there is nothing more to give.
    let give = "Use no outline for every name in the style Place";
    click(&mut h, give);
    until_committed(&mut h);
    let outlines = h.state().session().map().unwrap().look().overrides.outlines.clone();
    assert!(outlines.len() == 1 && outlines[0].width == Some(0) && undo_steps(&h) == before + 3, "{outlines:?}, {:?}", h.state().said());
    assert!(halos(&h).iter().all(|now| *now == (false, None)) && marked(&h, "As the style on this map (None), outline"));
    let said = h.state().said().unwrap_or_default();
    assert!(said.contains("2 names in the style Place changed.") && said.ends_with("Undo takes it back."), "{said}");
    assert!(h.query_by_label(give).is_none());
    // One given the very outline the map gives still has it of its own: it is let follow the map, in one step, and the map stays.
    let follow = "Let them follow the style's outline";
    h.state_mut().run("label.restyle", json!({ "id": ids[0].raw(), "halo": "none" }));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(h.query_by_label(give).is_none() && halos(&h) == [(true, None), (false, None)], "{:?}", halos(&h));
    let steps = undo_steps(&h);
    click(&mut h, follow);
    until_committed(&mut h);
    assert!(halos(&h).iter().all(|now| *now == (false, None)) && undo_steps(&h) == steps + 1);
    assert_eq!(h.state().session().map().unwrap().look().overrides.outlines, outlines);
    let said = h.state().said().unwrap_or_default();
    assert!(said.starts_with("1 name follows the style's outline now."), "{said}");
    assert!(h.query_by_label(follow).is_none());
    // One of them given its own again, they differ, and that is said in words; so with their style.
    h.state_mut().run("label.restyle", json!({ "id": ids[0].raw(), "halo": "wide", "style": "names.water" }));
    until_committed(&mut h);
    h.run_steps(2);
    for mixed in ["Weight: mixed", "Outline: mixed", "Style: mixed"] {
        assert!(h.query_all_by_label(mixed).next().is_some(), "{mixed}");
    }
    let steps = undo_steps(&h);
    click(&mut h, "Place, style");
    until_committed(&mut h);
    assert!(h.query_by_label("Style: mixed").is_none() && undo_steps(&h) == steps + 1);
    h.state_mut().run("label.restyle", json!({ "id": ids[0].raw(), "halo": "style" }));
    until_committed(&mut h);
    h.run_steps(2);
    // The look's again, for all of them.
    click(&mut h, "Back to the look's outline");
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().look().overrides.is_empty() && marked(&h, "As the style, outline"));
    assert!(h.query_by_label("Back to the look's outline").is_none());
    // What goes for the whole layer comes after everything of the selection.
    let last = h.get_by_role_and_label(Role::Button, "Delete 2").rect().bottom();
    assert!(h.get_by_role_and_label(Role::Button, "Whole layer: Names").rect().top() > last);
}

/// #782: a name dragged with Select is drawn where the drag carries it while the tiles leave it
/// out, and once let go is drawn where it was let go until the tiles have it there: it is never
/// left behind at its old place while the redraw comes.
#[test]
fn a_dragged_name_is_never_left_behind() {
    let m = Machine::new();
    let (mut h, id, _) = with_label(&m);
    h.state_mut().use_fonts(crate::stand_in_fonts());
    until_drawn(&mut h);
    let b = ink_box(&h, id);
    let mid = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
    until_index(&mut h);
    let pos = h.state().screen_of(mid);
    click_at(&mut h, pos);
    assert_eq!(h.state().selection(), [id]);
    let x0 = anchor_x(&h, id);
    let (from, to) = (h.state().screen_of(mid), h.state().screen_of([mid[0] + 6.0, mid[1]]));
    h.event(egui::Event::PointerMoved(from));
    h.step();
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        h.event(egui::Event::PointerMoved(from + (to - from) * (k as f32 / 4.0)));
        h.step();
    }
    until_drawn(&mut h);
    assert_eq!(h.state().drafts_drawn(), [id], "the name is drawn while dragged");
    // A name is drawn in map coordinates: where it is drawn is the drag's offset.
    assert!(h.state().draft_drawn_at().is_some_and(|at| at[0] > 3.0), "where the drag carries it: {:?}", h.state().draft_drawn_at());
    // Where the drawing's left edge lies, moved as it is drawn (map units).
    let left = |h: &Harness<'_, Editor>| h.state().draft_drawing().map(|g| g.covers.min().to_mu().0.0 + h.state().draft_drawn_at().map_or(0.0, |a| a[0]));
    let dragged = left(&h).expect("drawn");
    let at_rest = dragged - h.state().draft_drawn_at().map_or(0.0, |a| a[0]);
    h.state_mut().hold_canvas_tiles(true);
    h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    assert!(anchor_x(&h, id) > x0 + 3.0, "the release moved it");
    h.run_steps(4);
    assert_eq!(h.state().drafts_drawn(), [id], "drawn while its tiles are on their way");
    assert!(left(&h).is_some_and(|x| (x - dragged).abs() < (x - at_rest).abs()), "where it was let go: {:?}, dragged {dragged}", left(&h));
    h.state_mut().hold_canvas_tiles(false);
    until_drawn(&mut h);
    h.run_steps(2);
    assert!(h.state().drafts_drawn().is_empty(), "the tiles have it where it was let go");
}

/// D203: Tidy names, in the Names tab's tray, moves names that cover each other apart in one undo
/// step and says so; with a name selected it moves only that one; with nothing to do it says that.
#[test]
fn find_room_parts_names_that_cover_each_other() {
    const ROOM: &str = "Tidy names, tool";
    let m = Machine::new();
    let (mut h, first, [x, y]) = with_label(&m);
    let add_at = |h: &mut Harness<'_, Editor>, text: &str, x: f64, y: f64| {
        h.state_mut().run("label.add", json!({ "text": text, "style": "names.default", "anchor": { "point": [x, y] } }));
        until_committed(h);
        labels(h).last().unwrap().0
    };
    let second = add_at(&mut h, "Kelderford", x + 5.0, y + 3.0);
    let (third, fourth) = (add_at(&mut h, "Millbrook", x, y + 300.0), add_at(&mut h, "Fenwick", x + 4.0, y + 302.0));
    let meet = |h: &Harness<'_, Editor>, a: ObjectId, b: ObjectId| {
        let ([ax0, ay0, ax1, ay1], [bx0, by0, bx1, by1]) = (ink_box(h, a), ink_box(h, b));
        ax0 < bx1 && bx0 < ax1 && ay0 < by1 && by0 < ay1
    };
    assert!(meet(&h, first, second) && meet(&h, third, fourth));
    let (steps, place) = (undo_steps(&h), anchor_x(&h, first));

    // The name selected, alone.
    tab(&mut h, "Names");
    until_index(&mut h);
    let b = ink_box(&h, second);
    let pos = h.state().screen_of([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
    click_at(&mut h, pos);
    assert_eq!(h.state().selection(), [second]);
    click(&mut h, ROOM);
    until_committed(&mut h);
    assert!(!meet(&h, first, second) && meet(&h, third, fourth), "only the selected name moved");
    assert_eq!((undo_steps(&h), anchor_x(&h, first)), (steps + 1, place));
    assert!(h.state().said().unwrap_or_default().contains("Moved 1 name"), "{:?}", h.state().said());

    // Every name, with none selected.
    until_index(&mut h);
    click_at(&mut h, pos);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().selection().is_empty());
    click(&mut h, ROOM);
    until_committed(&mut h);
    assert!(!meet(&h, first, second) && !meet(&h, third, fourth));
    click(&mut h, ROOM);
    until_committed(&mut h);
    assert!(h.state().said().unwrap_or_default().contains("No name needed to move"), "{:?}", h.state().said());

    // A name being typed is added first, then finds room itself.
    let (x0, y0) = (anchor_x(&h, first), centre(&h)[1]);
    click(&mut h, "Name, tool");
    let on_first = h.state().screen_of([x0, y0]);
    click_at(&mut h, on_first);
    h.event(Event::Text("Sarn".into()));
    h.run_steps(2);
    click(&mut h, ROOM);
    until_committed(&mut h);
    let all = labels(&h);
    let typed = all.iter().find(|(_, text)| text == "Sarn").expect("the typed name was added").0;
    assert!(all.iter().all(|(id, _)| *id == typed || !meet(&h, typed, *id)));

    // With something else selected, no name moves.
    let fifth = add_at(&mut h, "Hythe", x, y + 300.0);
    h.state_mut().run("symbol.place", json!({ "slot": "terrain.mountain", "x": x, "y": y - 400.0 }));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    until_index(&mut h);
    press(&mut h, CMD, Key::A);
    tab(&mut h, "Names");
    assert!(!h.state().selection().is_empty() && !h.state().selection().contains(&fifth));
    let steps = undo_steps(&h);
    click(&mut h, ROOM);
    until_committed(&mut h);
    assert!(undo_steps(&h) == steps && h.state().said().unwrap_or_default().contains("No name is selected"), "{:?}", h.state().said());
}

/// A notice about a name says first what is wrong with it, in round numbers and once in the accessibility tree, and leads to it: "Show
/// it" selects it and brings it into view.
#[test]
fn a_notice_about_a_name_leads_to_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let label = serde_json::json!({"text":"The Long Water","style":"names.water","anchor":{"curve":[[-30,-700],[0,-712],[30,-700]]}});
    h.state_mut().run("label.add", label);
    until_committed(&mut h);
    until_drawn(&mut h);
    h.run_steps(3);
    let wrong = |l: &str| l.starts_with("“The Long Water” is longer than its curve, by about ");
    let told = |h: &Harness<'_, Editor>| -> Vec<String> {
        // A label's text runs are part of it.
        let labels = h.query_all_by_role(egui::accesskit::Role::Label);
        labels.filter_map(|n| n.accesskit_node().label().or(n.accesskit_node().value())).filter(|l| wrong(l)).collect()
    };
    let one = told(&h);
    assert_eq!(one.len(), 1, "{one:?} {:?}", h.state().canvas_notices());
    let about = one[0].split("about ").nth(1).and_then(|r| r.split(' ').next()).unwrap();
    assert!(about.trim_end_matches('0').len() <= 2 && about.parse::<u64>().is_ok(), "in round numbers: {about}");
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().is_some_and(|l| l.contains("warning"))).click();
    h.run_steps(4);
    assert_eq!(told(&h).len(), 1, "once, with the list open too");
    click(&mut h, "Show it");
    h.run_steps(4);
    assert_eq!(h.state().selection().len(), 1, "{:?}", h.state().said());
    let at = h.state().screen_of([0.0, -705.0]);
    assert!(h.get_by_role(egui::accesskit::Role::Canvas).rect().contains(at));
    assert!(h.query_by_label("Show it").is_none(), "the list is closed");
}

/// A name deleted while its warning is still shown: "Show it" says that it is gone.
#[test]
fn a_notice_about_a_name_deleted_since_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let label = serde_json::json!({"text":"The Long Water","style":"names.water","anchor":{"curve":[[-30,-700],[0,-712],[30,-700]]}});
    h.state_mut().run("label.add", label);
    until_committed(&mut h);
    until_drawn(&mut h);
    h.run_steps(3);
    let id = h.state().session().map().unwrap().objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Label(_))).unwrap().id();
    h.get_by(|n| n.role() == egui::accesskit::Role::Button && n.label().is_some_and(|l| l.contains("warning"))).click();
    h.run_steps(4);
    let at = h.get_by_label("Show it").rect().center();
    // Deleted, and pressed before the map is drawn without it.
    h.state_mut().run("object.delete", serde_json::json!({"ids":[id.raw()]}));
    until_committed(&mut h);
    if h.query_by_label("Show it").is_some() {
        for pressed in [true, false] {
            h.event(egui::Event::PointerMoved(at));
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
            h.step();
        }
    } else {
        panic!("the map was drawn again too soon to press it");
    }
    h.run_steps(2);
    assert_eq!(h.state().said(), Some("It is no longer on the map."));
}

/// What a name's outline gives to every name in its style is what is its own: its colour, its width or both, as the button says, and what the
/// style has of the other on this map stays. A width no choice gives is a choice of its own, and always one is marked.
#[test]
fn a_style_is_given_only_what_is_a_names_own() {
    let m = Machine::new();
    let (mut h, id, _) = with_label(&m);
    let run = |h: &mut Harness<'_, Editor>, name: &'static str, p: serde_json::Value| {
        h.state_mut().run(name, p);
        until_committed(h);
        h.run_steps(2);
    };
    let outline = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let of = |s: &str| fantasymapcraft_doc::RefId::new(s).unwrap();
        (map.look().overrides.outline(&of("names.default")), map.look().overrides.outline_colour(&of("names.default")))
    };
    let marked = |h: &Harness<'_, Editor>| {
        let on = |n: &egui_kittest::Node<'_>| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        let labels = h.query_all_by_role(Role::RadioButton).filter(on).filter_map(|n| n.accesskit_node().label());
        labels.filter(|l| l.ends_with(", outline")).collect::<Vec<_>>()
    };
    run(&mut h, "look.outline", json!({ "style": "names.default", "halo": "thin" }));
    tab(&mut h, "Names");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    press(&mut h, CMD, Key::A);
    assert_eq!(h.state().selection(), vec![id]);
    click(&mut h, "Properties ›");
    h.run_steps(2);
    assert_eq!(marked(&h), ["As the style on this map (Thin), outline"]);
    run(&mut h, "label.restyle", json!({ "id": id.raw(), "halo_colour": "#206068" }));
    h.get_by_label("Use this colour for every name in the style Place").scroll_to_me();
    h.run_steps(3);
    click(&mut h, "Use this colour for every name in the style Place");
    until_committed(&mut h);
    let (width, colour) = outline(&h);
    assert_eq!((width, colour), (Some(fantasymapcraft_tools::label::THIN_HALO), Some([32, 96, 104, 255])), "its width as it was");
    run(&mut h, "label.restyle", json!({ "id": id.raw(), "halo": 0.12 }));
    assert_eq!(marked(&h), ["Own (12 %), outline"]);
    click(&mut h, "Use this width for every name in the style Place");
    until_committed(&mut h);
    assert_eq!(outline(&h), (Some(0.12), Some([32, 96, 104, 255])), "its colour as it was");
    run(&mut h, "label.restyle", json!({ "id": id.raw(), "halo": "wide", "halo_colour": "#402010" }));
    assert_eq!(marked(&h), ["Wide, outline"]);
    assert!(h.query_by_label("Use this width and colour for every name in the style Place").is_some());
}

/// Until Chinese translation ships its font, typed names stay intact and unavailable map
/// glyphs are reported with readable code points, even when the window cannot draw them.
#[test]
fn a_chinese_name_is_kept_and_its_missing_letters_are_reported() {
    let m = Machine::new();
    let mut h = m.editor();
    // The tests' window panics at a letter it cannot draw; a person's draws a box for it.
    h.ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
    new_world(&mut h);
    type_at_centre(&mut h, "中文");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    until_drawn(&mut h);
    assert!(labels(&h).iter().any(|(_, text)| text == "中文"));
    let messages = |h: &Harness<'_, Editor>| {
        let mut nodes: Vec<_> = h.root().children().collect();
        let mut text = String::new();
        while let Some(node) = nodes.pop() {
            nodes.extend(node.children());
            for part in [node.accesskit_node().label(), node.accesskit_node().value(), node.accesskit_node().data().description().map(str::to_owned)]
                .into_iter()
                .flatten()
            {
                text.push_str(&part);
            }
        }
        text
    };
    if !messages(&h).contains("U+4E2D") {
        let notice =
            h.query_all_by_label_contains("notice").find(|node| node.accesskit_node().role() == Role::Button).expect("missing glyphs need a visible notice");
        notice.click();
        h.run_steps(3);
    }
    let shown = messages(&h);
    assert!(shown.contains("U+4E2D") && shown.contains("U+6587"), "the notice must name the unavailable characters: {shown}");
}

#[test]
fn a_typed_name_is_drawn_in_its_style_and_size_before_it_is_committed() {
    for curved in [false, true] {
        let mut m = Machine::new();
        m.size = egui::vec2(1600.0, 900.0);
        let mut h = m.editor();
        new_world(&mut h);
        tab(&mut h, "Names");
        click(&mut h, "Name, tool");
        click(&mut h, "Water, style");
        h.get_by_role_and_label(Role::SpinButton, "Size").focus();
        h.run_steps(2);
        press(&mut h, crate::CMD, Key::A);
        h.event(Event::Text("80".into()));
        press(&mut h, Modifiers::NONE, Key::Enter);
        let at = centre(&h);
        if curved {
            let points = [[at[0] - 200.0, at[1]], [at[0], at[1] - 100.0], [at[0] + 200.0, at[1]]];
            drag_map(&mut h, &points, Modifiers::NONE);
        } else {
            let pos = h.state().screen_of(at);
            click_at(&mut h, pos);
        }
        assert_eq!(focused_label(&h).as_deref(), Some("Name"), "typing starts in the accessible field");
        let before = h.state().session().map().unwrap().semantic_hash();
        let steps = undo_steps(&h);
        h.event(Event::Text("Silverwater".into()));
        h.run_steps(2);
        assert_eq!(h.state().label_draft(), Some("Silverwater"));
        for _ in 0..8 {
            if h.state().proposed_label().is_some() {
                break;
            }
            assert!(h.state_mut().wait_for_proposal(std::time::Duration::from_secs(5)));
            h.run_steps(2);
        }
        let shown = h.state().proposed_label().unwrap_or_else(|| panic!("typing must show the map lettering before Enter: {:?}", h.state().said()));
        assert_eq!(shown.style.as_str(), "names.water");
        assert!(shown.overrides.size_scale.is_some_and(|size| size < 1.0));
        assert_eq!(matches!(shown.anchor, fantasymapcraft_doc::LabelAnchor::Curve(_)), curved);
        until_drawn(&mut h);
        assert!(h.state().candidate_drawn(), "the canvas draws the proposed name");
        assert_eq!(h.state().session().map().unwrap().semantic_hash(), before, "preview does not edit the map");
        assert_eq!(undo_steps(&h), steps);
        assert_eq!(focused_label(&h).as_deref(), Some("Name"), "the accessible field keeps focus");
        h.run_steps(3);
        let field = h.get_by_role_and_label(Role::TextInput, "Name").rect();
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
        let map = h.state().session().map().unwrap();
        let id = labels(&h)[0].0;
        let ink = ink_box(&h, id);
        let (top, bottom) = (h.state().screen_of([ink[0], ink[1]]).y, h.state().screen_of([ink[2], ink[3]]).y);
        assert!(field.top() > bottom || field.bottom() < top, "the field {field:?} leaves the letters free, {top} to {bottom}");
        let Some(Payload::Label(kept)) = map.object(id).map(|o| o.payload()) else { panic!("no name kept") };
        assert_eq!(kept, &shown, "the committed lettering matches its preview");
        assert_eq!(undo_steps(&h), steps + 1);
    }
}
