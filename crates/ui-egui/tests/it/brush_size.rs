//! D213: size belongs to the map, including the Hand's lengths and spray footprints.
use super::*;
use egui::accesskit::Role;
use fantasymapcraft_ui_egui::canvas::brush::{Brush, Pen, units};

fn readout(h: &Harness<'_, Editor>) -> String {
    let told = format!("{} map units", units(h.state().brush_width().unwrap()));
    assert_eq!(told_size(h), told, "what the size's slider tells");
    told
}

fn footprint(h: &Harness<'_, Editor>) -> f32 {
    fn radius(shape: &egui::Shape) -> f32 {
        match shape {
            egui::Shape::Circle(c) if c.stroke.width == 3.0 => c.radius,
            egui::Shape::Vec(shapes) => shapes.iter().map(radius).fold(0.0, f32::max),
            _ => 0.0,
        }
    }
    let r = h.output().shapes.iter().map(|s| radius(&s.shape)).fold(0.0, f32::max);
    assert!(r > 0.0, "the footprint is drawn");
    r
}

fn spray_scene(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-200.0, -200.0], [200.0, -200.0], [200.0, 200.0], [-200.0, 200.0]]]}));
    until_committed(h);
    small_symbol_scene(h);
    tab(h, "Terrain");
    // The bars settle in a window this low before anything on them is clicked.
    h.run_steps(2);
    h.get_by_label_contains("Mountains brush, tool").click();
    h.run_steps(2);
    type_brush_size(h, 50.0);
}

fn change_window_and_view(h: &mut Harness<'_, Editor>) {
    let width = h.state().brush_width();
    let label = readout(h);
    let a = h.state().screen_of([0.0, 0.0]);
    let b = h.state().screen_of([1.0, 0.0]);
    let scale = f64::from((b - a).length());
    h.state_mut().canvas_look_at(Some(([40.0, -30.0], scale)));
    h.set_size(Vec2::new(1440.0, 960.0));
    h.set_pixels_per_point(2.0);
    h.run_steps(3);
    assert_eq!(h.state().brush_width(), width, "pan, window size and pixel density keep the map width");
    assert_eq!(readout(h), label);
}

fn stroke(h: &mut Harness<'_, Editor>) {
    h.state_mut().paint_pens(&[Pen::Down([-80.0, 0.0]), Pen::Move([0.0, 0.0]), Pen::Up(Some([80.0, 0.0]))]);
    until_committed(h);
    h.run_steps(2);
}

#[test]
fn land_keeps_its_map_size_when_zooming() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    let label = readout(&h);
    // #319: said as one whole sentence with the readout as shown, never lowercased into another.
    assert_eq!(said(&h), format!("Brush bigger. Brush size: {label}."), "the step is said whole");
    let radius = footprint(&h);
    stroke(&mut h);
    let before = land_outline(h.state().session().map().unwrap());
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    press(&mut h, CMD, Key::Equals);
    assert_eq!(readout(&h), label, "zoom must not change map units");
    assert!(footprint(&h) > radius, "zoom makes the footprint bigger on screen");
    stroke(&mut h);
    let records = h.state().stroke_records();
    assert_eq!(records[0].samples[0].scale, records[1].samples[0].scale, "same brush and Hand lengths on the map");
    let after = land_outline(h.state().session().map().unwrap());
    assert_eq!(before, after, "the same straight stroke after undo has the same stored outline at another zoom");
    change_window_and_view(&mut h);
    stroke(&mut h);
    assert_eq!(h.state().stroke_records().last().unwrap().samples[0].scale, records[0].samples[0].scale);
}

#[test]
fn spray_keeps_its_map_size_when_zooming() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    spray_scene(&mut h);
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    let label = readout(&h);
    let radius = footprint(&h);
    stroke(&mut h);
    press(&mut h, CMD, Key::Equals);
    assert_eq!(readout(&h), label, "zoom must not change map units");
    assert!(footprint(&h) > radius, "zoom makes the footprint bigger on screen");
    stroke(&mut h);
    change_window_and_view(&mut h);
    stroke(&mut h);
    let records = h.state().spray_records();
    assert!(!records.is_empty(), "the spray committed: {:?}", h.state().said());
    assert_eq!(records[0].params["half_width"], records[1].params["half_width"], "both spray commands paint the same width on the map");
    assert_eq!(records[0].params["half_width"], records[2].params["half_width"]);
    for record in &records[1..] {
        assert_eq!(records[0].params["samples"][0]["scale"], record.params["samples"][0]["scale"], "the spray Hand keeps its map lengths too");
    }
}

