//! The command registry: specs registered one line per area, checked at registration, kept in id
//! order, found by id or CLI name, described for the CLI, MCP and `docs/tools.md`, and invoked with
//! their parameters bounded and checked before `run`. Adapted from storytold/craft-anything @
//! 44c89ba, `crates/engine/src/registry.rs` (`Registry`, lookup by id or CLI name, the MCP
//! descriptor), MIT OR Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: registration refuses (all or nothing per area) instead of logging and
//! skipping a bad or duplicate spec; ids are dotted and checked against their area; CLI names are
//! checked unique; specs are kept in id order whatever the registration order; no run-time tools or
//! toolsets; [`Registry::admit`] checks parameter size and nesting before parsing, then the
//! invocation ledger, then the schema's type and checks, the map's mode and the caller's file
//! authority before `run`, and admits an edit to the [`Session`]'s sequencer as a transaction
//! ([`Registry::invoke`] and [`Registry::submit`] then settle it); the descriptor carries the
//! status, modes, effects and limits.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_derive::{CancelToken, Progress};
use serde_json::{Value, json};

use fantasymapcraft_base::InvocationId;

use crate::dependents::Dependents;
use crate::error::{Refusal, RegistryError, ToolError, echo};
use crate::ledger::{InvocationKey, Seen};
use crate::session::{Admitted, HistoryAdmission, PreparedJob, Request, Session, Settled};
use crate::tool::{Area, Effects, MAX_PARAM_BYTES, Outcome, ToolSpec};
use crate::tx::Authority;

/// The longest id, in bytes.
pub const MAX_ID: usize = 64;
/// The longest title, in bytes.
pub const MAX_TITLE: usize = 80;
/// The longest summary or beginner text, in bytes.
pub const MAX_TEXT: usize = 1000;

