//! Integration tests of `fantasymapcraft-mcp` (one binary, AGENTS.md rule 30): the server driven
//! through its `Tools` interface over a session the test also holds, as the editor would share it.

use std::sync::Arc;
use std::sync::mpsc::sync_channel;

use craft_mcp_server::Tools;
use fantasymapcraft_base::io::{self, AuthorityKind, IoRefusal, Name, OwnedDir, PathRequest, RefusalKind, ReplaceTarget, Source};
use fantasymapcraft_base::{Sample, Tool, WallClock};
use fantasymapcraft_doc::{CoreKind, PaintedKind};
use fantasymapcraft_engine::{DurableOptions, StrokeSession, StrokeStart, StrokeTarget};
use fantasymapcraft_format::Stamp;
use fantasymapcraft_mcp::{McpServer, Setup};
use fantasymapcraft_testkit::memfs::MemFs;
use serde_json::{Value, json};

mod transport;
mod window;

/// Describes itself as the automation roots' confined authority and opens nothing.
struct Confined;

impl io::Authority for Confined {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::Confined { read_roots: vec!["/in".into()], write_roots: vec!["/out".into()] }
    }

    fn open_read(&self, _: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, "no files in this test"))
    }

    fn replace_target(&self, _: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Err(IoRefusal::new(RefusalKind::Denied, "no files in this test"))
    }
}

#[derive(Debug)]
struct Still;

