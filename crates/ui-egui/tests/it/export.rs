//! Export choices are session state; all file output goes through registered engine jobs.
use super::*;
use egui::accesskit::{Role, Toggled};
use fantasymapcraft_engine::DEFERRED_JOB_ALLOWANCE;

fn field(h: &mut Harness<'_, Editor>, label: &str, value: &str) {
    h.get_by_role_and_label(Role::TextInput, label).focus();
    h.step();
    h.key_press_modifiers(CMD, Key::A);
    h.get_by_role_and_label(Role::TextInput, label).type_text(value);
    h.run_steps(2);
}

/// The four crop fields' texts, in X, Y, width, height order.
fn crop_values(h: &Harness<'_, Editor>) -> Vec<String> {
    ["X (map units)", "Y (map units)", "Width (map units)", "Height (map units)"]
        .iter()
        .map(|label| h.get_by_role_and_label(Role::TextInput, label).accesskit_node().value().unwrap_or_default())
        .collect()
}

/// The four crop fields parsed as numbers, in X, Y, width, height order.
fn crop_numbers(h: &Harness<'_, Editor>) -> [f64; 4] {
    let values = crop_values(h);
    [0, 1, 2, 3].map(|i| values[i].parse().unwrap_or(f64::NAN))
}

#[test]
fn export_pdf_sends_a4_and_names_off_and_remembers_choices() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    click(&mut h, "A4");
    assert_eq!(
        h.get_by_role_and_label(Role::TextInput, "Dots per inch (1–2400)").accesskit_node().value(),
        Some(fantasymapcraft_engine::tools::export::DEFAULT_DPI.to_string())
    );
    click(&mut h, "PDF, format");
    click(&mut h, "Include names");
    m.answers.push("map.pdf");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let (tool, p) = h.state().export_request().unwrap();
    assert_eq!(tool, "export.pdf");
    assert_eq!(p["preset"], "print_a4");
    assert_eq!(p["text"], false);
    assert_eq!(p["decorations"], true);
    assert!(p.get("dpi").is_none());
    assert!(read(&m.fs, "map.pdf").unwrap().starts_with(b"%PDF-"));
    click(&mut h, "Close");
    click(&mut h, "Export");
    assert_eq!(h.get_by_label("Include names").accesskit_node().toggled(), Some(Toggled::False));
    assert_eq!(h.get_by_label("A4").accesskit_node().toggled(), Some(Toggled::True));
}

/// D99: the sheet's 3D model has the picture width typed for it, whatever size was chosen for another
/// format before, which is there again after; it goes to a `.glb` file.
#[test]
fn a_3d_model_takes_its_pictures_width_and_no_paper_size() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    click(&mut h, "A4");
    click(&mut h, "3D model, format");
    assert!(h.query_by_label("A4").is_none(), "a model has no paper size");
    field(&mut h, "Width of the map's picture in pixels", "300");
    m.answers.push("map");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let (tool, p) = h.state().export_request().unwrap();
    assert_eq!((tool, &p["width"], p.get("preset"), p.get("dpi")), ("export.glb", &serde_json::json!(300), None, None));
    assert!(read(&m.fs, "map.glb").unwrap().starts_with(b"glTF"));
    click(&mut h, "PNG, format");
    assert_eq!(h.get_by_label("A4").accesskit_node().toggled(), Some(Toggled::True));
}

#[test]
fn export_again_is_disabled_until_success_then_repeats_the_last_file() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    assert!(h.get_by_label("Export again").accesskit_node().is_disabled());
    click(&mut h, "SVG, format");
    m.answers.push("repeat.svg");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let first = read(&m.fs, "repeat.svg").unwrap();
    assert!(!h.get_by_label("Export again").accesskit_node().is_disabled());
    assert!(h.query_by_label_contains("Repeat SVG: repeat.svg").is_some());
    click(&mut h, "PDF, format");
    h.get_by_label("Export to a file…").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(h.get_by_label("Export again").accesskit_node().is_focused());
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_for_job(&mut h);
    assert_eq!(h.state().export_request().unwrap().0, "export.again");
    assert_eq!(read(&m.fs, "repeat.svg").unwrap(), first);
    new_world(&mut h);
    if h.query_by_label("Don't save").is_some() {
        click(&mut h, "Don't save");
        set_up(&mut h);
        written(&mut h);
        until_probed(&mut h);
    }
    click(&mut h, "Export");
    assert!(h.get_by_label("Export again").accesskit_node().is_disabled(), "a new engine session has nothing to repeat");
}

/// Exports a PDF from the open sheet, the dialog answering `typed`.
fn export_pdf_to(m: &Machine, h: &mut Harness<'_, Editor>, typed: &str) {
    m.answers.push(typed);
    click(h, "Export to a file…");
}

