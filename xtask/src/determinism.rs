//! `determinism [--static] [ARGS]` and `determinism compare FIRST SECOND` (P1-D1, architecture §4.3,
//! decision D45).
//!
//! Static checks, then the replay:
//!
//! - **Canonical lists.** Every geometry crate's `clippy.toml` bans the platform maths functions and
//!   `mul_add` for `f32` and `f64` ([`CANON_BANS`]): their last bit varies by target.
//! - **Clocks and randomness.** Non-test code under `src/` of crates ranked below the UI/host crates (rank < 80) names no
//!   clock (`Instant`, `SystemTime`, `UNIX_EPOCH`, `std::time` but its `Duration`), no randomness
//!   (`rand` and its relatives, `RandomState`) and no hash collection (`HashMap`, `HashSet` and
//!   their relatives, whose iteration order is random), unless the file and the name are in
//!   [`ALLOWED`] with a reason; an entry nothing matches any more fails too. Test code is
//!   `#[cfg(test)]` items and the files of `#[cfg(test)] mod name;`; comments and string and
//!   character literals are not read ([`blank`]: one lexer state over the whole file).
//! - **The replay** (`fmc-determinism` in `testkit`): the conformance corpus through the engine with
//!   batch splits and one and many workers, every output hashed; it writes
//!   `target/determinism/<target>.json` (target triple, commit, dirty flag, per-case hashes).
//!
//! **Limits of the scan.** It matches names as written, so it is a tripwire, not a proof. It does
//! not see a dependency renamed in `Cargo.toml` or a name re-exported under another one by a
//! dependency (`use some_crate::Clock as C`), an RNG or clock API whose name is not in [`NAMES`], or
//! nondeterminism that names nothing: results that depend on thread scheduling or on addresses,
//! and floating-point reductions whose order depends on how work was split. Those are what the
//! replay is for. A `#[path]` test module or an item under `cfg(any(test, …))` is read as code: a
//! hit to list, not a miss.
//!
//! `--static` runs the static checks alone; ARGS go to `fmc-determinism`. `compare` diffs two files
//! (from different targets at P1 exit) and names the first differing case. Not in `ci` or the gate.
//!
//! **Other targets** (D45): `--on wine` cross-builds `fmc-determinism` for the gate's Wine target
//! with the gate's linker ([`gate::Wine`], a prefix of its own in `target/determinism/`) and runs it
//! under Wine, writing `target/determinism/x86_64-pc-windows-gnullvm-wine.json`; `--on win` and
//! `--on mac` run it on the test boxes the way `cargo xtask remote` runs the tests
//! ([`remote::determinism`]), at `HEAD` of a clean tree, and fetch the file as
//! `target/determinism/<the box's target>.json`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use craft_xtask::runner;

use crate::layers::{self, Place};
use crate::remote::{self, BoxKind};
use crate::{gate, metadata, select};

/// The crates that define, store or derive geometry (architecture §4.3), with `base` (the
/// canonical arithmetic itself) and `stroke` (the Hand writes the stored knots). Those not
/// written yet are checked once they exist.
pub const GEOMETRY: &[&str] = &[
    // sorted
    "fantasymapcraft-base",
    "fantasymapcraft-battle",
    "fantasymapcraft-brush",
    "fantasymapcraft-brush-model",
    "fantasymapcraft-city",
    "fantasymapcraft-derive",
    "fantasymapcraft-geom",
    "fantasymapcraft-lines",
    "fantasymapcraft-marks",
    "fantasymapcraft-paper",
    "fantasymapcraft-region",
    "fantasymapcraft-scatter",
    "fantasymapcraft-stroke",
    "fantasymapcraft-text",
    "fantasymapcraft-worldgen",
];

