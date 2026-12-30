//! The panic hunt (architecture §3.1): every registered spec is called with adversarial parameters
//! generated from its own schema, against several sessions, each case under a deadline. A call
//! never panics or hangs; it succeeds, or it is refused with a message; a partial command never
//! succeeds. The text form also goes through the hostile-input sweep.

use std::sync::Arc;
use std::time::Duration;

use craft_testkit::deadline::with_deadline;
use craft_testkit::hostile::{HammerConfig, Rng, hammer};
use fantasymapcraft_base::{CommandId, Explain, ObjectId, TxId};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{SemanticHash, semantic_hash};
use fantasymapcraft_engine::history::{History, Origin, Step};
use fantasymapcraft_engine::{Authority, Caller, Keys, Outcome, Refusal, Registry, Session, ToolError, TxState};
use serde_json::{Map, Value, json};

mod files;
pub use files::every_file_spec_survives_bad_files_and_faults;

/// One step of a session's undo or redo stack, by its metadata and before/after semantic hashes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepSnapshot {
    pub command: CommandId,
    pub tool: &'static str,
    pub name: &'static str,
    pub origin: Origin,
    pub touched: Keys,
    pub named: Box<[ObjectId]>,
    pub before: SemanticHash,
    pub after: SemanticHash,
}

impl StepSnapshot {
    pub fn of(step: &Step) -> Self {
        Self {
            command: step.command,
            tool: step.tool,
            name: step.name,
            origin: step.origin.clone(),
            touched: step.touched.clone(),
            named: step.named.clone(),
            before: semantic_hash(step.before()),
            after: semantic_hash(step.after()),
        }
    }
}

/// A session's undo and redo history, for checking that a refused command leaves it untouched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistorySnapshot {
    pub version: u64,
    pub undo: Vec<StepSnapshot>,
    pub redo: Vec<StepSnapshot>,
}

impl HistorySnapshot {
    pub fn of(history: &History) -> Self {
        Self {
            version: history.version(),
            undo: history.undo_steps().map(StepSnapshot::of).collect(),
            redo: history.redo_steps().map(StepSnapshot::of).collect(),
        }
    }
}

/// The map (its semantic hash, committed and newest view), its undo history and its pending queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub committed: Option<SemanticHash>,
    pub view: Option<SemanticHash>,
    pub history: HistorySnapshot,
    pub pending: Vec<(TxId, TxState)>,
}

impl SessionSnapshot {
    pub fn of(session: &Session) -> Self {
        Self {
            committed: session.map().map(semantic_hash),
            view: session.view().0.map(semantic_hash),
            history: HistorySnapshot::of(session.history()),
            pending: session.pending().collect(),
        }
    }

    /// Checks that `after` still has the same document semantic hash, undo history and pending queue.
    pub fn verify_unchanged(&self, after: &Session, label: &str) -> Result<(), String> {
        let now = Self::of(after);
        if self.committed != now.committed || self.view != now.view {
            return Err(format!("{label}: refused after changing the map"));
        }
        if self.history != now.history {
            return Err(format!("{label}: refused after changing the undo history"));
        }
        if self.pending != now.pending {
            return Err(format!("{label}: refused after changing pending transactions"));
        }
        Ok(())
    }
}

/// The deepest the generator nests before it stops.
const MAX_GEN_DEPTH: u32 = 6;

fn pick<'a, T>(rng: &mut Rng, items: &'a [T]) -> &'a T {
    &items[rng.below(items.len())]
}

/// A value of any shape, small.
fn any(rng: &mut Rng, depth: u32) -> Value {
    match rng.below(if depth >= MAX_GEN_DEPTH { 5 } else { 7 }) {
        0 => Value::Null,
        1 => json!(rng.below(2) == 0),
        2 => integer(rng, None, None),
        3 => number(rng),
        4 => string(rng),
        5 => Value::Array((0..rng.below(4)).map(|_| any(rng, depth + 1)).collect()),
        _ => Value::Object((0..rng.below(4)).map(|i| (format!("k{i}"), any(rng, depth + 1))).collect()),
    }
}

fn integer(rng: &mut Rng, min: Option<i128>, max: Option<i128>) -> Value {
    let mut edges =
        vec![0i128, 1, -1, 2, 3, 255, 256, 1023, 1024, 1025, 65_536, 1 << 20, (1 << 30) - 1, 1 << 31, i64::MIN.into(), i64::MAX.into(), u64::MAX.into()];
    for b in [min, max].into_iter().flatten() {
        edges.extend([b - 1, b, b + 1]);
    }
    let n = if rng.below(4) == 0 { i128::from(rng.next_u64() >> rng.below(64)) - i128::from(rng.next_u64() >> 1) } else { *pick(rng, &edges) };
    if let Ok(n) = u64::try_from(n) {
        json!(n)
    } else if let Ok(n) = i64::try_from(n) {
        json!(n)
    } else {
        json!(n as f64)
    }
}

