//! What the window says of the tool in hand, read as it is drawn: the usability review of a map drawn by hand (D272).
use super::*;
use egui::accesskit::Role;

/// A World map in a window as wide as the review's.
fn wide(m: &mut Machine) -> Harness<'_, Editor> {
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    new_world(&mut h);
    h
}

/// The texts drawn, and whether each was cut short.
fn drawn(h: &Harness<'_, Editor>) -> Vec<(String, bool)> {
    let texts = h.output().shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.galley.elided)),
        _ => None,
    });
    texts.collect()
}

/// The canvas's name, the context bar's and the status line's texts: all that speaks of the tool in hand.
fn told(h: &Harness<'_, Editor>) -> String {
    let canvas = h.get_by_role(Role::Canvas).accesskit_node().label().unwrap_or_default();
    let labels = h.get_all_by_role(Role::Label).map(|n| {
        let a = n.accesskit_node();
        format!("{} {}", a.value().unwrap_or_default(), a.description().unwrap_or_default())
    });
    labels.chain([canvas]).collect::<Vec<_>>().join("\n")
}

/// The Lake tool speaks of a lake from the moment it is taken to the moment it is left, and never of land.
#[test]
fn the_lake_tool_speaks_of_a_lake_and_never_of_land() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.state_mut().offer_lake_tool();
    tab(&mut h, "Water");
    let of_a_lake = |h: &Harness<'_, Editor>, when: &str| {
        let said = said(h);
        assert!(said.to_lowercase().contains("lake") && !said.to_lowercase().contains("land"), "{when}: {said}");
        let told = told(h).replace("“Land”", "");
        assert!(told.contains("Lake") && !told.contains("Outline to land") && !told.contains("the land"), "{when}: {told}");
    };
    h.get_by_label_contains("Lake, tool").click();
    h.run_steps(3);
    of_a_lake(&h, "taken");
    assert!(h.query_by_label_contains(", shore").is_none(), "it makes nothing else");
    assert_eq!(h.query_all_by_label_contains(", bank").count(), 3, "but its bank can be ragged");
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    of_a_lake(&h, "too few points");
    for p in [[-100.0, -80.0], [100.0, -80.0], [100.0, 80.0]] {
        click_map(&mut h, p, Modifiers::NONE);
    }
    super::generate::proposed(&mut h);
    h.run_steps(2);
    of_a_lake(&h, "proposed");
    press(&mut h, Modifiers::NONE, Key::Escape);
    of_a_lake(&h, "discarded");
    for p in [[-100.0, -80.0], [100.0, -80.0], [100.0, 80.0]] {
        click_map(&mut h, p, Modifiers::NONE);
    }
    super::generate::proposed(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    of_a_lake(&h, "kept");
    // Taken in the Land layer it makes land, and says so.
    tab(&mut h, "Land");
    h.get_by_label_contains("Outline to land, tool").click();
    h.run_steps(3);
    assert!(said(&h).starts_with("Outline to land") && !said(&h).contains("lake"), "{}", said(&h));
    assert_eq!(h.query_all_by_label_contains(", shore").count(), 3, "beach, mixed and rocky");
    assert_eq!(h.query_all_by_label_contains(", what is made").count(), 2, "it can make a lake too");
    assert!(h.query_by_label_contains(", bank").is_none(), "land has a shore, not a bank");
}

