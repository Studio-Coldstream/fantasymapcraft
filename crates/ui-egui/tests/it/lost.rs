//! The graphics device lost under the window (#323), and the window opened again with the same editor; and the program ended
//! by it all the same.

use egui::accesskit::Role;
use fantasymapcraft_ui_egui::lost::{NoWindow, hold_frames, let_go};

use super::*;

const STARTED: &str = "The graphics device was lost and has been started again. Nothing on the map was lost.";
const WITHOUT: &str = "The graphics device was lost, so the map is now drawn without it, which can be slower. Nothing on the map was lost.";

/// A device of the test's own, to be lost: opened after the shared one, one after the other, while no other test uses the driver (#53).
fn own_gpu(test: &str) -> Option<Gpu> {
    turns::alone();
    let shared = gpu(test)?;
    turns::at_rest(&shared);
    let choice = if shared.caps().is_software() { AdapterChoice::Software } else { AdapterChoice::Any };
    Some(Gpu::headless(choice).unwrap().watched(|| {}))
}

fn lose(gpu: &Gpu) {
    gpu.device().destroy();
    let told = (0..60_000).any(|_| {
        gpu.health().probe(gpu.device());
        gpu.health().device_lost() || {
            std::thread::sleep(Duration::from_millis(1));
            false
        }
    });
    assert!(told, "the loss was never told of");
}

/// The window closed with its device, and the next one's is not asked for yet.
fn gone(h: &mut Harness<'_, Editor>) {
    hold_frames(&h.ctx, None);
    h.state_mut().graphics_gone();
}

/// The window opened again on `gpu`, as the desktop app does it.
fn open_again(h: &mut Harness<'_, Editor>, gpu: Option<Gpu>) {
    let ctx = h.ctx.clone();
    hold_frames(&ctx, gpu.clone());
    h.state_mut().graphics_changed(&ctx, gpu.map(|gpu| GpuHost { gpu, present: None }));
    let_go(&ctx, h.input_mut());
    h.run_steps(2);
}

fn hash(h: &Harness<'_, Editor>) -> impl PartialEq + std::fmt::Debug + use<> {
    h.state().session().map().unwrap().semantic_hash()
}