/// #667: an export typed without its ending gets it, whatever other ending was typed; when that
/// names a file already there, the system's dialog asked about the other name, so the editor asks.
#[test]
fn an_export_name_without_its_ending_gets_it_and_a_taken_one_is_asked_about() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    click(&mut h, "PDF, format");
    export_pdf_to(&m, &mut h, "harbour.png");
    wait_for_job(&mut h);
    let first = read(&m.fs, "harbour.png.pdf").expect("written with its ending");
    assert!(read(&m.fs, "harbour.png").is_none(), "nothing under the name as typed");

    // The same name again, for a map that looks different: asked, and Escape keeps the file.
    click(&mut h, "A4");
    export_pdf_to(&m, &mut h, "harbour.png");
    assert!(h.get_by_label("Cancel").accesskit_node().is_focused(), "the question has the keyboard, on its safe answer");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().job_running() && h.query_by_label("Replace").is_none());
    assert!(h.get_by_label("Export to a file…").accesskit_node().is_focused(), "the keyboard is back in the sheet");
    assert_eq!(read(&m.fs, "harbour.png.pdf").unwrap(), first);

    export_pdf_to(&m, &mut h, "harbour.png");
    click(&mut h, "Replace");
    wait_for_job(&mut h);
    assert_ne!(read(&m.fs, "harbour.png.pdf").unwrap(), first);

    // A name typed whole was asked about by the system's dialog: not again here.
    export_pdf_to(&m, &mut h, "harbour.png.PDF");
    assert!(h.query_by_label("Replace").is_none());
    wait_for_job(&mut h);
    assert!(read(&m.fs, "harbour.png.PDF").is_some());
}

/// #667: the question whether to replace a file belongs to the map it was asked for. Once that map
/// is replaced or closed the question is gone, and a Replace answered late writes nothing.
#[test]
fn a_replace_question_goes_with_the_map_it_was_asked_for() {
    for close in [false, true] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        m.answers.push("maps/first.fmap");
        press(&mut h, CMD, Key::S);
        written(&mut h);
        click(&mut h, "Export");
        click(&mut h, "PDF, format");
        export_pdf_to(&m, &mut h, "harbour");
        wait_for_job(&mut h);
        let first = read(&m.fs, "harbour.pdf").unwrap();
        click(&mut h, "A4");
        export_pdf_to(&m, &mut h, "harbour");
        assert!(h.query_by_label("Replace").is_some());

        // The map is saved, so nothing else asks before it goes.
        if close {
            h.state_mut().close();
        } else {
            h.state_mut().run("map.new", serde_json::json!({"kind":"world", "title":"Replacement"}));
        }
        assert_ne!(h.state().session().map().map(|m| m.meta().title.as_str()), Some("Untitled"), "{:?}", h.state().said());
        h.step();
        assert!(h.query_by_label("Replace").is_none(), "the question is gone");
        h.state_mut().answer_replace(true);
        assert!(!h.state().job_running());
        assert_eq!(read(&m.fs, "harbour.pdf").unwrap(), first);
    }
}

/// #667: a map never titled suggests its file's name for an export; a titled one its title.
#[test]
fn an_export_suggests_the_files_name_until_the_map_has_a_title() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/harbour.v2.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    h.state_mut().export();
    assert_eq!(m.answers.last_export().as_deref(), Some("harbour.v2.png"));
    h.state_mut().run("map.new", serde_json::json!({"kind":"world", "title":"Old Harbour"}));
    m.answers.push("maps/other.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    h.state_mut().export();
    assert_eq!(m.answers.last_export().as_deref(), Some("Old Harbour.png"));
    // A title no file could be called: a browser takes the name suggested.
    h.state_mut().run("map.new", serde_json::json!({"kind":"world", "title":"Coast: East/West"}));
    h.state_mut().export();
    let suggested = m.answers.last_export().unwrap();
    assert!(suggested.starts_with("Coast") && fantasymapcraft_base::io::Name::new(&suggested).is_ok(), "{suggested}");
    // It may call the file otherwise, so it is not said to be written there.
    m.answers.cannot_tell();
    m.answers.push("maps/coast.png");
    h.state_mut().export();
    wait_for_job(&mut h);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("coast.png") && !said.contains("written to"), "{said}");
}

#[test]
fn export_current_view_is_an_inside_crop_smaller_than_the_map() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    click(&mut h, "SVG, format");
    // Zoom about the keyboard cursor while the canvas has focus.
    h.get_all_by_role(Role::Canvas).next().unwrap().focus();
    h.step();
    for _ in 0..5 {
        press(&mut h, CMD, Key::Plus);
    }
    click(&mut h, "Use the current view");
    m.answers.push("crop.svg");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let p = h.state().export_request().unwrap().1;
    let a = &p["area"];
    let extent = h.state().session().map().unwrap().meta().extent;
    let (lo_x, lo_y) = extent.min().to_mu();
    let (hi_x, hi_y) = extent.max().to_mu();
    let x0 = a["x0"].as_f64().unwrap();
    let x1 = a["x1"].as_f64().unwrap();
    let y0 = a["y0"].as_f64().unwrap();
    let y1 = a["y1"].as_f64().unwrap();
    assert!(x0 >= lo_x.0 && y0 >= lo_y.0 && x1 <= hi_x.0 && y1 <= hi_y.0);
    assert!((x1 - x0) * (y1 - y0) < (hi_x.0 - lo_x.0) * (hi_y.0 - lo_y.0));
    assert!(read(&m.fs, "crop.svg").is_some());
}

