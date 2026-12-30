//! The context bar in a narrow window (800 pt) and with enlarged text (#674).

use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT, Queryable};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::Brush;

use crate::{Machine, click, click_at, click_map, focused_label, new_world, press, tab, until_committed, until_index};

fn spray_scene(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-200.0, -200.0], [200.0, -200.0], [200.0, 200.0], [-200.0, 200.0]]] }));
    until_committed(h);
    crate::small_symbol_scene(h);
}

fn take_tray_entry(h: &mut Harness<'_, Editor>, layer_key: Key, label_prefix: &str) {
    press(h, Modifiers::ALT, layer_key);
    for _ in 0..16 {
        if focused_label(h).as_deref().is_some_and(|l| l.starts_with(label_prefix)) {
            press(h, Modifiers::NONE, Key::Enter);
            return;
        }
        press(h, Modifiers::NONE, Key::Tab);
    }
    panic!("tray entry {label_prefix:?} not found via Tab on {layer_key:?}; focused={:?}", focused_label(h));
}

/// The context bar's own rectangle as its toolbar gives it, within the window's width. (In a low window its rows scroll:
/// `large_text` checks that each can be brought into sight.)
fn bar_rect(h: &Harness<'_, Editor>) -> Rect {
    let bar = h.get_by_role_and_label(Role::Toolbar, "Context bar").rect();
    bar.intersect(Rect::from_x_y_ranges(h.ctx.content_rect().x_range(), bar.y_range()))
}

/// Every node of the bar's toolbar that has bounds: its role, name and rectangle.
fn bar_controls(h: &Harness<'_, Editor>) -> Vec<(Role, String, Rect)> {
    h.get_by_role_and_label(Role::Toolbar, "Context bar")
        .query_all_by(|n| n.bounding_box().is_some())
        .map(|n| {
            let a = n.accesskit_node();
            let label = a.label().or(a.value()).unwrap_or_default().to_owned();
            (a.role(), label, n.rect())
        })
        .collect()
}

/// The toolbar's nodes that do not lie inside the bar's own rectangle.
fn outside_the_bar(h: &Harness<'_, Editor>) -> Vec<String> {
    let bar = bar_rect(h).expand(0.5);
    bar_controls(h)
        .into_iter()
        .filter(|(_, _, r)| !bar.contains_rect(*r))
        .map(|(role, label, r)| format!("{role:?} {label:?} at {r:?} outside {bar:?}"))
        .collect()
}

fn assert_bar_inside_and_last_clickable(h: &mut Harness<'_, Editor>, name: &str, failures: &mut Vec<String>) {
    let win = h.ctx.content_rect();
    failures.extend(outside_the_bar(h).into_iter().map(|f| format!("{name}: {f}")));
    let properties_open =
        |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::Button, "Properties ›").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    let was_open = properties_open(h);
    // In a low window the bar's rows scroll: the keyboard brings the last into sight.
    h.get_by_role_and_label(Role::Button, "Properties ›").focus();
    h.run_steps(2);
    let props = h.get_by_role_and_label(Role::Button, "Properties ›");
    let props_rect = props.rect();
    if props_rect.right() <= win.right() + 0.5 && props_rect.bottom() <= win.bottom() + 0.5 {
        props.hover();
        h.step();
        h.get_by_role_and_label(Role::Button, "Properties ›").click();
        h.run_steps(2);
        let now_open = properties_open(h);
        if now_open == was_open {
            failures.push(format!("{name}: clicking Properties › at {props_rect:?} (win={win:?}) did not toggle the sheet; bar={:?}", bar_controls(h)));
        }
        if now_open {
            h.get_by_role_and_label(Role::Button, "Properties ›").click();
            h.run_steps(2);
        }
    }
}