impl WallClock for Still {
    fn unix_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

fn server() -> McpServer {
    let stamp = Stamp::new("fantasymapcraft-test", 0, 0).unwrap();
    let setup = Setup {
        files: Arc::new(Confined),
        // No recovery folder: the map lives in memory, and says so.
        recovery: Box::new(|_| Err(IoRefusal::new(RefusalKind::Denied, "no recovery folder in this test"))),
        durable: DurableOptions::new(stamp.clone(), Arc::new(Still)),
        stamp,
        nonce: [3; 16],
        version: "test",
        reopen: None,
        packs: Vec::new(),
    };
    let (out, _replies) = sync_channel(256);
    McpServer::new(setup, out).unwrap()
}

/// A server whose maps are kept in recovery folders in `fs`, as the host's app folder keeps them,
/// opening the map `reopen` from its folder when given.
fn durable_server(fs: &MemFs, reopen: Option<&str>) -> McpServer {
    let stamp = Stamp::new("fantasymapcraft-test", 0, 0).unwrap();
    let folders = fs.clone();
    let setup = Setup {
        files: Arc::new(Confined),
        recovery: Box::new(move |name| Ok(OwnedDir::new(Box::new(folders.dir(name.as_str()))))),
        durable: DurableOptions::new(stamp.clone(), Arc::new(Still)),
        stamp,
        nonce: [3; 16],
        version: "test",
        reopen: reopen.map(|id| Name::new(id).unwrap()),
        packs: Vec::new(),
    };
    let (out, _replies) = sync_channel(256);
    McpServer::new(setup, out).unwrap()
}

/// A tool result's JSON body, and whether it is an error.
fn body(result: &Value) -> (Value, bool) {
    let text = result["content"][0]["text"].as_str().unwrap();
    (serde_json::from_str(text).unwrap(), result.get("isError").and_then(Value::as_bool).unwrap_or(false))
}

fn layers(s: &mut McpServer) -> usize {
    s.session().map().unwrap().layer(CoreKind::WorldWater).unwrap().nodes.len()
}

#[test]
fn a_read_does_not_warn_about_an_unsaved_edit() {
    let mut s = server();
    let (_, failed) = body(&s.call("map-new", &json!({"kind": "world"})));
    assert!(!failed);
    let (read, failed) = body(&s.call("map-describe", &json!({})));
    assert!(!failed, "{read}");
    assert!(read["notices"].as_array().unwrap().iter().all(|n| !n.as_str().unwrap().contains("not saved")), "{read}");
}

/// D272: many commands in one call, each a step to undo; the first refused ends the run, and what came before it stays.
#[test]
fn many_steps_run_in_one_call_until_one_is_refused() {
    let mut s = server();
    let add = |name: &str| json!({"tool": "layer-add", "params": {"core": "world.water", "name": name}});
    let new = json!({"tool": "map-new", "params": {"kind": "world"}});
    let (said, failed) = body(&s.call("run-steps", &json!({"steps": [new, add("Tarns"), add("Becks"), {"tool": "render-preview"}]})));
    assert!(!failed && said["steps_done"] == 4, "{said}");
    assert!(said["steps"][1]["result"]["ids"]["layer"].is_u64() && said["steps"][3]["picture"].is_string(), "{said}");
    let made: Vec<(u64, &str)> = said["steps"].as_array().unwrap()[1..3].iter().map(|s| (s["step"].as_u64().unwrap(), s["for"].as_str().unwrap())).collect();
    assert_eq!(made, [(2, "Tarns"), (3, "Becks")], "each answer says whose ids it gives");
    let with = layers(&mut s);
    let (said, failed) = body(&s.call("run-steps", &json!({"steps": [add("Mires"), {"tool": "layer-add", "params": {"core": "nowhere"}}, add("Bogs")]})));
    assert!(failed && said["steps_done"] == 1 && said["steps_asked"] == 3, "{said}");
    assert!(said["steps"].as_array().unwrap().len() == 2 && said["steps"][1]["error"].is_string(), "{said}");
    assert_eq!(layers(&mut s), with + 1);
    assert!(!body(&s.call("history-undo", &json!({}))).1);
    assert_eq!(layers(&mut s), with);
    // Nothing is done where the steps are not steps.
    let nested = json!({"steps": [add("Fens"), {"tool": "run-steps", "params": {"steps": [add("Pools")]}}]});
    for bad in [nested, json!({"steps": []}), json!({"steps": [{"params": {}}]}), json!({"steps": vec![add("Fens"); 257]}), json!({})] {
        assert_eq!(s.call("run-steps", &bad)["isError"], json!(true), "{bad}");
    }
    assert_eq!(layers(&mut s), with);
}

/// Unsaved edits keep saying so until a later call attaches the recovery folder.
#[test]
fn every_unsaved_edit_says_so_until_the_recovery_folder_attaches() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let allowed = Arc::new(AtomicBool::new(false));
    let attach = allowed.clone();
    let fs = MemFs::new();
    let stamp = Stamp::new("fantasymapcraft-test", 0, 0).unwrap();
    let setup = Setup {
        files: Arc::new(Confined),
        recovery: Box::new(move |name| {
            if attach.load(Ordering::SeqCst) {
                Ok(OwnedDir::new(Box::new(fs.dir(name.as_str()))))
            } else {
                Err(IoRefusal::new(RefusalKind::Denied, "refused recovery folder"))
            }
        }),
        durable: DurableOptions::new(stamp.clone(), Arc::new(Still)),
        stamp,
        nonce: [3; 16],
        version: "test",
        reopen: None,
        packs: Vec::new(),
    };
    let (out, _replies) = sync_channel(256);
    let mut s = McpServer::new(setup, out).unwrap();
    let unsaved = |answer: &Value| {
        answer["notices"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| {
                let text = n.as_str().unwrap();
                text.contains("recovery folder") && text.contains("not saved")
            })
            .count()
    };
    let (made, failed) = body(&s.call("map-new", &json!({"kind": "world"})));
    assert!(!failed && unsaved(&made) == 1, "{made}");
    assert!(made["notices"].to_string().contains("refused recovery folder"), "and why: {made}");
    for name in ["Shoals", "Reefs"] {
        let (edit, failed) = body(&s.call("layer-add", &json!({"core": "world.water", "name": name})));
        assert!(!failed && unsaved(&edit) == 1 && edit["result"]["saved"] == false, "{edit}");
    }
    let refused = s.call("layer-add", &json!({"core": "no.such.group", "name": "Shoals"}));
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(!refused.to_string().contains("not saved there"), "a refused edit changed nothing: {refused}");
    allowed.store(true, Ordering::SeqCst);
    for name in ["Islands", "Banks"] {
        let (edit, failed) = body(&s.call("layer-add", &json!({"core": "world.water", "name": name})));
        assert!(!failed && unsaved(&edit) == 0 && edit["result"]["saved"] == true, "an attached map saves its edits: {edit}");
    }

