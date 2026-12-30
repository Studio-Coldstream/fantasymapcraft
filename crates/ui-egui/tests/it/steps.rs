//! Roads, rivers and realms by placing points on the canvas (D166 J5, R5 V6a):
//! - a road drawn to end on an existing road makes a T junction;
//! - a river drawn from land out to sea is accepted and its mouth breaks the coast;
//! - the River brush (R5 LI4) drawn from the sea cuts the coast in one undo step and says so, and
//!   by keyboard draws an inland river that leaves the land as it is;
//! - a realm polygon on land fills with a palette colour (no stand-in colour notice);
//! - keyboard-only placing (Space, arrows, F6 context bar, Enter, Ctrl Z, Escape);
//! - Backspace removes the last point; fewer than 2 points (3 for realm) refused with a message;
//! - snap reach in map units shrinks as the view zooms in.

use std::sync::Arc;

use egui::accesskit::{Live, Role};
use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::list::{Defs, Item, Paint, PathStyle};
use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, Notice, Partition, View, Work, build_display_list};
use fantasymapcraft_doc::{CoreKind, LineEnd, LineShape, LineSide, Payload, RouteClass};
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_pack::Paint as PackPaint;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::steps::RoadClass;

use crate::{CMD, Machine, click, click_at, double_click_map, drag, focused_label, new_world, press, set_up, tab, until_committed};

fn click_map(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    let pos = h.state().screen_of(p);
    click_at(h, pos);
}

struct RouteInfo {
    class: RouteClass,
    junctions: Vec<(u32, ObjectId)>,
    steps: usize,
}

fn routes(h: &Harness<'_, Editor>) -> Vec<RouteInfo> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldPlaces) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Line(l) => match l.shape {
                LineShape::Route { class, .. } => {
                    Some(RouteInfo { class, junctions: l.junctions.iter().map(|j| (j.step, j.node)).collect(), steps: l.steps.len() })
                }
                LineShape::River { .. } => None,
            },
            _ => None,
        })
        .collect()
}

fn junctions(h: &Harness<'_, Editor>) -> Vec<ObjectId> {
    let map = h.state().session().map().unwrap();
    map.objects().iter().filter(|o| matches!(o.payload(), Payload::Junction(_))).map(|o| o.id()).collect()
}

fn rivers(h: &Harness<'_, Editor>) -> Vec<(ObjectId, LineSide, [LineEnd; 2])> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldWater) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Line(l) => match l.shape {
                LineShape::River { mouth, .. } => Some((id, mouth, l.ends)),
                LineShape::Route { .. } => None,
            },
            _ => None,
        })
        .collect()
}

fn realms(h: &Harness<'_, Editor>) -> Vec<(ObjectId, String)> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldRealms) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Realm(r) => Some((id, r.colour.as_str().to_owned())),
            _ => None,
        })
        .collect()
}

fn build_whole(h: &Harness<'_, Editor>) -> fantasymapcraft_derive::Built {
    let session = h.state().session();
    let (map, view_id) = session.view();
    let map = map.expect("open map");
    let look = session.look().expect("session look");
    let packs = session.packs();
    let region = map.meta().extent;
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    build_display_list(View { id: view_id, map, packs, fonts: Fonts::none(), workers: &InOrder }, look, Lod::FULL, region, &Partition::none(), &mut work)
        .expect("derive build succeeds")
}

/// Finds the clip on the land's coast water-line (the `consequence: true` group for `land` that
/// strokes; the look's coast treatment, filled, is a consequence group of its own).
fn coast_clip_of(defs: &Defs, items: &[Item], land: ObjectId) -> Option<Option<Arc<MultiPolygon>>> {
    for item in items {
        if let Item::Group { object, consequence, clip, items, .. } = item {
            let strokes = items.iter().any(|i| matches!(i, Item::Path { style: PathStyle::Stroke { .. }, .. }));
            if *object == Some(land) && *consequence && strokes {
                return Some(clip.and_then(|c| defs.clip(c).cloned()));
            }
            if let Some(found) = coast_clip_of(defs, items, land) {
                return Some(found);
            }
        }
    }
    None
}