fn check_all_tools(h: &mut Harness<'_, Editor>, tag: &str, failures: &mut Vec<String>) {
    // Brushes: Land, Sea, River, Mountains, Hills, Forests, Scatter
    for brush in [Brush::Land, Brush::Sea] {
        take_tray_entry(h, Key::Num2, &format!("{}, tool", brush.name()));
        assert_bar_inside_and_last_clickable(h, &format!("{tag} {}", brush.name()), failures);
    }
    take_tray_entry(h, Key::Num3, "Paint river, tool");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} River brush"), failures);

    for brush in [Brush::Mountains, Brush::Hills, Brush::Forests] {
        take_tray_entry(h, Key::Num4, &format!("{}, tool", brush.name()));
        assert_bar_inside_and_last_clickable(h, &format!("{tag} {}", brush.name()), failures);
    }
    take_tray_entry(h, Key::Num4, "Scatter brush, tool");
    if h.query_by_role_and_label(Role::Button, "Close").is_some() {
        crate::fill::click_symbol(h, "Conifer,");
        h.run_steps(2);
        click(h, "Close");
    }
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Scatter brush"), failures);

    // Point tools: Road, River by points, Realm, Fill, Land polygon
    take_tray_entry(h, Key::Num5, "Road, tool");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Road"), failures);

    take_tray_entry(h, Key::Num3, "River by points, tool");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} River by points"), failures);

    take_tray_entry(h, Key::Num6, "Realm, tool");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Realm"), failures);

    take_tray_entry(h, Key::Num4, "Fill with symbols, tool");
    if h.query_by_label("Close").is_some() {
        click(h, "Close");
    }
    assert!(h.query_by_label("Fill").is_some(), "{tag}: Fill tool should be active");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Fill"), failures);

    take_tray_entry(h, Key::Num2, "Land by points, tool");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Land polygon"), failures);

    // Placing a symbol
    take_tray_entry(h, Key::Num4, "Symbols, tool");
    h.get_all_by_role(Role::ListBoxOption).next().unwrap().click();
    h.run_steps(2);
    click(h, "Close");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Placing a symbol"), failures);

    // Label tool
    take_tray_entry(h, Key::Num7, "Name, tool");
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Label"), failures);

    // Select, Point editing, Pan
    press(h, Modifiers::NONE, Key::V);
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Select"), failures);

    until_index(h);
    click_map(h, [0.0, 0.0], Modifiers::NONE);
    press(h, Modifiers::NONE, Key::E);
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Point editing"), failures);

    press(h, Modifiers::NONE, Key::V);
    // Pan is on the tray right after Select.
    press(h, Modifiers::ALT, Key::Num2);
    press(h, Modifiers::SHIFT, Key::Tab);
    if focused_label(h).as_deref() != Some("Pan, moves the view") {
        // Select is before Land brush; Shift+Tab twice reaches Pan if Select is in between.
        for _ in 0..10 {
            if focused_label(h).as_deref() == Some("Pan, moves the view") {
                break;
            }
            press(h, Modifiers::SHIFT, Key::Tab);
        }
    }
    assert_eq!(focused_label(h).as_deref(), Some("Pan, moves the view"));
    press(h, Modifiers::NONE, Key::Enter);
    assert_bar_inside_and_last_clickable(h, &format!("{tag} Pan"), failures);
}