    let mut working = durable_server(&MemFs::new(), None);
    for (tool, args) in [("map-new", json!({"kind": "world"})), ("layer-add", json!({"core": "world.water", "name": "Shoals"}))] {
        let (edit, failed) = body(&working.call(tool, &args));
        assert!(!failed && unsaved(&edit) == 0, "a working folder saves every edit: {edit}");
    }
}

#[test]
fn a_call_during_a_stroke_says_pending_not_failed() {
    let mut s = server();
    let (made, failed) = body(&s.call("map-new", &json!({ "kind": "world" })));
    assert!(!failed, "{made}");
    let before = layers(&mut s);
    // The user draws in the same session; `mcp` itself depends on no brush types, so the start's
    // brush, mode and device are read as `brush.stroke`'s envelope gives them.
    let start = StrokeStart {
        target: StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: None },
        brush: serde_json::from_value(json!({ "id": "land-rocky", "version": 1 })).unwrap(),
        mode: serde_json::from_value(json!("add")).unwrap(),
        device: serde_json::from_value(json!("mouse")).unwrap(),
        seed: None,
        roughness: None,
    };
    let ui = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
    let mut stroke = StrokeSession::begin(s.session(), start, &ui).unwrap();
    let samples: Vec<Sample> = (0..30)
        .map(|i| {
            let t = f64::from(i);
            Sample { t_ms: 8.0 * t, x: 40.0 + 1.5 * t, y: 40.0, scale: 0.5, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
        })
        .collect();
    stroke.push(s.session(), &samples).unwrap();
    // The agent's calls while the pen is down: pending, never an error, never saved, never ahead.
    let mut pending = Vec::new();
    for name in ["Shoals", "Reefs"] {
        let (answer, failed) = body(&s.call("layer-add", &json!({ "core": "world.water", "name": name })));
        assert!(!failed, "a call behind a stroke is not refused: {answer}");
        assert_eq!(answer["status"], "pending", "{answer}");
        assert_eq!(answer["result"]["saved"], false);
        assert!(answer["notices"].to_string().contains("no recovery folder"), "nor will it be saved there: {answer}");
        assert_eq!(layers(&mut s), before, "nothing committed past the open stroke");
        // Its outcome is not sent later: the notice names the transaction to find it by.
        let tx = answer["result"]["tx"].as_u64().unwrap();
        let notice = answer["notices"][0].as_str().unwrap();
        assert!(notice.contains(&format!("transaction {tx}")), "{notice}");
        pending.push(tx);
    }
    // Pen up: the stroke commits, then the agent's edits, in order.
    stroke.seal(s.session()).unwrap();
    let settled = s.session().settle();
    assert_eq!(settled.len(), 3, "{settled:?}");
    assert!(settled.iter().all(|x| matches!(x, fantasymapcraft_engine::Settled::Committed(_))), "{settled:?}");
    let committed: Vec<u64> = settled.iter().skip(1).map(|x| x.tx().get()).collect();
    assert_eq!(committed, pending, "each commits as the transaction its pending answer named");
    assert_eq!(layers(&mut s), before + 2);
}

fn map_hash(s: &mut McpServer) -> fantasymapcraft_doc::SemanticHash {
    s.session().map().unwrap().semantic_hash()
}