fn number(rng: &mut Rng) -> Value {
    let edges = [0.0, -0.0, 0.5, -1.5, 1e-300, 1e7, 1_048_575.0, 1_048_576.0, -1_048_577.0, 1e15, 1e300, -1e300, f64::MAX, f64::MIN_POSITIVE, 4.94e-324];
    if rng.below(3) == 0 { json!((rng.next_u64() % 4_000_000) as f64 / 2.0 - 1_000_000.0) } else { json!(*pick(rng, &edges)) }
}

fn string(rng: &mut Rng) -> Value {
    let edges = [
        "",
        " ",
        "a",
        "world.land",
        "world.water",
        "city.ground",
        "core",
        "parchment",
        "canvas.grid",
        "map.png",
        "Ünïcødé ✓",
        "\0",
        "../../etc/passwd",
        "a.b..c",
        "{n}",
    ];
    match rng.below(5) {
        0 => json!("x".repeat(rng.below(5000))),
        1 => json!((0..rng.below(40)).map(|_| char::from(b' ' + (rng.below(95) as u8))).collect::<String>()),
        _ => json!(*pick(rng, &edges)),
    }
}

/// The schema `#/$defs/<name>` points to.
fn resolve<'a>(schema: &'a Value, root: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
        Some(name) => &root["$defs"][name],
        None => schema,
    }
}

/// A value for `schema`: mostly of its shape, at its edges, sometimes of another shape.
fn generate(schema: &Value, root: &Value, rng: &mut Rng, depth: u32) -> Value {
    let schema = resolve(schema, root);
    if depth >= MAX_GEN_DEPTH || rng.below(30) == 0 || schema == &Value::Bool(true) {
        return any(rng, depth);
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = schema.get(key).and_then(Value::as_array).filter(|b| !b.is_empty()) {
            return generate(pick(rng, branches), root, rng, depth);
        }
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array).filter(|v| !v.is_empty()) {
        return if rng.below(5) == 0 { string(rng) } else { pick(rng, values).clone() };
    }
    if let Some(c) = schema.get("const") {
        return c.clone();
    }
    let ty = match schema.get("type") {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(ts)) if !ts.is_empty() => pick(rng, ts).as_str().unwrap_or("null").to_owned(),
        _ => return any(rng, depth),
    };
    let bound = |k: &str| schema.get(k).and_then(Value::as_f64).map(|v| v as i128);
    match ty.as_str() {
        "object" => {
            let mut out = Map::new();
            let required: Vec<&str> = schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            for (name, prop) in schema.get("properties").and_then(Value::as_object).into_iter().flatten() {
                let keep = if required.contains(&name.as_str()) { rng.below(15) != 0 } else { rng.below(3) != 0 };
                if keep {
                    out.insert(name.clone(), generate(prop, root, rng, depth + 1));
                }
            }
            if rng.below(15) == 0 {
                out.insert("unexpected".into(), any(rng, depth + 1));
            }
            Value::Object(out)
        }
        "array" => {
            let min = bound("minItems").unwrap_or(0).clamp(0, 64) as usize;
            let max = bound("maxItems").unwrap_or(64).clamp(0, 64) as usize;
            let len = match rng.below(10) {
                0 => 0,
                1 => min.saturating_sub(1),
                2 => max + 1,
                // Mostly short, in range.
                _ => min + rng.below(max.saturating_sub(min).min(7) + 1),
            };
            let prefix = schema.get("prefixItems").and_then(Value::as_array);
            (0..len)
                .map(|i| {
                    let item = prefix.and_then(|p| p.get(i)).or_else(|| schema.get("items")).unwrap_or(&Value::Bool(true));
                    generate(item, root, rng, depth + 1)
                })
                .collect()
        }
        "integer" => integer(rng, bound("minimum"), bound("maximum")),
        "number" => number(rng),
        "string" => string(rng),
        "boolean" => json!(rng.below(2) == 0),
        _ => Value::Null,
    }
}

