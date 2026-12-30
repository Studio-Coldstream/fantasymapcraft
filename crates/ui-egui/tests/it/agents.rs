//! Automation in the open editor (R5 AU3): what a connected client asks for, run on the user's map
//! beside them. The connection itself is `mcp`'s (`mcp/it::window`); here a channel stands in.
use std::sync::mpsc::{Receiver, Sender, channel};

use fantasymapcraft_base::Explain;
use fantasymapcraft_base::io::{AuthorityKind, IoRefusal, PathRequest, RefusalKind, ReplaceTarget, Source};
use fantasymapcraft_engine::{AgentCall, AgentClient, AgentRequest, Authority, Caller, Outcome, Refusal};
use fantasymapcraft_ui_egui::Automation;
use serde_json::{Value, json};

use super::*;

/// A client's files: it has none, and says so in words of its own.
struct NoFiles;
const NO_FILES: &str = "outside this client's folders";

impl Files for NoFiles {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::Confined { read_roots: vec!["/in".into()], write_roots: vec!["/out".into()] }
    }
    fn open_read(&self, _: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, NO_FILES))
    }
    fn replace_target(&self, _: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, NO_FILES))
    }
}

/// One client, connected whenever automation is on.
struct One(Option<Receiver<AgentCall>>);

impl Automation for One {
    fn start(&mut self, _: Arc<dyn Fn() + Send + Sync>) -> Result<Receiver<AgentCall>, String> {
        self.0.take().ok_or_else(|| "started twice".into())
    }
    fn stop(&mut self) {}
    fn clients(&self) -> Vec<AgentClient> {
        vec![AgentClient { name: "Scribe".into(), read_roots: vec!["/in".into()], write_roots: vec!["/out".into()] }]
    }
}

/// Where the client's commands go, once automation is on.
pub(crate) struct Client(Sender<AgentCall>);

impl Client {
    /// Lets one into `h`, which has not started automation yet.
    pub(crate) fn of(h: &mut Harness<'_, Editor>) -> Client {
        let (send, calls) = channel();
        h.state_mut().set_automation(Box::new(One(Some(calls))));
        Client(send)
    }

    pub(crate) fn on(h: &mut Harness<'_, Editor>) -> Client {
        let client = Client::of(h);
        let ctx = h.ctx.clone();
        h.state_mut().start_automation(&ctx);
        client
    }

    /// Asks for `tool` and gives where its answer arrives.
    pub(crate) fn send(&self, request: &Arc<AgentRequest>, tool: &'static str, params: Value) -> Receiver<Result<Outcome, Refusal>> {
        let (done, answer) = channel();
        let authority = Authority::with_files(Caller::Mcp, Arc::new(NoFiles)).for_request(request.clone());
        let call = AgentCall::new(tool, params, authority, move |r| {
            let _ = done.send(r);
        });
        assert!(self.0.send(call).is_ok(), "automation is on");
        answer
    }

    /// Asks for `tool` and runs frames until it is answered.
    pub(crate) fn ask(&self, h: &mut Harness<'_, Editor>, request: &Arc<AgentRequest>, tool: &'static str, params: Value) -> Result<Outcome, Refusal> {
        let answer = self.send(request, tool, params);
        for _ in 0..6000 {
            h.step();
            if let Ok(r) = answer.recv_timeout(std::time::Duration::from_millis(5)) {
                h.run_steps(2);
                return r;
            }
            assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        }
        panic!("{tool} was not answered");
    }
}

pub(crate) fn request(id: u64, title: &str) -> Arc<AgentRequest> {
    Arc::new(AgentRequest { id, title: title.to_owned(), client: "Scribe".to_owned() })
}

pub(crate) fn why(r: Result<Outcome, Refusal>) -> String {
    r.unwrap_err().message().english()
}