/// Winding-number point-in-multipolygon check (in quanta).
fn point_in(mp: &MultiPolygon, x: f64, y: f64) -> bool {
    let mut winding = 0i32;
    for ring in mp.rings() {
        for (a, b) in ring.edges() {
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let side = (bx - ax) * (y - ay) - (x - ax) * (by - ay);
            if ay <= y && by > y && side > 0.0 {
                winding += 1;
            } else if ay > y && by <= y && side < 0.0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

fn has_fill_colour(items: &[Item], want: [u8; 3]) -> bool {
    for item in items {
        match item {
            Item::Path { paint: Paint::Solid(c), .. } if [c.0[0], c.0[1], c.0[2]] == want => return true,
            Item::Group { items, .. } if has_fill_colour(items, want) => return true,
            _ => {}
        }
    }
    false
}

/// D166 J5: Places tab offers Road (`route.draw`); a road drawn to end on an existing road makes a
/// T junction (the route's end is joined; one junction object exists); context bar switches route
/// class; one undo step removes the branch and its junction.
#[test]
fn a_road_drawn_to_end_on_an_existing_road_makes_a_junction() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    tab(&mut h, "Places");
    assert!(h.query_by_label("Road, tool").is_some(), "Places offers Road tool");
    assert!(h.query_by_label("Symbols, tool").is_some(), "Places keeps Symbols");
    click(&mut h, "Road, tool");

    // First road along y = 0: placing points is an overlay only until double-click finishes it.
    click_map(&mut h, [-200.0, 0.0]);
    assert_eq!(h.state().steps_points().len(), 1);
    assert!(routes(&h).is_empty(), "live line is an overlay, not a document change");
    double_click_map(&mut h, [200.0, 0.0]);
    until_committed(&mut h);

    let first = routes(&h);
    assert_eq!(first.len(), 1, "one road drawn: {:?}", h.state().said());
    assert_eq!(first[0].class, RouteClass::Road);
    assert!(junctions(&h).is_empty(), "one road alone makes no junction");

    // Switch class on the context bar to Trail and draw a second road ending on the first.
    click(&mut h, "Trail, kind");
    assert_eq!(h.state().road_class(), RoadClass::Trail);
    click_map(&mut h, [0.0, -200.0]);
    double_click_map(&mut h, [0.0, 2.0]);
    until_committed(&mut h);

    let all = routes(&h);
    let juncs = junctions(&h);
    assert_eq!(all.len(), 2, "two routes exist: {:?}", h.state().said());
    assert_eq!(juncs.len(), 1, "one junction object exists");
    let j = juncs[0];
    let branch = all.iter().find(|r| r.class == RouteClass::Trail).expect("second route is a Trail");
    let last_step = u32::try_from(branch.steps - 1).unwrap();
    assert!(branch.junctions.iter().any(|&(step, id)| step == last_step && id == j), "branch end is joined to junction {j:?}: {:?}", branch.junctions);
    let through = all.iter().find(|r| r.class == RouteClass::Road).expect("through road");
    assert!(through.junctions.iter().any(|&(_, id)| id == j), "through road meets the T junction: {:?}", through.junctions);
    assert!(h.state().session().map().unwrap().check_network().is_ok());

    // One undo step removes the branch road and its junction together.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1, "undo removed the branch road");
    assert!(junctions(&h).is_empty(), "undo removed the T junction");

    // Sea route class is also selectable on the context bar; double-click does not duplicate the
    // last point, and a quick third click (triple-click) does not leave a stray first point.
    click(&mut h, "Sea route, kind");
    assert_eq!(h.state().road_class(), RoadClass::SeaRoute);
    click_map(&mut h, [-200.0, 150.0]);
    h.run_steps(4);
    let end = h.state().screen_of([200.0, 150.0]);
    let delay = h.ctx.options(|o| o.input_options.max_double_click_delay);
    h.ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.6);
    h.event(Event::PointerMoved(end));
    h.step();
    for pressed in [true, false, true, false] {
        h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.step();
    h.run_steps(2);
    h.ctx.options_mut(|o| o.input_options.max_double_click_delay = delay);
    until_committed(&mut h);
    let sea = routes(&h).into_iter().find(|r| r.class == RouteClass::SeaRoute).expect("Sea route class sent to route.draw");
    assert_eq!(sea.steps, 2, "double-click did not duplicate the final point");
    assert!(h.state().steps_points().is_empty(), "triple-click leaves no stray point of a new shape");
}

/// D166 J5: Water tab offers River (`river.draw`); a river drawn from land out to sea is accepted,
/// its mouth breaks the coast, and derive reports nothing missing.
#[test]
fn a_river_drawn_from_land_out_to_sea_is_accepted_and_its_mouth_breaks_the_coast() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    // Paint a land block [-300, -300]..[300, 300] so coast is at x = 300.
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-300.0, -300.0], [300.0, -300.0], [300.0, 300.0], [-300.0, 300.0]]] }));
    until_committed(&mut h);
    let land = h
        .state()
        .session()
        .map()
        .unwrap()
        .layer(CoreKind::WorldLand)
        .unwrap()
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .copied()
        .next()
        .expect("land object");

    let before_notices = build_whole(&h).notices;

    tab(&mut h, "Water");
    assert!(h.query_by_label("River by points, tool").is_some(), "Water offers River tool");
    click(&mut h, "River by points, tool");

    click_map(&mut h, [0.0, 0.0]);
    click_map(&mut h, [160.0, 0.0]);
    // End just past the coast at x = 300 so the mouth breaks the coast line.
    double_click_map(&mut h, [302.0, 0.0]);
    until_committed(&mut h);
    h.run_steps(4);

    let list = rivers(&h);
    assert_eq!(list.len(), 1, "one river drawn: {:?}", h.state().said());
    assert_eq!(list[0].1, LineSide::Last, "sea end is the river mouth");
    assert_eq!(list[0].2[1], LineEnd::Coast, "mouth is at the coast");

    let built = build_whole(&h);
    assert_eq!(built.notices, before_notices, "derive reports nothing missing for the river: {:?}", built.notices);
    assert!(
        !built.notices.iter().any(|n| matches!(n, Notice::MouthsUnbroken { .. } | Notice::MissingRole { .. })),
        "no unbroken mouth or missing colour notice: {:?}",
        built.notices
    );

    // The coast water-line is clipped to exclude the mouth while staying drawn away from it.
    let clip = coast_clip_of(built.list.defs(), built.list.items(), land).expect("land water line group").expect("coast clip breaking at river mouth");
    let mu = QUANTA_PER_MU as f64;
    assert!(!point_in(&clip, 300.0 * mu, 0.0 * mu), "coast line is broken at the river mouth");
    assert!(point_in(&clip, 300.0 * mu, 200.0 * mu), "coast line stays intact away from the mouth");

    // One undo step removes the river.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(rivers(&h).is_empty(), "one undo removes the river");
}