/// The methods a geometry crate's `clippy.toml` bans (architecture §4.3, CONCEPT B.6): the
/// platform maths library's, whose last bit varies by target, and the fused multiply-add.
pub const CANON_BANS: &[&str] = &[
    // sorted
    "f32::acos",
    "f32::acosh",
    "f32::asin",
    "f32::asinh",
    "f32::atan",
    "f32::atan2",
    "f32::atanh",
    "f32::cbrt",
    "f32::cos",
    "f32::cosh",
    "f32::exp",
    "f32::exp2",
    "f32::exp_m1",
    "f32::hypot",
    "f32::ln",
    "f32::ln_1p",
    "f32::log",
    "f32::log10",
    "f32::log2",
    "f32::mul_add",
    "f32::powf",
    "f32::powi",
    "f32::sin",
    "f32::sin_cos",
    "f32::sinh",
    "f32::tan",
    "f32::tanh",
    "f64::acos",
    "f64::acosh",
    "f64::asin",
    "f64::asinh",
    "f64::atan",
    "f64::atan2",
    "f64::atanh",
    "f64::cbrt",
    "f64::cos",
    "f64::cosh",
    "f64::exp",
    "f64::exp2",
    "f64::exp_m1",
    "f64::hypot",
    "f64::ln",
    "f64::ln_1p",
    "f64::log",
    "f64::log10",
    "f64::log2",
    "f64::mul_add",
    "f64::powf",
    "f64::powi",
    "f64::sin",
    "f64::sin_cos",
    "f64::sinh",
    "f64::tan",
    "f64::tanh",
];

/// The names the scan reports: clocks, randomness and hash collections.
const NAMES: &[&str] = &[
    // sorted
    "Instant",
    "OsRng",
    "RandomState",
    "SystemTime",
    "UNIX_EPOCH",
    "fastrand",
    "getrandom",
    "rand",
    "thread_rng",
];

/// Scan hits that are allowed: (file, name, why). The file is relative to the workspace root.
pub const ALLOWED: &[(&str, &str, &str)] = &[
    // sorted
    ("crates/platform/src/fs.rs", "UNIX_EPOCH", "a file's own time of writing as a number, to tell whether it changed; no geometry reads it"),
    ("crates/platform/src/fs.rs", "std::time", "a file's own time of writing, and the waits between tries of a rename; no geometry reads them"),
    ("crates/platform/src/lib.rs", "Instant", "the monotonic clock behind base::Clock, which lower crates receive"),
    ("crates/platform/src/lib.rs", "SystemTime", "the wall clock behind base::Clock, which lower crates receive"),
    ("crates/platform/src/lib.rs", "UNIX_EPOCH", "the wall clock behind base::Clock, which lower crates receive"),
    ("crates/platform/src/lib.rs", "std::time", "the clocks behind base::Clock, which lower crates receive"),
    ("crates/platform/src/maps.rs", "RandomState", "session_nonce: new maps' ids must differ between sessions; no geometry reads it"),
    ("crates/platform/src/maps.rs", "SystemTime", "session_nonce mixes in the time; no geometry reads it"),
    ("crates/platform/src/maps.rs", "UNIX_EPOCH", "session_nonce mixes in the time; no geometry reads it"),
    ("crates/platform/src/maps.rs", "std::time", "session_nonce mixes in the time; no geometry reads it"),
];

/// Where the replay runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Host,
    /// The gate's Wine target, under Wine here.
    Wine,
    /// A test box, over SSH.
    Box(BoxKind),
}

/// `--static` and `--on <host|wine|win|mac>` taken out of `args`; the rest go to `fmc-determinism`.
pub fn parse_args<'a>(args: &[&'a str]) -> Result<(bool, On, Vec<&'a str>), String> {
    let (mut static_only, mut on, mut rest) = (false, None, Vec::new());
    let mut it = args.iter();
    while let Some(&a) = it.next() {
        match a {
            "--static" => static_only = true,
            "--on" if on.is_none() => {
                on = Some(match it.next().copied() {
                    Some("host") => On::Host,
                    Some("wine") => On::Wine,
                    Some("win" | "windows") => On::Box(BoxKind::Win),
                    Some("mac" | "macos") => On::Box(BoxKind::Mac),
                    other => return Err(format!("--on {}: host, wine, win or mac", other.unwrap_or(""))),
                })
            }
            "--on" => return Err("--on given twice".into()),
            _ => rest.push(a),
        }
    }
    let on = on.unwrap_or(On::Host);
    if static_only && on != On::Host {
        return Err("--static runs no replay: it takes no --on".into());
    }
    Ok((static_only, on, rest))
}