/// Off until the user turns it on, shown in the title bar with who is connected and what files they
/// reach, and stopped from there.
#[test]
fn automation_is_on_only_while_the_user_lets_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "File");
    assert!(h.query_by_label("Let automation connect").is_none(), "nothing to connect with");
    click(&mut h, "File");
    let client = Client::of(&mut h);
    h.run_steps(2);
    assert!(!h.state().automation_on() && h.query_by_label("Automation connected").is_none());
    click(&mut h, "File");
    click(&mut h, "Let automation connect");
    click(&mut h, "Automation connected");
    assert!(h.query_by_label("Scribe is connected.").is_some() && h.query_by_label("Writes files in /out").is_some());
    click(&mut h, "Stop automation");
    assert!(!h.state().automation_on() && h.query_by_label("Automation connected").is_none());
    assert!(client.0.send(AgentCall::new("map.describe", json!({}), Authority::without_files(Caller::Mcp), |_| ())).is_err(), "nobody listens");
}

/// A connected program changes how the editor looks by the command the View menu uses, and the editor says so; what is no
/// setting is refused.
#[test]
fn a_client_changes_a_setting_and_the_editor_follows() {
    let m = Machine::new();
    let mut h = m.editor();
    let client = Client::on(&mut h);
    let asked = request(1, "Dark, please");
    let set = |key: &str, value: Value| json!({ "key": key, "value": value });
    let done = client.ask(&mut h, &asked, "settings.set", set("appearance.theme", json!("contrast_dark"))).unwrap();
    assert_eq!((done.value["before"].as_str(), done.value["kept"].as_bool()), (Some("system"), Some(false)));
    h.run_steps(2);
    assert!(h.ctx.global_style().visuals.dark_mode && h.state().said().unwrap_or_default().contains("High contrast (dark)"));
    assert!(client.ask(&mut h, &asked, "settings.set", set("appearance.text_size", json!(300))).is_err());
    assert!(client.ask(&mut h, &asked, "settings.set", set("appearance", json!({}))).is_err());
}

/// With automation on in a small window with large text, the title bar's controls do not lie over each other.
#[test]
fn the_title_bar_keeps_its_controls_apart_when_they_do_not_fit() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(400.0, 300.0);
    let mut h = m.editor();
    new_world(&mut h);
    let _client = Client::on(&mut h);
    h.run_steps(3);
    let labels = ["File", "Edit", "View", "Help", "Search map and commands", "Undo", "Redo", "Export", "Automation connected"];
    let places: Vec<_> = labels.iter().map(|l| (l, h.get_by_label(l).rect())).collect();
    for pair in places.windows(2) {
        assert!(pair[0].1.right() <= pair[1].1.left(), "{:?} lies over {:?}", pair[0], pair[1]);
    }
}

/// Automation that is on with nobody connected.
struct Nobody(Sender<AgentCall>);

pub(crate) fn nobody() -> Box<dyn Automation> {
    Box::new(Nobody(channel().0))
}

impl Automation for Nobody {
    fn start(&mut self, _: Arc<dyn Fn() + Send + Sync>) -> Result<Receiver<AgentCall>, String> {
        let (send, calls) = channel();
        self.0 = send;
        Ok(calls)
    }
    fn stop(&mut self) {}
    fn clients(&self) -> Vec<AgentClient> {
        Vec::new()
    }
}

