//! `mcp --connect` and an open editor, over the real loopback channel: the MCP client on one side,
//! on the other a thread that runs what arrives on a session, as the editor does.
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::channel;

use fantasymapcraft_engine::{AgentRequest, Registry, Session};
use fantasymapcraft_mcp::window::{Connect, Window, connect};

use super::*;

/// This test's own data folder, where the port and the token are left.
static DATA: OnceLock<PathBuf> = OnceLock::new();

fn data() -> Option<PathBuf> {
    DATA.get().cloned()
}

/// Confined to whatever roots it was asked for.
struct To(Vec<String>, Vec<String>);

impl io::Authority for To {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::Confined { read_roots: self.0.clone(), write_roots: self.1.clone() }
    }
    fn open_read(&self, p: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        Confined.open_read(p)
    }
    fn replace_target(&self, p: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Confined.replace_target(p)
    }
}

/// What the client says when `calls` are its tool calls, each `(name, arguments)`.
fn client(calls: &[(&str, Value)]) -> Vec<Value> {
    let mut lines = vec![
        json!({"jsonrpc":"2.0", "id":"init", "method":"initialize", "params":{"protocolVersion":"2025-06-18", "capabilities":{}, "clientInfo":{"name":"Scribe\u{7}", "version":"test"}}}),
        json!({"jsonrpc":"2.0", "method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0", "id":"list", "method":"tools/list"}),
    ];
    lines.extend(
        calls.iter().enumerate().map(|(i, (name, args))| json!({"jsonrpc":"2.0", "id":i, "method":"tools/call", "params":{"name":name, "arguments":args}})),
    );
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let (written, chunks) = channel();
    let setup = Connect { data, files: Arc::new(To(vec!["/in".into()], vec!["/out".into()])), client: None, version: "test" };
    connect(setup, Cursor::new(input.into_bytes()), transport::Output(written)).unwrap();
    let bytes: Vec<u8> = chunks.try_iter().flatten().collect();
    String::from_utf8_lossy(&bytes).lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn reply(said: &[Value], id: impl Into<Value>) -> &Value {
    let id = id.into();
    &said.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("no reply {id} in {said:?}"))["result"]
}

fn text(r: &Value) -> &str {
    r["content"][0]["text"].as_str().unwrap()
}