pub fn run(root: &Path, args: &[&str]) -> bool {
    if args.first() == Some(&"compare") {
        return report(compare(root, &args[1..]));
    }
    let (static_only, on, rest) = match parse_args(args) {
        Ok(p) => p,
        Err(e) => return report(Err(e)),
    };
    let start = Instant::now();
    let checks = static_checks(root);
    let replay = match on {
        _ if static_only => Ok(()),
        On::Host => replay(root, &rest),
        On::Wine => wine_replay(root, &rest),
        On::Box(kind) => remote::determinism(root, kind, &rest),
    };
    let ok = report(checks) & report(replay);
    println!("determinism: {} in {:.0} s", if ok { "ok" } else { "FAILED" }, start.elapsed().as_secs_f64());
    ok
}

fn report(r: Result<(), String>) -> bool {
    match r {
        Ok(()) => true,
        Err(e) => {
            eprintln!("determinism: {e}");
            false
        }
    }
}

fn scanned_for_determinism(name: &str) -> bool {
    matches!(layers::place(name), Some(Place::Layer(rank)) if rank <= layers::DETERMINISM_TOP)
}

/// The canonical lists and the scan, every problem printed.
fn static_checks(root: &Path) -> Result<(), String> {
    let meta = metadata::load(root, &["--no-deps"])?;
    let members = layers::members(root, &meta);
    let mut problems = Vec::new();
    let mut checked = 0;
    for m in members.iter().filter(|m| GEOMETRY.contains(&m.name.as_str())) {
        checked += 1;
        let path = root.join(&m.dir).join("clippy.toml");
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| toml::from_str::<toml::Table>(&t).map_err(|e| e.to_string())) {
            Ok(cfg) => problems.extend(missing_canon(&format!("{}/clippy.toml", m.dir), &cfg)),
            Err(e) => problems.push(format!("{}/clippy.toml: {e}", m.dir)),
        }
    }
    for name in GEOMETRY.iter().filter(|n| layers::place(n).is_none()) {
        problems.push(format!("{name}: in GEOMETRY but not in the layer map"));
    }
    let scanned: Vec<&layers::Member> = members.iter().filter(|m| scanned_for_determinism(&m.name)).collect();
    let mut files = Vec::new();
    for m in &scanned {
        let out = Command::new("git")
            .current_dir(root)
            .args(["ls-files", "-z", "--", &format!("{}/src", m.dir)])
            .output()
            .map_err(|e| format!("can't run git ls-files: {e}"))?;
        if !out.status.success() {
            return Err(format!("git ls-files {}/src: {}", m.dir, out.status));
        }
        for rel in String::from_utf8_lossy(&out.stdout).split('\0').filter(|p| p.ends_with(".rs")) {
            let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
            files.push((rel.to_owned(), text));
        }
    }
    let (hits, stale) = scan(&files, ALLOWED);
    problems.extend(hits.iter().map(|h| format!("{h}: not in determinism::ALLOWED (xtask/src/determinism.rs)")));
    problems.extend(stale.iter().map(|s| format!("ALLOWED lists {s}, which the scan no longer finds: remove it")));
    if problems.is_empty() {
        println!(
            "determinism: static checks ok ({checked} geometry crates carry the canonical lists; {} files of {} crates below rank 80 scanned, {} hits allowed)",
            files.len(),
            scanned.len(),
            ALLOWED.len()
        );
        return Ok(());
    }
    for p in &problems {
        eprintln!("determinism: {p}");
    }
    Err(format!("{} static problem(s)", problems.len()))
}

/// The canonical bans `cfg` (a `clippy.toml`) lacks.
pub fn missing_canon(file: &str, cfg: &toml::Table) -> Vec<String> {
    let have: BTreeSet<&str> = cfg
        .get("disallowed-methods")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_str().or_else(|| e.get("path").and_then(toml::Value::as_str)))
        .collect();
    CANON_BANS
        .iter()
        .filter(|path| !have.contains(**path))
        .map(|path| format!("{file}: disallowed-methods lacks {path} (canonical arithmetic, architecture §4.3)"))
        .collect()
}

/// One reported name: where and what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub file: String,
    pub line: usize,
    pub name: String,
}

impl std::fmt::Display for Hit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.name)
    }
}

