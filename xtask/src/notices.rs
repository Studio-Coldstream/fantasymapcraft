//! `notices [--check]`: the third-party notice set (architecture §8.3).
//!
//! Two kinds of third-party code carry notices:
//!
//! - **Vendored and adapted code** in this repository, listed in `third_party/vendored.toml` with
//!   its upstream project, revision, licence and the upstream notice files kept beside it. Each
//!   source's notices go into `NOTICE`, and each file a row of the generated "Vendored and adapted
//!   code" table of `ATTRIBUTION.md`, with a link to the upstream file at that revision. An
//!   adapted file names its origin in its header; a data file copied byte for byte, which has no
//!   header to name it in (test vectors in JSON), is marked `unchanged = true` and only has to
//!   exist; a binary file made from the upstream file by a tool, with no header either (a font
//!   cut down and renamed), says how in `changed = "…"`, which its row repeats. A source's licence
//!   text may be a font licence's own file (`OFL.txt`).
//! - **The shipped graph**: every normal dependency, for every target of `deny.toml`'s `[graph]`
//!   using the default release features of shipped apps (`Place::App`). `cargo tree -e normal`
//!   resolves these without dev-dependency feature unification; unshipped members and build
//!   dependencies are excluded. The whole metadata graph still passes the licence check.
//!   For each third-party package, every licence, notice and
//!   copyright file the package publishes goes into `NOTICE`, and a row into the generated
//!   dependency table of `ATTRIBUTION.md`.
//!
//! Nothing is dropped in silence: a folder or file that can't be read is an error, and so is a
//! package or source without licence text (a `NOTICE` or `COPYRIGHT` file alone isn't one); its
//! notice must be supplied before it may ship: its upstream licence files, unchanged, at the
//! published version's tag, in `third_party/crates/<name>-<version>/` (used only for a package
//! that publishes none). `--check` fails when either file is out of date.
//!
//! A crate used under one alternative of an `OR` expression (`licences::CHOICES`, decision D38)
//! contributes only the chosen licence's text, the files its entry names, with its NOTICE and
//! COPYRIGHT files; `NOTICE` and `ATTRIBUTION.md` say which licence it is used under and what it
//! was chosen from. A named file the package doesn't publish is an error.
//!
//! Where no upstream text exists at all, a text reconstructed from the declared licence may be
//! supplied in `third_party/crates/<name>-<version>/` with a `RECONSTRUCTED.md` saying how; its
//! row in `ATTRIBUTION.md` then says the text is not upstream.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::layers::{self, Place};
use crate::licences::{self, Choice};
use crate::metadata::{self, DenyConfig, array, str_of};
use crate::sha256;

const START: &str = "<!-- xtask notices: start -->";
const END: &str = "<!-- xtask notices: end -->";
const VENDORED_START: &str = "<!-- xtask vendored: start -->";
const VENDORED_END: &str = "<!-- xtask vendored: end -->";
const VENDORED: &str = "third_party/vendored.toml";
/// Licence files supplied for packages that publish none, one folder per `<name>-<version>`.
const SUPPLIED: &str = "third_party/crates";
/// In a supplied folder: the licence text there is reconstructed, not upstream, and this file says
/// why and how.
const RECONSTRUCTED: &str = "RECONSTRUCTED.md";
/// What `ATTRIBUTION.md` says of a package whose licence text is reconstructed (after "from the
/// declared <licence> licence").
const RECONSTRUCTED_NOTE: &str = "not upstream";

/// File names that hold licence text: one of these is required.
const LICENCE_NAMES: &[&str] = &[
    // sorted
    "COPYING",
    "LICENCE",
    "LICENSE",
    "UNLICENSE",
];
/// Further notice files, kept with the licence text but not standing in for it.
const NOTICE_NAMES: &[&str] = &[
    // sorted
    "COPYRIGHT",
    "NOTICE",
];

pub fn run(root: &Path, check: bool) -> bool {
    let (notice, attribution) = match generate(root) {
        Ok(out) => out,
        Err(problems) => {
            for p in &problems {
                eprintln!("notices: {p}");
            }
            return false;
        }
    };
    let mut ok = true;
    for (file, want) in [("NOTICE", notice), ("ATTRIBUTION.md", attribution)] {
        let path = root.join(file);
        let have = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                eprintln!("notices: can't read {file}: {e}");
                ok = false;
                continue;
            }
        };
        if have.replace("\r\n", "\n") == want {
            continue;
        }
        if check {
            eprintln!("notices: {file} is out of date; run `cargo xtask notices`");
            ok = false;
        } else if let Err(e) = std::fs::write(&path, want) {
            eprintln!("notices: can't write {file}: {e}");
            ok = false;
        } else {
            println!("notices: wrote {file}");
        }
    }
    if ok {
        println!("notices: {}", if check { "ok (NOTICE and ATTRIBUTION.md are current)" } else { "done" });
    }
    ok
}

/// A third-party package of the shipped graph.
struct Third {
    name: String,
    version: String,
    license: String,
    /// The alternative it is used under, when its entry in `licences::CHOICES` chose one.
    chosen: Option<String>,
    repository: String,
    /// (file name, text)
    files: Vec<(String, String)>,
    /// Its supplied licence text is reconstructed ([`RECONSTRUCTED`]).
    reconstructed: bool,
}

impl Third {
    /// Its licence as `NOTICE` and `ATTRIBUTION.md` state it.
    fn licence(&self) -> String {
        match &self.chosen {
            Some(c) => format!("used under {c}, chosen from {}", self.license),
            None => self.license.clone(),
        }
    }
}

