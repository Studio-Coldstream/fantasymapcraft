//! `gate --auto`: the steps a change needs, chosen from its diff (decision D59), fail-safe.
//!
//! The change is `git diff --raw -M --ignore-submodules=none <base> <head>`: the base is `origin/main`
//! fetched in the same run, the head is `HEAD` of a clean tree ([`STATUS`]: untracked files and
//! submodules count, whatever the configuration says), and the base must be an ancestor of the head.
//! Both are recorded in the report, and the gate fetches main again at its end and fails if it moved.
//! A dirty tree, an unfetched base, a base that is not an ancestor, an empty diff or a record this
//! module does not know **fails**: it never becomes a docs pass.
//!
//! Every path is classified, a rename or copy by both its old and its new name, a deletion by the
//! deleted name, and the most conservative class wins:
//!
//! - [`Class::Full`], the full gate with the durability tests: a path under [`FULL_PATHS`], a file
//!   named in [`FULL_FILE_NAMES`] or below a folder named in [`FULL_DIR_NAMES`] anywhere, any change
//!   that is not to a regular file's contents (a symlink or a submodule on either side, a type change,
//!   a mode-only change), and any path the rules below do not know.
//! - [`Class::Code`], the full gate without durability: any other path under [`CODE_DIRS`]
//!   (`apps/`, `crates/`, `packs/`, `pipelines/`).
//! - [`Class::Docs`], the lightweight steps ([`DOCS_STEPS`]): a non-executable regular Markdown file
//!   (`*.md`) outside `apps/`, `crates/`, `packs/`, `pipelines/`, `third_party/` and `xtask/`, and not a generated file
//!   ([`FULL_PATHS`] holds those).
//!
//! This module is the single source of these rules; `plan/PROCESS.md` points here.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// What a change needs, from least to most: the order is the conservativeness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Markdown outside the code: the lightweight steps only.
    Docs,
    /// Code that no durability rule names: every step but the durability tests at nightly seeds.
    Code,
    /// Everything, the durability tests at nightly seeds included.
    Full,
}

impl Class {
    pub fn describe(self) -> &'static str {
        match self {
            Class::Docs => "docs gate (Markdown only)",
            Class::Code => "full gate without durability",
            Class::Full => "full gate with durability",
        }
    }
}

/// Paths that select the full gate with durability: an entry ending in `/` covers everything below it,
/// any other entry that one file. The crates whose types are written to or replayed from the journal
/// and bundles, the journal itself, `platform`'s file system, all of `engine` (its durability boundary
/// is not stable enough for a file list), `testkit`'s kill harness and in-memory file system, the
/// generated licence files, the dependency set and its policy, vendored code and xtask.
pub const FULL_PATHS: &[&str] = &[
    // sorted
    "ATTRIBUTION.md",
    "Cargo.lock",
    "NOTICE",
    "crates/base/",
    "crates/brush-model/",
    "crates/doc/",
    "crates/engine/",
    "crates/format/",
    "crates/journal/",
    "crates/platform/",
    "crates/testkit/src/kill/",
    "crates/testkit/src/memfs.rs",
    "deny.toml",
    "docs/tools.md",
    "third_party/",
    "xtask/",
];

/// File names that select the full gate wherever they are: manifests, build scripts, lint and
/// toolchain configuration, and the files the durability tests live in.
pub const FULL_FILE_NAMES: &[&str] = &[
    // sorted
    "Cargo.toml",
    "build.rs",
    "clippy.toml",
    "durability.rs",
    "kill.rs",
    "rust-toolchain",
    "rust-toolchain.toml",
];

/// Folder names that select the full gate wherever they are: Cargo's configuration (read from every
/// folder above the one cargo runs in) and the modules durability tests live in.
pub const FULL_DIR_NAMES: &[&str] = &[
    // sorted
    ".cargo",
    "durability",
    "kill",
];

/// Folders whose other paths select the code gate: the crates and apps, the pack pipeline
/// (packtool's code, its policy and records) and the built packs, whose rules `assets` checks and
/// whose rebuild runs in the tests on every target.
pub(crate) const CODE_DIRS: &[&str] = &[
    // sorted
    "apps/",
    "crates/",
    "packs/",
    "pipelines/",
];