/// D378: the Lake tool is on hold, and the window has no way to it: no button in the Water tab, no choice in Outline to land, whose shores take
/// the keyboard in its place, not by its key with Water open, and Search's "lake" is the Eraser, as is said when the Water tab is opened.
#[test]
fn there_is_no_way_to_the_lake_tool() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    let lakes = |h: &Harness<'_, Editor>| h.query_all_by_label_contains("Lake").filter_map(|n| n.accesskit_node().label()).collect::<Vec<_>>();
    tab(&mut h, "Water");
    h.run_steps(2);
    assert!(said(&h).contains("To make a lake, choose Land, then its Eraser") && drawn(&h).contains(&(said(&h), false)), "{:?}", drawn(&h));
    assert!(h.query_by_label_contains("Lake, tool").is_none() && h.query_by_label_contains("River by points, tool").is_some());
    let makes_land = |h: &mut Harness<'_, Editor>, from: &str| {
        assert!(!h.state().outlining_lake() && said(h).starts_with("Outline to land"), "{from}: {}", said(h));
        assert!(lakes(h).is_empty() && h.query_by_label_contains(", what is made").is_none(), "{from}: {:?}", lakes(h));
        assert_eq!(h.query_all_by_label_contains(", shore").count(), 3, "{from}");
        press(h, Modifiers::SHIFT, Key::F6);
        h.run_steps(2);
        let on = h.query_all_by_role(Role::RadioButton).find(|n| n.accesskit_node().is_focused()).and_then(|n| n.accesskit_node().label());
        assert!(on.as_deref().is_some_and(|l| l.ends_with(", shore")), "{from}: {on:?}");
        to_canvas(h);
        press(h, Modifiers::NONE, Key::Escape);
    };
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::O);
    h.run_steps(2);
    makes_land(&mut h, "its key, in Water");
    tab(&mut h, "Land");
    h.get_by_label_contains("Outline to land, tool").click();
    h.run_steps(3);
    makes_land(&mut h, "its button");
    tab(&mut h, "Water");
    press(&mut h, crate::CMD, Key::K);
    h.event(egui::Event::Text("lake".to_owned()));
    h.run_steps(3);
    let found = h.query_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect::<Vec<_>>();
    assert!(found.first().is_some_and(|l| l.starts_with("Eraser: sea, bays and lakes")), "{found:?}");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().brush(), Some(fantasymapcraft_ui_egui::canvas::brush::Brush::Sea), "{}", said(&h));
}

/// How to use, finish and leave a tool, in that order, is said once and seen whole: in the status line as the tool is taken,
/// and on the context bar, in the same words, while that line says something else. With every tool of a World map that draws
/// on the canvas.
#[test]
fn how_to_finish_a_tool_is_never_cut_short() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.state_mut().offer_lake_tool();
    let tools = [
        ("Land", "Land brush"),
        ("Land", "Eraser"),
        ("Land", "Land by points"),
        ("Land", "Outline to land"),
        ("Water", "Paint river"),
        ("Water", "River by points"),
        ("Water", "Lake"),
        ("Terrain", "Mountains brush"),
        ("Terrain", "Fill with symbols"),
        ("Places", "Road"),
        ("Realms", "Realm"),
        ("Names", "Name"),
    ];
    let hints = |h: &Harness<'_, Editor>| drawn(h).into_iter().filter(|(text, _)| text.contains("Escape")).collect::<Vec<_>>();
    for (width, (layer, tool)) in [1600.0, 900.0].into_iter().flat_map(|width| tools.map(|t| (width, t))) {
        h.set_size(Vec2::new(width, 1000.0));
        h.run_steps(4);
        tab(&mut h, layer);
        h.run_steps(2);
        h.get_by_label(&format!("{tool}, tool")).click();
        h.run_steps(4);
        let [(taken, false)] = &hints(&h)[..] else { panic!("{tool}: {:?}", hints(&h)) };
        let how = taken.strip_prefix(&format!("{tool}: ")).unwrap_or_else(|| panic!("{tool}: {taken}"));
        assert!(!["Enter", "Escape", "Release"].iter().any(|end| how.starts_with(end)), "what to do comes before how to end it: {taken}");
        let still: Vec<_> = ["Put away", "Properties ›"].map(|name| h.get_by_role_and_label(Role::Button, name).rect()).to_vec();
        h.state_mut().run("map.describe", serde_json::json!({}));
        h.run_steps(3);
        // The bars of the brushes with the most settings have no room left for it, nor has Fill's beside the side panel's buttons.
        let beside: Vec<String> = hints(&h).into_iter().filter(|(_, cut)| !cut).map(|(text, _)| text).collect();
        if !["Land brush", "Eraser", "Mountains brush", "Fill with symbols"].contains(&tool) {
            assert_eq!(beside, [how], "{tool}, {}", said(&h));
        }
        assert_eq!(
            still,
            ["Put away", "Properties ›"].map(|name| h.get_by_role_and_label(Role::Button, name).rect()).to_vec(),
            "{tool} at {width}: nothing moves"
        );
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
}