/// One upstream project that code in this repository is copied or adapted from.
#[derive(Debug)]
struct Source {
    project: String,
    repository: String,
    rev: String,
    license: String,
    /// (repository-relative path, text)
    notices: Vec<(String, String)>,
    /// (repository-relative path, upstream path, how a binary file was changed)
    files: Vec<(String, String, Option<String>)>,
}

fn generate(root: &Path) -> Result<(String, String), Vec<String>> {
    let deny = metadata::deny_config(root).map_err(|e| vec![e])?;
    let mut problems = Vec::new();
    let sources = vendored(root, &deny).unwrap_or_else(|p| {
        problems.extend(p);
        Vec::new()
    });
    let thirds = shipped(root, &deny).unwrap_or_else(|p| {
        problems.extend(p);
        Vec::new()
    });
    if !problems.is_empty() {
        return Err(problems);
    }
    let attribution = std::fs::read_to_string(root.join("ATTRIBUTION.md")).map_err(|e| vec![format!("can't read ATTRIBUTION.md: {e}")])?;
    let attribution = attribution.replace("\r\n", "\n");
    let attribution = splice(&attribution, VENDORED_START, VENDORED_END, &vendored_table(&sources)).map_err(|e| vec![e])?;
    let attribution = splice(&attribution, START, END, &table(&thirds)).map_err(|e| vec![e])?;
    Ok((notice(&sources, &thirds), attribution))
}

/// The third-party packages of the shipped graph, each with its licence and notice files.
fn shipped(root: &Path, deny: &DenyConfig) -> Result<Vec<Third>, Vec<String>> {
    let choices = licences::choices(root)?;
    let meta = metadata::load_resolved(root, deny).map_err(|e| vec![e])?;
    thirds(root, &meta, deny, &choices)
}

/// Resolve only the normal build of shipped roots, independently for each policy target.
fn shipped_ids(root: &Path, meta: &Value, deny: &DenyConfig) -> Result<BTreeSet<String>, String> {
    let mut seen = BTreeSet::new();
    for app in metadata::members(meta).into_iter().filter(|p| layers::place(str_of(p, "name")) == Some(Place::App)) {
        for target in &deny.targets {
            seen.extend(tree_ids(root, meta, str_of(app, "name"), target)?);
        }
    }
    Ok(seen)
}