/// The land outline of the land layer's first object, by its twice-area.
fn land_area(h: &Harness<'_, Editor>, land: ObjectId) -> i128 {
    match h.state().session().map().unwrap().object(land).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.outline.to_region().twice_area(),
        _ => panic!("not land"),
    }
}

/// R5 LI4 (D55): the River brush in Water, beside the River tool. Dragged from the sea into the
/// land it draws a river and cuts the coast at its mouth, says so, and one undo takes both back;
/// by keyboard (Space, arrows, Space) it draws an inland river and leaves the land as it is.
#[test]
fn the_river_brush_from_the_sea_cuts_the_coast_in_one_undo_step_and_says_so() {
    use fantasymapcraft_ui_egui::canvas::brush::Brush;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-300.0, -300.0], [300.0, -300.0], [300.0, 300.0], [-300.0, 300.0]]] }));
    until_committed(&mut h);
    let land = h.state().session().map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects().iter()).copied().next().unwrap();
    let area = land_area(&h, land);

    tab(&mut h, "Water");
    // Beside the River tool, named by its label and the command it runs.
    assert!(h.query_by_label("River by points, tool").is_some());
    click(&mut h, "Paint river, tool");
    assert_eq!(h.state().brush(), Some(Brush::River), "{:?}", h.state().said());
    assert!(h.state().said().is_some_and(|s| s.starts_with("Paint river:")), "{:?}", h.state().said());
    assert!(h.query_all_by_label_contains("River width:").next().is_some(), "the context bar shows the mouth width");

    // From the sea east of the block, in across its coast at x = 300.
    let path: Vec<[f64; 2]> = (0..=40).map(|i| [420.0 - 6.0 * i as f64, 10.0 * fantasymapcraft_base::canon::canon_sin_cos(i as f64 / 6.0).0]).collect();
    drag(&mut h, &path, |i| i % 3 == 0);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("its mouth cuts the coast"), "{said}");
    until_committed(&mut h);
    // Said once: the commit adds nothing of its own (#468 review).
    assert_eq!(h.state().said(), Some(said.as_str()), "the gesture was said again at its commit");
    assert_eq!(rivers(&h).len(), 1, "{:?}", h.state().said());
    assert!(land_area(&h, land) < area, "the coast was not cut");

    // One gesture, one undo step: both the river and the cut go.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(rivers(&h).is_empty(), "one undo removes the river");
    assert_eq!(land_area(&h, land), area, "one undo restores the coast");

    // By keyboard, inland from the view's centre: a river, the land untouched.
    press(&mut h, Modifiers::NONE, Key::Space);
    for key in [Key::ArrowRight, Key::ArrowRight, Key::ArrowDown, Key::ArrowRight, Key::ArrowRight, Key::ArrowDown] {
        press(&mut h, Modifiers::NONE, key);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("Drew a river inland") && said.contains("flows toward where you began"), "{said}");
    until_committed(&mut h);
    assert_eq!(rivers(&h).len(), 1, "{:?}", h.state().said());
    assert_eq!(land_area(&h, land), area, "an inland river changed the land");
}

/// #570: `]` widens the River brush, and the river drawn after it is stored with the wider mouth
/// (`river.brush`'s `mouth_width`), drawn the same way by keyboard each time.
#[test]
fn a_river_drawn_after_bracket_has_the_wider_mouth() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-300.0, -300.0], [300.0, -300.0], [300.0, 300.0], [-300.0, 300.0]]] }));
    until_committed(&mut h);
    tab(&mut h, "Water");
    click(&mut h, "Paint river, tool");
    let draw = |h: &mut Harness<'_, Editor>| {
        press(h, Modifiers::NONE, Key::Space);
        for key in [Key::ArrowRight, Key::ArrowRight, Key::ArrowDown, Key::ArrowRight] {
            press(h, Modifiers::NONE, key);
        }
        press(h, Modifiers::NONE, Key::Space);
        until_committed(h);
        let map = h.state().session().map().unwrap();
        match map.object(map.max_id().unwrap()).unwrap().payload() {
            Payload::Line(l) => match &l.shape {
                LineShape::River { preset, .. } => preset.mouth_width_mu,
                LineShape::Route { .. } => panic!("not a river"),
            },
            other => panic!("not a line: {other:?}"),
        }
    };
    let narrow = draw(&mut h);
    let before = h.state().brush_width();
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    assert!(h.state().brush_width() > before, "] widens the brush: {before:?} to {:?}", h.state().brush_width());
    let wide = draw(&mut h);
    assert_eq!(rivers(&h).len(), 2, "{:?}", h.state().said());
    assert!(wide > narrow, "the river drawn after ] has the wider mouth: {narrow} then {wide}");
}