#[test]
fn a_typed_size_reads_back_after_zooming() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    type_brush_size(&mut h, 50.0);
    let label = readout(&h);
    press(&mut h, CMD, Key::Equals);
    assert_eq!(readout(&h), label);
    press(&mut h, Modifiers::SHIFT, Key::F10);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Size").accesskit_node().value().as_deref(), Some("50"));
}

#[test]
fn an_open_land_stroke_keeps_its_scale_when_the_view_or_size_changes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    h.state_mut().paint_pens(&[Pen::Down([-80.0, 0.0]), Pen::Move([0.0, 0.0])]);
    press(&mut h, CMD, Key::Equals);
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    h.state_mut().paint_pens(&[Pen::Move([40.0, 0.0]), Pen::Up(Some([80.0, 0.0]))]);
    until_committed(&mut h);
    let records = h.state().stroke_records();
    let samples = &records.last().unwrap().samples;
    assert!(samples.iter().all(|s| s.scale == samples[0].scale), "every sample keeps the pen-down scale");
}

#[test]
fn an_open_spray_keeps_its_width_and_hand_scale() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    spray_scene(&mut h);
    let width = h.state().brush_width().unwrap();
    h.state_mut().paint_pens(&[Pen::Down([-80.0, 0.0]), Pen::Move([0.0, 0.0])]);
    press(&mut h, CMD, Key::Equals);
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    h.state_mut().paint_pens(&[Pen::Move([40.0, 0.0])]);
    h.run_steps(12); // Let the preview include the sample taken after the view changed.
    h.state_mut().paint_pens(&[Pen::Up(None)]);
    until_committed(&mut h);
    let records = h.state().spray_records();
    assert!(!records.is_empty(), "the spray committed: {:?}", h.state().said());
    let params = &records.last().unwrap().params;
    assert_eq!(params["half_width"].as_f64().unwrap() * 2.0, width);
    let samples = params["samples"].as_array().unwrap();
    assert!(samples.len() >= 3, "the committed preview includes both sides of the zoom");
    assert!(samples.iter().all(|s| s["scale"] == samples[0]["scale"]), "every sample keeps the pen-down Hand scale");
}

fn fresh_map(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("map.new", serde_json::json!({"kind":"world"}));
    h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::DontSave);
}

#[test]
fn the_default_is_taken_from_fit_before_opening_zoom() {
    let m = Machine::new();
    let mut large = m.editor();
    fresh_map(&mut large);
    large.run_steps(3);
    press(&mut large, Modifiers::NONE, Key::B);
    let large_width = large.state().brush_width().unwrap();
    let mut small = m.editor();
    small.set_size(Vec2::new(900.0, 620.0));
    fresh_map(&mut small);
    small.run_steps(3);
    press(&mut small, Modifiers::NONE, Key::B);
    assert!(small.state().brush_width().unwrap() > large_width, "a smaller Fit needs more map units per recipe pixel");
    let mut zoomed = m.editor();
    new_world(&mut zoomed);
    zoomed.event(Event::PointerMoved(Pos2::new(600.0, 400.0)));
    zoomed.step();
    fresh_map(&mut zoomed);
    zoomed.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        phase: egui::TouchPhase::Move,
        delta: Vec2::new(0.0, 4.0),
        modifiers: Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    });
    zoomed.run_steps(3);
    press(&mut zoomed, Modifiers::NONE, Key::B);
    assert_eq!(zoomed.state().brush_width().unwrap(), large_width, "opening wheel input cannot choose the default");
    let mut supplied = m.editor();
    fresh_map(&mut supplied);
    supplied.state_mut().canvas_look_at(Some(([0.0, 0.0], 4.0)));
    supplied.run_steps(3);
    press(&mut supplied, Modifiers::NONE, Key::B);
    assert_eq!(supplied.state().brush_width().unwrap(), large_width, "a supplied view still uses the hypothetical Fit");
}

#[test]
fn density_changes_cannot_reverse_bracket_steps() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    type_brush_size(&mut h, f64::MAX);
    let big = h.state().brush_width().unwrap();
    h.set_pixels_per_point(2.0);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    assert!(h.state().brush_width().unwrap() >= big);
    assert!(said(&h).contains("as big as it goes"));
    spray_scene(&mut h);
    h.set_pixels_per_point(1.0);
    h.run_steps(3);
    type_brush_size(&mut h, f64::MIN_POSITIVE);
    let small = h.state().brush_width().unwrap();
    h.set_pixels_per_point(2.0);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::OpenBracket);
    assert!(h.state().brush_width().unwrap() <= small);
    assert!(said(&h).contains("as small as it goes"));
}