fn tree_ids(root: &Path, meta: &Value, app: &str, target: &str) -> Result<BTreeSet<String>, String> {
    let out = craft_xtask::runner::cargo(root)
        .args(["tree", "--locked", "-p", app, "--target", target, "-e", "normal", "--prefix", "none", "--color", "never", "-f", "{p}"])
        .output()
        .map_err(|e| format!("can't run cargo tree: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo tree ({app}, {target}) failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    parse_tree(&String::from_utf8(out.stdout).map_err(|e| format!("cargo tree: {e}"))?, meta)
}

/// Match Cargo's package display against metadata, including version and source. Ambiguity is
/// an error rather than silently attributing the wrong package. Cargo displays eight git digits.
fn parse_tree(text: &str, meta: &Value) -> Result<BTreeSet<String>, String> {
    let mut ids = BTreeSet::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let line = line.strip_suffix(" (*)").unwrap_or(line);
        let line = line.strip_suffix(" (proc-macro)").unwrap_or(line);
        let matches: Vec<_> = array(meta, "packages")
            .filter(|p| {
                let mut display = format!("{} v{}", str_of(p, "name"), str_of(p, "version"));
                let source = str_of(p, "source");
                if let Some(git) = source.strip_prefix("git+") {
                    let (url, rev) = git.rsplit_once('#').unwrap_or((git, ""));
                    display.push_str(&format!(" ({url}#{})", &rev[..rev.len().min(8)]));
                } else if source.is_empty() {
                    let dir = Path::new(str_of(p, "manifest_path")).parent().unwrap_or(Path::new(""));
                    display.push_str(&format!(" ({})", dir.display()));
                }
                display == line
            })
            .collect();
        if matches.len() != 1 {
            return Err(format!("cargo tree package must match exactly one metadata id: {line} ({} matches)", matches.len()));
        }
        ids.insert(str_of(matches[0], "id").to_string());
    }
    Ok(ids)
}

/// The third-party packages of the shipped graph in `meta`. The graph must first pass the licence
/// check, choices included (`licences::check`), so nothing is generated from a choice it refuses.
fn thirds(root: &Path, meta: &Value, deny: &DenyConfig, choices: &[Choice]) -> Result<Vec<Third>, Vec<String>> {
    let (_, problems) = licences::check(meta, deny, choices);
    if !problems.is_empty() {
        return Err(problems.into_iter().map(|p| format!("licences: {p}")).collect());
    }
    let members = metadata::members(meta);
    let member_ids: BTreeSet<&str> = members.iter().map(|p| str_of(p, "id")).collect();
    let seen = shipped_ids(root, meta, deny).map_err(|e| vec![e])?;

    let mut problems = Vec::new();
    let mut thirds = Vec::new();
    for p in array(meta, "packages").filter(|p| seen.contains(str_of(p, "id")) && !member_ids.contains(str_of(p, "id"))) {
        let (name, version) = (str_of(p, "name"), str_of(p, "version"));
        let dir = Path::new(str_of(p, "manifest_path")).parent().map(Path::to_path_buf).unwrap_or_default();
        let declared = p["license_file"].as_str();
        let choice = licences::choice_for(choices, name, version);
        let files = notices_of(root, &dir, name, version, declared).and_then(|files| match choice {
            Some(c) => chosen_files(files, c, declared),
            None => Ok(files),
        });
        match files {
            Ok(files) => thirds.push(Third {
                name: name.into(),
                version: version.into(),
                license: p["license"].as_str().unwrap_or("(none declared)").into(),
                chosen: choice.map(|c| c.licence.clone()),
                repository: str_of(p, "repository").into(),
                reconstructed: reconstructed(root, name, version, &files),
                files,
            }),
            Err(e) => problems.push(format!("{name} {version}: {e}")),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    thirds.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(thirds)
}

/// The notices of a package used under a chosen alternative: exactly the files its entry lists,
/// each of which the package must publish with the SHA-256 the entry records, so the text that was
/// reviewed is the text that ships. The listed licence files must be the canonical texts of the
/// chosen licences, every one of them covered (`licences::selection_problems`); the package's
/// NOTICE and COPYRIGHT files must all be listed too, so none ships unreviewed or drops silently.
/// Every other licence text (the alternatives not chosen) is left out.
fn chosen_files(files: Vec<(String, String)>, choice: &Choice, declared: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let table = licences::CHOICES;
    let have: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    let listed = |n: &str| choice.files.iter().any(|f| f.path == n);
    let plain_notice = |n: &str| Some(n) != declared && !n.split('/').any(is_licence_text) && n.rsplit('/').next().is_some_and(is_notice_file);
    let mut problems = Vec::new();
    for f in &choice.files {
        match files.iter().find(|(n, _)| *n == f.path) {
            None => problems.push(format!("it names {}, which the package doesn't publish (it has: {})", f.path, have.join(", "))),
            Some((_, text)) => {
                let actual = sha256::hex(text.as_bytes());
                if actual != f.sha256 {
                    problems.push(format!("{} has SHA-256 {actual}, not the reviewed {}; review the new text and record its hash", f.path, f.sha256));
                }
            }
        }
    }
    for (n, _) in files.iter().filter(|(n, _)| plain_notice(n) && !listed(n)) {
        problems.push(format!("the package publishes {n}, which the entry doesn't list; review it and list it with its sha256"));
    }
    let chosen = match licences::alternatives(&choice.licence) {
        Ok(alts) if alts.len() == 1 => alts.into_iter().next().unwrap_or_default(),
        _ => return Err(format!("{table} chooses \"{}\", which is not a single alternative", choice.licence)),
    };
    let licence_texts: Vec<(&str, &str)> = files.iter().filter(|(n, _)| listed(n) && !plain_notice(n)).map(|(n, t)| (n.as_str(), t.as_str())).collect();
    problems.extend(licences::selection_problems(&chosen, &choice.copyright, &licence_texts));
    if !problems.is_empty() {
        return Err(format!("{table}, the choice of {}: {}", choice.licence, problems.join("; ")));
    }
    Ok(files.into_iter().filter(|(n, _)| listed(n)).collect())
}

/// Whether `files` came from a supplied folder that marks its text as reconstructed.
fn reconstructed(root: &Path, name: &str, version: &str, files: &[(String, String)]) -> bool {
    let rel = format!("{SUPPLIED}/{name}-{version}");
    files.iter().any(|(n, _)| n.starts_with(&rel)) && root.join(&rel).join(RECONSTRUCTED).is_file()
}

fn is_licence_text(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    LICENCE_NAMES.iter().any(|p| up.starts_with(p))
}

/// Licence text of a vendored source: as [`is_licence_text`], or a font licence's own file (the
/// SIL Open Font License ships as `OFL.txt`). Only vendored sources take it, so the crates' notices
/// stay as they are.
fn is_vendored_licence_text(name: &str) -> bool {
    is_licence_text(name) || name.to_ascii_uppercase().starts_with("OFL")
}

fn is_notice_file(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    LICENCE_NAMES.iter().chain(NOTICE_NAMES).any(|p| up.starts_with(p))
}

fn has_licence_text(files: &[(String, String)], declared: Option<&str>) -> bool {
    files.iter().any(|(n, _)| is_licence_text(n) || Some(n.as_str()) == declared)
}

fn no_licence_text(files: &[(String, String)]) -> String {
    let have: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    let have = if have.is_empty() { "none".to_string() } else { have.join(", ") };
    format!("publishes no licence text (notice files: {have}); supply its notice in {SUPPLIED}/<name>-<version>/ before it ships")
}

/// Every licence, notice and copyright file a published package holds, in name order: those at its
/// top, every file in a top-level folder of that name (REUSE's `LICENSES/`), and the file its
/// manifest declares. Requires licence text among them. Only a package whose files were all read
/// and hold no licence text takes the licence files supplied for its exact version in
/// [`SUPPLIED`]; its own notice files stay beside them. A read error, in the package or the supplied folder, is reported,
/// never replaced, and a supplied folder without licence text fails too.
fn notices_of(root: &Path, dir: &Path, name: &str, version: &str, declared: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let own = licence_files(dir, declared)?;
    if has_licence_text(&own, declared) {
        return Ok(own);
    }
    let rel = format!("{SUPPLIED}/{name}-{version}");
    let folder = root.join(&rel);
    if !folder.is_dir() {
        return Err(no_licence_text(&own));
    }
    let supplied = licence_files(&folder, None).map_err(|e| format!("{rel}: {e}"))?;
    if !has_licence_text(&supplied, None) {
        return Err(format!("{rel} holds no licence text"));
    }
    Ok(own.into_iter().chain(supplied.into_iter().map(|(n, t)| (format!("{rel}/{n}"), t))).collect())
}

fn licence_files(dir: &Path, declared: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let list = |d: &Path| -> Result<Vec<std::fs::DirEntry>, String> {
        let entries = std::fs::read_dir(d).map_err(|e| format!("can't list {}: {e}", d.display()))?;
        entries.collect::<Result<Vec<_>, _>>().map_err(|e| format!("can't list {}: {e}", d.display()))
    };
    let mut names: BTreeSet<String> = BTreeSet::new();
    for e in list(dir)? {
        let name = e.file_name().to_string_lossy().into_owned();
        if !is_notice_file(&name) {
            continue;
        }
        let kind = e.file_type().map_err(|err| format!("can't inspect {}: {err}", e.path().display()))?;
        if kind.is_dir() {
            for sub in list(&e.path())? {
                names.insert(format!("{name}/{}", sub.file_name().to_string_lossy()));
            }
        } else {
            // Files and links alike: a link that leads nowhere fails to read below.
            names.insert(name);
        }
    }
    if let Some(d) = declared {
        names.insert(d.to_string());
    }
    names
        .into_iter()
        .map(|n| match std::fs::read_to_string(dir.join(&n)) {
            Ok(t) => Ok((n, t.replace("\r\n", "\n"))),
            Err(e) => Err(format!("can't read {}: {e}", dir.join(&n).display())),
        })
        .collect()
}

/// `third_party/vendored.toml`, with every notice read and every listed file checked.
fn vendored(root: &Path, deny: &DenyConfig) -> Result<Vec<Source>, Vec<String>> {
    let text = std::fs::read_to_string(root.join(VENDORED)).map_err(|e| vec![format!("can't read {VENDORED}: {e}")])?;
    let table: toml::Table = toml::from_str(&text).map_err(|e| vec![format!("{VENDORED}: {e}")])?;
    let mut problems = Vec::new();
    let mut sources = Vec::new();
    let entries = table.get("source").and_then(toml::Value::as_array).cloned().unwrap_or_default();
    for (i, s) in entries.iter().enumerate() {
        match source(root, deny, s) {
            Ok(src) => sources.push(src),
            Err(p) => problems.extend(p.into_iter().map(|p| format!("{VENDORED}: source {}: {p}", i + 1))),
        }
    }
    if problems.is_empty() { Ok(sources) } else { Err(problems) }
}

fn source(root: &Path, deny: &DenyConfig, s: &toml::Value) -> Result<Source, Vec<String>> {
    let mut problems = Vec::new();
    let mut field = |key: &str| match s.get(key).and_then(toml::Value::as_str) {
        Some(v) if !v.trim().is_empty() => v.to_string(),
        _ => {
            problems.push(format!("`{key}` is missing or empty"));
            String::new()
        }
    };
    let (project, repository, rev, license) = (field("project"), field("repository"), field("rev"), field("license"));
    if !rev.is_empty() && !(rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())) {
        problems.push(format!("`rev` {rev} is not a full 40-digit commit hash"));
    }
    for id in licences::identifiers(&license) {
        if !deny.allow.contains(&id) {
            problems.push(format!("licence {id} is not on deny.toml's allow list"));
        }
    }
    let mut notices = Vec::new();
    for path in s.get("notices").and_then(toml::Value::as_array).into_iter().flatten() {
        let Some(path) = path.as_str() else {
            problems.push("`notices` holds something other than a path".into());
            continue;
        };
        match std::fs::read_to_string(root.join(path)) {
            Ok(t) => notices.push((path.to_string(), t.replace("\r\n", "\n"))),
            Err(e) => problems.push(format!("can't read the notice {path}: {e}")),
        }
    }
    if !notices.iter().any(|(p, _)| is_vendored_licence_text(p.rsplit('/').next().unwrap_or(p))) {
        problems.push("`notices` lists no licence text (a LICENSE, LICENCE, COPYING, UNLICENSE or OFL file)".into());
    }
    let short = rev.get(..7).unwrap_or(&rev).to_string();
    let mut files = Vec::new();
    for f in s.get("files").and_then(toml::Value::as_array).into_iter().flatten() {
        let (Some(path), Some(upstream)) = (f.get("path").and_then(toml::Value::as_str), f.get("upstream").and_then(toml::Value::as_str)) else {
            problems.push("an entry of `files` lacks `path` or `upstream`".into());
            continue;
        };
        let changed = f.get("changed").map(|c| c.as_str().map(str::trim).filter(|c| !c.is_empty()));
        let unchanged = f.get("unchanged").and_then(toml::Value::as_bool) == Some(true);
        if let Some(changed) = changed {
            let Some(how) = changed.filter(|_| !unchanged) else {
                problems.push(format!("{path}: `changed` must say how, and cannot stand with `unchanged`"));
                continue;
            };
            match std::fs::metadata(root.join(path)) {
                Ok(m) if m.is_file() => files.push((path.to_string(), upstream.to_string(), Some(how.to_string()))),
                Ok(_) => problems.push(format!("{path} is not a file")),
                Err(e) => problems.push(format!("can't read {path}: {e}")),
            }
            continue;
        }
        if unchanged {
            match std::fs::metadata(root.join(path)) {
                Ok(m) if m.is_file() => files.push((path.to_string(), upstream.to_string(), None)),
                Ok(_) => problems.push(format!("{path} is not a file")),
                Err(e) => problems.push(format!("can't read {path}: {e}")),
            }
            continue;
        }
        match std::fs::read_to_string(root.join(path)) {
            Ok(t) if t.contains(&project) && t.contains(&short) => files.push((path.to_string(), upstream.to_string(), None)),
            Ok(_) => problems.push(format!("{path} doesn't name its origin ({project} at {short}) in its header")),
            Err(e) => problems.push(format!("can't read {path}: {e}")),
        }
    }
    if files.is_empty() && problems.is_empty() {
        problems.push("`files` is empty".into());
    }
    if problems.is_empty() { Ok(Source { project, repository, rev, license, notices, files }) } else { Err(problems) }
}

fn notice(sources: &[Source], thirds: &[Third]) -> String {
    let rule = "=".repeat(78);
    let mut s = String::from(
        "FantasyMapCraft\nCopyright (c) 2026 the FantasyMapCraft contributors\nLicensed under MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE).\n\n\
         Third-party notices: first for the code in this repository that is copied or adapted from\n\
         other projects, then for the crates that FantasyMapCraft's libraries and apps depend on.\n\
         Generated by `cargo xtask notices`; do not edit by hand.\n",
    );
    s.push_str(&format!("\n{rule}\nVendored and adapted code\n{rule}\n"));
    if sources.is_empty() {
        s.push_str("\nNone.\n");
    }
    for src in sources {
        let files: Vec<&str> = src.files.iter().map(|(p, ..)| p.as_str()).collect();
        s.push_str(&format!(
            "\n{rule}\n{} at {}\nLicence: {}\nSource: {}\nAdapted in: {}\n",
            src.project,
            src.rev,
            src.license,
            src.repository,
            files.join(", ")
        ));
        for (path, text) in &src.notices {
            s.push_str(&format!("\n--- {path} ---\n{}\n", text.trim_end()));
        }
    }
    s.push_str(&format!("\n{rule}\nCrates\n{rule}\n"));
    if thirds.is_empty() {
        s.push_str("\nNo third-party crates are in the shipped graph yet.\n");
    }
    for t in thirds {
        s.push_str(&format!("\n{rule}\n{} {}\nLicence: {}\n", t.name, t.version, t.licence()));
        if !t.repository.is_empty() {
            s.push_str(&format!("Source: {}\n", t.repository));
        }
        for (file, text) in &t.files {
            s.push_str(&format!("\n--- {file} ---\n{}\n", text.trim_end()));
        }
    }
    s
}

fn vendored_table(sources: &[Source]) -> String {
    if sources.is_empty() {
        return "No vendored or adapted code.\n".into();
    }
    let mut s = String::from("| Path | Origin | Licence | Notices |\n|---|---|---|---|\n");
    for src in sources {
        let short = src.rev.get(..7).unwrap_or(&src.rev);
        let notices: Vec<String> = src.notices.iter().map(|(p, _)| format!("`{p}`")).collect();
        for (path, upstream, changed) in &src.files {
            let url = format!("{}/blob/{}/{upstream}", src.repository.trim_end_matches('/'), src.rev);
            let changed = changed.as_ref().map(|how| format!(", changed: {how}")).unwrap_or_default();
            s.push_str(&format!("| `{path}` | {} [`{upstream}` at {short}]({url}){changed} | {} | {} |\n", src.project, src.license, notices.join(", ")));
        }
    }
    s
}

fn table(thirds: &[Third]) -> String {
    if thirds.is_empty() {
        return "No third-party crates are in the shipped graph yet.\n".into();
    }
    let mut s = String::from("| Crate | Version | Licence |\n|---|---|---|\n");
    for t in thirds {
        let note = if t.reconstructed {
            format!(" (licence text reconstructed from the declared {} licence; {RECONSTRUCTED_NOTE})", t.license)
        } else {
            String::new()
        };
        s.push_str(&format!("| {} | {} | {}{note} |\n", t.name, t.version, t.licence()));
    }
    s
}

/// `doc` with the text between the markers `start` and `end` replaced by `body`.
pub(crate) fn splice(doc: &str, start: &str, end: &str, body: &str) -> Result<String, String> {
    let (Some(a), Some(b)) = (doc.find(start), doc.find(end)) else {
        return Err(format!("ATTRIBUTION.md lacks the markers {start} and {end}"));
    };
    if b < a {
        return Err(format!("ATTRIBUTION.md: {end} comes before {start}"));
    }
    let head = doc.get(..a + start.len()).unwrap_or_default();
    let tail = doc.get(b..).unwrap_or_default();
    Ok(format!("{head}\n{body}{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn only_the_generated_section_changes() {
        let doc = format!("# A\nkeep\n{START}\nold rows\n{END}\nafter\n");
        let out = splice(&doc, START, END, "new rows\n").unwrap();
        assert!(out.contains("keep") && out.contains("after") && out.contains("new rows"));
        assert!(!out.contains("old rows"));
        assert_eq!(splice(&out, START, END, "new rows\n").unwrap(), out, "regenerating is stable");
        assert!(splice("no markers", START, END, "x").is_err());
    }

    /// A package's notices with nothing supplied (the root has no `third_party/crates/`).
    fn package_notices(dir: &Path, declared: Option<&str>) -> Result<Vec<(String, String)>, String> {
        notices_of(&dir.join("no-such-root"), dir, "p", "0.0.0", declared)
    }

    /// A throwaway folder in the temporary folder.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("fmc-xtask-notices-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn write(&self, rel: &str, text: &str) {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_package_needs_licence_text_and_keeps_every_notice() {
        let only_copyright = Dir::new("copyright");
        only_copyright.write("COPYRIGHT", "Copyright someone");
        assert!(package_notices(&only_copyright.0, None).is_err(), "COPYRIGHT is not licence text");

        let full = Dir::new("full");
        full.write("LICENSE-MIT", "mit");
        full.write("NOTICE", "notice");
        full.write("LICENSES/Apache-2.0.txt", "apache");
        full.write("src.rs", "code");
        let names: Vec<String> = package_notices(&full.0, None).unwrap().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["LICENSE-MIT", "LICENSES/Apache-2.0.txt", "NOTICE"]);

        let declared = Dir::new("declared");
        declared.write("terms.txt", "licence terms");
        assert!(package_notices(&declared.0, Some("terms.txt")).is_ok(), "the manifest's license-file is licence text");
        assert!(package_notices(&declared.0.join("absent"), None).is_err(), "a folder that can't be listed");
    }

    /// A package without licence text takes the files supplied for its exact version, and only
    /// then; its own notices stay.
    #[test]
    fn licence_text_can_be_supplied_for_a_package_without_any() {
        let root = Dir::new("supplied-root");
        let package = Dir::new("supplied-package");
        package.write("README.md", "readme");
        package.write("NOTICE", "own notice");
        let names = |r: Result<Vec<(String, String)>, String>| -> Vec<String> { r.unwrap().into_iter().map(|(n, _)| n).collect() };
        assert!(notices_of(&root.0, &package.0, "p", "1.0.0", None).is_err(), "nothing supplied");
        root.write("third_party/crates/p-0.9.0/LICENSE-MIT", "mit");
        assert!(notices_of(&root.0, &package.0, "p", "1.0.0", None).is_err(), "supplied for another version");
        root.write("third_party/crates/p-1.0.0/README.md", "no licence here");
        assert!(notices_of(&root.0, &package.0, "p", "1.0.0", None).is_err(), "a supplied folder without licence text");
        root.write("third_party/crates/p-1.0.0/LICENSE-MIT", "mit");
        assert_eq!(
            names(notices_of(&root.0, &package.0, "p", "1.0.0", None)),
            ["NOTICE", "third_party/crates/p-1.0.0/LICENSE-MIT"],
            "the package's NOTICE is kept"
        );
        package.write("LICENSE", "own");
        assert_eq!(names(notices_of(&root.0, &package.0, "p", "1.0.0", None)), ["LICENSE", "NOTICE"], "a package's own licence text wins");
    }

    /// A supplied text marked as reconstructed is said to be so in the attribution table, and only
    /// while the supplied text is the one in use.
    #[test]
    fn a_reconstructed_licence_text_is_marked_in_the_attribution() {
        let root = Dir::new("reconstructed-root");
        let package = Dir::new("reconstructed-package");
        root.write("third_party/crates/p-1.0.0/LICENSE-MIT", "mit");
        let row = |root: &Dir, package: &Dir| {
            let files = notices_of(&root.0, &package.0, "p", "1.0.0", None).unwrap();
            let third = Third {
                name: "p".into(),
                version: "1.0.0".into(),
                license: "MIT".into(),
                chosen: None,
                repository: String::new(),
                reconstructed: reconstructed(&root.0, "p", "1.0.0", &files),
                files,
            };
            table(&[third])
        };
        assert!(!row(&root, &package).contains(RECONSTRUCTED_NOTE), "upstream text: no note");
        root.write("third_party/crates/p-1.0.0/RECONSTRUCTED.md", "why");
        assert!(row(&root, &package).contains(RECONSTRUCTED_NOTE));
        package.write("LICENSE", "own");
        assert!(!row(&root, &package).contains(RECONSTRUCTED_NOTE), "the package's own text is used, not the supplied one");
    }

    /// A supplied folder never hides an error in the package: a declared licence file that is
    /// missing fails, supplied texts or not.
    #[test]
    fn supplied_texts_do_not_mask_a_broken_package() {
        let root = Dir::new("mask-root");
        let package = Dir::new("mask-package");
        root.write("third_party/crates/p-1.0.0/LICENSE-MIT", "mit");
        let err = notices_of(&root.0, &package.0, "p", "1.0.0", Some("TERMS")).unwrap_err();
        assert!(err.contains("TERMS"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_notice_fails_instead_of_vanishing() {
        let dir = Dir::new("broken");
        dir.write("LICENSE", "mit");
        std::os::unix::fs::symlink(dir.0.join("nowhere"), dir.0.join("NOTICE")).unwrap();
        let err = package_notices(&dir.0, None).unwrap_err();
        assert!(err.contains("NOTICE"), "{err}");
    }

    /// Authored local workspace: the reader feature is enabled only by a dev edge, and
    /// the rig has a separate dependency. Neither belongs to the normal app build.
    #[test]
    fn shipped_resolution_excludes_dev_features_and_unshipped_members() {
        let root = Dir::new("shipped-graph");
        root.write("Cargo.toml", "[workspace]\nresolver = '3'\nmembers = ['app', 'rig', 'shared', 'writer', 'reader', 'rig-only']\n");
        for (dir, name, extra) in [
            (
                "app",
                "fantasymapcraft-cli",
                "[dependencies]\nshared = { path = '../shared' }\n[dev-dependencies]\nshared = { path = '../shared', features = ['read'] }\n",
            ),
            ("rig", "fantasymapcraft-feelrig", "[dependencies]\nrig-only = { path = '../rig-only' }\n"),
            (
                "shared",
                "shared",
                "[dependencies]\nwriter = { path = '../writer' }\nreader = { path = '../reader', optional = true }\n[features]\nread = ['dep:reader']\n",
            ),
            ("writer", "writer", ""),
            ("reader", "reader", ""),
            ("rig-only", "rig-only", ""),
        ] {
            root.write(&format!("{dir}/Cargo.toml"), &format!("[package]\nname = '{name}'\nversion = '0.1.0'\nedition = '2024'\n{extra}"));
            root.write(&format!("{dir}/src/lib.rs"), "// Authored notice-resolution fixture.\n");
        }
        let meta = metadata::load(&root.0, &["--offline", "--all-features"]).unwrap();
        let config = DenyConfig { targets: vec!["x86_64-unknown-linux-gnu".into()], ..deny() };
        let ids = shipped_ids(&root.0, &meta, &config).unwrap();
        let contains = |name| array(&meta, "packages").any(|p| str_of(p, "name") == name && ids.contains(str_of(p, "id")));
        assert!(contains("writer"));
        assert!(!contains("reader"));
        assert!(!contains("rig-only"));
        assert!(!contains("fantasymapcraft-feelrig"));
        assert!(array(&meta, "packages").any(|p| str_of(p, "name") == "reader"), "the whole graph still includes the reader");
    }

    #[test]
    fn tree_packages_match_versions_and_sources_or_fail_closed() {
        let meta = serde_json::json!({"packages": [
            {"id": "registry#same@1", "name": "same", "version": "1.0.0", "source": "registry+https://github.com/rust-lang/crates.io-index"},
            {"id": "registry#same@2", "name": "same", "version": "2.0.0", "source": "registry+https://github.com/rust-lang/crates.io-index"},
            {"id": "git#same@2", "name": "same", "version": "2.0.0", "source": "git+https://example.com/ours?rev=abcdef0123456789#abcdef0123456789"}
        ]});
        let ids = parse_tree("same v1.0.0\nsame v1.0.0 (*)\nsame v2.0.0 (https://example.com/ours?rev=abcdef0123456789#abcdef01)\n", &meta).unwrap();
        assert!(ids.contains("registry#same@1"));
        assert!(ids.contains("git#same@2"));
        assert!(!ids.contains("registry#same@2"));
        assert!(parse_tree("missing v1.0.0\n", &meta).is_err());
        let ambiguous = serde_json::json!({"packages": [meta["packages"][0], meta["packages"][0]]});
        assert!(parse_tree("same v1.0.0\n", &ambiguous).is_err());
    }

    fn deny() -> DenyConfig {
        DenyConfig { targets: vec![], allow: vec!["MIT".into(), "Apache-2.0".into()], exceptions: vec![] }
    }

    const MANIFEST: &str = r#"
[[source]]
project = "example/upstream"
repository = "https://example.com/upstream"
rev = "0123456789abcdef0123456789abcdef01234567"
license = "MIT OR Apache-2.0"
notices = ["third_party/up/LICENSE-MIT", "third_party/up/NOTICE"]
files = [{ path = "src/a.rs", upstream = "src/a.rs" }, { path = "data/v.json", upstream = "v.json", unchanged = true }]
"#;

    #[test]
    fn vendored_sources_keep_their_notices_and_name_their_origin() {
        let root = Dir::new("vendored");
        root.write(VENDORED, MANIFEST);
        root.write("third_party/up/LICENSE-MIT", "Copyright upstream\nmit terms");
        root.write("third_party/up/NOTICE", "upstream notice");
        root.write("src/a.rs", "//! Origin: example/upstream at 0123456.\n");
        root.write("data/v.json", "{}");
        let sources = vendored(&root.0, &deny()).unwrap();
        let text = notice(&sources, &[]);
        assert!(text.contains("mit terms") && text.contains("upstream notice"), "every notice is kept");
        let rows = vendored_table(&sources);
        assert!(rows.contains("https://example.com/upstream/blob/0123456789abcdef0123456789abcdef01234567/src/a.rs"), "{rows}");
        assert!(rows.contains("`data/v.json`"), "an unchanged data file is listed without a header: {rows}");
        std::fs::remove_file(root.0.join("data/v.json")).unwrap();
        assert!(vendored(&root.0, &deny()).is_err(), "an unchanged data file that's gone");
        root.write("data/v.json", "{}");

        root.write("src/a.rs", "//! no origin note\n");
        assert!(vendored(&root.0, &deny()).is_err(), "an adapted file without its origin note");
        root.write("src/a.rs", "//! Origin: example/upstream at 0123456.\n");
        std::fs::remove_file(root.0.join("third_party/up/NOTICE")).unwrap();
        assert!(vendored(&root.0, &deny()).is_err(), "a listed notice that's gone");
        root.write(VENDORED, &MANIFEST.replace("\"third_party/up/LICENSE-MIT\", ", ""));
        root.write("third_party/up/NOTICE", "upstream notice");
        assert!(vendored(&root.0, &deny()).is_err(), "notices without licence text");
    }

    /// A font cut from an upstream face: its licence is the font's own OFL.txt, and the binary
    /// file, with no header to name its origin, must say how it was changed, which its row says.
    #[test]
    fn a_changed_binary_file_says_how_and_a_font_licence_is_licence_text() {
        let manifest = r#"
[[source]]
project = "example/face"
repository = "https://example.com/face"
rev = "0123456789abcdef0123456789abcdef01234567"
license = "OFL-1.1"
notices = ["fonts/cut/OFL.txt"]
files = [{ path = "fonts/cut/Cut.ttf", upstream = "Face.ttf", changed = "cut to Latin, renamed" }]
"#;
        let root = Dir::new("changed");
        root.write(VENDORED, manifest);
        root.write("fonts/cut/OFL.txt", "Copyright upstream\nSIL OPEN FONT LICENSE Version 1.1");
        std::fs::write(root.0.join("fonts/cut/Cut.ttf"), [0u8, 1, 0, 0, 0xff, 0xfe]).unwrap();
        let ofl = DenyConfig { targets: vec![], allow: vec!["OFL-1.1".into()], exceptions: vec![] };
        let sources = vendored(&root.0, &ofl).unwrap();
        assert!(notice(&sources, &[]).contains("SIL OPEN FONT LICENSE"), "the font licence is kept");
        let rows = vendored_table(&sources);
        assert!(rows.contains("`fonts/cut/Cut.ttf`") && rows.contains("changed: cut to Latin, renamed"), "{rows}");
        root.write(VENDORED, &manifest.replace(", changed = \"cut to Latin, renamed\"", ""));
        assert!(vendored(&root.0, &ofl).is_err(), "a binary file that says neither how it changed nor that it is unchanged");
        root.write(VENDORED, &manifest.replace("changed = \"cut to Latin, renamed\"", "changed = \" \""));
        assert!(vendored(&root.0, &ofl).is_err(), "a change that says nothing");
        root.write(VENDORED, &manifest.replace("changed = ", "unchanged = true, changed = "));
        assert!(vendored(&root.0, &ofl).is_err(), "changed and unchanged at once");
    }

    const APACHE_2_0: &str = include_str!("../licence-texts/Apache-2.0.txt");

    fn pinned(path: &str, text: &str) -> licences::ChosenFile {
        licences::ChosenFile { path: path.into(), sha256: sha256::hex(text.as_bytes()) }
    }

    /// A crate used under a chosen `OR` alternative ships only that licence's reviewed text, with
    /// its own NOTICE, and says what it was chosen from.
    #[test]
    fn a_chosen_alternative_ships_only_its_reviewed_licence_text() {
        let package = Dir::new("chosen");
        package.write("LICENSE-APACHE", APACHE_2_0);
        package.write("LICENSE-GPLv2", "GNU GENERAL PUBLIC LICENSE\ngpl terms");
        package.write("NOTICE", "self_cell notice");
        let read = || package_notices(&package.0, None).unwrap();
        let choice = Choice {
            name: "self_cell".into(),
            version: "1.3.0".into(),
            licence: "Apache-2.0".into(),
            files: vec![pinned("LICENSE-APACHE", APACHE_2_0), pinned("NOTICE", "self_cell notice")],
            copyright: vec![],
            reason: "test".into(),
        };
        let files = chosen_files(read(), &choice, None).unwrap();
        let third = Third {
            name: "self_cell".into(),
            version: "1.3.0".into(),
            license: "Apache-2.0 OR GPL-2.0-only".into(),
            chosen: Some(choice.licence.clone()),
            repository: String::new(),
            reconstructed: false,
            files,
        };
        let text = notice(&[], std::slice::from_ref(&third));
        assert!(text.contains("END OF TERMS AND CONDITIONS") && text.contains("self_cell notice"), "{text}");
        assert!(!text.contains("gpl terms"), "the alternative not chosen stays out: {text}");
        let record = "used under Apache-2.0, chosen from Apache-2.0 OR GPL-2.0-only";
        assert!(text.contains(record) && table(&[third]).contains(record), "the choice is recorded");

        let refused = |c: &Choice, why: &str| {
            let err = chosen_files(read(), c, None).err().unwrap_or_default();
            assert!(!err.is_empty(), "{why}");
            err
        };
        let unlisted_notice = Choice { files: vec![pinned("LICENSE-APACHE", APACHE_2_0)], ..choice.clone() };
        assert!(refused(&unlisted_notice, "an unreviewed NOTICE").contains("NOTICE"));
        let absent = Choice { files: vec![pinned("LICENSE-MIT", "x"), pinned("NOTICE", "self_cell notice")], ..choice.clone() };
        assert!(refused(&absent, "a file the package doesn't publish").contains("LICENSE-MIT"));
        let gpl =
            Choice { files: vec![pinned("LICENSE-GPLv2", "GNU GENERAL PUBLIC LICENSE\ngpl terms"), pinned("NOTICE", "self_cell notice")], ..choice.clone() };
        refused(&gpl, "the other side's text, even pinned");

        package.write("LICENSE-APACHE", &format!("{APACHE_2_0}\nAlso under the GPL, version 2.\n"));
        assert!(refused(&choice, "changed since review").contains("SHA-256"));
        package.write("LICENSE-APACHE", "");
        let empty = Choice { files: vec![pinned("LICENSE-APACHE", ""), pinned("NOTICE", "self_cell notice")], ..choice.clone() };
        refused(&empty, "an empty licence file, even pinned");
    }

    /// `notices` refuses a graph the licence check refuses, choices included, before reading any
    /// package or writing anything.
    #[test]
    fn notices_refuse_a_choice_the_licence_check_refuses() {
        let meta = serde_json::json!({
            "packages": [{ "id": "self_cell 1.3.0", "name": "self_cell", "version": "1.3.0", "license": "Apache-2.0 OR GPL-2.0-only",
                           "manifest_path": "/nonexistent/self_cell/Cargo.toml" }],
            "resolve": { "nodes": [{ "id": "self_cell 1.3.0", "deps": [] }] },
            "workspace_members": []
        });
        let choice = |licence: &str| Choice {
            name: "self_cell".into(),
            version: "1.3.0".into(),
            licence: licence.into(),
            files: vec![pinned("LICENSE-APACHE", APACHE_2_0)],
            copyright: vec![],
            reason: "test".into(),
        };
        let root = Path::new("/nonexistent");
        assert!(thirds(root, &meta, &deny(), &[choice("Apache-2.0")]).is_ok(), "a valid choice; nothing ships from an empty workspace");
        for bad in [vec![], vec![choice("MIT")], vec![choice("GPL-2.0-only")]] {
            let err = thirds(root, &meta, &deny(), &bad).err().unwrap_or_default();
            assert!(err.iter().any(|e| e.starts_with("licences:")), "{bad:?}: {err:?}");
        }
    }
}