/// Where the status line has no room for the end of its message, how to finish the tool, the context bar says it.
#[test]
fn a_hint_cut_short_on_the_status_line_is_on_the_context_bar() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    tab(&mut h, "Land");
    h.get_by_label("Generate, tool").click();
    h.run_steps(4);
    super::generate::proposed(&mut h);
    let how = "Enter keeps, Escape discards.";
    let line = |h: &Harness<'_, Editor>| drawn(h).into_iter().find(|(text, _)| text.len() > how.len() && text.ends_with(how)).map(|(_, cut)| cut);
    let bar = |h: &Harness<'_, Editor>| drawn(h).contains(&(how.to_owned(), false));
    assert_eq!((line(&h), bar(&h)), (Some(false), false), "said once: {:?}", drawn(&h));
    let mut width = 1600.0;
    while line(&h) == Some(false) {
        width -= 100.0;
        assert!(width > 300.0, "the line is never cut");
        h.set_size(Vec2::new(width, 1000.0));
        h.run_steps(4);
    }
    assert_eq!((line(&h), bar(&h)), (Some(true), true), "at {width}: {:?}", drawn(&h));
}

/// While a shape is proposed the bar offers to keep it or discard it; Put away, which would drop it unasked, comes back
/// once it is gone.
#[test]
fn a_proposed_shape_is_kept_or_discarded_before_the_tool_is_put_away() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.state_mut().offer_lake_tool();
    tab(&mut h, "Water");
    h.get_by_label_contains("Lake, tool").click();
    h.run_steps(3);
    assert!(h.query_by_label("Put away").is_some() && h.query_by_label("Discard").is_none());
    for p in [[-100.0, -80.0], [100.0, -80.0], [100.0, 80.0]] {
        click_map(&mut h, p, Modifiers::NONE);
    }
    assert!(h.query_by_label("Put away").is_none());
    click(&mut h, "Discard");
    let in_hand = |h: &Harness<'_, Editor>| h.query_by_role_and_label(Role::Slider, "Wander").is_some();
    assert!(h.state().steps_points().is_empty() && in_hand(&h), "the tool stays in hand: {}", said(&h));
    click(&mut h, "Put away");
    assert!(!in_hand(&h), "{}", said(&h));
}

/// The keyboard cursor's cross is drawn while the keyboard moves it, not while the pointer is used.
#[test]
fn the_keyboard_cursors_cross_is_away_while_the_pointer_is_used() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    to_canvas(&mut h);
    let cross = |h: &Harness<'_, Editor>| {
        let lines = h.output().shapes.iter().filter_map(|s| if let egui::Shape::LineSegment { points, .. } = &s.shape { Some(*points) } else { None });
        let lines: Vec<[Pos2; 2]> = lines.filter(|[a, b]| (a.distance(*b) - 20.0).abs() < 0.1).collect();
        lines.iter().any(|[a, b]| a.y == b.y && lines.iter().any(|[c, d]| c.x == d.x && a.lerp(*b, 0.5).distance(c.lerp(*d, 0.5)) < 0.1))
    };
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(cross(&h), "the keyboard moves it");
    let at = h.state().screen_of([50.0, 50.0]);
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    assert!(canvas_focused(&h) && !cross(&h), "the pointer is used");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(cross(&h), "and the keyboard again");
    h.event(Event::PointerMoved(at + Vec2::new(5.0, 0.0)));
    h.run_steps(2);
    press(&mut h, Modifiers::COMMAND, Key::ArrowRight);
    assert!(cross(&h), "Ctrl with an arrow moves it too");
}

/// A sheet longer than the window scrolls by a bar beside its controls, never over them.
#[test]
fn a_sheets_scroll_bar_lies_beside_its_controls() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    tab(&mut h, "Terrain");
    h.get_by_label_contains("Symbols, tool").click();
    h.run_steps(8);
    let bar = h.get_by_role(Role::ScrollBar).rect();
    let control = h.get_by_role_and_label(Role::TextInput, "Search").rect();
    assert!(control.right() <= bar.left() && control.right() > bar.left() - 40.0, "{control:?} beside {bar:?}");
    // Close does not scroll: it is above the bar.
    assert!(h.get_by_label("Close").rect().bottom() <= bar.top());
}

