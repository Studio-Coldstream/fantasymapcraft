//! R6's exit check, the agent's half: a market town of about 300 houses made through MCP alone, as an agent would, from
//! a blank City map. It starts `fantasymapcraft-cli mcp --headless` with the folder given as its read and write root,
//! calls its tools one by one (the calls are below, in order), writes every call and its answer to `transcript.jsonl` in
//! that folder (a new file, never through a link; the folder's path written `<root>`), prints one line a call, and exports
//! the town to `agent-town.png` there. It stops at an error of the protocol as at a refusal.
//!
//! ```text
//! cargo build --profile release-checked -p fantasymapcraft-cli --bins --examples
//! mkdir -p /tmp/town && target/release-checked/examples/agent_town /tmp/town
//! ```
//!
//! The server is the `fantasymapcraft-cli` beside the examples folder (`--cli PATH` names another). The town: a round
//! market square; six main streets out of it, one across a river on a bridge; a ring of streets and alleys between them;
//! a wall round the old town, with gates where the streets pass; a quay with two piers; fields outside; one quarter that
//! fills the walled town; rows of houses along the streets outside the wall; the landmarks a town of its size has; names
//! along the streets, the river's and the square's; a numbered key, a frame and a scale bar. It stops at the first call
//! refused.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitCode, Stdio};
use std::time::Instant;

use serde_json::{Value, json};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("agent_town: {e}");
            ExitCode::FAILURE
        }
    }
}

/// An MCP client over the server's standard input and output.
struct Agent {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
    transcript: std::fs::File,
    calls: usize,
    /// The root as the server and the calls may name it, raw and JSON-escaped: the transcript says
    /// `<root>` instead, so no one's folders are in it.
    root: (String, String),
}

impl Agent {
    fn start(cli: &Path, root: &Path) -> Result<Agent, String> {
        let mut child = Command::new(cli)
            .args(["mcp", "--headless", "--automation-read-root"])
            .arg(root)
            .arg("--automation-write-root")
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", cli.display()))?;
        let input = child.stdin.take().ok_or("no standard input")?;
        let output = BufReader::new(child.stdout.take().ok_or("no standard output")?);
        let transcript = new_file(&root.join("transcript.jsonl"))?;
        // The root as it stands in a string, and as JSON text inside a string writes it (its
        // escapes, without exactly its two outer quotes).
        let raw = root.display().to_string();
        let written = serde_json::to_string(&raw).map_err(|e| e.to_string())?;
        let escaped = written.get(1..written.len().saturating_sub(1)).unwrap_or_default().to_owned();
        let root = (raw, escaped);
        let mut agent = Agent { child, input, output, next: 1, transcript, calls: 0, root };
        let init = agent.request("initialize", json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"agent_town","version":"1"}}))?;
        if let Some(e) = init.get("error") {
            agent.log(&json!({"initialize": e}))?;
            return Err(format!("the server refused to start: {e}"));
        }
        agent.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        agent.log(&json!({"initialize": init["result"]["instructions"]}))?;
        Ok(agent)
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        writeln!(self.input, "{v}").and_then(|()| self.input.flush()).map_err(|e| e.to_string())
    }

    fn log(&mut self, v: &Value) -> Result<(), String> {
        let line = scrub(v, &self.root).to_string();
        writeln!(self.transcript, "{line}").map_err(|e| e.to_string())
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        loop {
            let mut line = String::new();
            if self.output.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                return Err(format!("the server closed before answering {method}"));
            }
            let msg: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            if msg["id"] == id {
                return Ok(msg);
            }
        }
    }

    /// One tool call: its answer's body, or the refusal as an error. Logged either way.
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let t = Instant::now();
        let reply = self.request("tools/call", json!({"name":tool,"arguments":args}))?;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        self.calls += 1;
        // An error of the protocol, not a refusal of the tool: no answer at all.
        if let Some(e) = reply.get("error") {
            self.log(&json!({"call":self.calls,"tool":tool,"arguments":args,"error":e,"ms":ms.round()}))?;
            println!("{:3} {tool:24} {:>7.0} ms ERROR {e}", self.calls, ms);
            return Err(format!("{tool} failed: {e}"));
        }
        let result = &reply["result"];
        let text = result["content"].as_array().and_then(|c| c.iter().find(|c| c["type"] == "text")).and_then(|c| c["text"].as_str()).unwrap_or("");
        let body: Value = serde_json::from_str(text).unwrap_or_else(|_| json!(text));
        let refused = result["isError"] == true;
        self.log(&json!({"call":self.calls,"tool":tool,"arguments":args,"refused":refused,"ms":ms.round(),"answer":body}))?;
        let said = body["notices"].as_array().map(|n| n.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | ")).unwrap_or_default();
        println!("{:3} {tool:24} {:>7.0} ms {}{}", self.calls, ms, if refused { "REFUSED " } else { "" }, short(&body, &said));
        if refused { Err(format!("{tool} was refused: {body}")) } else { Ok(body) }
    }

    /// The id a drawing call made.
    fn made(&mut self, tool: &str, args: Value) -> Result<u64, String> {
        let body = self.call(tool, args)?;
        let r = &body["result"];
        r["ids"]["object"]
            .as_u64()
            .or_else(|| r["object"].as_u64())
            .or_else(|| r["wall"].as_u64())
            .or_else(|| r["quarter"].as_u64())
            .ok_or(format!("{tool} gave no id: {body}"))
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A new file at `path`, in place of a file there; refused where something else is there, a link above all, so nothing
/// is written outside the folder through one.
fn new_file(path: &Path) -> Result<std::fs::File, String> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_file() => std::fs::remove_file(path).map_err(|e| e.to_string())?,
        Ok(_) => return Err(format!("{} is there and is not a file", path.display())),
        Err(_) => {}
    }
    // Never through a link: one made since is refused too.
    std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A line's worth of what an answer says.
