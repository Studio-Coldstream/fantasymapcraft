//! The record rules of R4 plan §3.5 as the tool runs them at `accept`, `build` and `check <pack>`
//! (X1 later runs them in `cargo xtask assets` and the gate), and what they share: a refusal
//! names its rule, what it is about and why; the origin scan (rule 5); repository paths (rule 8);
//! and TOML records written one way.
//!
//! | # | [`Rule`] | Here |
//! |---|---|---|
//! | 1 | append-only | against a base commit when `--base` is given (otherwise reported as not run); snapshot and sheet names equal their hashes always |
//! | 2 | binding | each file's bytes, and its ledger entry, are its newest receipt's |
//! | 3 | progression | receipt ids and each path's revisions run 1, 2, 3 …; a path keeps its kind; one identity, one output |
//! | 4 | coverage | every pack file but `ledger.toml` has one entry with its hash and an allowed licence |
//! | 5 | origin | only the four kinds, each where §3.3's kind table puts it; no record or hand-written file names a model or a prompt |
//! | 6 | rebuild | generated and derived files rebuild to their approved bytes |
//! | 7 | visible | approvals name who gave them and their evidence; an owner's names a sheet |
//! | 8 | inputs | paths relative, plain, without links, under the policy's input roots |
//! | 9 | readable | the pack reads through `pack::Pack` with the default limits |
//!
//! The origin scan reads keys (and `kind`), not free text: a `method` or an author naming an image
//! model is the reviewers' to catch.
//!
//! Not here: `ATTRIBUTION.md`'s coverage of `packs/` and `pipelines/` (rule 4's second half) and
//! the report of new approvals in `target/assets/report.md` (rule 7's), which are X1's.

use std::fmt;

use serde::Serialize;

use crate::Error;

/// A rule of R4 plan §3.5 (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    AppendOnly,
    Binding,
    Progression,
    Coverage,
    Origin,
    Rebuild,
    Visible,
    Inputs,
    Readable,
}

impl Rule {
    /// Every rule, in the plan's order.
    pub const ALL: [Rule; 9] =
        [Rule::AppendOnly, Rule::Binding, Rule::Progression, Rule::Coverage, Rule::Origin, Rule::Rebuild, Rule::Visible, Rule::Inputs, Rule::Readable];

    /// Its number in R4 plan §3.5.
    pub fn number(self) -> u8 {
        match self {
            Rule::AppendOnly => 1,
            Rule::Binding => 2,
            Rule::Progression => 3,
            Rule::Coverage => 4,
            Rule::Origin => 5,
            Rule::Rebuild => 6,
            Rule::Visible => 7,
            Rule::Inputs => 8,
            Rule::Readable => 9,
        }
    }

    /// The rule in words.
    pub fn name(self) -> &'static str {
        match self {
            Rule::AppendOnly => "records are append-only",
            Rule::Binding => "approved means this exact output",
            Rule::Progression => "revisions run in order; one identity, one output",
            Rule::Coverage => "every file has its entry",
            Rule::Origin => "code-drawn or hand-made only",
            Rule::Rebuild => "it rebuilds to its approved bytes",
            Rule::Visible => "approvals are visible",
            Rule::Inputs => "inputs under the input roots",
            Rule::Readable => "the pack reads",
        }
    }
}

/// A rule broken: which, by what (a path, a receipt), and why, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub rule: Rule,
    pub subject: String,
    pub detail: String,
}

impl Refusal {
    pub fn new(rule: Rule, subject: impl Into<String>, detail: impl Into<String>) -> Refusal {
        Refusal { rule, subject: subject.into(), detail: detail.into() }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: rule {} ({}): {}", self.subject, self.rule.number(), self.rule.name(), self.detail)
    }
}