/// The exact version of a font that is not loaded is out of the line, and is in the notice's description and shown when
/// the notice has the keyboard.
#[test]
fn a_missing_fonts_exact_version_is_reached_without_a_pointer() {
    let mut m = Machine::new();
    // Another font than the names' own.
    let face = craft_fonts::FONTS.iter().find(|f| f.family == "Noto Sans Hebrew").unwrap();
    let mut fonts = fantasymapcraft_derive::Fonts::new();
    fonts.add_static("Noto Sans Hebrew Regular", fantasymapcraft_pack::ItemId::new("1").unwrap(), craft_fonts::embedded(face).unwrap()).unwrap();
    m.fonts = Box::leak(Box::new(fonts));
    let mut h = wide(&mut m);
    h.state_mut().run("label.add", serde_json::json!({ "text": "Harrowmere", "style": "names.default", "anchor": { "point": [0.0, 0.0] } }));
    until_committed(&mut h);
    h.run_steps(4);
    let versions = |h: &Harness<'_, Editor>| drawn(h).iter().filter(|(text, _)| text.contains(" sha256.")).count();
    assert_eq!(versions(&h), 0, "{:?}", drawn(&h));
    open_notices(&mut h);
    assert!(versions(&h) > 0, "{:?}", drawn(&h));
}

/// The button that counts the notices, opened by keyboard.
pub(crate) fn open_notices(h: &mut Harness<'_, Editor>) {
    let counts =
        |n: &egui_kittest::Node<'_>| n.accesskit_node().label().is_some_and(|l| l.ends_with("notice") || l.ends_with("notices") || l.contains("warning"));
    h.get_all_by_role(Role::Button).find(counts).expect("the notices are counted").focus();
    h.run_steps(2);
    press(h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
}

/// In a window too narrow for them, the standing notices give way to how the tool in hand is used: a button counts them and
/// lists each whole, by keyboard, and they are in the accessibility tree all along.
#[test]
fn notices_give_way_to_the_tools_hint_and_are_listed_whole() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    let route = "Drawn without a graphics device";
    let shown = |h: &Harness<'_, Editor>| drawn(h).into_iter().filter(|(text, cut)| text.starts_with(route) && !cut).count();
    h.state_mut().run("map.describe", serde_json::json!({}));
    h.run_steps(3);
    assert_eq!(shown(&h), 1, "there is room for it: {:?}", drawn(&h));
    h.set_size(Vec2::new(900.0, 700.0));
    h.run_steps(4);
    h.get_by_label("Land brush, tool").click();
    h.run_steps(4);
    let hint = drawn(&h).into_iter().find(|(text, _)| text.starts_with("Land brush: "));
    assert!(hint.as_ref().is_some_and(|(text, cut)| text.contains("Escape") && !cut), "{hint:?}");
    assert_eq!(shown(&h), 0);
    assert!(h.query_all_by_label_contains(route).any(|n| n.accesskit_node().role() == Role::Label), "it can be read all the same");
    open_notices(&mut h);
    assert_eq!(shown(&h), 1, "{:?}", drawn(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!(shown(&h), 0, "Escape closes the list");
    assert_eq!(h.state().brush(), Some(fantasymapcraft_ui_egui::canvas::brush::Brush::Land), "and only that");
}

/// In a narrow window every value of the brush in hand keeps its name in sight, and every layer is one press away.
#[test]
fn a_narrow_window_keeps_the_names_of_values_and_the_layers_in_reach() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.set_size(Vec2::new(900.0, 700.0));
    h.run_steps(4);
    let named = |h: &Harness<'_, Editor>, name: &str| {
        assert!(drawn(h).iter().any(|(text, cut)| text.starts_with(name) && !cut), "{name}: {:?}", drawn(h));
    };
    for (layer, tool, names) in [
        ("Land", "Land brush", &["Opacity", "Land brush", "Shore:", "Roughness", "Brush size"][..]),
        ("Land", "Ground colour brush", &["Opacity", "Ground colour brush", "Grassland", "Brush size", "Soft edge", "Roughness"]),
        ("Terrain", "Mountains brush", &["Opacity", "Mountains brush", "Kind:", "Usual", "Low", "Brush size", "Density"]),
        ("Terrain", "Hills brush", &["Opacity", "Hills brush", "Soft", "Bold", "Brush size", "Density"]),
        ("Terrain", "Forests brush", &["Opacity", "Forests brush", "Kind:", "Branching", "Brush size", "Density"]),
    ] {
        tab(&mut h, layer);
        h.get_by_label(&format!("{tool}, tool")).click();
        h.run_steps(4);
        names.iter().chain(&["Keep size on screen"]).for_each(|name| named(&h, name));
    }
    let window = h.ctx.content_rect();
    let layers: Vec<_> = h.get_all_by_role(Role::Tab).map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect())).collect();
    assert!(layers.len() > 7 && layers.iter().all(|(_, r)| window.contains_rect(*r)), "{layers:?}");
    // Narrower still the tabs scroll, and Layers, on the context bar, is in reach.
    h.set_size(Vec2::new(500.0, 700.0));
    h.run_steps(4);
    tab(&mut h, "Finish");
    h.run_steps(4);
    assert!(h.ctx.content_rect().contains_rect(h.get_by_label("Layers ›").rect()));
}