/// D166 J5: Realms tab offers Realm (`realm.draw`); picking a palette colour on the context bar
/// and placing a polygon on land fills the realm in World Parchment's palette colour with no
/// stand-in colour notice.
#[test]
fn a_realm_polygon_on_land_fills_with_a_palette_colour_without_stand_in_notice() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-350.0, -350.0], [350.0, -350.0], [350.0, 350.0], [-350.0, 350.0]]] }));
    until_committed(&mut h);
    let before_notices = build_whole(&h).notices;

    tab(&mut h, "Realms");
    assert!(h.query_by_label("Realm, tool").is_some(), "Realms offers Realm tool");
    assert!(h.query_by_label_contains("No tools on this layer yet.").is_none(), "Realms no longer empty");
    click(&mut h, "Realm, tool");

    // Context bar exposes a named Realm colour radio group; choose colour 2 (realm_2).
    assert!(h.query_by_role_and_label(Role::RadioGroup, "Realm colour").is_some(), "Realm colour radio group exposed");
    click(&mut h, "2, realm colour");
    assert_eq!(h.state().realm_colour(), "realm_2");
    assert_eq!(h.get_by_label("2, realm colour").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));

    click_map(&mut h, [-180.0, -180.0]);
    click_map(&mut h, [180.0, -180.0]);
    click_map(&mut h, [180.0, 180.0]);
    double_click_map(&mut h, [-180.0, 180.0]);
    until_committed(&mut h);
    h.run_steps(4);

    let list = realms(&h);
    assert_eq!(list.len(), 1, "one realm drawn: {:?}", h.state().said());
    assert_eq!(list[0].1, "realm_2");

    let built = build_whole(&h);
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::RealmColour { .. })), "no stand-in colour notice on World Parchment: {:?}", built.notices);
    assert_eq!(built.notices, before_notices, "derive adds no notices for the realm: {:?}", built.notices);

    // Verify the realm is painted with World Parchment's realm_2 RGB from the loaded palette.
    let look = h.state().session().look().unwrap();
    let palette = h.state().session().packs().iter().find_map(|p| p.look(&look.id).and_then(|l| p.look_palette(l))).expect("World Parchment palette");
    let expected_rgb = match palette.roles.get(&fantasymapcraft_pack::Role::Realm2) {
        Some(PackPaint::Colour(c)) => [c.0[0], c.0[1], c.0[2]],
        other => panic!("expected solid colour for realm_2, got {other:?}"),
    };
    assert!(has_fill_colour(built.list.items(), expected_rgb), "display list fills realm with palette colour {expected_rgb:?}");

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(realms(&h).is_empty(), "one undo removes the realm");
}

/// D166 J5, rule 21: keyboard-only end-to-end flow — Space places points at the keyboard cursor,
/// F6 + arrows change context-bar settings without a trap, Enter ends (live-region announcements
/// of points and shapes), one undo step removes the whole shape, and Escape cancels with no change.
#[test]
fn keyboard_only_places_points_ends_undoes_and_escape_cancels() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let canvas_focused = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::Canvas).any(|n| n.accesskit_node().is_focused());

    // Alt+5 enters Places on its first tool, Road; Enter activates it.
    press(&mut h, Modifiers::ALT, Key::Num5);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Road, tool")), "Alt+5 focused Road: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(canvas_focused(&h), "activating Road focuses the canvas");

    // Shift+F6 reaches the context bar's Route class radio group; ArrowRight picks Trail; F6 returns to canvas.
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert_eq!(focused_label(&h).as_deref(), Some("Road, kind"));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Trail, kind"));
    assert_eq!(h.state().road_class(), RoadClass::Trail);
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "F6 returns focus to canvas (no trap)");

    // Space places points, live region announces each point; Enter ends and announces the shape.
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().said(), Some("Point 1 placed."));
    assert_eq!(h.get_by_label("Point 1 placed.").accesskit_node().live(), Live::Polite);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().said(), Some("Point 2 placed."));
    press(&mut h, Modifiers::NONE, Key::Enter);
    let drawn = h.state().said().unwrap_or_default().to_owned();
    assert!(drawn.contains("Drew Trail"), "shape creation announced: {drawn}");
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1, "one trail created by keyboard");
    assert_eq!(routes(&h)[0].class, RouteClass::Trail);

    // One undo step removes the whole shape.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(routes(&h).is_empty(), "one undo removed the trail");

    // Place two points then press Escape: cancels with no document change.
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 2);
    press(&mut h, Modifiers::NONE, Key::Escape);
    until_committed(&mut h);
    assert!(h.state().steps_points().is_empty(), "Escape cleared points");
    assert!(routes(&h).is_empty(), "Escape committed nothing");
    assert!(h.state().said().is_some_and(|s| s.contains("cancelled")), "cancellation announced: {:?}", h.state().said());
    assert!(canvas_focused(&h), "canvas keeps focus after Escape");

    // Realms by keyboard alone: Alt+6 focuses Realm, Shift+F6 picks colour 2, Space×3 + Enter draws, Ctrl+Z undoes.
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-800.0, -800.0], [800.0, -800.0], [800.0, 800.0], [-800.0, 800.0]]] }));
    until_committed(&mut h);
    press(&mut h, Modifiers::ALT, Key::Num6);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Realm, tool")), "Alt+6 focused Realm: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert_eq!(focused_label(&h).as_deref(), Some("1, realm colour"));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("2, realm colour"));
    assert_eq!(h.state().realm_colour(), "realm_2");
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h));

    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(realms(&h).len(), 1, "realm drawn by keyboard: {:?}", h.state().said());
    assert_eq!(realms(&h)[0].1, "realm_2");

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(realms(&h).is_empty(), "one undo removed the realm");
}

