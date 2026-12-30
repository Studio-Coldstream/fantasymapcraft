//! `fantasymapcraft-cli`: every registered command from the command line, previews, exports,
//! recovery and the MCP server (architecture §4.1).
//!
//! Paths on the command line are opened under the **user's authority** (as the GUI's dialogs
//! will be). An edit (`run`, `batch`) keeps the map in its app-private recovery folder while it
//! runs, as the GUI does: it is saved there before it is reported, then written to the map's file
//! atomically and the recovery folder cleared. A process that dies in between leaves the map for
//! `recover`. A map file made with an older version, which that version could no longer open once written, is edited only to a
//! new file (`--out`) or when `--replace-older` says that it may go (D304); refused before anything is done. `run --map-id` runs a command on the map a recovery folder holds instead (the strokes
//! a crash caught are offered there: `brush.recovered`, `brush.restore`, `brush.discard`), and keeps
//! it there for `recover` to write out.
//!
//! Exit status: 0 for a committed edit or a successful query, export or recovery; 1 when the
//! command was refused or failed (nothing changed); 2 for a usage error; 3 when the edit was
//! committed and kept in the recovery folder but the map's file could not be written (`recover`
//! writes it). `--json` prints one JSON object with the invocation id and the status.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod args;
mod packs;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;

use fantasymapcraft_base::io::{Authority as Files, EntryKind, Found, IoRefusal, Name, PathRequest, RefusalKind, Sink};
use fantasymapcraft_base::{Explain, InvocationId, Message, WallClock, blake3};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::destination::{Raise, Unclaimed, no_map, replaceable};
use fantasymapcraft_engine::tools::save::Saving;
use fantasymapcraft_engine::{Authority, Call, Caller, DurableOptions, Effects, Outcome, Recovery, Refusal, Registry, Session, ToolError, ToolSpec};
use fantasymapcraft_format::{BundleLimits, FileFormat, Stamp, bundle};
use fantasymapcraft_platform::authority::{AppPrivate, ConfinedAuthority, SPENT_CLEARED, SPENT_SETTLED, UserAuthority, session_nonce};
use fantasymapcraft_platform::{SystemWallClock, about};
use serde_json::{Value, json};

use args::{Args, Usage};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The most steps one `batch` runs.
const MAX_STEPS: usize = 1000;