/// The title bar scrolls sideways only where what is in it does not fit: with room to spare it stands still and shows all of itself, whatever
/// it says of saving and of automation, at every size of the text and of the screen's pixels.
#[test]
fn the_title_bar_does_not_scroll_with_room_to_spare() {
    use egui::accesskit::Role;
    let scrolls = |h: &Harness<'_, Editor>| h.query_all_by_role(Role::ScrollBar).any(|n| n.rect().center().y < h.get_by_label("File").rect().bottom() + 16.0);
    let mut scrolled = 0;
    for automation in ["", "Automation on", "Automation connected"] {
        for saving in ["Saved", "Edited, not saved", "Changed elsewhere"] {
            let m = Machine::new();
            let mut h = if saving == "Saved" {
                let mut h = m.editor();
                new_world(&mut h);
                crate::saving::save_as_in_maps(&m, &mut h, "own.fmap");
                h
            } else {
                crate::saving::edited_in_both(&m).0
            };
            if saving == "Changed elsewhere" {
                h.event(egui::Event::WindowFocused(true));
                h.step();
                assert!(h.state_mut().wait_for_look(std::time::Duration::from_secs(60)));
            }
            let _client = match automation {
                "Automation on" => {
                    h.state_mut().set_automation(nobody());
                    let ctx = h.ctx.clone();
                    h.state_mut().start_automation(&ctx);
                    None
                }
                "Automation connected" => Some(Client::on(&mut h)),
                _ => None,
            };
            for ppp in [1.0, 1.1, 1.25, 4.0 / 3.0, 1.5, 1.75, 2.0, 3.0] {
                h.set_pixels_per_point(ppp);
                h.run_steps(2);
                let mut look = |width: f32| {
                    h.set_size(egui::Vec2::new(width, 820.0));
                    h.run_steps(4);
                    let last = if automation.is_empty() { "Export" } else { automation };
                    let [state, search, last] = [saving, "Search map and commands", last].map(|l| h.get_by_label(l).rect());
                    (scrolls(&h), state, search, last)
                };
                // What it takes when all of it is shown.
                let (_, state, search, last) = look(2600.0);
                let needs = state.right() + last.right() - search.left() + 24.0;
                for width in [360.0, 900.0, 1024.0, 1163.7, 1280.0, 1366.0, 1600.0, 1920.0, needs.ceil(), needs + 0.4] {
                    let (bar, _, search, last) = look(width);
                    let what = format!("{automation:?}, {saving:?}, {width} wide at {ppp}");
                    if width >= needs {
                        assert!(!bar, "{what}: it needs {needs}");
                        assert!(last.right() <= width + 0.5 && search.left() > 0.0, "{what}: {search:?} {last:?}");
                    }
                    scrolled += usize::from(bar);
                }
            }
        }
    }
    assert!(scrolled > 0, "where it does not fit it does");
}

/// The layers' strip stands still too where all its tabs fit.
#[test]
fn the_layers_strip_does_not_scroll_with_room_to_spare() {
    use egui::accesskit::Role;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut scrolled = 0;
    for ppp in [1.0, 1.1, 1.25, 4.0 / 3.0, 1.5, 2.0] {
        h.set_pixels_per_point(ppp);
        h.run_steps(2);
        let mut look = |width: f32| {
            h.set_size(egui::Vec2::new(width, 820.0));
            h.run_steps(4);
            let tabs: Vec<egui::Rect> = h.query_all_by_role(Role::Tab).map(|n| n.rect()).collect();
            let bar = h.query_all_by_role(Role::ScrollBar).any(|n| n.rect().center().y > tabs[0].top() - 8.0 && n.rect().center().y < tabs[0].bottom() + 16.0);
            (bar, tabs.iter().map(egui::Rect::right).fold(0.0, f32::max))
        };
        // The panel and the window end a margin after them.
        let needs = look(2600.0).1 + 24.0;
        for width in [300.0, needs - 200.0, needs - 24.0, needs - 4.0, needs, needs + 0.4, needs + 40.0] {
            let (bar, right) = look(width);
            // With their pictures, or without and closer: what is in sight does not move.
            assert!(bar || right <= width + 0.5, "{width} wide at {ppp}: the last tab ends at {right}");
            assert!(!bar || right + 24.0 > width, "{width} wide at {ppp}: a bar, though the last tab ends at {right}");
            scrolled += usize::from(bar);
        }
    }
    assert!(scrolled > 0, "where they do not fit it does");
}

