//! `pins`: every craft-libs crate comes from ONE `rev` that is merged on craft-libs `main`, and the
//! root `[patch.crates-io]` git entries equal craft-libs' own at that rev (AGENTS.md rule 10,
//! architecture §1.4). Cargo applies patches only from the root workspace, so ours must repeat them.
//!
//! "Merged on main" is asked of git: craft-libs `main` is fetched (commits only, no trees or files) into a
//! throwaway bare repository, which needs no token and no GitHub CLI; when git or the network fails, the
//! command fails and says so.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::metadata::{self, array, str_of};

const CRAFT_LIBS: &str = "https://github.com/storytold/craft-libs";

pub fn run(root: &Path) -> bool {
    match check(root) {
        Ok(msg) => {
            println!("pins: {msg}");
            true
        }
        Err(problems) => {
            for p in &problems {
                eprintln!("pins: {p}");
            }
            false
        }
    }
}

fn check(root: &Path) -> Result<String, Vec<String>> {
    let meta = metadata::load(root, &["--all-features"]).map_err(|e| vec![e])?;
    let craft: Vec<&Value> = array(&meta, "packages").filter(|p| str_of(p, "source").starts_with(&format!("git+{CRAFT_LIBS}"))).collect();
    let mut problems = Vec::new();
    let mut revs = BTreeSet::new();
    for p in &craft {
        match pinned_rev(str_of(p, "source")) {
            Some(rev) => {
                revs.insert(rev.to_string());
            }
            None => problems.push(format!("{}: from craft-libs without a full `rev` (no branch or tag pins)", str_of(p, "name"))),
        }
    }
    let rev = match revs.len() {
        0 if craft.is_empty() => return Err(vec!["no craft-libs crate is in the graph, so the patch block can't be compared".into()]),
        1 => revs.iter().next().cloned().unwrap_or_default(),
        _ => {
            problems.push(format!("craft-libs crates come from {} revs ({}); use one", revs.len(), revs.into_iter().collect::<Vec<_>>().join(", ")));
            return Err(problems);
        }
    };
    if !problems.is_empty() {
        return Err(problems);
    }

    // The patch block, against craft-libs' root manifest in Cargo's checkout of that rev.
    let ours = patch_git_entries(&read_table(&root.join("Cargo.toml")).map_err(|e| vec![e])?);
    let theirs_path = craft.first().and_then(|p| workspace_root_of(Path::new(str_of(p, "manifest_path"))));
    let Some(theirs_path) = theirs_path else {
        return Err(vec!["can't find craft-libs' root Cargo.toml in Cargo's checkout".into()]);
    };
    let theirs = craft_libs_patches(&read_table(&theirs_path).map_err(|e| vec![e])?, &rev);
    problems.extend(compare_patches(&ours, &theirs));

    match merged_on_main(&rev) {
        Ok(true) => {}
        Ok(false) => problems.push(format!("craft-libs rev {rev} is not merged on craft-libs main")),
        Err(e) => problems.push(format!("can't check that rev {rev} is merged on craft-libs main: {e}")),
    }
    if problems.is_empty() {
        Ok(format!(
            "ok ({} craft-libs crate(s) at {}, merged on main; {} patch entries match craft-libs)",
            craft.len(),
            rev.chars().take(10).collect::<String>(),
            ours.len()
        ))
    } else {
        Err(problems)
    }
}

/// The commit of a `git+URL?rev=…#commit` source; `None` for a branch, a tag or a missing rev.
fn pinned_rev(source: &str) -> Option<&str> {
    let (url, commit) = source.split_once('#')?;
    let query = url.split_once('?').map(|(_, q)| q)?;
    let rev = query.split('&').find_map(|kv| kv.strip_prefix("rev="))?;
    (commit.len() == 40 && commit.starts_with(rev) && rev.len() >= 7).then_some(commit)
}

fn read_table(path: &Path) -> Result<toml::Table, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The nearest manifest above a package's own that declares `[workspace]`.
fn workspace_root_of(manifest: &Path) -> Option<PathBuf> {
    manifest.ancestors().skip(2).map(|d| d.join("Cargo.toml")).find(|m| read_table(m).is_ok_and(|t| t.contains_key("workspace")))
}

/// `[patch.crates-io]` entries that come from git: name -> (git, rev).
fn patch_git_entries(manifest: &toml::Table) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    let entries = manifest.get("patch").and_then(|p| p.get("crates-io")).and_then(toml::Value::as_table);
    for (name, v) in entries.into_iter().flatten() {
        if let Some(git) = v.get("git").and_then(toml::Value::as_str) {
            let rev = v.get("rev").and_then(toml::Value::as_str).unwrap_or("(no rev)");
            out.insert(name.clone(), (git.to_string(), rev.to_string()));
        }
    }
    out
}

/// What our patch block must repeat of craft-libs' `[patch.crates-io]`: its git entries as they are,
/// and each of its path entries (its vendored crates, such as krilla) as a git entry into craft-libs
/// itself at our one `rev`, because a path in its checkout means nothing from our root.
fn craft_libs_patches(manifest: &toml::Table, rev: &str) -> BTreeMap<String, (String, String)> {
    let mut out = patch_git_entries(manifest);
    let entries = manifest.get("patch").and_then(|p| p.get("crates-io")).and_then(toml::Value::as_table);
    for (name, v) in entries.into_iter().flatten() {
        if v.get("path").is_some() {
            out.insert(name.clone(), (CRAFT_LIBS.to_string(), rev.to_string()));
        }
    }
    out
}