/// Folders where Markdown is not documentation: it is code, a pack's file, vendored or generated
/// input.
const NOT_DOCS_DIRS: &[&str] = &[
    // sorted
    "apps/",
    "crates/",
    "packs/",
    "pipelines/",
    "third_party/",
    "xtask/",
];

/// Full-gate selections run every ci check, including host-only `packaging`.
/// The gate steps a docs-only change runs. `licences` and `cards` are among them because they read
/// AGENTS.md: its licence list, and the crate table that links every card. There is no link check yet.
pub const DOCS_STEPS: &[&str] = &[
    // sorted
    "address",
    "cards",
    "environment",
    "fmt",
    "licences",
    "scorecard",
    "secrets",
];

/// One record of `git diff --raw`: the modes of both sides (`000000` for a side that does not exist),
/// its status letter and its path, or for a rename or copy its old and new paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub modes: [String; 2],
    pub status: char,
    pub paths: Vec<String>,
}

/// The modes of a missing side, a regular file and an executable one: every other entry (a symlink,
/// `120000`, a submodule's gitlink, `160000`) selects the full gate with durability.
const NO_FILE: &str = "000000";
const REGULAR: &str = "100644";
const EXECUTABLE: &str = "100755";

impl Change {
    /// The full gate with durability when the change is not to a regular file's contents: a type
    /// change, a symlink, a gitlink or another entry, or a mode-only change.
    fn kind_rule(&self) -> Option<String> {
        if self.status == 'T' {
            return Some(format!("a type change ({} to {}): not a plain file edit, so full", self.modes[0], self.modes[1]));
        }
        if let Some(m) = self.modes.iter().find(|m| ![NO_FILE, REGULAR, EXECUTABLE].contains(&m.as_str())) {
            return Some(format!("mode {m}: a symlink (120000), a submodule (160000) or another entry that is not a regular file, so full"));
        }
        if self.modes.iter().all(|m| m != NO_FILE) && self.modes[0] != self.modes[1] {
            return Some(format!("a mode change ({} to {}), so full", self.modes[0], self.modes[1]));
        }
        None
    }
}

/// A path and the rule that classified it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classified {
    pub status: char,
    pub path: String,
    pub class: Class,
    pub rule: String,
}

/// What `--auto` chose, and from what.
#[derive(Clone, Debug)]
pub struct Selection {
    pub base: String,
    pub head: String,
    pub class: Class,
    pub paths: Vec<Classified>,
}

impl Selection {
    /// The paths that decided the class (all those of the winning class).
    pub fn deciding(&self) -> impl Iterator<Item = &Classified> {
        self.paths.iter().filter(|p| p.class == self.class)
    }

    /// One line: the class and the first path that decided it, with its rule.
    pub fn reason(&self) -> String {
        let deciding: Vec<&Classified> = self.deciding().collect();
        match deciding.first() {
            Some(p) => {
                let more = if deciding.len() > 1 { format!(" and {} more", deciding.len() - 1) } else { String::new() };
                format!("{}: `{}` ({}){more}", self.class.describe(), p.path, p.rule)
            }
            None => self.class.describe().to_string(),
        }
    }
}

/// The class of one path and the rule that gave it.
pub fn classify(path: &str) -> (Class, String) {
    if let Some(p) = FULL_PATHS.iter().find(|p| if p.ends_with('/') { path.starts_with(**p) } else { path == **p }) {
        return (Class::Full, format!("full-gate path `{p}`"));
    }
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().unwrap_or("");
    if FULL_FILE_NAMES.contains(&name) {
        return (Class::Full, format!("full-gate file name `{name}`"));
    }
    if let Some(d) = parts.iter().find(|d| FULL_DIR_NAMES.contains(d)) {
        return (Class::Full, format!("full-gate folder name `{d}`"));
    }
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") || name.is_empty() {
        return (Class::Full, "a path this module can't read: unknown, so full".into());
    }
    if let Some(d) = CODE_DIRS.iter().find(|d| path.starts_with(**d)) {
        return (Class::Code, format!("code under `{d}`"));
    }
    if name.ends_with(".md") && !NOT_DOCS_DIRS.iter().any(|d| path.starts_with(d)) {
        return (Class::Docs, "Markdown outside the code".into());
    }
    (Class::Full, "no rule knows this path: unknown, so full".into())
}