#[test]
fn export_refusal_shows_the_engine_reason_and_writes_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    field(&mut h, "Width in pixels", "999999");
    m.answers.push("refused.png");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    assert!(read(&m.fs, "refused.png").is_none());
    let why = h.state().said().unwrap();
    assert!(why.contains("outside the image sizes"), "{why}");
    assert!(h.get_all_by_label(why).count() >= 2, "sheet and live region retain the refusal");
    assert!(h.get_by_label("Export again").accesskit_node().is_disabled());
}

#[test]
fn export_tab_order_and_checked_states_are_accessible() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    assert!(h.get_by_label("Export to a file…").accesskit_node().is_focused());
    let order = [
        "PNG, format",
        "SVG, format",
        "PDF, format",
        "3D model, format",
        "Width in pixels",
        "Width in pixels",
        "Screen HD",
        "Screen 4K",
        "A4",
        "A3",
        "Letter",
        "Whole map, area",
        "Crop, area",
        "Use the current view",
        "Include names",
        "Include decorations",
    ];
    for label in order {
        press(&mut h, Modifiers::NONE, Key::Tab);
        let focused = h.query_by(|n| n.is_focused()).unwrap();
        assert_eq!(focused.accesskit_node().label().unwrap_or_default(), label);
    }
    for label in ["Include names", "Include decorations"] {
        assert_eq!(h.get_by_label(label).accesskit_node().toggled(), Some(Toggled::True));
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.get_by_label("Include decorations").accesskit_node().toggled(), Some(Toggled::False));
    h.get_by_label("A4").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Space);
    for label in ["A3", "Letter", "Dots per inch (1–2400)"] {
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert_eq!(h.query_by(|n| n.is_focused()).unwrap().accesskit_node().label().unwrap_or_default(), label);
    }
    h.get_by_label("Crop, area").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Space);
    for label in ["Use the current view", "X (map units)", "Y (map units)", "Width (map units)", "Height (map units)", "Include names", "Include decorations"] {
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert_eq!(h.query_by(|n| n.is_focused()).unwrap().accesskit_node().label().unwrap_or_default(), label);
    }
}

#[test]
fn export_finishing_after_adoption_names_the_previous_map_and_cannot_repeat() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // Hold the final file replacement after rendering and before the worker returns.
    // Replace the session without drawing a frame, so polling first sees the new adoption.
    m.disk.gate.arm_replace();
    h.state_mut().run("export.svg", serde_json::json!({"out":"maps/previous.svg"}));
    assert!(m.disk.gate.wait_held(), "the export is still writing the previous map");
    h.state_mut().run("map.new", serde_json::json!({"kind":"world", "title":"Replacement"}));
    h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::DontSave);
    assert_eq!(h.state().session().map().unwrap().meta().title, "Replacement");
    m.disk.gate.release();
    wait_for_job(&mut h);
    assert!(!m.disk.gate.overran());
    let said = h.state().said().unwrap().to_owned();
    assert!(said.contains("previous map") && said.contains("previous.svg"), "{said}");
    click(&mut h, "Export");
    assert!(h.get_by_label("Export again").accesskit_node().is_disabled());
    assert!(h.query_by_label_contains("written to previous.svg").is_none());
    assert!(h.state().export_request().is_none());
}

#[test]
fn export_current_view_wholly_off_map_refuses_and_keeps_the_crop() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let start = h.state().screen_of([0.0, 0.0]);
    drag_with(&mut h, PointerButton::Middle, start, Vec2::new(-10000.0, 0.0));
    click(&mut h, "Export");
    click(&mut h, "Crop, area");
    // No view overlaps the map, so choosing Crop starts from the whole map, with no error said.
    let [x, y, w, hgt] = crop_numbers(&h);
    let extent = h.state().session().map().unwrap().meta().extent;
    let (lo_x, lo_y) = extent.min().to_mu();
    let (hi_x, hi_y) = extent.max().to_mu();
    assert!(x <= lo_x.0 && y <= lo_y.0 && x + w >= hi_x.0 && y + hgt >= hi_y.0, "the fallback crop covers the whole map");
    assert!(
        !h.state().said().is_some_and(|s| s.contains("does not overlap") || s.contains("not ready")),
        "no error is shown for the fallback: {:?}",
        h.state().said()
    );
    let fields = ["X (map units)", "Y (map units)", "Width (map units)", "Height (map units)"];
    for (label, value) in fields.iter().zip(["10", "20", "30", "40"]) {
        field(&mut h, label, value);
    }
    let before: Vec<_> = fields.iter().map(|label| h.get_by_role_and_label(Role::TextInput, label).accesskit_node().value()).collect();
    click(&mut h, "Use the current view");
    let why = h.state().said().unwrap();
    assert!(why.contains("does not overlap the map"), "{why}");
    assert!(h.get_all_by_label(why).count() >= 2);
    let after: Vec<_> = fields.iter().map(|label| h.get_by_role_and_label(Role::TextInput, label).accesskit_node().value()).collect();
    assert_eq!(after, before);
    assert_eq!(h.get_by_label("Crop, area").accesskit_node().toggled(), Some(Toggled::True));
}