const HELP: &str = "fantasymapcraft-cli: FantasyMapCraft from the command line.

  new      --kind world|city|battle --out FILE [--shape SHAPE] [--seed N] [--title TEXT] [--force] [--replace-older]
  run      TOOL --map FILE [--params JSON] [--invocation-id ID] [--dry-run] [--out FILE | --replace-older]
  run      TOOL --map-id ID [--params JSON] [--invocation-id ID]   (on a recovery folder's map)
  batch    --map FILE --steps FILE [--label TEXT] [--out FILE | --replace-older]   (edits and queries, all or nothing)
  render   --map FILE --out FILE.png [--region X,Y,W,H] [--px N]
  export   --map FILE --format png|svg|pdf|glb|vtt --out FILE [--size N] [--region X,Y,W,H]
  copy     --map FILE --out FILE   (the map in a new file, as this version saves it)
  update   --folder FOLDER   (each map there of an older version in a new file beside it, as this version saves it)
  tools    [--json]
  recover  --list | --map-id ID --out FILE [--force] [--replace-older]
  mcp      --automation-read-root DIR... --automation-write-root DIR... [--headless] [--map-id ID] [--packs mine]
  mcp      --connect [--client NAME] --automation-read-root DIR... --automation-write-root DIR...   (the map open in the editor)
  pack     make FOLDER [--out FILE.fmpack] | add FILE.fmpack [--same-pack] [--same-version] | list | show FILE.fmpack|ID | remove ID | on ID | off ID   [--version N] [--hash SUM]   (the symbol packs of your own; on and off: whether the lists offer what is in one)
  licences [--all] [--json]   (what the program, its symbols and your maps are under; --all: every licence and notice in it)

An edit is written to the map's own file, or with --out to a new one. A file that older versions open, and
could not once written over, needs --out or --replace-older.
Use COMMAND --help, COMMAND -h or help COMMAND for command help.
Every command takes --json. Exit status: 0 committed or done; 1 refused or failed; 2 usage;
3 committed and kept for recovery, but the map file was not written.";

fn main() -> ExitCode {
    let mut out = io::stdout();
    match execute(&mut out).and_then(|code| {
        out.flush()?;
        Ok(code)
    }) {
        Ok(code) => code,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn execute(out: &mut dyn Write) -> io::Result<ExitCode> {
    let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let args = match Args::parse(&raw) {
        Ok(a) => a,
        Err(u) => return Ok(usage(&u)),
    };
    let json = args.flag("json");
    if matches!(args.command.as_str(), "--version" | "-V") {
        writeln!(out, "fantasymapcraft-cli {}", about::version(VERSION))?;
        return Ok(ExitCode::SUCCESS);
    }
    let result = if args.flag("help") || matches!(args.command.as_str(), "help" | "--help" | "-h") {
        command_help(&args, out)
    } else {
        match args.command.as_str() {
            "new" => new_map(&args),
            "run" => run(&args),
            "batch" => batch(&args),
            "render" => render(&args),
            "export" => export(&args),
            "copy" => copy(&args),
            "update" => update(&args),
            "tools" => tools(&args, out),
            "recover" => recover(&args, out),
            "mcp" => mcp(&args),
            "pack" => packs::run(&args),
            "licences" => licences(&args, out),
            other => Err(Fail::Usage(Usage(format!("unknown command `{other}`")))),
        }
    };
    match result {
        Ok(report) | Err(Fail::Refused(report)) => report.print(json, out),
        Err(Fail::Usage(u)) => Ok(usage(&u)),
        Err(Fail::Output(e)) => Err(e),
    }
}

/// Wrapper usage precedes the schemas used to validate tool parameters.
fn command_help(args: &Args, out: &mut dyn Write) -> Result<Report, Fail> {
    let name = if args.command == "help" || args.command == "run" { args.positional(0) } else { Some(args.command.as_str()) };
    let name = name.unwrap_or("help");
    let r = registry()?;
    let wrapper = match name {
        "new" => Some((
            "--kind → kind; --shape → shape (square, a4, letter, screen_4_3, screen_16_9, screen_21_9); --seed → seed; --title → title.\n--out saves the map; --force permits replacing it, with --replace-older also a map made with an older version. extent uses the tool default.",
            &["map.new"][..],
        )),
        "render" => Some((
            "--map opens the input map; --out saves the preview PNG.\n--region X,Y,W,H → area {x0: X, y0: Y, x1: X+W, y1: Y+H}; --px → max_side.",
            &["render.preview"][..],
        )),
        "export" => Some((
            "--map opens the input map; --format selects export.png, export.svg, export.pdf, export.glb (a 3D model) or export.vtt (a Battle map for a virtual tabletop); --out → out.\n--region X,Y,W,H → area {x0: X, y0: Y, x1: X+W, y1: Y+H}; --size → width in pixels (png, default 2048; glb, default 4096 on the longer side).",
            &["export.png", "export.svg", "export.pdf", "export.glb", "export.vtt"][..],
        )),
        _ => None,
    };
    if let Some((mapping, tools)) = wrapper {
        if let Some(line) = HELP.lines().find(|line| line.split_whitespace().next() == Some(name)) {
            writeln!(out, "{line}\n\nFlag → parameter mapping:\n{mapping}\n")?;
        }
        for id in tools {
            if let Some(spec) = r.get(id) {
                tool_help(&r, spec, out)?;
            }
        }
    } else if let Some(spec) = r.resolve(name) {
        tool_help(&r, spec, out)?;
    } else if let Some(line) = HELP.lines().find(|line| line.split_whitespace().next() == Some(name)) {
        writeln!(out, "{line}")?;
    } else if matches!(name, "help" | "--help" | "-h") {
        writeln!(out, "{HELP}")?;
    } else {
        return Err(Usage(format!("unknown command `{name}`")).into());
    }
    Ok(Report::ok(Value::Null))
}

fn tool_help(r: &Registry, spec: &ToolSpec, out: &mut dyn Write) -> io::Result<()> {
    writeln!(
        out,
        "{} ({})\n{}\n\nrun {} JSON parameters (schema, including types and defaults):\n{}",
        spec.id,
        spec.cli_name(),
        spec.summary,
        spec.id,
        serde_json::to_string_pretty(&r.descriptor(spec)["inputSchema"]).unwrap_or_default()
    )
}

fn usage(u: &Usage) -> ExitCode {
    eprintln!("error: {}\n\n{HELP}", u.0);
    ExitCode::from(2)
}

/// What a command reports: its JSON and its exit status.
struct Report {
    code: u8,
    body: Value,
}

impl Report {
    fn ok(body: Value) -> Report {
        Report { code: 0, body }
    }

    fn print(&self, json: bool, out: &mut dyn Write) -> io::Result<ExitCode> {
        if self.body.is_null() {
            // Help was already written, or the MCP server output was the protocol.
        } else if json {
            writeln!(out, "{}", self.body)?;
        } else {
            let status = self.body["status"].as_str().unwrap_or("done");
            let tool = self.body["tool"].as_str().map(|t| format!("{t}: ")).unwrap_or_default();
            let line = format!("{tool}{status}");
            if self.code == 0 {
                writeln!(out, "{line}")?
            } else {
                eprintln!("{line}")
            }
            if let Some(e) = self.body["error"].as_str() {
                eprintln!("{e}");
            }
            if let Some(p) = self.body["partial"].as_str() {
                eprintln!("Not finished: {p}");
            }
            for n in self.body["notices"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                eprintln!("note: {n}");
            }
            if let Some(r) = self.body.get("result").filter(|r| !r.is_null()) {
                writeln!(out, "{}", serde_json::to_string_pretty(r).unwrap_or_default())?;
            }
        }
        Ok(ExitCode::from(self.code))
    }
}

enum Fail {
    Output(io::Error),
    Usage(Usage),
    Refused(Report),
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Self::Output(e)
    }
}

impl From<Usage> for Fail {
    fn from(u: Usage) -> Self {
        Fail::Usage(u)
    }
}

/// A refusal before or outside a command (exit status 1).
fn refused(tool: Option<&str>, invocation: Option<&InvocationId>, error: String) -> Fail {
    Fail::Refused(Report { code: 1, body: json!({ "tool": tool, "invocation": invocation.map(InvocationId::as_str), "status": "refused", "error": error }) })
}

fn io_fail(tool: Option<&str>, e: &IoRefusal) -> Fail {
    refused(tool, None, e.detail().to_owned())
}

fn tool_fail(tool: Option<&str>, invocation: Option<&InvocationId>, e: &ToolError) -> Fail {
    Fail::Refused(Report {
        code: 1,
        body: json!({ "tool": tool, "invocation": invocation.map(InvocationId::as_str), "status": e.status(), "error": e.message().english() }),
    })
}

fn refusal_report(spec: &ToolSpec, invocation: Option<&InvocationId>, r: &Refusal) -> Report {
    let mut body = json!({ "tool": spec.id, "invocation": invocation.map(InvocationId::as_str), "status": r.error.status(), "error": r.message().english() });
    if let Some(note) = r.status.and_then(|s| s.note()) {
        body["partial"] = json!(note.english());
    }
    Report { code: 1, body }
}

fn refusal_fail(spec: &ToolSpec, invocation: Option<&InvocationId>, r: &Refusal) -> Fail {
    Fail::Refused(refusal_report(spec, invocation, r))
}

/// A command's outcome as a report: `committed` for an edit, `done` for a query or job.
fn outcome_report(spec: &ToolSpec, invocation: Option<&InvocationId>, outcome: &Outcome, extra: &[Message]) -> Report {
    let status = outcome.value.get("state").and_then(Value::as_str).unwrap_or("done");
    let notices: Vec<String> = outcome.notices.iter().chain(extra).map(Message::english).collect();
    let mut body = json!({
        "tool": spec.id,
        "invocation": invocation.map(InvocationId::as_str),
        "status": status,
        "result": outcome.value,
        "notices": notices,
    });
    if let Some(note) = outcome.status.note() {
        body["partial"] = json!(note.english());
    }
    Report::ok(body)
}

fn now_ms() -> i64 {
    SystemWallClock.unix_ms()
}

fn stamp() -> Result<Stamp, Fail> {
    Stamp::new(format!("fantasymapcraft-cli/{VERSION}"), now_ms(), now_ms()).map_err(|e| refused(None, None, e.message().english()))
}

fn durable_options() -> Result<DurableOptions, Fail> {
    Ok(DurableOptions::new(stamp()?, Arc::new(SystemWallClock)))
}

fn user() -> Arc<dyn Files> {
    Arc::new(UserAuthority)
}

fn request(path: &str) -> Result<PathRequest, Fail> {
    PathRequest::new(path).map_err(|e| io_fail(None, &e))
}

/// Reads the map file at `path` (at most the bundle reader's file cap) into a session drawn in
/// the development look of its kind.
fn open_map(path: &str) -> Result<Session, Fail> {
    read_map(path).map(|(session, _)| session)
}

/// A map's file as it was read: the hash of its bytes, which is what an edit of it may write over, and its format.
struct Read {
    digest: [u8; 32],
    format: FileFormat,
}

/// The whole file at `path`, or as much of it as is one byte past `cap`: whose reader says then what is too large, or from its start what it is.
fn read_file(path: &str, cap: u64) -> Result<Vec<u8>, Fail> {
    let mut source = user().open_read(&request(path)?).map_err(|e| io_fail(None, &e))?;
    let (mut bytes, mut chunk) = (Vec::new(), vec![0u8; 64 << 10]);
    while u64::try_from(bytes.len()).is_ok_and(|n| n <= cap) {
        match source.read(&mut chunk).map_err(|e| io_fail(None, &e))? {
            0 => break,
            n => bytes.extend_from_slice(chunk.get(..n).unwrap_or_default()),
        }
    }
    Ok(bytes)
}

/// [`open_map`], with what was read.
fn read_map(path: &str) -> Result<(Session, Read), Fail> {
    let limits = BundleLimits::default();
    let mut source = user().open_read(&request(path)?).map_err(|e| io_fail(None, &e))?;
    let cap = limits.max_archive_bytes();
    let mut bytes = Vec::new();
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        let n = source.read(&mut chunk).map_err(|e| io_fail(None, &e))?;
        if n == 0 {
            break;
        }
        let read = chunk.get(..n).ok_or_else(|| refused(None, None, "a read reported more bytes than its buffer holds".into()))?;
        if u64::try_from(bytes.len().saturating_add(n)).unwrap_or(u64::MAX) > cap {
            return Err(match bundle::needs_newer(&bytes) {
                Some(newer) => refused(None, None, newer.message().english()),
                None => refused(None, None, format!("{path} is larger than a map file can be ({cap} bytes)")),
            });
        }
        bytes.extend_from_slice(read);
    }
    let session = Session::from_bundle(&bytes, None, &limits).map_err(|e| tool_fail(None, None, &e))?;
    let kind = session.map().map(|m| m.kind()).ok_or_else(|| refused(None, None, format!("{path} holds no map")))?;
    let look = fantasymapcraft_tools::packs::host_look(kind).map_err(|e| tool_fail(None, None, &e))?;
    let session = with_packs(session.with_look(look))?.with_fonts(fantasymapcraft_tools::host_fonts()).with_nonce(session_nonce()).with_saving(saving());
    let format = bundle::format_of(&bytes).ok_or_else(|| refused(None, None, format!("{path} holds no map")))?;
    Ok((session, Read { digest: blake3::hash(&bytes), format }))
}

/// What `map.save` writes map files with.
fn saving() -> Saving {
    Saving {
        app: format!("fantasymapcraft-cli/{VERSION}"),
        clock: Arc::new(SystemWallClock),
        folders: Arc::new(|name| AppPrivate::default_location()?.recovery(name)),
    }
}

/// The built-in packs every session loads, as the editor's and the MCP server's do: World
/// Parchment first, then the engine's development pack (paper presets, brushes), then `dev-world`,
/// then the engine's `shores` pack (land tips).
fn host_packs() -> Result<[Arc<fantasymapcraft_pack::Pack>; 9], Fail> {
    fantasymapcraft_tools::packs::host_packs().map_err(|e| tool_fail(None, None, &e))
}

/// `session` with the built-in packs and those the person added.
fn with_packs(session: Session) -> Result<Session, Fail> {
    let (packs, not_shown) = packs::loaded()?;
    let mut session = session.with_packs(packs);
    session.set_not_offered(not_shown);
    Ok(session)
}

/// A session without a map yet, with the packs there are.
fn empty_session() -> Result<Session, Fail> {
    Ok(with_packs(Session::new())?.with_fonts(fantasymapcraft_tools::host_fonts()).with_nonce(session_nonce()))
}

fn registry() -> Result<Registry, Fail> {
    fantasymapcraft_tools::registry().map_err(|e| refused(None, None, e.message().english()))
}

fn invoke(r: &Registry, s: &mut Session, spec: &ToolSpec, params: Value, invocation: Option<&InvocationId>) -> Result<Outcome, Refusal> {
    let authority = Authority::with_files(Caller::Cli, user());
    let call = Call { invocation, authority: &authority, cancel: &CancelToken::new(), progress: &NoProgress };
    r.submit(s, spec.id, params, &call)
}

fn parse_json(flag: &str, text: &str) -> Result<Value, Fail> {
    serde_json::from_str(text).map_err(|e| Fail::Usage(Usage(format!("--{flag} is not JSON: {e}"))))
}

/// Refuses to replace an existing file without `--force`; what may be written over: the file there now, or a free name. A file
/// that comes there or changes before the write is not what was agreed to, and stays.
fn check_new(out: &str, force: bool) -> Result<Found, Fail> {
    let exists = || refused(None, None, format!("{out} exists: pass --force to replace it"));
    match user().open_read(&request(out)?) {
        Ok(_) if !force => Err(exists()),
        Ok(_) => user().replace_target(&request(out)?).and_then(|t| t.find()).map_err(|e| io_fail(None, &e)),
        Err(e) if e.kind() == RefusalKind::NotFound => Ok(Found::Nothing),
        Err(e) => Err(io_fail(None, &e)),
    }
}

/// Why the map file at `path` is not written over, and both ways on.
fn older(path: &str) -> String {
    format!(
        "Older versions of FantasyMapCraft can open {path}, and could no longer once it is written over, so it is left as it is. Give --out FILE to write a new file and keep it, or --replace-older to write over it."
    )
}

/// Refuses to write `map` over what [`check_new`] `found` at `out` when that is a map only a later program reads, or one an older
/// program reads and could not then, without `--replace-older`.
fn check_over(args: &Args, out: &str, found: Found, map: Option<FileFormat>) -> Result<(), Fail> {
    let (Found::File(digest), Some(to)) = (found, map) else { return Ok(()) };
    let target = user().replace_target(&request(out)?).map_err(|e| io_fail(None, &e))?;
    match replaceable(&target, Raise { to: &to, agreed: args.flag("replace-older").then_some(digest) }) {
        Ok(_) => Ok(()),
        Err(Unclaimed::Older(_)) => Err(refused(
            None,
            None,
            format!(
                "Older versions of FantasyMapCraft can open {out}, and could no longer once it is written over, so it is left as it is. Give another name, or --replace-older to write over it."
            ),
        )),
        Err(Unclaimed::File(e)) => Err(io_fail(None, &e)),
        Err(Unclaimed::Newer(newer)) => Err(refused(None, None, format!("{out} is left as it is: give another name. {}", newer.english()))),
        Err(_) => Err(refused(None, None, format!("{out} is not a file this program writes over: give another name."))),
    }
}

/// Refuses `out` when it is the map's own file at `map`, however either is spelled: a picture written there would replace
/// the map.
fn check_not_the_map(tool: &str, map: &str, out: &str) -> Result<(), Fail> {
    let files = user();
    // A file that is not there yet cannot be the map's.
    let same = match files.identify(&request(out)?) {
        Ok(out) => files.identify(&request(map)?).map_err(|e| io_fail(Some(tool), &e))? == out,
        Err(e) if e.kind() == RefusalKind::NotFound => false,
        Err(e) => return Err(io_fail(Some(tool), &e)),
    };
    if same { Err(refused(Some(tool), None, format!("{out} is the map's own file: write to another name"))) } else { Ok(()) }
}

fn new_map(args: &Args) -> Result<Report, Fail> {
    args.only(&["kind", "out", "shape", "seed", "title", "force", "replace-older", "json"])?;
    let out = args.required("out")?;
    let found = check_new(out, args.flag("force"))?;
    let mut params = json!({ "kind": args.required("kind")? });
    if let Some(seed) = args.value("seed") {
        params["seed"] = json!(seed.parse::<u64>().map_err(|_| Usage("--seed must be a whole number from 0".into()))?);
    }
    if let Some(shape) = args.value("shape") {
        params["shape"] = json!(shape);
    }
    if let Some(title) = args.value("title") {
        params["title"] = json!(title);
    }
    let r = registry()?;
    let spec = *r.get("map.new").ok_or_else(|| refused(None, None, "map.new is not registered".into()))?;
    let mut s = empty_session()?;
    let outcome = invoke(&r, &mut s, &spec, params, None).map_err(|e| refusal_fail(&spec, None, &e))?;
    check_over(args, out, found, s.file_format())?;
    let target = user().replace_target(&request(out)?).map_err(|e| io_fail(Some(spec.id), &e))?;
    s.save_over(&target, &stamp()?, found).map_err(|e| tool_fail(Some(spec.id), None, &e))?;
    let mut outcome = outcome;
    // Written to the file at once: the in-memory notice does not apply.
    outcome.notices.retain(|n| n.english() != fantasymapcraft_engine::session::NOT_SAVED);
    outcome.value["saved"] = json!(true);
    let mut report = outcome_report(&spec, None, &outcome, &[]);
    report.body["out"] = json!(out);
    Ok(report)
}

/// Writes the map at `--map` to a new file as this version writes maps. The file copied is not changed.
fn copy(args: &Args) -> Result<Report, Fail> {
    args.only(&["map", "out", "json"])?;
    let out = args.required("out")?;
    let mut s = open_map(args.required("map")?)?;
    let notices: Vec<String> = s.regrouped().map(Message::english).into_iter().collect();
    check_new(out, false)?;
    let target = user().replace_target(&request(out)?).map_err(|e| io_fail(None, &e))?;
    s.save_copy_to(&target, &stamp()?).map_err(|e| tool_fail(None, None, &e))?;
    Ok(Report::ok(json!({ "tool": "copy", "status": "done", "out": out, "notices": notices })))
}

/// The ending of a map's file.
const MAP: &str = ".fmap";

/// What became of one map file of a folder in [`update`].
enum Updated {
    /// In this new file; and what is to be looked at.
    To(String, Option<String>),
    /// Nothing was to be done: it is as this version saves it, or this very content was brought up before, in this file.
    Already(Option<String>),
}

/// Writes each map file in `--folder` that an older version made to a new file beside it, "<name> (updated)", as this version
/// saves it: the window's way on, for a whole folder. No file that is there is changed. Each new file is read back and holds the
/// same map before it is told as made. Run again, it makes none twice: a file made before is told by its content, so an older map
/// that was gone on with since, or whose new file was, gets another. A link is not followed, and listed as skipped.
fn update(args: &Args) -> Result<Report, Fail> {
    args.only(&["folder", "json"])?;
    let folder = args.required("folder")?;
    let at = |name: &str| std::path::Path::new(folder).join(name).display().to_string();
    // Any name in it gives the folder.
    let listed = user().replace_target(&request(&at("maps"))?).and_then(|t| t.dir.list()).map_err(|e| io_fail(Some("update"), &e))?;
    let is_map = |e: &&fantasymapcraft_base::io::Entry| e.kind != EntryKind::Dir && e.name.as_str().to_ascii_lowercase().ends_with(MAP);
    let mut names: Vec<(String, EntryKind)> = listed.iter().filter(is_map).map(|e| (e.name.as_str().to_owned(), e.kind)).collect();
    names.sort_by(|a, b| a.0.cmp(&b.0));
    let (mut files, mut refused) = (Vec::new(), 0u32);
    for (name, kind) in &names {
        if *kind != EntryKind::File {
            let why = "it is a link and not a file of this folder: update the folder that its file is in";
            files.push(json!({ "file": name, "status": "skipped", "out": null, "why": why }));
            continue;
        }
        let (status, out, why) = match update_one(&at(name), &at, name) {
            Ok(Updated::To(out, why)) => ("updated", Some(out), why),
            Ok(Updated::Already(out)) => ("already", out, None),
            Err(why) => {
                refused += 1;
                ("refused", None, Some(why))
            }
        };
        files.push(json!({ "file": name, "status": status, "out": out, "why": why }));
    }
    let count = |status: &str| files.iter().filter(|f| f["status"] == status).count();
    let said = format!(
        "{} updated, {} as they should be, {} skipped, {refused} not updated. No file that was there was changed.",
        count("updated"),
        count("already"),
        count("skipped")
    );
    let status = if refused == 0 { "done" } else { "refused" };
    let body = json!({ "tool": "update", "status": status, "result": { "files": files }, "notices": [said] });
    Ok(Report { code: u8::from(refused > 0), body })
}

/// [`update`] of the map file `name` at `path`, the folder's others being `at` theirs.
fn update_one(path: &str, at: &dyn Fn(&str) -> String, name: &str) -> Result<Updated, String> {
    let told = |f: Fail| match f {
        Fail::Refused(r) => r.body["error"].as_str().unwrap_or("it could not be read").to_owned(),
        Fail::Usage(u) => u.0,
        Fail::Output(e) => e.to_string(),
    };
    let (mut s, read) = read_map(path).map_err(told)?;
    let map = |s: &Session| s.map().map(|m| (m.meta().id, m.semantic_hash()));
    let held = map(&s);
    if !s.file_format().is_some_and(|to| to.raises(&read.format)) {
        return Ok(Updated::Already(None));
    }
    let stem = name.get(..name.len().saturating_sub(MAP.len())).unwrap_or(name);
    let (mut free, mut others) = (None, Vec::new());
    for n in 1..=99u32 {
        let new = if n == 1 { format!("{stem} (updated){MAP}") } else { format!("{stem} (updated {n}){MAP}") };
        let target = user().replace_target(&request(&at(&new)).map_err(told)?).map_err(|e| e.detail().to_owned())?;
        if target.find().map_err(|e| e.detail().to_owned())? == Found::Nothing {
            free = Some((new, target));
            break;
        }
        let Ok((there, read)) = read_map(&at(&new)) else { continue };
        let current = !there.file_format().is_some_and(|to| to.raises(&read.format));
        // Made of this very content before: one that only has the map's id may lack what this file has.
        if current && map(&there) == held {
            return Ok(Updated::Already(Some(new)));
        }
        if map(&there).map(|(id, _)| id) == held.map(|(id, _)| id) {
            others.push(new);
        }
    }
    let Some((new, target)) = free else { return Err("no name is free for its new file".to_owned()) };
    s.save_copy_to(&target, &stamp().map_err(told)?).map_err(|e| e.message().english())?;
    match read_map(&at(&new)) {
        Ok((written, _)) if map(&written) == held => {
            let compare = (!others.is_empty()).then(|| format!("{} holds the same map, but not as {name} has it: compare them", others.join(", ")));
            let why: Vec<String> = compare.into_iter().chain(s.regrouped().map(Message::english)).collect();
            Ok(Updated::To(new, (!why.is_empty()).then(|| why.join(". "))))
        }
        _ => Err(format!("{new} was written, but does not hold the same map: do not use it, and keep {name}")),
    }
}

/// Where [`run_on_map`] writes the map it edited: a new file, or the map's own, which may be an older version's only when that is
/// said.
#[derive(Clone, Copy, Default)]
struct To<'a> {
    out: Option<&'a str>,
    replace_older: bool,
}