/// Reads `git diff --raw -z --no-abbrev` output: `:<mode> <mode> <object> <object> <status>`, then
/// the path or paths. A status this module does not know (an unmerged path, a broken pair), a malformed
/// header or a record cut short is an error: an ambiguous diff fails.
pub fn parse_raw(out: &[u8]) -> Result<Vec<Change>, String> {
    let text = std::str::from_utf8(out).map_err(|_| "git diff printed a path that is not UTF-8".to_string())?;
    let mut changes = Vec::new();
    if text.is_empty() {
        return Ok(changes);
    }
    // Every field, the last included, ends with a NUL.
    let body = text.strip_suffix('\0').ok_or_else(|| "git diff's output does not end with a NUL".to_string())?;
    let mut fields = body.split('\0');
    while let Some(header) = fields.next() {
        let parts: Vec<&str> = header.strip_prefix(':').map(|h| h.split(' ').collect()).unwrap_or_default();
        let octal = |m: &&str| m.len() == 6 && m.bytes().all(|b| (b'0'..=b'7').contains(&b));
        let object = |o: &&str| o.len() == 40 && o.bytes().all(|b| b.is_ascii_hexdigit());
        let [m0, m1, o0, o1, status] = parts[..] else {
            return Err(format!("git diff printed a record this gate can't read: {header:?}"));
        };
        if !octal(&m0) || !octal(&m1) || !object(&o0) || !object(&o1) {
            return Err(format!("git diff printed a record this gate can't read: {header:?}"));
        }
        let mut chars = status.chars();
        let letter = chars.next().unwrap_or(' ');
        let score = chars.as_str();
        let paths = match letter {
            'A' | 'D' | 'M' | 'T' if score.is_empty() => 1,
            // A rename or copy carries its similarity, a percentage.
            'R' | 'C' if !score.is_empty() && score.len() <= 3 && score.bytes().all(|b| b.is_ascii_digit()) && score.parse::<u8>().is_ok_and(|n| n <= 100) => 2,
            _ => return Err(format!("git diff printed a status this gate does not know: {status:?}")),
        };
        let mut names = Vec::new();
        for _ in 0..paths {
            match fields.next() {
                Some(p) if !p.is_empty() => names.push(p.to_string()),
                _ => return Err(format!("git diff printed a {status} record without its path")),
            }
        }
        changes.push(Change { modes: [m0.to_string(), m1.to_string()], status: letter, paths: names });
    }
    Ok(changes)
}

