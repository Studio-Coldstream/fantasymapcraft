//! `cargo xtask freeze`: what a final version of the map format is remembered by (docs/map-format.md §5.5, docs/releasing.md).
//!
//! Without a flag it is a rehearsal, whatever `DRAFT` says and with nothing changed here: the tree is copied to `target/freeze/tree`, made
//! final there, its golden files are written and every test that reads them, and the format's own, run on it. The files stay in
//! `target/freeze/golden`, to be looked at, and what was built in `target/freeze/target`, which may be removed.
//!
//! `--write` writes them where they are kept, once: only while the version is final here, and only those that are not there yet. `--check`
//! (part of `ci`) holds every one that was committed to what it was then.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use craft_xtask::runner;
use serde_json::{Map, Value};

use crate::gate::git;

/// Where the golden files are kept.
const GOLDEN: &str = "crates/testkit/testdata/golden";
/// Their lists, which gain entries and lose or change none.
const LISTS: [&str; 2] = ["maps.json", "recovery.json"];
/// Where `DRAFT` stands, and how.
const BUNDLE: &str = "crates/format/src/bundle.rs";
const IS_DRAFT: &str = "pub const DRAFT: bool = true;";
const IS_FINAL: &str = "pub const DRAFT: bool = false;";
/// The tests a rehearsal runs on the copy: those of the golden files, and all of the format's.
const TESTS: [&[&str]; 2] = [&["-p", "fantasymapcraft-testkit", "--test", "it", "golden::"], &["-p", "fantasymapcraft-format"]];

pub fn run(root: &Path, write: bool, check: bool) -> Result<(), String> {
    match (write, check) {
        (true, true) => Err("give --write or --check, not both".into()),
        (true, false) => write_here(root),
        (false, true) => kept(root),
        (false, false) => rehearse(root),
    }
}

/// Whether the version is a draft in the tree at `root`.
fn is_draft(root: &Path) -> Result<bool, String> {
    let text = std::fs::read_to_string(root.join(BUNDLE)).map_err(|e| format!("{BUNDLE}: {e}"))?;
    match (text.matches(IS_DRAFT).count(), text.matches(IS_FINAL).count()) {
        (1, 0) => Ok(true),
        (0, 1) => Ok(false),
        _ => Err(format!("{BUNDLE} does not say once whether the version is a draft (`{IS_DRAFT}`)")),
    }
}

fn write_here(root: &Path) -> Result<(), String> {
    if is_draft(root)? {
        return Err(format!(
            "the map format is a draft here, so nothing was written. Making it final is the owner's decision and cannot be taken back: \
             rehearse it (`cargo xtask freeze`), then change `{IS_DRAFT}` in {BUNDLE} to false and run this again (docs/releasing.md)"
        ));
    }
    kept(root)?;
    golden(root, root, None)?;
    test(root, root, TESTS[0], None)?;
    println!("freeze: written to {GOLDEN}; look at the pictures and the .json files, then commit them. They are never changed again.");
    Ok(())
}

fn rehearse(root: &Path) -> Result<(), String> {
    let at = root.join("target/freeze");
    let (tree, target, out) = (at.join("tree"), at.join("target"), at.join("golden"));
    for old in [&tree, &out] {
        if old.exists() {
            std::fs::remove_dir_all(old).map_err(|e| format!("{}: {e}", old.display()))?;
        }
    }
    // What git would commit, as it stands now.
    let files = git(root, &["-c", "core.quotepath=off", "ls-files", "-co", "--exclude-standard"]).ok_or("git ls-files failed")?;
    for file in files.lines().filter(|f| root.join(f).is_file()) {
        let to = tree.join(file);
        to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::copy(root.join(file), &to)).map_err(|e| format!("{file}: {e}"))?;
    }
    if is_draft(&tree)? {
        let text = std::fs::read_to_string(tree.join(BUNDLE)).map_err(|e| format!("{BUNDLE}: {e}"))?;
        std::fs::write(tree.join(BUNDLE), text.replace(IS_DRAFT, IS_FINAL)).map_err(|e| format!("{BUNDLE}: {e}"))?;
        println!("freeze: a rehearsal on a copy in {}, in which the version is final; nothing here is changed", tree.display());
    }
    golden(root, &tree, Some(&target))?;
    copy_all(&tree.join(GOLDEN), &out)?;
    // All of them, so that one run says everything that is in the way.
    let failed: Vec<String> = TESTS.iter().filter_map(|t| test(root, &tree, t, Some(&target)).err()).collect();
    if !failed.is_empty() {
        return Err(format!("the version cannot be made final yet: {}. The golden files are in {}", failed.join("; "), out.display()));
    }
    std::fs::remove_dir_all(&tree).map_err(|e| format!("{}: {e}", tree.display()))?;
    println!("freeze: rehearsed, and everything holds. The golden files are in {}, to be looked at.", out.display());
    Ok(())
}

/// A cargo command in `tree`, run with the settings of `root`'s own.
fn cargo(root: &Path, tree: &Path, target: Option<&Path>) -> Command {
    let mut c = runner::cargo(root);
    c.current_dir(tree);
    if let Some(target) = target {
        c.env("CARGO_TARGET_DIR", target);
    }
    c
}