#[test]
fn choosing_crop_takes_the_current_view_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    // Zoom about the keyboard cursor while the canvas has focus, as in the test above.
    h.get_all_by_role(Role::Canvas).next().unwrap().focus();
    h.step();
    for _ in 0..5 {
        press(&mut h, CMD, Key::Plus);
    }
    h.get_by_label("Crop, area").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(h.get_by_label("Crop, area").accesskit_node().is_focused(), "choosing Crop by keyboard does not move focus");
    let chosen = crop_values(&h);
    click(&mut h, "Use the current view");
    assert_eq!(chosen, crop_values(&h), "choosing Crop gives what Use the current view gives");
    let [x, y, w, hgt] = crop_numbers(&h);
    let extent = h.state().session().map().unwrap().meta().extent;
    let (lo_x, lo_y) = extent.min().to_mu();
    let (hi_x, hi_y) = extent.max().to_mu();
    assert!(x >= lo_x.0 && y >= lo_y.0 && x + w <= hi_x.0 && y + hgt <= hi_y.0, "inside the map");
    assert!(w * hgt < (hi_x.0 - lo_x.0) * (hi_y.0 - lo_y.0), "smaller than the whole map");
}

#[test]
fn a_typed_crop_survives_whole_map_and_back_but_not_another_map() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    click(&mut h, "Crop, area");
    for (label, value) in ["X (map units)", "Y (map units)", "Width (map units)", "Height (map units)"].iter().zip(["10", "20", "30", "40"]) {
        field(&mut h, label, value);
    }
    let typed = crop_values(&h);
    click(&mut h, "Whole map, area");
    click(&mut h, "Crop, area");
    assert_eq!(crop_values(&h), typed, "a typed area survives Whole map and back");
    new_world(&mut h);
    if h.query_by_label("Don't save").is_some() {
        click(&mut h, "Don't save");
        set_up(&mut h);
        written(&mut h);
        until_probed(&mut h);
    }
    click(&mut h, "Export");
    let [x, y, w, hgt] = crop_numbers(&h);
    let extent = h.state().session().map().unwrap().meta().extent;
    let (lo_x, lo_y) = extent.min().to_mu();
    let (hi_x, hi_y) = extent.max().to_mu();
    assert!(x <= lo_x.0 && y <= lo_y.0 && x + w >= hi_x.0 && y + hgt >= hi_y.0, "the new map's crop covers its fitted view, not the typed area");
    assert_ne!(crop_values(&h), typed, "another map does not inherit the typed area");
}

#[test]
fn an_unsaved_change_is_exported_before_the_map_is_saved() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    assert!(land_objects(h.state()) > 0, "the change is in the committed map");
    assert_eq!(h.state().path(), None, "the map was never saved to a file");
    click(&mut h, "Export");
    click(&mut h, "SVG, format");
    m.answers.push("unsaved.svg");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let before_save = read(&m.fs, "unsaved.svg").expect("exported before saving");
    m.answers.push("maps/saved.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert!(h.state().path().is_some(), "saved now: {:?}", h.state().said());
    m.answers.push("saved.svg");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    assert_eq!(before_save, read(&m.fs, "saved.svg").expect("exported after saving"), "the export before saving drew the changed map");
}

/// Fills the open map with mountain ranges, symbols of many points, and paints over them: small
/// in memory and in its file, large as a PDF, which writes a symbol's points wherever it stands.
fn ranges_and_strokes(h: &mut Harness<'_, Editor>) {
    // The size the memory limits here were chosen at: smaller symbols stand closer, and are more.
    h.state_mut().run("map.set_scale", serde_json::json!({ "symbol_scale": 40.0 }));
    until_committed(h);
    h.state_mut().run(
        "scatter.fill",
        serde_json::json!({
            "polygon": [[[-1000.0, -1000.0], [1000.0, -1000.0], [1000.0, 1000.0], [-1000.0, 1000.0]]],
            "mix": [{"slot": "terrain.range.middle", "weight": 1}], "spacing": 0.8, "size": [0.0625, 0.0625], "keep_on_land": false, "seed": 1
        }),
    );
    until_committed(h);
    for y in [-300.0, -100.0, 100.0, 300.0] {
        paint_land(h, &wave([-300.0, y], [300.0, y + 40.0], 12, 20.0), |_| {});
        until_committed(h);
    }
    until_drawn(h);
}

/// A new World map on Empty sea, the same one each time: its seeds, and so its strokes' edges and
/// the memory its PDF needs, are fixed, where a Start by hand takes fresh ones.
fn same_world(h: &mut Harness<'_, Editor>) {
    let mut recipe = h.state().start_recipe(fantasymapcraft_doc::MapKind::World);
    recipe.land = fantasymapcraft_ui_egui::StartLand::Empty;
    recipe.map_seed = 4417;
    recipe.paper.as_mut().expect("a World start has a paper").seed = 4417;
    h.state_mut().start_map(recipe);
    set_up(h);
    written(h);
    until_probed(h);
}

