//! The Biome brush on Land (`biome.paint`; R5 BI1c): painted by pointer and by keyboard alone, its
//! colour chosen with the arrows, each stroke one undo step, shown under the pen until the map
//! shows it; Erase takes biomes away.

use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{Biome, CoreKind, Payload};
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::{Brush, Pen};

use crate::{CMD, Machine, click, drag, focused_label, new_world, press, tab, until_committed, until_drawn};

pub(crate) fn biomes(h: &Harness<'_, Editor>) -> Vec<Biome> {
    let map = h.state().session().map().unwrap();
    let layer = map.layer(CoreKind::WorldLand).unwrap();
    let ids = layer.nodes.iter().flat_map(|n| n.objects().iter());
    ids.filter_map(|id| if let Payload::Biome(b) = map.object(*id)?.payload() { Some(b.clone()) } else { None }).collect()
}

pub(crate) fn land_and_brush(h: &mut Harness<'_, Editor>) {
    new_world(h);
    let square = [[-300.0, -300.0], [300.0, -300.0], [300.0, 300.0], [-300.0, 300.0]];
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [square] }));
    until_committed(h);
    tab(h, "Land");
    click(h, "Ground colour brush, tool");
    assert_eq!(h.state().brush(), Some(Brush::Biome), "{:?}", h.state().said());
}

/// How many strokes' previews the last frame drew: plain meshes of a great many points.
fn previews_drawn(h: &Harness<'_, Editor>) -> usize {
    let preview =
        |s: &egui::epaint::ClippedShape| matches!(&s.shape, egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::default() && m.vertices.len() > 100);
    h.output().shapes.iter().filter(|s| preview(s)).count()
}

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

#[test]
fn a_stroke_colours_the_land_in_one_undo_step_and_shows_until_the_map_does() {
    let m = Machine::new();
    let mut h = m.editor();
    land_and_brush(&mut h);
    let wide = h.state().brush_width().unwrap();

    h.state_mut().paint_pens(&[Pen::Down([-100.0, 0.0]), Pen::Move([0.0, 10.0])]);
    h.step();
    assert_eq!(h.state().biome_previews(), 1, "the stroke shows under the pen");
    assert!(biomes(&h).is_empty(), "nothing is painted before the pen lifts");
    h.state_mut().paint_pens(&[Pen::Move([60.0, 0.0]), Pen::Up(Some([100.0, 0.0]))]);
    assert!(said(&h).contains("grassland"), "{}", said(&h));
    assert_eq!(h.state().biome_previews(), 1, "it stays until the map shows the stroke");
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(h.state().biome_previews(), 0);

    let [b] = &biomes(&h)[..] else { panic!("one biome: {:?}", biomes(&h)) };
    assert_eq!(b.colour.as_str(), "biome_grass");
    let bounds = b.area.bounds().unwrap();
    let mu = |q: i64| q as f64 / 1024.0;
    assert!(mu(bounds.max().x - bounds.min().x) > 200.0 && mu(bounds.max().y - bounds.min().y) < wide * 1.2, "as wide as the footprint: {bounds:?}, {wide}");

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(biomes(&h).is_empty());

    // Escape withdraws a stroke and what shows of it.
    h.state_mut().paint_pens(&[Pen::Down([-100.0, 0.0]), Pen::Move([100.0, 0.0]), Pen::Cancel]);
    h.step();
    assert_eq!((h.state().biome_previews(), biomes(&h).len()), (0, 0));
}