/// D166 J5: Backspace removes the last point; finishing with fewer than 2 points (Road, River)
/// or fewer than 3 points (Realm) is refused with an assertive message and keeps placed points.
#[test]
fn backspace_removes_last_point_and_too_few_points_are_refused() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    // Road: 1 point refused, Backspace from 2 -> 1 refused, then 2 points succeeds.
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let refusal = h.state().said().unwrap_or_default().to_owned();
    assert!(refusal.contains("at least 2 points"), "road refusal message: {refusal}");
    assert_eq!(h.get_by_label(&refusal).accesskit_node().live(), Live::Assertive);
    assert!(routes(&h).is_empty());
    assert_eq!(h.state().steps_points().len(), 1, "refusal keeps placed point");

    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 2);
    press(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(h.state().steps_points().len(), 1, "Backspace removed the last point");
    assert_eq!(h.state().said(), Some("Point removed: 1 left."));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().said().is_some_and(|s| s.contains("at least 2 points")));
    assert!(routes(&h).is_empty());

    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1, "after re-placing 2nd point, road succeeds");

    // River: 1 point refused.
    tab(&mut h, "Water");
    click(&mut h, "River by points, tool");
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().said().is_some_and(|s| s.contains("at least 2 points")), "river refusal: {:?}", h.state().said());
    assert!(rivers(&h).is_empty());

    // Realm: 2 points refused; Backspace from 3 -> 2 refused; re-placing 3rd succeeds.
    tab(&mut h, "Realms");
    click(&mut h, "Realm, tool");
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let realm_refusal = h.state().said().unwrap_or_default().to_owned();
    assert!(realm_refusal.contains("at least 3 points"), "realm refusal message: {realm_refusal}");
    assert_eq!(h.get_by_label(&realm_refusal).accesskit_node().live(), Live::Assertive);
    assert!(realms(&h).is_empty());

    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 3);
    press(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(h.state().steps_points().len(), 2, "Backspace took 3rd realm point back");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().said().is_some_and(|s| s.contains("at least 3 points")));
    assert!(realms(&h).is_empty());

    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(realms(&h).len(), 1, "after re-placing 3rd point, realm succeeds: {:?}", h.state().said());

    // Engine refusal (rule 15): locking Places refuses route.draw and shows the reason in the live region.
    tab(&mut h, "Places");
    h.state_mut().run("layer.set_locked", serde_json::json!({ "core": "world.places", "on": true }));
    until_committed(&mut h);
    click(&mut h, "Road, tool");
    click_map(&mut h, [-100.0, 0.0]);
    double_click_map(&mut h, [100.0, 0.0]);
    until_committed(&mut h);
    let locked_msg = h.state().said().unwrap_or_default().to_owned();
    assert!(locked_msg.to_lowercase().contains("locked"), "locked layer refusal shown: {locked_msg}");
    assert_eq!(h.get_by_label(&locked_msg).accesskit_node().live(), Live::Assertive);
    assert_eq!(routes(&h).len(), 1, "locked refusal added no route");
}