/// The hits in `files` ((path, text)) that `allowed` does not list, and the entries of `allowed`
/// nothing matched, as "file: name".
pub fn scan(files: &[(String, String)], allowed: &[(&str, &str, &str)]) -> (Vec<Hit>, Vec<String>) {
    let mut test_files = BTreeSet::new();
    for (path, text) in files {
        test_files.extend(code_lines(text).1.into_iter().map(|m| module_path(path, &m)));
    }
    let mut hits = Vec::new();
    let mut used = BTreeSet::new();
    for (path, text) in files {
        if test_files.iter().any(|(file, dir)| path == file || path.starts_with(dir.as_str())) {
            continue;
        }
        for (line, code) in code_lines(text).0 {
            for name in names_in(&code) {
                match allowed.iter().position(|(f, n, _)| *f == path && *n == name) {
                    Some(i) => {
                        used.insert(i);
                    }
                    None => hits.push(Hit { file: path.clone(), line, name }),
                }
            }
        }
    }
    let stale = allowed.iter().enumerate().filter(|(i, _)| !used.contains(i)).map(|(_, (f, n, _))| format!("{f}: {n}")).collect();
    (hits, stale)
}

/// The file and the folder of test module `name` declared in `path` (`mod name;`).
fn module_path(path: &str, name: &str) -> (String, String) {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let base = match file {
        "lib.rs" | "main.rs" | "mod.rs" => dir.to_owned(),
        _ => format!("{dir}/{}", file.trim_end_matches(".rs")),
    };
    (format!("{base}/{name}.rs"), format!("{base}/{name}/"))
}

/// `text`'s non-test code lines (number from 1, the code with comments and string and character
/// literals blanked by [`blank`]), and the names of the modules declared `#[cfg(test)] mod name;`.
pub fn code_lines(text: &str) -> (Vec<(usize, String)>, Vec<String>) {
    let mut out = Vec::new();
    let mut test_mods = Vec::new();
    // Skipping a test item: its brace depth, and whether its body began.
    let mut skip: Option<(i64, bool)> = None;
    for (i, code) in blank(text).lines().enumerate() {
        let mut rest = code;
        if skip.is_none() {
            let t = rest.trim_start();
            if t.starts_with("#[cfg(test)]") || t.starts_with("#[cfg(all(test") {
                skip = Some((0, false));
                // The item may follow the attribute on its line.
                rest = t.split_once(']').map_or("", |(_, r)| r);
            }
        }
        if let Some((depth, begun)) = skip.as_mut() {
            let t = rest.trim();
            if !*begun && !t.contains('{') && t.ends_with(';') {
                if let Some(name) = t.strip_prefix("mod ").or_else(|| t.strip_prefix("pub mod ")).and_then(|n| n.strip_suffix(';')) {
                    test_mods.push(name.trim().to_owned());
                }
                skip = None;
                continue;
            }
            let opens = rest.matches('{').count() as i64;
            *depth += opens - rest.matches('}').count() as i64;
            *begun |= opens > 0;
            if *begun && *depth <= 0 {
                skip = None;
            }
            continue;
        }
        out.push((i + 1, code.to_owned()));
    }
    (out, test_mods)
}

