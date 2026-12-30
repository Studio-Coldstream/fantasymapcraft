//! `licences`: every licence expression in the resolved graph is allowed by our list (architecture
//! §8.3, decision D38).
//!
//! An expression passes when every identifier in it is on the list. An expression with `OR` whose
//! other alternatives aren't also passes when [`CHOICES`] records, for that crate at that exact
//! version, which alternative we use: the choice must be one alternative of the crate's real
//! expression and wholly on the list. Identifiers off the list never join it this way. A choice for
//! a crate or version not in the graph, or for an expression that needs none, fails, so a version
//! bump needs a new entry after its expression is read again.
//!
//! cargo-deny accepts `A OR B` when one side is allowed; this check requires that side to be
//! recorded. The list is `deny.toml`'s `[licenses] allow`, with its per-crate `exceptions`, so
//! cargo-deny and this check share one policy; AGENTS.md "## This repository" must name every
//! identifier on it. The graph is every target of `deny.toml`'s `[graph]`, with all features, and
//! includes dev, build and tool dependencies. There is no local bypass.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::metadata::{self, DenyConfig, array, str_of};

/// The recorded `OR` choices: one entry per crate and exact version.
pub const CHOICES: &str = "third_party/licence-choices.toml";

/// Alternatives an expression may expand to before it is refused as too complex to review.
const MAX_ALTERNATIVES: usize = 64;
/// Brackets an expression may nest before it is refused, so a hostile expression can't exhaust
/// the stack.
const MAX_DEPTH: usize = 16;

pub fn run(root: &Path) -> bool {
    let deny = match metadata::deny_config(root) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("licences: {e}");
            return false;
        }
    };
    let mut problems = Vec::new();
    match std::fs::read_to_string(root.join("AGENTS.md")) {
        Ok(agents) => problems.extend(undeclared(&agents, &deny)),
        Err(e) => problems.push(format!("can't read AGENTS.md: {e}")),
    }
    let choices = match choices(root) {
        Ok(c) => c,
        Err(errors) => {
            problems.extend(errors);
            Vec::new()
        }
    };
    let meta = match metadata::load_resolved(root, &deny) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("licences: {e}");
            return false;
        }
    };
    let (checked, found) = check(&meta, &deny, &choices);
    problems.extend(found);
    if problems.is_empty() {
        println!("licences: ok ({checked} packages, {} targets, every expression allowed; {} recorded OR choice(s))", deny.targets.len(), choices.len());
        return true;
    }
    for p in &problems {
        eprintln!("licences: {p}");
    }
    eprintln!(
        "licences: {} problem(s). An identifier joins the list only if it is on standards/licences.md and AGENTS.md declares it; \
         an OR expression may pass on an alternative wholly on the list, recorded in {CHOICES}.",
        problems.len()
    );
    false
}

/// The packages of the resolved graph in `meta` checked against the list and the choices: how many
/// were checked, and every problem. Every expression must parse, whether or not it needs a choice.
/// `notices` runs this too and writes nothing while it finds a problem.
pub fn check(meta: &Value, deny: &DenyConfig, choices: &[Choice]) -> (usize, Vec<String>) {
    let ids: BTreeSet<&str> = array(&meta["resolve"], "nodes").map(|n| str_of(n, "id")).collect();
    let packages: Vec<&Value> = array(meta, "packages").filter(|p| ids.contains(str_of(p, "id"))).collect();
    let mut problems = Vec::new();
    for p in &packages {
        let (name, version) = (str_of(p, "name"), str_of(p, "version"));
        let label = format!("{name} {version}");
        let Some(expr) = p["license"].as_str() else {
            problems.push(format!("{label}: no SPDX licence expression (only a licence file); it needs a review before it may enter"));
            continue;
        };
        if let Err(e) = alternatives(expr) {
            problems.push(format!("{label}: \"{expr}\" is not a valid SPDX expression: {e}"));
            continue;
        }
        let bad: Vec<String> = identifiers(expr).into_iter().filter(|id| !allowed(deny, name, id)).collect();
        let choice = choice_for(choices, name, version);
        match (bad.is_empty(), choice) {
            (true, None) => {}
            (true, Some(_)) => {
                problems.push(format!("{label}: every identifier of \"{expr}\" is on our list, so it needs no choice; remove its entry from {CHOICES}"))
            }
            (false, Some(c)) => problems.extend(choice_problems(deny, &label, name, expr, c)),
            (false, None) => {
                let mut msg = format!("{label}: \"{expr}\" contains {} not on our list", bad.join(", "));
                let others: Vec<&str> = choices.iter().filter(|c| c.name == name).map(|c| c.version.as_str()).collect();
                if !others.is_empty() {
                    msg.push_str(&format!(
                        "; {CHOICES} has a choice for {name} {} only, and each version needs its own entry, made after reading its expression",
                        others.join(", ")
                    ));
                } else if let Some(alt) = alternatives(expr).ok().and_then(|alts| alts.into_iter().find(|a| a.iter().all(|id| allowed(deny, name, id)))) {
                    msg.push_str(&format!(
                        "; its alternative \"{}\" is wholly on our list: to use it under that, record the choice in {CHOICES} (D38)",
                        join(&alt)
                    ));
                }
                problems.push(msg);
            }
        }
    }
    for c in choices {
        if !packages.iter().any(|p| str_of(p, "name") == c.name && str_of(p, "version") == c.version) {
            problems.push(format!(
                "{CHOICES}: {} {} is not in the dependency graph; remove the entry, or for a new version read its expression and record it anew",
                c.name, c.version
            ));
        }
    }
    (packages.len(), problems)
}