/// In a browser, whose page has one thread, the editor's work takes turns with its frames: a map painted, undone and exported
/// there is the one the same strokes make with threads, to the last byte of its picture.
#[test]
fn a_map_made_without_threads_is_the_one_made_with_them() {
    fn finish(m: &Machine, h: &mut Harness<'_, Editor>) -> (fantasymapcraft_doc::SemanticHash, Vec<u8>) {
        click(h, "Undo");
        until_committed(h);
        until_drawn(h);
        m.answers.push("map.png");
        click(h, "Export");
        click(h, "Export to a file…");
        wait_for_job(h);
        let picture = read(&m.fs, "map.png").unwrap_or_else(|| panic!("no file: {:?}", h.state().said()));
        (h.state().session().map().unwrap().semantic_hash(), picture)
    }
    let in_a_browser = || {
        fantasymapcraft_ui_egui::threads::as_in_a_browser();
        let m = Machine::new();
        let mut h = m.editor();
        same_world(&mut h);
        for (a, b) in [([-320.0, -40.0], [320.0, 40.0]), ([-100.0, -300.0], [60.0, 300.0]), ([-200.0, 200.0], [300.0, 200.0])] {
            paint_land(&mut h, &wave(a, b, 24, 30.0), |_| {});
            until_committed(&mut h);
        }
        let strokes: Vec<_> = h.state().stroke_records().iter().map(|r| r.params()).collect();
        (strokes, finish(&m, &mut h))
    };
    // On a thread of its own: which way an editor works is its thread's.
    let (strokes, made) = std::thread::scope(|s| s.spawn(in_a_browser).join()).unwrap();
    let m = Machine::new();
    let mut h = m.editor();
    same_world(&mut h);
    for stroke in strokes {
        h.state_mut().run("brush.stroke", stroke);
        until_committed(&mut h);
    }
    assert!(made == finish(&m, &mut h));
}

/// What an export had while it ran.
struct Beside {
    /// The most memory reserved for it.
    reserved: u64,
    /// The fewest tiles the canvas kept beside it.
    tiles: usize,
}

/// Exports the PDF with the sheet's button.
fn export_pdf_by_button(m: &Machine, h: &mut Harness<'_, Editor>, out: &str) -> Beside {
    click(h, "Export");
    click(h, "PDF, format");
    m.answers.push(out);
    click(h, "Export to a file…");
    let mut beside = Beside { reserved: 0, tiles: usize::MAX };
    let mut watch = |h: &mut Harness<'_, Editor>| {
        let a = h.state().session().memory();
        assert!(a.held() <= h.state().session().memory_limits().budget, "{a:?}");
        beside.reserved = beside.reserved.max(a.reserved);
        beside.tiles = beside.tiles.min(h.state().canvas_tiles());
    };
    watch(h);
    let done = step_until(h, |h| {
        if !h.state().job_running() {
            return true;
        }
        watch(h);
        false
    });
    assert!(done, "the export did not finish within {DRAWN_WITHIN:?}");
    beside
}

/// #650: the editor's PDF of a map with many symbols was refused, whatever memory was free, since
/// a job off the frame had a fixed allowance. It now takes what it needs from the budget, the
/// canvas's tiles first when there is no other room, and they are drawn again as it ends. Both halves
/// export the same map: the second's budget is what the first one's took (#798).
#[test]
fn a_pdf_of_many_symbols_is_written_after_painting_and_takes_only_what_the_canvas_can_draw_again() {
    let m = Machine::new();
    let mut h = m.editor();
    same_world(&mut h);
    ranges_and_strokes(&mut h);
    let held = h.state().session().memory().held();
    let reserved = export_pdf_by_button(&m, &mut h, "roomy.pdf").reserved;
    let roomy = read(&m.fs, "roomy.pdf").unwrap_or_else(|| panic!("no PDF: {:?}", h.state().said()));
    assert!(roomy.starts_with(b"%PDF-"));
    assert!(h.state().said().unwrap().contains("written to roomy.pdf"), "{:?}", h.state().said());
    assert!(reserved > DEFERRED_JOB_ALLOWANCE * 3 / 2, "the map must need more than a job starts with: {reserved}");

    // Room for the map and the job, and next to none for the canvas beside them.
    let mut m = Machine::new();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: held + reserved + (1 << 20), history_cap: 64 << 20, ..Default::default() };
    let mut h = m.editor();
    same_world(&mut h);
    ranges_and_strokes(&mut h);
    let (before, steps) = (h.state().canvas_tiles(), h.state().session().history().undo_steps().count());
    let during = export_pdf_by_button(&m, &mut h, "tight.pdf").tiles;
    assert!(read(&m.fs, "tight.pdf").is_some(), "no PDF: {:?}", h.state().said());
    assert!(during < before, "the canvas gave up tiles: {during} of {before}");
    assert_eq!(h.state().session().history().undo_steps().count(), steps, "undo is not traded for an export");
    until_drawn(&mut h);
    assert!(h.state().canvas_tiles() > during, "they are drawn again");
}

/// The Land brush paints while a large PDF holds nearly all the memory there is.
#[test]
fn a_brush_paints_beside_a_pdf_that_holds_the_memory_left() {
    let mut m = Machine::new();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: crate::beside_packs(560 << 20), history_cap: 64 << 20, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    ranges_and_strokes(&mut h);
    written(&mut h);
    let steps = h.state().session().history().undo_steps().count();
    click(&mut h, "Export");
    click(&mut h, "PDF, format");
    m.answers.push("maps/beside.pdf");
    // Held as it replaces the file, after the second run has drawn it.
    m.disk.gate.arm_replace();
    click(&mut h, "Export to a file…");
    step_until(&mut h, |h| h.state().session().memory().reserved > DEFERRED_JOB_ALLOWANCE * 3 / 2);
    assert!(h.state().session().memory().reserved > DEFERRED_JOB_ALLOWANCE * 3 / 2, "{:?}", h.state().said());
    assert!(m.disk.gate.wait_held(), "the export is at its file");
    click(&mut h, "Close");
    paint_land(&mut h, &wave([-300.0, 400.0], [300.0, 420.0], 12, 20.0), |_| {});
    until_committed(&mut h);
    assert!(h.state().job_running() && h.state().session().memory().reserved > 0, "the stroke was painted beside the export");
    assert_eq!(h.state().session().history().undo_steps().count(), steps + 1, "{:?}", h.state().said());
    m.disk.gate.release();
    wait_for_job(&mut h);
    assert!(!m.disk.gate.overran());
    assert!(h.state().said().unwrap().contains("written to"), "{:?}", h.state().said());
}