impl<'a> To<'a> {
    fn of(args: &'a Args) -> Result<To<'a>, Fail> {
        let to = To { out: args.value("out"), replace_older: args.flag("replace-older") };
        if to.out.is_some() && to.replace_older {
            return Err(Usage("--out writes a new file and --replace-older the map's own: give one of them".into()).into());
        }
        Ok(to)
    }

    /// Whether `map`, edited, would be written over its file of an older version, as `read`, though nobody said so.
    fn unasked(self, map: Option<FileFormat>, read: &Read) -> bool {
        self.out.is_none() && !self.replace_older && map.is_some_and(|to| to.raises(&read.format))
    }
}

/// How to get what the recovery folder of the map `id` keeps.
fn write_out(id: &str) -> String {
    format!(" (to write out what it holds: fantasymapcraft-cli recover --map-id {id} --out FILE)")
}

/// Runs `steps` (tool and parameters) on the map at `path`, **all or nothing**: the edits are
/// first tried on a copy in memory, so a step that would be refused is refused before anything is
/// kept or written. Then they run kept in the recovery folder (each saved before it is reported),
/// and the file, or the new one `to` names, is written once, atomically, at the end. Should a step still fail then (the disk),
/// the steps before it are undone, so the file keeps what it held. Queries and jobs run directly.
///
/// Refused before anything runs: a dry run of a command that writes files, and a step that writes
/// files beside edits (its file could not be taken back if a later step failed). So are edits of an older version's file that
/// nobody agreed to have replaced ([`To`]).
fn run_on_map(path: &str, steps: Vec<(ToolSpec, Value)>, invocation: Option<&InvocationId>, dry_run: bool, to: To<'_>) -> Result<Vec<Report>, Fail> {
    let r = registry()?;
    let (mut s, read) = read_map(path)?;
    let edits = steps.iter().any(|(spec, _)| spec.effects.contains(Effects::EDITS));
    if let Some((spec, _)) = steps.iter().find(|(spec, _)| spec.effects.contains(Effects::WRITES_FILES)) {
        if dry_run {
            return Err(refused(Some(spec.id), invocation, format!("A dry run writes no files, and {} writes one: run it without --dry-run.", spec.id)));
        }
        if edits {
            return Err(refused(
                Some(spec.id),
                invocation,
                format!("{} writes a file, which could not be taken back if an edit failed: run it on its own after the edits.", spec.id),
            ));
        }
    }
    for (spec, params) in steps.iter().filter(|(spec, _)| spec.effects.contains(Effects::WRITES_FILES)) {
        if let Some(out) = params["out"].as_str() {
            check_not_the_map(spec.id, path, out)?;
        }
    }
    if let Some(out) = to.out {
        if !edits {
            return Err(Usage("--out names the new file for an edited map, and nothing here edits it".into()).into());
        }
        check_new(out, false)?;
    }
    if edits && to.unasked(s.file_format(), &read) {
        return Err(refused(steps.first().map(|(spec, _)| spec.id), invocation, older(path)));
    }
    // A retry with an invocation id is answered from the recovery folder's ledger, which a copy
    // in memory does not have: it is not tried first (a single step changes nothing when refused).
    if edits && invocation.is_none() {
        let mut trial = s.clone();
        for (i, (spec, params)) in steps.iter().enumerate() {
            if let Err(e) = invoke(&r, &mut trial, spec, params.clone(), None) {
                let mut report = refusal_report(spec, None, &e);
                report.body["step"] = json!(i);
                report.body["notices"] = json!(["Nothing was changed: the steps are tried in memory first, and this one was refused."]);
                return Err(Fail::Refused(report));
            }
        }
        // What they add may be what an older version does not know.
        if to.unasked(trial.file_format(), &read) {
            return Err(refused(steps.first().map(|(spec, _)| spec.id), invocation, older(path)));
        }
    }
    if dry_run {
        let mut reports = Vec::new();
        for (spec, params) in steps {
            let outcome = invoke(&r, &mut s, &spec, params, invocation).map_err(|e| refusal_fail(&spec, invocation, &e))?;
            let mut report = outcome_report(&spec, invocation, &outcome, &[]);
            if spec.effects.contains(Effects::EDITS) {
                report.body["status"] = json!("dry_run");
                report.body["notices"] = json!(["A dry run: nothing was saved."]);
            }
            reports.push(report);
        }
        return Ok(reports);
    }
    let durable = edits;
    let id = s.map().map(|m| m.meta().id.to_string()).unwrap_or_default();
    if durable {
        let app = AppPrivate::default_location().map_err(|e| io_fail(None, &e))?;
        clear_spent(&app);
        let name = Name::new(&id).map_err(|e| io_fail(None, &e))?;
        let folder = app.recovery(&name).map_err(|e| io_fail(None, &e))?;
        s.attach(folder, durable_options()?).map_err(|e| {
            let hint = format!("{}{}", e.message().english(), write_out(&id));
            refused(None, invocation, hint)
        })?;
    }
    let mut reports = Vec::new();
    // Told with the first step's report.
    let mut opened: Vec<Message> = s.regrouped().cloned().into_iter().collect();
    let mut failed = None;
    let mut committed = 0usize;
    for (spec, params) in steps {
        match invoke(&r, &mut s, &spec, params, invocation) {
            Ok(outcome) => {
                committed += usize::from(outcome.value.get("state").and_then(Value::as_str) == Some("committed"));
                reports.push(outcome_report(&spec, invocation, &outcome, &std::mem::take(&mut opened)));
            }
            Err(e) => {
                failed = Some(refusal_fail(&spec, invocation, &e));
                break;
            }
        }
    }
    if !durable {
        return match failed {
            Some(f) => Err(f),
            None => Ok(reports),
        };
    }
    let mut kept_back = false;
    if let Some(Fail::Refused(report)) = &mut failed
        && committed > 0
    {
        // All or nothing: take the earlier steps back before the file is written.
        let undo = *r.get("history.undo").ok_or_else(|| refused(None, None, "history.undo is not registered".into()))?;
        let undone = (0..committed).all(|_| invoke(&r, &mut s, &undo, Value::Null, None).is_ok());
        kept_back = !undone;
        let said = if undone {
            "The steps before it were undone: the file keeps what it held.".to_owned()
        } else {
            format!("The steps before it could not all be undone; they are kept in the recovery folder and {path} is not written.")
        };
        report.body["notices"] = json!([said]);
        if kept_back {
            report.code = 3;
        }
    }
    let own = path;
    let path = to.out.unwrap_or(own);
    let target = user().replace_target(&request(path)?).map_err(|e| io_fail(None, &e))?;
    // Over what was read and nothing else: another program may have written there meanwhile. A file gone by now is written again.
    let over = if to.out.is_some() || matches!(target.find(), Ok(Found::Nothing)) { Found::Nothing } else { Found::File(read.digest) };
    // Known only now where nothing was tried first.
    let unasked = to.unasked(s.file_format(), &read);
    let closed = if kept_back || unasked && failed.is_none() {
        s.close(None, &stamp()?)
    } else if failed.is_some() && (to.out.is_some() || s.file_format().is_some_and(|now| now.raises(&read.format))) {
        // Every step was undone: no new file is made of it, and an older one is not replaced for nothing.
        s.close_discard()
    } else {
        s.close_over(&target, &stamp()?, over)
    };
    if failed.is_some() && !kept_back && closed.is_err() {
        // Every step was undone, so there is nothing to keep in the recovery folder. What cannot be cleared is offered again.
        let _ = s.close_discard();
    }
    // Written and cleared: only then is nothing left behind. The file was still written when the
    // folder was kept intact (offered again) or could not be fully cleared after `HEAD` went
    // (nothing offered again), so those say which, never "kept … but not written" for both.
    let written = closed.as_ref().is_ok_and(|c| c.saved.is_some() && c.recovery == Recovery::Cleared);
    if !written && failed.is_none() {
        let why = match &closed {
            _ if unasked => older(own),
            Ok(c) => c.notices.iter().map(Message::english).collect::<Vec<_>>().join(" "),
            Err(e) => e.message().english(),
        };
        let said = match &closed {
            Ok(c) if c.saved.is_some() && c.recovery == Recovery::Incomplete => {
                format!("Written to {path}, but its recovery folder could not be fully cleared: {why}")
            }
            Ok(c) if c.saved.is_some() => format!("Written to {path} and kept in the recovery folder: {why}"),
            _ => format!("Committed and kept in the recovery folder, but {path} was not written: {why}{}", write_out(&id)),
        };
        for report in &mut reports {
            report.code = 3;
            report.body["notices"] = json!([said.clone()]);
        }
    }
    if to.out.is_some() && written {
        reports.iter_mut().for_each(|report| report.body["out"] = json!(path));
    }
    match failed {
        Some(f) => Err(f),
        None => Ok(reports),
    }
}

fn run(args: &Args) -> Result<Report, Fail> {
    args.only(&["map", "map-id", "params", "invocation-id", "dry-run", "out", "replace-older", "json"])?;
    let to = To::of(args)?;
    let writes = to.out.is_some() || to.replace_older;
    let tool = args.positional(0).ok_or_else(|| Usage("run needs a tool id".into()))?;
    let r = registry()?;
    let spec = *r.resolve(tool).ok_or_else(|| refused(Some(tool), None, format!("There is no command called {tool}.")))?;
    no_session_command(&spec, "")?;
    let params = args.value("params").map_or(Ok(Value::Null), |p| parse_json("params", p))?;
    let invocation = match args.value("invocation-id") {
        Some(id) => Some(InvocationId::new(id).ok_or_else(|| Usage("--invocation-id must be 1 to 256 bytes".into()))?),
        None => None,
    };
    if let Some(id) = args.value("map-id") {
        if args.value("map").is_some() || args.flag("dry-run") || writes || spec.id == "map.new" {
            return Err(Usage(
                "--map-id runs a command on the map a recovery folder holds: without --map, --dry-run, --out, --replace-older or map.new".into(),
            )
            .into());
        }
        return run_on_recovered(id, &r, &spec, params, invocation.as_ref());
    }
    let map = args.value("map");
    if spec.id == "map.new" || map.is_none() {
        // Without a map: only commands that need none.
        if writes {
            return Err(Usage("--out and --replace-older say where an edited map is written: they go with --map and an edit".into()).into());
        }
        let mut s = empty_session()?;
        let outcome = invoke(&r, &mut s, &spec, params, invocation.as_ref()).map_err(|e| refusal_fail(&spec, invocation.as_ref(), &e))?;
        let mut report = outcome_report(&spec, invocation.as_ref(), &outcome, &[]);
        if spec.id == "map.new" {
            report.body["notices"] = json!(["This map was made in memory and not written anywhere: use `new --out FILE` to keep it."]);
        }
        return Ok(report);
    }
    let path = map.ok_or_else(|| Usage("--map is required".into()))?;
    let mut reports = run_on_map(path, vec![(spec, params)], invocation.as_ref(), args.flag("dry-run"), to)?;
    reports.pop().ok_or_else(|| refused(Some(spec.id), None, "the command reported nothing".into()))
}

/// The recovery folder of the map `id`, refused unless one holds it.
/// Removes recovery folders that keep nothing any more. Tidying only: what cannot be removed now is tried again next time.
fn clear_spent(app: &AppPrivate) {
    use fantasymapcraft_base::WallClock as _;
    let now = SystemWallClock.unix_ms();
    if let Ok(lock) = Name::new(fantasymapcraft_engine::LOCK_NAME) {
        let _ = app.clear_spent(&lock, &|dir| fantasymapcraft_engine::folder_is_spent(dir, now), SPENT_SETTLED, SPENT_CLEARED);
    }
}

fn recovery_folder(app: &AppPrivate, id: &str, tool: &str) -> Result<fantasymapcraft_base::io::OwnedDir, Fail> {
    let name = Name::new(id).map_err(|e| io_fail(None, &e))?;
    if !app.recoverable().map_err(|e| io_fail(None, &e))?.contains(&name) {
        return Err(refused(Some(tool), None, format!("no recovery folder holds the map {id}: see `recover --list`")));
    }
    app.recovery(&name).map_err(|e| io_fail(None, &e))
}

/// Runs `spec` on the map the recovery folder of `id` holds, as a crash or an earlier run left it
/// (the strokes it caught offered for Restore or Discard), and keeps the map there: `recover`
/// writes it to a file.
fn run_on_recovered(id: &str, r: &Registry, spec: &ToolSpec, params: Value, invocation: Option<&InvocationId>) -> Result<Report, Fail> {
    let app = AppPrivate::default_location().map_err(|e| io_fail(None, &e))?;
    let folder = recovery_folder(&app, id, spec.id)?;
    let (s, recovered) = Session::recover(folder, None, durable_options()?).map_err(|e| tool_fail(Some(spec.id), invocation, &e))?;
    let s = match s.map().map(|m| fantasymapcraft_tools::packs::host_look(m.kind())).transpose().map_err(|e| tool_fail(None, None, &e))? {
        Some(look) => s.with_look(look),
        None => s,
    };
    let mut s = with_packs(s)?.with_fonts(fantasymapcraft_tools::host_fonts()).with_nonce(session_nonce()).with_saving(saving());
    let result = invoke(r, &mut s, spec, params, invocation);
    let closed = s.close(None, &stamp()?);
    let mut report = match &result {
        Ok(outcome) => outcome_report(spec, invocation, outcome, &[]),
        Err(e) => refusal_report(spec, invocation, e),
    };
    // What the recovery found comes first, as `recover` says it: a caller must not repeat an edit
    // whose commit survived unconfirmed.
    let mut notices: Vec<Value> = recovered.report().iter().map(|m| json!(m.english())).collect();
    notices.extend(report.body["notices"].as_array().cloned().unwrap_or_default());
    report.body["recovery"] = recovery_json(&recovered);
    match closed {
        Ok(c) => notices.extend(c.notices.iter().map(|m| json!(m.english()))),
        Err(e) => notices.push(json!(e.message().english())),
    }
    notices.push(json!(format!("The map stays in its recovery folder: write it to a file with `recover --map-id {id} --out FILE`.")));
    report.body["notices"] = Value::Array(notices);
    if result.is_err() { Err(Fail::Refused(report)) } else { Ok(report) }
}

/// Refuses a command that needs what an earlier command of the same session left: `export.again`.
fn no_session_command(spec: &ToolSpec, step: &str) -> Result<(), Fail> {
    if spec.id != fantasymapcraft_engine::tools::export::AGAIN {
        return Ok(());
    }
    Err(refused(
        Some(spec.id),
        None,
        format!(
            "{step}{} repeats the last export of this session, and each command-line command runs in a session of its own, so there is none to repeat: run the export again with its parameters, or use the editor or an agent session (`mcp`)",
            spec.id
        ),
    ))
}

fn batch(args: &Args) -> Result<Report, Fail> {
    args.only(&["map", "steps", "label", "out", "replace-older", "json"])?;
    let to = To::of(args)?;
    let path = args.required("map")?;
    let steps_path = args.required("steps")?;
    let mut text = Vec::new();
    user().open_read(&request(steps_path)?).and_then(|mut s| s.read_to_end(&mut text)).map_err(|e| io_fail(None, &e))?;
    if text.len() > fantasymapcraft_engine::MAX_PARAM_BYTES as usize {
        return Err(refused(None, None, format!("{steps_path} is longer than {} bytes", fantasymapcraft_engine::MAX_PARAM_BYTES)));
    }
    let steps: Value = serde_json::from_slice(&text).map_err(|e| refused(None, None, format!("{steps_path} is not JSON: {e}")))?;
    let list = steps.as_array().ok_or_else(|| refused(None, None, "the steps must be a JSON array of {\"tool\", \"params\"}".into()))?;
    if list.is_empty() || list.len() > MAX_STEPS {
        return Err(refused(None, None, format!("a batch has 1 to {MAX_STEPS} steps")));
    }
    let r = registry()?;
    let mut resolved = Vec::new();
    for (i, step) in list.iter().enumerate() {
        let tool = step["tool"].as_str().ok_or_else(|| refused(None, None, format!("step {i} has no \"tool\"")))?;
        let spec = *r.resolve(tool).ok_or_else(|| refused(Some(tool), None, format!("step {i}: there is no command called {tool}")))?;
        if spec.id == "map.new" {
            return Err(refused(Some(spec.id), None, format!("step {i}: a batch edits the map it is given; use `new` for a new map")));
        }
        no_session_command(&spec, &format!("step {i}: "))?;
        if spec.effects.contains(Effects::WRITES_FILES) {
            // A batch is all or nothing, and a written file cannot be taken back.
            return Err(refused(
                Some(spec.id),
                None,
                format!("step {i}: {} writes a file, which a batch could not take back if a later step failed: run it on its own", spec.id),
            ));
        }
        resolved.push((spec, step.get("params").cloned().unwrap_or(Value::Null)));
    }
    let reports = run_on_map(path, resolved, None, false, to)?;
    let code = reports.iter().map(|r| r.code).max().unwrap_or(0);
    let mut notices = Vec::new();
    if args.value("label").is_some() {
        notices.push("The label has no effect here: it names a batch in a session's undo history, and the command line keeps no history between runs.");
    }
    let body = json!({
        "tool": "batch",
        "invocation": Value::Null,
        "status": match (code, reports.iter().any(|r| r.body["status"] == "committed")) {
            (0, true) => "committed",
            (0, false) => "done",
            _ => "committed_not_written",
        },
        "label": args.value("label"),
        "result": { "steps": reports.iter().map(|r| r.body.clone()).collect::<Vec<_>>() },
        "notices": notices,
    });
    Ok(Report { code, body })
}

/// `--region X,Y,W,H` as an `area` parameter.
fn region(args: &Args) -> Result<Option<Value>, Fail> {
    let Some(text) = args.value("region") else { return Ok(None) };
    let v: Vec<f64> =
        text.split(',').map(|p| p.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|_| Usage("--region is X,Y,W,H in map units".into()))?;
    let [x, y, w, h] = v.as_slice() else { return Err(Usage("--region is X,Y,W,H in map units".into()).into()) };
    Ok(Some(json!({ "x0": x, "y0": y, "x1": x + w, "y1": y + h })))
}

fn number(args: &Args, flag: &str) -> Result<Option<u32>, Fail> {
    args.value(flag).map(|v| v.parse::<u32>().map_err(|_| Fail::Usage(Usage(format!("--{flag} must be a whole number of pixels"))))).transpose()
}

/// A PNG of a preview into a [`Sink`].
fn render(args: &Args) -> Result<Report, Fail> {
    args.only(&["map", "out", "region", "px", "json"])?;
    let path = args.required("map")?;
    let out = args.required("out")?;
    let mut params = json!({});
    if let Some(area) = region(args)? {
        params["area"] = area;
    }
    if let Some(px) = number(args, "px")? {
        params["max_side"] = json!(px);
    }
    let r = registry()?;
    let spec = *r.get("render.preview").ok_or_else(|| refused(None, None, "render.preview is not registered".into()))?;
    let mut s = open_map(path)?;
    check_not_the_map(spec.id, path, out)?;
    // Looked at before the map is drawn, and written over as it was then.
    let target = user().replace_target(&request(out)?).map_err(|e| io_fail(Some(spec.id), &e))?;
    let found = no_map(&target).map_err(|why| match why {
        Unclaimed::File(e) => io_fail(Some(spec.id), &e),
        _ => refused(Some(spec.id), None, format!("{out} is a map file, which a picture does not replace: give another name.")),
    })?;
    let mut outcome = invoke(&r, &mut s, &spec, params, None).map_err(|e| refusal_fail(&spec, None, &e))?;
    let pixels = outcome.image.take().ok_or_else(|| refused(Some(spec.id), None, "the preview made no image".into()))?;
    let access = target
        .write_durable_over_with(found, |sink: &mut dyn Sink| {
            fantasymapcraft_render::write_pixels_png(pixels, sink).map_err(|e| IoRefusal::new(RefusalKind::Io, e.message().english()))
        })
        .map_err(|e| io_fail(Some(spec.id), &e))?;
    let mut report = outcome_report(&spec, None, &outcome, &s.regrouped().cloned().into_iter().chain(access.told()).collect::<Vec<_>>());
    report.body["out"] = json!(out);
    Ok(report)
}

fn export(args: &Args) -> Result<Report, Fail> {
    args.only(&["map", "format", "out", "size", "region", "json"])?;
    let path = args.required("map")?;
    let out = args.required("out")?;
    let size = number(args, "size")?;
    let mut params = json!({ "out": out });
    let tool = match args.required("format")? {
        "png" => {
            params["width"] = json!(size.unwrap_or(2048));
            "export.png"
        }
        "glb" => {
            if let Some(width) = size {
                params["width"] = json!(width);
            }
            "export.glb"
        }
        "jpg" | "jpeg" => return Err(refused(None, None, "JPG export is not offered for now (decision D30): export png or svg.".into())),
        format => {
            let tool = match format {
                "svg" => "export.svg",
                "pdf" => "export.pdf",
                "vtt" => "export.vtt",
                other => return Err(Usage(format!("--format must be png, svg, pdf, glb or vtt, not `{other}`")).into()),
            };
            if size.is_some() {
                return Err(Usage(format!("--size is for png and glb; `run {tool}` takes the sizes a {format} has")).into());
            }
            tool
        }
    };
    if let Some(area) = region(args)? {
        params["area"] = area;
    }
    let r = registry()?;
    let spec = *r.get(tool).ok_or_else(|| refused(None, None, format!("{tool} is not registered")))?;
    let mut reports = run_on_map(path, vec![(spec, params)], None, false, To::default())?;
    reports.pop().ok_or_else(|| refused(Some(tool), None, "the export reported nothing".into()))
}

fn tools(args: &Args, out: &mut dyn Write) -> Result<Report, Fail> {
    args.only(&["json"])?;
    let r = registry()?;
    if args.flag("json") {
        let list: Vec<Value> = r.all().map(|s| r.descriptor(s)).collect();
        return Ok(Report::ok(json!({ "status": "done", "tools": list })));
    }
    for s in r.all() {
        let status = s.status.note().map(|n| format!("  (not finished: {})", n.english())).unwrap_or_default();
        writeln!(out, "{:<24} {:<28} {}{status}", s.id, s.cli_name(), s.title)?;
    }
    Ok(Report::ok(json!({ "status": "done" })))
}

/// What the program is under, as its Help menu has it; with `--all` the licences and the notices of everything in it.
fn licences(args: &Args, out: &mut dyn Write) -> Result<Report, Fail> {
    args.only(&["all", "json"])?;
    let all = args.flag("all");
    let notices = if all { about::notices() } else { None };
    if args.flag("json") {
        let mut body = json!({
            "status": "done", "version": about::version(VERSION), "licence": "MIT OR Apache-2.0", "copyright": about::copyright(),
            "project": about::PROJECT, "manual": about::MANUAL, "in_short": about::IN_SHORT,
        });
        if all {
            body["texts"] = json!({ "mit": about::MIT, "apache": about::APACHE, "notices": notices });
        }
        return Ok(Report::ok(body));
    }
    writeln!(out, "FantasyMapCraft {}\n{}\n", about::version(VERSION), about::copyright())?;
    for paragraph in about::IN_SHORT {
        writeln!(out, "{paragraph}\n")?;
    }
    if all {
        writeln!(out, "{}\n\n{}\n\n{}", about::MIT, about::APACHE, notices.as_deref().unwrap_or("This build has no notices in it."))?;
    } else {
        writeln!(out, "Every licence and notice in it: fantasymapcraft-cli licences --all")?;
    }
    writeln!(out, "Project: {}\nManual: {}", about::PROJECT, about::MANUAL)?;
    Ok(Report::ok(Value::Null))
}

/// What a recovery found, as `recover` reports it: the transactions replayed, the unconfirmed ones
/// and whether a torn tail was dropped.
fn recovery_json(recovered: &fantasymapcraft_engine::Recovered) -> Value {
    let unconfirmed: Vec<Value> =
        recovered.unconfirmed.iter().map(|u| json!({ "command": u.command.get(), "invocation": u.invocation.as_ref().map(InvocationId::as_str) })).collect();
    json!({ "restored": recovered.restored, "unconfirmed": unconfirmed, "torn_tail": recovered.torn_tail })
}

fn recover(args: &Args, out: &mut dyn Write) -> Result<Report, Fail> {
    args.only(&["list", "map-id", "out", "force", "replace-older", "json"])?;
    let app = AppPrivate::default_location().map_err(|e| io_fail(None, &e))?;
    if args.flag("list") {
        let scan = app.recovery_scan().map_err(|e| io_fail(None, &e))?;
        let maps: Vec<String> = scan.maps.iter().map(|n| n.as_str().to_owned()).collect();
        if !args.flag("json") {
            for m in &maps {
                writeln!(out, "{m}")?;
            }
        }
        let mut report = json!({ "tool": "recover", "status": "done", "result": { "maps": maps } });
        if !scan.unavailable.is_empty() {
            let notices = scan.unavailable.iter().map(|(name, why)| format!("The recovery folder {name} could not be read: {why}"));
            report["notices"] = notices.collect();
        }
        return Ok(Report::ok(report));
    }
    let id = args.required("map-id")?;
    let out = args.required("out")?;
    let found = check_new(out, args.flag("force"))?;
    let folder = recovery_folder(&app, id, "recover")?;
    let (mut s, recovered) = Session::recover(folder, None, durable_options()?).map_err(|e| tool_fail(Some("recover"), None, &e))?;
    if let Err(why) = check_over(args, out, found, s.file_format()) {
        // It stays in its folder.
        let _ = s.close(None, &stamp()?);
        return Err(why);
    }
    let target = user().replace_target(&request(out)?).map_err(|e| io_fail(Some("recover"), &e))?;
    let closed = s.close_over(&target, &stamp()?, found).map_err(|e| tool_fail(Some("recover"), None, &e))?;
    if closed.saved.is_none() {
        let why = closed.notices.iter().map(Message::english).collect::<Vec<_>>().join(" ");
        return Err(refused(Some("recover"), None, format!("{out} was not written; the map stays in its recovery folder. {why}")));
    }
    let mut notices: Vec<String> = recovered.report().iter().chain(&closed.notices).map(Message::english).collect();
    if !recovered.strokes.is_empty() {
        notices.push(format!(
            "{} strokes drawn before the editor stopped are not in {out}: they wait in the recovery folder to be restored or discarded (`run brush.recovered --map-id {id}`).",
            recovered.strokes.len()
        ));
    } else if closed.recovery == Recovery::Kept {
        notices.push("The recovery folder could not be cleared; it is offered again.".into());
    } else if closed.recovery == Recovery::Incomplete {
        notices.push("The recovery folder could not be fully cleared, so the map is not offered again from it.".into());
    }
    Ok(Report::ok(json!({
        "tool": "recover",
        "status": "done",
        "result": { "map": id, "out": out, "restored": recovered.restored, "unconfirmed": recovery_json(&recovered)["unconfirmed"], "torn_tail": recovered.torn_tail },
        "notices": notices,
    })))
}

fn mcp(args: &Args) -> Result<Report, Fail> {
    args.only(&["automation-read-root", "automation-write-root", "headless", "connect", "client", "map-id", "packs", "json"])?;
    let connect = args.flag("connect");
    if connect && (args.flag("headless") || args.value("map-id").is_some()) {
        return Err(Usage("--connect works on the map open in the editor: it takes neither --headless nor --map-id".into()).into());
    }
    if !connect && args.value("client").is_some() {
        return Err(Usage("--client names this program to the editor: it goes with --connect".into()).into());
    }
    // The person who starts it may lend an agent their packs; it reads them for the session and never changes them.
    let theirs = match args.value("packs") {
        None => Vec::new(),
        Some(_) if connect => return Err(Usage("--packs goes with a session of the server's own, not with --connect: the editor has its packs".into()).into()),
        Some("mine") => packs::loaded()?.0.into_iter().filter(|p| !p.is_ours()).collect(),
        Some(_) => return Err(Usage("--packs takes `mine`: the symbol packs you added".into()).into()),
    };
    let reads: Vec<std::path::PathBuf> = args.values("automation-read-root").iter().map(std::path::PathBuf::from).collect();
    let writes: Vec<std::path::PathBuf> = args.values("automation-write-root").iter().map(std::path::PathBuf::from).collect();
    if reads.is_empty() || writes.is_empty() {
        return Err(Usage("mcp needs at least one --automation-read-root and one --automation-write-root (agents get no other file access)".into()).into());
    }
    let app = AppPrivate::default_location().map_err(|e| io_fail(Some("mcp"), &e))?;
    clear_spent(&app);
    let files = ConfinedAuthority::new(&reads, &writes, &[app.path()]).map_err(|e| io_fail(Some("mcp"), &e))?;
    if connect {
        // The editor confines this client to the same roots itself; checked here too, so a wrong
        // one is refused at the start.
        let setup = fantasymapcraft_mcp::window::Connect {
            data: || AppPrivate::default_location().ok().map(|a| a.path().to_owned()),
            files: Arc::new(files),
            client: args.value("client").map(str::to_owned),
            version: VERSION,
        };
        let stdin = std::io::BufReader::new(std::io::stdin());
        return match fantasymapcraft_mcp::window::connect(setup, stdin, std::io::stdout()) {
            // stdout carried the protocol: nothing more is printed there.
            Ok(_) => Ok(Report { code: 0, body: Value::Null }),
            Err(e) => Err(refused(Some("mcp"), None, e)),
        };
    }
    // Checked here, so a mistyped id makes no empty recovery folder.
    let reopen = match args.value("map-id") {
        Some(id) => {
            recovery_folder(&app, id, "mcp")?;
            Some(Name::new(id).map_err(|e| io_fail(Some("mcp"), &e))?)
        }
        None => None,
    };
    let recovery_app = app.clone();
    let setup = fantasymapcraft_mcp::Setup {
        files: Arc::new(files),
        recovery: Box::new(move |name| recovery_app.recovery(name)),
        durable: durable_options()?,
        stamp: stamp()?,
        nonce: session_nonce(),
        version: VERSION,
        reopen,
        packs: theirs,
    };
    let stdin = std::io::BufReader::new(std::io::stdin());
    match fantasymapcraft_mcp::serve(setup, stdin, std::io::stdout()) {
        Ok(said) => {
            for line in said {
                eprintln!("{line}");
            }
            // stdout carried the protocol: nothing more is printed there.
            Ok(Report { code: 0, body: Value::Null })
        }
        Err(e) => Err(refused(Some("mcp"), None, e)),
    }
}