/// D166 J5: snap reach in map units shrinks as the view zooms in (both as a direct zoom relation
/// and in `route.draw` behaviour: an end at a fixed map distance snaps when zoomed out and stays
/// free when zoomed in).
#[test]
fn snap_reach_in_map_units_shrinks_as_the_view_zooms_in() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    let reach_wide = h.state().snap_reach_mu();
    // Snap reach is measured in screen points, so doubling the display scale does not shrink it.
    let ppp = h.ctx.pixels_per_point();
    h.ctx.set_pixels_per_point(ppp * 2.0);
    h.run_steps(2);
    assert_eq!(h.state().snap_reach_mu(), reach_wide, "snap reach stays in screen points across HiDPI scale");
    h.ctx.set_pixels_per_point(ppp);
    h.run_steps(2);

    press(&mut h, CMD, Key::Equals);
    h.run_steps(2);
    let reach_mid = h.state().snap_reach_mu();
    press(&mut h, CMD, Key::Equals);
    press(&mut h, CMD, Key::Equals);
    h.run_steps(2);
    let reach_close = h.state().snap_reach_mu();

    assert!(reach_wide > reach_mid && reach_mid > reach_close && reach_close > 0.0, "wide={reach_wide} mid={reach_mid} close={reach_close}");

    // Draw a base road along y = 0, then pick an end offset strictly between reach_close and reach_wide.
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    click_map(&mut h, [-200.0, 0.0]);
    double_click_map(&mut h, [200.0, 0.0]);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1);

    let offset = (reach_close + reach_wide) / 2.0;
    assert!(offset > reach_close && offset < reach_wide, "offset {offset} lies between {reach_close} and {reach_wide}");

    // Still zoomed in: ending at `offset` is outside reach_close -> stays free (no junction).
    click_map(&mut h, [0.0, offset + 60.0]);
    double_click_map(&mut h, [0.0, offset]);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 2);
    assert!(junctions(&h).is_empty(), "zoomed in (reach {reach_close}): end at {offset} stays free");

    // Undo, zoom back out to the wider view, and draw the same road -> inside reach_wide -> snaps!
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    click(&mut h, "Fit");
    h.run_steps(2);
    assert!(h.state().snap_reach_mu() > offset, "fitted reach {} covers offset {offset}", h.state().snap_reach_mu());
    click_map(&mut h, [0.0, offset + 60.0]);
    double_click_map(&mut h, [0.0, offset]);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 2);
    assert_eq!(junctions(&h).len(), 1, "zoomed out (reach {}): end at {offset} snaps into a junction", h.state().snap_reach_mu());
}

/// D166 J5: switching tabs, taking another tool (Select, brush) or opening a new map drops the
/// active steps tool and its placed points.
#[test]
fn switching_tab_tool_or_map_drops_steps_points() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let canvas_label = |h: &Harness<'_, Editor>| h.get_by_role(Role::Canvas).accesskit_node().label().unwrap_or_default().to_owned();

    // Switching layer tabs (Alt+3 to Water) drops Road and its points.
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    click_map(&mut h, [-100.0, 0.0]);
    assert_eq!(h.state().steps_points().len(), 1);
    assert!(canvas_label(&h).contains("Road"), "canvas names Road while active: {}", canvas_label(&h));
    press(&mut h, Modifiers::ALT, Key::Num3);
    assert!(h.state().steps_points().is_empty(), "tab switch clears placed points");
    assert!(!canvas_label(&h).contains("Road"), "tab switch drops Road tool: {}", canvas_label(&h));

    // Taking Select (V) drops Road and its points.
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    click_map(&mut h, [-100.0, 0.0]);
    assert_eq!(h.state().steps_points().len(), 1);
    press(&mut h, Modifiers::NONE, Key::V);
    assert!(h.state().steps_points().is_empty(), "Select clears placed points");
    assert!(!canvas_label(&h).contains("Road"), "Select drops Road tool: {}", canvas_label(&h));

    // Taking the Land brush (B) drops Road and its points.
    click(&mut h, "Road, tool");
    click_map(&mut h, [-100.0, 0.0]);
    assert_eq!(h.state().steps_points().len(), 1);
    press(&mut h, Modifiers::NONE, Key::B);
    assert!(h.state().steps_points().is_empty(), "taking brush clears placed points");
    assert!(!canvas_label(&h).contains("Road"), "taking brush drops Road tool: {}", canvas_label(&h));

    // Starting a new map drops Road and its points.
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    click_map(&mut h, [-100.0, 0.0]);
    assert_eq!(h.state().steps_points().len(), 1);
    let first_id = h.state().session().map().unwrap().meta().id;
    press(&mut h, CMD, Key::N);
    click(&mut h, "Empty sea");
    click(&mut h, "Start");
    set_up(&mut h);
    if h.query_by_label("Don't save").is_some() {
        click(&mut h, "Don't save");
        set_up(&mut h);
    }
    assert_ne!(h.state().session().map().unwrap().meta().id, first_id, "switched to a new map");
    assert!(h.state().steps_points().is_empty(), "map switch clears placed points");
    assert!(!canvas_label(&h).contains("Road"), "map switch drops Road tool: {}", canvas_label(&h));
}