/// An edit is answered when it is kept, with the result its commit gave; the map, the files and the
/// steps that are the user's stay theirs.
#[test]
fn a_client_edits_the_open_map_and_leaves_what_is_the_users() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = Client::on(&mut h);
    let asked = request(1, "Name the map");
    let named = client.ask(&mut h, &asked, "map.set_title", json!({ "title": "Skerries" })).unwrap();
    assert_eq!((named.value["state"].as_str(), named.value["saved"].as_bool()), (Some("committed"), Some(true)), "{}", named.value);
    assert_eq!(h.state().session().map().unwrap().meta().title, "Skerries");

    let seen = client.ask(&mut h, &asked, "render.preview", json!({ "max_side": 64 })).unwrap();
    assert!(seen.image.is_some_and(|p| p.width().max(p.height()) == 64));

    // A mistake, the user's map and files outside its folders are refused, and change nothing.
    let hash = |h: &Harness<'_, Editor>| fantasymapcraft_doc::semantic_hash(h.state().session().map().unwrap());
    let before = hash(&h);
    assert!(client.ask(&mut h, &asked, "map.set_title", json!({ "name": 3 })).is_err());
    assert!(why(client.ask(&mut h, &asked, "map.new", json!({ "kind": "world" }))).contains("ask them"));
    assert!(why(client.ask(&mut h, &asked, "map.save", json!({ "out": "north.fmap" }))).contains("ask them"));
    let export = why(client.ask(&mut h, &asked, "export.png", json!({ "out": "north.png", "width": 64 })));
    assert!(export.contains(NO_FILES), "{export}");
    let locked = |on: bool| json!({ "core": "world.land", "on": on });
    client.ask(&mut h, &asked, "layer.set_locked", locked(true)).unwrap();
    assert!(why(client.ask(&mut h, &asked, "layer.set_locked", locked(false))).contains("ask the person to unlock"));
    assert!(why(client.ask(&mut h, &asked, "object.set_locked", json!({ "ids": [1], "locked": false }))).contains("ask the person to unlock"));
    assert!(why(client.ask(&mut h, &asked, "paper.adjust_reference", json!({ "locked": false }))).contains("ask the person to unlock"));
    client.ask(&mut h, &asked, "history.undo", Value::Null).unwrap();
    assert_eq!(hash(&h), before);

    // It takes back its own steps, and the user's neither by one nor by going back past them.
    let mine = named.value["command"].as_u64().unwrap();
    client.ask(&mut h, &asked, "history.undo", Value::Null).unwrap();
    client.ask(&mut h, &asked, "history.redo", Value::Null).unwrap();
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Extra" }));
    until_committed(&mut h);
    let after = hash(&h);
    for (tool, params) in [("history.undo", Value::Null), ("history.undo_to", json!({ "command": mine }))] {
        assert!(why(client.ask(&mut h, &asked, tool, params)).contains("theirs to do"), "{tool}");
    }
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(why(client.ask(&mut h, &asked, "history.redo", Value::Null)).contains("theirs to do"));
    h.state_mut().redo();
    until_committed(&mut h);
    assert_eq!(hash(&h), after);
}