/// A coast painted beside an export that holds the memory left has its ripples once the export has ended, as the export
/// draws them, whether the canvas found too little memory for them beside the export or only as it ended: then nothing is
/// said of it, and the last word is the export's.
#[test]
fn a_coast_painted_beside_a_pdf_has_its_ripples_when_the_memory_is_back() {
    const LEFT_OUT: &str = "Coast ripples and shallows are left out";
    // Along the coast painted.
    let painted = [[-290.0, 410.0], [-140.0, 410.0], [0.0, 410.0], [140.0, 410.0], [290.0, 410.0]];
    let m = Machine::new();
    let mut h = m.editor();
    same_world(&mut h);
    ranges_and_strokes(&mut h);
    let taken = h.state().session().memory().held() + export_pdf_by_button(&m, &mut h, "roomy.pdf").reserved;
    for late in [true, false] {
        // Room for the map, the export and a stroke, and too little for the ripples of the coast painted.
        let mut m = Machine::new();
        m.memory = fantasymapcraft_engine::MemoryLimits { budget: taken + (8 << 20), history_cap: 64 << 20, ..Default::default() };
        let mut h = m.editor();
        same_world(&mut h);
        h.state_mut().keep_canvas_tile_copies(true);
        ranges_and_strokes(&mut h);
        click(&mut h, "Export");
        click(&mut h, "PDF, format");
        m.answers.push("maps/beside.pdf");
        m.disk.gate.arm_replace();
        click(&mut h, "Export to a file…");
        assert!(step_until(&mut h, |h| h.state().session().memory().reserved > DEFERRED_JOB_ALLOWANCE * 3 / 2), "{:?}", h.state().said());
        assert!(m.disk.gate.wait_held(), "the export is at its file");
        click(&mut h, "Close");
        let hold = h.state().coast_treatment_hold();
        hold.store(late, Ordering::SeqCst);
        paint_land(&mut h, &wave([-300.0, 400.0], [300.0, 420.0], 12, 20.0), |_| {});
        until_committed(&mut h);
        if late {
            assert!(step_until(&mut h, |h| h.state().canvas_coast_working() > 0), "its ripples are begun in the memory left");
        } else {
            assert!(step_until(&mut h, |h| h.state().said().is_some_and(|s| s.contains(LEFT_OUT))), "left out, and said");
            assert!(step_until(&mut h, |h| h.state().canvas_settled().is_ok()), "the canvas is drawn as well as it can be");
            assert!(crate::edges::against_export(&h, &painted) > 0, "without them it is not as the export draws it");
        }
        m.disk.gate.release();
        wait_for_job(&mut h);
        assert!(!m.disk.gate.overran());
        hold.store(false, Ordering::SeqCst);
        // Not `until_drawn`, which works the coasts out itself with all the memory there is.
        assert!(step_until(&mut h, |h| h.state().canvas_drawn().is_ok()), "{:?}", h.state().canvas_drawn());
        assert!(h.state().said().unwrap().contains("written to"), "late: {late}: {:?}", h.state().said());
        assert_eq!(h.query_all_by_label_contains(LEFT_OUT).count(), 0, "late: {late}: no coast is left without its ripples");
        assert_eq!(crate::edges::against_export(&h, &painted), 0, "late: {late}: the coast is drawn as the export draws it");
    }
}

/// A PDF the budget cannot hold is refused in words that say what to do, and nothing is written.
#[test]
fn a_pdf_past_the_memory_budget_says_what_to_do() {
    let mut m = Machine::new();
    m.memory = fantasymapcraft_engine::MemoryLimits { budget: crate::beside_packs(200 << 20), history_cap: 64 << 20, ..Default::default() };
    let mut h = m.editor();
    new_world(&mut h);
    ranges_and_strokes(&mut h);
    export_pdf_by_button(&m, &mut h, "large.pdf");
    let why = h.state().said().unwrap();
    assert!(why.contains("Export PDF failed") && why.contains("MB is free") && why.contains("Crop"), "{why}");
    assert!(h.get_by_label("Export failed").rect().is_positive());
    assert!(h.get_all_by_label(why).count() >= 2, "in the sheet and the live region");
    assert!(read(&m.fs, "large.pdf").is_none());
    assert_eq!(h.state().session().memory().reserved, 0);
    // The same map still exports in a format that needs less.
    click(&mut h, "SVG, format");
    m.answers.push("large.svg");
    click(&mut h, "Export to a file…");
    assert!(h.query_by_label("Export failed").is_none(), "the next export takes the failure's place");
    wait_for_job(&mut h);
    assert!(read(&m.fs, "large.svg").is_some(), "{:?}", h.state().said());
}