/// Freehand placement shares the point commands and preserves clicked prefixes.
#[test]
fn dragged_steps_finish_or_extend_clicked_points() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    drag(&mut h, &[[-200.0, 0.0], [-100.0, 80.0], [0.0, 0.0], [100.0, 80.0]], |_| false);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1, "release finishes a dragged road: {:?}", h.state().said());
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(routes(&h).is_empty(), "one undo removes the drag");
    click_map(&mut h, [-200.0, 0.0]);
    drag(&mut h, &[[-200.0, 0.0], [-199.0, 0.0], [0.0, 100.0], [100.0, 0.0]], |_| false);
    assert!(routes(&h).is_empty(), "a clicked prefix keeps placement open");
    assert!(h.state().steps_points().len() >= 3, "drag extends the prefix");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1, "Enter finishes the extended prefix");
    tab(&mut h, "Realms");
    click(&mut h, "Realm, tool");
    drag(&mut h, &[[-200.0, -100.0], [200.0, -100.0], [0.0, 200.0]], |_| false);
    until_committed(&mut h);
    assert_eq!(realms(&h).len(), 1, "release closes a realm: {:?}", h.state().said());
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(realms(&h).is_empty());
    click_map(&mut h, [-200.0, 0.0]);
    tab(&mut h, "Places");
    assert!(h.state().said().is_some_and(|s| s.contains("dropped")), "too few points are said: {:?}", h.state().said());
    assert!(realms(&h).is_empty());
}

#[test]
fn leaving_points_finishes_or_announces_the_drop() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    click_map(&mut h, [-200.0, 0.0]);
    click_map(&mut h, [200.0, 0.0]);
    press(&mut h, Modifiers::NONE, Key::V);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1);
    assert!(h.state().said().is_some_and(|s| s.contains("Drew")), "finish announced beside tool switch: {:?}", h.state().said());
    click(&mut h, "Road, tool");
    click_map(&mut h, [0.0, 200.0]);
    press(&mut h, Modifiers::NONE, Key::V);
    assert_eq!(routes(&h).len(), 1);
    assert!(h.state().said().is_some_and(|s| s.contains("dropped")), "{:?}", h.state().said());
}

#[test]
fn closing_finishes_points_before_deciding_to_save() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("steps.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    crate::written(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    click_map(&mut h, [-200.0, 0.0]);
    click_map(&mut h, [200.0, 0.0]);
    h.state_mut().close();
    h.step();
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1);
    assert!(h.query_by_label("Don't save").is_some(), "the newly finished shape needs saving");
    h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::Save);
    crate::written(&mut h);
    h.run_steps(3);
    let bytes = crate::read(&m.fs, "steps.fmap").unwrap();
    let reopened = fantasymapcraft_engine::Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    assert!(reopened.map().unwrap().objects().iter().any(|o| matches!(o.payload(), Payload::Line(_))), "saved shape survives close");
}

// Regression inputs use raw events so egui's movement and hold thresholds are exercised.
fn pointer(h: &mut Harness<'_, Editor>, pos: egui::Pos2, pressed: bool) {
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    h.step();
}

fn slipping_click(hold: bool, double_only: bool) {
    {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        tab(&mut h, "Places");
        click(&mut h, "Road, tool");
        let start = h.state().screen_of([-200.0, 0.0]);
        h.event(Event::PointerMoved(start));
        h.step();
        if double_only {
            click_map(&mut h, [-200.0, 0.0]);
        } else {
            pointer(&mut h, start, true);
            if hold {
                h.run_steps(4);
            }
            let end = start + egui::vec2(if hold { 1.0 } else { 8.0 }, 0.0);
            h.event(Event::PointerMoved(end));
            h.step();
            pointer(&mut h, end, false);
            until_committed(&mut h);
            assert!(routes(&h).is_empty(), "a slip must not draw: {:?}", h.state().said());
            assert_eq!(h.state().steps_points().len(), 1);
            assert!(h.state().screen_of(h.state().steps_points()[0]).distance(start) < 0.01, "the point stays at the press");
        }
        if !double_only {
            return;
        }
        let end = h.state().screen_of([200.0, 0.0]);
        h.ctx.options_mut(|o| o.input_options.max_double_click_delay = 1.0);
        h.event(Event::PointerMoved(end));
        h.step();
        pointer(&mut h, end, true);
        pointer(&mut h, end, false);
        pointer(&mut h, end, true);
        let slip = end + egui::vec2(8.0, 0.0);
        h.event(Event::PointerMoved(slip));
        h.step();
        pointer(&mut h, slip, false);
        until_committed(&mut h);
        assert_eq!(routes(&h).len(), 1, "slipping double click finishes: {:?}", h.state().said());
    }
}

#[test]
fn a_refused_drag_does_not_spoil_the_next_realm() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Realms");
    click(&mut h, "Realm, tool");
    drag(&mut h, &[[-200.0, -100.0], [200.0, 200.0], [-200.0, 200.0], [200.0, -100.0]], |_| false);
    until_committed(&mut h);
    assert!(realms(&h).is_empty());
    assert!(h.state().steps_points().is_empty(), "refused fresh drag must clear");
    assert!(h.state().said().is_some_and(|s| s.contains("dropped") && s.contains("crosses")), "the refusal keeps its reason");
    drag(&mut h, &[[-200.0, -100.0], [200.0, -100.0], [0.0, 200.0]], |_| false);
    until_committed(&mut h);
    assert_eq!(realms(&h).len(), 1);
}

#[test]
fn a_realm_drag_trims_a_small_closing_overshoot() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Realms");
    click(&mut h, "Realm, tool");
    drag(&mut h, &[[-200.0, -100.0], [-190.0, -100.0], [200.0, -100.0], [0.0, 200.0], [-180.0, -105.0]], |_| false);
    until_committed(&mut h);
    assert_eq!(realms(&h).len(), 1, "{:?}", h.state().said());
}