/// Why `choice` doesn't make the expression `expr` of the package `label` (crate `krate`) allowed.
fn choice_problems(deny: &DenyConfig, label: &str, krate: &str, expr: &str, choice: &Choice) -> Vec<String> {
    let chosen = match alternatives(&choice.licence) {
        Ok(alts) if alts.len() == 1 => alts.into_iter().next().unwrap_or_default(),
        Ok(_) => return vec![format!("{label}: {CHOICES} chooses \"{}\", which is not a single alternative (it has OR)", choice.licence)],
        Err(e) => return vec![format!("{label}: {CHOICES} chooses \"{}\", which can't be read: {e}", choice.licence)],
    };
    let mut problems = Vec::new();
    match alternatives(expr) {
        Ok(alts) if alts.contains(&chosen) => {}
        Ok(alts) => {
            let alts: Vec<String> = alts.iter().map(|a| format!("\"{}\"", join(a))).collect();
            problems.push(format!(
                "{label}: {CHOICES} chooses \"{}\", which is not an alternative of \"{expr}\" (its alternatives: {})",
                choice.licence,
                alts.join(", ")
            ));
        }
        Err(e) => problems.push(format!("{label}: \"{expr}\" can't be read: {e}")),
    }
    let off: Vec<&str> = chosen.iter().filter(|id| !allowed(deny, krate, id)).map(String::as_str).collect();
    if !off.is_empty() {
        problems.push(format!("{label}: {CHOICES} chooses \"{}\", but {} is not on our list; a choice never adds to the list", choice.licence, off.join(", ")));
    }
    if !choice.copyright.is_empty() && !chosen.contains("MIT") {
        problems.push(format!("{label}: {CHOICES} records `copyright` lines, but they are only for an MIT choice"));
    }
    for id in chosen.iter().filter(|id| template(id).is_none()) {
        problems.push(format!(
            "{label}: {CHOICES} chooses \"{}\", but there is no canonical template for {id}; add one (TEMPLATES in xtask/src/licences.rs)",
            choice.licence
        ));
    }
    problems
}

fn join(alternative: &BTreeSet<String>) -> String {
    alternative.iter().map(String::as_str).collect::<Vec<_>>().join(" AND ")
}

fn allowed(deny: &DenyConfig, krate: &str, id: &str) -> bool {
    deny.allow.iter().any(|a| a == id) || deny.exceptions.iter().any(|(c, ids)| c == krate && ids.iter().any(|a| a == id))
}

/// One recorded `OR` choice (D38).
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The crate's name.
    pub name: String,
    /// Its exact version.
    pub version: String,
    /// The alternative we use it under, one `OR` branch of its expression ("Apache-2.0").
    pub licence: String,
    /// The licence files that hold the chosen licence's text, as `notices` names the package's
    /// files ("LICENSE-APACHE"), each with the SHA-256 of its reviewed text (`sha256sum`, CRLF
    /// read as LF); only these, with the package's NOTICE and COPYRIGHT files, go into `NOTICE`.
    pub files: Vec<ChosenFile>,
    /// For an MIT choice, the copyright lines its licence file holds, exactly and in order, as
    /// reviewed when the entry was added; nothing else may stand before the terms.
    pub copyright: Vec<String>,
    /// Why, in one line.
    pub reason: String,
}

/// A licence file a choice ships, pinned to the text that was reviewed.
#[derive(Debug, Clone, PartialEq)]
pub struct ChosenFile {
    pub path: String,
    /// 64 lower-case hexadecimal digits.
    pub sha256: String,
}

/// A recorded copyright line within the limits: it starts with "Copyright", is printable ASCII and
/// is at most [`MAX_COPYRIGHT_LINE`] characters. Its content is what a reviewer approved; these
/// limits only keep it reviewable.
fn copyright_line_ok(line: &str) -> bool {
    line.starts_with("Copyright") && line.len() <= MAX_COPYRIGHT_LINE && line.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// The choice recorded for this crate at this exact version.
pub fn choice_for<'a>(choices: &'a [Choice], name: &str, version: &str) -> Option<&'a Choice> {
    choices.iter().find(|c| c.name == name && c.version == version)
}

/// [`CHOICES`], read and checked for shape.
pub fn choices(root: &Path) -> Result<Vec<Choice>, Vec<String>> {
    let text = std::fs::read_to_string(root.join(CHOICES)).map_err(|e| vec![format!("can't read {CHOICES}: {e}")])?;
    parse_choices(&text)
}