/// A failure stays in the sheet, whatever is said after it, until the sheet is closed.
#[test]
fn a_failed_export_stays_in_the_sheet_until_it_is_closed() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    click(&mut h, "SVG, format");
    m.refuse_writes.store(true, Ordering::SeqCst);
    m.answers.push("refused.svg");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let why = h.state().said().unwrap().to_owned();
    assert!(why.contains("Export SVG failed") && why.contains("Choose another folder"), "{why}");
    let start = h.get_by_label("Export to a file…").rect();
    let format = h.get_by_role_and_label(Role::RadioGroup, "Format").rect();
    let shown = h.get_by_label("Export failed").rect();
    assert!(start.bottom() <= shown.top() && shown.bottom() <= format.top(), "beneath the button, not under the choices: {shown:?}");
    // Something else is said in the meantime.
    click(&mut h, "Crop, area");
    click(&mut h, "Use the current view");
    assert_ne!(h.state().said(), Some(why.as_str()));
    assert!(h.query_by_label(&why).is_some(), "still in the sheet");
    click(&mut h, "Close");
    assert!(h.query_by_label("Export failed: show why").is_none(), "seen and closed");
    click(&mut h, "Export");
    assert!(h.query_by_label("Export failed").is_none());
}

/// An export that fails with its sheet closed leaves a button in the status line that shows why.
#[test]
fn an_export_that_fails_behind_a_closed_sheet_is_still_there_to_see() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.disk.gate.arm_replace();
    click(&mut h, "Export");
    click(&mut h, "SVG, format");
    m.answers.push("maps/full.svg");
    click(&mut h, "Export to a file…");
    assert!(m.disk.gate.wait_held(), "the export is being written");
    click(&mut h, "Close");
    m.disk.gate.release_refused();
    wait_for_job(&mut h);
    assert!(!m.disk.gate.overran());
    let why = h.state().said().unwrap().to_owned();
    assert!(why.contains("Export SVG failed"), "{why}");
    // The next announcement takes the live region.
    press(&mut h, Modifiers::NONE, Key::B);
    assert_ne!(h.state().said(), Some(why.as_str()));
    h.get_by_label("Export failed: show why").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.get_all_by_label(&why).count() >= 2, "shown in the sheet and said again");
    assert!(h.query_by_label("Export failed: show why").is_none(), "the sheet shows it now");
}

/// Cancelling is not a failure.
#[test]
fn a_cancelled_export_is_said_and_not_called_a_failure() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.hold_writes.store(true, Ordering::SeqCst);
    click(&mut h, "Export");
    click(&mut h, "PDF, format");
    m.answers.push("stopped.pdf");
    click(&mut h, "Export to a file…");
    click(&mut h, "Cancel export");
    m.hold_writes.store(false, Ordering::SeqCst);
    wait_for_job(&mut h);
    assert!(h.state().said().unwrap().contains("cancelled"), "{:?}", h.state().said());
    assert!(h.query_by_label("Export failed").is_none(), "{:?}", h.state().said());
    assert!(read(&m.fs, "stopped.pdf").is_none());
}

/// A PDF that asked for more memory just before its map went: replacing or closing the map cancels
/// the job, so it is not run again beside a map whose session does not count it.
#[test]
fn a_pdf_that_needs_more_room_after_its_map_was_replaced_or_closed_ends_as_the_previous_maps() {
    for replaced in [true, false] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        ranges_and_strokes(&mut h);
        h.state_mut().run("export.pdf", serde_json::json!({"out": "gone.pdf"}));
        // Its first run is over and no frame has taken that up: it waits with its reservation.
        assert!(h.state_mut().wait_for_job_run(DRAWN_WITHIN));
        let reserved = h.state().session().clone().measure_memory().accounts.reserved;
        assert!(reserved >= DEFERRED_JOB_ALLOWANCE, "it needs more memory, so it was handed back: {reserved}");
        if replaced {
            h.state_mut().run("map.new", serde_json::json!({"kind": "world", "title": "Replacement"}));
            h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::DontSave);
            assert_eq!(h.state().session().map().unwrap().meta().title, "Replacement");
        } else {
            h.state_mut().close();
            h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::DontSave);
            assert!(h.state().session().map().is_none());
        }
        h.step();
        assert!(!h.state().job_running(), "it is not run again");
        let said = h.state().said().unwrap().to_owned();
        assert!(said.contains("previous map failed"), "{said}");
        assert!(read(&m.fs, "gone.pdf").is_none());
        assert!(h.query_by_label("Export failed: show why").is_none(), "cancelled by the user, so not kept as a failure");
    }
}