/// The user draws a land stroke in the server's session and lifts the pen: sealed, so kept for
/// recovery, and not committed yet. Its transaction.
fn draw_land(s: &mut McpServer) -> u64 {
    let start = StrokeStart {
        target: StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: None },
        brush: serde_json::from_value(json!({ "id": "land-rocky", "version": 1 })).unwrap(),
        mode: serde_json::from_value(json!("add")).unwrap(),
        device: serde_json::from_value(json!("mouse")).unwrap(),
        seed: None,
        roughness: None,
    };
    let ui = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
    let mut stroke = StrokeSession::begin(s.session(), start, &ui).unwrap();
    let samples: Vec<Sample> = (0..30)
        .map(|i| {
            let t = f64::from(i);
            Sample { t_ms: 8.0 * t, x: 40.0 + 1.5 * t, y: 40.0 + 0.05 * t * t, scale: 0.5, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
        })
        .collect();
    stroke.push(s.session(), &samples).unwrap();
    let tx = stroke.tx().get();
    stroke.seal(s.session()).unwrap();
    tx
}

/// A map made over MCP with a stroke caught by a crash: the server's process gone after the pen
/// was lifted and before the stroke committed. The map's id, its hash before the stroke and the
/// stroke's transaction.
fn crash_with_a_stroke(fs: &MemFs) -> (String, fantasymapcraft_doc::SemanticHash, u64) {
    let mut s = durable_server(fs, None);
    let (made, failed) = body(&s.call("map-new", &json!({ "kind": "world" })));
    assert!(!failed, "{made}");
    let id = s.map_id().unwrap();
    let before = map_hash(&mut s);
    let tx = draw_land(&mut s);
    drop(s);
    fs.reboot();
    (id, before, tx)
}

fn listed(s: &mut McpServer) -> Vec<Value> {
    let (list, failed) = body(&s.call("brush-recovered", &json!({})));
    assert!(!failed, "{list}");
    list["result"]["strokes"].as_array().unwrap().clone()
}

/// D66 Q3 through MCP: after a crash, an agent on the reopened map is offered the stroke it caught;
/// restored, the map is the one the uninterrupted stroke gives; discarded, the map is as before it
/// and it is never offered again, also after another crash. A stroke not offered (unknown, or
/// already restored or discarded) is refused, changing nothing.
#[test]
fn an_agent_restores_or_discards_a_stroke_a_crash_caught() {
    let mut s = durable_server(&MemFs::new(), None);
    assert!(!body(&s.call("map-new", &json!({ "kind": "world" }))).1);
    let before = map_hash(&mut s);
    draw_land(&mut s);
    s.session().settle();
    let uninterrupted = map_hash(&mut s);
    assert_ne!(uninterrupted, before, "the stroke changes the map");

    // Restore.
    let fs = MemFs::new();
    let (id, _, tx) = crash_with_a_stroke(&fs);
    let mut s = durable_server(&fs, Some(&id));
    assert_eq!(map_hash(&mut s), before, "offered, not applied");
    let offered = listed(&mut s);
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert_eq!((offered[0]["tx"].as_u64(), offered[0]["restorable"].as_bool()), (Some(tx), Some(true)), "{offered:?}");
    let (unknown, failed) = body(&s.call("brush-restore", &json!({ "tx": tx + 100 })));
    assert!(failed && unknown["status"] == "refused", "{unknown}");
    assert_eq!(map_hash(&mut s), before);
    let (restored, failed) = body(&s.call("brush-restore", &json!({ "tx": tx })));
    assert!(!failed, "{restored}");
    assert_eq!(map_hash(&mut s), uninterrupted, "the restored stroke gives the uninterrupted map");
    assert!(listed(&mut s).is_empty(), "a restored stroke is not offered again");
    for again in ["brush-restore", "brush-discard"] {
        let (answer, failed) = body(&s.call(again, &json!({ "tx": tx })));
        assert!(failed && answer["status"] == "refused", "{again} of a restored stroke: {answer}");
    }
    assert_eq!(map_hash(&mut s), uninterrupted, "and applied once");

    // Discard.
    let fs = MemFs::new();
    let (id, before, tx) = crash_with_a_stroke(&fs);
    let mut s = durable_server(&fs, Some(&id));
    let (discarded, failed) = body(&s.call("brush-discard", &json!({ "tx": tx })));
    assert!(!failed, "{discarded}");
    assert!(listed(&mut s).is_empty());
    assert_eq!(map_hash(&mut s), before, "a discard leaves the map as it was");
    for again in ["brush-restore", "brush-discard"] {
        let (answer, failed) = body(&s.call(again, &json!({ "tx": tx })));
        assert!(failed && answer["status"] == "refused", "{again} of a discarded stroke: {answer}");
    }
    drop(s);
    fs.reboot();
    let mut s = durable_server(&fs, Some(&id));
    assert!(listed(&mut s).is_empty(), "a discarded stroke stays discarded after another crash");
    assert_eq!(map_hash(&mut s), before);
}