fn short(body: &Value, said: &str) -> String {
    let r = &body["result"];
    let mut out = String::new();
    for key in ["houses", "created", "kept", "removed", "placed", "numbered", "total", "gates", "towers", "named", "not_placed", "error"] {
        if let Some(v) = r.get(key).or_else(|| body.get(key)) {
            out.push_str(&format!("{key}={} ", compact(v)));
        }
    }
    if let Some(a) = body["adapted"].as_array().or_else(|| r["adapted"].as_array()) {
        out.push_str(&format!("adapted={} ", a.len()));
    }
    if !said.is_empty() {
        out.push_str(&format!("[{said}]"));
    }
    out.chars().take(220).collect()
}

fn compact(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 60 { format!("{}…", &s[..s.char_indices().nth(57).map_or(s.len(), |(i, _)| i)]) } else { s }
}

/// The point `r` map units from `c` at `deg` degrees (0 east, 90 south: the map's y runs down).
fn at(c: [f64; 2], deg: f64, r: f64) -> [f64; 2] {
    let a = deg.to_radians();
    [(c[0] + r * a.cos()).round(), (c[1] + r * a.sin()).round()]
}

/// A ring of `n` points `r` from `c`, the first at `from` degrees.
fn ring(c: [f64; 2], r: f64, n: usize, from: f64) -> Vec<[f64; 2]> {
    (0..n).map(|i| at(c, from + 360.0 * i as f64 / n as f64, r)).collect()
}

/// A line of points, in map units.
type Points = Vec<[f64; 2]>;

/// The river's middle, west to east, and its banks `half` either side (north first).
fn river(half: f64) -> (Points, Points, Points) {
    let middle = vec![[-1500.0, 250.0], [-900.0, 215.0], [-450.0, 225.0], [0.0, 262.0], [450.0, 300.0], [900.0, 285.0], [1500.0, 250.0]];
    let north = middle.iter().map(|p| [p[0], p[1] - half]).collect();
    let south = middle.iter().map(|p| [p[0], p[1] + half]).collect();
    (middle, north, south)
}

/// The middle's height at `x`, between its points (the drawn bank is a smooth curve through them, close to this).
fn middle_at(middle: &[[f64; 2]], x: f64) -> f64 {
    for w in middle.windows(2) {
        if x >= w[0][0] && x <= w[1][0] {
            let t = (x - w[0][0]) / (w[1][0] - w[0][0]);
            return w[0][1] + t * (w[1][1] - w[0][1]);
        }
    }
    middle[0][1]
}