/// Lost with the pen down, and again while a name is typed: no frame is handed on to be drawn with the old device, the stroke so
/// far is on the map, the picture is drawn with the new device where it was, and the name goes on being typed.
#[test]
fn gpu_a_device_lost_under_the_pen_or_while_typing_loses_nothing() {
    let Some(first) = own_gpu("gpu_a_device_lost_under_the_pen_or_while_typing_loses_nothing") else { return };
    let mut m = Machine::new();
    m.gpu = Some(first.clone());
    let mut h = m.editor();
    hold_frames(&h.ctx, Some(first.clone()));
    new_world(&mut h);
    let mountain = place_at(&mut h, 300.0, -500.0, "Ash Fell");
    tab(&mut h, "Land");
    press(&mut h, Modifiers::NONE, Key::B);
    until_drawn(&mut h);
    assert!(h.state().canvas_route().is_gpu() && !h.output().shapes.is_empty());
    let view = |h: &Harness<'_, Editor>| [[0.0, 0.0], [100.0, 100.0]].map(|p| h.state().screen_of(p));
    let seen = view(&h);

    let path: Vec<Pos2> = (0..8).map(|i| h.state().screen_of([-300.0 + 40.0 * f64::from(i), 0.0])).collect();
    h.event(Event::PointerMoved(path[0]));
    h.step();
    h.event(Event::PointerButton { pos: path[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    for at in &path[1..5] {
        h.event(Event::PointerMoved(*at));
        h.step();
    }
    assert_eq!(land_objects(h.state()), 0, "the pen is down");
    lose(&first);
    // The pen goes on until the window has closed.
    for at in &path[5..] {
        h.event(Event::PointerMoved(*at));
        h.step();
        assert!(h.output().shapes.is_empty(), "a frame was handed on to a device that is gone");
    }
    gone(&mut h);
    let Some(second) = own_gpu("again") else { return };
    open_again(&mut h, Some(second.clone()));
    assert_eq!(h.state().said(), Some(STARTED));
    assert!(!h.output().shapes.is_empty());
    until_committed(&mut h);
    until_drawn(&mut h);
    assert_eq!(land_objects(h.state()), 1, "the stroke so far is on the map");
    assert!(h.state().canvas_route().is_gpu(), "{:?}", h.state().canvas_route());
    assert_eq!(view(&h), seen);
    let picture = h.state().canvas_picture().expect("a picture").unwrap();
    assert!(picture.complete);
    let (off, inked) = against_render(&h, &picture);
    assert!(off == 0 && inked > 0, "{off} pixels are not as the map is drawn, of {inked}");
    // The button is up: what the pointer does now paints nothing.
    let painted = hash(&h);
    for at in &path {
        h.event(Event::PointerMoved(*at));
        h.step();
    }
    until_committed(&mut h);
    assert_eq!(hash(&h), painted);

    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [300.0, -500.0], Modifiers::NONE);
    click(&mut h, "Properties ›");
    let field = |h: &Harness<'_, Editor>| {
        let name = h.get_all_by(|n| n.label().as_deref() == Some("Name") && n.value().is_some()).next().unwrap();
        (name.accesskit_node().value().unwrap_or_default(), name.is_focused())
    };
    h.get_all_by(|n| n.label().as_deref() == Some("Name") && n.value().is_some()).next().unwrap().focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("Old".into()));
    h.run_steps(2);
    lose(&second);
    h.event(Event::Text("ho".into()));
    h.run_steps(2);
    gone(&mut h);
    let Some(third) = own_gpu("and again") else { return };
    open_again(&mut h, Some(third));
    assert_eq!(field(&h), ("Oldho".to_owned(), true));
    h.event(Event::Text("rn".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().object(mountain).unwrap().name(), "Oldhorn");
}

/// That a software device has taken the place of a graphics card is said, though the card was let go before the other was there; and only once.
#[test]
fn gpu_the_map_drawn_without_the_card_from_now_on_is_said() {
    let Some(gpu) = gpu("gpu_the_map_drawn_without_the_card_from_now_on_is_said") else { return };
    let named = |kind| {
        let mut info = gpu.device().adapter_info();
        info.device_type = kind;
        Gpu::from_host(gpu.device().clone(), gpu.queue().clone(), &info)
    };
    let (card, software) = (named(wgpu::DeviceType::DiscreteGpu), named(wgpu::DeviceType::Cpu));
    let mut m = Machine::new();
    m.gpu = Some(card);
    let mut h = m.editor();
    new_world(&mut h);
    for said in [WITHOUT, STARTED] {
        gone(&mut h);
        // Where no window opened at the first try, the next one begins with the same.
        gone(&mut h);
        open_again(&mut h, Some(software.clone()));
        assert_eq!(h.state().said(), Some(said));
    }
}

/// The names of the textures there are besides egui's letters.
fn textures(h: &Harness<'_, Editor>) -> Vec<String> {
    let all = h.ctx.tex_manager();
    let all = all.read();
    all.allocated().map(|(_, t)| t.name.clone()).filter(|name| name != "egui_font_texture").collect()
}

/// A picture is a texture of the window it was made for: after a new one is opened none is held that the new one never got, and
/// the sheets have theirs again.
#[test]
fn no_picture_of_the_window_before_is_held_and_each_is_made_again() {
    let m = Machine::new();
    let mut h = m.editor();
    let ctx = h.ctx.clone();
    // The start screen's picture, with what shows how large things are.
    let shown = |h: &mut Harness<'_, Editor>, name: &str| step_until(h, |h| textures(h).iter().any(|t| t.contains(name)));
    for name in ["start picture", "size sample"] {
        assert!(shown(&mut h, name), "{:?}", textures(&h));
    }
    h.state_mut().graphics_changed(&ctx, None);
    assert_eq!(textures(&h), Vec::<String>::new());
    assert!(shown(&mut h, "start picture"));

    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    tab(&mut h, "Finish");
    click(&mut h, "Scale bar and frame, tool");
    h.get_by_role_and_label(Role::RadioButton, "One line, frame").click();
    until_committed(&mut h);
    until_drawn(&mut h);
    for (layer, sheet, name) in [
        ("Finish", "Symbols, tool", "symbol-thumb"),
        ("Paper", "Look, tool", "look picture"),
        ("Finish", "Scale bar and frame, tool", "corner picture"),
        ("Terrain", "Mountains brush, tool", "picture of a kind"),
    ] {
        tab(&mut h, layer);
        h.get_by_label_contains(sheet).click();
        h.run_steps(2);
        assert!(shown(&mut h, name), "{sheet}: {:?}", textures(&h));
        h.state_mut().graphics_changed(&ctx, None);
        assert_eq!(textures(&h), Vec::<String>::new(), "{sheet}");
        assert!(shown(&mut h, name), "{sheet}: not made again");
    }
    until_drawn(&mut h);
    assert!(shown(&mut h, "navigator"));
    assert!(h.query_all_by_role(Role::Canvas).next().is_some());
    h.state_mut().graphics_changed(&ctx, None);
    h.run_steps(2);
    assert_eq!(h.state().said(), Some(WITHOUT));
}

/// The program ended by a panic between two frames, as egui-wgpu ends it when the device goes while a frame is drawn: every
/// edit that was acknowledged is there after Recover.
#[test]
fn every_edit_acknowledged_before_a_panic_in_the_drawing_comes_back_with_recover() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    place_at(&mut h, 0.0, -100.0, "Ash Fell");
    place_at(&mut h, 80.0, -100.0, "Birk Fell");
    until_committed(&mut h);
    assert!(h.state_mut().wait_for_disk(DRAWN_WITHIN), "the last edit is acknowledged");
    h.run_steps(2);
    let before = hash(&h);
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _window = h;
        panic!("Failed to create staging buffer for index data");
    }));
    assert!(ended.is_err());
    m.fs.reboot();

    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?"));
    assert!(step_until(&mut h, |h| h.query_by_label_contains("Recover, map Untitled (world)").is_some()));
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(hash(&h), before);
}