/// Writes the golden files that `tree` has not.
fn golden(root: &Path, tree: &Path, target: Option<&Path>) -> Result<(), String> {
    let mut c = cargo(root, tree, target);
    c.args(["run", "--locked", "-p", "fantasymapcraft-testkit", "--example", "golden"]);
    runner::run(c, "cargo run -p fantasymapcraft-testkit --example golden").map_err(|e| format!("the golden files could not be made: {e}"))
}

fn test(root: &Path, tree: &Path, which: &[&str], target: Option<&Path>) -> Result<(), String> {
    let mut c = cargo(root, tree, target);
    c.args(["test", "--locked", "--no-fail-fast"]).args(which);
    runner::run(c, &format!("cargo test {}", which.join(" "))).map_err(|e| format!("cargo test {}: {e}", which.join(" ")))
}

fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
    let told = |e: std::io::Error| format!("{}: {e}", from.display());
    std::fs::create_dir_all(to).map_err(told)?;
    for entry in std::fs::read_dir(from).map_err(told)? {
        let path = entry.map_err(told)?.path();
        let Some(name) = path.file_name() else { continue };
        if path.is_dir() {
            copy_all(&path, &to.join(name))?;
        } else {
            std::fs::copy(&path, to.join(name)).map_err(told)?;
        }
    }
    Ok(())
}

/// Holds every golden file that was ever committed to what it was: none is changed or gone, and no entry of a list. Along the first parents,
/// so what a branch did before it was merged is one change.
fn kept(root: &Path) -> Result<(), String> {
    let mut wrong = BTreeSet::new();
    let mut look = |said: &str, before: &str, after: Option<&str>| {
        for line in said.lines() {
            let Some((how, file)) = line.split_once('\t') else { continue };
            let list = LISTS.iter().any(|l| file == format!("{GOLDEN}/{l}"));
            let had = || git(root, &["show", &format!("{before}:{file}")]).and_then(|t| serde_json::from_str::<Map<String, Value>>(&t).ok());
            let has = || match after {
                Some(commit) => git(root, &["show", &format!("{commit}:{file}")]),
                None => std::fs::read_to_string(root.join(file)).ok(),
            };
            let grew = || {
                let has = has().and_then(|t| serde_json::from_str::<Map<String, Value>>(&t).ok());
                had().zip(has).is_some_and(|(had, has)| had.iter().all(|(name, was)| has.get(name) == Some(was)))
            };
            if how != "A" && !(how == "M" && list && grew()) {
                wrong.insert(format!("{file} ({})", after.unwrap_or("not committed")));
            }
        }
    };
    let args = ["log", "--first-parent", "-m", "--no-renames", "--format=%H", "--", GOLDEN];
    let commits = git(root, &args).ok_or("git log failed")?;
    for commit in commits.lines().filter(|c| !c.is_empty()) {
        let parent = format!("{commit}^1");
        // The first commit of all has none before it, so it can only have added them.
        if git(root, &["rev-parse", "--verify", "--quiet", &parent]).is_some() {
            let changes = git(root, &["diff", "--no-renames", "--name-status", &parent, commit, "--", GOLDEN]).ok_or("git diff failed")?;
            look(&changes, &parent, Some(commit));
        }
    }
    let now = git(root, &["diff", "--no-renames", "--name-status", "HEAD", "--", GOLDEN]).ok_or("git diff failed")?;
    look(&now, "HEAD", None);
    if wrong.is_empty() {
        println!("freeze: ok (no golden file was changed since it was written)");
        return Ok(());
    }
    Err(format!(
        "golden files are written once and never changed, for a program that reads them otherwise reads people's maps otherwise: {}",
        wrong.into_iter().collect::<Vec<_>>().join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Golden files may be added, and entries to their lists; none that was committed may change or go, committed or not.
    #[test]
    fn a_golden_file_that_was_committed_never_changes() {
        let dir = std::env::temp_dir().join(format!("fmc-freeze-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let golden = dir.join(GOLDEN);
        std::fs::create_dir_all(&golden).unwrap();
        let run = |args: &[&str]| {
            let who = ["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"];
            assert!(Command::new("git").current_dir(&dir).args(who).args(args).output().unwrap().status.success(), "{args:?}");
        };
        let put = |file: &str, text: &str| std::fs::write(golden.join(file), text).unwrap();
        run(&["init", "-q"]);
        run(&["commit", "--allow-empty", "-qm", "before"]);
        assert!(kept(&dir).is_ok(), "there are none");
        put("a.fmap", "one");
        put("maps.json", r#"{"a": 1}"#);
        run(&["add", "."]);
        run(&["commit", "-qm", "written"]);
        put("b.fmap", "two");
        put("maps.json", r#"{"a": 1, "b": 2}"#);
        run(&["add", "."]);
        assert!(kept(&dir).is_ok(), "one more, and its entry");
        run(&["commit", "-qm", "one more"]);
        assert!(kept(&dir).is_ok());
        for (file, text) in [("a.fmap", "changed"), ("maps.json", r#"{"a": 3, "b": 2}"#), ("maps.json", r#"{"b": 2}"#)] {
            put(file, text);
            assert!(kept(&dir).unwrap_err().contains(file), "{file}: {text}");
            run(&["checkout", "-q", "--", "."]);
        }
        std::fs::remove_file(golden.join("b.fmap")).unwrap();
        run(&["commit", "-qam", "gone"]);
        assert!(kept(&dir).unwrap_err().contains("b.fmap"), "also once it is committed");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