#[test]
fn every_tool_fits_at_800_and_enlarged_text() {
    let m = Machine::new();
    let mut h = m.editor();
    h.set_size(Vec2::new(800.0, 560.0));
    new_world(&mut h);
    spray_scene(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class": "road", "steps": [[-100.0, 0.0], [100.0, 0.0]]}));
    until_committed(&mut h);

    let mut failures = Vec::new();
    check_all_tools(&mut h, "800x560@1x", &mut failures);

    // Enlarge text styles to 200% (WCAG 1.4.4 / OS Large Text).
    h.ctx.global_style_mut(|s| {
        for f in s.text_styles.values_mut() {
            f.size *= 2.0;
        }
    });
    h.run_steps(2);
    check_all_tools(&mut h, "800x560@2x-text", &mut failures);

    // Restore text styles and test 2x zoom_factor (400x280 logical points).
    h.ctx.global_style_mut(|s| {
        for f in s.text_styles.values_mut() {
            f.size *= 0.5;
        }
    });
    h.ctx.set_zoom_factor(2.0);
    h.run_steps(2);
    check_all_tools(&mut h, "800x560@2x-zoom", &mut failures);

    assert!(failures.is_empty(), "Failures:\n{}", failures.join("\n"));
}

#[test]
fn taking_tools_in_a_wide_window_keeps_the_canvas_rectangle() {
    let m = Machine::new();
    let mut h = m.editor();
    h.set_size(Vec2::new(1400.0, 900.0));
    new_world(&mut h);
    spray_scene(&mut h);
    let canvas = h.get_by_role(Role::Canvas).rect();
    for (layer, name) in [
        (Key::Num2, "Land brush, tool"),
        (Key::Num2, "Eraser, tool"),
        (Key::Num3, "Paint river, tool"),
        (Key::Num4, "Mountains brush, tool"),
        (Key::Num4, "Hills brush, tool"),
        (Key::Num4, "Forests brush, tool"),
        (Key::Num4, "Scatter brush, tool"),
        (Key::Num7, "Name, tool"),
    ] {
        take_tray_entry(&mut h, layer, name);
        if h.query_by_role_and_label(Role::Button, "Close").is_some() {
            click(&mut h, "Close");
        }
        assert_eq!(h.get_by_role(Role::Canvas).rect(), canvas, "{name}");
    }
    press(&mut h, Modifiers::NONE, Key::V);
    assert_eq!(h.get_by_role(Role::Canvas).rect(), canvas);
}

#[test]
fn a_held_stroke_keeps_the_canvas_rectangle_until_release() {
    let m = Machine::new();
    let mut h = m.editor();
    // Where the bar has the two rows of a narrow window.
    h.set_size(Vec2::new(905.0, 760.0));
    new_world(&mut h);
    take_tray_entry(&mut h, Key::Num2, "Land brush, tool");
    let canvas = h.get_by_role(Role::Canvas).rect();
    let pos = canvas.center();
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.event(egui::Event::PointerMoved(pos));
    h.event(button(true));
    h.step();
    h.ctx.global_style_mut(|s| {
        s.text_styles.get_mut(&egui::TextStyle::Button).unwrap().size *= 4.0;
    });
    h.run_steps(2);
    assert_eq!(h.get_by_role(Role::Canvas).rect(), canvas);
    h.event(button(false));
    h.run_steps(6);
    assert!(h.get_by_role(Role::Canvas).rect().top() > canvas.top());
}

/// A tool placing points keeps the bar's rows as they come (#674): the canvas holds still under
/// the next click, and every control, Finish and Done among them, stays in the bar.
#[test]
fn placed_points_keep_the_canvas_still() {
    let m = Machine::new();
    let mut h = m.editor();
    h.set_size(Vec2::new(1400.0, 560.0));
    new_world(&mut h);
    take_tray_entry(&mut h, Key::Num6, "Realm, tool");
    // Steps as narrow as a digit, so whatever the count gains (a digit, "; Enter finishes"), one of
    // these widths puts that gain across a row's end.
    for width in (760..=1400).step_by(8) {
        h.set_size(Vec2::new(width as f32, 560.0));
        h.run_steps(3);
        let canvas = h.get_by_role(Role::Canvas).rect();
        // Past ten, so the count gains a digit too.
        for i in 0..11 {
            click_at(&mut h, canvas.center() + 90.0 * Vec2::angled(std::f32::consts::TAU * i as f32 / 11.0));
            h.run_steps(2);
            assert_eq!(h.state().steps_points().len(), i + 1, "{width} wide");
            assert_eq!(h.get_by_role(Role::Canvas).rect(), canvas, "{width} wide, {} points", i + 1);
            let outside = outside_the_bar(&h);
            assert!(outside.is_empty(), "{width} wide, {} points: {outside:#?}", i + 1);
        }
        while !h.state().steps_points().is_empty() {
            press(&mut h, Modifiers::NONE, Key::Backspace);
        }
    }
}

/// Enlarged text leaves no empty row at the bar's foot (#674): below its rows the bar keeps less
/// room than its tallest control.
#[test]
fn enlarged_text_leaves_no_empty_row() {
    let m = Machine::new();
    let mut h = m.editor();
    h.set_size(Vec2::new(800.0, 560.0));
    new_world(&mut h);
    let base = h.ctx.global_style().text_styles.clone();
    let mut failures = Vec::new();
    for (key, tool) in [(Key::Num6, "Realm, tool"), (Key::Num4, "Mountains brush, tool")] {
        take_tray_entry(&mut h, key, tool);
        for tenth in 10..=25 {
            h.ctx.global_style_mut(|s| {
                for (style, font) in &mut s.text_styles {
                    font.size = base[style].size * tenth as f32 / 10.0;
                }
            });
            h.run_steps(3);
            let controls: Vec<_> = bar_controls(&h).into_iter().filter(|(role, ..)| *role != Role::Toolbar).collect();
            let lowest = controls.iter().map(|(.., r)| r.bottom()).fold(f32::MIN, f32::max);
            let foot = bar_rect(&h).bottom() - lowest;
            let tallest = controls.iter().filter(|(role, ..)| matches!(role, Role::Button | Role::Slider)).map(|(.., r)| r.height()).fold(0.0, f32::max);
            if foot >= tallest {
                failures.push(format!("{tool} at {tenth}/10 text: {foot} below the rows, the tallest control {tallest}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Every text drawn on the accent colour is in the colour made for it (rule 21: 4.5:1), in both
/// themes, whichever layer, tool and sheet is chosen.
#[test]
fn text_on_a_selected_control_has_the_colour_made_for_it() {
    use fantasymapcraft_ui_egui::theme::{ThemeKind, Tokens};
    let mut seen = std::collections::BTreeSet::new();
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for kind in [ThemeKind::Paper, ThemeKind::StudioDark] {
        fantasymapcraft_ui_egui::theme::apply(&h.ctx, kind);
        let t = Tokens::for_kind(kind);
        for (layer, tool) in [("Terrain", "Symbols, tool"), ("Finish", "Scale bar and frame, tool"), ("Land", "Layers ›"), ("Names", "History")] {
            super::tab(&mut h, layer);
            let button = h.get_all_by_label_contains(tool).next().unwrap();
            button.click();
            h.run_steps(3);
            let mut filled: Vec<egui::Rect> = Vec::new();
            for clipped in &h.output().shapes {
                match &clipped.shape {
                    egui::Shape::Rect(r) if r.fill == t.accent => filled.push(r.rect),
                    egui::Shape::Text(text) if filled.iter().any(|r| r.contains(text.visual_bounding_rect().center())) => {
                        let said = text.galley.text().to_owned();
                        for s in &text.galley.job.sections {
                            let ink = text.override_text_color.unwrap_or(if s.format.color == egui::Color32::PLACEHOLDER {
                                text.fallback_color
                            } else {
                                s.format.color
                            });
                            assert_eq!(ink, t.on_accent, "{said:?} in {kind:?}");
                        }
                        seen.insert(said.split(' ').next().unwrap().to_owned());
                    }
                    _ => {}
                }
            }
        }
    }
    for control in ["Terrain", "Finish", "Select"] {
        assert!(seen.contains(control), "{control} was drawn selected: {seen:?}");
    }
    for panel in ["Symbols", "Scale", "All", "History"] {
        assert!(!seen.contains(panel), "{panel} opened a panel, and Select is the tool in hand: {seen:?}");
    }
}

/// At the narrowest window every layer's tools lie apart from each other and the zoom controls, inside the window and
/// off the canvas (#715); every layer's tray is as high as the highest needs, one row where all fit.
#[test]
fn the_tray_keeps_its_tools_clear_of_the_zoom_controls() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut rows = Vec::new();
    for width in [800.0, 1920.0] {
        h.set_size(Vec2::new(width, 560.0));
        for layer in ["Paper", "Land", "Water", "Terrain", "Places", "Realms", "Names", "Finish"] {
            tab(&mut h, layer);
            h.run_steps(3);
            let tools: Vec<(String, Rect)> = h
                .query_all(By::new().role(Role::Button))
                .filter_map(|n| Some((n.accesskit_node().label()?, n.rect())))
                .filter(|(l, _)| {
                    l.contains(", tool")
                        || l.starts_with("Select, ")
                        || ["Pan, moves the view", "Measure, says how far or how large", "−, zoom out", "+, zoom in", "Fit", "Hide panels"]
                            .contains(&l.as_str())
                })
                .collect();
            assert!(tools.len() > 6, "{layer}: {tools:?}");
            let canvas = h.get_by_role(Role::Canvas).rect();
            for (i, (name, r)) in tools.iter().enumerate() {
                assert!(h.ctx.content_rect().contains_rect(*r) && r.top() >= canvas.bottom(), "{layer} at {width}: {name} at {r:?}");
                for (other, o) in &tools[i + 1..] {
                    assert!(!r.shrink(0.5).intersects(*o), "{layer} at {width}: {name} {r:?} lies on {other} {o:?}");
                }
            }
            rows.push(canvas.bottom());
        }
    }
    // Text of any size: the zoom controls get a row as high as they are.
    h.set_size(Vec2::new(800.0, 3200.0));
    let base = h.ctx.global_style().text_styles.clone();
    for times in [1.5, 2.5, 4.0] {
        h.ctx.global_style_mut(|s| {
            for (style, font) in &mut s.text_styles {
                font.size = base[style].size * times;
            }
        });
        h.run_steps(4);
        let (fit, canvas) = (h.get_by_role_and_label(Role::Button, "Fit").rect(), h.get_by_role(Role::Canvas).rect());
        assert!(h.ctx.content_rect().contains_rect(fit) && fit.top() >= canvas.bottom(), "text {times} times: {fit:?}");
    }
    let (narrow, wide) = rows.split_at(8);
    assert!(narrow[0] < wide[0], "the Land tray needs another row in a narrow window");
    assert!(narrow.iter().all(|b| *b == narrow[0]) && wide.iter().all(|b| *b == wide[0]), "and every layer has the room of it: {narrow:?} {wide:?}");
}

/// Symbols has one place in every layer, last before Measure; a second row of tools begins under the first tool and not under Select;
/// and the zoom controls are on the first row's line.
#[test]
fn the_tray_keeps_its_places_from_layer_to_layer() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut rows = std::collections::BTreeSet::new();
    for width in [900.0, 1600.0] {
        h.set_size(Vec2::new(width, 700.0));
        for layer in ["Land", "Water", "Terrain", "Places", "Finish"] {
            tab(&mut h, layer);
            h.run_steps(4);
            let tools: Vec<(String, Rect)> = h
                .query_all(By::new().role(Role::Button))
                .filter_map(|n| Some((n.accesskit_node().label()?, n.rect())))
                .filter(|(l, _)| l.contains(", tool") || l.starts_with("Measure, "))
                .collect();
            if let Some(at) = tools.iter().position(|(l, _)| l.starts_with("Symbols, ")) {
                // In a layer without brushes the eraser stands after what makes something there.
                let measure = at + if tools[at + 1].0.starts_with("Eraser, ") { 2 } else { 1 };
                assert!(tools[measure].0.starts_with("Measure, ") && measure + 1 == tools.len(), "{layer} at {width}: {tools:?}");
            } else {
                assert_eq!(layer, "Land", "{tools:?}");
            }
            let (first, select) = (tools[0].1, h.get_by_label_contains("Select, selects").rect());
            for (name, r) in &tools {
                assert!(r.left() >= first.left() - 0.5 && r.left() > select.right(), "{layer} at {width}: {name} at {r:?}");
            }
            let fit = h.get_by_label("Fit").rect();
            assert!((fit.center().y - select.center().y).abs() < 2.0 && (first.center().y - select.center().y).abs() < 2.0, "{layer} at {width}: {fit:?}");
            rows.insert(tools.iter().any(|(_, r)| r.top() > first.bottom()));
        }
    }
    assert_eq!(rows.len(), 2, "one row and two were looked at");
}

/// An empty layer reads the same in a wide window and in a narrow one; the Paper layer is never empty: it names its sheet, to a screen
/// reader always.
#[test]
fn an_empty_layer_reads_alike_at_every_width_and_paper_names_its_sheet() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("paper.set", serde_json::json!({ "pack": "basics", "preset": "aged" }));
    until_committed(&mut h);
    let texts = |h: &Harness<'_, Editor>| -> Vec<String> {
        h.output().shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_owned()) } else { None }).collect()
    };
    for (width, sheet) in [(1900.0, true), (900.0, false)] {
        h.set_size(Vec2::new(width, 700.0));
        h.run_steps(4);
        let seen = texts(&h);
        assert!(seen.iter().any(|t| t.starts_with("Water  empty")), "at {width}: {seen:?}");
        let paper = seen.iter().find(|t| t.starts_with("Paper")).unwrap();
        assert!(!paper.contains("empty") && !paper.contains('0') && paper.contains("Aged sheet") == sheet, "at {width}: {paper}");
        let said = h.get_all_by_role(Role::Tab).next().unwrap().accesskit_node().label().unwrap();
        assert!(said.contains("Aged sheet"), "{said}");
        let last = h.get_all_by_role(Role::Tab).last().unwrap().rect();
        // The strip has a margin of a few points at its right, and does not scroll.
        assert!(last.right() <= width - 4.0, "every layer's tab shows at {width}: {last:?}");
    }
}