/// No window can be opened again: the map's file stays as it was saved, and what came after is offered at the next start.
#[test]
fn without_a_window_the_file_stays_as_it_was_and_the_edits_wait_for_the_next_start() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("vale.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    written(&mut h);
    let file = read(&m.fs, "vale.fmap").unwrap();
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let edited = hash(&h);
    let said = h.state_mut().leave_without_window();
    assert!(h.state().is_closed() && said.contains("kept in the recovery folder"), "{said}");
    drop(h);
    assert_eq!(read(&m.fs, "vale.fmap").unwrap(), file);

    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?"));
    assert!(step_until(&mut h, |h| h.query_by_label_contains("Recover, map").is_some()));
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(hash(&h), edited);
}

/// The start after a session that ended without its window says so first, beside the question about the map it kept, and with what opening another says.
#[test]
fn the_next_start_says_why_the_last_session_ended() {
    let m = Machine::new();
    let mut h = m.editor();
    assert_eq!(h.state().if_no_window_comes(), NoWindow::NoMap);
    new_world(&mut h);
    m.answers.push("vale.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    written(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    assert_eq!(h.state().if_no_window_comes(), NoWindow::Kept);
    drop(h);

    let ended = NoWindow::of(NoWindow::Kept.id()).unwrap();
    let mut h = m.editor_then(true, |e| e.last_ended_without_window(ended));
    let told = |h: &Harness<'_, Editor>| h.state().said().is_some_and(|s| s.contains("The last session ended") && s.contains("Your map was kept"));
    assert!(told(&h) && asked(&h, "Recover a map?"), "{:?}", h.state().said());
    h.get_by_label("Later").click();
    h.run_steps(2);
    drop(h);

    let h = m.editor_then(true, |e| {
        e.last_ended_without_window(ended);
        e.start_again_with("vale.fmap".to_owned());
    });
    assert!(told(&h) && h.state().said().is_some_and(|s| s.contains("vale.fmap")), "{:?}", h.state().said());

    // Nothing keeps the edits of a map without a recovery folder, and that is said as it is.
    let mut h = Machine::new().editor_with(false);
    new_world(&mut h);
    assert_eq!(h.state().if_no_window_comes(), NoWindow::NotKept);
}