#[test]
fn another_map_takes_its_own_default() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    let default = h.state().brush_width().unwrap();
    type_brush_size(&mut h, default * 3.0);
    fresh_map(&mut h);
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::B);
    assert_eq!(h.state().brush_width().unwrap(), default);
}

#[test]
fn the_footprint_keeps_the_open_strokes_width() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for brush in ["Land", "Sea", "Mountains"] {
        if brush == "Mountains" {
            spray_scene(&mut h);
        } else if brush == "Land" {
            press(&mut h, Modifiers::NONE, Key::B);
        } else {
            h.get_by_label_contains("Eraser, tool").click();
            h.run_steps(2);
        }
        h.state_mut().paint_pens(&[Pen::Down([0.0, 0.0]), Pen::Move([20.0, 0.0])]);
        h.run_steps(2);
        let before = footprint(&h);
        let width = h.state().brush_width().unwrap();
        press(&mut h, Modifiers::NONE, Key::CloseBracket);
        assert!(h.state().brush_width().unwrap() > width);
        assert_eq!(footprint(&h), before, "{brush}: cursor follows the open stroke");
        h.state_mut().paint_pens(&[Pen::Up(None)]);
        until_committed(&mut h);
        h.run_steps(2);
        assert!(footprint(&h) > before, "{brush}: the next width returns at pen-up");
    }
}

#[test]
fn spray_hand_at_fit_uses_physical_pixels() {
    let mut m = Machine::new();
    m.pixels_per_point = 2.0;
    let mut h = m.editor();
    new_world(&mut h);
    spray_scene(&mut h);
    stroke(&mut h);
    let records = h.state().spray_records();
    let params = &records.last().unwrap().params;
    let radius = params["half_width"].as_f64().unwrap();
    let scale = params["samples"][0]["scale"].as_f64().unwrap();
    // The recipe's reference radius is in points, while the Hand is in physical pixels.
    let expected = radius / fantasymapcraft_ui_egui::canvas::spray::RADIUS_PT / 2.0;
    assert!((scale - expected).abs() < expected * 1e-10);
}

#[test]
fn brackets_before_the_first_canvas_do_not_announce_a_discarded_size() {
    let m = Machine::new();
    let mut h = m.editor();
    h.set_size(Vec2::new(900.0, 100.0));
    fresh_map(&mut h);
    h.run_steps(3);
    for key in [Key::B, Key::CloseBracket] {
        h.event(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        h.event(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    }
    h.step();
    assert!(said(&h).contains("ready after the canvas opens"), "{}", said(&h));
    h.set_size(Vec2::new(900.0, 620.0));
    h.run_steps(3);
    let width = h.state().brush_width();
    h.run_steps(3);
    assert_eq!(h.state().brush_width(), width);
}

/// Takes `brush` from its layer's tray, the pointer over the canvas so its footprint is drawn.
pub(crate) fn take_brush(h: &mut Harness<'_, Editor>, brush: Brush) {
    tab(h, brush.core().english_name());
    h.get_by_label_contains(&format!("{}, tool", brush.name())).click();
    h.run_steps(2);
    over_canvas(h);
}

fn over_canvas(h: &mut Harness<'_, Editor>) {
    h.event(Event::PointerMoved(Pos2::new(600.0, 400.0)));
    h.run_steps(2);
}

/// Switches Keep size on screen on the context bar, by keyboard.
fn switch_keep(h: &mut Harness<'_, Editor>) {
    h.get_by_role_and_label(Role::CheckBox, "Keep size on screen").focus();
    press(h, Modifiers::NONE, Key::Space);
    over_canvas(h);
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs())
}

#[test]
fn kept_on_screen_every_size_follows_the_zoom_and_comes_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let brushes = [Brush::Land, Brush::Sea, Brush::River, Brush::Mountains, Brush::Biome];
    for (i, brush) in brushes.into_iter().enumerate() {
        take_brush(&mut h, brush);
        let (circle, width) = (f64::from(footprint(&h)), h.state().brush_width().unwrap());
        if i == 0 {
            assert!(!h.state().keeps_size_on_screen(), "off by default");
            switch_keep(&mut h);
            assert!(h.state().keeps_size_on_screen());
            assert!(said(&h).contains("Keep size on screen: on"), "{}", said(&h));
        }
        assert_eq!(h.state().brush_width().unwrap(), width, "{brush:?}: switching it on changes nothing");
        assert_eq!(f64::from(footprint(&h)), circle);

        h.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            phase: egui::TouchPhase::Move,
            delta: Vec2::new(0.0, 4.0),
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        });
        for _ in 0..12 {
            h.step();
            assert!(close(f64::from(footprint(&h)), circle), "{brush:?}: the circle holds in every frame of a wheel zoom");
        }
        assert!(h.state().brush_width().unwrap() < width, "{brush:?}: zoomed in, the size on the map is smaller");
        readout(&h);
        // Fit again: the zoom it was switched on at.
        h.state_mut().canvas_look_at(None);
        h.run_steps(3);
        assert!(
            close(h.state().brush_width().unwrap(), width),
            "{brush:?}: back at that zoom, its size is back: {} not {width}",
            h.state().brush_width().unwrap()
        );
        assert!(close(f64::from(footprint(&h)), circle));
    }

    press(&mut h, CMD, Key::Equals);
    let (circle, width) = (footprint(&h), h.state().brush_width().unwrap());
    switch_keep(&mut h);
    assert_eq!((footprint(&h), h.state().brush_width().unwrap()), (circle, width), "switching it off changes nothing");
    press(&mut h, CMD, Key::Equals);
    assert_eq!(h.state().brush_width().unwrap(), width, "off, the size stays on the map again");
    assert!(footprint(&h) > circle);
}