/// At one width the canvas has the same place whatever tool is taken, the bar has the layer's opacity with each, and what ends
/// a shape stands together on it.
#[test]
fn the_canvas_keeps_its_place_from_tool_to_tool() {
    use fantasymapcraft_doc::MapKind;
    for (kind, widths) in [(MapKind::World, &[800.0, 900.0, 1120.0, 1280.0][..]), (MapKind::City, &[900.0, 1510.0]), (MapKind::Battle, &[900.0, 1460.0])] {
        let mut m = Machine::new();
        m.size = Vec2::new(1600.0, 900.0);
        let mut h = m.editor();
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        let tabs = h.get_all_by_role(Role::Tab).map(|n| n.accesskit_node().label().unwrap_or_default());
        let layers: Vec<String> = tabs.map(|l| l.split(',').next().unwrap_or_default().to_owned()).collect();
        for &width in widths {
            h.set_size(Vec2::new(width, 900.0));
            h.run_steps(3);
            let top = h.get_by_role(Role::Canvas).rect().top();
            for layer in &layers {
                tab(&mut h, layer);
                let tools = h.query_all_by_label_contains(", tool").filter(|n| !n.accesskit_node().is_disabled());
                let tools: Vec<String> = tools.map(|n| n.accesskit_node().label().unwrap_or_default()).collect();
                for tool in tools {
                    h.get_all_by_label(&tool).next().unwrap().click();
                    h.run_steps(4);
                    assert_eq!(h.get_by_role(Role::Canvas).rect().top(), top, "{kind:?} at {width}: {layer}, {tool}");
                    let opacity = h.query_all_by_role(Role::Slider).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Opacity of ")));
                    assert!(opacity, "{kind:?} at {width}: {layer}, {tool} has no opacity");
                    let ends: Vec<f32> = ["Keep", "Finish", "Fill", "Remove last point", "Put away"]
                        .iter()
                        .flat_map(|name| h.query_all_by_role_and_label(Role::Button, name).map(|n| n.rect().center().y).collect::<Vec<_>>())
                        .collect();
                    assert!(ends.windows(2).all(|y| (y[0] - y[1]).abs() < 1.0), "{kind:?} at {width}: {tool}'s ends lie apart: {ends:?}");
                    press(&mut h, Modifiers::NONE, Key::Escape);
                    press(&mut h, Modifiers::NONE, Key::V);
                    h.run_steps(2);
                }
            }
        }
    }
}

/// The Biome brush's bar has all its sliders in every window; so is Outline to land's with a lake's banks beside the shores.
#[test]
fn a_bar_is_cut_only_where_it_has_not_the_room() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.state_mut().offer_lake_tool();
    for width in [1650.0, 1600.0, 1500.0, 1280.0] {
        h.set_size(Vec2::new(width, 900.0));
        h.run_steps(3);
        tab(&mut h, "Land");
        h.get_by_label("Land brush, tool").click();
        h.run_steps(4);
        let top = h.get_by_role(Role::Canvas).rect().top();
        h.get_by_label("Ground colour brush, tool").click();
        h.run_steps(4);
        let sliders = ["Brush size", "Soft edge", "Roughness"].map(|name| h.query_by_role_and_label(Role::Slider, name).is_some());
        assert_eq!(sliders, [true; 3], "at {width}");
        assert_eq!(h.get_by_role(Role::Canvas).rect().top(), top, "at {width}");
        h.get_by_label("Outline to land, tool").click();
        h.run_steps(3);
        h.get_by_label("Lake, what is made").click();
        h.run_steps(4);
        assert_eq!(h.get_by_role(Role::Canvas).rect().top(), top, "a lake's banks at {width}");
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
}

