//! Automation in the open editor (architecture §4.2, `mcp --connect`; R5 AU3).
//!
//! - [`Window`] is the editor's side: a listener on the loopback address only, whose token is in a
//!   file only the user can read (`craft-control`). A client first opens a **session** with its
//!   automation roots; every command it then asks for runs under a confined file authority made
//!   from those roots, never the editor's (AGENTS.md rule 18), and for the request it last named,
//!   which History groups. The commands themselves are handed to the editor as [`AgentCall`]s.
//! - [`connect`] is the CLI's side: an MCP server over stdio whose tools are the registry's, each
//!   call sent to the editor, and `request-begin`, which names what the person asked for.
//!
//! The two must be the same build, as far as the commands go: a client whose tools differ is
//! refused ([`fingerprint`]). An edit is sent once and never again: a lost connection after it was
//! sent is an error that says so, not a second edit.
//!
//! Not here: progress, and stopping a call under way (a client may wait for it or leave).

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use craft_control::auth::{App, bind_with_fallback, remove_token_file};
use craft_control::client::{Connection, Request};
use craft_control::server::{Hub, Protocol, Stop, Summary, new_token};
use craft_control::{ControlRequest, Effect};
use craft_mcp_server::{Tools, text_result};
use fantasymapcraft_base::io;
use fantasymapcraft_base::{Explain, Message, blake3};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_engine::{AgentCall, AgentClient, AgentRequest, Authority, Caller, Effects, Refusal, Registry, ToolError, ToolSpec};
use serde_json::{Value, json};

use crate::{MAX_LINE, Running, Serves, refusal_of, result_of, serve_tools, steps, tool_of};

/// Commands a client of the open editor does not get: the person chooses the map, and where it is saved.
pub const PERSONS_OWN: &[&str] = &["map.new", "map.save"];
/// The tool that names a request.
const BEGIN: &str = "request-begin";
/// The most clients at once: past it the one heard from longest ago gives way. One that was killed
/// never says it left, and one that lives opens its session again ([`Connected::ask`]).
const MAX_CLIENTS: usize = 16;
/// One allowance for all clients, including calls whose client has left. The call carries its
/// charge through the editor's waiting, job and settling queues until answered or dropped.
const MAX_OUTSTANDING: usize = 64;
const MAX_OUTSTANDING_BYTES: usize = 2 * MAX_LINE;
/// The longest name of a client and of a request, in characters.
const MAX_NAME: usize = 80;
const MAX_TITLE: usize = 160;
/// What the first edit of a client that named no request says.
const UNTITLED: &str = "No request is open, so this edit and those after it stand in History under your name and the time only. Call request-begin with what the person asked for (`title`) to give your next edits a name and a group of their own.";

/// The channel's token files and port: `data` is the app's private folder, where no automation
/// root reaches.
fn app(data: fn() -> Option<PathBuf>) -> App {
    App {
        name: "FantasyMapCraft",
        data_dir: data,
        env: |name| std::env::var_os(format!("FANTASYMAPCRAFT_{name}")),
        utc: |secs| format!("Unix time {secs}"),
        default_port: 27_483,
    }
}