/// A client's undo that would take an edit of the user's is refused while that edit is still on its
/// way to the disk, and once it is stored.
#[test]
fn a_client_does_not_take_back_an_edit_the_user_is_saving() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = Client::on(&mut h);
    let asked = request(1, "Name the map");
    let named = client.ask(&mut h, &asked, "map.set_title", json!({ "title": "Skerries" })).unwrap();
    // Ownership is refused even while the user's write is held, before any disk wait.
    h.state_mut().pace_disk_lane(false);
    let held = h.state().disk_lane_hooks().0;
    held.store(true, std::sync::atomic::Ordering::SeqCst);
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Extra" }));
    let written = |h: &Harness<'_, Editor>| h.state().session().pending().any(|(_, s)| s == fantasymapcraft_engine::TxState::Committing);
    for _ in 0..600 {
        if written(&h) {
            break;
        }
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN));
        h.step();
    }
    assert!(written(&h), "the user's edit is with the disk");
    let answer = client.send(&asked, "history.undo_to", json!({ "command": named.value["command"] }));
    h.step();
    assert!(why(answer.try_recv().unwrap()).contains("theirs to do"));
    held.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(h.state_mut().wait_for_disk(DRAWN_WITHIN));
    h.state_mut().pace_disk_lane(true);
    until_committed(&mut h);
    let answer = client.send(&asked, "history.undo_to", json!({ "command": named.value["command"] }));
    h.step();
    assert!(why(answer.try_recv().unwrap()).contains("theirs to do"));
    let map = h.state().session().map().unwrap();
    assert_eq!(map.meta().title, "Skerries");
    assert!(map.layers().iter().flat_map(|c| &c.nodes).any(|n| n.name == "Extra"));
}

/// Jobs wait behind one another; those asked of a map that was closed meanwhile never run on the
/// next, and are all answered at once.
#[test]
fn a_job_that_waited_does_not_run_on_the_next_map() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/a.fmap");
    h.state_mut().save(true);
    until_committed(&mut h);
    new_world(&mut h);
    m.answers.push("maps/b.fmap");
    h.state_mut().save(true);
    until_committed(&mut h);
    let client = Client::on(&mut h);
    let asked = request(1, "Show me the map");
    let answers = [512, 64, 64].map(|side| client.send(&asked, "render.preview", json!({ "max_side": side })));
    h.step();
    assert!(answers.iter().all(|a| a.try_recv().is_err()), "one runs, two wait");
    h.state_mut().open_path("maps/a.fmap");
    for _ in 0..600 {
        h.step();
        if let Ok(r) = answers[1].recv_timeout(std::time::Duration::from_millis(5)) {
            assert!(why(r).contains("closed the map"));
            assert!(why(answers[2].try_recv().unwrap()).contains("closed the map"), "in the same frame");
            return;
        }
    }
    panic!("the job that waited was not answered");
}

/// An edit the user takes back before it is kept is answered as such.
#[test]
fn an_edit_that_never_commits_is_answered() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = Client::on(&mut h);
    // The disk is busy with a save's mark.
    h.state_mut().pace_disk_lane(false);
    h.state().disk_lane_hooks().0.store(true, std::sync::atomic::Ordering::SeqCst);
    m.answers.push("maps/a.fmap");
    h.state_mut().save(true);
    h.step();
    let answer = client.send(&request(1, "Name the map"), "map.set_title", json!({ "title": "Skerries" }));
    h.step();
    assert_eq!(h.state().pending().len(), 1);
    h.state_mut().undo();
    h.run_steps(3);
    assert!(why(answer.try_recv().unwrap()).contains("undone before"), "{:?}", h.state().said());
}