/// The navigator does not cover a map that is wholly in view: it is there once the map is larger than the canvas, and going it
/// leaves the keyboard on the canvas. In a window with room beside the map it stays.
#[test]
fn the_navigator_steps_aside_for_a_map_wholly_in_view() {
    let there = |h: &Harness<'_, Editor>| h.query_by_label_contains("Navigator:").map(|n| n.rect());
    let mut m = Machine::new();
    assert!(there(&wide(&mut m)).is_some());
    m.size = Vec2::new(900.0, 700.0);
    let mut h = m.editor();
    new_world(&mut h);
    assert!(there(&h).is_some(), "beside the map");
    // The sheet takes that room.
    crate::tab(&mut h, "Finish");
    crate::click(&mut h, "Scale bar and frame, tool");
    // The map stands still beside it until it is fitted into what is left.
    crate::click(&mut h, "Fit");
    h.run_steps(3);
    let canvas = h.get_by_role(Role::Canvas).rect();
    let e = h.state().session().map().unwrap().meta().extent;
    let page = |h: &Harness<'_, Editor>| {
        let at = |p: fantasymapcraft_geom::GridPoint| h.state().screen_of([p.x as f64 / 1024.0, p.y as f64 / 1024.0]);
        egui::Rect::from_min_max(at(e.min()), at(e.max()))
    };
    assert!(canvas.expand(8.0).contains_rect(page(&h)) && there(&h).is_none(), "{:?} on {canvas:?}", page(&h));
    for _ in 0..4 {
        crate::wheel(&mut h, canvas.center(), 1.0);
    }
    h.run_steps(2);
    assert!(!canvas.contains_rect(page(&h)) && there(&h).is_some_and(|r| r.intersects(page(&h))));
    h.get_by_label_contains("Navigator:").focus();
    h.run_steps(2);
    assert!(!canvas_focused(&h));
    for _ in 0..4 {
        crate::wheel(&mut h, canvas.center(), -1.0);
    }
    h.run_steps(2);
    assert!(there(&h).is_none() && canvas_focused(&h));
}

/// The brush's name and size beside the pointer keep off the navigator, and are gone from the first stroke until another
/// tool is taken.
#[test]
fn the_text_beside_the_pointer_keeps_off_the_navigator_and_goes_with_the_first_stroke() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.get_by_label("Land brush, tool").click();
    h.run_steps(3);
    let tip = |h: &Harness<'_, Editor>| {
        h.output().shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().contains("[ ] size") => Some(t.visual_bounding_rect()),
            _ => None,
        })
    };
    let (canvas, navigator) = (h.get_by_role(Role::Canvas).rect(), h.get_by_label_contains("Navigator:").rect());
    for at in [navigator.left_top() - Vec2::new(20.0, 60.0), canvas.right_bottom() - Vec2::new(240.0, 20.0), canvas.left_top() + Vec2::splat(20.0)] {
        h.event(Event::PointerMoved(at));
        h.run_steps(2);
        let tip = tip(&h).expect("shown");
        assert!(canvas.contains_rect(tip) && !tip.intersects(navigator), "{tip:?} on {canvas:?} beside {navigator:?}");
    }
    drag(&mut h, &[[-60.0, 0.0], [0.0, 20.0], [60.0, 0.0]], |_| false);
    until_committed(&mut h);
    h.run_steps(2);
    assert!(tip(&h).is_none(), "read by now");
    h.get_by_label("Eraser, tool").click();
    h.run_steps(2);
    h.event(Event::PointerMoved(canvas.center()));
    h.run_steps(2);
    assert!(tip(&h).is_some(), "another tool's is new");
}

/// Opened with the pointer, a sheet shows its top, and nothing on it looks chosen before a key is used; its title and Close
/// stay in sight as it scrolls.
#[test]
fn a_sheet_opened_by_pointer_shows_its_top_and_no_ring_until_a_key_is_used() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.set_size(Vec2::new(900.0, 560.0));
    h.run_steps(4);
    tab(&mut h, "Finish");
    h.run_steps(4);
    h.get_by_label("Symbols, tool").click();
    h.run_steps(8);
    let shown = |h: &Harness<'_, Editor>, name: &str| h.ctx.content_rect().contains_rect(h.get_by_label(name).rect());
    let field = h.get_by_label_contains("Sizes: ").rect();
    assert!(h.ctx.content_rect().contains_rect(field) && field.top() > h.get_by_label("Close").rect().bottom(), "{field:?}");
    let ringed = |h: &Harness<'_, Editor>| {
        let tile = h.query_by(|n| n.is_focused() && n.role() == Role::ListBoxOption).expect("a tile has the keyboard").rect();
        let around = |r: egui::Rect| r.contains_rect(tile) && r.width() < tile.width() + 8.0 && r.height() < tile.height() + 8.0;
        h.output().shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if around(r.rect) && r.fill == egui::Color32::TRANSPARENT))
    };
    assert!(!ringed(&h));
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    h.run_steps(3);
    assert!(ringed(&h));
    for _ in 0..6 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    h.run_steps(3);
    assert!(shown(&h, "Close") && !h.ctx.content_rect().contains_rect(h.get_by_label_contains("Sizes: ").rect().translate(Vec2::new(0.0, -40.0))));
}