/// What tells two builds' commands apart: every command's definition, hashed.
pub fn fingerprint(registry: &Registry) -> String {
    let mut hash = blake3::Hasher::new();
    for spec in registry.all() {
        hash.update(registry.descriptor(spec).to_string().as_bytes());
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// `text` on one line, without control characters, at most `max` characters; `or` when nothing
/// is left.
fn name_of(text: &Value, max: usize, or: &str) -> String {
    let clean: String = text.as_str().unwrap_or_default().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name: String = clean.trim().chars().take(max).collect();
    if name.is_empty() { or.to_owned() } else { name }
}

// ---- the editor's side -------------------------------------------------------------------------

/// Makes a client's confined file authority from its read and its write roots.
pub type Confine = Box<dyn Fn(&[PathBuf], &[PathBuf]) -> Result<Arc<dyn io::Authority>, String> + Send>;

/// How long a window that was closed keeps its connections for the answers to what it had handed on.
const LAST_ANSWERS: Duration = Duration::from_secs(30);
/// And after the last of them, for it to be written: nobody tells when it is.
const WRITTEN: Duration = Duration::from_millis(200);
const STOPPED: &str = "The person stopped automation before this began.";

/// What the window and its desk share about closing.
#[derive(Default)]
struct Gate {
    /// Nothing more is handed to the editor. Held while a call is handed on, so once it is set none follows.
    closed: RwLock<bool>,
    /// One for each call handed on and not answered yet, beside this one.
    unanswered: Arc<()>,
    outstanding: RwLock<Outstanding>,
}

#[derive(Default)]
struct Outstanding {
    calls: usize,
    bytes: usize,
}

struct Charge {
    gate: Arc<Gate>,
    bytes: usize,
}

impl Gate {
    fn charge(self: &Arc<Self>, bytes: usize) -> Option<Charge> {
        let mut held = self.outstanding.write().unwrap_or_else(PoisonError::into_inner);
        if held.calls >= MAX_OUTSTANDING || bytes > MAX_OUTSTANDING_BYTES.saturating_sub(held.bytes) {
            return None;
        }
        held.calls += 1;
        held.bytes += bytes;
        Some(Charge { gate: Arc::clone(self), bytes })
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        let mut held = self.gate.outstanding.write().unwrap_or_else(PoisonError::into_inner);
        held.calls -= 1;
        held.bytes -= self.bytes;
    }
}

/// Opens the editor to automation clients on this computer, until it is dropped: from then no call arrives any more, and what comes is refused and
/// told why; the calls that arrived can still be answered for a while, and then the connections end.
pub struct Window {
    stop: Option<Stop>,
    gate: Arc<Gate>,
    app: App,
    port: u16,
    token: String,
    clients: Arc<RwLock<Vec<AgentClient>>>,
}

impl Window {
    /// Listens, and hands what clients ask for to `calls`, waking the editor each time. The token
    /// and the port are left where [`connect`] finds them, under `data`.
    pub fn open(data: fn() -> Option<PathBuf>, confine: Confine, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(Window, Receiver<AgentCall>), String> {
        let registry = fantasymapcraft_tools::registry().map_err(|e| e.message().english())?;
        let app = app(data);
        let token = app.env_token().or_else(new_token).ok_or("no random token could be made")?;
        let listener = bind_with_fallback(app.default_port, craft_control::auth::PORT_TRIES).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let file = app.token_path(port).ok_or("the app has no data folder")?;
        app.write_token_file(&file, &token).map_err(|e| e.to_string())?;
        let (requests, asked) = channel::<ControlRequest>();
        let (calls, for_editor) = channel::<AgentCall>();
        let clients = Arc::new(RwLock::new(Vec::new()));
        // From here a drop closes and cleans up.
        let gate = Arc::new(Gate::default());
        let mut window = Window { stop: None, gate: Arc::clone(&gate), app, port, token: token.clone(), clients: Arc::clone(&clients) };
        let hub = Arc::new(Hub::new(Channel, || {}, MAX_LINE));
        window.stop = Some(hub.listen_stoppable(listener, token, requests, false).map_err(|e| e.to_string())?);
        app.write_current_port(port).map_err(|e| e.to_string())?;
        let desk = Desk { fingerprint: fingerprint(&registry), registry, confine, calls, gate, wake, clients, open: BTreeMap::new(), requests: 0, heard: 0 };
        // Ends when the listener and its connections are gone.
        std::thread::Builder::new().name("automation".into()).spawn(move || desk.run(&asked)).map_err(|e| e.to_string())?;
        Ok((window, for_editor))
    }

    /// The clients connected now.
    pub fn clients(&self) -> Vec<AgentClient> {
        self.clients.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        *self.gate.closed.write().unwrap_or_else(PoisonError::into_inner) = true;
        if let Some(file) = self.app.token_path(self.port) {
            remove_token_file(&file, &self.token);
        }
        self.app.remove_current_port(self.port, &self.token);
        let Some(stop) = self.stop.take() else { return };
        let gate = Arc::clone(&self.gate);
        let close = move || {
            let mut waited = Duration::ZERO;
            while Arc::strong_count(&gate.unanswered) > 1 && waited < LAST_ANSWERS {
                std::thread::sleep(WRITTEN);
                waited += WRITTEN;
            }
            std::thread::sleep(WRITTEN);
            stop.stop();
        };
        // Without a thread to wait on, the connections stay, and all that comes is refused.
        let _ = std::thread::Builder::new().name("automation ends".into()).spawn(close);
    }
}

/// What the channel's messages mean to `craft-control`.
struct Channel;

impl Protocol for Channel {
    fn summary(&self, method: &str, params: &Value) -> Summary {
        let tool = params.get("tool").and_then(Value::as_str).unwrap_or(method);
        let writes = params.get("writes_file").and_then(Value::as_bool) == Some(true);
        let what = format!("`{}`", tool.chars().take(64).collect::<String>());
        Summary { what, effect: if writes { Effect::WritesFile } else { Effect::Changes }, command: None, steps: None, long: writes }
    }
    fn document(&self) -> &'static str {
        "map"
    }
    fn change_event(&self) -> &'static str {
        "map.changed"
    }
    fn revision_method(&self) -> &'static str {
        "map.revision"
    }
    fn docs(&self) -> &'static str {
        "crates/mcp/README.md"
    }
    fn capabilities(&self) -> Value {
        json!({})
    }
}