/// While the map's new tiles are on their way: a lifted stroke shows whatever tool is in hand,
/// each until its own edit does, and one undone goes at once.
#[test]
fn a_lifted_stroke_shows_until_its_own_edit_does_and_goes_at_an_undo() {
    let m = Machine::new();
    let mut h = m.editor();
    land_and_brush(&mut h);
    until_drawn(&mut h);
    let stroke = |h: &mut Harness<'_, Editor>, y: f64| {
        h.state_mut().paint_pens(&[Pen::Down([-100.0, y]), Pen::Move([0.0, y]), Pen::Up(Some([100.0, y]))]);
    };

    h.state_mut().hold_canvas_tiles(true);
    stroke(&mut h, 0.0);
    until_committed(&mut h);
    assert_eq!(h.state().biome_previews(), 1, "its tiles are not here yet");
    stroke(&mut h, 120.0);
    assert_eq!(h.state().biome_previews(), 2);
    click(&mut h, "Put away");
    assert_eq!(h.state().brush(), None);
    until_committed(&mut h);
    assert_eq!(h.state().biome_previews(), 2, "putting the brush away hides neither");
    assert_eq!(previews_drawn(&h), 2, "both are drawn with no brush in hand");
    h.state_mut().hold_canvas_tiles(false);
    until_drawn(&mut h);
    assert_eq!(h.state().biome_previews(), 0);

    h.state_mut().hold_canvas_tiles(true);
    click(&mut h, "Ground colour brush, tool");
    stroke(&mut h, -120.0);
    press(&mut h, CMD, Key::Z);
    assert_eq!(h.state().biome_previews(), 0, "undone before the map showed it");
    until_committed(&mut h);
    h.state_mut().hold_canvas_tiles(false);
}

#[test]
fn the_keyboard_alone_chooses_a_biome_paints_it_and_erases_it() {
    let m = Machine::new();
    let mut h = m.editor();
    land_and_brush(&mut h);
    let to_bar = |h: &mut Harness<'_, Editor>| {
        for _ in 0..5 {
            press(h, Modifiers::NONE, Key::F6);
            if focused_label(h).is_some_and(|l| l.ends_with(", ground colour")) {
                return;
            }
        }
        panic!("F6 did not reach the colours: {:?}", focused_label(h));
    };
    to_bar(&mut h);
    assert_eq!(focused_label(&h).as_deref(), Some("Grassland, ground colour"));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Woodland, ground colour"), "the arrow moves the keyboard too");
    assert!(said(&h).contains("Woodland"), "{}", said(&h));
    let chosen = h.get_by_role_and_label(Role::RadioButton, "Woodland, ground colour").accesskit_node().toggled();
    assert_eq!(chosen, Some(Toggled::True));

    let stroke = |h: &mut Harness<'_, Editor>| {
        h.get_by_role(Role::Canvas).focus();
        h.run_steps(2);
        for key in [Key::Space, Key::ArrowRight, Key::ArrowRight, Key::Space] {
            press(h, Modifiers::NONE, key);
        }
        until_committed(h);
        press(h, Modifiers::NONE, Key::ArrowLeft);
        press(h, Modifiers::NONE, Key::ArrowLeft);
    };
    stroke(&mut h);
    assert_eq!(biomes(&h).iter().map(|b| b.colour.as_str()).collect::<Vec<_>>(), ["biome_forest"], "{}", said(&h));

    // The edge is round until it is asked to be rough; a rough one is asked of the command.
    let points = |h: &Harness<'_, Editor>| biomes(h)[0].area.rings().map(|r| r.points().len()).sum::<usize>();
    let round = points(&h);
    press(&mut h, Modifiers::COMMAND, Key::Z);
    until_committed(&mut h);
    assert!(biomes(&h).is_empty());
    h.get_by_role_and_label(Role::SpinButton, "Roughness").focus();
    h.step();
    h.event(egui::Event::Text("80".to_owned()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Roughness 80") && h.state().biome_brush().roughness == 0.8, "{}", said(&h));
    stroke(&mut h);
    assert!(points(&h) > round, "{} points against {round}", points(&h));

    // Its Erase comes after the colours, and pressed again it goes back to the one before; the soft edge is each biome's own then.
    to_bar(&mut h);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(focused_label(&h).as_deref(), Some("Grassland, ground colour"));
    crate::tab_to(&mut h, "Erase ground colour");
    for on in [true, false, true] {
        press(&mut h, Modifiers::NONE, Key::Space);
        assert_eq!(h.state().biome_brush().what_name() == "Erase", on, "{}", said(&h));
    }
    stroke(&mut h);
    assert!(biomes(&h).is_empty(), "{}", said(&h));
}

#[test]
fn with_no_land_or_a_locked_layer_the_brush_says_so_and_paints_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Land");
    click(&mut h, "Ground colour brush, tool");
    drag(&mut h, &[[0.0, 0.0], [50.0, 0.0], [100.0, 0.0]], |_| true);
    assert!(said(&h).contains("no land"), "{}", said(&h));

    let mut h = m.editor();
    land_and_brush(&mut h);
    h.state_mut().run("layer.set_locked", serde_json::json!({ "core": "world.land", "on": true }));
    until_committed(&mut h);
    drag(&mut h, &[[0.0, 0.0], [50.0, 0.0], [100.0, 0.0]], |_| true);
    assert!(said(&h).contains("locked"), "{}", said(&h));
    assert!(biomes(&h).is_empty());
}