/// Each rule held, broken (with its count) or not run (with why), then every refusal.
pub fn lines(refusals: &[Refusal], not_run: &[(Rule, String)]) -> Vec<String> {
    let mut lines = Vec::new();
    for rule in Rule::ALL {
        let n = refusals.iter().filter(|r| r.rule == rule).count();
        let verdict = match not_run.iter().find(|(r, _)| *r == rule) {
            Some((_, why)) if n == 0 => format!("not run: {why}"),
            Some((_, why)) => format!("FAILS ({n}); in part not run: {why}"),
            None if n == 0 => "holds".to_owned(),
            None => format!("FAILS ({n})"),
        };
        lines.push(format!("  rule {} ({}): {verdict}", rule.number(), rule.name()));
    }
    lines.extend(refusals.iter().map(Refusal::to_string));
    lines
}

/// Keys no record may have (rule 5, D77): a key containing `model` or `prompt` anywhere in it, or
/// one of these, names an image model's inputs.
pub const ORIGIN_KEYS: &[&str] = &[
    // sorted
    "checkpoint",
    "diffusion",
    "img2img",
    "init_image",
    "lora",
    "reference_image",
    "sampler",
    "source_image",
    "txt2img",
];

/// The kinds of origin a record may name (R4 plan §3.3; D77: there are no others).
pub const KINDS: [&str; 4] = ["generated", "authored", "derived", "preview"];

/// R4 plan §3.3's kind table, by where a file is in its pack: `pack.toml` by name, the rest by
/// folder, each with the kinds a file there may have; brushes and papers are written by hand (M3). A path in no row has no kind (rule 5).
/// Previews are not here: they have no receipt.
pub const KIND_TABLE: [(&str, &[&str]); 8] = [
    ("pack.toml", &["authored"]),
    ("brushes/", &["authored"]),
    ("looks/", &["authored"]),
    ("palettes/", &["authored", "derived"]),
    ("papers/", &["authored"]),
    ("styles/", &["authored"]),
    ("symbols/", &["generated"]),
    ("themes/", &["authored"]),
];

/// Whether a `kind` file may be at the pack path `path`, by [`KIND_TABLE`]; `Err` says why not,
/// naming the table.
pub fn kind_fits(path: &str, kind: &str) -> Result<(), String> {
    let row = KIND_TABLE.iter().find(|(at, _)| if at.ends_with('/') { path.starts_with(at) } else { path == *at });
    match row {
        Some((_, kinds)) if kinds.contains(&kind) => Ok(()),
        Some((at, kinds)) => Err(format!("a `{kind}` file, but R4 plan §3.3's kind table gives `{at}` only {}", kinds.join(" or "))),
        None => Err(format!("in no row of R4 plan §3.3's kind table ({}), so of no kind", KIND_TABLE.iter().map(|(at, _)| *at).collect::<Vec<_>>().join(", "))),
    }
}

/// What a file must be to be approved (at `accept`) and, when written by hand, to build:
/// a text file (`.toml`, `.svg`) holds no carriage return, since git stores text with LF line
/// endings and a fresh checkout would not have the approved bytes (rule 2); a `.toml` file reads
/// as TOML (rule 9) and none of its keys names an image model's input (rule 5). `path` names the
/// file in the refusals.
pub fn approvable(path: &str, bytes: &[u8], out: &mut Vec<Refusal>) {
    let toml = path.ends_with(".toml");
    if (toml || path.ends_with(".svg")) && bytes.contains(&b'\r') {
        out.push(Refusal::new(
            Rule::Binding,
            path,
            "holds a carriage return: git keeps text with LF line endings, so a fresh checkout would not have the approved bytes; save it with LF line endings",
        ));
    }
    if toml {
        match std::str::from_utf8(bytes).ok().map(toml::from_str::<toml::Table>) {
            Some(Ok(table)) => origin(&toml::Value::Table(table), path, false, out),
            Some(Err(e)) => out.push(Refusal::new(Rule::Readable, path, format!("not TOML: {}", e.message()))),
            None => out.push(Refusal::new(Rule::Readable, path, "not UTF-8 text")),
        }
    }
}

/// How deep a record's tables and arrays may nest before the scan stops and refuses it.
const MAX_DEPTH: usize = 16;