/// Sweeps every spec against caller-provided sessions and deterministic valid cases.
pub fn every_spec_survives_adversarial_parameters_from_its_schema(
    r: &Registry,
    sessions: Vec<Session>,
    valid: Vec<(&'static str, Value)>,
    count: usize,
    deadline: Duration,
) -> Result<(), String> {
    let r = Arc::new(r.clone());
    let sessions = Arc::new(sessions);
    let ids: Vec<&'static str> = r.all().map(|s| s.id).collect();
    for (n, id) in ids.into_iter().enumerate() {
        let schema = serde_json::to_value(r.get(id).ok_or_else(|| format!("{id}: not registered"))?.params.schema())
            .map_err(|error| format!("{id}: schema: {error:?}"))?;
        let mut rng = Rng(0x5eed_0000 + n as u64);
        // The deterministic valid case against every session, then the generated ones.
        let fixed = valid.iter().filter(|(v, _)| *v == id).map(|(_, p)| p.clone());
        let cases: Vec<Value> =
            fixed.flat_map(|p| std::iter::repeat_n(p, sessions.len())).chain((0..count).map(|_| generate(&schema, &schema, &mut rng, 0))).collect();
        assert!(cases.len() > count, "{id} has no deterministic valid case");
        let mut total = Tally::default();
        for (case, params) in cases.into_iter().enumerate() {
            let (r, sessions) = (Arc::clone(&r), Arc::clone(&sessions));
            let session = case % sessions.len();
            let label = format!("{id} case {case}: {}", short(&params));
            let name = label.clone();
            let t = with_deadline(deadline, &name, move || check(&r, &sessions[session], id, params, &label))?;
            total.ran += t.ran;
            total.barred += t.barred;
        }
        if r.get(id).ok_or_else(|| format!("{id}: not registered"))?.effects.uses_files() {
            // No caller has file access yet: a command that touches files never runs.
            assert_eq!(total.ran, 0, "{id} ran without file access");
            assert!(total.barred > 0, "{id}: no case reached the file-access barrier");
        } else {
            // The hunt enters `run`, not only the refusals before it.
            assert!(total.ran > 0, "{id}: no case entered run");
        }
    }
    Ok(())
}

/// What the calls of one case came to.
#[derive(Default)]
struct Tally {
    /// Calls that entered the spec's `run`: successes, and refusals only `run` gives.
    ran: usize,
    /// Calls refused for want of file access, after their parameters were accepted.
    barred: usize,
}

/// Short enough for a label.
fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 300 { format!("{}…", &s[..s.floor_char_boundary(300)]) } else { s }
}

/// Calls `id` with `params` as JSON and as text.
fn check(r: &Registry, session: &Session, id: &'static str, params: Value, label: &str) -> Result<Tally, String> {
    let ready = r.get(id).ok_or_else(|| format!("{id}: not registered"))?.status.is_ready();
    let before = SessionSnapshot::of(session);
    let text = params.to_string();
    let mut tally = Tally::default();
    // Each call on its own copy: an edit that succeeds must leave a map that holds every check.
    let (mut a, mut b) = (session.clone(), session.clone());
    for (result, after) in [(call(r, &mut a, id, params), &a), (call_text(r, &mut b, id, &text), &b)] {
        match result {
            Ok(_) => {
                if !ready {
                    return Err(format!("{label}: a partial command succeeded"));
                }
                if !after.map().is_none_or(|m| m.validate().is_ok()) {
                    return Err(format!("{label}: the committed map is not valid"));
                }
                tally.ran += 1;
            }
            Err(refusal) => {
                if refusal.message().english().trim().is_empty() {
                    return Err(format!("{label}: refused without a message"));
                }
                if refusal.status != r.get(id).map(|s| s.status) {
                    return Err(format!("{label}: the refusal does not carry the status"));
                }
                before.verify_unchanged(after, label)?;
                // Only a spec's `run` gives these: the map or look it reads, a lower layer's
                // refusal, or its own "not yet".
                let in_run =
                    matches!(refusal.error, ToolError::NotYet { .. } | ToolError::NoMap | ToolError::NoLook | ToolError::MapOpen | ToolError::Failed(_));
                tally.ran += usize::from(in_run);
                tally.barred += usize::from(matches!(refusal.error, ToolError::NoFileAccess { .. }));
            }
        }
    }
    Ok(tally)
}

/// Sweeps caller-provided parameter text seeds against a session.
pub fn hostile_parameter_text_is_refused_or_handled(
    r: &Registry,
    session: Session,
    seeds: impl IntoIterator<Item = (&'static str, &'static str)>,
    cases: usize,
    deadline: Duration,
) {
    let r = Arc::new(r.clone());
    let session = Arc::new(session);
    for (id, seed) in seeds {
        let (r, session) = (Arc::clone(&r), Arc::clone(&session));
        let before = SessionSnapshot::of(&session);
        hammer(&HammerConfig::new(id, cases).with_timeout(deadline), seed.as_bytes(), move |bytes| {
            let Ok(text) = std::str::from_utf8(bytes) else { return };
            let mut after = session.as_ref().clone();
            if let Err(refusal) = call_text(&r, &mut after, id, text) {
                assert!(!refusal.message().english().trim().is_empty(), "{id}: refused without a message");
                assert_eq!(SessionSnapshot::of(&after), before, "{id}: refused after changing the map or its undo history");
            }
        });
    }
}

/// Runs `name` with `params` as an automation caller.
pub fn call(r: &Registry, session: &mut Session, name: &str, params: Value) -> Result<Outcome, Refusal> {
    r.invoke(session, name, params, &Authority::without_files(Caller::Mcp), &CancelToken::new(), &NoProgress)
}

/// Runs `name` with parameter text as an automation caller.
pub fn call_text(r: &Registry, session: &mut Session, name: &str, params: &str) -> Result<Outcome, Refusal> {
    r.invoke_text(session, name, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress)
}