fn is_commit(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The selection for a change from `base` to `head`, or why there can be none.
pub fn select(base: &str, head: &str, ancestor: bool, dirty: bool, changes: &[Change]) -> Result<Selection, String> {
    if dirty {
        return Err("the tree is dirty: commit or stash first, so the gate runs the commit it names".into());
    }
    if !is_commit(base) || !is_commit(head) {
        return Err(format!("base `{base}` and head `{head}` must both be commits"));
    }
    if !ancestor {
        return Err(format!("the base {base} is not an ancestor of the head {head}: rebase on origin/main first"));
    }
    if base == head || changes.is_empty() {
        return Err(format!("the diff from {base} to {head} is empty: there is nothing to select for (a merged main runs the gate without --auto)"));
    }
    let mut paths = Vec::new();
    for c in changes {
        for p in &c.paths {
            let (class, rule) = match (c.kind_rule(), classify(p)) {
                (Some(rule), _) => (Class::Full, rule),
                // Documentation is a plain Markdown file: an executable one is not known, so full.
                (None, (Class::Docs, _)) if c.modes.iter().any(|m| m == EXECUTABLE) => (Class::Full, "an executable Markdown file: unknown, so full".into()),
                (None, by_path) => by_path,
            };
            paths.push(Classified { status: c.status, path: p.clone(), class, rule });
        }
    }
    let class = paths.iter().map(|p| p.class).max().unwrap_or(Class::Full);
    Ok(Selection { base: base.into(), head: head.into(), class, paths })
}

fn git(root: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git").current_dir(root).args(args).output().map_err(|e| format!("can't run git {}: {e}", args.join(" ")))
}

fn git_text(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = git(root, args)?;
    if !out.status.success() {
        return Err(format!("git {}: {} {}", args.join(" "), out.status, String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The remote-tracking ref `--auto` fetches and compares with.
pub const BASE_REF: &str = "refs/remotes/origin/main";

/// `git status` as every cleanliness check runs it: untracked files and submodules always count,
/// whatever the user's or the repository's configuration says.
pub const STATUS: &[&str] = &["status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none"];

/// Whether the tree has changes, untracked files included.
pub fn dirty(root: &Path) -> Result<bool, String> {
    Ok(!git_text(root, STATUS)?.is_empty())
}

/// What the fetch of `origin main` may take: a network that stops answering must not hold the gate.
const FETCH_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Fetches `origin main`, within [`FETCH_LIMIT`], and returns its commit.
pub fn fetch_base(root: &Path) -> Result<String, String> {
    let refspec = format!("+refs/heads/main:{BASE_REF}");
    let mut c = Command::new("git");
    c.current_dir(root).args(["fetch", "--quiet", "--no-tags", "origin", &refspec]);
    crate::remote::bounded(c, &format!("git fetch origin {refspec}"), FETCH_LIMIT, None, &root.join("target/gate/tmp"))
        .map_err(|e| format!("can't fetch origin main ({e}); the gate compares with a base fetched in this run"))?;
    git_text(root, &["rev-parse", "--verify", &format!("{BASE_REF}^{{commit}}")])
}

/// Fetches `origin main`, then selects for the change from it to `HEAD`.
pub fn from_git(root: &Path) -> Result<Selection, String> {
    let dirty = dirty(root)?;
    let head = git_text(root, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let base = fetch_base(root)?;
    let ancestor = match git(root, &["merge-base", "--is-ancestor", &base, &head])?.status.code() {
        Some(0) => true,
        Some(1) => false,
        other => return Err(format!("git merge-base --is-ancestor {base} {head}: exit {other:?}")),
    };
    // Submodules count however the configuration (`diff.ignoreSubmodules`, `.gitmodules`) says to
    // ignore them, and the modes of both sides come with each path.
    let args = ["diff", "--raw", "-z", "-M", "--no-abbrev", "--ignore-submodules=none", "--no-relative", "--no-ext-diff", "--no-color", &base, &head];
    let out = git(root, &args)?;
    if !out.status.success() {
        return Err(format!("git diff --raw {base} {head}: {} {}", out.status, String::from_utf8_lossy(&out.stderr).trim()));
    }
    select(&base, &head, ancestor, dirty, &parse_raw(&out.stdout)?)
}

/// What the gate's last step checks for a selection made from `base` at `commit`: main first, since
/// its fetch can take minutes, then `HEAD` and the tree, so that nothing that changes during the fetch
/// goes unseen. `fetch` returns main's commit now, `head` the commit at `HEAD`, `dirty` whether the
/// tree has changes.
pub fn verify_end(
    commit: &str,
    base: &str,
    fetch: impl FnOnce() -> Result<String, String>,
    head: impl FnOnce() -> Result<String, String>,
    dirty: impl FnOnce() -> Result<bool, String>,
) -> Result<String, String> {
    let main = fetch()?;
    if main != base {
        return Err(format!("main moved; rerun: origin/main was {base} when the steps were selected and is {main} now"));
    }
    let now = head()?;
    if now != commit {
        return Err(format!("HEAD moved during the run, from {commit} to {now}: the results are not of one commit"));
    }
    if dirty()? {
        return Err("the tree became dirty during the run: the results are not of the commit --auto selected for".into());
    }
    Ok(format!("origin/main is still {}, HEAD still {}", &main[..main.len().min(12)], &now[..now.len().min(12)]))
}

/// [`verify_end`] against the repository at `root`.
pub fn verify_end_in(root: &Path, s: &Selection) -> Result<String, String> {
    verify_end(&s.head, &s.base, || fetch_base(root), || git_text(root, &["rev-parse", "--verify", "HEAD^{commit}"]), || dirty(root))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const BASE: &str = "1111111111111111111111111111111111111111";
    const HEAD: &str = "2222222222222222222222222222222222222222";

    fn change(status: char, paths: &[&str]) -> Change {
        let modes = match status {
            'A' => [NO_FILE, REGULAR],
            'D' => [REGULAR, NO_FILE],
            _ => [REGULAR, REGULAR],
        };
        moded(status, modes, paths)
    }

    fn moded(status: char, modes: [&str; 2], paths: &[&str]) -> Change {
        Change { modes: modes.map(String::from), status, paths: paths.iter().map(|p| p.to_string()).collect() }
    }

    fn class_of(changes: &[Change]) -> Class {
        select(BASE, HEAD, true, false, changes).unwrap().class
    }

    #[test]
    fn a_comparison_that_cannot_be_trusted_fails_and_never_reads_as_docs() {
        let docs = [change('M', &["docs/ROADMAP.md"])];
        assert!(select(BASE, HEAD, true, false, &docs).is_ok());
        assert!(select(BASE, HEAD, true, false, &[]).is_err(), "empty diff");
        assert!(select(HEAD, HEAD, true, false, &docs).is_err(), "base equals head");
        assert!(select(BASE, HEAD, false, false, &docs).is_err(), "base not an ancestor");
        assert!(select(BASE, HEAD, true, true, &docs).is_err(), "dirty tree");
        assert!(select("origin/main", HEAD, true, false, &docs).is_err(), "a base that is not a commit");
    }

    #[test]
    fn a_path_leaving_or_deleted_from_a_durability_path_selects_durability() {
        assert_eq!(class_of(&[change('R', &["crates/journal/src/segment.rs", "crates/geom/src/segment.rs"])]), Class::Full);
        assert_eq!(class_of(&[change('R', &["crates/geom/src/a.rs", "crates/testkit/src/memfs.rs"])]), Class::Full);
        assert_eq!(class_of(&[change('D', &["crates/testkit/src/kill/toy.rs"])]), Class::Full);
        assert_eq!(class_of(&[change('C', &["docs/a.md", "crates/engine/src/x.rs"])]), Class::Full);
        assert_eq!(class_of(&[change('R', &["crates/gpu/src/a.rs", "crates/gpu/src/b.rs"])]), Class::Code);
    }

    #[test]
    fn docs_with_anything_else_is_not_a_docs_change() {
        assert_eq!(class_of(&[change('M', &["README.md"]), change('M', &["docs/ROADMAP.md"])]), Class::Docs);
        assert_eq!(class_of(&[change('M', &["docs/ROADMAP.md"]), change('M', &["Cargo.lock"])]), Class::Full);
        assert_eq!(class_of(&[change('M', &["AGENTS.md"]), change('A', &["crates/gpu/src/x.rs"])]), Class::Code);
        assert_eq!(class_of(&[change('A', &["notes.txt"])]), Class::Full, "an unknown top-level file");
        assert_eq!(class_of(&[change('M', &[".github/workflows/ci.yml"])]), Class::Full);
        assert_eq!(class_of(&[change('M', &["ATTRIBUTION.md"])]), Class::Full, "a generated file, though Markdown");
        assert_eq!(class_of(&[change('M', &["third_party/crates/p-1.0.0/README.md"])]), Class::Full);
        assert_eq!(class_of(&[change('M', &["crates/gpu/README.md"])]), Class::Code, "Markdown in a crate is the crate's");
        assert_eq!(class_of(&[change('M', &["docs/Guide.MD"])]), Class::Full, "only `.md` is known Markdown");
    }

    #[test]
    fn packs_and_the_pipeline_select_the_full_gate_without_durability() {
        for p in [
            "packs/world-parchment/symbols/hill.1.toml",
            "packs/world-parchment/ledger.toml",
            "packs/world-parchment/README.md",
            "pipelines/approvals/world-parchment.toml",
            "pipelines/approvals/sheets/ab.svg",
            "pipelines/snapshots/ab.toml",
            "pipelines/policy.toml",
            "pipelines/packtool/src/assets.rs",
            "pipelines/packtool/README.md",
        ] {
            assert_eq!(classify(p).0, Class::Code, "{p}");
        }
        assert_eq!(classify("pipelines/packtool/Cargo.toml").0, Class::Full, "a manifest is full wherever it is");
        assert_eq!(classify("packsack/x.toml").0, Class::Full, "only the folder `packs/`");
        assert_eq!(classify("pipelines.md").0, Class::Docs, "Markdown beside the folder is documentation");
    }

    #[test]
    fn manifests_build_files_and_durability_modules_select_durability_wherever_they_are() {
        for p in [
            "crates/gpu/Cargo.toml",
            "Cargo.toml",
            "apps/fantasymapcraft/build.rs",
            "crates/gpu/clippy.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            "crates/gpu/.cargo/config.toml",
            "crates/derive/tests/it/durability.rs",
            "crates/gpu/tests/it/kill/case.rs",
            "apps/fantasymapcraft-cli/tests/it/kill.rs",
            "crates/base/src/lib.rs",
            "crates/brush-model/src/lib.rs",
            "crates/engine/src/registry.rs",
            "xtask/src/gate.rs",
            "deny.toml",
            "docs/tools.md",
        ] {
            assert_eq!(classify(p).0, Class::Full, "{p}");
        }
        for p in
            ["crates/brush/src/lib.rs", "crates/testkit/src/conformance/mod.rs", "crates/testkit/tests/it/durable_write.rs", "apps/fantasymapcraft/src/main.rs"]
        {
            assert_eq!(classify(p).0, Class::Code, "{p}");
        }
        // A prefix that only looks like a full-gate crate.
        assert_eq!(classify("crates/document/src/lib.rs").0, Class::Code);
        assert_eq!(classify("crates/a/../journal/x.rs").0, Class::Full, "a path with `..` is not read as the crate it names");
    }

    /// Runs git in `dir` with no user or system configuration but an identity.
    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn the_head_is_compared_with_main_fetched_from_origin_in_the_same_run() {
        let tmp = std::env::temp_dir().join(format!("xtask-select-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (origin, work) = (tmp.join("origin"), tmp.join("work"));
        std::fs::create_dir_all(&origin).unwrap();
        sh(&origin, &["init", "-q"]);
        write(&origin, "crates/journal/src/lib.rs", "// j\n");
        write(&origin, "docs/a.md", "a\n");
        sh(&origin, &["add", "-A"]);
        sh(&origin, &["commit", "-qm", "base"]);
        sh(&tmp, &["clone", "-q", origin.to_str().unwrap(), "work"]);

        // Docs only, then a rename out of a durability crate: by both names, the full gate.
        write(&work, "docs/a.md", "b\n");
        sh(&work, &["commit", "-qam", "docs"]);
        let docs = from_git(&work).unwrap();
        assert_eq!(docs.class, Class::Docs, "{:?}", docs.paths);
        assert_eq!(docs.head, sh(&work, &["rev-parse", "HEAD"]));
        std::fs::create_dir_all(work.join("crates/geom/src")).unwrap();
        sh(&work, &["mv", "crates/journal/src/lib.rs", "crates/geom/src/lib.rs"]);
        sh(&work, &["commit", "-qm", "move"]);
        assert_eq!(from_git(&work).unwrap().class, Class::Full);

        // A dirty tree fails; so does a main that moved on without the head (not an ancestor).
        write(&work, "docs/b.md", "untracked\n");
        assert!(from_git(&work).is_err());
        std::fs::remove_file(work.join("docs/b.md")).unwrap();
        write(&origin, "docs/c.md", "c\n");
        sh(&origin, &["add", "-A"]);
        sh(&origin, &["commit", "-qm", "main moved"]);
        assert!(from_git(&work).unwrap_err().contains("not an ancestor"));
        // Rebased on it, the head compares again; a head equal to main is an empty diff and fails.
        sh(&work, &["reset", "-q", "--hard", "origin/main"]);
        assert!(from_git(&work).unwrap_err().contains("empty"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_change_that_is_not_to_a_regular_files_contents_selects_durability_whatever_its_path() {
        let docs = |modes: [&str; 2]| class_of(&[moded('M', modes, &["docs/input.md"])]);
        assert_eq!(docs([REGULAR, REGULAR]), Class::Docs);
        assert_eq!(docs(["120000", "120000"]), Class::Full, "a symlink named like Markdown");
        assert_eq!(docs(["160000", "160000"]), Class::Full, "a submodule named like Markdown");
        assert_eq!(docs([REGULAR, EXECUTABLE]), Class::Full, "a mode-only change");
        assert_eq!(docs([EXECUTABLE, EXECUTABLE]), Class::Full, "an executable Markdown file");
        assert_eq!(class_of(&[moded('T', [REGULAR, "120000"], &["docs/input.md"])]), Class::Full, "a type change");
        assert_eq!(class_of(&[moded('A', [NO_FILE, "160000"], &["vendor/lib"])]), Class::Full, "a new submodule");
        assert_eq!(class_of(&[moded('D', ["120000", NO_FILE], &["crates/gpu/link"])]), Class::Full, "a symlink deleted in a crate");
        assert_eq!(class_of(&[moded('M', [EXECUTABLE, EXECUTABLE], &["crates/gpu/run.rs"])]), Class::Code, "an executable file in a crate is code");
    }

    /// A raw record: the header and its paths, each ending with a NUL.
    fn raw(modes: [&str; 2], status: &str, paths: &[&str]) -> String {
        let zero = "0".repeat(40);
        let mut s = format!(":{} {} {zero} {zero} {status}\0", modes[0], modes[1]);
        for p in paths {
            s.push_str(p);
            s.push('\0');
        }
        s
    }

    #[test]
    fn raw_records_keep_both_names_and_modes_and_unknown_records_fail() {
        let out = [
            raw([REGULAR, REGULAR], "M", &["docs/a.md"]),
            raw([REGULAR, REGULAR], "R087", &["crates/journal/x.rs", "crates/geom/x.rs"]),
            raw([REGULAR, REGULAR], "C100", &["docs/x.md", "docs/y.md"]),
            raw([REGULAR, NO_FILE], "D", &["gone.md"]),
            raw([NO_FILE, "160000"], "A", &["new file.md"]),
        ]
        .concat();
        let changes = parse_raw(out.as_bytes()).unwrap();
        assert_eq!(changes.len(), 5);
        assert_eq!(changes[1], moded('R', [REGULAR, REGULAR], &["crates/journal/x.rs", "crates/geom/x.rs"]));
        assert_eq!(changes[4], moded('A', [NO_FILE, "160000"], &["new file.md"]));
        assert!(parse_raw(b"").unwrap().is_empty());
        let mut bad = vec![
            raw([REGULAR, REGULAR], "U", &["crates/a.rs"]),
            raw([REGULAR, REGULAR], "X", &["a"]),
            raw([REGULAR, REGULAR], "R087", &["only-one"]),
            raw([REGULAR, REGULAR], "M5", &["a.md"]),
            raw([REGULAR, REGULAR], "R", &["docs/a.md", "docs/b.md"]),
            raw([REGULAR, REGULAR], "C101", &["docs/a.md", "docs/b.md"]),
            raw([REGULAR, REGULAR], "R999", &["docs/a.md", "docs/b.md"]),
            raw([REGULAR, REGULAR], "R+50", &["docs/a.md", "docs/b.md"]),
            raw(["100z44", REGULAR], "M", &["a.md"]),
            raw([REGULAR, REGULAR], "M", &[]),
            "M\0a.md\0".to_string(),
            raw([REGULAR, REGULAR], "M", &["a.md"]).trim_end_matches('\0').to_string(),
            format!(":{REGULAR} {REGULAR} abc def M\0a.md\0"),
        ];
        bad.push(format!("\0{}", raw([REGULAR, REGULAR], "M", &["a.md"])));
        for b in bad {
            assert!(parse_raw(b.as_bytes()).is_err(), "{b:?}");
        }
    }

    /// An origin with `docs/a.md` and a submodule `sub` that `.gitmodules` says to ignore, and a clone
    /// of it in `work` whose configuration hides submodules and untracked files.
    fn fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let tmp = std::env::temp_dir().join(format!("xtask-select-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (origin, work) = (tmp.join("origin"), tmp.join("work"));
        std::fs::create_dir_all(&origin).unwrap();
        sh(&origin, &["init", "-q"]);
        write(&origin, "docs/a.md", "a\n");
        write(&origin, ".gitmodules", "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = all\n");
        sh(&origin, &["add", "-A"]);
        sh(&origin, &["update-index", "--add", "--cacheinfo", &format!("160000,{},sub", "1".repeat(40))]);
        sh(&origin, &["commit", "-qm", "base"]);
        sh(&tmp, &["clone", "-q", "--no-recurse-submodules", origin.to_str().unwrap(), "work"]);
        for (k, v) in [("diff.ignoreSubmodules", "all"), ("status.showUntrackedFiles", "no"), ("status.submoduleSummary", "false")] {
            sh(&work, &["config", k, v]);
        }
        (tmp, origin, work)
    }

    #[test]
    fn submodules_and_untracked_files_count_whatever_git_is_told_to_ignore() {
        let (tmp, _, work) = fixture("submodules");
        // A submodule moved and a Markdown edit: not a docs change.
        write(&work, "docs/a.md", "b\n");
        sh(&work, &["update-index", "--cacheinfo", &format!("160000,{},sub", "2".repeat(40))]);
        sh(&work, &["commit", "-qam", "sub and docs"]);
        let s = from_git(&work).unwrap();
        assert_eq!(s.class, Class::Full, "{:?}", s.paths);
        assert!(s.paths.iter().any(|p| p.path == "sub" && p.class == Class::Full), "{:?}", s.paths);
        // An untracked file makes the tree dirty, though status is told not to show them.
        write(&work, "docs/untracked.md", "x\n");
        assert!(from_git(&work).unwrap_err().contains("dirty"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_named_like_markdown_and_a_mode_change_select_durability() {
        use std::os::unix::fs::PermissionsExt;
        let (tmp, _, work) = fixture("kinds");
        std::os::unix::fs::symlink("a.md", work.join("docs/input.md")).unwrap();
        sh(&work, &["add", "-A"]);
        sh(&work, &["commit", "-qm", "link"]);
        assert_eq!(from_git(&work).unwrap().class, Class::Full);
        sh(&work, &["reset", "-q", "--hard", "origin/main"]);
        std::fs::set_permissions(work.join("docs/a.md"), std::fs::Permissions::from_mode(0o755)).unwrap();
        sh(&work, &["commit", "-qam", "mode"]);
        let s = from_git(&work).unwrap();
        assert_eq!(s.class, Class::Full, "{:?}", s.paths);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn main_advancing_after_the_selection_fails_the_end_of_the_gate() {
        let (tmp, origin, work) = fixture("advance");
        write(&work, "docs/a.md", "b\n");
        sh(&work, &["commit", "-qam", "docs"]);
        let s = from_git(&work).unwrap();
        assert!(verify_end_in(&work, &s).is_ok());
        write(&origin, "docs/c.md", "c\n");
        sh(&origin, &["add", "-A"]);
        sh(&origin, &["commit", "-qm", "main moved on"]);
        let e = verify_end_in(&work, &s).unwrap_err();
        assert!(e.contains("main moved; rerun"), "{e}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_end_of_the_gate_checks_head_and_the_tree_after_its_fetch() {
        use std::cell::Cell;
        let (base, commit) = (BASE.to_string(), HEAD.to_string());
        // The tree changes, or HEAD moves, while main is being fetched.
        let changed = Cell::new(false);
        let fetch = || {
            changed.set(true);
            Ok(base.clone())
        };
        let e = verify_end(&commit, &base, fetch, || Ok(commit.clone()), || Ok(changed.get())).unwrap_err();
        assert!(e.contains("dirty"), "{e}");
        changed.set(false);
        let fetch = || {
            changed.set(true);
            Ok(base.clone())
        };
        let head = || Ok(if changed.get() { "3".repeat(40) } else { commit.clone() });
        let e = verify_end(&commit, &base, fetch, head, || Ok(false)).unwrap_err();
        assert!(e.contains("HEAD moved"), "{e}");
        assert!(verify_end(&commit, &base, || Ok(base.clone()), || Ok(commit.clone()), || Ok(false)).is_ok());
        let e = verify_end(&commit, &base, || Err("offline".into()), || Ok(commit.clone()), || Ok(false)).unwrap_err();
        assert!(e.contains("offline"), "a fetch that fails fails the gate: {e}");
    }
}