/// Rule 5 over a record read as TOML (a ledger, an approvals file, a snapshot): every key that
/// names an image model's inputs is refused, and, when `kinds` is set, every `kind` that is not
/// one of [`KINDS`]. `subject` names the record; each refusal adds where in it.
pub fn origin(value: &toml::Value, subject: &str, kinds: bool, out: &mut Vec<Refusal>) {
    scan(value, subject, String::new(), kinds, 0, out);
}

fn scan(value: &toml::Value, subject: &str, at: String, kinds: bool, depth: usize, out: &mut Vec<Refusal>) {
    if depth > MAX_DEPTH {
        out.push(Refusal::new(Rule::Readable, subject, format!("{at}: nested more than {MAX_DEPTH} deep")));
        return;
    }
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                let here = if at.is_empty() { key.clone() } else { format!("{at}.{key}") };
                let lower = key.to_ascii_lowercase();
                if lower.contains("model") || lower.contains("prompt") || ORIGIN_KEYS.contains(&lower.as_str()) {
                    out.push(Refusal::new(
                        Rule::Origin,
                        subject,
                        format!("`{here}` names an image model's input; pack art is code-drawn or made by hand (D77)"),
                    ));
                }
                if kinds && key == "kind" {
                    match value.as_str() {
                        Some(kind) if KINDS.contains(&kind) => {}
                        other => out.push(Refusal::new(
                            Rule::Origin,
                            subject,
                            format!(
                                "`{here}` is {}: of unknown origin; the kinds are {}",
                                other.map_or("not a name".into(), |k| format!("`{k}`")),
                                KINDS.join(", ")
                            ),
                        )),
                    }
                }
                scan(value, subject, here, kinds, depth + 1, out);
            }
        }
        toml::Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                scan(item, subject, format!("{at}[{i}]"), kinds, depth + 1, out);
            }
        }
        _ => {}
    }
}

/// The longest repository path a record or an argument may name, in bytes.
pub const MAX_PATH: usize = 256;

/// Rule 8's form of a path: relative, `/`-separated, each component a plain name (not empty,
/// `.` or `..`, no `\`, `:` or control character), at most [`MAX_PATH`] bytes. `Err` says why.
pub fn plain_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_PATH {
        return Err(format!("a path is 1 to {MAX_PATH} bytes"));
    }
    if path.starts_with('/') {
        return Err("an absolute path".into());
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("`{component}` is not a plain name"));
        }
        if component.chars().any(|c| c == '\\' || c == ':' || c.is_control()) {
            return Err(format!("`{component}` holds `\\`, `:` or a control character"));
        }
    }
    Ok(())
}

/// `value` with every table's keys in byte order, all the way down, so it writes one way whatever
/// order its maps keep.
pub fn sorted(value: toml::Value) -> toml::Value {
    match value {
        toml::Value::Table(table) => {
            let mut entries: Vec<(String, toml::Value)> = table.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            toml::Value::Table(entries.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        toml::Value::Array(items) => toml::Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// `record` as one `[[array]]` table: its fields in `order` (each present one on its own line, a
/// nested table written inline with its keys sorted), then a blank line. A field not in `order`
/// is refused, so nothing is written twice or left out.
pub fn record(array: &str, record: &impl Serialize, order: &[&str]) -> Result<String, Error> {
    let encode = |e: &dyn fmt::Display| Error::Encode(format!("a [[{array}]] record could not be written: {e}"));
    let toml::Value::Table(mut table) = toml::Value::try_from(record).map_err(|e| encode(&e))? else {
        return Err(encode(&"not a table"));
    };
    let mut out = format!("[[{array}]]\n");
    for &key in order {
        if let Some(value) = table.remove(key) {
            out.push_str(&format!("{key} = {}\n", sorted(value)));
        }
    }
    if let Some(key) = table.keys().next() {
        return Err(encode(&format!("the field `{key}` has no place")));
    }
    out.push('\n');
    Ok(out)
}