/// One client: its files and the request its edits are for now.
struct Client {
    shown: AgentClient,
    files: Arc<dyn io::Authority>,
    request: Arc<AgentRequest>,
    /// Whether it named that request.
    named: bool,
    /// Whether it was told that it named none.
    told: Arc<AtomicBool>,
    /// When it last asked for something, counted in messages.
    heard: u64,
}

/// Answers the channel's messages and passes commands on to the editor.
struct Desk {
    registry: Registry,
    fingerprint: String,
    confine: Confine,
    calls: Sender<AgentCall>,
    gate: Arc<Gate>,
    wake: Arc<dyn Fn() + Send + Sync>,
    clients: Arc<RwLock<Vec<AgentClient>>>,
    open: BTreeMap<String, Client>,
    /// Requests begun, whoever's: the last one's id.
    requests: u64,
    /// Messages so far.
    heard: u64,
}

impl Desk {
    fn run(mut self, asked: &Receiver<ControlRequest>) {
        for r in asked {
            let ControlRequest { method, params, reply, .. } = r;
            self.heard = self.heard.saturating_add(1);
            if let Some(client) = params["session"].as_str().and_then(|s| self.open.get_mut(s)) {
                client.heard = self.heard;
            }
            match method.as_str() {
                "call" => self.call(&params, reply),
                "open" | "request" if self.closed() => {
                    let _ = reply.send(json!({ "ok": false, "error": STOPPED }));
                }
                _ => {
                    let said = match method.as_str() {
                        "open" => self.admit(&params),
                        "request" => Ok(self.begin(&params)),
                        "close" => Ok(self.close(&params)),
                        _ => Err(format!("unknown method {}", method.chars().take(64).collect::<String>())),
                    };
                    let _ = reply.send(said.map_or_else(|e| json!({ "ok": false, "error": e }), |v| json!({ "ok": true, "result": v })));
                }
            }
        }
        self.open.clear();
        self.tell();
    }