/// The open list of notices stays as notices go, and the keyboard with it; a layer's tab keeps the keyboard as the strip
/// draws closer.
#[test]
fn the_notices_list_and_the_layer_tabs_keep_the_keyboard_as_the_window_changes() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    h.get_by_label("Land brush, tool").click();
    h.set_size(Vec2::new(900.0, 700.0));
    h.run_steps(4);
    open_notices(&mut h);
    press(&mut h, Modifiers::NONE, Key::Tab);
    h.run_steps(2);
    let route = |h: &Harness<'_, Editor>| drawn(h).iter().any(|(text, cut)| text.starts_with("Drawn without a graphics device") && !cut);
    let focused = |h: &Harness<'_, Editor>| h.query_by(|n| n.is_focused()).and_then(|n| n.accesskit_node().value().or(n.accesskit_node().label()));
    assert!(route(&h) && focused(&h).is_some_and(|t| t.len() > 20), "an entry has the keyboard: {:?}", focused(&h));
    // Room for them all: the list stays until it is dismissed.
    h.set_size(Vec2::new(1600.0, 1000.0));
    h.run_steps(6);
    let list = h.query_all_by(|n| n.is_focused()).count();
    assert!(route(&h) && list == 1, "{:?}", focused(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(3);

    let names = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::Tab).last().unwrap().accesskit_node().label().unwrap_or_default();
    let last = names(&h);
    h.get_by_role_and_label(Role::Tab, &last).focus();
    for width in [900.0, 1600.0, 700.0] {
        h.set_size(Vec2::new(width, 900.0));
        h.run_steps(3);
        assert_eq!(focused_label(&h).as_deref(), Some(last.as_str()), "{width} wide");
    }
}

/// A tray button is as wide in hand and pointed at as it was, so the row it ends does not break elsewhere from frame to frame.
#[test]
fn a_tools_button_is_as_wide_in_hand_as_before() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    tab(&mut h, "Land");
    for tool in ["Land brush, tool", "Eraser, tool", "Land by points, tool"] {
        let width = |h: &Harness<'_, Editor>| h.get_by_label(tool).rect().width();
        let before = width(&h);
        h.get_by_label(tool).hover();
        h.run_steps(2);
        let pointed = width(&h);
        click(&mut h, tool);
        assert_eq!((pointed, width(&h)), (before, before), "{tool}");
    }
}

#[test]
fn first_hour_city_guide_reaches_houses_in_the_tab_it_names() {
    let guide = include_str!("../../../../docs/guide.md");
    let city = guide.split("## A City map").nth(1).unwrap();
    let step = city.lines().find(|line| line.starts_with("2.")).unwrap();
    let destination = step.split("in **").nth(1).and_then(|s| s.split("**").next()).unwrap_or("Streets");
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(fantasymapcraft_doc::MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    tab(&mut h, destination);
    assert!(h.state().tray_tools().contains(&"houses.row"), "the guide sends the reader to {destination}, where Houses must be available");
    click(&mut h, "Houses, tool");
    assert!(h.state().said().unwrap_or_default().contains("Houses"));
}

#[test]
fn first_hour_city_properties_call_the_next_lines_streets() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(fantasymapcraft_doc::MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    click(&mut h, "Street, tool");
    click(&mut h, "Properties ›");
    let words = format!("{} {}", told(&h), drawn(&h).into_iter().map(|(text, _)| text).collect::<Vec<_>>().join(" "));
    assert!(words.contains("New streets") && words.contains("Kind"), "{words}");
    assert!(!words.contains("Route class"), "{words}");
}

#[test]
fn first_hour_water_name_field_says_name_and_keeps_real_focus() {
    let mut m = Machine::new();
    let mut h = wide(&mut m);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    click(&mut h, "Water, style");
    let at = super::labels::centre(&h);
    click_map(&mut h, at, Modifiers::NONE);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"));
    assert!(h.get_by_role_and_label(Role::TextInput, "Name").accesskit_node().is_focused());
}