fn rect(c: [f64; 2], w: f64, h: f64, turn: f64) -> Vec<[f64; 2]> {
    let (s, k) = turn.to_radians().sin_cos();
    [[-w, -h], [w, -h], [w, h], [-w, h]].iter().map(|[x, y]| [(c[0] + x * k - y * s).round(), (c[1] + x * s + y * k).round()]).collect()
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut root: Option<PathBuf> = None;
    let mut cli: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--cli" {
            cli = args.get(i + 1).map(PathBuf::from);
            i += 2;
        } else {
            root = Some(PathBuf::from(&args[i]));
            i += 1;
        }
    }
    let root = root.ok_or("give the folder to work in (it must exist)")?.canonicalize().map_err(|e| e.to_string())?;
    let cli = match cli {
        Some(c) => c,
        None => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            exe.parent().and_then(Path::parent).map(|d| d.join("fantasymapcraft-cli")).ok_or("no folder above the example")?
        }
    };
    let started = Instant::now();
    let mut a = Agent::start(&cli, &root)?;

    // A blank City map lying as A4 paper does: 2,048 map units (1 km) across.
    a.call("map-new", json!({"kind":"city","seed":2026,"title":"Hollin Ford","shape":"a4"}))?;
    a.call("look-list", json!({}))?;

    // The river first, so the streets that cross it get bridges.
    let (middle, north, south) = river(30.0);
    let mut banks = north.clone();
    banks.extend(south.iter().rev());
    a.call("surface-draw", json!({"kind":"water","outline":banks,"curve":"smooth","name":"River Wend"}))?;

    // The market square, round, and six main streets out of it.
    let c = [0.0, -90.0];
    a.call("surface-draw", json!({"kind":"square","outline":ring(c, 58.0, 16, 0.0),"curve":"smooth","name":"Market Square"}))?;
    let mains: [(f64, f64, &str); 6] = [
        (-90.0, 640.0, "North Street"),
        (-38.0, 560.0, "Abbey Row"),
        (8.0, 1000.0, "High Street"),
        (93.0, 830.0, "Bridge Street"),
        (143.0, 330.0, "Mill Lane"),
        (196.0, 1000.0, "Westgate"),
    ];
    let mut streets = Vec::new();
    for (k, &(deg, length, name)) in mains.iter().enumerate() {
        let bend = if k % 2 == 0 { 4.0 } else { -4.0 };
        let mut steps = vec![at(c, deg, 50.0), at(c, deg + bend, 180.0), at(c, deg - bend / 2.0, 330.0)];
        if length > 400.0 {
            steps.push(at(c, deg + bend, length));
        }
        let id = a.made("route-draw", json!({"class":"main_street","curve":"smooth","steps":steps,"name":name}))?;
        streets.push((id, deg, length, name));
    }

    // A ring of streets between them, and an alley out of each piece of it towards the wall.
    let degs: Vec<f64> = mains.iter().map(|m| m.0).collect();
    for k in 0..degs.len() {
        let (from, to) = (degs[k], if k + 1 < degs.len() { degs[k + 1] } else { degs[0] + 360.0 });
        let bend = if k % 2 == 0 { 4.0 } else { -4.0 };
        let mid = (from + to) / 2.0;
        let steps = vec![at(c, from + bend, 180.0), at(c, mid, 186.0), at(c, to + if (k + 1) % 2 == 0 { 4.0 } else { -4.0 }, 180.0)];
        a.made("route-draw", json!({"class":"street","curve":"smooth","steps":steps}))?;
        if to - from > 60.0 {
            a.made("route-draw", json!({"class":"alley","curve":"straight","steps":[at(c, mid, 186.0), at(c, mid + 3.0, 285.0)]}))?;
        }
    }

    // The wall round the old town: an octagon, closed, with its gates where the main streets pass.
    let wall = ring(c, 300.0, 8, 22.5);
    a.call("walls-draw", json!({"steps":wall,"closed":true,"name":"Town wall"}))?;

    // A quay on the north bank east of the bridge, and two piers out from it.
    let quay_x = [70.0, 340.0];
    let mut quay: Vec<[f64; 2]> = Vec::new();
    for x in [quay_x[0], 160.0, 250.0, quay_x[1]] {
        quay.push([x, (middle_at(&middle, x) - 30.0 + 8.0).round()]);
    }
    for x in [quay_x[1], 250.0, 160.0, quay_x[0]] {
        quay.push([x, (middle_at(&middle, x) - 30.0 - 22.0).round()]);
    }
    a.call("surface-draw", json!({"kind":"quay","outline":quay,"name":"Quay"}))?;
    for x in [150.0, 270.0] {
        let bank = middle_at(&middle, x) - 30.0;
        a.call("surface-pier", json!({"steps":[[x, (bank - 10.0).round()], [x + 6.0, (bank + 26.0).round()]],"width":5,"head":14}))?;
    }

    // Fields outside the wall.
    for (centre, turn) in [([-560.0, -420.0], 12.0), ([520.0, -440.0], -8.0), ([-620.0, 480.0], 5.0), ([560.0, 520.0], -15.0), ([-300.0, -560.0], 30.0)] {
        a.call("surface-draw", json!({"kind":"field","outline":rect(centre, 120.0, 70.0, turn)}))?;
    }

    // The old town fills itself; the streets outside the wall get rows of their own.
    // Close rows, as an old town's are: full, house against house with an alley now and then, and few front yards. Inside
    // the wall a new quarter is terraced unless told otherwise (D262), so that is left to the default.
    let close = json!({"density":1.0,"gap":[0.0, 1.5],"yards":0.05,"variety":0.5});
    let mut quarter = json!({"outline":ring(c, 296.0, 8, 22.5),"name":"Old Town","seed":7,"backs":0.7});
    quarter.as_object_mut().into_iter().for_each(|q| q.extend(close.as_object().cloned().unwrap_or_default()));
    a.call("houses-quarter", quarter)?;
    for &(id, deg, length, _) in &streets {
        if length > 400.0 {
            let (from, to) = (at(c, deg, 345.0), at(c, deg, length));
            a.call("houses-row", json!({"street":id,"between":[from, to],"density":0.8,"gap":[0.0, 4.0],"seed":id}))?;
        }
    }

    // The church, the hall and the market cross a town of this size has.
    a.call("houses-landmarks-preview", json!({}))?;
    a.call("houses-landmarks", json!({}))?;

    // Names: the streets', the river's, the square's and the quarter's; the town's at the top.
    for &(id, deg, _, name) in &streets {
        a.call("label-add", json!({"text":name,"style":"names.small","anchor":{"along":{"id":id,"near":at(c, deg, 240.0)}}}))?;
    }
    let reach: Vec<[f64; 2]> = [-820.0, -640.0, -460.0, -280.0].iter().map(|&x| [x, middle_at(&middle, x)]).collect();
    a.call("label-add", json!({"text":"River Wend","style":"names.water","anchor":{"curve":reach}}))?;
    a.call("label-add", json!({"text":"Old Market","style":"names.small","anchor":{"point":[c[0], c[1] + 75.0]},"align":"centre"}))?;
    a.call("label-add", json!({"text":"Riverside","style":"names.region","anchor":{"point":[-420.0, 340.0]},"align":"centre"}))?;
    a.call("label-add", json!({"text":"Hollin Ford","style":"names.region","anchor":{"point":[0.0, -640.0]},"align":"centre","overrides":{"size_scale":2.5}}))?;

    // A key of the town's places, a frame and a scale bar.
    a.call("finish-place-key", json!({"title":"Key"}))?;
    a.call("finish-frame", json!({"style":"double"}))?;
    a.call("finish-scale-bar", json!({}))?;

    // What it holds, and the picture.
    let described = a.call("map-describe", json!({}))?;
    let layers = described["result"]["layers"].as_array().cloned().unwrap_or_default();
    for l in &layers {
        let n: u64 = l["nodes"].as_array().map(|ns| ns.iter().filter_map(|n| n["objects"].as_u64()).sum()).unwrap_or(0);
        println!("    {:16} {n} objects", l["id"].as_str().unwrap_or(""));
    }
    a.call("export-png", json!({"out":"agent-town.png","width":3000}))?;
    a.call("export-png", json!({"out":"agent-town-middle.png","width":3000,"area":{"x0":-420.0,"y0":-430.0,"x1":480.0,"y1":330.0}}))?;
    println!("{} calls in {:.1} s; the transcript is {}", a.calls, started.elapsed().as_secs_f64(), root.join("transcript.jsonl").display());
    Ok(())
}

/// `v` with the root replaced by `<root>` in every string, before it is written: the raw root, and
/// the root as JSON text held in a string (a tool's answer) escapes it.
fn scrub(v: &Value, root: &(String, String)) -> Value {
    match v {
        Value::String(s) => {
            let mut s = s.clone();
            for r in [&root.0, &root.1] {
                if !r.is_empty() {
                    s = s.replace(r.as_str(), "<root>");
                }
            }
            Value::String(s)
        }
        Value::Array(a) => Value::Array(a.iter().map(|v| scrub(v, root)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), scrub(v, root))).collect()),
        other => other.clone(),
    }
}