    fn closed(&self) -> bool {
        *self.gate.closed.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the editor show who is connected now.
    fn tell(&self) {
        *self.clients.write().unwrap_or_else(PoisonError::into_inner) = self.open.values().map(|c| c.shown.clone()).collect();
        (self.wake)();
    }

    fn request(&mut self, title: &Value, client: &str) -> Arc<AgentRequest> {
        self.requests = self.requests.saturating_add(1);
        Arc::new(AgentRequest { id: self.requests, title: name_of(title, MAX_TITLE, ""), client: client.to_owned() })
    }

    fn admit(&mut self, params: &Value) -> Result<Value, String> {
        if params["tools"].as_str() != Some(&self.fingerprint) {
            return Err("The open editor and this command line are different builds of FantasyMapCraft: use the two that came together.".into());
        }
        let roots = |key: &str| -> Vec<PathBuf> { params[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect() };
        let (reads, writes) = (roots("read_roots"), roots("write_roots"));
        if reads.is_empty() || writes.is_empty() {
            return Err("An automation client needs at least one read root and one write root.".into());
        }
        let files = (self.confine)(&reads, &writes)?;
        let io::AuthorityKind::Confined { read_roots, write_roots } = files.describe() else {
            return Err("The client's files could not be confined to its roots.".into());
        };
        let session = new_token().ok_or("no random session could be made")?;
        let name = name_of(&params["client"], MAX_NAME, "");
        let request = self.request(&params["request"], &name);
        if self.open.len() >= MAX_CLIENTS
            && let Some(quiet) = self.open.iter().min_by_key(|(_, c)| c.heard).map(|(s, _)| s.clone())
        {
            self.open.remove(&quiet);
        }
        let shown = AgentClient { name, read_roots, write_roots };
        self.open.insert(session.clone(), Client { shown, files, request, named: params["request"].is_string(), told: Arc::default(), heard: self.heard });
        self.tell();
        Ok(json!({ "session": session }))
    }

    fn begin(&mut self, params: &Value) -> Value {
        let name = self.open.get(params["session"].as_str().unwrap_or_default()).map(|c| c.shown.name.clone()).unwrap_or_default();
        let request = self.request(&params["title"], &name);
        match self.open.get_mut(params["session"].as_str().unwrap_or_default()) {
            Some(client) => {
                client.request = request;
                client.named = true;
                json!({ "title": client.request.title })
            }
            None => unknown_session(),
        }
    }

    fn close(&mut self, params: &Value) -> Value {
        self.open.remove(params["session"].as_str().unwrap_or_default());
        self.tell();
        Value::Null
    }

    fn call(&mut self, params: &Value, reply: Sender<Value>) {
        let give = |v: Value| {
            let _ = reply.send(json!({ "ok": true, "result": v }));
        };
        let Some(client) = self.open.get(params["session"].as_str().unwrap_or_default()) else {
            return give(unknown_session());
        };
        let name = params["tool"].as_str().unwrap_or_default();
        let Some(spec) = self.registry.resolve(name).copied() else {
            return give(no_tool(name));
        };
        if PERSONS_OWN.contains(&spec.id) {
            let error = ToolError::Failed(Message::new("The person makes, opens and saves maps in the editor; ask them to."));
            return give(refusal_of(spec.id, &Refusal { error, status: Some(spec.status) }, Vec::new()));
        }
        if let Err(refusal) = self.registry.within_limits(&spec, &params["params"]) {
            return give(refusal_of(spec.id, &refusal, Vec::new()));
        }
        let Some(charge) = self.gate.charge(params.to_string().len()) else {
            let error = ToolError::Failed(Message::new(
                "Nothing was done: the editor still has as many calls from assistants to answer as it takes, or calls as large. Send this one again in a little while. If it is refused again, ask the person to bring the editor's window to the front: a minimised one may not answer.",
            ));
            return give(refusal_of(spec.id, &Refusal { error, status: Some(spec.status) }, Vec::new()));
        };
        let authority = Authority::with_files(Caller::Mcp, client.files.clone()).for_request(client.request.clone());
        let done = reply.clone();
        // Its first edit without one is done all the same, and says so, once.
        let untold = (spec.effects.intersects(Effects::EDITS) && !client.named).then(|| client.told.clone());
        let ticket = Arc::clone(&self.gate.unanswered);
        let call = AgentCall::new(spec.id, params["params"].clone(), authority, move |result| {
            // Given back once the answer is on its way, or with the call if nobody answers it.
            let (_ticket, _charge) = (ticket, charge);
            let unnamed = |told: Arc<AtomicBool>| (!told.swap(true, Ordering::Relaxed)).then(|| UNTITLED.to_owned());
            let v = result.map_or_else(|r| refusal_of(spec.id, &r, Vec::new()), |o| result_of(&spec, o, untold.and_then(unnamed).into_iter().collect()));
            let _ = done.send(json!({ "ok": true, "result": v }));
        });
        let closed = self.gate.closed.read().unwrap_or_else(PoisonError::into_inner);
        if *closed || self.calls.send(call).is_err() {
            give(text_result(STOPPED, true));
        }
        drop(closed);
        (self.wake)();
    }
}

fn unknown_session() -> Value {
    json!({ "unknown_session": true })
}

fn no_tool(name: &str) -> Value {
    text_result(format!("There is no tool called {}.", name.chars().take(64).collect::<String>()), true)
}

// ---- the command line's side -------------------------------------------------------------------

/// What `mcp --connect` is given.
pub struct Connect {
    /// The app's private folder, where the open editor left its port and token.
    pub data: fn() -> Option<PathBuf>,
    /// The automation roots, as their confined authority describes them.
    pub files: Arc<dyn io::Authority>,
    /// What the editor calls this client; without it, what the client calls itself as it begins.
    pub client: Option<String>,
    pub version: &'static str,
}

/// Serves MCP over `input` and `output` until the input closes, each call run by the open editor.
pub fn connect(setup: Connect, input: impl BufRead + Send + 'static, output: impl Write + Send + 'static) -> Result<Vec<String>, String> {
    let io::AuthorityKind::Confined { read_roots, write_roots } = setup.files.describe() else {
        return Err("the MCP server runs only under the automation roots' confined authority".into());
    };
    if read_roots.is_empty() || write_roots.is_empty() {
        return Err("the MCP server needs at least one read root and one write root".into());
    }
    let registry = fantasymapcraft_tools::registry().map_err(|e| e.message().english())?;
    let app = app(setup.data);
    let fingerprint = fingerprint(&registry);
    let tools = Connected {
        registry,
        app,
        connection: None,
        fingerprint,
        roots: (read_roots, write_roots),
        named: setup.client.is_some(),
        client: setup.client.unwrap_or_default(),
        session: None,
        request: None,
        running: None,
    };
    serve_tools(setup.version, |_: &SyncSender<String>| Ok(tools), input, output)
}

/// The open editor behind the protocol.
struct Connected {
    registry: Registry,
    app: App,
    connection: Option<Connection>,
    fingerprint: String,
    roots: (Vec<String>, Vec<String>),
    client: String,
    /// It was given its name, which what the client calls itself does not change.
    named: bool,
    session: Option<String>,
    /// What the person asked for, told again if the editor has to be connected to again.
    request: Option<String>,
    /// The call being answered: a `run-steps` taken back begins no further step.
    running: Option<Running>,
}

impl Connected {
    /// The connection to the editor that is open now; it is found again after it was lost, since a
    /// restarted editor has another port and token.
    fn connection(&mut self) -> Result<&mut Connection, String> {
        if self.session.is_none() {
            self.connection = None;
        }
        if self.connection.is_none() {
            let port = self
                .app
                .read_current_port()
                .ok_or("No open editor takes automation. Ask the person to open a map in FantasyMapCraft and turn on File, Let automation connect.")?;
            self.connection = Some(Connection::new(self.app, &format!("127.0.0.1:{port}"), None).with_document("map"));
        }
        self.connection.as_mut().ok_or_else(|| "no connection".into())
    }

    fn send(&mut self, method: &str, params: Value, effect: Effect, once: bool) -> Result<Value, String> {
        let request = Request { method: method.into(), params, what: format!("`{method}`"), effect, once };
        self.connection()?.call(request).map_err(|e| {
            // The next call looks for the editor afresh; this one is not sent again.
            self.session = None;
            e.message().to_owned()
        })
    }

    /// Sends `method` in this client's session, opening it when there is none or the editor has
    /// forgotten it: it then ran nothing, so the message goes again.
    fn ask(&mut self, method: &str, params: &Value, effect: Effect, once: bool) -> Result<Value, String> {
        for _ in 0..2 {
            if self.session.is_none() {
                let open = json!({ "client": self.client, "tools": self.fingerprint, "read_roots": self.roots.0, "write_roots": self.roots.1, "request": self.request });
                let opened = self.send("open", open, Effect::ReadsOnly, false)?;
                self.session = opened["session"].as_str().map(str::to_owned);
            }
            let mut params = params.clone();
            params["session"] = json!(self.session);
            let said = self.send(method, params, effect, once)?;
            if said["unknown_session"] != json!(true) {
                return Ok(said);
            }
            self.session = None;
        }
        Err("The editor does not keep this client's session.".into())
    }
}

impl Serves for Connected {
    fn introduced(&mut self, name: &str) {
        if !self.named {
            name.clone_into(&mut self.client);
        }
    }
    fn running(&mut self, running: Option<Running>) {
        self.running = running;
    }
    fn close(&mut self) -> Vec<String> {
        if let Some(session) = self.session.take()
            && let Some(connection) = &mut self.connection
        {
            let _ = connection.call(Request::new("close", json!({ "session": session })));
        }
        Vec::new()
    }
}

impl Tools for Connected {
    fn instructions(&self) -> String {
        let (read, write) = &self.roots;
        format!(
            "FantasyMapCraft draws fantasy maps. These tools work on the map the person has open in the editor, beside them: what you change shows there \
             at once. First call {BEGIN} with what the person asked for, in a few words: your edits until the next one are one group in their History, \
             undone together. Make many edits at once with run-steps. Look with map-describe and render-preview before you edit. A locked layer is theirs: leave it. Files are read only beneath \
             the read roots ({}) and the write roots ({}), and written only beneath the write roots. The person makes, opens and saves maps.",
            read.join(", "),
            write.join(", ")
        ) + " "
            + &crate::agent_guidance()
    }

    fn list(&mut self) -> Vec<Value> {
        let begin = json!({
            "name": BEGIN,
            "title": "Begin a request",
            "description": Message::new("Name the person's request before editing. Until the next request, edits share one History group and undo together. All map kinds; title: 1 to {title} characters; request line: at most {bytes} bytes.").with("title", MAX_TITLE.to_string()).with("bytes", MAX_LINE.to_string()).english(),
            "inputSchema": {
                "type": "object",
                "properties": { "title": { "type": "string", "minLength": 1, "maxLength": MAX_TITLE, "description": "What was asked, in a few words: \"Put a forest in the north\"." } },
                "required": ["title"],
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": true, "destructiveHint": false },
        });
        [begin, steps::tool()].into_iter().chain(self.registry.all().filter(|s| !PERSONS_OWN.contains(&s.id)).map(|s| tool_of(&self.registry, s))).collect()
    }

    fn call(&mut self, name: &str, args: &Value) -> Value {
        if name == steps::RUN {
            let cancel = self.running.as_ref().map(|r| r.cancel.clone());
            let stopped = || cancel.as_ref().is_some_and(CancelToken::is_cancelled);
            let (body, failed) =
                steps::run(args, &stopped, &mut |_, tool, params| self.ask_for(tool, params).map_or_else(steps::Step::Lost, steps::Step::Said));
            return text_result(body.to_string(), failed);
        }
        self.ask_for(name, args).unwrap_or_else(|e| text_result(e, true))
    }
}

impl Connected {
    /// The result of the tool `name`, or why none came: the editor may have done it all the same.
    fn ask_for(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        if name == BEGIN {
            self.request = args["title"].as_str().map(str::to_owned);
            self.ask("request", &json!({ "title": args["title"] }), Effect::ReadsOnly, false).map(|v| {
                let named = v["title"].as_str().filter(|title| !title.is_empty()).map(|title| format!(" as \"{title}\""));
                text_result(format!("Your next edits are grouped in History{}.", named.unwrap_or_default()), false)
            })
        } else {
            let Some(spec) = self.registry.resolve(name).copied() else { return Ok(no_tool(name)) };
            let effect = effect_of(&spec);
            let params = json!({ "tool": spec.id, "params": args, "writes_file": effect == Effect::WritesFile });
            // What changes something is never sent twice.
            self.ask("call", &params, effect, effect != Effect::ReadsOnly)
        }
    }
}

/// What a command still does when it outlasts its wait.
fn effect_of(spec: &ToolSpec) -> Effect {
    if spec.effects.intersects(Effects::EDITS.union(Effects::SETTINGS)) {
        Effect::Changes
    } else if spec.effects.contains(Effects::WRITES_FILES) {
        Effect::WritesFile
    } else {
        Effect::ReadsOnly
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;

    struct Files;
    impl io::Authority for Files {
        fn describe(&self) -> io::AuthorityKind {
            io::AuthorityKind::Confined { read_roots: vec!["/in".into()], write_roots: vec!["/out".into()] }
        }
        fn open_read(&self, _: &io::PathRequest) -> Result<Box<dyn io::Source>, io::IoRefusal> {
            Err(io::IoRefusal::new(io::RefusalKind::Denied, "test"))
        }
        fn replace_target(&self, _: &io::PathRequest) -> Result<io::ReplaceTarget, io::IoRefusal> {
            Err(io::IoRefusal::new(io::RefusalKind::Denied, "test"))
        }
    }

    fn desk() -> (Desk, Receiver<AgentCall>) {
        let registry = fantasymapcraft_tools::registry().unwrap();
        let (calls, receive) = channel();
        (
            Desk {
                fingerprint: fingerprint(&registry),
                registry,
                confine: Box::new(|_, _| Ok(Arc::new(Files))),
                calls,
                gate: Arc::default(),
                wake: Arc::new(|| ()),
                clients: Arc::default(),
                open: BTreeMap::new(),
                requests: 0,
                heard: 0,
            },
            receive,
        )
    }

    fn session(desk: &mut Desk) -> Value {
        desk.admit(&json!({"tools": desk.fingerprint, "read_roots": ["/in"], "write_roots": ["/out"]})).unwrap()["session"].clone()
    }

    #[test]
    fn departed_clients_keep_their_charge_until_answer_or_withdrawal() {
        let (mut desk, calls) = desk();
        let mut held = Vec::new();
        for _ in 0..64 {
            let session = session(&mut desk);
            let (reply, _) = channel();
            desk.call(&json!({"session": session, "tool": "map.describe", "params": {}}), reply);
            held.push(calls.try_recv().unwrap());
            desk.close(&json!({"session": session}));
        }
        let session = session(&mut desk);
        let ask = json!({"session": session, "tool": "map.describe", "params": {}});
        let (reply, answer) = channel();
        desk.call(&ask, reply);
        assert!(calls.try_recv().is_err(), "excess work reached the editor");
        let said = answer.try_recv().unwrap()["result"].take();
        let told: Value = serde_json::from_str(said["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(said["isError"] == true && told["status"] == "refused" && told["tool"] == "map.describe", "{said}");
        drop(held.pop()); // withdrawn by the host
        let (reply, _) = channel();
        desk.call(&ask, reply);
        let admitted = calls.try_recv().unwrap();
        admitted.answer(Err(Refusal { error: ToolError::Failed(Message::new("test answer")), status: None }));
        let (reply, _) = channel();
        desk.call(&ask, reply);
        assert!(calls.try_recv().is_ok(), "answer did not release its charge");
    }

    /// One too large for its own tool is refused by that tool's limit and never waits; the same is let through to one that takes it.
    #[test]
    fn a_call_past_its_tools_own_limit_is_refused_before_it_waits() {
        let (mut desk, calls) = desk();
        let session = session(&mut desk);
        let mut ask = |tool: &str| {
            let (reply, answer) = channel();
            desk.call(&json!({"session": session, "tool": tool, "params": {"text": "x".repeat(1 << 20)}}), reply);
            (calls.try_recv().is_ok(), answer.try_recv().map(|v| v.to_string()).unwrap_or_default())
        };
        let (waits, said) = ask("map.describe");
        assert!(!waits && said.contains("refused") && said.contains("too long"), "{said}");
        assert!(ask("brush.stroke").0);
    }

    #[test]
    fn outstanding_bytes_refuse_before_the_call_count() {
        let (mut desk, calls) = desk();
        let session = session(&mut desk);
        let ask = json!({"session": session, "tool": "brush.stroke", "params": {"text": "x".repeat(MAX_LINE - (65 << 10))}});
        let mut held = Vec::new();
        for _ in 0..2 {
            let (reply, _) = channel();
            desk.call(&ask, reply);
            held.push(calls.try_recv().unwrap());
        }
        let (reply, answer) = channel();
        desk.call(&ask, reply);
        assert!(calls.try_recv().is_err(), "excess bytes reached the editor");
        assert_eq!(answer.try_recv().unwrap()["result"]["isError"], true);
        drop(held);
        let (reply, _) = channel();
        desk.call(&ask, reply);
        assert!(calls.try_recv().is_ok());
    }
}