/// From layer to layer the map and the tabs stay where they are, in a narrow window as in a wide one: where one layer's tools need two
/// rows, every layer has the room of two.
#[test]
fn the_canvas_keeps_its_place_from_layer_to_layer() {
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let m = Machine::new();
        let mut h = m.editor();
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        crate::set_up(&mut h);
        let mut heights = Vec::new();
        for width in [900.0, 1920.0] {
            h.set_size(Vec2::new(width, 700.0));
            h.run_steps(4);
            let layers: Vec<String> = h.get_all_by_role(Role::Tab).map(|n| n.accesskit_node().label().unwrap().split(',').next().unwrap().to_owned()).collect();
            let mut places = Vec::new();
            for layer in &layers {
                h.get_all_by_role(Role::Tab).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(&format!("{layer},")))).unwrap().click();
                h.run_steps(4);
                places.push((h.get_by_role(Role::Canvas).rect(), h.get_all_by_role(Role::Tab).next().unwrap().rect().center().y));
            }
            assert!(places.iter().all(|p| *p == places[0]), "{kind:?} at {width}: {places:?}");
            heights.push(places[0].0.height());
        }
        assert!(heights[0] <= heights[1], "a wide window needs no more rows: {heights:?}");
    }
}

/// The Paper sheet is about the Paper layer alone, and closes as another is entered; one that serves several stays.
#[test]
fn the_paper_sheet_goes_with_its_layer_and_symbols_stay() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let heading = |h: &Harness<'_, Editor>, what: &str| h.query_all_by_label(what).any(|n| n.accesskit_node().role() == Role::Label);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(3);
    assert!(heading(&h, "Wear") || heading(&h, "The map has no paper yet."));
    tab(&mut h, "Terrain");
    h.run_steps(3);
    assert!(h.query_by_label("Close").is_none(), "no sheet is open");
    h.get_by_label("Symbols, tool").click();
    h.run_steps(3);
    tab(&mut h, "Places");
    h.run_steps(3);
    assert!(h.query_by_label("Close").is_some());
}

/// What begins the bar's second row stands in the middle of it, as what comes after it does.
#[test]
fn the_second_rows_controls_stand_on_one_line() {
    let mut m = Machine::new();
    m.size = Vec2::new(900.0, 700.0);
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::Battle);
    h.state_mut().start_map(recipe);
    crate::set_up(&mut h);
    h.run_steps(3);
    tab(&mut h, "Floors");
    click(&mut h, "Room, tool");
    h.run_steps(3);
    let at = |name: &str| h.get_by_label(name).rect();
    let (first, second, walls, away) = (at("Corners, shape"), at("Flagstone, floor"), at("Stone, walls of"), at("Put away"));
    assert!(second.top() > first.bottom(), "the floors begin the second row: {first:?} {second:?}");
    for next in [walls, away] {
        assert!((second.center().y - next.center().y).abs() < 1.0, "{second:?} {next:?}");
    }
}