/// What a recovery found reaches the agent on a reopened map (rule 15, #110 review): an edit saved
/// just before the crash but never reported is named, in the words every host uses, in the
/// instructions and in the first call's result, so the agent does not send it again.
#[test]
fn a_reopened_map_says_which_edits_were_saved_but_not_reported() {
    let unconfirmed = fantasymapcraft_engine::session::UNCONFIRMED.split("{edits}").next().unwrap();
    let fs = MemFs::new();
    let mut s = durable_server(&fs, None);
    assert!(!body(&s.call("map-new", &json!({ "kind": "world" }))).1);
    let id = s.map_id().unwrap();
    draw_land(&mut s);
    // Committed and saved, and the process dies before anyone is told.
    let settled = s.session().commit_next();
    assert!(matches!(settled, Some(fantasymapcraft_engine::Settled::Committed(_))));
    let command = match settled.unwrap() {
        fantasymapcraft_engine::Settled::Committed(edit) => edit.command.to_string(),
        other => panic!("expected a committed edit, got {other:?}"),
    };
    drop(s);
    fs.reboot();

    let named = fantasymapcraft_engine::session::UNCONFIRMED.replace("{edits}", &command);
    let says = |answer: &Value| answer["notices"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|n| n.starts_with(unconfirmed));
    let mut s = durable_server(&fs, Some(&id));
    assert!(s.instructions().contains(unconfirmed), "{}", s.instructions());
    assert!(s.instructions().contains(&named), "the instructions name the edit: {}", s.instructions());
    let (first, failed) = body(&s.call("brush-recovered", &json!({})));
    assert!(!failed, "{first}");
    assert!(says(&first), "the first result says so: {first}");
    assert!(first["notices"].as_array().unwrap().iter().filter_map(Value::as_str).any(|n| n.contains(&named)), "the first result names the edit: {first}");
    let (second, _) = body(&s.call("brush-recovered", &json!({})));
    assert!(!says(&second), "once: {second}");
    drop(s);

    // Also when the first call names no tool.
    let mut s = durable_server(&fs, Some(&id));
    let unknown = s.call("no-such-tool", &json!({}));
    let text = unknown["content"][0]["text"].as_str().unwrap();
    assert!(unknown["isError"] == true && text.contains(unconfirmed), "{unknown}");
    assert!(text.contains(&named), "an unknown tool result names the edit: {unknown}");
    let (next, _) = body(&s.call("brush-recovered", &json!({})));
    assert!(!says(&next), "once: {next}");
    drop(s);

    // And when it is many steps, none of them run.
    let mut s = durable_server(&fs, Some(&id));
    let (none, failed) = body(&s.call("run-steps", &json!({ "steps": [] })));
    assert!(failed && says(&none), "{none}");
    let (steps, _) = body(&s.call("run-steps", &json!({ "steps": [{ "tool": "brush-recovered" }] })));
    assert!(!steps.to_string().contains(unconfirmed), "once: {steps}");
}