/// Before it is on, the menu says what automation may do; on, with nobody connected, how a program connects; and what is on the map can be locked
/// for it in one step, which no program undoes, and unlocked again.
#[test]
fn the_menu_says_how_to_connect_and_keeps_the_persons_things() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let calls = Client::of(&mut h);
    h.run_steps(2);
    click(&mut h, "File");
    let about = h.get_by_label("Let automation connect").accesskit_node().description().unwrap_or_default();
    assert!(about.contains("cannot open, save or close maps"), "{about}");
    click(&mut h, "Let automation connect");
    h.run_steps(2);
    for (slot, x) in [("terrain.hill", -100.0), ("terrain.mountain", 100.0)] {
        h.state_mut().run("symbol.place", json!({ "slot": slot, "x": x, "y": 0 }));
        until_committed(&mut h);
    }
    let steps = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let before = (steps(&h), h.state().session().map().unwrap().semantic_hash());
    click(&mut h, "Automation connected");
    click(&mut h, "Lock what is on the map now");
    until_committed(&mut h);
    assert!(steps(&h) == before.0 + 1 && h.state().said().unwrap_or_default().contains("Locked"), "{:?}", h.state().said());
    let mine: Vec<_> = h.state().session().map().unwrap().objects().iter().map(|o| o.id().raw()).collect();
    let asked = request(1, "Move all");
    for (tool, params) in [
        ("object.move", json!({ "ids": [mine[mine.len() - 1]], "offset": [10, 0] })),
        ("object.delete", json!({ "ids": [mine[mine.len() - 1]] })),
        ("object.set_locked", json!({ "ids": mine, "locked": false })),
        ("history.undo", Value::Null),
    ] {
        assert!(calls.ask(&mut h, &asked, tool, params).is_err(), "{tool}");
    }
    // What it adds, over them too, is new: they are as they were.
    let locked = h.state().session().map().unwrap().clone();
    let samples: Vec<_> = (0..8).map(|k| json!({ "t_ms": k * 16, "x": -140 + k * 40, "y": 0, "scale": 1.0 })).collect();
    calls
        .ask(&mut h, &asked, "biome.paint", json!({ "colour": "biome_grass", "radius": 40, "softness": 10, "device": "synthetic", "samples": samples }))
        .unwrap();
    let now = h.state().session().map().unwrap().clone();
    assert!(now.objects().len() > locked.objects().len());
    assert!(locked.objects().iter().all(|o| now.object(o.id()).is_some_and(|n| n.content() == o.content())));
    click(&mut h, "Automation connected");
    click(&mut h, "Unlock it again");
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().objects().iter().all(|o| !o.locked()), "{:?}", h.state().said());
}

/// With nobody connected the menu has what connects a program, to copy whole: as an assistant's settings take it, and as a line for a terminal, with
/// the same program and words in both.
#[test]
fn the_menu_has_what_connects_a_program() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().set_automation(nobody());
    let ctx = h.ctx.clone();
    h.state_mut().start_automation(&ctx);
    h.run_steps(2);
    let copied = |h: &mut Harness<'_, Editor>, button: &str| -> String {
        click(h, "Automation on");
        h.get_by_label(button).click();
        let of = |h: &Harness<'_, Editor>| {
            h.output().platform_output.commands.iter().find_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None })
        };
        let text = (0..3).find_map(|_| {
            h.step();
            of(h)
        });
        press(h, Modifiers::NONE, egui::Key::Escape);
        text.unwrap()
    };
    let settings: Value = serde_json::from_str(&copied(&mut h, "Copy this for your assistant")).unwrap();
    let server = &settings["mcpServers"]["fantasymapcraft"];
    let args: Vec<&str> = server["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    assert!(["mcp", "--connect", "--automation-read-root", "--automation-write-root"].iter().all(|word| args.contains(word)), "{settings}");
    let line = copied(&mut h, "Copy the command");
    assert_eq!(line, [&[server["command"].as_str().unwrap()], args.as_slice()].concat().join(" "));
}

/// A text is said to be copied once the system has it; else it is shown, to be copied by hand.
#[test]
fn a_text_is_said_to_be_copied_only_when_the_system_took_it() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().set_automation(nobody());
    let ctx = h.ctx.clone();
    h.state_mut().start_automation(&ctx);
    let failed = Arc::new(AtomicU64::new(0));
    let copy = |h: &mut Harness<'_, Editor>, fails: bool| {
        h.run_steps(2);
        click(h, "Automation on");
        h.get_by_label("Copy this for your assistant").click();
        // The window takes the text after the frame of the click, and fails then.
        for _ in 0..4 {
            h.step();
            if h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(_))) {
                failed.fetch_add(u64::from(fails), Ordering::Relaxed);
            }
        }
    };
    let count = failed.clone();
    h.state_mut().set_clipboard_watch(Box::new(move || Some(count.load(Ordering::Relaxed))));
    copy(&mut h, false);
    assert!(h.state().said().unwrap_or_default().starts_with("Copied.") && h.query_by_label("The text to copy").is_none(), "{:?}", h.state().said());
    copy(&mut h, true);
    let shown = |h: &Harness<'_, Editor>| h.query_by_label("The text to copy").and_then(|n| n.accesskit_node().value()).unwrap_or_default();
    assert!(shown(&h).contains("mcpServers") && !h.state().said().unwrap_or_default().contains("Copied."), "{:?}", h.state().said());
    click(&mut h, "Close");
    assert!(h.query_by_label("The text to copy").is_none());
    // No clipboard at all.
    h.state_mut().set_clipboard_watch(Box::new(|| None));
    copy(&mut h, false);
    assert!(shown(&h).contains("mcpServers"), "{:?}", h.state().said());
}

