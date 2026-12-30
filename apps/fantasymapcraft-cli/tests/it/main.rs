//! The command line and the MCP server as real processes (architecture §4.1, §4.2): the P0c exit
//! check without the GUI, the confinement of the automation roots, and the exit statuses.

mod guide;
mod reference;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

use serde_json::{Value, json};

/// A fresh folder for one test (the work folder `w` and the app's data folder `data`), removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Scratch {
        // Made absolute where the test runs: a build for Windows made elsewhere names the folder
        // without a drive, which is no full path there.
        let path = std::path::absolute(env!("CARGO_TARGET_TMPDIR")).unwrap().join(format!("cli-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("w")).unwrap();
        std::fs::create_dir_all(path.join("data")).unwrap();
        Scratch(path)
    }

    fn w(&self, rel: &str) -> PathBuf {
        self.0.join("w").join(rel)
    }

    fn cli(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_fantasymapcraft-cli"));
        c.current_dir(self.0.join("w")).env("FANTASYMAPCRAFT_DATA_DIR", self.0.join("data"));
        c
    }

    /// Runs the CLI with `args` and `--json`: its exit status and its JSON.
    fn run(&self, args: &[&str]) -> (i32, Value) {
        let out: Output = self.cli().args(args).arg("--json").output().unwrap();
        let body = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        (out.status.code().unwrap_or(-1), body)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn decode_png(path: &Path) -> (u32, u32) {
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    (info.width, info.height)
}

fn land_objects(s: &Scratch, map: &str) -> u64 {
    let (code, d) = s.run(&["run", "map.describe", "--map", map]);
    assert_eq!(code, 0, "{d}");
    let land = d["result"]["layers"].as_array().unwrap().iter().find(|l| l["id"] == "world.land").unwrap();
    land["nodes"].as_array().unwrap().iter().map(|n| n["objects"].as_u64().unwrap()).sum()
}

/// An MCP client over a real server process.
struct Mcp {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(s: &Scratch, read: &Path, write: &Path) -> Mcp {
        let mut c = s.cli();
        c.args(["mcp", "--headless", "--automation-read-root"]).arg(read).arg("--automation-write-root").arg(write);
        Mcp::spawn(c)
    }

    fn spawn(mut command: Command) -> Mcp {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut m = Mcp { child, input, output, next: 1 };
        let init = m.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
        assert!(init["result"]["instructions"].is_string(), "{init}");
        m.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        m
    }

    fn send(&mut self, v: &Value) {
        writeln!(self.input, "{v}").unwrap();
        self.input.flush().unwrap();
    }

    /// Sends a request and reads to its reply; the notifications before it are returned too.
    fn request_with(&mut self, method: &str, params: Value) -> (Value, Vec<Value>) {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut notes = Vec::new();
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "the server closed before replying to {method}");
            let msg: Value = serde_json::from_str(&line).unwrap();
            if msg["id"] == id {
                return (msg, notes);
            }
            notes.push(msg);
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.request_with(method, params).0
    }

    /// A tool's result: whether it is an error, and its JSON body.
    fn call(&mut self, tool: &str, args: Value) -> (bool, Value) {
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &reply["result"];
        let text = result["content"].as_array().unwrap().iter().find(|c| c["type"] == "text").unwrap()["text"].as_str().unwrap();
        (result["isError"] == true, serde_json::from_str(text).unwrap())
    }
}

/// The P0c exit check without the GUI: a map made, edited and undone by an agent, the agent's
/// process killed, the map recovered by the user, edited again and exported, every file decoding.
#[test]
fn an_agent_session_killed_mid_work_is_recovered_edited_and_exported() {
    let s = Scratch::new("e2e");
    let (code, made) = s.run(&["new", "--kind", "world", "--seed", "42", "--out", "map.fmap"]);
    assert_eq!((code, made["status"].as_str()), (0, Some("committed")), "{made}");
    assert!(s.w("map.fmap").is_file());
    assert_eq!(land_objects(&s, "map.fmap"), 0);

    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    let (err, new) = agent.call("map-new", json!({ "kind": "world", "seed": 7 }));
    assert!(!err, "{new}");
    let id = new["result"]["map"].as_str().unwrap().to_owned();
    let ring = |d: f64| json!([[[0.0, 0.0], [d, 0.0], [0.0, d]]]);
    for d in [300.0, 500.0] {
        let (err, fill) = agent.call("land-fill-polygon", json!({ "rings": ring(d) }));
        assert!(!err && fill["result"]["saved"] == true, "an edit is saved before it is reported: {fill}");
    }
    let (err, undo) = agent.call("history-undo", json!({}));
    assert!(!err, "{undo}");
    let (err, exported) = agent.call("export-svg", json!({ "out": "agent.svg" }));
    assert!(!err, "{exported}");
    assert!(std::fs::read_to_string(s.w("agent.svg")).unwrap().contains("<svg"));
    // The agent's process dies without closing anything.
    agent.child.kill().unwrap();
    agent.child.wait().unwrap();

    let (code, listed) = s.run(&["recover", "--list"]);
    assert_eq!(code, 0);
    assert!(listed["result"]["maps"].as_array().unwrap().contains(&json!(id)), "{listed}");
    let (code, rec) = s.run(&["recover", "--map-id", &id, "--out", "recovered.fmap"]);
    assert_eq!(code, 0, "{rec}");
    assert_eq!(land_objects(&s, "recovered.fmap"), 1, "one fill, the second undone");
    let (code, listed) = s.run(&["recover", "--list"]);
    assert!(code == 0 && !listed["result"]["maps"].as_array().unwrap().contains(&json!(id)), "a recovered map is no longer offered");

    let (code, fill) = s.run(&["run", "land.fill_polygon", "--map", "recovered.fmap", "--params", r#"{"rings":[[[-400,-400],[-100,-400],[-400,-100]]]}"#]);
    assert_eq!((code, fill["status"].as_str()), (0, Some("committed")), "{fill}");
    assert_eq!(land_objects(&s, "recovered.fmap"), 2);
    let (code, png) = s.run(&["export", "--map", "recovered.fmap", "--format", "png", "--size", "200", "--out", "out.png"]);
    assert_eq!(code, 0, "{png}");
    assert_eq!(decode_png(&s.w("out.png")).0, 200);
    let (code, svg) = s.run(&["export", "--map", "recovered.fmap", "--format", "svg", "--out", "out.svg"]);
    assert_eq!(code, 0, "{svg}");
    let svg = std::fs::read_to_string(s.w("out.svg")).unwrap();
    assert!(svg.contains("<svg") && svg.trim_end().ends_with("</svg>"));
    let (code, preview) = s.run(&["render", "--map", "recovered.fmap", "--px", "64", "--out", "preview.png"]);
    assert_eq!(code, 0, "{preview}");
    assert!(decode_png(&s.w("preview.png")).0 <= 64);
}

fn paper_preset(s: &Scratch, map: &str) -> Value {
    let (code, d) = s.run(&["run", "map.describe", "--map", map]);
    assert_eq!(code, 0, "{d}");
    d["result"]["paper"]["preset"].clone()
}

/// Rule 14: the editor's paper picker offers the built-in presets, and so do the CLI and MCP.
#[test]
fn the_built_in_papers_can_be_set_from_the_cli_and_by_an_agent() {
    let s = Scratch::new("paper");
    let (code, _) = s.run(&["new", "--kind", "world", "--out", "map.fmap"]);
    assert_eq!(code, 0);
    assert!(paper_preset(&s, "map.fmap").is_null());
    let (code, set) = s.run(&["run", "paper.set", "--map", "map.fmap", "--params", r#"{"pack":"basics","preset":"aged"}"#]);
    assert_eq!((code, set["status"].as_str()), (0, Some("committed")), "{set}");
    assert!(paper_preset(&s, "map.fmap").to_string().contains("aged"));

    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    let (err, new) = agent.call("map-new", json!({ "kind": "world" }));
    assert!(!err, "{new}");
    let (err, set) = agent.call("paper-set", json!({ "pack": "basics", "preset": "rolled" }));
    assert!(!err && set["result"]["saved"] == true, "{set}");
    let (err, described) = agent.call("map-describe", json!({}));
    assert!(!err && described["result"]["paper"]["preset"].to_string().contains("rolled"), "{described}");
    let _ = agent.child.kill();
    let _ = agent.child.wait();
}

#[test]
fn the_mcp_server_refuses_to_start_without_both_roots_or_over_app_storage() {
    let s = Scratch::new("roots");
    let w = s.w("");
    for args in
        [vec!["mcp", "--headless"], vec!["mcp", "--automation-read-root", w.to_str().unwrap()], vec!["mcp", "--automation-write-root", w.to_str().unwrap()]]
    {
        let out = s.cli().args(&args).stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?} must not start");
        assert!(out.stdout.is_empty(), "{args:?} spoke the protocol without roots");
    }
    let data = s.0.join("data");
    let out = s.cli().arg("mcp").arg("--automation-read-root").arg(&w).arg("--automation-write-root").arg(&s.0).stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "a write root holding the app's data folder {} must be refused", data.display());
}

#[test]
fn the_agent_cannot_touch_files_outside_its_roots() {
    let s = Scratch::new("confined");
    std::fs::create_dir_all(s.w("read")).unwrap();
    std::fs::create_dir_all(s.w("write")).unwrap();
    let mut agent = Mcp::start(&s, &s.w("read"), &s.w("write"));
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
    let outside = s.0.join("escaped.png");
    for out in [outside.to_str().unwrap().to_owned(), "../escaped.png".to_owned(), s.w("read/x.png").to_str().unwrap().to_owned()] {
        let (err, body) = agent.call("export-png", json!({ "out": out, "width": 16 }));
        assert!(err && body["status"] == "refused", "{out}: {body}");
    }
    assert!(!outside.exists() && !s.w("escaped.png").exists() && !s.w("read/x.png").exists());
    let (err, body) = agent.call("export-png", json!({ "out": "inside.png", "width": 16 }));
    assert!(!err, "{body}");
    assert!(s.w("write/inside.png").is_file(), "a relative path lands in the first write root");

    // A picture to trace is read from its folders only.
    std::fs::copy(s.w("write/inside.png"), &outside).unwrap();
    std::fs::copy(s.w("write/inside.png"), s.w("read/sketch.png")).unwrap();
    for path in [outside.to_str().unwrap(), "../escaped.png"] {
        let (err, body) = agent.call("paper-place-reference", json!({ "path": path }));
        assert!(err && body["status"] == "refused", "{path}: {body}");
    }
    let (err, body) = agent.call("paper-place-reference", json!({ "path": s.w("read/sketch.png") }));
    assert!(!err && body["result"]["reference"]["name"] == "sketch.png", "{body}");
}

#[test]
fn every_command_is_reachable_from_the_cli_and_mcp_lists_exactly_the_registry() {
    let s = Scratch::new("reach");
    let (code, tools) = s.run(&["tools"]);
    assert_eq!(code, 0);
    let tools = tools["tools"].as_array().unwrap().clone();
    assert!(!tools.is_empty());
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    for t in &tools {
        let id = t["id"].as_str().unwrap();
        let (_, body) = s.run(&["run", id, "--map", "map.fmap", "--params", "{}"]);
        assert_eq!(body["tool"], id, "{id} is not reachable: {body}");
    }
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    let listed = agent.request("tools/list", json!({}));
    // And the two of the server itself: the one that runs the others, and the one that takes a pack in.
    let commands = || listed["result"]["tools"].as_array().unwrap().iter().filter(|t| t["name"] != "run-steps" && t["name"] != "pack-load");
    let mut names: Vec<&str> = commands().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len() + 2, listed["result"]["tools"].as_array().unwrap().len());
    let mut expected: Vec<&str> = tools.iter().map(|t| t["cli_name"].as_str().unwrap()).collect();
    names.sort_unstable();
    expected.sort_unstable();
    assert_eq!(names, expected);
    for t in commands() {
        let partial = tools.iter().find(|d| d["cli_name"] == t["name"]).unwrap()["status"]["partial"].as_str();
        if let Some(p) = partial {
            assert!(t["description"].as_str().unwrap().contains(p), "a partial tool says so: {t}");
        }
    }
}

#[test]
fn exit_status_is_zero_only_for_commits_and_successful_queries() {
    let s = Scratch::new("exit");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 1, "an existing file is not replaced without --force");
    assert_eq!(s.run(&["run", "map.describe", "--map", "map.fmap"]).0, 0);
    let (code, refused) = s.run(&["run", "history.undo", "--map", "map.fmap"]);
    assert_eq!((code, refused["status"].as_str()), (1, Some("refused")));
    let (code, set) = s.run(&["run", "settings.set", "--map", "map.fmap", "--params", r#"{"key":"appearance.less_motion","value":true}"#]);
    assert!(
        code == 0 && set["notices"][0].as_str().is_some_and(|n| n.contains("only until this program ends")),
        "a setting nothing keeps is said to be so: {set}"
    );
    assert_eq!(s.run(&["export", "--map", "map.fmap", "--format", "jpg", "--out", "m.jpg"]).0, 1, "JPG is not offered (D30)");
    assert_eq!(s.run(&["run", "no.such.tool", "--map", "map.fmap"]).0, 1);
    assert_eq!(s.run(&["run", "map.describe", "--map", "missing.fmap"]).0, 1);
    assert_eq!(s.run(&["export", "--map", "map.fmap", "--format", "png", "--size", "lots", "--out", "m.png"]).0, 2);
    assert_eq!(s.run(&["frobnicate"]).0, 2);
    let (code, dry) = s.run(&["run", "land.fill_polygon", "--map", "map.fmap", "--dry-run", "--params", r#"{"rings":[[[0,0],[9,0],[0,9]]]}"#]);
    assert_eq!((code, dry["status"].as_str()), (0, Some("dry_run")));
    assert_eq!(land_objects(&s, "map.fmap"), 0, "a dry run changes nothing");
    let (code, with_id) =
        s.run(&["run", "land.fill_polygon", "--map", "map.fmap", "--invocation-id", "req-1", "--params", r#"{"rings":[[[0,0],[9,0],[0,9]]]}"#]);
    assert_eq!((code, with_id["invocation"].as_str()), (0, Some("req-1")), "{with_id}");
}

#[test]
fn progress_is_reported_to_a_client_that_asks() {
    let s = Scratch::new("progress");
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
    let (reply, notes) =
        agent.request_with("tools/call", json!({ "name": "export-png", "arguments": { "out": "p.png", "width": 64 }, "_meta": { "progressToken": "t1" } }));
    assert!(reply["result"]["isError"].is_null(), "{reply}");
    assert!(notes.len() > 2 && notes.iter().all(|n| n["method"] == "notifications/progress" && n["params"]["progressToken"] == "t1"), "{notes:?}");
    let progress: Vec<u64> = notes.iter().map(|n| n["params"]["progress"].as_u64().unwrap()).collect();
    assert!(progress.windows(2).all(|w| w[0] < w[1]), "each notification is higher: {progress:?}");
    assert_eq!(progress.last().copied(), notes[0]["params"]["total"].as_u64(), "it ends at the total");

    // Many steps in one call are one measure: a step's own would start again at 0.
    let step = |out: &str| json!({ "tool": "export-png", "params": { "out": out, "width": 64 } });
    let steps = json!({ "steps": [step("a.png"), step("b.png")] });
    let (reply, notes) = agent.request_with("tools/call", json!({ "name": "run-steps", "arguments": steps, "_meta": { "progressToken": "t2" } }));
    assert!(reply["result"]["isError"].is_null() || reply["result"]["isError"] == false, "{reply}");
    let progress: Vec<u64> = notes.iter().map(|n| n["params"]["progress"].as_u64().unwrap()).collect();
    assert!(progress.len() > 2 && progress.windows(2).all(|w| w[0] < w[1]), "each notification is higher: {progress:?}");
    assert_eq!(progress.last().copied(), notes[0]["params"]["total"].as_u64(), "it ends at the total");
}

#[test]
fn a_batch_is_all_or_nothing_and_a_dry_run_writes_no_file() {
    let s = Scratch::new("batch");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let before = std::fs::read(s.w("map.fmap")).unwrap();
    let valid = json!({ "tool": "land.fill_polygon", "params": { "rings": [[[0, 0], [90, 0], [0, 90]]] } });
    let invalid = json!({ "tool": "layer.remove", "params": { "layer": 999_999 } });
    std::fs::write(s.w("steps.json"), json!([valid, invalid]).to_string()).unwrap();
    let (code, body) = s.run(&["batch", "--map", "map.fmap", "--steps", "steps.json"]);
    assert_eq!((code, body["step"].as_u64()), (1, Some(1)), "{body}");
    assert_eq!(std::fs::read(s.w("map.fmap")).unwrap(), before, "a failed batch leaves the file as it was");
    let (_, listed) = s.run(&["recover", "--list"]);
    assert!(listed["result"]["maps"].as_array().unwrap().is_empty(), "and leaves nothing to recover: {listed}");
    std::fs::write(s.w("steps.json"), json!([valid, valid]).to_string()).unwrap();
    assert_eq!(s.run(&["batch", "--map", "map.fmap", "--steps", "steps.json"]).0, 0);
    assert_eq!(land_objects(&s, "map.fmap"), 2);
    let export = json!({ "tool": "export.svg", "params": { "out": "b.svg" } });
    std::fs::write(s.w("steps.json"), json!([valid, export]).to_string()).unwrap();
    assert_eq!(s.run(&["batch", "--map", "map.fmap", "--steps", "steps.json"]).0, 1, "a file write cannot join edits in a batch");
    assert_eq!(land_objects(&s, "map.fmap"), 2);

    let svg = json!({ "tool": "export.svg", "params": { "out": "only.svg" } });
    let bad_png = json!({ "tool": "export.png", "params": { "out": "only.png", "width": 0 } });
    std::fs::write(s.w("steps.json"), json!([svg, bad_png]).to_string()).unwrap();
    assert_eq!(s.run(&["batch", "--map", "map.fmap", "--steps", "steps.json"]).0, 1);
    assert!(!s.w("only.svg").exists() && !s.w("only.png").exists(), "a batch of exports wrote a file");

    std::fs::write(s.w("existing.svg"), b"mine").unwrap();
    let (code, _) = s.run(&["run", "export.svg", "--map", "map.fmap", "--dry-run", "--params", r#"{"out":"existing.svg"}"#]);
    assert_eq!(code, 1);
    assert_eq!(std::fs::read(s.w("existing.svg")).unwrap(), b"mine", "a dry run wrote a file");
}

/// #1001: a map file that another program changes while the command line edits it is not written over: the edits stay in the
/// recovery folder, whose map can be written out, over the changed file too when that is forced.
#[test]
fn a_map_file_changed_while_it_is_edited_keeps_what_was_put_there() {
    let s = Scratch::new("changed");
    for name in ["map.fmap", "theirs.fmap"] {
        assert_eq!(s.run(&["new", "--kind", "world", "--out", name]).0, 0);
    }
    let theirs = std::fs::read(s.w("theirs.fmap")).unwrap();
    // Enough to do that the other program gets its turn: it writes once the map was read, which its recovery folder shows.
    let land = |k: i32| json!({ "tool": "land.fill_polygon", "params": { "rings": [[[k, 0], [k + 90, 0], [k, 90]]] } });
    let mut steps: Vec<Value> = (0..200).map(land).collect();
    steps.insert(0, json!({ "tool": "world.generate", "params": { "kind": "islands" } }));
    std::fs::write(s.w("steps.json"), json!(steps).to_string()).unwrap();
    let mut child = s.cli().args(["batch", "--map", "map.fmap", "--steps", "steps.json", "--json"]).stdout(Stdio::piped()).spawn().unwrap();
    let begun = || {
        let folders = std::fs::read_dir(s.0.join("data").join("recovery")).into_iter().flatten().flatten();
        folders.into_iter().any(|f| f.path().join("HEAD").exists())
    };
    while !begun() {
        assert!(child.try_wait().unwrap().is_none(), "it ended before it began");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    std::fs::write(s.w("map.fmap"), &theirs).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(String::from_utf8_lossy(&out.stdout).contains("map.fmap was not written"));
    assert_eq!(std::fs::read(s.w("map.fmap")).unwrap(), theirs, "what the other program put there");
    let (_, listed) = s.run(&["recover", "--list"]);
    let id = listed["result"]["maps"][0].as_str().unwrap().to_owned();
    assert_eq!(s.run(&["recover", "--map-id", &id, "--out", "map.fmap"]).0, 1, "not over a file without --force");
    assert_eq!(s.run(&["recover", "--map-id", &id, "--out", "map.fmap", "--force"]).0, 0);
    assert!(land_objects(&s, "map.fmap") > 100, "the edits");
    assert_eq!(s.run(&["new", "--kind", "city", "--out", "map.fmap", "--force"]).0, 0, "--force still replaces");
}

/// A map only a later program reads (D303) is refused by every command, saying what it uses and what to do, and nothing is
/// written over it, by a command or an agent, forced or not.
#[test]
fn a_later_programs_map_is_not_opened_and_never_written_over() {
    use fantasymapcraft_testkit::newer;
    let s = Scratch::new("later");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let later = newer::file(&std::fs::read(s.w("map.fmap")).unwrap()).unwrap();
    std::fs::write(s.w("later.fmap"), &later).unwrap();
    let fill = r#"{"rings":[[[0,0],[90,0],[0,90]]]}"#;
    std::fs::write(s.w("steps.json"), json!([{ "tool": "map.describe" }]).to_string()).unwrap();
    for args in [
        &["run", "map.describe", "--map", "later.fmap"][..],
        &["run", "land.fill_polygon", "--map", "later.fmap", "--params", fill],
        &["run", "land.fill_polygon", "--map", "later.fmap", "--params", fill, "--replace-older"],
        &["batch", "--map", "later.fmap", "--steps", "steps.json"],
        &["export", "--map", "later.fmap", "--format", "png", "--size", "64", "--out", "n.png"],
        &["render", "--map", "later.fmap", "--px", "64", "--out", "r.png"],
        &["copy", "--map", "later.fmap", "--out", "c.fmap"],
    ] {
        let (code, body) = s.run(args);
        assert!(code == 1 && body["error"] == newer::SAYS, "{args:?}: {body}");
    }
    let out = s.w("later.fmap").to_str().unwrap().to_owned();
    let forced = json!({ "out": out, "replace": true, "replace_older": true }).to_string();
    for args in [
        &["new", "--kind", "world", "--out", &out, "--force", "--replace-older"][..],
        &["run", "map.save", "--map", "map.fmap", "--params", &forced],
        &["run", "export.svg", "--map", "map.fmap", "--params", &json!({ "out": out }).to_string()],
        &["render", "--map", "map.fmap", "--px", "64", "--out", &out],
        &["copy", "--map", "map.fmap", "--out", &out],
    ] {
        let (code, body) = s.run(args);
        assert_eq!(code, 1, "{args:?}: {body}");
    }
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
    let (err, refused) = agent.call("map-save", json!({ "out": "later.fmap", "replace": true, "replace_older": true }));
    assert!(err && refused["error"].as_str().unwrap().contains("“later” was made with a newer FantasyMapCraft (1.3 or later"), "{refused}");
    assert_eq!(std::fs::read(s.w("later.fmap")).unwrap(), later);
    assert!(["n.png", "r.png", "c.fmap"].iter().all(|made| !s.w(made).exists()));
}

/// A map that another program puts where `render` writes its picture, while it is drawn, stays. When it comes is up to the two
/// programs: whenever that is, the map is there afterwards, and at least once it came after the picture was begun.
#[test]
fn a_map_that_comes_while_render_draws_stays() {
    let s = Scratch::new("render-race");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    assert_eq!(s.run(&["run", "world.generate", "--map", "map.fmap", "--params", r#"{"kind":"islands"}"#]).0, 0);
    assert_eq!(s.run(&["render", "--map", "map.fmap", "--px", "64", "--out", "fine.png"]).0, 0);
    let theirs = std::fs::read(s.w("map.fmap")).unwrap();
    let begun = || std::fs::read_dir(s.w("")).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("there.png."));
    let mut met = 0;
    for _ in 0..12 {
        let _ = std::fs::remove_file(s.w("there.png"));
        let mut child = s.cli().args(["render", "--map", "map.fmap", "--px", "1024", "--out", "there.png", "--json"]).stdout(Stdio::null()).spawn().unwrap();
        while !begun() && child.try_wait().unwrap().is_none() {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        if child.try_wait().unwrap().is_some() {
            continue;
        }
        std::fs::write(s.w("theirs.tmp"), &theirs).unwrap();
        std::fs::rename(s.w("theirs.tmp"), s.w("there.png")).unwrap();
        let code = child.wait().unwrap().code();
        // It came after the picture was in place: nothing to tell from.
        if code == Some(0) {
            continue;
        }
        assert_eq!(std::fs::read(s.w("there.png")).unwrap(), theirs);
        met += 1;
        if met == 2 {
            return;
        }
    }
    assert!(met > 0, "the map never came while the picture was written");
}

/// A map an older version made (D304) is read as any, and an edit of it is refused before anything is done until it says where the
/// map goes: to a new file, the old one as it was, or over the old one.
#[test]
fn an_older_programs_file_is_written_over_only_when_that_is_said() {
    let s = Scratch::new("older");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let older = fantasymapcraft_testkit::newer::older(&std::fs::read(s.w("map.fmap")).unwrap()).unwrap();
    std::fs::write(s.w("older.fmap"), &older).unwrap();
    let kept = || assert_eq!(std::fs::read(s.w("older.fmap")).unwrap(), older);
    let fill = json!({ "rings": [[[0, 0], [90, 0], [0, 90]]] });
    std::fs::write(s.w("steps.json"), json!([{ "tool": "land.fill_polygon", "params": fill }]).to_string()).unwrap();
    std::fs::write(s.w("bad.json"), json!([{ "tool": "layer.remove", "params": { "layer": 999_999 } }]).to_string()).unwrap();
    let fill = fill.to_string();
    let edit = |more: &[&str]| s.run(&[&["run", "land.fill_polygon", "--map", "older.fmap", "--params", &fill], more].concat());

    assert_eq!(land_objects(&s, "older.fmap"), 0);
    for (code, body) in [edit(&[]), edit(&["--invocation-id", "one"]), s.run(&["batch", "--map", "older.fmap", "--steps", "steps.json"])] {
        let error = body["error"].as_str().unwrap();
        assert!(code == 1 && error.contains("--out") && error.contains("--replace-older"), "both ways on: {body}");
    }
    let (_, listed) = s.run(&["recover", "--list"]);
    assert!(listed["result"]["maps"].as_array().unwrap().is_empty(), "nothing was begun: {listed}");
    assert_eq!(edit(&["--out", "a.fmap", "--replace-older"]).0, 2);
    assert_eq!(s.run(&["batch", "--map", "older.fmap", "--steps", "bad.json", "--out", "no.fmap"]).0, 1);
    assert!(!s.w("no.fmap").exists());

    let (code, body) = edit(&["--out", "a.fmap"]);
    assert_eq!((code, body["out"].as_str(), land_objects(&s, "a.fmap")), (0, Some("a.fmap"), 1), "{body}");
    assert_eq!(edit(&["--out", "a.fmap"]).0, 1, "not over a file that is there");
    assert_eq!(s.run(&["batch", "--map", "older.fmap", "--steps", "steps.json", "--out", "b.fmap"]).0, 0);
    assert_eq!((land_objects(&s, "b.fmap"), land_objects(&s, "a.fmap")), (1, 1));
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "older.fmap", "--force"]).0, 1);

    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
    let (err, refused) = agent.call("map-save", json!({ "out": "older.fmap", "replace": true }));
    let error = refused["error"].as_str().unwrap();
    assert!(err && error.contains("new file") && error.contains("replace_older"), "{refused}");
    kept();
    std::fs::write(s.w("agents.fmap"), &older).unwrap();
    assert!(!agent.call("map-save", json!({ "out": "agents.fmap", "replace_older": true })).0);
    assert_ne!(std::fs::read(s.w("agents.fmap")).unwrap(), older);

    assert_eq!((edit(&["--replace-older"]).0, land_objects(&s, "older.fmap")), (0, 1));
    assert_eq!((edit(&[]).0, land_objects(&s, "older.fmap")), (0, 2), "it is this version's now");
}

/// #175: a file of a draft, in which a drawn layer lay between two of a group's, opens with those together, which is told with whatever is
/// done with it; looked at alone, it is as it was.
#[test]
fn a_drafts_group_that_lay_apart_is_told_of() {
    let s = Scratch::new("apart");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let run = |tool: &str, params: Value| {
        let (code, body) = s.run(&["run", tool, "--map", "map.fmap", "--params", &params.to_string()]);
        assert_eq!(code, 0, "{body}");
        body["result"]["ids"]["layer"].as_u64()
    };
    let group = run("layer.add", json!({ "core": "world.land", "name": "Isles", "group": true }));
    for (name, parent) in [("North", group), ("South", group), ("Shoals", None)] {
        let layer = run("layer.add", json!({ "core": "world.land", "name": name, "parent": parent }));
        run("land.fill_polygon", json!({ "rings": [[[0, 0], [90, 0], [0, 90]]], "layer": layer }));
    }
    let whole = std::fs::read(s.w("map.fmap")).unwrap();
    let apart = fantasymapcraft_testkit::newer::with_order(&whole, "world.land", &[0, 1, 2, 4, 3]).unwrap();
    std::fs::write(s.w("apart.fmap"), &apart).unwrap();
    let told = |args: &[&str]| {
        let (code, body) = s.run(args);
        assert_eq!(code, 0, "{body}");
        body["notices"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("the group “Isles” lay apart"))
    };
    assert!(told(&["run", "map.describe", "--map", "apart.fmap"]));
    assert!(told(&["copy", "--map", "apart.fmap", "--out", "copy.fmap"]));
    assert!(told(&["render", "--map", "apart.fmap", "--px", "64", "--out", "r.png"]));
    assert_eq!(std::fs::read(s.w("apart.fmap")).unwrap(), apart);
    assert!(!told(&["run", "map.describe", "--map", "copy.fmap"]) && !told(&["run", "map.describe", "--map", "map.fmap"]));
    assert!(told(&["run", "layer.add", "--map", "apart.fmap", "--replace-older", "--params", r#"{"core":"world.water","name":"More"}"#]));
    assert!(!told(&["run", "map.describe", "--map", "apart.fmap"]), "it is saved with them together");
}

/// A wood brings what older versions cannot open into a map: into one that this version made without a question, and into one that a version
/// without it saved last only when that is said, for each of the ways to write it. Refused, the file is as it was.
#[test]
fn a_wood_goes_into_a_map_of_this_version_unasked_and_into_an_older_ones_only_when_that_is_said() {
    let s = Scratch::new("wood");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "own.fmap"]).0, 0);
    let own = std::fs::read(s.w("own.fmap")).unwrap();
    let wood =
        json!({ "polygon": [[[-300, -300], [300, -300], [300, 300], [-300, 300]]], "mix": [{ "slot": "tree.conifer" }], "keep_on_land": false, "avoid": [] });
    let fill = |map: &str, more: &[&str]| s.run(&[&["run", "scatter.fill", "--map", map, "--params", &wood.to_string()], more].concat());
    let uses = |map: &str| fantasymapcraft_format::bundle::format_of(&std::fs::read(s.w(map)).unwrap()).unwrap();
    // What the drafts brought, which the first release of the final version knows all of: from then on nothing of it is asked about.
    let older: &[&str] = if fantasymapcraft_format::bundle::DRAFT { &["0.1.0", "0.1.1", "0.1.2-dev"] } else { &[] };
    for version in older {
        let old = fantasymapcraft_testkit::newer::saved_by(&own, &format!("fantasymapcraft/{version}")).unwrap();
        std::fs::write(s.w("old.fmap"), &old).unwrap();
        let (code, body) = fill("old.fmap", &[]);
        assert!(code == 1 && body["error"].as_str().unwrap().contains("--replace-older"), "{version}: {body}");
        let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
        assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
        assert!(!agent.call("scatter-fill", wood.clone()).0);
        assert!(agent.call("map-save", json!({ "out": "old.fmap", "replace": true })).0, "{version}");
        assert_eq!(std::fs::read(s.w("old.fmap")).unwrap(), old, "{version}: as it was");
        assert_eq!(fill("old.fmap", &["--replace-older"]).0, 0);
        assert!(uses("old.fmap").raises(&fantasymapcraft_format::bundle::format_of(&old).unwrap()));
        assert_eq!(fill("old.fmap", &[]).0, 0, "it is this version's now");
    }
    let (code, body) = fill("own.fmap", &[]);
    assert_eq!(code, 0, "{body}");
    assert_ne!(std::fs::read(s.w("own.fmap")).unwrap(), own);
}

/// A folder of maps from development is brought up at once: each older one in a new file beside it that holds the same map, none that
/// was there changed, what cannot be read told by its name, and nothing made twice.
#[test]
fn a_folder_of_older_maps_is_brought_up_beside_them() {
    use fantasymapcraft_testkit::newer;
    let s = Scratch::new("update");
    std::fs::create_dir_all(s.w("maps/below")).unwrap();
    for (name, title) in [("current.fmap", "Current"), ("isles.fmap", "Isles"), ("Draft.FMAP", "Draft"), ("taken.fmap", "Taken"), ("week.fmap", "Week")] {
        assert_eq!(s.run(&["new", "--kind", "world", "--title", title, "--out", &format!("maps/{name}")]).0, 0);
    }
    let bytes = |name: &str| std::fs::read(s.w("maps").join(name)).unwrap();
    let put = |name: &str, bytes: &[u8]| std::fs::write(s.w("maps").join(name), bytes).unwrap();
    put("isles.fmap", &newer::older(&bytes("isles.fmap")).unwrap());
    put("Draft.FMAP", &newer::draft(&bytes("Draft.FMAP")).unwrap());
    put("week.fmap", &newer::former_type(&bytes("week.fmap")).unwrap());
    put("later.fmap", &newer::file(&bytes("current.fmap")).unwrap());
    put("taken.fmap", &newer::older(&bytes("taken.fmap")).unwrap());
    // Another map has the name its new file would.
    put("taken (updated).fmap", &bytes("current.fmap"));
    put("broken.fmap", b"not a map");
    put("notes.txt", b"mine");
    put("below/deeper.fmap", &bytes("isles.fmap"));
    let all = || {
        let list = std::fs::read_dir(s.w("maps")).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
        list.filter(|n| n != "below").map(|n| (n.clone(), bytes(&n))).collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = all();

    let (code, body) = s.run(&["update", "--folder", "maps"]);
    let of = |body: &Value| -> std::collections::BTreeMap<String, (String, Value)> {
        let files = body["result"]["files"].as_array().unwrap().iter();
        files.map(|f| (f["file"].as_str().unwrap().to_owned(), (f["status"].as_str().unwrap().to_owned(), f["out"].clone()))).collect()
    };
    let told = of(&body);
    assert_eq!(code, 1, "two could not be: {body}");
    assert_eq!(told["isles.fmap"], ("updated".into(), json!("isles (updated).fmap")), "{body}");
    assert_eq!(told["Draft.FMAP"], ("updated".into(), json!("Draft (updated).fmap")));
    assert_eq!(told["taken.fmap"], ("updated".into(), json!("taken (updated 2).fmap")));
    assert_eq!(told["week.fmap"], ("updated".into(), json!("week (updated).fmap")));
    assert_eq!((told["current.fmap"].0.as_str(), told["later.fmap"].0.as_str(), told["broken.fmap"].0.as_str()), ("already", "refused", "refused"));
    let why = body["result"]["files"].as_array().unwrap().iter().find(|f| f["file"] == "later.fmap").unwrap()["why"].clone();
    assert_eq!(why, newer::SAYS);
    let after = all();
    assert!(before.iter().all(|(name, bytes)| after.get(name) == Some(bytes)), "none that was there is changed");
    assert_eq!(after.len(), before.len() + 4);
    let told = of(&s.run(&["update", "--folder", "maps"]).1);
    assert_eq!((all(), &told["week.fmap"]), (after, &("already".into(), json!("week (updated).fmap"))), "nothing is made twice");
    let title = |name: &str| s.run(&["run", "map.set_title", "--map", &format!("maps/{name}"), "--params", r#"{"title":"Gone on with"}"#]);
    let (code, body) = title("week.fmap");
    assert!(code == 1 && body["error"].as_str().unwrap().contains("--replace-older"), "{body}");
    let made = [
        ("isles.fmap", "isles (updated).fmap"),
        ("Draft.FMAP", "Draft (updated).fmap"),
        ("taken.fmap", "taken (updated 2).fmap"),
        ("week.fmap", "week (updated).fmap"),
    ];
    for (old, new) in made {
        assert_eq!(file_hash(&s, &format!("maps/{old}")), file_hash(&s, &format!("maps/{new}")));
        assert_eq!(title(new).0, 0, "saved in place");
    }

    // The new file was gone on with: whatever the older one has is in a file again, and it is said that the two differ.
    let edited = all();
    let (_, body) = s.run(&["update", "--folder", "maps"]);
    let told = of(&body);
    assert_eq!((told["isles.fmap"].0.as_str(), told["isles.fmap"].1.as_str()), ("updated", Some("isles (updated 2).fmap")), "{body}");
    let note = |body: &Value| body["result"]["files"].as_array().unwrap().iter().find(|f| f["file"] == "isles.fmap").unwrap()["why"].clone();
    assert!(note(&body).as_str().unwrap().contains("isles (updated).fmap"), "{body}");
    assert_eq!(file_hash(&s, "maps/isles.fmap"), file_hash(&s, "maps/isles (updated 2).fmap"));
    assert!(edited.iter().all(|(name, bytes)| all().get(name) == Some(bytes)));
    let twice = all();
    let told = of(&s.run(&["update", "--folder", "maps"]).1);
    assert_eq!((told["isles.fmap"].0.as_str(), told["isles.fmap"].1.as_str()), ("already", Some("isles (updated 2).fmap")));
    assert_eq!(all(), twice, "nothing is made twice");
    // A backup in the older form has the name and the map, but is no updated file.
    put("isles (updated).fmap", &bytes("isles.fmap"));
    std::fs::remove_file(s.w("maps/isles (updated 2).fmap")).unwrap();
    let told = of(&s.run(&["update", "--folder", "maps"]).1);
    assert_eq!((told["isles.fmap"].0.as_str(), told["isles.fmap"].1.as_str()), ("updated", Some("isles (updated 2).fmap")));
    // Links are told of.
    #[cfg(unix)]
    {
        std::fs::create_dir_all(s.w("links")).unwrap();
        std::os::unix::fs::symlink(s.w("maps/isles.fmap"), s.w("links/isles.fmap")).unwrap();
        let (code, body) = s.run(&["update", "--folder", "links"]);
        assert_eq!((code, of(&body)["isles.fmap"].0.as_str(), std::fs::read_dir(s.w("links")).unwrap().count()), (0, "skipped", 1), "{body}");
        assert!(note(&body).as_str().unwrap().contains("link"), "{body}");
    }
    assert_eq!(s.run(&["update", "--folder", "nowhere"]).0, 1);
    assert_eq!(s.run(&["update"]).0, 2);
}

/// A crash's map goes over an older version's file only when that is said too, and stays in its recovery folder till then.
#[test]
fn a_recovered_map_goes_over_an_older_programs_file_only_when_that_is_said() {
    let s = Scratch::new("recover-older");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let samples: Vec<Value> = (0..30).map(|i| json!({ "t_ms": 8 * i, "x": 40 + 2 * i, "y": 40, "scale": 0.5 })).collect();
    let stroke = json!({
        "new": { "kind": "region", "core": "world.land" },
        "brush": { "id": "land-rocky", "version": 1 },
        "mode": "add",
        "input": { "device": "mouse", "samples": samples },
    });
    let (id, _) = crash_with_a_stroke(&s, "map.fmap", &stroke, true);
    let older = fantasymapcraft_testkit::newer::older(&std::fs::read(s.w("map.fmap")).unwrap()).unwrap();
    std::fs::write(s.w("map.fmap"), &older).unwrap();
    let recover = |more: &[&str]| s.run(&[&["recover", "--map-id", &id, "--out", "map.fmap", "--force"], more].concat());
    let (code, body) = recover(&[]);
    assert!(code == 1 && body["error"].as_str().unwrap().contains("--replace-older"), "{body}");
    assert_eq!(std::fs::read(s.w("map.fmap")).unwrap(), older);
    let (code, body) = recover(&["--replace-older"]);
    assert_eq!((code, land_objects(&s, "map.fmap")), (0, 1), "{body}");
}

/// `export.again` repeats an agent session's last export, byte for byte; the command line, whose
/// every command is a session of its own, refuses it and says why.
#[test]
fn export_again_repeats_an_agent_sessions_export_and_the_command_line_says_why_it_cannot() {
    let s = Scratch::new("again");
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
    let (err, first) = agent.call("export-png", json!({ "out": "first.png", "preset": "screen_hd", "area": { "x0": -100, "y0": -50, "x1": 300, "y1": 250 } }));
    assert!(!err, "{first}");
    let before = std::fs::read(s.w("first.png")).unwrap();
    std::fs::remove_file(s.w("first.png")).unwrap();
    let (err, again) = agent.call("export-again", json!({}));
    assert!(!err, "{again}");
    assert_eq!(std::fs::read(s.w("first.png")).unwrap(), before, "the same export, the same bytes");

    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let (code, body) = s.run(&["run", "export.again", "--map", "map.fmap"]);
    assert!(code == 1 && body.to_string().contains("session of its own"), "the refusal says why: {body}");
    std::fs::write(s.w("steps.json"), json!([{ "tool": "export.again" }]).to_string()).unwrap();
    let (code, body) = s.run(&["batch", "--map", "map.fmap", "--steps", "steps.json"]);
    assert!(code == 1 && body.to_string().contains("session of its own"), "{body}");
}

/// An agent saves its map to a file beneath its write roots, again after more edits, and nowhere else; the command line opens
/// that file, and a map saved by another session is written over only when asked.
#[test]
fn an_agent_saves_its_map_to_a_file() {
    let s = Scratch::new("save");
    std::fs::create_dir_all(s.w("write")).unwrap();
    let mut agent = Mcp::start(&s, &s.w(""), &s.w("write"));
    assert!(agent.call("map-save", json!({ "out": "map.fmap" })).0, "there is no map yet");
    assert!(!agent.call("map-new", json!({ "kind": "world", "title": "Isles" })).0);
    for out in ["../map.fmap", s.w("map.fmap").to_str().unwrap()] {
        assert!(agent.call("map-save", json!({ "out": out })).0 && !s.w("map.fmap").exists(), "{out}");
    }
    for land in 1..=2 {
        assert!(!agent.call("land-fill-polygon", json!({ "rings": [[[0, 0], [100 * land, 0], [0, 100]]] })).0);
        let (err, saved) = agent.call("map-save", json!({ "out": "map.fmap" }));
        assert!(!err && saved["result"]["replaced"] == (land == 2), "{saved}");
        assert_eq!(land_objects(&s, "write/map.fmap"), land);
    }
    let mut other = Mcp::start(&s, &s.w(""), &s.w("write"));
    assert!(!other.call("map-new", json!({ "kind": "world" })).0);
    let (err, refused) = other.call("map-save", json!({ "out": "map.fmap" }));
    assert!(err && refused["error"].as_str().unwrap().contains("replace"), "{refused}");
    // Asked for, it is still the first agent's open map, until that one is gone.
    assert!(other.call("map-save", json!({ "out": "map.fmap", "replace": true })).0);
    agent.child.kill().unwrap();
    agent.child.wait().unwrap();
    let (err, saved) = other.call("map-save", json!({ "out": "map.fmap", "replace": true }));
    assert!(!err, "{saved}");
    assert_eq!(land_objects(&s, "write/map.fmap"), 0);

    // From the command line: the map to another file, not over itself.
    assert_eq!(s.run(&["run", "map.save", "--map", "write/map.fmap", "--params", r#"{"out":"copy.fmap"}"#]).0, 0);
    assert_eq!(land_objects(&s, "copy.fmap"), 0);
    assert_eq!(s.run(&["run", "map.save", "--map", "copy.fmap", "--params", r#"{"out":"copy.fmap","replace":true}"#]).0, 1);
}

/// A second spelling of the app's folder that no path comparison can see: a bind mount of its
/// recovery folder inside the work folder (in a user namespace, so no privileges are needed).
#[cfg(target_os = "linux")]
#[test]
fn a_bind_mounted_app_folder_is_refused_as_a_root() {
    let s = Scratch::new("bind");
    std::fs::create_dir_all(s.0.join("data/recovery")).unwrap();
    std::fs::create_dir_all(s.w("bound")).unwrap();
    let out = Command::new("unshare")
        .args(["-rm", "sh", "-c", r#"mount --bind "$1" "$2" || exit 97; shift 2; exec "$@""#, "sh"])
        .arg(s.0.join("data/recovery"))
        .arg(s.w("bound"))
        .arg(env!("CARGO_BIN_EXE_fantasymapcraft-cli"))
        .args(["mcp", "--automation-read-root"])
        .arg(s.w(""))
        .arg("--automation-write-root")
        .arg(s.w("bound"))
        .env("FANTASYMAPCRAFT_DATA_DIR", s.0.join("data"))
        .stdin(Stdio::null())
        .output();
    let out = match out {
        Ok(o) if !matches!(o.status.code(), Some(97)) && !String::from_utf8_lossy(&o.stderr).contains("unshare:") => o,
        _ => return not_checked("the bind-mount spelling of a root"),
    };
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("overlaps the app's private folder"), "{err}");
}

/// Says, past the test harness's capture, that a check could not run on this system.
#[cfg(target_os = "linux")]
fn not_checked(what: &str) {
    let _ = writeln!(std::io::stderr(), "NOT CHECKED: {what}: unprivileged bind mounts (user namespaces) are not available here");
}

/// The app's folder mounted **beneath** a root (the root itself overlaps nothing): every request
/// through the mount is refused as it is resolved, and nothing reaches the app's folder.
#[cfg(target_os = "linux")]
#[test]
fn the_app_folder_mounted_beneath_a_root_cannot_be_reached_through_it() {
    let s = Scratch::new("beneath");
    std::fs::create_dir_all(s.0.join("data/recovery")).unwrap();
    std::fs::create_dir_all(s.w("bound")).unwrap();
    let probe = Command::new("unshare").args(["-rm", "sh", "-c", r#"mount --bind "$1" "$2""#, "sh"]).arg(s.0.join("data/recovery")).arg(s.w("bound")).output();
    if !probe.is_ok_and(|o| o.status.success()) {
        return not_checked("the app's folder mounted beneath a root");
    }
    let mut c = Command::new("unshare");
    c.args(["-rm", "sh", "-c", r#"mount --bind "$1" "$2" || exit 97; shift 2; exec "$@""#, "sh"])
        .arg(s.0.join("data/recovery"))
        .arg(s.w("bound"))
        .arg(env!("CARGO_BIN_EXE_fantasymapcraft-cli"))
        .args(["mcp", "--automation-read-root"])
        .arg(s.w(""))
        .arg("--automation-write-root")
        .arg(s.w(""))
        .current_dir(s.w(""))
        .env("FANTASYMAPCRAFT_DATA_DIR", s.0.join("data"));
    let mut agent = Mcp::spawn(c);
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0, "the root overlaps nothing, so the server starts");
    let before: Vec<_> = std::fs::read_dir(s.0.join("data/recovery")).unwrap().map(|e| e.unwrap().file_name()).collect();
    let id = before.first().cloned().unwrap();
    for out in ["bound/x.png".to_owned(), format!("bound/{}/x.png", id.to_str().unwrap()), s.w("bound/y.png").to_str().unwrap().to_owned()] {
        let (err, body) = agent.call("export-png", json!({ "out": out, "width": 8 }));
        assert!(err && body["error"].as_str().unwrap().contains("app's private folder"), "{out}: {body}");
    }
    let (err, body) = agent.call("export-png", json!({ "out": "fine.png", "width": 8 }));
    assert!(!err, "{body}");
    let after: Vec<_> = std::fs::read_dir(s.0.join("data/recovery")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(before, after, "nothing was written in the app's folder");
    assert!(std::fs::read_dir(s.0.join("data/recovery").join(&id)).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".png")));
}

#[test]
fn closed_stdout_exits_cleanly() {
    let s = Scratch::new("broken-pipe");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    for args in [
        vec!["tools", "--json"],
        vec!["tools"],
        vec!["--help"],
        vec!["run", "map.new", "--help"],
        vec!["run", "map.describe", "--map", "map.fmap"],
        vec!["run", "map.describe", "--map", "map.fmap", "--json"],
        vec!["export", "--map", "map.fmap", "--format", "svg", "--out", "out.svg"],
        vec!["recover", "--list"],
    ] {
        // Close before spawning so even output smaller than a pipe buffer must fail to write.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = s.cli().args(&args).stdout(writer).stderr(Stdio::piped()).spawn().unwrap().wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {stderr}");
        assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
        assert!(stderr.is_empty(), "{args:?}: {stderr}");
    }
}

/// `export` writes every kind of file the app does, each as what it is; a size it cannot take is refused.
#[test]
fn export_writes_every_kind_of_file() {
    let s = Scratch::new("export-kinds");
    assert_eq!(s.run(&["new", "--kind", "battle", "--out", "map.fmap"]).0, 0);
    let export = |format: &str, more: &[&str]| s.run(&[&["export", "--map", "map.fmap", "--format", format, "--out", format], more].concat());
    for (format, starts) in [("png", &b"\x89PNG"[..]), ("svg", b"<?xml"), ("pdf", b"%PDF"), ("glb", b"glTF"), ("vtt", b"{")] {
        let sized = ["png", "glb"].contains(&format);
        let (code, body) = export(format, if sized { &["--size", "64"] } else { &[] });
        assert_eq!(code, 0, "{format}: {body}");
        assert!(std::fs::read(s.w(format)).unwrap().starts_with(starts), "{format}");
        if !sized {
            assert_eq!(export(format, &["--size", "64"]).0, 2, "{format} takes no --size");
        }
    }
}

/// The guide's own commands, as they stand in it, make its map and picture (`mcp`, a server, is not started). `world.dress` refuses
/// a map without land, so a generation that made none fails too.
#[test]
fn the_guides_commands_make_a_map_and_its_picture() {
    let s = Scratch::new("guide");
    let guide = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/guide.md")).unwrap();
    let commands: Vec<&str> = guide.lines().filter_map(|l| l.strip_prefix("fantasymapcraft-cli ")).filter(|l| !l.starts_with("mcp ")).collect();
    assert!(!commands.is_empty());
    for line in commands {
        // As a shell splits it: at spaces outside single quotes.
        let mut quoted = false;
        let args: Vec<String> = line
            .split(|c| {
                quoted ^= c == '\'';
                c == ' ' && !quoted
            })
            .map(|a| a.replace('\'', ""))
            .collect();
        let (code, body) = s.run(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(code, 0, "{line}: {body}");
    }
    assert!(std::fs::read(s.w("isles.png")).unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn command_help_describes_parameters_without_running_the_command() {
    let s = Scratch::new("command-help");
    for args in [
        vec!["run", "map.new", "--help"],
        vec!["run", "map-new", "-h"],
        vec!["map.new", "--help"],
        vec!["map-new", "-h"],
        vec!["help", "map.new"],
        vec!["new", "--help"],
        vec!["help", "new"],
    ] {
        let out = s.cli().args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8(out.stdout).unwrap();
        for expected in ["map.new", "kind", "title", "seed", "extent", "type", "default"] {
            assert!(text.contains(expected), "{args:?} lacks {expected}: {text}");
        }
    }
    for (command, flags, tool) in [
        ("new", vec!["--out", "--kind", "--shape", "--seed", "--title"], "map.new"),
        ("render", vec!["--map", "--out", "--region", "--px"], "render.preview"),
        ("export", vec!["--map", "--out", "--format", "--region", "--size"], "export.png"),
    ] {
        let out = s.cli().args([command, "--help"]).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        let text = String::from_utf8(out.stdout).unwrap();
        let heading = format!("run {tool} JSON parameters");
        let schema = text.find(&heading).unwrap();
        for flag in flags {
            assert!(text[..schema].contains(flag), "{command} lacks {flag} before schema: {text}");
        }
        assert!(text[..schema].contains("Flag → parameter mapping"));
    }
    for roots in [
        vec!["--automation-read-root", "missing-read", "-h", "--automation-write-root", "missing-write"],
        vec!["--automation-read-root", "missing-read", "--automation-write-root", "missing-write", "-h"],
    ] {
        let out = s.cli().arg("mcp").args(&roots).stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{roots:?}: {}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("mcp      --automation-read-root"), "{roots:?}: {text}");
        assert!(out.stderr.is_empty(), "help must not try to open the missing roots or start MCP");
    }
    let out = s.cli().args(["help", "no.such.command"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// A brush stroke sent whole gives the same ribbon and body from the CLI's `run` and from an
/// agent over MCP (P1 PR 7).
#[test]
fn a_stroke_sent_whole_gives_the_same_ribbon_from_the_cli_and_mcp() {
    let s = Scratch::new("stroke");
    let samples: Vec<Value> = (0..40)
        .map(|i| {
            let t = f64::from(i);
            json!({ "t_ms": 8.0 * t, "x": 10.0 + 0.5 * t, "y": 20.0 + 0.02 * t * t, "scale": 0.5 })
        })
        .collect();
    let params = json!({
        "new": { "kind": "region", "core": "world.land" },
        "brush": { "id": "land-rocky", "version": 1 },
        "mode": "add",
        "seed": 7,
        "input": { "device": "mouse", "samples": samples },
    });
    let (code, _) = s.run(&["new", "--kind", "world", "--out", "map.fmap"]);
    assert_eq!(code, 0);
    let (code, cli) = s.run(&["run", "brush.stroke", "--map", "map.fmap", "--params", &params.to_string()]);
    assert_eq!((code, cli["status"].as_str()), (0, Some("committed")), "{cli}");

    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    let (err, new) = agent.call("map-new", json!({ "kind": "world" }));
    assert!(!err, "{new}");
    let (err, mcp) = agent.call("brush-stroke", params);
    assert!(!err, "{mcp}");
    for field in ["knots", "parts", "bounds", "hand_version", "algorithms", "seed"] {
        assert_eq!(cli["result"][field], mcp["result"][field], "{field}: {cli} {mcp}");
    }
    assert!(cli["result"]["knots"].as_u64().unwrap() > 5);
    let _ = agent.child.kill();
    let _ = agent.child.wait();
}

/// The three land brushes paint through the CLI's `run` and over MCP, finished: no
/// "partial" note, and land is land (P1 PR 8).
#[test]
fn the_three_brushes_paint_through_the_cli_and_mcp_with_no_partial_note() {
    let s = Scratch::new("brushes");
    let samples: Vec<Value> = (0..40)
        .map(|i| {
            let t = f64::from(i);
            json!({ "t_ms": 8.0 * t, "x": 10.0 + 0.8 * t, "y": 20.0 + 0.03 * t * t, "scale": 0.5 })
        })
        .collect();
    let (code, _) = s.run(&["new", "--kind", "world", "--out", "map.fmap"]);
    assert_eq!(code, 0);
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    let (err, new) = agent.call("map-new", json!({ "kind": "world" }));
    assert!(!err, "{new}");
    let listed = agent.request("tools/list", json!({}));
    let stroke = listed["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "brush-stroke").unwrap();
    assert!(!stroke["description"].as_str().unwrap().contains("Not finished"), "{stroke}");
    let of = |brush: &str, kind: &str| {
        json!({
            "new": { "kind": kind, "core": "world.land" },
            "brush": { "id": brush, "version": 1 },
            "mode": "add",
            "input": { "device": "mouse", "samples": samples },
        })
    };
    for brush in ["land-beach", "land-ragged", "land-rocky"] {
        let params = of(brush, "region");
        let (code, cli) = s.run(&["run", "brush.stroke", "--map", "map.fmap", "--params", &params.to_string()]);
        assert_eq!((code, cli["status"].as_str()), (0, Some("committed")), "{brush}: {cli}");
        assert!(cli.get("partial").is_none(), "{brush}: {cli}");
        let (err, mcp) = agent.call("brush-stroke", params);
        assert!(!err, "{brush}: {mcp}");
        assert!(mcp.get("partial").is_none(), "{brush}: {mcp}");
        assert_eq!(cli["result"]["changes"], mcp["result"]["changes"], "{brush}");
    }
    // The development pack's own are for maps that name it: a new one is neither offered them nor given them (M3).
    let (_, offered) = agent.call("brush-list", json!({}));
    for (brush, kind) in [("solid-rough", "mark_group"), ("dry", "mark_group"), ("land-rough", "region")] {
        assert!(!offered.to_string().contains(brush), "{offered}");
        let (code, cli) = s.run(&["run", "brush.stroke", "--map", "map.fmap", "--params", &of(brush, kind).to_string()]);
        assert!(code != 0 && cli.to_string().contains("one from development"), "{brush}: {cli}");
        let (err, mcp) = agent.call("brush-stroke", of(brush, kind));
        assert!(err && mcp.to_string().contains("one from development"), "{brush}: {mcp}");
    }
    let _ = agent.child.kill();
    let _ = agent.child.wait();
}

/// The depth warning (CONCEPT §2.11, P1b-T4) in CLI and MCP results: the stroke that leaves a land
/// object 256 strokes deep says so in its notices and carries the action, "Settle all but the
/// latest 64" as `painted.settle`'s call, in its result; run as given, from either, it settles all
/// but the latest 64.
#[test]
fn past_the_depth_warning_cli_and_mcp_results_offer_settling_all_but_the_latest_64() {
    let s = Scratch::new("depth");
    let stroke = |target: Option<u64>| {
        let samples: Vec<Value> = (0..12).map(|i| json!({ "t_ms": 8.0 * f64::from(i), "x": 10.0 + f64::from(i), "y": 10.0, "scale": 0.5 })).collect();
        let mut p = json!({ "brush": { "id": "land-rocky", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
        match target {
            Some(id) => p["target"] = json!(id),
            None => p["new"] = json!({ "kind": "region", "core": "world.land" }),
        }
        p
    };
    let warned = |body: &Value| {
        let notices: Vec<&str> = body["notices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let action = &body["result"]["settle_advice"]["action"];
        (notices.iter().any(|n| n.contains("many strokes")) && action["label"] == "Settle all but the latest 64").then(|| action.clone())
    };
    // The CLI: the first stroke, 254 in a batch, then the 256th.
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let (code, first) = s.run(&["run", "brush.stroke", "--map", "map.fmap", "--params", &stroke(None).to_string()]);
    assert_eq!(code, 0, "{first}");
    let id = first["result"]["ids"]["object"].as_u64().unwrap();
    let steps: Vec<Value> = (0..254).map(|_| json!({ "tool": "brush.stroke", "params": stroke(Some(id)) })).collect();
    std::fs::write(s.w("steps.json"), Value::Array(steps).to_string()).unwrap();
    assert_eq!(s.run(&["batch", "--map", "map.fmap", "--steps", "steps.json"]).0, 0);
    let (code, last) = s.run(&["run", "brush.stroke", "--map", "map.fmap", "--params", &stroke(Some(id)).to_string()]);
    assert_eq!(code, 0, "{last}");
    let action = warned(&last).unwrap_or_else(|| panic!("the CLI's result offers no settle: {last}"));
    let (code, settled) = s.run(&["run", action["command"].as_str().unwrap(), "--map", "map.fmap", "--params", &action["params"].to_string()]);
    assert_eq!((code, settled["result"]["strokes"].as_u64()), (0, Some(64)), "{settled}");
    // MCP.
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
    let (err, first) = agent.call("brush-stroke", stroke(None));
    assert!(!err, "{first}");
    let id = first["result"]["ids"]["object"].as_u64().unwrap();
    for _ in 0..254 {
        assert!(!agent.call("brush-stroke", stroke(Some(id))).0);
    }
    let (err, last) = agent.call("brush-stroke", stroke(Some(id)));
    assert!(!err, "{last}");
    let action = warned(&last).unwrap_or_else(|| panic!("the MCP result offers no settle: {last}"));
    let (err, settled) = agent.call(&action["command"].as_str().unwrap().replace('.', "-"), action["params"].clone());
    assert!(!err && settled["result"]["strokes"] == 64, "{settled}");
    let _ = agent.child.kill();
    let _ = agent.child.wait();
}

/// The semantic hash of the map in the file `path`.
fn file_hash(s: &Scratch, path: &str) -> fantasymapcraft_doc::SemanticHash {
    let bytes = std::fs::read(s.w(path)).unwrap();
    let session = fantasymapcraft_engine::Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    session.map().unwrap().semantic_hash()
}

/// A crash with a stroke caught, as `run brush.stroke --map FILE` would leave it had its process
/// died between the request's admission (when it is kept for recovery) and its commit: the map in
/// `map` opened here, given its recovery folder in the app's data folder, the request admitted,
/// and the session gone without a close (with `commit`, gone just after it committed, before its
/// caller was told). The map's id and the stroke's transaction.
fn crash_with_a_stroke(s: &Scratch, map: &str, params: &Value, commit: bool) -> (String, u64) {
    use fantasymapcraft_engine::{Admission, Authority, Call, Caller, DurableOptions, Session, looks};
    let bytes = std::fs::read(s.w(map)).unwrap();
    let session = Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    let look = looks::development(session.map().unwrap().kind()).unwrap();
    let mut session = session.with_look(look).with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
    let id = session.map().unwrap().meta().id.to_string();
    let app = fantasymapcraft_platform::authority::AppPrivate::at(s.0.join("data")).unwrap();
    let folder = app.recovery(&fantasymapcraft_base::io::Name::new(&id).unwrap()).unwrap();
    let stamp = fantasymapcraft_format::Stamp::new("cli-test", 0, 0).unwrap();
    session.attach(folder, DurableOptions::new(stamp, std::sync::Arc::new(fantasymapcraft_platform::SystemWallClock))).unwrap();
    let r = fantasymapcraft_tools::registry().unwrap();
    let authority = Authority::without_files(Caller::Cli);
    let cancel = fantasymapcraft_derive::CancelToken::new();
    let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &fantasymapcraft_derive::NoProgress };
    let Ok(Admission::Pending { admitted, .. }) = r.admit(&mut session, "brush.stroke", params.clone(), &call) else {
        panic!("the stroke was not admitted pending")
    };
    if commit {
        assert!(matches!(session.commit_next(), Some(fantasymapcraft_engine::Settled::Committed(_))));
    }
    drop(session);
    (id, admitted.tx.get())
}

/// D66 Q3 from the command line: after a crash, `run --map-id` on the map's recovery folder lists
/// the stroke it caught (as does an agent on `mcp --map-id`); restored, the map `recover` writes is
/// the one the uninterrupted stroke gives; discarded, it is the map as before, and the folder is
/// then left with nothing to offer. A stroke not offered (already restored or discarded) is
/// refused.
#[test]
fn a_stroke_a_crash_caught_is_listed_restored_or_discarded_from_the_cli() {
    let s = Scratch::new("recovered-strokes");
    let samples: Vec<Value> =
        (0..30).map(|i| json!({ "t_ms": 8.0 * f64::from(i), "x": 40.0 + 1.5 * f64::from(i), "y": 40.0 + 0.05 * f64::from(i * i), "scale": 0.5 })).collect();
    let params = json!({
        "new": { "kind": "region", "core": "world.land" },
        "brush": { "id": "land-rocky", "version": 1 },
        "mode": "add",
        "input": { "device": "mouse", "samples": samples },
    });
    let listed = |id: &str| {
        let (code, body) = s.run(&["run", "brush.recovered", "--map-id", id]);
        assert_eq!(code, 0, "{body}");
        body["result"]["strokes"].as_array().unwrap().clone()
    };
    let tx_params = |tx: u64| json!({ "tx": tx }).to_string();

    // Restore.
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    std::fs::copy(s.w("map.fmap"), s.w("plain.fmap")).unwrap();
    let (code, plain) = s.run(&["run", "brush.stroke", "--map", "plain.fmap", "--params", &params.to_string()]);
    assert_eq!(code, 0, "{plain}");
    assert_ne!(file_hash(&s, "plain.fmap"), file_hash(&s, "map.fmap"), "the stroke changes the map");
    let (id, tx) = crash_with_a_stroke(&s, "map.fmap", &params, false);
    let mut agent = Mcp::spawn({
        let mut c = s.cli();
        c.args(["mcp", "--headless", "--automation-read-root"]).arg(s.w("")).arg("--automation-write-root").arg(s.w("")).args(["--map-id", &id]);
        c
    });
    let (err, offered) = agent.call("brush-recovered", json!({}));
    assert!(!err && offered["result"]["strokes"][0]["tx"] == tx, "an agent on the reopened map is offered it: {offered}");
    let _ = agent.child.kill();
    let _ = agent.child.wait();
    let offered = listed(&id);
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert_eq!((offered[0]["tx"].as_u64(), offered[0]["restorable"].as_bool()), (Some(tx), Some(true)), "{offered:?}");
    let (code, restored) = s.run(&["run", "brush.restore", "--map-id", &id, "--params", &tx_params(tx)]);
    assert_eq!((code, restored["status"].as_str()), (0, Some("committed")), "{restored}");
    assert!(listed(&id).is_empty(), "a restored stroke is not offered again");
    for again in ["brush.restore", "brush.discard"] {
        let (code, answer) = s.run(&["run", again, "--map-id", &id, "--params", &tx_params(tx)]);
        assert_eq!((code, answer["status"].as_str()), (1, Some("refused")), "{again} of a restored stroke: {answer}");
    }
    let (code, written) = s.run(&["recover", "--map-id", &id, "--out", "restored.fmap"]);
    assert_eq!(code, 0, "{written}");
    assert_eq!(file_hash(&s, "restored.fmap"), file_hash(&s, "plain.fmap"), "the restored stroke gives the uninterrupted map");

    // Discard.
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "other.fmap"]).0, 0);
    let (id, tx) = crash_with_a_stroke(&s, "other.fmap", &params, false);
    let (code, kept) = s.run(&["recover", "--map-id", &id, "--out", "undecided.fmap"]);
    assert_eq!(code, 0, "{kept}");
    let (code, listed_maps) = s.run(&["recover", "--list"]);
    assert!(code == 0 && listed_maps["result"]["maps"].as_array().unwrap().contains(&json!(id)), "kept while its stroke waits: {listed_maps}");
    let (code, discarded) = s.run(&["run", "brush.discard", "--map-id", &id, "--params", &tx_params(tx)]);
    assert_eq!(code, 0, "{discarded}");
    assert!(listed(&id).is_empty(), "a discarded stroke is not offered again");
    for again in ["brush.restore", "brush.discard"] {
        let (code, answer) = s.run(&["run", again, "--map-id", &id, "--params", &tx_params(tx)]);
        assert_eq!((code, answer["status"].as_str()), (1, Some("refused")), "{again} of a discarded stroke: {answer}");
    }
    let (code, written) = s.run(&["recover", "--map-id", &id, "--out", "discarded.fmap"]);
    assert_eq!(code, 0, "{written}");
    assert_eq!(file_hash(&s, "discarded.fmap"), file_hash(&s, "other.fmap"), "a discard leaves the map as it was");
    let (_, listed_maps) = s.run(&["recover", "--list"]);
    assert!(!listed_maps["result"]["maps"].as_array().unwrap().contains(&json!(id)), "and nothing is left to offer: {listed_maps}");

    // Saved just before the crash but never reported (rule 15, #110 review): `run --map-id` says
    // so first, in the words `recover` uses, so the caller does not send it again.
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "third.fmap"]).0, 0);
    let (id, _) = crash_with_a_stroke(&s, "third.fmap", &params, true);
    let unconfirmed = |body: &Value| {
        let prefix = fantasymapcraft_engine::session::UNCONFIRMED.split("{edits}").next().unwrap();
        body["notices"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|n| n.starts_with(prefix)).map(str::to_owned).collect::<Vec<_>>()
    };
    let (code, ran) = s.run(&["run", "brush.recovered", "--map-id", &id]);
    assert_eq!(code, 0, "{ran}");
    assert!(ran["result"]["strokes"].as_array().unwrap().is_empty(), "it committed: {ran}");
    let (code, written) = s.run(&["recover", "--map-id", &id, "--out", "third-recovered.fmap"]);
    assert_eq!(code, 0, "{written}");
    assert!(!unconfirmed(&ran).is_empty(), "run --map-id names the unconfirmed edit: {ran}");
    assert_eq!(unconfirmed(&ran), unconfirmed(&written), "as recover does");
    assert_eq!(ran["recovery"]["unconfirmed"], written["result"]["unconfirmed"]);
}

#[test]
fn labels_are_placed_and_edited_by_cli_and_mcp_command_ids() {
    let s = Scratch::new("labels");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "names.fmap"]).0, 0);
    let params = json!({"text":"Harrowmere","style":"names.default","anchor":{"point":[20,20]}});
    let (code, added) = s.run(&["run", "label.add", "--map", "names.fmap", "--params", &params.to_string()]);
    assert_eq!(code, 0, "{added}");
    let id = added["result"]["ids"]["object"].as_u64().unwrap();
    for (command, params) in [
        ("label.edit", json!({"id":id,"text":"Isles","overrides":{"size_scale":2}})),
        ("label.move", json!({"id":id,"anchor":{"curve":[[10,20],[20,18],[30,20]]}})),
        ("label.restyle", json!({"id":id,"style":"names.default"})),
    ] {
        let (code, result) = s.run(&["run", command, "--map", "names.fmap", "--params", &params.to_string()]);
        assert_eq!(code, 0, "{command}: {result}");
    }
    let mut mcp = Mcp::start(&s, &s.w(""), &s.w(""));
    assert!(!mcp.call("map-new", json!({"kind":"world"})).0);
    let (err, added) = mcp.call("label-add", params);
    assert!(!err, "{added}");
    let id = added["result"]["ids"]["object"].as_u64().unwrap();
    for (command, params) in [
        ("label-edit", json!({"id":id,"text":"Isles"})),
        ("label-move", json!({"id":id,"anchor":{"point":[30,30]}})),
        ("label-restyle", json!({"id":id,"style":"names.default"})),
    ] {
        let (err, result) = mcp.call(command, params);
        assert!(!err, "{command}: {result}");
    }
}

/// D166 J2: CLI and MCP World sessions use World Parchment's Colour look and symbols (no missing
/// colour or stand-in realm notices, matching the host export path byte for byte and differing from
/// the development look), while a City map is drawn in Market Town's.
#[test]
fn world_maps_use_world_parchment_in_cli_and_mcp_and_city_maps_market_town() {
    use fantasymapcraft_doc::MapKind;
    use fantasymapcraft_engine::{Authority, Caller, Session, looks};
    use fantasymapcraft_platform::authority::UserAuthority;
    use fantasymapcraft_tools::packs::{WORLD_PARCHMENT, development_packs, host_look, host_packs};

    let s = Scratch::new("parchment-host");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "world.fmap", "--seed", "7"]).0, 0);

    let steps = json!([
        { "tool": "land.fill_polygon", "params": { "rings": [[[-200, -200], [200, -200], [200, 200], [-200, 200]]] } },
        { "tool": "symbol.place", "params": { "slot": "terrain.mountain", "x": 30, "y": 30, "seed": 1 } },
        { "tool": "symbol.place", "params": { "item": "castle.2", "pack": WORLD_PARCHMENT, "x": -40, "y": 30 } },
        { "tool": "symbol.place", "params": { "item": "castle.1", "pack": WORLD_PARCHMENT, "x": -40, "y": -40 } },
        { "tool": "route.draw", "params": { "class": "road", "steps": [[-120, 0], [120, 0]] } },
        { "tool": "realm.draw", "params": { "name": "Valoria", "rings": [[[-120, -120], [120, -120], [120, 120], [-120, 120]]], "colour": "realm_1" } }
    ]);
    std::fs::write(s.w("steps.json"), serde_json::to_vec(&steps).unwrap()).unwrap();
    let (code, batched) = s.run(&["batch", "--map", "world.fmap", "--steps", "steps.json"]);
    assert_eq!(code, 0, "{batched}");

    let (code, exported) = s.run(&["export", "--map", "world.fmap", "--format", "png", "--out", "cli.png", "--size", "256"]);
    assert_eq!(code, 0, "{exported}");
    let notices: Vec<&str> = exported["notices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    assert!(!notices.iter().any(|n| n.contains("placeholder")), "no placeholder: {notices:?}");
    assert!(!notices.iter().any(|n| n.contains("stand-in") || n.contains("realm")), "realms take palette colours: {notices:?}");
    assert!(!notices.iter().any(|n| n.contains("no fill") || n.contains("no ink")), "no missing colour for Places: {notices:?}");
    let cli_png = std::fs::read(s.w("cli.png")).unwrap();
    assert_eq!(decode_png(&s.w("cli.png")).0, 256);

    // Compare against direct host-session export (the same path the editor uses) and development.
    let saved = std::fs::read(s.w("world.fmap")).unwrap();
    let export_with = |look: fantasymapcraft_pack::Look, packs: Vec<std::sync::Arc<fantasymapcraft_pack::Pack>>, name: &str| {
        let mut sess = Session::from_bundle(&saved, None, &fantasymapcraft_format::BundleLimits::default()).unwrap().with_look(look).with_packs(packs);
        let r = fantasymapcraft_tools::registry().unwrap();
        let authority = Authority::with_files(Caller::Cli, std::sync::Arc::new(UserAuthority));
        let out_path = s.w(name);
        r.invoke(
            &mut sess,
            "export.png",
            json!({ "out": out_path.to_str().unwrap(), "width": 256 }),
            &authority,
            &fantasymapcraft_derive::CancelToken::new(),
            &fantasymapcraft_derive::NoProgress,
        )
        .unwrap();
        std::fs::read(&out_path).unwrap()
    };
    let host_png = export_with(host_look(MapKind::World).unwrap(), host_packs().unwrap().into(), "host.png");
    assert_eq!(cli_png, host_png, "CLI PNG export matches host_packs/host_look export byte for byte");
    let dev_png = export_with(looks::development(MapKind::World).unwrap(), development_packs().unwrap().map(std::sync::Arc::new).into(), "dev.png");
    assert_ne!(cli_png, dev_png, "World Parchment export differs from the development look and symbols");

    // The same World map built and exported through the real MCP process matches byte for byte.
    let read_root = s.w("read");
    let write_root = s.w("write");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&write_root).unwrap();
    let mut mcp = Mcp::start(&s, &read_root, &write_root);
    let (err, made) = mcp.call("map-new", json!({ "kind": "world", "seed": 7 }));
    assert!(!err, "{made}");
    for step in steps.as_array().unwrap() {
        let cli_name = step["tool"].as_str().unwrap().replace(['.', '_'], "-");
        let (err, res) = mcp.call(&cli_name, step["params"].clone());
        assert!(!err, "{cli_name}: {res}");
    }
    let mcp_out = write_root.join("mcp.png");
    let (err, res) = mcp.call("export-png", json!({ "out": "mcp.png", "width": 256 }));
    assert!(!err, "{res}");
    let mcp_notices: Vec<&str> = res["notices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    assert!(
        !mcp_notices.iter().any(|n| n.contains("placeholder") || n.contains("stand-in") || n.contains("no fill") || n.contains("no ink")),
        "{mcp_notices:?}"
    );
    let mcp_png = std::fs::read(&mcp_out).unwrap();
    assert_eq!(mcp_png, cli_png, "MCP PNG export matches CLI PNG export byte for byte");
    let _ = mcp.child.kill();
    let _ = mcp.child.wait();

    // A City map in the CLI exports in Market Town's look, as any host draws it.
    assert_eq!(s.run(&["new", "--kind", "city", "--out", "city.fmap", "--seed", "7"]).0, 0);
    let (code, exported) = s.run(&["export", "--map", "city.fmap", "--format", "png", "--out", "city-cli.png", "--size", "128"]);
    assert_eq!(code, 0, "{exported}");
    let city_cli = std::fs::read(s.w("city-cli.png")).unwrap();
    let city_saved = std::fs::read(s.w("city.fmap")).unwrap();
    let mut city_sess = Session::from_bundle(&city_saved, None, &fantasymapcraft_format::BundleLimits::default())
        .unwrap()
        .with_look(host_look(MapKind::City).unwrap())
        .with_packs(host_packs().unwrap());
    let r = fantasymapcraft_tools::registry().unwrap();
    let authority = Authority::with_files(Caller::Cli, std::sync::Arc::new(UserAuthority));
    let city_ref = s.w("city-ref.png");
    r.invoke(
        &mut city_sess,
        "export.png",
        json!({ "out": city_ref.to_str().unwrap(), "width": 128 }),
        &authority,
        &fantasymapcraft_derive::CancelToken::new(),
        &fantasymapcraft_derive::NoProgress,
    )
    .unwrap();
    assert_eq!(city_cli, std::fs::read(&city_ref).unwrap(), "a City map is drawn in Market Town's look");
}

#[test]
fn titles_are_refused_through_cli_and_mcp_without_changing_the_map() {
    let s = Scratch::new("title-controls");
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let before = std::fs::read(s.w("map.fmap")).unwrap();
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    for title in ["a\nb", "a\u{202e}b", "\u{2028}Old", "Old\u{2029}"] {
        let (code, body) = s.run(&["new", "--kind", "world", "--out", "bad.fmap", "--title", title]);
        assert_eq!(code, 1, "{body}");
        assert!(body.to_string().contains("title"), "{body}");
        assert!(!s.w("bad.fmap").exists());
        let params = json!({"kind":"world","title":title}).to_string();
        let (code, body) = s.run(&["run", "map-new", "--params", &params]);
        assert_eq!(code, 1, "{body}");
        assert!(body.to_string().contains("title"), "{body}");
        let (err, body) = agent.call("map-new", json!({"kind":"world","title":title}));
        assert!(err && body.to_string().contains("title"), "{body}");
    }
    let (err, body) = agent.call("map-new", json!({"kind":"world","title":"Old"}));
    assert!(!err, "{body}");
    let (_, original) = agent.call("map-describe", json!({}));
    for title in ["a\nb", "a\u{202e}b", "\u{2028}Old", "Old\u{2029}"] {
        let params = json!({"title":title}).to_string();
        for tool in ["map.set_title", "map-set-title"] {
            let (code, body) = s.run(&["run", tool, "--map", "map.fmap", "--params", &params]);
            assert_eq!(code, 1, "{body}");
            assert!(body.to_string().contains("title"), "{body}");
            assert_eq!(std::fs::read(s.w("map.fmap")).unwrap(), before);
        }
        std::fs::write(s.w("steps.json"), json!([{"tool":"map.set_title","params":{"title":title}}]).to_string()).unwrap();
        let (code, body) = s.run(&["batch", "--map", "map.fmap", "--steps", "steps.json"]);
        assert_eq!(code, 1, "{body}");
        assert!(body.to_string().contains("title"), "{body}");
        assert_eq!(std::fs::read(s.w("map.fmap")).unwrap(), before);
        let (err, body) = agent.call("map-set-title", json!({"title":title}));
        assert!(err && body.to_string().contains("title"), "{body}");
        let (err, after) = agent.call("map-describe", json!({}));
        assert!(!err, "{after}");
        assert_eq!(after["result"], original["result"]);
    }
}

/// R5 CO2a a4: outline to land past `tools::land::MAX_TIPPED_VERTICES` stores smooth land and the
/// CLI's and MCP's results say so; an island below it gets the `shores` pack's tips through both.
#[test]
fn a_coast_too_long_for_shore_tips_is_stored_smooth_and_the_cli_and_mcp_say_so() {
    let s = Scratch::new("tips");
    let notice = "Coast too long for shore tips; drawn smooth.";
    let long = json!({ "sketch": [[-400, -400], [400, -400], [400, 400], [-400, 400]], "band": 2, "detail": 8, "rockiness": 1, "seed": 5 });
    let island = json!({ "sketch": [[-300, -200], [260, -190], [150, 240], [-310, 60]], "band": 12, "rockiness": 0.5, "seed": 21 });
    let said = |body: &Value| body["notices"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|n| n == notice);
    let check = |long: &Value, short: &Value| {
        assert!(long["result"]["land"]["vertices"].as_u64().unwrap() as usize > fantasymapcraft_tools::land::MAX_TIPPED_VERTICES, "{}", long["result"]["land"]);
        assert!(long["result"]["tips"].is_null() && said(long), "smooth, and said: {}", long["notices"]);
        assert!(short["result"]["tips"]["runs"].as_u64().unwrap() > 1 && !said(short), "tipped, nothing said: {short}");
    };
    // The CLI, and the land it stored.
    assert_eq!(s.run(&["new", "--kind", "world", "--out", "map.fmap"]).0, 0);
    let (code, cli_long) = s.run(&["run", "land.outline", "--map", "map.fmap", "--params", &long.to_string()]);
    assert_eq!(code, 0, "{cli_long}");
    let (code, cli_short) = s.run(&["run", "land.outline", "--map", "map.fmap", "--params", &island.to_string()]);
    assert_eq!(code, 0, "{cli_short}");
    check(&cli_long, &cli_short);
    let bytes = std::fs::read(s.w("map.fmap")).unwrap();
    let session = fantasymapcraft_engine::Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    let tips = |id: u64| {
        let o = session.map().unwrap().object(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()).unwrap();
        let fantasymapcraft_doc::Payload::Painted { painted, .. } = o.payload() else { panic!("not land") };
        painted.entries.iter().find_map(|e| match &**e {
            fantasymapcraft_brush_model::EntryContent::Polygon(p) => Some(p.tips.is_some()),
            _ => None,
        })
    };
    assert_eq!(tips(cli_long["result"]["object"].as_u64().unwrap()), Some(false), "the long coast is stored smooth");
    assert_eq!(tips(cli_short["result"]["object"].as_u64().unwrap()), Some(true), "the island is stored tipped");
    // MCP.
    let mut agent = Mcp::start(&s, &s.w(""), &s.w(""));
    assert!(!agent.call("map-new", json!({ "kind": "world" })).0);
    let (err, mcp_long) = agent.call("land-outline", long);
    assert!(!err, "{mcp_long}");
    let (err, mcp_short) = agent.call("land-outline", island);
    assert!(!err, "{mcp_short}");
    check(&mcp_long, &mcp_short);
    let _ = agent.child.kill();
    let _ = agent.child.wait();
}

/// The command line says what the Help menu says: the version, the project's page and what the licences come to; all of the texts when asked.
#[test]
fn licences_says_what_the_program_is_under() {
    use fantasymapcraft_platform::about;
    let s = Scratch::new("licences");
    let (code, body) = s.run(&["licences"]);
    assert_eq!((code, body["project"].as_str(), body["manual"].as_str()), (0, Some(about::PROJECT), Some(about::MANUAL)));
    assert!(body["texts"].is_null());
    let said = |args: &[&str]| String::from_utf8(s.cli().args(args).output().unwrap().stdout).unwrap();
    let version = said(&["--version"]);
    assert_eq!(version.trim(), format!("fantasymapcraft-cli {}", body["version"].as_str().unwrap()));
    let (short, all) = (said(&["licences"]), said(&["licences", "--all"]));
    for paragraph in about::IN_SHORT {
        assert!(short.contains(paragraph) && all.contains(paragraph), "{paragraph}");
    }
    let notices = about::notices().unwrap();
    assert!(all.contains(&notices) && all.contains(about::MIT) && all.contains(about::APACHE) && !short.contains(&notices));
}

/// The files a person added, as bytes, by name.
fn added_files(s: &Scratch) -> Vec<(String, Vec<u8>)> {
    let folder = s.0.join("data").join("packs");
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "fmpack"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()))
        .collect();
    files.sort();
    files
}

/// A pack from its file onto a map and off the computer again, by commands alone: added, looked at, taken from, not shown, removed while a map uses it, which
/// then says what it lacks and is the same file, and added again.
#[test]
fn a_person_adds_a_pack_uses_it_and_takes_it_away() {
    use fantasymapcraft_testkit::test_pack::{ID, NAME, file};
    let s = Scratch::new("pack");
    let (one, two) = (file(1).unwrap().0, file(2).unwrap().0);
    std::fs::write(s.w("one.fmpack"), &one).unwrap();
    std::fs::write(s.w("two.fmpack"), &two).unwrap();
    let ok = |args: &[&str]| {
        let (code, body) = s.run(args);
        assert_eq!(code, 0, "{args:?}: {body}");
        body
    };
    let refused = |args: &[&str]| {
        let (code, body) = s.run(args);
        assert_eq!(code, 1, "{args:?}: {body}");
        body["error"].as_str().unwrap().to_owned()
    };
    assert_eq!(ok(&["pack", "show", "one.fmpack"])["result"]["here"], false);
    assert!(added_files(&s).is_empty(), "looking adds nothing");
    let added = ok(&["pack", "add", "one.fmpack"]);
    assert!(added["result"]["id"] == ID && added["result"]["name"] == NAME, "{added}");
    assert!(added_files(&s).len() == 1 && added_files(&s)[0].1 == one, "the very file");

    let place = json!({"slot":"terrain.dune","pack":ID,"x":0,"y":0,"seed":1}).to_string();
    ok(&["new", "--kind", "world", "--out", "a.fmap"]);
    ok(&["run", "land.fill_polygon", "--map", "a.fmap", "--params", r#"{"rings":[[[-99,-99],[99,-99],[99,99],[-99,99]]]}"#]);
    // The draft's programs before the names of packs do not read them.
    ok(&["run", "symbol.place", "--map", "a.fmap", "--replace-older", "--params", &place]);
    let picture = |to: &str| {
        let body = ok(&["render", "--map", "a.fmap", "--out", to, "--region", "-10,-10,20,20", "--px", "200"]);
        (std::fs::read(s.w(to)).unwrap(), body["notices"].to_string())
    };
    let (whole, said) = picture("whole.png");
    assert!(!said.contains(ID), "{said}");

    // Not shown: in no list, and drawn all the same.
    let kinds = || ok(&["run", "symbol.list", "--map", "a.fmap", "--params", r#"{"picture":false}"#])["result"].to_string();
    assert!(kinds().contains("terrain.dune"));
    ok(&["pack", "off", ID]);
    assert!(!kinds().contains("terrain.dune") && picture("off.png").0 == whole);
    ok(&["pack", "on", ID]);
    assert!(refused(&["pack", "remove", "world-parchment"]).contains("cannot be removed"));

    // Gone: the map keeps what it names, and says what it lacks by the name the pack had.
    let map = file_hash(&s, "a.fmap");
    ok(&["pack", "remove", ID]);
    assert!(added_files(&s).is_empty());
    let (boxes, said) = picture("boxes.png");
    assert!(boxes != whole && said.contains(ID) && said.contains(NAME), "{said}");
    // Another version: only with the word that it may.
    assert!(!ok(&["pack", "add", "two.fmpack"]).is_null() && picture("two.png").0 == boxes);
    ok(&["pack", "add", "two.fmpack", "--same-pack"]);
    assert!(picture("stood.png").0 != boxes);
    ok(&["pack", "add", "one.fmpack"]);
    assert!(picture("again.png").0 == whole && file_hash(&s, "a.fmap") == map);
    let listed = ok(&["pack", "list"]);
    let versions =
        |l: &Value| l["result"]["added"].as_array().unwrap().iter().map(|p| (p["version"].as_u64().unwrap(), p["stands_in"] == true)).collect::<Vec<_>>();
    assert_eq!(versions(&listed), [(1, false), (2, true)]);
    assert!(refused(&["pack", "remove", ID]).contains("--version"), "which of the two");
    ok(&["pack", "remove", ID, "--version", "2"]);

    std::fs::write(s.w("bad.fmpack"), &one[..one.len() / 2]).unwrap();
    let bad = refused(&["pack", "add", "bad.fmpack"]);
    assert!(bad.contains("not a FantasyMapCraft package") && bad.contains("pack make"));
    assert_eq!(s.run(&["pack"]).0, 2);
    assert_eq!(s.run(&["pack", "eat", "one.fmpack"]).0, 2);
    assert_eq!(added_files(&s).len(), 1);
}

/// An agent brings a pack for its session from where it may read, and never sees or changes the person's, but where the person lends them.
#[test]
fn an_agents_pack_is_for_its_session_and_the_persons_stay_theirs() {
    use fantasymapcraft_testkit::test_pack::{ID, file};
    let s = Scratch::new("agent-pack");
    let (read, write) = (s.0.join("read"), s.0.join("write"));
    std::fs::create_dir_all(&read).unwrap();
    std::fs::create_dir_all(&write).unwrap();
    std::fs::write(read.join("two.fmpack"), file(2).unwrap().0).unwrap();
    std::fs::write(s.w("one.fmpack"), file(1).unwrap().0).unwrap();
    assert_eq!(s.run(&["pack", "add", "one.fmpack"]).0, 0);
    let theirs = added_files(&s);
    let has = |agent: &mut Mcp| {
        agent.call("map-new", json!({"kind":"world"}));
        agent.call("symbol-list", json!({"picture":false})).1["result"]["packs"].to_string().contains(ID)
    };
    let mut agent = Mcp::start(&s, &read, &write);
    assert!(!has(&mut agent), "the person's packs are not an agent's");
    let outside = agent.request("tools/call", json!({"name":"pack-load","arguments":{"path":s.w("one.fmpack")}}));
    assert_eq!(outside["result"]["isError"], true, "{outside}");
    let (_, loaded) = agent.call("pack-load", json!({"path":read.join("two.fmpack")}));
    assert!(loaded["result"]["id"] == ID && loaded["result"]["version"] == 2, "{loaded}");
    let (_, placed) = agent.call("symbol-place", json!({"slot":"terrain.dune","pack":ID,"x":0,"y":0}));
    assert_eq!(placed["result"]["placed"]["pack"], ID, "{placed}");
    drop(agent);
    assert_eq!(added_files(&s), theirs);

    let mut c = s.cli();
    c.args(["mcp", "--headless", "--packs", "mine", "--automation-read-root"]).arg(&read).arg("--automation-write-root").arg(&write);
    assert!(has(&mut Mcp::spawn(c)), "lent by the person who started it");
    assert_eq!(added_files(&s), theirs);
}

#[test]
fn a_maker_packages_a_folder_without_overwriting_a_file() {
    let s = Scratch::new("pack-make");
    let folder = s.w("source");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("pack.toml"), "format = 3\nauthors = [\"FantasyMapCraft contributors\"]\nmade = \"code\"\nid = \"community.empty\"\nversion = 1\nname = \"Empty\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\n").unwrap();
    // What a system leaves in a folder is no matter.
    std::fs::write(folder.join(".DS_Store"), "x").unwrap();
    let (code, body) = s.run(&["pack", "make", "source", "--out", "made.fmpack"]);
    assert_eq!(code, 0, "{body}");
    let bytes = std::fs::read(s.w("made.fmpack")).unwrap();
    fantasymapcraft_format::fmpack::read(&bytes, &Default::default(), &mut || true).unwrap();
    let (code, body) = s.run(&["pack", "make", "source", "--out", "made.fmpack"]);
    assert_eq!(code, 1);
    assert!(body.to_string().contains("made.fmpack is there already"), "{body}");
    assert_eq!(std::fs::read(s.w("made.fmpack")).unwrap(), bytes);
    std::fs::write(folder.join("pack.toml"), "name = [\n").unwrap();
    // A drawing that would be left out for its name is not left out unsaid.
    #[cfg(unix)]
    {
        std::fs::create_dir_all(folder.join("symbols")).unwrap();
        std::fs::write(folder.join("symbols/dune.toml "), "x").unwrap();
        let (code, body) = s.run(&["pack", "make", "source", "--out", "bad.fmpack"]);
        assert_eq!(code, 1, "{body}");
        assert!(body.to_string().contains("symbols/dune.toml"), "{body}");
        std::fs::remove_dir_all(folder.join("symbols")).unwrap();
    }
    let (code, body) = s.run(&["pack", "make", "source", "--out", "bad.fmpack"]);
    assert_eq!(code, 1, "{body}");
    assert!(body.to_string().contains("pack.toml") && body.to_string().contains("line"), "{body}");
    assert!(!s.w("bad.fmpack").exists());
}

#[test]
fn packages_with_the_same_version_are_chosen_by_their_sum() {
    let s = Scratch::new("pack-sums");
    let folder = s.w("source");
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = "format = 3\nid = \"community.empty\"\nversion = 1\nname = \"Empty\"\nlicence = \"CC0-1.0\"\nmodes = [\"world\"]\nauthors = [\"FantasyMapCraft contributors\"]\nmade = \"code\"\n";
    for (name, note) in [("one.fmpack", "first"), ("two.fmpack", "second")] {
        std::fs::write(folder.join("pack.toml"), format!("{manifest}note = \"{note}\"\n")).unwrap();
        let (code, body) = s.run(&["pack", "make", "source", "--out", name]);
        assert_eq!(code, 0, "{body}");
    }
    assert_eq!(s.run(&["pack", "add", "one.fmpack"]).0, 0);
    let (code, body) = s.run(&["pack", "add", "two.fmpack"]);
    assert_eq!(code, 1, "{body}");
    assert!(body.to_string().contains("different contents"), "{body}");
    assert_eq!(s.run(&["pack", "list"]).1["result"]["added"].as_array().unwrap().len(), 1);
    assert_eq!(s.run(&["pack", "add", "two.fmpack", "--same-version"]).0, 0);
    let listed = s.run(&["pack", "list"]).1;
    let sum = listed["result"]["added"][0]["content_hash"].as_str().unwrap();
    let (code, body) = s.run(&["pack", "remove", "community.empty", "--version", "1"]);
    assert_eq!(code, 1);
    assert!(body.to_string().contains(sum) && body.to_string().contains("--hash"), "{body}");
    assert_eq!(s.run(&["pack", "remove", "community.empty", "--hash", sum]).0, 0);
    assert_eq!(s.run(&["pack", "list"]).1["result"]["added"].as_array().unwrap().len(), 1);
}