#[test]
fn more_than_4096_moves_keep_the_whole_drag() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    let start = h.state().screen_of([-200.0, 0.0]);
    let end = h.state().screen_of([200.0, 0.0]);
    h.event(Event::PointerMoved(start));
    h.step();
    pointer(&mut h, start, true);
    for i in 1..=5000 {
        h.event(Event::PointerMoved(start.lerp(end, i as f32 / 5000.0)));
    }
    h.step();
    pointer(&mut h, end, false);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1, "{:?}", h.state().said());
    let map = h.state().session().map().unwrap();
    let line = map.objects().iter().find_map(|o| if let Payload::Line(l) = o.payload() { Some(l) } else { None }).unwrap();
    assert!(line.steps.last().unwrap().x - line.steps.first().unwrap().x > 300 * QUANTA_PER_MU);
}

#[test]
fn releasing_with_space_held_finishes_the_drag() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    let start = h.state().screen_of([-200.0, 0.0]);
    let end = h.state().screen_of([200.0, 0.0]);
    h.event(Event::PointerMoved(start));
    h.step();
    pointer(&mut h, start, true);
    h.event(Event::PointerMoved(end));
    h.step();
    h.event(Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.step();
    pointer(&mut h, end, false);
    until_committed(&mut h);
    assert_eq!(routes(&h).len(), 1, "release must finish before changing tools");
    assert!(h.state().steps_points().is_empty());
}

#[test]
fn a_shaky_click_places_one_point_at_the_press() {
    slipping_click(false, false);
}
#[test]
fn a_long_hold_places_one_point_at_the_press() {
    slipping_click(true, false);
}
#[test]
fn a_slipping_double_click_finishes() {
    slipping_click(false, true);
}

/// A river let go just short of another flows into it, as a road's end joins a road, and that is said; one undo takes back both. By
/// points, with the River brush, and an end dragged there afterwards. The arrow keys, whose steps are smaller, join nothing.
#[test]
fn a_river_drawn_just_short_of_another_flows_into_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-900.0, -700.0], [900.0, -700.0], [900.0, 700.0], [-900.0, 700.0]]] }));
    until_committed(&mut h);
    let preset = serde_json::json!({ "amplitude": 0, "jaggedness": 0, "irregularity": 0, "taper": -1, "width": 24 });
    h.state_mut().run("river.draw", serde_json::json!({ "name": "Rand", "steps": [[-600, 0], [600, 0]], "preset": preset }));
    until_committed(&mut h);
    let main = rivers(&h)[0].0;
    // Four screen points off its bank.
    let short = -12.0 - 4.0 / f64::from((h.state().screen_of([1.0, 0.0]) - h.state().screen_of([0.0, 0.0])).length());
    let newest = |h: &Harness<'_, Editor>| rivers(h).into_iter().find(|(id, ..)| *id != main);
    let said = |h: &Harness<'_, Editor>| h.state().said().unwrap_or_default().to_owned();

    tab(&mut h, "Water");
    click(&mut h, "River by points, tool");
    for p in [[0.0, -400.0], [40.0, -200.0], [0.0, short]] {
        click_map(&mut h, p);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let (_, side, ends) = newest(&h).unwrap();
    assert_eq!((side, ends[1]), (LineSide::Last, LineEnd::Joins(main)), "{}", said(&h));
    assert!(said(&h).contains("It flows into Rand."), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(newest(&h).is_none(), "one undo takes back the river and its end");

    click(&mut h, "Paint river, tool");
    let path: Vec<[f64; 2]> = (0..=20).map(|i| [200.0, -400.0 + (400.0 + short) * f64::from(i) / 20.0]).collect();
    drag(&mut h, &path, |_| true);
    until_committed(&mut h);
    let (_, side, ends) = newest(&h).unwrap();
    assert_eq!((side, ends[1]), (LineSide::Last, LineEnd::Joins(main)), "{}", said(&h));
    assert!(said(&h).contains("It flows into Rand."), "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);

    // One that ends far from it, its end dragged there.
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().run("river.draw", serde_json::json!({ "name": "Beck", "steps": [[-300, -400], [-300, -150]], "preset": { "amplitude": 0 } }));
    until_committed(&mut h);
    let (beck, _, ends) = newest(&h).unwrap();
    assert_eq!(ends, [LineEnd::Free; 2]);
    press(&mut h, Modifiers::NONE, Key::V);
    crate::until_index(&mut h);
    click_map(&mut h, [-300.0, -250.0]);
    assert_eq!(h.state().selection(), vec![beck], "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(3);
    drag(&mut h, &[[-300.0, -150.0], [-300.0, -80.0], [-300.0, short]], |_| true);
    until_committed(&mut h);
    let (_, side, ends) = newest(&h).unwrap();
    assert_eq!((side, ends[1]), (LineSide::Last, LineEnd::Joins(main)), "{}", said(&h));
    assert!(said(&h).contains("It flows into Rand."), "{}", said(&h));
}