/// A client works on the editor's own map: its edits arrive in order under its own folders, never
/// the editor's, and under the request it named. With no editor, or one that left automation, it is
/// told how to go on; a folder it may not have refuses it.
#[test]
fn a_client_works_on_the_open_map_under_its_own_folders_and_request() {
    let folder = fantasymapcraft_testkit::kill::process::temp_folder("window", 0, &[]).unwrap();
    DATA.set(folder.0.clone()).unwrap();
    let shut = client(&[("map-describe", json!({}))]);
    assert!(reply(&shut, 0)["isError"] == json!(true) && text(reply(&shut, 0)).contains("Let automation connect"), "{shut:?}");
    let greeting = reply(&shut, "init")["instructions"].as_str().unwrap();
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
    let tools = reply(&shut, "list")["tools"].as_array().unwrap();
    let has = |name: &str| tools.iter().any(|t| t["name"] == name);
    assert!(has("request-begin") && has("land-fill-polygon") && !has("map-new"));

    let registry: Registry = fantasymapcraft_tools::registry().unwrap();
    let mut session = Session::new();
    let run = move |session: &mut Session, call: fantasymapcraft_engine::AgentCall| {
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let done = registry.invoke(session, call.tool, call.params.clone(), &call.authority, &cancel, &fantasymapcraft_derive::NoProgress);
        call.answer(done);
    };
    let person = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
    run(&mut session, fantasymapcraft_engine::AgentCall::new("map.new", json!({ "kind": "world" }), person, |r| assert!(r.is_ok())));

    let confine = |reads: &[PathBuf], writes: &[PathBuf]| {
        let names = |p: &[PathBuf]| p.iter().map(|p| p.display().to_string()).collect();
        Ok(Arc::new(To(names(reads), names(writes))) as Arc<dyn io::Authority>)
    };
    let (window, calls) = Window::open(data, Box::new(confine), Arc::new(|| ())).unwrap();
    let editor = std::thread::spawn(move || {
        let mut seen: Vec<(String, AuthorityKind, Arc<AgentRequest>)> = Vec::new();
        for call in calls {
            let files = call.authority.files(call.tool).unwrap().describe();
            seen.push((call.tool.to_owned(), files, call.authority.request().unwrap().clone()));
            run(&mut session, call);
        }
        (session, seen)
    });
    let asked = client(&[
        ("map-set-title", json!({ "title": "Skerries" })),
        ("request-begin", json!({ "title": "Add a layer\n for hills" })),
        ("layer-add", json!({ "core": "world.land", "name": "Hills" })),
        ("map-new", json!({ "kind": "world" })),
        ("map-describe", json!({})),
        ("run-steps", json!({ "steps": [{ "tool": "map-describe" }, { "tool": "map-new", "params": { "kind": "world" } }, { "tool": "map-describe" }] })),
        ("request-begin", json!({ "request": "Add a layer" })),
        ("run-steps", json!({ "steps": [{ "tool": "map-describe" }, { "tool": "layer-add", "arguments": { "core": "world.land" } }] })),
    ]);
    // What it calls by another name is named, before what is then missing, and nothing of it is done.
    let unknown = asked.iter().find(|r| r["id"] == json!(6)).unwrap().to_string();
    assert!(unknown.contains("unknown argument `request`; it takes `title`") && !unknown.contains("missing"), "{unknown}");
    assert!(text(reply(&asked, 7)).contains("Step 2: unknown argument `arguments`") && text(reply(&asked, 7)).contains("`params`"), "{asked:?}");
    // The first edit of one that has named no request is done and says so; none after it does.
    let told = |i: usize| text(reply(&asked, i)).contains("No request is open");
    assert_eq!([0, 2, 4].map(told), [true, false, false], "{asked:?}");
    assert!(text(reply(&asked, 5)).contains("\"steps_done\":1"), "{asked:?}");
    for (i, refused) in [false, false, false, true, false, true].into_iter().enumerate() {
        // A tool it does not have is an error of the protocol.
        let failed = reply(&asked, i)["isError"] == json!(true) || reply(&asked, i).is_null();
        assert_eq!(failed, refused, "{i}: {asked:?}");
    }
    assert!(text(reply(&asked, 4)).contains("Skerries"));
    assert_eq!(window.clients(), [], "it has left");
    drop(window);
    let (session, seen) = editor.join().unwrap();
    assert_eq!(session.map().unwrap().meta().title, "Skerries");
    assert_eq!(seen.iter().map(|(tool, ..)| tool.as_str()).collect::<Vec<_>>(), ["map.set_title", "layer.add", "map.describe", "map.describe"]);
    let own = AuthorityKind::Confined { read_roots: vec!["/in".into()], write_roots: vec!["/out".into()] };
    assert!(seen.iter().all(|(_, files, _)| *files == own));
    assert_ne!(seen[0].2.id, seen[1].2.id);
    // It is called as it calls itself.
    assert!(seen.iter().all(|(.., asked)| asked.client == "Scribe"), "{seen:?}");
    assert_eq!((seen[1].2.id, seen[1].2.title.as_str()), (seen[2].2.id, "Add a layer  for hills"));

    // A call that was handed on before automation stopped is still answered, over the connection it came by; what comes after is not handed on.
    let confine = |reads: &[PathBuf], writes: &[PathBuf]| {
        let names = |p: &[PathBuf]| p.iter().map(|p| p.display().to_string()).collect();
        Ok(Arc::new(To(names(reads), names(writes))) as Arc<dyn io::Authority>)
    };
    let (window, calls) = Window::open(data, Box::new(confine), Arc::new(|| ())).unwrap();
    let asks = std::thread::spawn(|| client(&[("map-describe", json!({})), ("map-describe", json!({}))]));
    let under_way = calls.recv_timeout(std::time::Duration::from_secs(60)).expect("the first call");
    drop(window);
    under_way.answer(Err(fantasymapcraft_engine::Refusal {
        error: fantasymapcraft_engine::ToolError::Failed(fantasymapcraft_base::Message::new("Settled after the stop.")),
        status: None,
    }));
    let said = asks.join().unwrap();
    assert!(text(reply(&said, 0)).contains("Settled after the stop."), "{said:?}");
    assert_eq!(reply(&said, 1)["isError"], json!(true), "{said:?}");
    assert!(calls.recv_timeout(std::time::Duration::from_secs(60)).is_err(), "nothing was handed on");

    // Stopped, it takes nobody; started again, a folder it refuses is said.
    let gone = client(&[("map-describe", json!({}))]);
    assert_eq!(reply(&gone, 0)["isError"], json!(true), "{gone:?}");
    let (_window, _calls) = Window::open(data, Box::new(|_, _| Err("that is the app's own folder".into())), Arc::new(|| ())).unwrap();
    let kept_out = client(&[("map-describe", json!({}))]);
    assert!(text(reply(&kept_out, 0)).contains("the app's own folder"), "{kept_out:?}");
}