fn parse_choices(text: &str) -> Result<Vec<Choice>, Vec<String>> {
    let table: toml::Table = toml::from_str(text).map_err(|e| vec![format!("{CHOICES}: {e}")])?;
    let mut problems = Vec::new();
    let mut out: Vec<Choice> = Vec::new();
    if let Some(key) = table.keys().find(|k| *k != "choice") {
        problems.push(format!("{CHOICES}: unknown key `{key}` (entries are [[choice]] tables)"));
    }
    let entries = match table.get("choice") {
        None => Vec::new(),
        Some(toml::Value::Array(a)) => a.clone(),
        Some(_) => return Err(vec![format!("{CHOICES}: `choice` must be an array of tables ([[choice]])")]),
    };
    for (i, e) in entries.iter().enumerate() {
        let mut missing = Vec::new();
        let mut field = |key: &str| match e.get(key).and_then(toml::Value::as_str) {
            Some(v) if !v.trim().is_empty() => v.trim().to_string(),
            _ => {
                missing.push(format!("{CHOICES}: choice {}: `{key}` is missing or empty", i + 1));
                String::new()
            }
        };
        let (name, version, licence, reason) = (field("crate"), field("version"), field("licence"), field("reason"));
        let mut copyright = Vec::new();
        match e.get("copyright") {
            None => {}
            Some(toml::Value::Array(lines)) => {
                for line in lines {
                    match line.as_str() {
                        Some(l) if copyright_line_ok(l) => copyright.push(l.to_string()),
                        _ => missing.push(format!(
                            "{CHOICES}: choice {}: each `copyright` line must start with \"Copyright\", be printable ASCII and at most {MAX_COPYRIGHT_LINE} characters",
                            i + 1
                        )),
                    }
                }
                if copyright.len() > MAX_COPYRIGHT_LINES {
                    missing.push(format!("{CHOICES}: choice {}: more than {MAX_COPYRIGHT_LINES} `copyright` lines", i + 1));
                }
            }
            Some(_) => missing.push(format!("{CHOICES}: choice {}: `copyright` must be a list of lines", i + 1)),
        }
        let mut files = Vec::new();
        for f in e.get("files").and_then(toml::Value::as_array).into_iter().flatten() {
            let path = f.get("path").and_then(toml::Value::as_str).filter(|p| !p.trim().is_empty());
            let sha256 =
                f.get("sha256").and_then(toml::Value::as_str).filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            match (path, sha256) {
                (Some(path), Some(sha256)) => files.push(ChosenFile { path: path.into(), sha256: sha256.into() }),
                _ => missing.push(format!("{CHOICES}: choice {}: each of `files` needs a `path` and a `sha256` of 64 lower-case hex digits", i + 1)),
            }
        }
        if files.is_empty() {
            missing.push(format!("{CHOICES}: choice {}: `files` must name the chosen licence's text files", i + 1));
        }
        if !missing.is_empty() {
            problems.extend(missing);
            continue;
        }
        if choice_for(&out, &name, &version).is_some() {
            problems.push(format!("{CHOICES}: {name} {version} has more than one entry"));
            continue;
        }
        out.push(Choice { name, version, licence, files, copyright, reason });
    }
    if problems.is_empty() { Ok(out) } else { Err(problems) }
}