fn compare_patches(ours: &BTreeMap<String, (String, String)>, theirs: &BTreeMap<String, (String, String)>) -> Vec<String> {
    let mut out = Vec::new();
    for (name, want) in theirs {
        match ours.get(name) {
            None => out.push(format!("[patch.crates-io] lacks craft-libs' {name} = {} @ {}", want.0, want.1)),
            Some(have) if have != want => out.push(format!("[patch.crates-io] {name} is {} @ {}; craft-libs has {} @ {}", have.0, have.1, want.0, want.1)),
            Some(_) => {}
        }
    }
    for name in ours.keys().filter(|n| !theirs.contains_key(*n)) {
        out.push(format!("[patch.crates-io] {name} is a git patch craft-libs doesn't have"));
    }
    out
}

/// Whether `rev` is an ancestor of (or equal to) craft-libs `main`: fetch main's commits (no trees or
/// blobs) into a throwaway bare repository and ask `git merge-base --is-ancestor`.
fn merged_on_main(rev: &str) -> Result<bool, String> {
    let dir = std::env::temp_dir().join(format!("fmc-xtask-pins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let result = merged_on_main_in(&dir, rev);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn merged_on_main_in(dir: &Path, rev: &str) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    git(dir, &["init", "-q", "--bare"])?;
    git(dir, &["remote", "add", "origin", CRAFT_LIBS])?;
    git(dir, &["fetch", "-q", "--filter=tree:0", "origin", "main"])?;
    // Every commit of main is now here; a rev that isn't is not on main (and is not fetched lazily).
    if !git_status(dir, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])? {
        return Ok(false);
    }
    git_status(dir, &["merge-base", "--is-ancestor", rev, "FETCH_HEAD"])
}

/// git in `dir`, cut off from the caller's repository (a hook's `GIT_DIR` or `GIT_INDEX_FILE`).
fn git_command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(args);
    for var in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR"] {
        cmd.env_remove(var);
    }
    cmd.env("GIT_NO_LAZY_FETCH", "1").env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

fn git(dir: &Path, args: &[&str]) -> Result<(), String> {
    let out = git_command(dir, args).output().map_err(|e| format!("can't run git ({e})"))?;
    if out.status.success() { Ok(()) } else { Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim())) }
}

/// Exit 0 is yes, 1 is no; anything else is an error.
fn git_status(dir: &Path, args: &[&str]) -> Result<bool, String> {
    let out = git_command(dir, args).output().map_err(|e| format!("can't run git ({e})"))?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_rev_pins_count() {
        let sha = "2d9d096e4fd54ced45385634639fbf407c917be1";
        assert_eq!(pinned_rev(&format!("git+{CRAFT_LIBS}?rev={sha}#{sha}")), Some(sha));
        assert_eq!(pinned_rev(&format!("git+{CRAFT_LIBS}?rev=2d9d096#{sha}")), Some(sha), "a short rev resolves to its commit");
        assert_eq!(pinned_rev(&format!("git+{CRAFT_LIBS}?branch=main#{sha}")), None);
        assert_eq!(pinned_rev(&format!("git+{CRAFT_LIBS}#{sha}")), None, "no rev means the default branch");
    }

    #[test]
    fn patches_must_match_both_ways() {
        let e = |g: &str, r: &str| (g.to_string(), r.to_string());
        let theirs = BTreeMap::from([("egui".to_string(), e("https://github.com/storytold/egui.git", "aaa"))]);
        assert!(compare_patches(&theirs, &theirs).is_empty());
        let stale = BTreeMap::from([("egui".to_string(), e("https://github.com/storytold/egui.git", "bbb"))]);
        assert_eq!(compare_patches(&stale, &theirs).len(), 1);
        assert_eq!(compare_patches(&BTreeMap::new(), &theirs).len(), 1, "missing");
        let extra = BTreeMap::from([("egui".to_string(), e("https://github.com/storytold/egui.git", "aaa")), ("wgpu".to_string(), e("x", "y"))]);
        assert_eq!(compare_patches(&extra, &theirs).len(), 1, "a patch of our own");
    }

    #[test]
    fn a_vendored_crate_of_craft_libs_is_mirrored_from_craft_libs_at_the_pin() {
        let rev = "2d9d096e4fd54ced45385634639fbf407c917be1";
        let theirs: toml::Table = toml::from_str("[patch.crates-io]\nkrilla = { path = \"vendor/krilla\" }\n").unwrap_or_default();
        let theirs = craft_libs_patches(&theirs, rev);
        let mirror = |r: &str| BTreeMap::from([("krilla".to_string(), (CRAFT_LIBS.to_string(), r.to_string()))]);
        assert!(compare_patches(&mirror(rev), &theirs).is_empty(), "a git mirror at the pin matches");
        assert_eq!(compare_patches(&mirror("0000000"), &theirs).len(), 1, "a mirror at another rev doesn't");
        assert_eq!(compare_patches(&BTreeMap::new(), &theirs).len(), 1, "a missing mirror is reported");
    }
}