/// Steps until every stroke shown has the rough edge of all of it, made beside the frames.
fn until_edged(h: &mut Harness<'_, Editor>) {
    for _ in 0..100 {
        h.step();
        if h.state().biome_edges_made() {
            return;
        }
        assert!(h.state_mut().wait_for_biome_edges(crate::DRAWN_WITHIN), "the rough edge did not come back");
    }
    panic!("the rough edge never caught up with the stroke");
}

/// A long stroke's rough edge is not waited for: it shows, round where its edge is not made yet, is lifted and kept
/// at once, and its edge comes while the map is drawn; Escape and an undo leave nothing of one being made.
#[test]
fn a_long_rough_stroke_goes_on_while_its_edge_is_made() {
    let m = Machine::new();
    let mut h = m.editor();
    land_and_brush(&mut h);
    until_drawn(&mut h);
    h.get_by_role_and_label(Role::SpinButton, "Roughness").focus();
    h.step();
    h.event(egui::Event::Text("100".to_owned()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    // Round and round, some thousands of samples.
    let round: Vec<Pen> = (0..4000)
        .map(|i| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(i) / 97.0);
            Pen::Move([(100.0 + f64::from(i) / 40.0) * cos, (100.0 + f64::from(i) / 40.0) * sin])
        })
        .collect();
    h.state_mut().hold_canvas_tiles(true);
    h.state_mut().paint_pens(&[Pen::Down([100.0, 0.0])]);
    until_edged(&mut h);
    h.state_mut().paint_pens(&round[..2000]);
    assert!(!h.state().biome_edges_made(), "its edge is made beside the frame");
    assert!(h.state().biome_stroke_at([-100.0, 0.0]).unwrap() > 0.9, "and it shows all the same");
    h.step();
    h.state_mut().paint_pens(&round[2000..]);
    h.state_mut().paint_pens(&[Pen::Up(None)]);
    assert!(said(&h).contains("Painted"), "{}", said(&h));
    assert!(!h.state().biome_edges_made());
    until_committed(&mut h);
    assert_eq!((biomes(&h).len(), h.state().biome_previews()), (1, 1));
    until_edged(&mut h);
    press(&mut h, CMD, Key::Z);
    assert_eq!(h.state().biome_previews(), 0);
    until_committed(&mut h);
    h.state_mut().paint_pens(&round[..1]);
    h.state_mut().paint_pens(&[Pen::Down([100.0, 0.0])]);
    h.state_mut().paint_pens(&round);
    h.step();
    h.state_mut().paint_pens(&[Pen::Cancel]);
    h.step();
    assert_eq!((h.state().biome_previews(), biomes(&h).len()), (0, 0));
    h.state_mut().hold_canvas_tiles(false);
}