#[test]
fn a_size_kept_on_screen_comes_back_after_a_limit() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    take_brush(&mut h, Brush::Land);
    switch_keep(&mut h);
    for brush in [Brush::Land, Brush::River, Brush::Mountains, Brush::Biome] {
        take_brush(&mut h, brush);
        press(&mut h, CMD, Key::Equals);
        // The most it can be, then a step less, at this zoom: the size chosen.
        type_brush_size(&mut h, f64::MAX);
        let most = h.state().brush_width().unwrap();
        press(&mut h, Modifiers::NONE, Key::OpenBracket);
        let (chosen, circle) = (h.state().brush_width().unwrap(), f64::from(footprint(&h)));
        assert!(chosen < most);
        for _ in 0..4 {
            press(&mut h, CMD, Key::Minus);
        }
        assert!(close(h.state().brush_width().unwrap(), most), "{brush:?}: no bigger than its most");
        assert!(f64::from(footprint(&h)) < circle * 0.99, "{brush:?}: at its limit the circle stops following");
        for _ in 0..4 {
            press(&mut h, CMD, Key::Equals);
        }
        assert!(close(h.state().brush_width().unwrap(), chosen), "{brush:?}: the size chosen is back");
        press(&mut h, CMD, Key::Equals);
        assert!(close(f64::from(footprint(&h)), circle), "{brush:?}: and goes on following");
    }
}

#[test]
fn a_stroke_under_way_keeps_its_size_when_sizes_follow_the_zoom() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    take_brush(&mut h, Brush::Land);
    switch_keep(&mut h);
    for brush in [Brush::Land, Brush::River] {
        take_brush(&mut h, brush);
        let (circle, width) = (footprint(&h), h.state().brush_width().unwrap());
        h.state_mut().paint_pens(&[Pen::Down([-80.0, 0.0]), Pen::Move([0.0, 0.0])]);
        press(&mut h, CMD, Key::Equals);
        assert_eq!(h.state().brush_width().unwrap(), width, "{brush:?}: the stroke keeps its size on the map");
        assert!(footprint(&h) > circle, "{brush:?}: and its circle says so");
        h.state_mut().paint_pens(&[Pen::Up(Some([80.0, 0.0]))]);
        until_committed(&mut h);
        h.run_steps(2);
        assert!(h.state().brush_width().unwrap() < width, "{brush:?}: the next stroke has the size kept on the screen");
        assert!(close(f64::from(footprint(&h)), f64::from(circle)));
    }
}