/// Every identifier of an SPDX expression: `A WITH B` is one identifier, `AND`, `OR` and brackets
/// are dropped, the legacy `A/B` form is split, and `X+` counts as `X` (licences.md, MPL-2.0).
pub fn identifiers(expr: &str) -> Vec<String> {
    let spaced = expr.replace(['(', ')'], " ").replace('/', " OR ");
    let mut out: Vec<String> = Vec::new();
    let mut tokens = spaced.split_whitespace().peekable();
    while let Some(t) = tokens.next() {
        if t.eq_ignore_ascii_case("AND") || t.eq_ignore_ascii_case("OR") {
            continue;
        }
        let id = t.trim_end_matches('+').to_string();
        if tokens.peek().is_some_and(|n| n.eq_ignore_ascii_case("WITH")) {
            tokens.next();
            let exception = tokens.next().unwrap_or_default();
            out.push(format!("{id} WITH {exception}"));
        } else {
            out.push(id);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The alternatives of an SPDX expression: each is the set of identifiers that together grant
/// it, so `(MIT OR Apache-2.0) AND Unicode-3.0` has `{MIT, Unicode-3.0}` and
/// `{Apache-2.0, Unicode-3.0}`. `AND` binds tighter than `OR`; identifiers read as in
/// [`identifiers`].
pub fn alternatives(expr: &str) -> Result<Vec<BTreeSet<String>>, String> {
    let spaced = expr.replace('(', " ( ").replace(')', " ) ").replace('/', " OR ");
    let mut p = Parser { tokens: spaced.split_whitespace().collect(), pos: 0, depth: 0 };
    if p.tokens.is_empty() {
        return Err("empty expression".into());
    }
    let alts = p.or()?;
    match p.tokens.get(p.pos) {
        None => Ok(alts),
        Some(t) => Err(format!("unexpected `{t}`")),
    }
}

struct Parser<'a> {
    tokens: Vec<&'a str>,
    pos: usize,
    /// Open brackets around the current position.
    depth: usize,
}

impl Parser<'_> {
    fn peek_is(&self, word: &str) -> bool {
        self.tokens.get(self.pos).is_some_and(|t| t.eq_ignore_ascii_case(word))
    }

    fn or(&mut self) -> Result<Vec<BTreeSet<String>>, String> {
        let mut alts = self.and()?;
        while self.peek_is("OR") {
            self.pos += 1;
            for a in self.and()? {
                if !alts.contains(&a) {
                    alts.push(a);
                }
            }
            if alts.len() > MAX_ALTERNATIVES {
                return Err(format!("more than {MAX_ALTERNATIVES} alternatives"));
            }
        }
        Ok(alts)
    }

    fn and(&mut self) -> Result<Vec<BTreeSet<String>>, String> {
        let mut alts = self.atom()?;
        while self.peek_is("AND") {
            self.pos += 1;
            let right = self.atom()?;
            let mut product: Vec<BTreeSet<String>> = Vec::new();
            for l in &alts {
                for r in &right {
                    let both: BTreeSet<String> = l.union(r).cloned().collect();
                    if !product.contains(&both) {
                        product.push(both);
                    }
                }
            }
            if product.len() > MAX_ALTERNATIVES {
                return Err(format!("more than {MAX_ALTERNATIVES} alternatives"));
            }
            alts = product;
        }
        Ok(alts)
    }

    fn atom(&mut self) -> Result<Vec<BTreeSet<String>>, String> {
        let Some(&t) = self.tokens.get(self.pos) else { return Err("the expression ends early".into()) };
        self.pos += 1;
        if t == "(" {
            if self.depth >= MAX_DEPTH {
                return Err(format!("brackets nest deeper than {MAX_DEPTH}"));
            }
            self.depth += 1;
            let inner = self.or()?;
            self.depth -= 1;
            if self.tokens.get(self.pos) != Some(&")") {
                return Err("a `(` is not closed".into());
            }
            self.pos += 1;
            return Ok(inner);
        }
        if t == ")" || ["AND", "OR", "WITH"].iter().any(|w| t.eq_ignore_ascii_case(w)) {
            return Err(format!("unexpected `{t}`"));
        }
        let id = t.trim_end_matches('+');
        if !self.peek_is("WITH") {
            return Ok(vec![BTreeSet::from([id.to_string()])]);
        }
        self.pos += 1;
        match self.tokens.get(self.pos) {
            Some(&e) if e != "(" && e != ")" => {
                self.pos += 1;
                Ok(vec![BTreeSet::from([format!("{id} WITH {e}")])])
            }
            _ => Err(format!("`{id} WITH` names no exception")),
        }
    }
}

/// The canonical texts a chosen licence file must match (identifier, how). A choice of an
/// identifier without one is refused: add a template, with its provenance, to accept it.
///
/// - `Apache-2.0`: `licence-texts/Apache-2.0.txt`, https://www.apache.org/licenses/LICENSE-2.0.txt
///   (SHA-256 cfc7749b…3d30), the terms through "END OF TERMS AND CONDITIONS", optionally followed
///   by exactly its "APPENDIX: How to apply the Apache License to your work" section.
/// - `CC0-1.0`: `licence-texts/CC0-1.0.txt`, Creative Commons' legal code as Debian's base-files gives it (`common-licenses/CC0-1.0`; SHA-256
///   a2010f34…0499), whole. It is byte for byte the file `dunce` 1.0.5 ships as its `LICENSE`, the crate it was added for.
/// - `MIT`: `licence-texts/MIT.txt`, spdx/license-list-data `text/MIT.txt` at 279b7e9; an optional
///   title from [`MIT_TITLES`], then exactly the copyright lines the entry records (`copyright`,
///   reviewed when the entry was added), in order, then exactly its terms.
///
/// Texts are compared with runs of whitespace read as one space; nothing else may vary.
const TEMPLATES: &[(&str, Template)] = &[
    // sorted
    ("Apache-2.0", Template::Apache),
    ("CC0-1.0", Template::Cc0),
    ("MIT", Template::Mit),
];

const APACHE_2_0: &str = include_str!("../licence-texts/Apache-2.0.txt");
const CC0_1_0: &str = include_str!("../licence-texts/CC0-1.0.txt");
const MIT_TEXT: &str = include_str!("../licence-texts/MIT.txt");
const APACHE_APPENDIX: &str = "APPENDIX: How to apply the Apache License to your work.";
const MIT_TERMS: &str = "Permission is hereby granted";
/// The title lines an MIT text may start with.
const MIT_TITLES: &[&str] = &[
    // sorted
    "MIT License",
    "The MIT License (MIT)",
    "The MIT License",
];
/// Limits on the copyright lines an entry records.
const MAX_COPYRIGHT_LINES: usize = 8;
const MAX_COPYRIGHT_LINE: usize = 200;

#[derive(Debug, Clone, Copy)]
enum Template {
    Apache,
    Cc0,
    Mit,
}

fn template(id: &str) -> Option<Template> {
    TEMPLATES.iter().find(|(t, _)| *t == id).map(|(_, t)| *t)
}

fn normalised(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `text` is, whole, the canonical text of `t`, with exactly the recorded `copyright`
/// lines where the template has them.
fn matches(t: Template, text: &str, copyright: &[String]) -> bool {
    match t {
        Template::Apache => {
            let (terms, appendix) = APACHE_2_0.split_once(APACHE_APPENDIX).unwrap_or((APACHE_2_0, ""));
            let (terms, full) = (normalised(terms), normalised(&format!("{terms}{APACHE_APPENDIX}{appendix}")));
            let text = normalised(text);
            text == terms || text == full
        }
        Template::Cc0 => normalised(text) == normalised(CC0_1_0),
        Template::Mit => {
            let Some((_, terms)) = MIT_TEXT.split_once(MIT_TERMS) else { return false };
            let body = format!("{}\n{MIT_TERMS}{terms}", copyright.join("\n"));
            let text = normalised(text);
            std::iter::once(String::new()).chain(MIT_TITLES.iter().map(|t| format!("{t}\n"))).any(|title| text == normalised(&format!("{title}{body}")))
        }
    }
}

/// Why the selected `files` (name, text) aren't exactly the text of the alternative `chosen`, with
/// the recorded `copyright` lines: a licence without a canonical template, an empty file, a file
/// that isn't wholly one of the chosen licences' canonical texts, or a chosen licence no file
/// holds.
pub fn selection_problems(chosen: &BTreeSet<String>, copyright: &[String], files: &[(&str, &str)]) -> Vec<String> {
    let mut problems = Vec::new();
    for id in chosen.iter().filter(|id| template(id).is_none()) {
        problems.push(format!("no canonical template for {id}; add one (TEMPLATES in xtask/src/licences.rs)"));
    }
    if !problems.is_empty() {
        return problems;
    }
    let mut covered: BTreeSet<&str> = BTreeSet::new();
    for (name, text) in files {
        if text.trim().is_empty() {
            problems.push(format!("{name} is empty"));
            continue;
        }
        match chosen.iter().find(|id| template(id).is_some_and(|t| matches(t, text, copyright))) {
            Some(id) => {
                covered.insert(id);
            }
            None => {
                problems.push(format!("{name} is not exactly the canonical text of {}", chosen.iter().map(String::as_str).collect::<Vec<_>>().join(" or ")))
            }
        }
    }
    for id in chosen.iter().filter(|id| !covered.contains(id.as_str())) {
        problems.push(format!("no selected file holds the text of {id}"));
    }
    problems
}

/// Whether AGENTS.md "## This repository" names the identifier `id` in backticks.
pub fn declared(agents: &str, id: &str) -> bool {
    let section = agents.split_once("<!-- craft-agents:end -->").map_or("", |(_, rest)| rest);
    section.contains(&format!("`{id}`"))
}

/// Identifiers on the list that AGENTS.md "## This repository" doesn't name in backticks.
fn undeclared(agents: &str, deny: &DenyConfig) -> Vec<String> {
    let ids = deny.allow.iter().chain(deny.exceptions.iter().flat_map(|(_, ids)| ids));
    ids.filter(|id| !declared(agents, id)).map(|id| format!("deny.toml allows {id}, but AGENTS.md \"## This repository\" doesn't declare it")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_side_of_an_expression_counts() {
        assert_eq!(identifiers("MIT OR Apache-2.0"), ["Apache-2.0", "MIT"]);
        assert_eq!(identifiers("(MIT OR Apache-2.0) AND Unicode-3.0"), ["Apache-2.0", "MIT", "Unicode-3.0"]);
        assert_eq!(identifiers("Apache-2.0 WITH LLVM-exception OR MIT"), ["Apache-2.0 WITH LLVM-exception", "MIT"]);
        assert_eq!(identifiers("MIT/Apache-2.0"), ["Apache-2.0", "MIT"]);
        assert_eq!(identifiers("MPL-2.0+"), ["MPL-2.0"]);
    }

    #[test]
    fn a_permissive_alternative_does_not_admit_the_other_side() {
        let deny = DenyConfig { targets: vec![], allow: vec!["MIT".into()], exceptions: vec![("option-ext".into(), vec!["MPL-2.0".into()])] };
        let bad = |krate: &str, expr: &str| identifiers(expr).into_iter().filter(|id| !allowed(&deny, krate, id)).count();
        assert_eq!(bad("x", "MIT OR GPL-3.0"), 1);
        assert_eq!(bad("x", "MIT"), 0);
        assert_eq!(bad("option-ext", "MPL-2.0"), 0, "named exception");
        assert_eq!(bad("other", "MPL-2.0"), 1, "the exception is for one crate");
    }

    #[test]
    fn the_list_must_be_declared_below_the_shared_block() {
        let deny = DenyConfig { targets: vec![], allow: vec!["MIT".into(), "Zlib".into()], exceptions: vec![] };
        let agents = "shared `Zlib`\n<!-- craft-agents:end -->\nours: `MIT`\n";
        let missing = undeclared(agents, &deny);
        assert_eq!(missing.len(), 1);
        assert!(missing[0].contains("Zlib"));
    }

    #[test]
    fn alternatives_follow_and_over_or() {
        let alts = |e: &str| alternatives(e).unwrap().into_iter().map(|a| join(&a)).collect::<Vec<_>>();
        assert_eq!(alts("Apache-2.0 OR GPL-2.0-only"), ["Apache-2.0", "GPL-2.0-only"]);
        assert_eq!(alts("(MIT OR Apache-2.0) AND Unicode-3.0"), ["MIT AND Unicode-3.0", "Apache-2.0 AND Unicode-3.0"]);
        assert_eq!(alts("MIT AND Zlib OR ISC"), ["MIT AND Zlib", "ISC"], "AND binds tighter");
        assert_eq!(alts("Apache-2.0 WITH LLVM-exception OR MIT/Apache-2.0"), ["Apache-2.0 WITH LLVM-exception", "MIT", "Apache-2.0"]);
        for broken in ["", "MIT OR", "(MIT", "MIT)", "MIT WITH", "OR MIT"] {
            assert!(alternatives(broken).is_err(), "{broken:?}");
        }
    }

    /// Deep brackets are refused, never recursed into until the stack runs out.
    #[test]
    fn deep_brackets_are_refused() {
        let deep = 100_000;
        let valid = format!("{}MIT{}", "(".repeat(deep), ")".repeat(deep));
        assert!(alternatives(&valid).is_err(), "deep but well formed");
        assert!(alternatives(&"(".repeat(deep)).is_err(), "deep and unclosed");
        let shallow = format!("{}MIT{}", "(".repeat(4), ")".repeat(4));
        assert!(alternatives(&shallow).is_ok());
    }

    /// Every expression in the graph must parse, including ones whose identifiers are all listed.
    #[test]
    fn a_malformed_expression_fails_the_check() {
        for broken in ["", "MIT OR", "(MIT", "MIT AND (Apache-2.0"] {
            let found = problems(&[("odd", "1.0.0", broken)], &[]);
            assert!(found.len() == 1 && found[0].contains("not a valid SPDX expression"), "{broken:?}: {found:?}");
        }
    }

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn mit(holder: &str) -> String {
        let (_, terms) = MIT_TEXT.split_once(MIT_TERMS).unwrap();
        format!("{holder}\n\n{MIT_TERMS}{terms}")
    }

    const GPL_TAIL: &str = "This program is free software; you can redistribute it and/or modify it under the terms of version 2 of the License.";

    #[test]
    fn a_selection_must_be_exactly_the_canonical_text() {
        let apache = set(&["Apache-2.0"]);
        let ok = |chosen: &BTreeSet<String>, text: &str| selection_problems(chosen, &[], &[("LICENSE", text)]).is_empty();
        assert!(ok(&apache, APACHE_2_0), "the canonical text with its appendix");
        let (terms, _) = APACHE_2_0.split_once(APACHE_APPENDIX).unwrap();
        assert!(ok(&apache, terms), "the terms alone");
        assert!(ok(&apache, &APACHE_2_0.replace("\n", "\r\n   ")), "whitespace differs");
        assert!(!ok(&apache, &APACHE_2_0[..APACHE_2_0.len() / 2]), "truncated");
        assert!(!ok(&apache, "Apache License\nVersion 2.0, January 2004\nTERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION\n"), "the header only");
        assert!(!ok(&apache, &format!("{APACHE_2_0}\n{}", mit("Copyright (c) 2020 Someone"))), "Apache and MIT in one file");
        assert!(!ok(&apache, &format!("{APACHE_2_0}\n{GPL_TAIL}")), "a GPL appendix without its title");
        assert!(!ok(&apache, &format!("{terms}\n{GPL_TAIL}")), "the terms with something else after them");
        assert!(!ok(&apache, ""), "empty");

        let both = set(&["Apache-2.0", "MIT"]);
        let line = vec!["Copyright (c) 2020 Someone".to_string()];
        let m = mit(&line[0]);
        assert!(selection_problems(&both, &line, &[("LICENSE-APACHE", APACHE_2_0), ("LICENSE-MIT", &m)]).is_empty());
        assert!(!selection_problems(&both, &line, &[("LICENSE-APACHE", APACHE_2_0)]).is_empty(), "half of an AND alternative");
        assert!(!selection_problems(&apache, &line, &[("LICENSE-APACHE", APACHE_2_0), ("LICENSE-MIT", &m)]).is_empty(), "an extra licence");
        let none = selection_problems(&set(&["BSD-3-Clause"]), &[], &[("LICENSE", "anything")]);
        assert!(none.iter().any(|p| p.contains("no canonical template")), "fail closed: {none:?}");
    }

    /// An MIT text matches only with exactly the copyright lines its entry records; every other
    /// line before the terms is refused, whatever it says.
    #[test]
    fn mit_matches_only_the_recorded_copyright_lines() {
        let mit_only = set(&["MIT"]);
        let recorded = vec!["Copyright (c) 2026 Example".to_string()];
        let ok = |copyright: &[String], text: &str| selection_problems(&mit_only, copyright, &[("LICENSE-MIT", text)]).is_empty();
        assert!(ok(&recorded, &mit("Copyright (c) 2026 Example")), "the recorded line");
        assert!(ok(&recorded, &mit("MIT License\n\nCopyright  (c)   2026\n Example")), "a title, and whitespace differs");
        assert!(ok(&[], &mit("")), "no copyright line, none recorded");
        assert!(!ok(&recorded, &mit("")), "the recorded line is missing");
        assert!(!ok(&[], &mit("Copyright (c) 2026 Example")), "a line not recorded");
        for bypass in [
            "Copyright (c) 2026 Example. This program is licensed under GPL version 2 only; redistribution requires source disclosure.",
            "Copyright (c) 2026 Example, commercial use is prohibited",
            "Copyright (c) 2026 Example, you must pay a fee before use",
            "Copyright (c) 2026 Example, \u{ff27}\u{ff30}\u{ff2c} applies",
            "Copyright (c) 2026 ,--, 2027 Example",
        ] {
            assert!(!ok(&recorded, &mit(bypass)), "not the recorded line: {bypass}");
            assert!(!ok(&recorded, &mit(&format!("Copyright (c) 2026 Example\n{bypass}"))), "an unrecorded second line: {bypass}");
        }
        assert!(!ok(&recorded, &mit("Copyright (c) 2026 Example\nThe GNU GPL applies too")), "a line after the recorded one");
        let two = vec!["Copyright (c) 2026 Example".to_string(), "Copyright (c) 2027 Other".to_string()];
        assert!(ok(&two, &mit("Copyright (c) 2026 Example\nCopyright (c) 2027 Other")));
        assert!(!ok(&two, &mit("Copyright (c) 2027 Other\nCopyright (c) 2026 Example")), "out of order");
        assert!(!ok(&recorded, &mit("Copyright (c) 2026 Example").replace("free of charge", "for a fee")), "altered terms");
        assert!(!ok(&recorded, &format!("{}\n{GPL_TAIL}", mit("Copyright (c) 2026 Example"))), "terms with more after them");
    }

    #[test]
    fn recorded_copyright_lines_stay_reviewable() {
        let entry = |lines: &str| {
            format!(
                "[[choice]]\ncrate = \"m\"\nversion = \"1.0.0\"\nlicence = \"MIT\"\nfiles = [{{ path = \"LICENSE-MIT\", sha256 = \"{}\" }}]\ncopyright = [{lines}]\nreason = \"r\"\n",
                "0".repeat(64)
            )
        };
        assert_eq!(parse_choices(&entry("\"Copyright (c) 2026 Example\"")).unwrap()[0].copyright.len(), 1);
        assert!(parse_choices(&entry("\"Copyright (c) 2026 \u{ff25}xample\"")).is_err(), "non-ASCII");
        assert!(parse_choices(&entry("\"Copyright (c) 2026 Example\\u0007\"")).is_err(), "a control character");
        assert!(parse_choices(&entry("\"(c) 2026 Example\"")).is_err(), "not a copyright line");
        assert!(parse_choices(&entry(&format!("\"Copyright {}\"", "x".repeat(200)))).is_err(), "too long");
        assert!(parse_choices(&entry(&["\"Copyright (c) 2026 Example\""; 9].join(", "))).is_err(), "too many");
        let apache = problems(&[SELF_CELL], &[Choice { copyright: vec!["Copyright (c) 2026 Example".into()], ..choice("self_cell", "1.3.0", "Apache-2.0") }]);
        assert!(apache.iter().any(|p| p.contains("only for an MIT choice")), "{apache:?}");
    }

    #[test]
    fn a_choice_without_a_template_is_refused() {
        let zlib = problems(&[("z", "1.0.0", "Zlib OR GPL-2.0-only")], &[choice("z", "1.0.0", "Zlib")]);
        assert!(zlib.iter().any(|p| p.contains("no canonical template for Zlib")), "{zlib:?}");
    }

    fn policy() -> DenyConfig {
        let allow = ["MIT", "Apache-2.0", "Unicode-3.0", "Zlib"].map(String::from).to_vec();
        DenyConfig { targets: vec![], allow, exceptions: vec![] }
    }

    /// `cargo metadata` output for these (name, version, licence) packages, all resolved.
    fn graph(packages: &[(&str, &str, &str)]) -> Value {
        let packages: Vec<Value> =
            packages.iter().map(|(n, v, l)| serde_json::json!({ "id": format!("{n} {v}"), "name": n, "version": v, "license": l })).collect();
        let nodes: Vec<Value> = packages.iter().map(|p| serde_json::json!({ "id": p["id"] })).collect();
        serde_json::json!({ "packages": packages, "resolve": { "nodes": nodes } })
    }

    fn choice(name: &str, version: &str, licence: &str) -> Choice {
        let files = vec![ChosenFile { path: "LICENSE".into(), sha256: "0".repeat(64) }];
        Choice { name: name.into(), version: version.into(), licence: licence.into(), files, copyright: vec![], reason: "test".into() }
    }

    const SELF_CELL: (&str, &str, &str) = ("self_cell", "1.3.0", "Apache-2.0 OR GPL-2.0-only");

    fn problems(packages: &[(&str, &str, &str)], choices: &[Choice]) -> Vec<String> {
        check(&graph(packages), &policy(), choices).1
    }

    #[test]
    fn an_or_passes_only_on_a_recorded_listed_alternative() {
        let none = problems(&[SELF_CELL, ("serde", "1.0.0", "MIT OR Apache-2.0")], &[]);
        assert_eq!(none.len(), 1, "{none:?}");
        assert!(none[0].contains("GPL-2.0-only") && none[0].contains(CHOICES), "the message points at the table: {none:?}");
        assert!(problems(&[SELF_CELL], &[choice("self_cell", "1.3.0", "Apache-2.0")]).is_empty());
        let nested = ("unicode-x", "1.0.0", "(MIT OR GPL-2.0-only) AND Apache-2.0");
        assert!(problems(&[nested], &[choice("unicode-x", "1.0.0", "MIT AND Apache-2.0")]).is_empty(), "a whole alternative");
        assert_eq!(problems(&[nested], &[choice("unicode-x", "1.0.0", "MIT")]).len(), 1, "half an alternative");
    }

    #[test]
    fn a_choice_must_be_a_listed_branch_of_the_real_expression() {
        let one = |c: Choice| problems(&[SELF_CELL], &[c]);
        let not_branch = one(choice("self_cell", "1.3.0", "MIT"));
        assert!(not_branch.len() == 1 && not_branch[0].contains("not an alternative"), "{not_branch:?}");
        let unlisted = one(choice("self_cell", "1.3.0", "GPL-2.0-only"));
        assert!(unlisted.iter().any(|p| p.contains("not on our list")), "{unlisted:?}");
        let both = one(choice("self_cell", "1.3.0", "Apache-2.0 OR GPL-2.0-only"));
        assert!(both.len() == 1 && both[0].contains("single alternative"), "{both:?}");
        let mit0 = problems(&[("cte", "0.4.0", "CC0-1.0 OR MIT-0 OR GPL-2.0-only")], &[choice("cte", "0.4.0", "MIT-0")]);
        assert!(mit0.iter().any(|p| p.contains("MIT-0") && p.contains("not on our list")), "a branch off the list never joins it: {mit0:?}");
    }

    #[test]
    fn stale_and_needless_entries_fail() {
        let stale = problems(&[("serde", "1.0.0", "MIT")], &[choice("self_cell", "1.3.0", "Apache-2.0")]);
        assert!(stale.len() == 1 && stale[0].contains("not in the dependency graph"), "{stale:?}");
        let needless = problems(&[("serde", "1.0.0", "MIT OR Apache-2.0")], &[choice("serde", "1.0.0", "MIT")]);
        assert!(needless.len() == 1 && needless[0].contains("needs no choice"), "{needless:?}");
    }

    #[test]
    fn a_version_bump_needs_a_new_entry() {
        let bumped = problems(&[("self_cell", "1.4.0", "Apache-2.0 OR GPL-2.0-only")], &[choice("self_cell", "1.3.0", "Apache-2.0")]);
        assert_eq!(bumped.len(), 2, "{bumped:?}");
        assert!(bumped.iter().any(|p| p.starts_with("self_cell 1.4.0") && p.contains("its own entry")), "{bumped:?}");
        assert!(bumped.iter().any(|p| p.contains("self_cell 1.3.0 is not in the dependency graph")), "{bumped:?}");
    }

    #[test]
    fn the_table_is_read_strictly() {
        let entry = "[[choice]]\ncrate = \"self_cell\"\nversion = \"1.3.0\"\nlicence = \"Apache-2.0\"\nfiles = [{ path = \"LICENSE-APACHE\", sha256 = \"cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30\" }]\nreason = \"r\"\n";
        assert_eq!(parse_choices(entry).unwrap().len(), 1);
        assert!(parse_choices("").unwrap().is_empty(), "an empty table");
        assert!(parse_choices(&format!("{entry}{entry}")).is_err(), "two entries for one version");
        assert!(parse_choices(&entry.replace("reason = \"r\"\n", "")).is_err(), "no reason");
        let files = "[{ path = \"LICENSE-APACHE\", sha256 = \"cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30\" }]";
        assert!(parse_choices(&entry.replace(files, "[]")).is_err(), "no licence files");
        assert!(parse_choices(&entry.replace(files, "[\"LICENSE-APACHE\"]")).is_err(), "a file without its hash");
        assert!(parse_choices(&entry.replace("cfc7749b", "CFC7749B")).is_err(), "a hash not in lower-case hex");
        assert!(parse_choices(&entry.replace("[[choice]]", "[[choices]]")).is_err(), "a misspelt table");
    }
}