/// What is under the pen has the rough edge the stroke is kept with, whatever the seed makes of it, and not the plain one of the same
/// stroke without roughness.
#[test]
fn a_rough_edge_shows_while_the_pen_is_down_as_it_is_kept() {
    let m = Machine::new();
    let mut h = m.editor();
    land_and_brush(&mut h);
    let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    // The same stroke at `roughness`: how strong it shows on a lattice past all it may reach, then as it is kept.
    let mut stroke = |roughness: &str| {
        h.get_by_role_and_label(Role::SpinButton, "Roughness").focus();
        h.step();
        h.event(egui::Event::Text(roughness.to_owned()));
        press(&mut h, Modifiers::NONE, Key::Enter);
        let path: Vec<egui::Pos2> = [[-150.0, 0.0], [-50.0, 20.0], [50.0, -20.0], [150.0, 0.0]].iter().map(|p| h.state().screen_of(*p)).collect();
        h.event(egui::Event::PointerMoved(path[0]));
        h.step();
        h.event(button(path[0], true));
        h.step();
        for p in &path[1..] {
            h.event(egui::Event::PointerMoved(*p));
            h.step();
        }
        until_edged(&mut h);
        let at = (-60..=60).flat_map(|i| (-60..=60).map(move |j| [f64::from(i) * 8.0, f64::from(j) * 8.0]));
        let shown: Vec<([f64; 2], f32)> = at.map(|p| (p, h.state().biome_stroke_at(p).unwrap())).collect();
        h.event(button(path[3], false));
        until_committed(&mut h);
        let kept = biomes(&h).remove(0);
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
        (shown, kept)
    };
    let ((shown, rough), (_, plain)) = (stroke("100"), stroke("0"));
    // Where `shown` is not as the stroke `kept` is there: how many places are weak well inside its edge, and how many are seen well outside.
    // A lattice point is up to a cell from where it is asked.
    let unlike = |kept: &Biome| {
        let soft = f64::from(kept.softness) / 1024.0;
        let (mut all, mut weak, mut seen) = ([0; 2], 0, 0);
        for &(p, strength) in &shown {
            let far = away(&kept.area, p);
            if far < -10.0 {
                all[0] += 1;
                weak += usize::from(strength <= 0.99);
            } else if far > soft + 10.0 {
                all[1] += 1;
                seen += usize::from(strength != 0.0);
            }
        }
        assert!(all[0] > 0 && all[1] > 0, "some of the lattice is in it and some past it: {all:?}");
        (weak, seen)
    };
    assert_eq!(unlike(&rough), (0, 0), "weak in it, seen past it");
    // Not the plain one's: it is seen past that, and what is kept leaves out some of it.
    let (_, seen) = unlike(&plain);
    let mut edge = plain.area.rings().flat_map(|r| r.points()).map(|q| [q.x as f64 / 1024.0, q.y as f64 / 1024.0]);
    let inward = edge.any(|p| away(&rough.area, p) > 0.0);
    assert!(seen > 0 && inward, "a rough edge goes out from the plain one and in from it: {seen}, {inward}");
}

/// How far `p` (map units) is from the edge of `area`: less than 0 inside.
fn away(area: &fantasymapcraft_geom::MultiPolygon, p: [f64; 2]) -> f64 {
    let (mut far, mut inside) = (f64::MAX, false);
    for (a, b) in area.rings().flat_map(|r| r.edges()) {
        let [a, b] = [a, b].map(|q| [q.x as f64 / 1024.0, q.y as f64 / 1024.0]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let (x, y) = (a[0] + dx * t - p[0], a[1] + dy * t - p[1]);
        far = far.min((x * x + y * y).sqrt());
        if (a[1] <= p[1]) != (b[1] <= p[1]) && p[0] < a[0] + dx * (p[1] - a[1]) / dy {
            inside = !inside;
        }
    }
    if inside { -far } else { far }
}