/// An edit on its way to the disk when automation is stopped is kept, and its program hears so, once; nothing else is.
#[test]
fn an_edit_under_way_is_answered_as_it_settles_after_automation_stopped() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = Client::on(&mut h);
    h.state_mut().pace_disk_lane(false);
    h.state().disk_lane_hooks().0.store(true, std::sync::atomic::Ordering::SeqCst);
    let answer = client.send(&request(1, "Name the map"), "map.set_title", json!({ "title": "Skerries" }));
    h.run_steps(3);
    assert!(h.state().pending().len() == 1 && answer.try_recv().is_err(), "it waits for the disk");
    h.state_mut().stop_automation();
    h.run_steps(3);
    assert!(!h.state().automation_on() && matches!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)), "not known yet");
    h.state().disk_lane_hooks().0.store(false, std::sync::atomic::Ordering::SeqCst);
    h.state_mut().pace_disk_lane(true);
    until_committed(&mut h);
    let done = answer.try_recv().expect("it is answered").unwrap();
    assert_eq!((done.value["state"].as_str(), h.state().session().map().unwrap().meta().title.as_str()), (Some("committed"), "Skerries"));
    assert!(matches!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)), "once");
}

/// A client whose last command arrives while automation is being stopped.
struct Late {
    calls: Option<Receiver<AgentCall>>,
    last: Option<(Sender<AgentCall>, AgentCall)>,
}

impl Automation for Late {
    fn start(&mut self, _: Arc<dyn Fn() + Send + Sync>) -> Result<Receiver<AgentCall>, String> {
        self.calls.take().ok_or_else(|| "started twice".into())
    }
    fn stop(&mut self) {
        if let Some((send, call)) = self.last.take() {
            assert!(send.send(call).is_ok(), "the editor still listens");
        }
    }
    fn clients(&self) -> Vec<AgentClient> {
        Vec::new()
    }
}

/// What arrives as automation is stopped is refused and says why, as is what arrived before and had not begun; neither is done.
#[test]
fn a_command_that_arrives_as_automation_stops_is_refused_and_not_done() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (send, calls) = channel();
    let call = |title: &str| {
        let (done, answer) = channel();
        let authority = Authority::with_files(Caller::Mcp, Arc::new(NoFiles)).for_request(request(1, title));
        (AgentCall::new("map.set_title", json!({ "title": title }), authority, move |r| done.send(r).unwrap()), answer)
    };
    let ((before, first), (during, last)) = (call("Skerries"), call("Holms"));
    h.state_mut().set_automation(Box::new(Late { calls: Some(calls), last: Some((send.clone(), during)) }));
    let ctx = h.ctx.clone();
    h.state_mut().start_automation(&ctx);
    let title = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().meta().title.clone();
    let was = title(&h);
    assert!(send.send(before).is_ok());
    h.state_mut().stop_automation();
    for answer in [first, last] {
        assert!(why(answer.try_recv().expect("it is answered")).contains("stopped automation"));
        assert!(matches!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)), "once");
    }
    h.run_steps(3);
    assert!(h.state().pending().is_empty() && title(&h) == was);
}