#[test]
fn the_brushs_controls_fit_the_context_bar_in_the_least_window() {
    let m = Machine::new();
    let mut h = m.editor();
    // The app's least window (`apps/fantasymapcraft`).
    h.set_size(Vec2::new(800.0, 560.0));
    new_world(&mut h);
    for brush in [Brush::Land, Brush::Sea, Brush::Biome, Brush::River] {
        take_brush(&mut h, brush);
        let right = h.get_by_role_and_label(Role::Button, "Properties ›").rect();
        let left = h.get_by_role_and_label(Role::Button, "Layers ›").rect();
        assert!(right.right() <= 800.0, "{brush:?}: {right:?}");
        let size = if brush == Brush::River { "River width" } else { "Brush size" };
        for (role, name) in [(Role::Slider, size), (Role::SpinButton, size), (Role::CheckBox, "Keep size on screen"), (Role::Button, "Put away")] {
            let rect = h.get_by_role_and_label(role, name).rect();
            // Left of the side panel's buttons, or on a row below theirs where the bar wraps.
            let whole = rect.right() <= left.left() || rect.top() >= right.bottom() && rect.right() <= 800.0;
            assert!(whole, "{brush:?}: {name} at {rect:?} is cut off");
        }
    }
}

/// Screen points per map unit, as drawn.
fn zoom(h: &Harness<'_, Editor>) -> f64 {
    f64::from((h.state().screen_of([1000.0, 0.0]) - h.state().screen_of([0.0, 0.0])).length()) / 1000.0
}

#[test]
fn a_stroke_begun_as_the_map_zooms_has_the_size_of_the_circle_drawn() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    spray_scene(&mut h);
    switch_keep(&mut h);
    for brush in [Brush::Land, Brush::Mountains] {
        take_brush(&mut h, brush);
        let before = zoom(&h);
        let pos = Pos2::new(600.0, 400.0);
        let button = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            phase: egui::TouchPhase::Move,
            delta: Vec2::new(0.0, 4.0),
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        });
        h.event(button(true));
        h.step();
        assert!(zoom(&h) > before, "{brush:?}: zoomed in the frame of the press");
        let drawn = f64::from(footprint(&h)) / zoom(&h);
        h.step();
        assert!(close(f64::from(footprint(&h)) / zoom(&h), drawn), "{brush:?}: the open stroke has the width of the circle");
        for x in [620.0, 640.0, 660.0] {
            h.event(Event::PointerMoved(Pos2::new(x, 400.0)));
            h.step();
        }
        h.event(Event::PointerButton { pos: Pos2::new(660.0, 400.0), button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        until_committed(&mut h);
        if brush == Brush::Mountains {
            let half = h.state().spray_records().last().expect("sprayed").params["half_width"].as_f64().unwrap();
            assert!(close(half, drawn), "the width recorded, {half}, is the circle's, {drawn}");
        }
    }
}

#[test]
fn a_zoom_to_another_display_keeps_the_circle_and_the_size_alike_at_a_limit() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    take_brush(&mut h, Brush::Mountains);
    switch_keep(&mut h);
    type_brush_size(&mut h, f64::MAX);
    press(&mut h, CMD, Key::Minus);
    let at_limit = h.state().brush_width().unwrap();
    // Where the canvas is on the denser display too, whose window is half as large in points.
    h.event(Event::PointerMoved(Pos2::new(300.0, 170.0)));
    h.step();
    h.set_pixels_per_point(2.0);
    h.step();
    assert!(h.state().brush_width().unwrap() > at_limit * 1.01, "the limit moved with the density");
    assert!(close(2.0 * f64::from(footprint(&h)) / zoom(&h), h.state().brush_width().unwrap()), "the circle has this frame's limit");
}

#[test]
fn shortening_the_context_bar_keeps_the_keyboard_on_its_control() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for brush in [Brush::Land, Brush::Mountains] {
        h.set_size(Vec2::new(1600.0, 820.0));
        h.run_steps(2);
        take_brush(&mut h, brush);
        for (role, control) in [(Role::Slider, "Brush size"), (Role::CheckBox, "Keep size on screen"), (Role::Button, "Properties ›")] {
            h.get_by_role_and_label(role, control).focus();
            for width in (800..=1600).rev().step_by(40).chain([1600]) {
                h.set_size(Vec2::new(width as f32, 820.0));
                h.run_steps(2);
                assert_eq!(focused_label(&h).as_deref(), Some(control), "{brush:?}, {width} wide: the keyboard stays");
            }
        }
    }
    // A second terrain layer puts "Into: …" on a spray brush's bar, before its controls (#674).
    h.set_size(Vec2::new(1600.0, 820.0));
    take_brush(&mut h, Brush::Mountains);
    h.get_by_role_and_label(Role::Button, "Put away").focus();
    h.run_steps(2);
    h.state_mut().run("layer.add", serde_json::json!({"core": "world.terrain", "name": "Ruins"}));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(h.query_by_label_contains("Into: ").is_some(), "the bar names the layer");
    assert_eq!(focused_label(&h).as_deref(), Some("Put away"), "two terrain layers: the keyboard stays");
}