/// Whether `id` is `<area>.<action>` or `<area>.<object>.<action>`: words of lower-case ASCII
/// letters, digits and single `_`, each starting with a letter and not ending with `_`.
pub fn valid_id(id: &str) -> bool {
    let words: Vec<&str> = id.split('.').collect();
    id.len() <= MAX_ID
        && (2..=3).contains(&words.len())
        && words.iter().all(|w| {
            w.starts_with(|c: char| c.is_ascii_lowercase())
                && !w.ends_with('_')
                && !w.contains("__")
                && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

/// Every registered command, in id order, and the dependents the commands' edits re-arrange.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    specs: BTreeMap<&'static str, ToolSpec>,
    /// CLI name to id.
    cli: BTreeMap<String, &'static str>,
    /// What re-arranges itself as edits commit ([`crate::dependents`]), set on every session this
    /// registry admits an edit to.
    dependents: Option<Arc<dyn Dependents>>,
    /// The look new maps are given ([`crate::looks::NewLook`]), set on every session this registry admits to.
    new_look: Option<crate::looks::NewLook>,
    /// The app's settings, shared by this registry's clones.
    settings: crate::settings::SettingsCell,
}

impl Registry {
    /// An empty registry.
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Every command of this crate.
    pub fn with_all_tools() -> Result<Registry, RegistryError> {
        let mut r = Registry::new();
        crate::tools::register_all(&mut r)?;
        Ok(r)
    }

    /// Registers `specs` in `area`, all or none: each id must be valid, start with the area's word
    /// and be new, as must its CLI name; texts must be present and short, limits within the
    /// ceilings, modes not empty, and the parameter schema an object schema.
    pub fn register(&mut self, area: Area, specs: &[ToolSpec]) -> Result<(), RegistryError> {
        let mut ids = BTreeMap::new();
        let mut clis = BTreeMap::new();
        for spec in specs {
            check_spec(area, spec)?;
            if self.specs.contains_key(spec.id) || ids.insert(spec.id, *spec).is_some() {
                return Err(RegistryError::Duplicate { id: spec.id });
            }
            let cli = spec.cli_name();
            if self.cli.contains_key(&cli) || clis.contains_key(&cli) {
                return Err(RegistryError::CliNameTaken { id: spec.id, cli_name: cli });
            }
            clis.insert(cli, spec.id);
        }
        self.specs.extend(ids);
        self.cli.extend(clis);
        Ok(())
    }

    /// Registers the dependents the commands' edits re-arrange ([`crate::dependents`]): every
    /// session this registry admits a command to re-arranges them from then on
    /// ([`Session::with_dependents`]), so hosts need do nothing more.
    pub fn register_dependents(&mut self, dependents: Arc<dyn Dependents>) {
        self.dependents = Some(dependents);
    }

    /// Registers the look a new map of each kind is given ([`crate::looks::NewLook`]): every session this registry
    /// admits a command to stores it with the maps `map.new` makes there.
    pub fn register_new_look(&mut self, new_look: crate::looks::NewLook) {
        self.new_look = Some(new_look);
    }

    /// The app's settings, which `settings.set` changes.
    pub fn settings(&self) -> &crate::settings::SettingsCell {
        &self.settings
    }

    /// The dependents registered, if any.
    pub fn dependents(&self) -> Option<&Arc<dyn Dependents>> {
        self.dependents.as_ref()
    }

    /// A command by id.
    pub fn get(&self, id: &str) -> Option<&ToolSpec> {
        self.specs.get(id)
    }

    /// A command by CLI name.
    pub fn by_cli_name(&self, name: &str) -> Option<&ToolSpec> {
        self.cli.get(name).and_then(|id| self.specs.get(id))
    }

    /// A command by id or CLI name.
    pub fn resolve(&self, name: &str) -> Option<&ToolSpec> {
        self.get(name).or_else(|| self.by_cli_name(name))
    }

    /// Every command, in id order.
    pub fn all(&self) -> impl Iterator<Item = &ToolSpec> {
        self.specs.values()
    }

    pub fn in_area(&self, area: Area) -> impl Iterator<Item = &ToolSpec> {
        self.specs.values().filter(move |s| s.area == area)
    }

    pub fn len(&self) -> usize {
        self.specs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }

    /// The description of one command for the CLI's `tools --json`, MCP's `tools/list` and
    /// `docs/tools.md`: names, texts, area, modes, effects with MCP's hints, status (with what is
    /// missing), limits and the parameter schema.
    pub fn descriptor(&self, spec: &ToolSpec) -> Value {
        let status = match spec.status.note() {
            None => json!({ "ready": true }),
            Some(note) => json!({ "ready": false, "partial": note.english() }),
        };
        json!({
            "id": spec.id,
            "cli_name": spec.cli_name(),
            "title": spec.title,
            "summary": spec.summary,
            "beginner": spec.beginner,
            "area": spec.area.id(),
            "modes": spec.modes.kinds(),
            "effects": spec.effects.names(),
            "status": status,
            "limits": { "max_bytes": spec.limits.max_bytes, "max_depth": spec.limits.max_depth },
            "inputSchema": spec.params.schema(),
            "annotations": {
                "title": spec.title,
                "readOnlyHint": spec.effects.read_only_hint(),
                "destructiveHint": spec.effects.destructive_hint(),
                "openWorldHint": false,
            },
        })
    }

    /// Runs the command `name` (id or CLI name) with parameters given as JSON text, as
    /// [`Registry::invoke`] does. The text is bounded (length, then nesting) before it is parsed.
    pub fn invoke_text(
        &self,
        session: &mut Session,
        name: &str,
        params: &str,
        authority: &Authority,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<Outcome, Refusal> {
        let value = self.parse_text(name, params)?;
        self.invoke(session, name, value, authority, cancel, progress)
    }

    /// Parses parameter text for the command `name`, bounded first by its spec's limits (length,
    /// then nesting, without parsing). Empty text means no parameters.
    pub fn parse_text(&self, name: &str, params: &str) -> Result<Value, Refusal> {
        let spec = self.find(name)?;
        let refuse = |error| Refusal { error, status: Some(spec.status) };
        if params.len() > spec.limits.max_bytes as usize {
            return Err(refuse(ToolError::TooLarge { max_bytes: spec.limits.max_bytes }));
        }
        text_depth(params, spec.limits.max_depth).map_err(refuse)?;
        if params.trim().is_empty() {
            Ok(Value::Null)
        } else {
            serde_json::from_str(params).map_err(|e| refuse(ToolError::BadJson { detail: echo(&e.to_string()) }))
        }
    }

    /// Refuses `params` past the limits of the command `spec`, reading no more of them than that takes: for a host that keeps
    /// calls waiting, so that it keeps none that would be refused for their size anyway.
    pub fn within_limits(&self, spec: &ToolSpec, params: &Value) -> Result<(), Refusal> {
        bound_value(params, spec.limits.max_depth, spec.limits.max_bytes).map_err(|error| Refusal { error, status: Some(spec.status) })
    }

    /// Runs the command `name` (id or CLI name) with parameters already in JSON form, bounded by
    /// the same limits as text (nesting and length written compactly, in one walk that holds at
    /// most one frame per level and stops at the first limit passed). `null` means no parameters.
    /// A refused value is dropped without recursion, however deep it is.
    ///
    /// A query runs against the newest view. An edit is admitted as a transaction and the session
    /// settles: it succeeds only once committed (§3.2).
    pub fn invoke(
        &self,
        session: &mut Session,
        name: &str,
        params: Value,
        authority: &Authority,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<Outcome, Refusal> {
        self.submit(session, name, params, &Call { invocation: None, authority, cancel, progress })
    }

    /// [`Registry::invoke`] with an optional invocation id: a retry of a committed invocation
    /// returns its original outcome and applies nothing; one of a failed or withdrawn invocation
    /// returns that refusal again (a new id tries again); a retry of a pending one settles and
    /// returns its result; one with other parameters is refused.
    pub fn submit(&self, session: &mut Session, name: &str, params: Value, call: &Call<'_>) -> Result<Outcome, Refusal> {
        let (tx, spec) = match self.admit(session, name, params, call)? {
            Admission::Done(outcome) => return Ok(*outcome),
            Admission::Pending { admitted, spec } => (admitted.tx, spec),
        };
        let status = self.get(spec).map(|s| s.status);
        // Only this transaction's settlement: other failures stay queued for `settle`.
        let settled = session.settle_until(tx);
        if let Some(s) = &settled {
            session.deliver(std::slice::from_ref(s));
        }
        match settled {
            Some(Settled::Committed(c)) => {
                let mut outcome = c.outcome;
                // The automatic settle it set off (D22, P1b-T4) is announced in this result: it
                // commits now, behind whatever else is pending, and says what it settled or why not.
                for follow in c.follow_ons {
                    let settled = session.settle_until(follow);
                    if let Some(s) = &settled {
                        session.deliver(std::slice::from_ref(s));
                    }
                    match settled {
                        Some(Settled::Committed(f)) => outcome.notices.extend(f.outcome.notices),
                        Some(Settled::Failed { error, .. } | Settled::InDoubt { error, .. }) => outcome.notices.push(
                            fantasymapcraft_base::Message::new(crate::session::AUTOMATIC_SETTLE_FAILED)
                                .with("reason", fantasymapcraft_base::Arg::Text(fantasymapcraft_base::Explain::message(&error).english())),
                        ),
                        None => {}
                    }
                }
                Ok(outcome)
            }
            Some(Settled::Failed { error, .. } | Settled::InDoubt { error, .. }) => Err(Refusal { error, status }),
            None => Err(Refusal { error: ToolError::StillPending { tx: tx.get() }, status }),
        }
    }

    /// Admits the command `name` without settling: a query runs at once ([`Admission::Done`]); an
    /// edit is checked, given a `TxId` and staged as a speculative view, and stays pending until
    /// [`Session::commit_next`] or [`Session::settle`] ([`Admission::Pending`], not success).
    ///
    /// Order: parameter size and nesting, then the invocation ledger (§3.2), then the schema and
    /// checks, the map's mode, the caller's file authority and cancellation, then `run`.
    pub fn admit(&self, session: &mut Session, name: &str, params: Value, call: &Call<'_>) -> Result<Admission, Refusal> {
        // Whatever is refused below is torn down without recursion: a value nested deeper than the
        // stack allows would overflow it when dropped the ordinary way.
        let mut owned = Dismantle(params);
        let spec = self.find(name)?;
        if let Some(d) = &self.dependents {
            session.set_dependents(d);
        }
        if let Some(n) = self.new_look {
            session.set_new_look(n);
        }
        let refuse = |error| Refusal { error, status: Some(spec.status) };
        bound_value(&owned.0, spec.limits.max_depth, spec.limits.max_bytes).map_err(refuse)?;
        // At most `max_depth` deep now, so an ordinary drop is safe.
        let params = std::mem::take(&mut owned.0);
        let params = if params.is_null() { Value::Object(serde_json::Map::new()) } else { params };
        let invocation = match call.invocation {
            None => None,
            Some(id) => {
                let fingerprint = crate::ledger::fingerprint(spec.id, &params).map_err(refuse)?;
                match session.seen(id, &fingerprint).map_err(refuse)? {
                    Seen::Committed(outcome) => return Ok(Admission::Done(outcome)),
                    Seen::Refused(error) => return Err(refuse(error)),
                    Seen::Pending(tx) => {
                        let admitted = Admitted { tx, view: session.view().1, value: json!({ "tx": tx.get(), "state": "sealed" }) };
                        return Ok(Admission::Pending { admitted, spec: spec.id });
                    }
                    Seen::Fresh => Some(InvocationKey { id: id.clone(), fingerprint }),
                }
            }
        };
        spec.params.check(&params).map_err(refuse)?;
        if let Some(map) = session.view().0
            && !spec.modes.contains(map.kind())
        {
            return Err(refuse(ToolError::WrongMode { tool: spec.id, kind: map.kind() }));
        }
        if spec.effects.uses_files() && !call.authority.may_use_files() {
            return Err(refuse(ToolError::NoFileAccess { tool: spec.id }));
        }
        if call.cancel.is_cancelled() {
            return Err(refuse(ToolError::Cancelled));
        }
        let request = Request { authority: call.authority, invocation, cancel: call.cancel, progress: call.progress };
        if let Some(direction) = crate::tools::history::direction(spec.id) {
            return match session.admit_history(spec, direction, params, request).map_err(refuse)? {
                HistoryAdmission::Done(outcome) => Ok(Admission::Done(outcome)),
                HistoryAdmission::Pending(admitted) => Ok(Admission::Pending { admitted, spec: spec.id }),
            };
        }
        if let Some(routed) = crate::tools::recovery::admit(session, spec, &params, call.authority) {
            return routed.map_err(refuse);
        }
        if let Some(saved) = crate::tools::save::admit(session, spec, &params, call.authority) {
            return saved.map(|o| Admission::Done(Box::new(o))).map_err(refuse);
        }
        if spec.id == crate::tools::settings::SET {
            return crate::tools::settings::set(&self.settings, &params).map(|o| Admission::Done(Box::new(o))).map_err(refuse);
        }
        if spec.id == crate::tools::brush::PREVIEW {
            // Staged as the next edit would be, without being admitted (§3.6 preview tokens).
            return session
                .preview(spec, &crate::tools::brush::stroke_spec(), &params, call.authority, call.cancel, call.progress)
                .map(|o| Admission::Done(Box::new(o)))
                .map_err(refuse);
        }
        if spec.effects.contains(Effects::EDITS) {
            let admitted = session.admit(spec, params, None, None, request).map_err(refuse)?;
            return Ok(Admission::Pending { admitted, spec: spec.id });
        }
        if spec.effects.contains(Effects::LONG_JOB) {
            // Memory admission (§3.3) before anything is allocated: the session is measured (a
            // measurement that does not complete refuses), then the job's bound from the measured
            // map and its parameters must fit; what the budget leaves beside it is the job's
            // allowance for the drawing it plans itself (a PNG's bands, `render::memory`). A job
            // runs on the committed map, pinned (and counted by the memory ledger) while it runs.
            let (spec, params) = self.again(session, spec, params, call.authority).map_err(refuse)?;
            let mut job = session.prepare_job(spec, params, false).map_err(refuse)?;
            return job.run(call.authority, call.cancel, call.progress).map(|o| Admission::Done(Box::new(o)));
        }
        let room = spec.effects.contains(Effects::DRAWS).then(|| session.room_to_draw());
        let mut tx = session.query_tx(spec, call.cancel, call.progress);
        tx.room = room;
        let mut outcome = (spec.run)(&mut tx, call.authority, &params).map_err(refuse)?;
        outcome.status = spec.status;
        Ok(Admission::Done(Box::new(outcome)))
    }

    /// Admits the job `name` ([`ToolSpec::runs_apart`]; a preview shows the committed map) against `session`'s memory
    /// budget and pins the committed map for it, without running it: the returned
    /// [`PreparedJob`] runs on another thread while the session goes on, and its memory stays
    /// reserved in the session's ledger until it is dropped. Its parameters are bounded and
    /// checked as [`Registry::admit`] checks them; invocation ids do not apply to jobs.
    pub fn prepare_job(&self, session: &mut Session, name: &str, params: Value, call: &Call<'_>) -> Result<PreparedJob, Refusal> {
        let mut owned = Dismantle(params);
        let spec = self.find(name)?;
        let refuse = |error| Refusal { error, status: Some(spec.status) };
        if !spec.runs_apart() || spec.id == crate::tools::map::SAVE {
            return Err(refuse(ToolError::internal("This command is not a job: run it with admit or submit.")));
        }
        bound_value(&owned.0, spec.limits.max_depth, spec.limits.max_bytes).map_err(refuse)?;
        let params = std::mem::take(&mut owned.0);
        let params = if params.is_null() { Value::Object(serde_json::Map::new()) } else { params };
        spec.params.check(&params).map_err(refuse)?;
        if let Some(map) = session.view().0
            && !spec.modes.contains(map.kind())
        {
            return Err(refuse(ToolError::WrongMode { tool: spec.id, kind: map.kind() }));
        }
        if spec.effects.uses_files() && !call.authority.may_use_files() {
            return Err(refuse(ToolError::NoFileAccess { tool: spec.id }));
        }
        if call.cancel.is_cancelled() {
            return Err(refuse(ToolError::Cancelled));
        }
        let (spec, params) = self.again(session, spec, params, call.authority).map_err(refuse)?;
        session.prepare_job(spec, params, true).map_err(refuse)
    }

    /// `export.again` as its caller's last successful export of the session, refused when there is none; any
    /// other job as it is.
    fn again<'r>(&'r self, session: &Session, spec: &'r ToolSpec, params: Value, by: &Authority) -> Result<(&'r ToolSpec, Value), ToolError> {
        if spec.id != crate::tools::export::AGAIN {
            return Ok((spec, params));
        }
        let (tool, params) = session.last_export(by).ok_or_else(crate::tools::export::nothing_yet)?;
        Ok((self.get(tool).ok_or(ToolError::internal("The last export's command is not registered."))?, params))
    }

    fn find(&self, name: &str) -> Result<&ToolSpec, Refusal> {
        self.resolve(name).ok_or_else(|| Refusal { error: ToolError::UnknownTool { name: echo(name) }, status: None })
    }
}

/// How a command is called, besides its name and parameters.
#[derive(Clone, Copy)]
pub struct Call<'a> {
    /// The caller's request id, for deduplication (§3.2); `None` for none.
    pub invocation: Option<&'a InvocationId>,
    pub authority: &'a Authority,
    pub cancel: &'a CancelToken,
    pub progress: &'a dyn Progress,
}

/// What [`Registry::admit`] came to.
#[derive(Clone, Debug)]
pub enum Admission {
    /// A query's result, an undo that withdrew a pending transaction, or a committed (or done)
    /// invocation's original outcome.
    Done(Box<Outcome>),
    /// An edit admitted and staged (or the pending invocation a retry attached to): not success.
    Pending { admitted: Admitted, spec: &'static str },
}

fn check_spec(area: Area, spec: &ToolSpec) -> Result<(), RegistryError> {
    if !valid_id(spec.id) {
        return Err(RegistryError::BadId { id: echo(spec.id) });
    }
    if spec.id.split('.').next() != Some(area.id()) || spec.area != area {
        return Err(RegistryError::WrongArea { id: spec.id, area: area.id() });
    }
    for (field, text, max) in [("title", spec.title, MAX_TITLE), ("summary", spec.summary, MAX_TEXT), ("beginner", spec.beginner, MAX_TEXT)] {
        if text.trim().is_empty() || text.len() > max {
            return Err(RegistryError::BadText { id: spec.id, field });
        }
    }
    if let crate::Status::Partial { what } = spec.status
        && (what.trim().is_empty() || what.len() > MAX_TEXT)
    {
        return Err(RegistryError::BadText { id: spec.id, field: "status" });
    }
    if !spec.limits.is_valid() {
        return Err(RegistryError::BadLimits { id: spec.id });
    }
    if spec.modes.is_empty() {
        return Err(RegistryError::NoModes { id: spec.id });
    }
    let schema = spec.params.schema();
    if schema.as_object().and_then(|o| o.get("type")) != Some(&json!("object")) || !crate::schema::supported(schema.as_value()) {
        return Err(RegistryError::BadSchema { id: spec.id });
    }
    Ok(())
}

/// Refuses JSON text that nests arrays and objects deeper than `max`, without parsing it: brackets
/// outside strings are counted (a malformed text is left for the parser to refuse).
fn text_depth(text: &str, max: u8) -> Result<(), ToolError> {
    let (mut depth, mut in_string, mut escaped) = (0u32, false, false);
    for b in text.bytes() {
        if in_string {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > u32::from(max) {
                    return Err(ToolError::TooDeep { max_depth: max });
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

/// A value that is torn down without recursion when dropped (see [`dismantle`]).
struct Dismantle(Value);

impl Drop for Dismantle {
    fn drop(&mut self) {
        dismantle(std::mem::take(&mut self.0));
    }
}

/// Drops `value` one level at a time, so its nesting never reaches the call stack. Its children
/// are moved onto a heap stack, which holds no more than the value itself did.
fn dismantle(value: Value) {
    let mut stack = vec![value];
    while let Some(v) = stack.pop() {
        match v {
            Value::Array(a) => stack.extend(a),
            Value::Object(o) => stack.extend(o.into_iter().map(|(_, v)| v)),
            _ => {}
        }
    }
}

/// One open array or object of the walk in [`bound_value`], and whether its next child is the
/// first.
enum Frame<'a> {
    Array(std::slice::Iter<'a, Value>, bool),
    Object(serde_json::map::Iter<'a>, bool),
}

/// Refuses a value that nests arrays and objects deeper than `max_depth`, or is longer than
/// `max_bytes` written as compact JSON. One walk with at most one frame per level, stopping at
/// the first limit passed, so it allocates nothing in proportion to the value; scalars and keys
/// are measured by writing them to a counter (they do not nest).
pub(crate) fn bound_value(value: &Value, max_depth: u8, max_bytes: u32) -> Result<(), ToolError> {
    let max_bytes = max_bytes.min(MAX_PARAM_BYTES);
    let mut bytes = 0u64;
    let mut add = |n: u64| {
        bytes = bytes.saturating_add(n);
        if bytes > u64::from(max_bytes) { Err(ToolError::TooLarge { max_bytes }) } else { Ok(()) }
    };
    let mut stack: Vec<Frame<'_>> = Vec::with_capacity(usize::from(max_depth) + 1);
    let mut next = Some(value);
    loop {
        if let Some(v) = next.take() {
            match v {
                Value::Array(a) => {
                    add(2)?;
                    stack.push(Frame::Array(a.iter(), true));
                }
                Value::Object(o) => {
                    add(2)?;
                    stack.push(Frame::Object(o.iter(), true));
                }
                scalar => add(written_len(scalar))?,
            }
            if stack.len() > usize::from(max_depth) {
                return Err(ToolError::TooDeep { max_depth });
            }
        }
        let Some(frame) = stack.last_mut() else { return Ok(()) };
        match frame {
            Frame::Array(items, first) => match items.next() {
                Some(child) => {
                    add(u64::from(!*first))?;
                    *first = false;
                    next = Some(child);
                }
                None => {
                    stack.pop();
                }
            },
            Frame::Object(entries, first) => match entries.next() {
                Some((key, child)) => {
                    // The key, a colon, and a comma before every entry but the first.
                    add(written_len_str(key) + 1 + u64::from(!*first))?;
                    *first = false;
                    next = Some(child);
                }
                None => {
                    stack.pop();
                }
            },
        }
    }
}

/// The compact JSON length of a scalar.
fn written_len(scalar: &Value) -> u64 {
    match scalar {
        Value::String(s) => written_len_str(s),
        other => {
            let mut c = Counter(0);
            // Writing a scalar to a counter cannot fail, and does not recurse.
            let _ = serde_json::to_writer(&mut c, other);
            c.0
        }
    }
}

/// The JSON length of the string `s`, quotes and escapes included.
fn written_len_str(s: &str) -> u64 {
    let mut c = Counter(0);
    let _ = serde_json::to_writer(&mut c, s);
    c.0
}

/// Counts the bytes written to it.
struct Counter(u64);

impl std::io::Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(u64::try_from(buf.len()).unwrap_or(u64::MAX));
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