/// `text` with every comment and the inside of every string and character literal blanked, line
/// breaks kept, so names in them are not read and line numbers still hold. One lexer state over
/// the whole file: line and nested block comments, strings (`"…"`, `b"…"`, `c"…"`, with escapes,
/// over several lines), raw strings (`r"…"`, `r#"…"#` with any number of `#`, `br`, `cr`),
/// character literals (`'a'`, `'\n'`, `b'x'`) told apart from lifetimes and labels (`'a`).
pub fn blank(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let n = c.len();
    let at = |i: usize| c.get(i).copied();
    let ident = |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
    let mut out = String::with_capacity(text.len());
    let blanked = |ch: char| if ch == '\n' { '\n' } else { ' ' };
    let mut i = 0;
    while i < n {
        let ch = c[i];
        let prev_ident = i > 0 && ident(at(i - 1));
        if ch == '/' && at(i + 1) == Some('/') {
            while i < n && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && at(i + 1) == Some('*') {
            let mut depth = 1;
            i += 2;
            out.push_str("  ");
            while i < n && depth > 0 {
                if c[i] == '/' && at(i + 1) == Some('*') {
                    depth += 1;
                    i += 2;
                    out.push_str("  ");
                } else if c[i] == '*' && at(i + 1) == Some('/') {
                    depth -= 1;
                    i += 2;
                    out.push_str("  ");
                } else {
                    out.push(blanked(c[i]));
                    i += 1;
                }
            }
            continue;
        }
        if !prev_ident && (ch == 'r' || (matches!(ch, 'b' | 'c') && at(i + 1) == Some('r'))) {
            let mut j = i + if ch == 'r' { 1 } else { 2 };
            let mut hashes = 0;
            while at(j) == Some('#') {
                hashes += 1;
                j += 1;
            }
            if at(j) == Some('"') {
                out.push('"');
                j += 1;
                while j < n {
                    if c[j] == '"' && (1..=hashes).all(|h| at(j + h) == Some('#')) {
                        j += 1 + hashes;
                        break;
                    }
                    out.push(blanked(c[j]));
                    j += 1;
                }
                out.push('"');
                i = j;
                continue;
            }
        }
        if ch == '"' || (!prev_ident && matches!(ch, 'b' | 'c') && at(i + 1) == Some('"')) {
            i += if ch == '"' { 1 } else { 2 };
            out.push('"');
            while i < n && c[i] != '"' {
                if c[i] == '\\' {
                    out.push(' ');
                    i += 1;
                }
                if i < n {
                    out.push(blanked(c[i]));
                    i += 1;
                }
            }
            out.push('"');
            i += 1;
            continue;
        }
        if ch == '\'' {
            if at(i + 1) == Some('\\') {
                let mut j = i + 3;
                while j < n && c[j] != '\'' && c[j] != '\n' {
                    j += 1;
                }
                out.push_str("' '");
                i = j + 1;
                continue;
            }
            if at(i + 2) == Some('\'') {
                out.push_str("' '");
                i += 3;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// The reported names in one line of code.
fn names_in(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = code.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    while i < bytes.len() {
        if !word(bytes[i]) || (i > 0 && word(bytes[i - 1])) {
            i += 1;
            continue;
        }
        let end = (i..bytes.len()).find(|&j| !word(bytes[j])).unwrap_or(bytes.len());
        let ident = &code[i..end];
        if NAMES.contains(&ident) || ident.ends_with("HashMap") || ident.ends_with("HashSet") {
            out.push(ident.to_owned());
        }
        if ident == "std" && code[end..].starts_with("::time") && !code[end..].starts_with("::time_") {
            let after = code[end + "::time".len()..].trim_start();
            let duration_only = after.starts_with("::Duration") || after.starts_with("::{Duration}");
            if !duration_only {
                out.push("std::time".to_owned());
            }
        }
        i = end;
    }
    out
}

/// The replay: `fmc-determinism` with the target, the commit and the dirty flag, writing
/// `target/determinism/<target>.json`.
fn replay(root: &Path, args: &[&str]) -> Result<(), String> {
    let target = host_triple()?;
    let commit = gate::git(root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = select::dirty(root).unwrap_or(true);
    let out = root.join("target/determinism").join(format!("{target}.json"));
    let mut cmd = runner::cargo(root);
    cmd.args(["run", "--locked", "-p", "fantasymapcraft-testkit", "--bin", "fmc-determinism", "--", "--target", &target, "--commit", &commit, "--out"]);
    cmd.arg(&out);
    if dirty {
        cmd.arg("--dirty");
    }
    cmd.args(args);
    runner::run(cmd, "cargo run -p fantasymapcraft-testkit --bin fmc-determinism")
}

/// The replay under Wine: `fmc-determinism` cross-built for [`gate::WINE_TARGET`] and run by cargo
/// with Wine as the runner, writing `target/determinism/<target>-wine.json`. Its prefix and the
/// linker's shim are in `target/determinism/`, apart from the gate's.
fn wine_replay(root: &Path, args: &[&str]) -> Result<(), String> {
    let dir = root.join("target/determinism");
    let wine = gate::Wine::setup(root, &dir, &dir)?;
    let commit = gate::git(root, &["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = select::dirty(root).unwrap_or(true);
    let out = dir.join(format!("{}-wine.json", gate::WINE_TARGET));
    let label = format!("{} (Wine)", gate::WINE_TARGET);
    let mut cmd = runner::cargo(root);
    cmd.args(["run", "--locked", "--target", gate::WINE_TARGET, "-p", "fantasymapcraft-testkit", "--bin", "fmc-determinism", "--"]);
    cmd.args(["--target", &label, "--commit", &commit, "--out"]).arg(&out);
    if dirty {
        cmd.arg("--dirty");
    }
    cmd.args(args);
    wine.apply(&mut cmd);
    runner::run(cmd, &format!("cargo run -p fantasymapcraft-testkit --bin fmc-determinism --target {} (wine)", gate::WINE_TARGET))
}

/// Builds `fmc-determinism`, for the host or for `target`, with `apply` adding to cargo's environment,
/// and returns the executable.
pub fn build_replay(root: &Path, target: Option<&str>, apply: &dyn Fn(&mut Command)) -> Result<PathBuf, String> {
    let label =
        format!("cargo build --locked -p fantasymapcraft-testkit --bin fmc-determinism{}", target.map(|t| format!(" --target {t}")).unwrap_or_default());
    let mut c = runner::cargo(root);
    c.args(["build", "--locked", "-p", "fantasymapcraft-testkit", "--bin", "fmc-determinism", "--message-format", "json"]);
    if let Some(t) = target {
        c.args(["--target", t]);
    }
    apply(&mut c);
    eprintln!("$ {label}");
    let out = c.stderr(std::process::Stdio::inherit()).output().map_err(|e| format!("{label}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{label}: exited with {}", out.status));
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == "fmc-determinism")
        .find_map(|m| m["executable"].as_str().map(PathBuf::from))
        .ok_or_else(|| format!("{label}: cargo named no executable"))
}

fn compare(root: &Path, files: &[&str]) -> Result<(), String> {
    let [a, b] = files else { return Err("usage: cargo xtask determinism compare FIRST.json SECOND.json".into()) };
    let here = std::env::current_dir().map_err(|e| format!("the current folder: {e}"))?;
    let abs = |p: &str| -> PathBuf { here.join(p) };
    let mut cmd = runner::cargo(root);
    cmd.args(["run", "--locked", "-p", "fantasymapcraft-testkit", "--bin", "fmc-determinism", "--", "compare"]);
    cmd.arg(abs(a)).arg(abs(b));
    runner::run(cmd, "cargo run -p fantasymapcraft-testkit --bin fmc-determinism -- compare")
}

/// This toolchain's host triple, from `rustc -vV`.
fn host_triple() -> Result<String, String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let out = Command::new(rustc).arg("-vV").output().map_err(|e| format!("can't run rustc -vV: {e}"))?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.strip_prefix("host: ").map(str::to_owned)).ok_or_else(|| "rustc -vV names no host".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mapped_rank_below_ui_and_hosts_is_scanned() {
        for &(name, place) in layers::MAP {
            let expected = matches!(place, Place::Layer(rank) if rank < 80);
            assert_eq!(scanned_for_determinism(name), expected, "{name}: {place:?}");
        }
    }

    fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
    }

    #[test]
    fn an_unlisted_clock_randomness_or_hash_map_fails_and_a_listed_one_passes() {
        let code =
            "use std::collections::HashMap;\nfn now() -> std::time::Instant {\n    std::time::Instant::now()\n}\nfn seed() -> u64 {\n    rand::random()\n}\n";
        let fs = files(&[("crates/x/src/lib.rs", code)]);
        let (hits, stale) = scan(&fs, &[]);
        let named: BTreeSet<&str> = hits.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(named, BTreeSet::from(["HashMap", "Instant", "rand", "std::time"]), "{hits:?}");
        assert!(hits.iter().any(|h| h.line == 3 && h.name == "Instant"), "the line is named: {hits:?}");
        assert!(stale.is_empty());
        let allowed = [
            ("crates/x/src/lib.rs", "HashMap", "a lookup only"),
            ("crates/x/src/lib.rs", "Instant", "the clock"),
            ("crates/x/src/lib.rs", "rand", "a nonce"),
            ("crates/x/src/lib.rs", "std::time", "the clock"),
        ];
        assert_eq!(scan(&fs, &allowed), (Vec::new(), Vec::new()), "listed hits pass");
        // An entry for another file does not cover it, and an entry nothing matches is reported.
        let (hits, stale) = scan(&fs, &[("crates/y/src/lib.rs", "HashMap", "elsewhere")]);
        assert!(hits.iter().any(|h| h.name == "HashMap"));
        assert_eq!(stale, ["crates/y/src/lib.rs: HashMap"]);
    }

    #[test]
    fn test_code_comments_strings_and_durations_are_not_hits() {
        let code = "use std::time::Duration;\n// an Instant in a comment\nconst W: &str = \"HashSet {\";\nconst T: std::time::Duration = std::time::Duration::from_secs(1);\nfn f(c: char) -> bool { c == '{' }\n#[cfg(test)]\nmod tests {\n    use std::collections::HashMap;\n    fn g() {\n        let _ = std::time::Instant::now();\n    }\n}\n#[cfg(test)]\nmod more;\nfn after() -> FxHashSet<u8> { todo() }\n";
        let fs = files(&[
            ("crates/x/src/lib.rs", code),
            ("crates/x/src/more.rs", "use std::time::SystemTime;\n"),
            ("crates/x/src/more/deep.rs", "use std::collections::HashSet;\n"),
        ]);
        let (hits, _) = scan(&fs, &[]);
        assert_eq!(hits, [Hit { file: "crates/x/src/lib.rs".into(), line: 15, name: "FxHashSet".into() }], "only the code after the test items");
    }

    #[test]
    fn code_after_a_literal_or_comment_over_several_lines_is_read_and_names_inside_them_are_not() {
        let code = concat!(
            "const DESCRIPTION: &str = \"description\n",
            "\"; fn sample() { rand::random::<u64>(); }\n",
            "const RAW: &str = r#\"a \"HashMap\" quoted\n",
            "and Instant\"#; fn clock() -> SystemTime { now() }\n",
            "/* outer /* inner HashSet */ still a comment: RandomState\n",
            "*/ fn seed() -> OsRng { rng() }\n",
            "const QUOTE: char = '\"'; fn map<'a>(m: &'a HashMap<u8, u8>) {}\n",
            "const TEXT: &[u8] = b\"thread_rng \\\" UNIX_EPOCH\"; const E: char = '\\''; fn f() -> FxHashSet<u8> { x }\n",
        );
        let (hits, _) = scan(&files(&[("crates/x/src/lib.rs", code)]), &[]);
        let found: Vec<(usize, &str)> = hits.iter().map(|h| (h.line, h.name.as_str())).collect();
        assert_eq!(found, [(2, "rand"), (4, "SystemTime"), (6, "OsRng"), (7, "HashMap"), (8, "FxHashSet")]);
    }

    #[test]
    fn on_names_where_the_replay_runs_and_the_rest_go_to_the_replay() {
        assert_eq!(parse_args(&["--filter", "burst"]), Ok((false, On::Host, vec!["--filter", "burst"])));
        assert_eq!(parse_args(&["--on", "wine", "--zoom", "1"]), Ok((false, On::Wine, vec!["--zoom", "1"])));
        assert_eq!(parse_args(&["--on", "win"]), Ok((false, On::Box(BoxKind::Win), vec![])));
        assert_eq!(parse_args(&["--jobs", "2", "--on", "macos"]), Ok((false, On::Box(BoxKind::Mac), vec!["--jobs", "2"])));
        assert_eq!(parse_args(&["--static"]), Ok((true, On::Host, vec![])));
        assert!(parse_args(&["--on"]).is_err());
        assert!(parse_args(&["--on", "linux"]).is_err());
        assert!(parse_args(&["--on", "win", "--on", "mac"]).is_err());
        assert!(parse_args(&["--static", "--on", "mac"]).is_err(), "--static runs nothing on a box");
    }

    #[test]
    fn a_geometry_crate_without_a_canonical_ban_is_named() {
        let full: String = CANON_BANS.iter().map(|p| format!("    {{ path = \"{p}\", reason = \"r\" }},\n")).collect();
        let cfg: toml::Table = toml::from_str(&format!("disallowed-methods = [\n{full}]\n")).unwrap();
        assert!(missing_canon("c/clippy.toml", &cfg).is_empty());
        let cut: toml::Table =
            toml::from_str(&format!("disallowed-methods = [\n{}]\n", full.replace("    { path = \"f64::mul_add\", reason = \"r\" },\n", ""))).unwrap();
        assert_eq!(missing_canon("c/clippy.toml", &cut), ["c/clippy.toml: disallowed-methods lacks f64::mul_add (canonical arithmetic, architecture §4.3)"]);
    }
}