/// R7 B7: on a Battle map the sheet sizes an export in pixels a cell, by keyboard alone: its choice in the Size
/// group, then 70, 100 or 140 or a number typed, in the order they are shown. It goes through the registered
/// command (`px_per_cell`, no width or preset), the file is whole cells of that size, and a crop widened to whole
/// cells is announced through the live region. A World map has no such choice.
#[test]
fn a_battle_map_exports_at_pixels_a_cell_by_keyboard_and_the_widening_is_announced() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Export");
    assert!(h.query_by_label("Pixels per cell").is_none(), "a World map has no grid");
    click(&mut h, "Close");
    let battle = h.state().start_recipe(fantasymapcraft_doc::MapKind::Battle);
    h.state_mut().start_map(battle);
    h.run_steps(2);
    if h.query_by_label("Don't save").is_some() {
        click(&mut h, "Don't save");
    }
    set_up(&mut h);
    written(&mut h);
    until_probed(&mut h);
    assert_eq!(h.state().session().map().unwrap().kind(), fantasymapcraft_doc::MapKind::Battle);
    click(&mut h, "Export");
    h.get_by_label("3D model, format").focus();
    h.step();
    let focused = |h: &Harness<'_, Editor>| h.query_by(|n| n.is_focused()).unwrap().accesskit_node().label().unwrap_or_default();
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(focused(&h), "Virtual tabletop, format", "the last format, on a Battle map alone");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(focused(&h), "Pixels per cell");
    assert_eq!(h.get_by_label("Pixels per cell").accesskit_node().toggled(), Some(Toggled::True));
    assert_eq!(h.get_by_label("Width in pixels").accesskit_node().toggled(), Some(Toggled::False), "one size is chosen");
    for label in ["70", "100", "140"] {
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert_eq!(focused(&h), label);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(focused(&h), "Pixels per cell (8–1024)");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Pixels per cell (8–1024)").accesskit_node().value().as_deref(), Some("140"));
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(focused(&h), "Width in pixels", "then the other sizes");
    // A crop that is not whole cells.
    h.get_by_label("Crop, area").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Space);
    for (label, value) in [("X (map units)", "10"), ("Y (map units)", "-30"), ("Width (map units)", "100"), ("Height (map units)", "50")] {
        field(&mut h, label, value);
    }
    m.answers.push("battle.png");
    h.get_by_label("Export to a file…").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Enter);
    wait_for_job(&mut h);
    let (tool, p) = h.state().export_request().unwrap();
    assert_eq!((tool, &p["px_per_cell"], p.get("width"), p.get("preset")), ("export.png", &serde_json::json!(140), None, None));
    let png = read(&m.fs, "battle.png").unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let info = reader.next_frame(&mut vec![0; reader.output_buffer_size().unwrap()]).unwrap();
    assert!(info.width.is_multiple_of(140) && info.height.is_multiple_of(140) && info.width > 140, "whole cells: {}×{}", info.width, info.height);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("widened to whole cells"), "{said}");
}

/// R7 B9: on a Battle map the sheet writes a virtual tabletop's file, sized by its cells alone; before that it says what
/// the tabletop will see, and marks it on the map while asked to, for the area and the secret doors chosen. A World map
/// has no such format, even when it was the last one chosen.
#[test]
fn a_battle_map_exports_for_a_tabletop_after_saying_what_it_will_see() {
    let m = Machine::new();
    let mut h = m.editor();
    press(&mut h, crate::CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    let run = |h: &mut Harness<'_, Editor>, tool: &'static str, p: serde_json::Value| {
        h.state_mut().run(tool, p);
        crate::until_committed(h);
    };
    run(&mut h, "battle.room", serde_json::json!({ "corners": [[0, 0], [256, 0], [256, 256], [0, 256]] }));
    let host = crate::battle::plan(&h).unwrap().walls[0].id;
    run(&mut h, "battle.opening", serde_json::json!({ "wall": host, "at": 128, "kind": "secret_door" }));
    run(&mut h, "battle.wall", serde_json::json!({ "steps": [[512, 0], [512, 256]] }));
    click(&mut h, "Export");
    click(&mut h, "Virtual tabletop, format");
    h.run_steps(2);
    assert!(h.query_by_label("Width in pixels").is_none() && h.query_by_label("A4").is_none(), "its grid sizes it");
    assert!(h.query_by_label_contains("2 wall ends meet no other wall").is_some());
    assert!(h.query_by_label_contains("A secret door is written as plain wall").is_some());
    assert!(h.query_by_label("Stretches of wall: 5. Doors and windows: 0.").is_some());
    let marked = |h: &Harness<'_, Editor>| h.query_by_label_contains("what a virtual tabletop will see is marked").is_some();
    assert!(marked(&h));
    click(&mut h, "Show on the map what the tabletop will see");
    h.run_steps(2);
    assert!(!marked(&h));
    click(&mut h, "Show secret doors");
    h.run_steps(2);
    assert!(h.query_by_label("Stretches of wall: 6. Doors and windows: 1.").is_some());
    // A crop that is none is said, not passed over as the whole map.
    click(&mut h, "Crop, area");
    field(&mut h, "Width (map units)", "abc");
    assert!(h.query_by_label_contains("Stretches of wall").is_none() && h.query_by_label_contains("The crop needs numbers").is_some());
    click(&mut h, "Whole map, area");
    m.answers.push("cellar");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let file: serde_json::Value = serde_json::from_slice(&read(&m.fs, "cellar.uvtt").unwrap()).unwrap();
    assert_eq!((file["portals"].as_array().unwrap().len(), &file["resolution"]["pixels_per_grid"]), (1, &serde_json::json!(100)));
    assert!(h.state().said().unwrap_or_default().contains("meet no other wall"), "{:?}", h.state().said());
}