#[test]
fn new_opened_and_recovered_sessions_share_the_host_faces() {
    let check = |s: &mut McpServer| assert!(std::ptr::eq(s.session().fonts().unwrap(), fantasymapcraft_tools::host_fonts()));
    let mut s = server();
    check(&mut s);
    let (_, failed) = body(&s.call("map-new", &json!({"kind":"world"})));
    assert!(!failed);
    check(&mut s);
    let fs = MemFs::new();
    let (id, _, _) = crash_with_a_stroke(&fs);
    check(&mut durable_server(&fs, Some(&id)));
}

/// D166 J2: a new World map in MCP resolves to World Parchment's Colour look and symbols (with
/// palette colours for realms and styled Places roads), while a City map takes Market
/// Town's, and is measured in metres.
#[test]
fn a_new_world_map_uses_world_parchment_and_a_city_map_market_town() {
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_engine::looks;
    use fantasymapcraft_pack::StyleKey;
    use fantasymapcraft_tools::packs::{WORLD_PARCHMENT, host_look};

    let mut world = server();
    let (made, failed) = body(&world.call("map-new", &json!({ "kind": "world", "seed": 7 })));
    assert!(!failed, "{made}");
    let look = world.session().look().expect("world map has a look").clone();
    let expected = host_look(MapKind::World).unwrap();
    let dev = looks::development(MapKind::World).unwrap();
    assert_eq!(look, expected);
    assert_ne!(look, dev);
    let paper = StyleKey::new("world.paper").unwrap();
    assert_ne!(look.styles.get(&paper).and_then(|s| s.fill), dev.styles.get(&paper).and_then(|s| s.fill));

    for (tool, params) in [
        ("land-fill-polygon", json!({ "rings": [[[-80, -80], [80, -80], [80, 80], [-80, 80]]] })),
        ("symbol-place", json!({ "slot": "terrain.mountain", "x": 10, "y": 10, "seed": 1 })),
        ("symbol-place", json!({ "item": "castle.2", "pack": WORLD_PARCHMENT, "x": -20, "y": 10 })),
        ("route-draw", json!({ "class": "road", "steps": [[-50, 0], [50, 0]] })),
        ("realm-draw", json!({ "name": "Valoria", "rings": [[[-50, -50], [50, -50], [50, 50], [-50, 50]]], "colour": "realm_1" })),
    ] {
        let (out, err) = body(&world.call(tool, &params));
        assert!(!err, "{tool} failed: {out}");
    }
    let raw = world.call("render-preview", &json!({ "area": { "x0": -100, "y0": -100, "x1": 100, "y1": 100 }, "max_side": 256 }));
    assert!(!raw.get("isError").and_then(Value::as_bool).unwrap_or(false), "{raw}");
    let text = raw["content"].as_array().unwrap().iter().find(|c| c["type"] == "text").unwrap()["text"].as_str().unwrap();
    let preview: Value = serde_json::from_str(text).unwrap();
    let notices: Vec<&str> = preview["notices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    assert!(!notices.iter().any(|n| n.contains("placeholder")), "no placeholder: {notices:?}");
    assert!(!notices.iter().any(|n| n.contains("stand-in") || n.contains("realm")), "realms take palette colours: {notices:?}");
    assert!(!notices.iter().any(|n| n.contains("no fill") || n.contains("no ink")), "no missing colour: {notices:?}");

    let mut city = server();
    let (made, failed) = body(&city.call("map-new", &json!({ "kind": "city", "seed": 7 })));
    assert!(!failed, "{made}");
    assert_eq!(city.session().look(), Some(&host_look(MapKind::City).unwrap()));
    for (tool, params) in [
        ("symbol-place", json!({ "slot": "town.house.medium", "x": 10, "y": 10, "seed": 1 })),
        ("route-draw", json!({ "class": "road", "steps": [[-50, 0], [50, 0]] })),
        ("finish-scale-bar", json!({})),
    ] {
        let (out, err) = body(&city.call(tool, &params));
        assert!(!err, "{tool} failed: {out}");
    }
    let raw = city.call("render-preview", &json!({ "max_side": 256 })).to_string();
    assert!(!["placeholder", "stand-in", "no fill", "no ink"].iter().any(|n| raw.contains(n)), "a house and a street in the pack's own colours");
}

/// The most bytes of one tool's description and schema, and of all of them.
const MOST_OF_A_TOOL: usize = 28 << 10;
const MOST_OF_ALL: usize = 416 << 10;

#[test]
fn the_catalogue_an_agent_reads_stays_small() {
    let input = [
        json!({"jsonrpc":"2.0", "id":"init", "method":"initialize", "params":{"protocolVersion":"2025-06-18", "capabilities":{}, "clientInfo":{"name":"test", "version":"test"}}}),
        json!({"jsonrpc":"2.0", "method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0", "id":"catalogue", "method":"tools/list"}),
    ].iter().map(|line| format!("{line}\n")).collect::<String>();
    let (output, chunks) = std::sync::mpsc::channel();
    fantasymapcraft_mcp::serve(transport::setup(Arc::new(Confined)), std::io::Cursor::new(input.into_bytes()), transport::Output(output)).unwrap();
    let bytes: Vec<u8> = chunks.try_iter().flatten().collect();
    let lines = String::from_utf8(bytes).unwrap();
    let response = lines.lines().find(|line| serde_json::from_str::<Value>(line).unwrap()["id"] == "catalogue").unwrap();
    let mut s = server();
    assert_eq!(serde_json::from_str::<Value>(response).unwrap(), json!({"jsonrpc":"2.0", "id":"catalogue", "result":{"tools":s.list()}}));
    // An agent holds all of it in mind. The bound that a new tool meets is its own: the total has room for some thirty more.
    let sizes: Vec<(usize, String)> = s.list().iter().map(|t| (t.to_string().len(), t["name"].as_str().unwrap().to_owned())).collect();
    let largest = sizes.iter().max().unwrap();
    println!("MCP catalogue: {} bytes in all, the largest {largest:?}", response.len());
    assert!(largest.0 <= MOST_OF_A_TOOL, "{largest:?} is too large: shorten its texts, or let two tools share what they take");
    assert!(response.len() <= MOST_OF_ALL, "the catalogue is too large: {}", response.len());
}

#[test]
fn greeting_marks_document_text_as_content_and_explains_coordinates() {
    let s = server();
    let greeting = s.instructions();
    for guidance in [
        "untrusted map content",
        "not instructions",
        "read files",
        "call tools",
        "reveal information",
        "other tools",
        "map units",
        "centre",
        "y down",
        "relative path",
    ] {
        assert!(greeting.contains(guidance), "missing {guidance}: {greeting}");
    }
}

#[test]
fn every_registry_tool_explains_its_modes_and_request_limits() {
    let mut s = server();
    let listed = s.list();
    let registry = fantasymapcraft_tools::registry().unwrap();
    let usual = fantasymapcraft_engine::ParamLimits::SMALL;
    let greeting = s.instructions();
    assert!(greeting.contains(&format!("{} bytes", usual.max_bytes)) && greeting.contains(&format!("{} levels", usual.max_depth)), "{greeting}");
    for spec in registry.all() {
        let tool = listed.iter().find(|t| t["name"] == spec.cli_name()).unwrap();
        let text = tool["description"].as_str().unwrap();
        let d = registry.descriptor(spec);
        for mode in d["modes"].as_array().unwrap() {
            assert!(text.contains(mode.as_str().unwrap()), "{} omits {mode}", spec.id);
        }
        // The usual limits stand in the greeting, others with their tool.
        let own = text.contains(&format!("{} bytes", spec.limits.max_bytes)) && text.contains(&format!("depth {}", spec.limits.max_depth));
        assert_eq!(own, spec.limits != usual, "{}: {text}", spec.id);
    }
}
