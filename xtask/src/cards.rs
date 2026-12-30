//! `cards`: every crate, app and pipeline tool has an agent card, `README.md` in its folder (scaling
//! review §3.2).
//!
//! The check is of **referential integrity, not truth**: it checks that each card is a regular file
//! of at most [`MAX_BYTES`] bytes (read no further), has the required headings in order and at most
//! [`MAX_LINES`] lines, that its dependency line is the one `cargo metadata` gives, that every test
//! it names exists (by package, target and full libtest name, from the built test binaries'
//! `--list`, not a grep) and every path it names exists, and that AGENTS.md links it. It never runs
//! the commands a card lists, and it cannot tell whether a named test still asserts what the card
//! says: a PR that changes an invariant or a contract updates the card, and its review checks the
//! card against the diff.
//!
//! A card may have a **companion**, [`COMPANION`] beside it (#453): the long form of its Status, the
//! history issue by issue and the regression guards that would crowd the card, which keeps the
//! summary and the invariants. The companion has no required headings and no line cap, but a byte
//! cap of its own, [`MAX_COMPANION_BYTES`] (read no further), and the same code-span rules: every
//! test and path it names is checked as the card's are, paths relative to the card's folder. Its card
//! links it with a Markdown link outside fenced blocks and code spans, `[…](STATUS.md)` or to a
//! heading in it, `[…](STATUS.md#anchor)`, so a reader of the card finds it; an unlinked companion
//! fails, and so does a link to a companion that is not there or to a heading it does not have (by
//! GitHub's anchors, as [`slug`] makes them), a companion whose card is missing, and one in a folder
//! under `crates/`, `apps/` or `pipelines/` with no crate, app or tool of its own (left behind by a
//! rename, say). A companion that fills up is split by topic: `STATUS-<topic>.md` (lowercase
//! letters, digits and `-`) is a companion like it, with the same cap and checks and a link of its
//! own from the card, up to [`MAX_COMPANIONS`] in all.
//!
//! In a card or a companion, outside fenced blocks:
//! - a code span `` `<crate>/<target>::<test name>` `` names a test: `<crate>` is the package name
//!   without `fantasymapcraft-` (the desktop app is `fantasymapcraft`), `<target>` is `lib` for unit
//!   tests or the test target's name (`it`);
//! - a code span of path characters with a `/` or a file extension names a path, relative to the
//!   card's folder or the repository root; `plan/` is private and refused, and so is a path git
//!   ignores (such as one under `target/`), which a clean checkout like the gate's does not have even
//!   when it exists here: name a generated path without backticks;
//! - a code span ends on the line it starts, and a fenced block ends before the file does.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::gate;
use crate::layers::{self, Member, Place};
use crate::metadata;

/// The headings every card has, in this order. Other `##` headings may sit between them.
pub const HEADINGS: &[&str] = &["Purpose", "Layer and dependencies", "Public API", "Invariants", "Contracts", "Status", "Read first, by task", "Checks"];

/// A card's length cap, so it stays a map and not a manual.
pub const MAX_LINES: usize = 150;

/// A card's byte cap, checked while it is read: 150 lines of prose with the test names they cite fit within it (D176).
pub const MAX_BYTES: u64 = 48 * 1024;

/// A card's companion: its folder's file of this name, checked as the card is for what it names.
/// `STATUS.md` rather than `NOTES.md`: it is the long form of the card's Status section, its history
/// and regression guards, and the name says what belongs there and what does not (invariants,
/// contracts and the API stay in the card).
pub const COMPANION: &str = "STATUS.md";

/// A companion's byte cap, checked while it is read: generous, as it holds the history the card
/// leaves out, but finite, so a damaged file cannot take arbitrary memory.
pub const MAX_COMPANION_BYTES: u64 = 64 * 1024;

/// The most companions a card has, so the history stays something a reader can find their way in.
pub const MAX_COMPANIONS: usize = 4;

/// The folders whose members have cards.
const CARD_ROOTS: &[&str] = &["crates/", "apps/", "pipelines/"];

/// AGENTS.md's byte cap for this check, so a damaged file cannot take arbitrary memory.
const MAX_AGENTS_BYTES: u64 = 256 * 1024;

const PREFIX: &str = "fantasymapcraft-";
const PATH_EXTENSIONS: &[&str] = &[".rs", ".md", ".toml", ".wgsl", ".json", ".txt"];

/// What a card or companion names, for the checks that need the file system or the test binaries,
/// and what its links and headings say, for the link between a card and its companion.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refs {
    /// (crate as written, target, full test name)
    pub tests: Vec<(String, String, String)>,
    pub paths: Vec<String>,
    /// Markdown link targets outside fenced blocks and code spans.
    pub links: Vec<String>,
    /// The anchors its headings (`#` to `######`, outside fenced blocks) get, by [`slug`].
    pub anchors: Vec<String>,
}

pub fn run(root: &Path) -> bool {
    match check(root) {
        Ok(summary) => {
            println!("cards: ok ({summary}; referential integrity only, not truth)");
            true
        }
        Err(problems) => {
            for p in &problems {
                eprintln!("cards: {p}");
            }
            eprintln!("cards: {} problem(s); the card format is in xtask/src/cards.rs", problems.len());
            false
        }
    }
}

fn check(root: &Path) -> Result<String, Vec<String>> {
    let meta = metadata::load(root, &["--no-deps"]).map_err(|e| vec![e])?;
    let members = layers::members(root, &meta);
    let agents = open_regular(&root.join("AGENTS.md")).and_then(|f| read_capped(f, MAX_AGENTS_BYTES)).map_err(|e| vec![format!("AGENTS.md: {e}")])?;
    let Found { mut problems, wanted, cards, companions, paths } = check_cards(root, &members, &agents);
    let tests: usize = wanted.values().map(Vec::len).sum();
    if !wanted.is_empty() {
        problems.extend(check_tests(root, &wanted));
    }
    let noun = if companions == 1 { "companion" } else { "companions" };
    if problems.is_empty() { Ok(format!("{cards} cards, {companions} {noun}, {tests} tests and {paths} paths named")) } else { Err(problems) }
}

/// (package, target) -> [(card or companion, test name)]
type Wanted = BTreeMap<(String, String), Vec<(String, String)>>;

/// What the cards' text and the file system show, before the test binaries are listed.
struct Found {
    problems: Vec<String>,
    wanted: Wanted,
    cards: usize,
    companions: usize,
    paths: usize,
}

/// Checks every card's and companion's text, link and named paths, and gathers the tests they name.
fn check_cards(root: &Path, members: &[Member], agents: &str) -> Found {
    let mut problems = Vec::new();
    let mut wanted = Wanted::new();
    let (mut cards, mut companions) = (0, 0);
    // (card or companion, card's folder, path as written)
    let mut named: Vec<(String, &str, String)> = Vec::new();
    for m in members.iter().filter(|m| has_card(m)) {
        let card = format!("{}/README.md", m.dir);
        let there = companions_in(&root.join(&m.dir)).unwrap_or_else(|e| {
            problems.push(format!("{}: can't list its companions: {e}", m.dir));
            Vec::new()
        });
        let text = match open_regular(&root.join(&card)).and_then(|f| read_capped(f, MAX_BYTES)) {
            Ok(t) => t,
            Err(e) => {
                problems.push(format!("{card}: {e} (every crate and app has an agent card)"));
                problems.extend(there.iter().map(|c| format!("{}/{c}: a companion with no card to link it", m.dir)));
                continue;
            }
        };
        cards += 1;
        if !agents.contains(&format!("({card})")) {
            problems.push(format!("{card}: not linked from AGENTS.md's crate table"));
        }
        let (mut found, mut refs) = check_text(&m.name, &text, &dep_line(&m.name, members));
        // The companion linked, and the heading in it, if the link names one.
        let links: Vec<(String, Option<String>)> = std::mem::take(&mut refs.links).iter().filter_map(|l| companion_link(l)).collect();
        found.extend(gather(&card, &m.dir, refs, members, &mut wanted, &mut named));
        problems.extend(found.into_iter().map(|p| format!("{card}: {p}")));
        let missing: BTreeSet<&String> = links.iter().map(|(c, _)| c).filter(|c| !there.contains(*c)).collect();
        problems.extend(missing.into_iter().map(|c| format!("{card}: links {c}, which is not in {}", m.dir)));
        if there.len() > MAX_COMPANIONS {
            problems.push(format!("{card}: {} companions; a card has at most {MAX_COMPANIONS}", there.len()));
        }
        for name in there.iter().take(MAX_COMPANIONS) {
            let companion = format!("{}/{name}", m.dir);
            let notes = match open_regular(&root.join(&companion)).and_then(|f| read_capped(f, MAX_COMPANION_BYTES)) {
                Ok(t) => t,
                Err(e) => {
                    problems.push(format!("{companion}: {e} (a companion is a regular UTF-8 file of at most {MAX_COMPANION_BYTES} bytes)"));
                    continue;
                }
            };
            companions += 1;
            if !links.iter().any(|(c, _)| c == name) {
                problems.push(format!("{companion}: {card} does not link it (`[…]({name})`), so a reader of the card would not find it"));
            }
            let (mut found, refs) = check_companion(&notes);
            for anchor in links.iter().filter(|(c, _)| c == name).filter_map(|(_, a)| a.as_ref()).filter(|a| !refs.anchors.contains(*a)) {
                problems.push(format!("{card}: links `{name}#{anchor}`, a heading {companion} does not have"));
            }
            found.extend(gather(&companion, &m.dir, refs, members, &mut wanted, &mut named));
            problems.extend(found.into_iter().map(|p| format!("{companion}: {p}")));
        }
    }
    problems.extend(orphans(root, members));
    problems.extend(path_problems(root, &named));
    Found { problems, wanted, cards, companions, paths: named.len() }
}

/// What is wrong with what `pages` (path from the root, text) name: the scorecard's pages, held to a companion's rules.
pub fn check_pages(root: &Path, pages: &[(&str, String)]) -> Result<Vec<String>, String> {
    let members = layers::members(root, &metadata::load(root, &["--no-deps"])?);
    let (mut problems, mut wanted, mut named) = (Vec::new(), Wanted::new(), Vec::new());
    for (page, text) in pages {
        let (mut found, refs) = check_companion(text);
        found.extend(gather(page, "", refs, &members, &mut wanted, &mut named));
        problems.extend(found.into_iter().map(|p| format!("{page}: {p}")));
    }
    problems.extend(path_problems(root, &named));
    if !wanted.is_empty() {
        problems.extend(check_tests(root, &wanted));
    }
    Ok(problems)
}

/// What is wrong with the paths `named` (the file naming it, its folder, the path as written).
fn path_problems(root: &Path, named: &[(String, &str, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    // Only paths inside the repository go to git, which aborts on one outside it; the others are
    // refused on their own by `path_problem`.
    let asked: BTreeSet<String> = named.iter().filter(|(_, _, p)| misplaced(p).is_none()).flat_map(|(_, dir, p)| candidates(dir, p)).collect();
    // A failure is a problem of its own, so the check fails even though no path is then refused for it.
    let ignored = ignored(root, &asked).unwrap_or_else(|e| {
        problems.push(format!("can't ask git which named paths it ignores: {e}"));
        BTreeSet::new()
    });
    for (file, dir, p) in named {
        if let Some(e) = path_problem(p, dir, root, &ignored) {
            problems.push(format!("{file}: {e}"));
        }
    }
    problems
}

/// Files what `file` (a card or companion in `dir`) names for the checks that need the test
/// binaries or the file system; returns the tests that name no workspace package.
fn gather<'a>(file: &str, dir: &'a str, refs: Refs, members: &[Member], wanted: &mut Wanted, named: &mut Vec<(String, &'a str, String)>) -> Vec<String> {
    named.extend(refs.paths.into_iter().map(|p| (file.to_string(), dir, p)));
    let mut problems = Vec::new();
    for (krate, target, test) in refs.tests {
        match package_of(&krate, members) {
            Some(package) => wanted.entry((package, target)).or_default().push((file.to_string(), test)),
            None => problems.push(format!("`{krate}/{target}::{test}`: no workspace package `{krate}` or `{PREFIX}{krate}`")),
        }
    }
    problems
}

/// Whether `name` is a companion's file name: [`COMPANION`], or `STATUS-<topic>.md`.
fn is_companion(name: &str) -> bool {
    let topic = name.strip_prefix("STATUS-").and_then(|n| n.strip_suffix(".md"));
    name == COMPANION || topic.is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// The companions in `dir`, by name, whatever kind of file they are. A name that only starts as one
/// (`STATUS_old.md`, `STATUS-Old.md`) is listed too, so it is checked, and fails unlinked, instead
/// of passing unseen.
fn companions_in(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with("STATUS") && name.ends_with(".md") {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// The companion a link target names, and the heading in it, if any: a file beside the card.
fn companion_link(target: &str) -> Option<(String, Option<String>)> {
    let (file, anchor) = match target.split_once('#') {
        Some((f, a)) => (f, Some(a.to_string())),
        None => (target, None),
    };
    is_companion(file).then(|| (file.to_string(), anchor))
}

/// The targets of the Markdown links `[text](target)` in `text` (a line with its code spans taken
/// out), up to a space or the closing parenthesis.
fn link_targets(text: &str) -> Vec<String> {
    text.match_indices("](")
        .map(|(at, _)| {
            let rest = &text[at + 2..];
            let end = rest.find(|c: char| c == ')' || c.is_whitespace()).unwrap_or(rest.len());
            rest[..end].to_string()
        })
        .collect()
}

/// The anchor GitHub gives a heading: lowercased, every character but letters, digits, `-`, `_` and
/// spaces dropped (backticks and other punctuation too), spaces turned to `-`. Not handled: closing
/// `#`s, links and HTML inside a heading, and combining marks, which GitHub keeps and this drops, so
/// such a heading's anchor may not be found; a link to it fails rather than passes.
pub fn slug(heading: &str) -> String {
    heading.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ')).map(|c| if c == ' ' { '-' } else { c }).collect()
}

/// Companions in a folder below [`CARD_ROOTS`] that no crate, app or tool owns: no card links them
/// and nothing else checks them. Only a root that is not there is passed over; anything else that
/// can't be looked at is a problem.
fn orphans(root: &Path, members: &[Member]) -> Vec<String> {
    let mut out = Vec::new();
    for top in CARD_ROOTS {
        let entries = match std::fs::read_dir(root.join(top)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                out.push(format!("{top}: can't list it: {e}"));
                continue;
            }
        };
        for entry in entries {
            let dir = match entry {
                Ok(entry) => format!("{top}{}", entry.file_name().to_string_lossy()),
                Err(e) => {
                    out.push(format!("{top}: can't list all of it: {e}"));
                    continue;
                }
            };
            if members.iter().any(|m| m.dir == dir) {
                continue;
            }
            match std::fs::metadata(root.join(&dir)).and_then(|m| if m.is_dir() { companions_in(&root.join(&dir)) } else { Ok(Vec::new()) }) {
                Ok(found) => out.extend(found.iter().map(|c| format!("{dir}/{c}: a companion with no card (no crate, app or tool in {dir})"))),
                Err(e) => out.push(format!("{dir}: can't list it: {e}")),
            }
        }
    }
    out.sort();
    out
}

/// Opens `path` only if it is a regular file: not a link, a folder or a device.
pub fn open_regular(path: &Path) -> Result<File, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() {
        return Err("not a regular file".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    match file.metadata() {
        Ok(m) if m.is_file() => Ok(file),
        Ok(_) => Err("not a regular file".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Reads at most `max` bytes of UTF-8 and refuses anything longer, without reading past the cap.
pub fn read_capped(reader: impl Read, max: u64) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader.take(max + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("longer than {max} bytes"));
    }
    String::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())
}

/// Crates, apps and pipeline tools have cards; xtask doesn't.
fn has_card(m: &Member) -> bool {
    CARD_ROOTS.iter().any(|d| m.dir.starts_with(d))
}

/// The headings, cap, dependency line and code spans of one card; returns the problems found in the
/// text alone and what it names.
pub fn check_text(package: &str, text: &str, deps: &str) -> (Vec<String>, Refs) {
    let mut problems = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > MAX_LINES {
        problems.push(format!("{} lines; a card has at most {MAX_LINES}", lines.len()));
    }
    if lines.first().map(|l| l.trim_end()) != Some(format!("# {package}").as_str()) {
        problems.push(format!("the first line is `# {package}`"));
    }
    let (found, refs, headings) = scan(&lines);
    problems.extend(found);
    let mut next = 0;
    for (h, _) in &headings {
        if next < HEADINGS.len() && *h == HEADINGS[next] {
            next += 1;
        } else if HEADINGS.contains(h) {
            problems.push(format!("heading `## {h}` is out of order (the order is: {})", HEADINGS.join(", ")));
        }
    }
    for missing in HEADINGS.iter().filter(|h| !headings.iter().any(|(g, _)| g == *h)) {
        problems.push(format!("no `## {missing}` heading"));
    }
    if let Some(&(_, at)) = headings.iter().find(|(h, _)| *h == "Layer and dependencies") {
        let end = headings.iter().find(|(_, i)| *i > at).map_or(lines.len(), |(_, i)| *i);
        if !lines[at + 1..end].iter().any(|l| l.trim() == deps) {
            problems.push(format!("the dependency line under `## Layer and dependencies` is, from cargo metadata:\n    {deps}"));
        }
    }
    (problems, refs)
}

/// What a companion names, with the problems found in its text alone (a code span left open).
pub fn check_companion(text: &str) -> (Vec<String>, Refs) {
    let lines: Vec<&str> = text.lines().collect();
    let (problems, refs, _) = scan(&lines);
    (problems, refs)
}

/// The tests and paths the code spans of `lines` name and the `##` headings with their line
/// indices, all outside fenced blocks, and a problem for each code span left open.
fn scan<'a>(lines: &[&'a str]) -> (Vec<String>, Refs, Vec<(&'a str, usize)>) {
    let mut problems = Vec::new();
    let mut refs = Refs::default();
    let mut headings = Vec::new();
    // The line the open fenced block started on, if one is open.
    let mut fence: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") {
            fence = if fence.is_some() { None } else { Some(i) };
            continue;
        }
        if fence.is_some() {
            continue;
        }
        if let Some(h) = line.strip_prefix("## ") {
            headings.push((h.trim(), i));
        }
        let hashes = line.len() - line.trim_start_matches('#').len();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            let anchor = slug(&line[hashes..]);
            // A repeated heading's anchor takes the first free `-1`, `-2`, … as GitHub's does.
            let unique = (0..).map(|n| if n == 0 { anchor.clone() } else { format!("{anchor}-{n}") }).find(|a| !refs.anchors.contains(a)).unwrap_or(anchor);
            refs.anchors.push(unique);
        }
        match spans(line) {
            Ok((spans, plain)) => {
                spans.into_iter().for_each(|s| classify(s, &mut refs));
                refs.links.extend(link_targets(&plain));
            }
            Err(()) => problems.push(format!("line {}: a code span that does not end on its line", i + 1)),
        }
    }
    if let Some(at) = fence {
        problems.push(format!("line {}: a fenced block that is never closed, which would hide every reference after it", at + 1));
    }
    (problems, refs, headings)
}

/// The contents of a line's code spans and the line's text outside them (each span replaced by a
/// space), or `Err` when a backtick run is not closed on the line.
fn spans(line: &str) -> Result<(Vec<&str>, String), ()> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let run = rest[start..].len() - rest[start..].trim_start_matches('`').len();
        let after = &rest[start + run..];
        let fence = &rest[start..start + run];
        let mut search = 0;
        let end = loop {
            let Some(e) = after[search..].find(fence) else { return Err(()) };
            let e = search + e;
            let longer = after[e + run..].starts_with('`');
            if !longer {
                break e;
            }
            search = e + run + after[e + run..].len() - after[e + run..].trim_start_matches('`').len();
        };
        out.push(after[..end].trim());
        plain.push_str(&rest[..start]);
        plain.push(' ');
        rest = &after[end + run..];
    }
    plain.push_str(rest);
    Ok((out, plain))
}

fn classify(span: &str, refs: &mut Refs) {
    if let Some(t) = test_ref(span) {
        refs.tests.push(t);
    } else if is_path(span) {
        refs.paths.push(span.to_string());
    }
}

/// `brush/it::chain::name` as (crate, target, test name).
fn test_ref(span: &str) -> Option<(String, String, String)> {
    let (head, test) = span.split_once("::")?;
    let (krate, target) = head.split_once('/')?;
    let word = |s: &str, extra: &[char]| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(&c));
    if !word(krate, &['-', '_']) || !word(target, &['-', '_']) || !word(test, &['_', ':']) || test.starts_with(':') || test.ends_with(':') {
        return None;
    }
    Some((krate.into(), target.into(), test.into()))
}

fn is_path(span: &str) -> bool {
    !span.is_empty()
        && !span.contains("::")
        && span.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-'))
        && span.chars().any(|c| c.is_ascii_alphabetic())
        && (span.contains('/') || PATH_EXTENSIONS.iter().any(|e| span.ends_with(e) && span.len() > e.len()))
}

/// Where a path a card in `dir` names may be, relative to the repository root.
fn candidates(dir: &str, path: &str) -> [String; 2] {
    [if dir.is_empty() { path.to_string() } else { format!("{dir}/{path}") }, path.to_string()]
}

/// The paths of `paths` (relative to `root`) that git ignores, by `git check-ignore`: tracked files
/// are never reported, so this is what a clean checkout of the commit, such as the gate's worktree,
/// lacks however much of it exists here. Git is asked in `root`, whatever repository the
/// environment points at.
fn ignored(root: &Path, paths: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    if paths.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut git = Command::new("git");
    git.args(["check-ignore", "--stdin", "-z"]).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for v in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR"] {
        git.env_remove(v);
    }
    let mut child = git.spawn().map_err(|e| format!("can't run git: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("git check-ignore: no standard input")?;
    let input: Vec<u8> = paths.iter().flat_map(|p| p.bytes().chain([0])).collect();
    // Written from another thread, so git's output can't fill its pipe while this one waits to write.
    let out = std::thread::scope(|s| {
        let writer = s.spawn(move || stdin.write_all(&input));
        let out = child.wait_with_output();
        (writer.join(), out)
    });
    let (written, out) = out;
    let out = out.map_err(|e| format!("git check-ignore: {e}"))?;
    // 0: some paths are ignored; 1: none is. Git's own error comes first: when git stops early, the
    // writer's broken pipe says only that.
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(format!("git check-ignore exited with {}: {}", out.status, String::from_utf8_lossy(&out.stderr).trim()));
    }
    match written {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(format!("git check-ignore: writing its input: {e}")),
        Err(_) => return Err("git check-ignore: the writer stopped".into()),
    }
    Ok(String::from_utf8_lossy(&out.stdout).split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect())
}

/// A problem with where a named path points, found from its text alone: outside the repository
/// (absolute, or through `..`) or into the private `plan/`.
fn misplaced(path: &str) -> Option<String> {
    if path.starts_with('/') || path.split('/').any(|c| c == "..") {
        return Some(format!("`{path}`: name paths relative to the card's folder or the repository root"));
    }
    if path.starts_with("plan/") {
        return Some(format!("`{path}`: plan/ is private and not in the repository; cite the document and section id instead"));
    }
    None
}

/// A problem with a path a card in `dir` names: it must exist, relative to the card's folder or the
/// repository root, somewhere git does not ignore.
fn path_problem(path: &str, dir: &str, root: &Path, ignored: &BTreeSet<String>) -> Option<String> {
    if let Some(e) = misplaced(path) {
        return Some(e);
    }
    let candidates = candidates(dir, path);
    if candidates.iter().any(|c| root.join(c).exists() && !ignored.contains(c)) {
        None
    } else if candidates.iter().any(|c| ignored.contains(c)) {
        Some(format!(
            "`{path}`: git ignores it (generated, as under target/), so a clean checkout such as the gate's has no such path \
             even when this one does; write a generated path without backticks"
        ))
    } else {
        Some(format!("`{path}`: no such path in the card's folder or the repository"))
    }
}

fn package_of(krate: &str, members: &[Member]) -> Option<String> {
    [format!("{PREFIX}{krate}"), krate.to_string()].into_iter().find(|n| members.iter().any(|m| &m.name == n))
}

fn short(name: &str) -> &str {
    name.strip_prefix(PREFIX).unwrap_or(name)
}

/// The dependency line a card carries, from the layer map and `cargo metadata`.
pub fn dep_line(package: &str, members: &[Member]) -> String {
    let ours: BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    let normal = |kind: &Option<String>| kind.as_deref() != Some("dev");
    let list = |names: BTreeSet<&str>| if names.is_empty() { "none".to_string() } else { names.into_iter().map(short).collect::<Vec<_>>().join(", ") };
    let depends: BTreeSet<&str> = members
        .iter()
        .filter(|m| m.name == package)
        .flat_map(|m| m.deps.iter())
        .filter(|(d, k)| normal(k) && ours.contains(d.as_str()))
        .map(|(d, _)| d.as_str())
        .collect();
    let users = |dev: bool| -> BTreeSet<&str> {
        members.iter().filter(|m| m.deps.iter().any(|(d, k)| d == package && normal(k) != dev)).map(|m| m.name.as_str()).collect()
    };
    let used = users(false);
    let dev_of: BTreeSet<&str> = users(true).difference(&used).copied().collect();
    let place = match layers::place(package) {
        Some(Place::Layer(rank)) if rank % 10 == 0 => format!("Layer L{}.", rank / 10),
        Some(Place::Layer(rank)) => format!("Rank {rank}."),
        Some(Place::Dev) => "Test support, a dev-dependency only.".into(),
        Some(Place::App) => "App.".into(),
        Some(Place::Tool) => "Tool.".into(),
        None => "Not in the layer map.".into(),
    };
    let mut line = format!("{place} Depends on: {}. Used by: {}.", list(depends), list(used));
    if !dev_of.is_empty() {
        line.push_str(&format!(" Dev-dependency of: {}.", list(dev_of)));
    }
    line
}

/// Builds the workspace's tests (as `cargo xtask ci`'s test step does, so the build is shared) and
/// checks every named test against its binary's `--list`.
fn check_tests(root: &Path, wanted: &BTreeMap<(String, String), Vec<(String, String)>>) -> Vec<String> {
    let built = match gate::build_tests(root, None, &|_| {}) {
        Ok(b) => b,
        Err(e) => return vec![format!("can't list the tests the cards name: {e}")],
    };
    let mut problems = Vec::new();
    for ((package, target), names) in wanted {
        let Some(binary) = built.tests.iter().find(|b| &b.package == package && &b.target == target) else {
            let targets: Vec<String> = built.tests.iter().filter(|b| &b.package == package).map(|b| b.target.clone()).collect();
            for (card, test) in names {
                problems.push(format!(
                    "{card}: `{}/{target}::{test}`: {package} has no test target `{target}` (it has: {})",
                    short(package),
                    targets.join(", ")
                ));
            }
            continue;
        };
        let listed = match Command::new(&binary.executable).args(["--list", "--format", "terse"]).current_dir(&binary.dir).output() {
            Ok(o) if o.status.success() => gate::parse_list(&String::from_utf8_lossy(&o.stdout)),
            Ok(o) => {
                problems.push(format!("{} --list: exited with {}", binary.executable.display(), o.status));
                continue;
            }
            Err(e) => {
                problems.push(format!("{} --list: {e}", binary.executable.display()));
                continue;
            }
        };
        for (card, test) in names.iter().filter(|(_, t)| !listed.contains(t)) {
            problems.push(format!("{card}: `{}/{target}::{test}`: no such test in {package} {target}", short(package)));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(body: &str) -> String {
        let mut t = String::from("# fantasymapcraft-geom\n\n");
        for h in HEADINGS {
            t.push_str(&format!("## {h}\n\n"));
            if *h == "Layer and dependencies" {
                t.push_str("Layer L1. Depends on: base. Used by: none.\n\n");
            }
        }
        t.push_str(body);
        t
    }

    fn problems(text: &str) -> Vec<String> {
        check_text("fantasymapcraft-geom", text, "Layer L1. Depends on: base. Used by: none.").0
    }

    #[test]
    fn a_card_with_every_heading_in_order_passes() {
        assert!(problems(&card("")).is_empty());
        let extra = card("").replace("## Public API", "## Launch\n\n## Public API");
        assert!(problems(&extra).is_empty(), "other headings may sit between the required ones");
    }

    #[test]
    fn missing_or_reordered_headings_long_cards_and_stale_dependency_lines_fail() {
        assert!(!problems(&card("").replace("## Contracts\n", "")).is_empty());
        let swapped = card("").replace("## Status", "## TMP").replace("## Checks", "## Status").replace("## TMP", "## Checks");
        assert!(!problems(&swapped).is_empty());
        assert!(!problems(&card(&"x\n".repeat(MAX_LINES))).is_empty());
        assert!(!problems(&card("").replace("Used by: none.", "Used by: render.")).is_empty());
    }

    #[test]
    fn tests_and_paths_are_told_apart_and_fences_are_skipped() {
        let text = card(
            "`geom/it::ring::canonical_start` and ``src/ring.rs`` and `docs/ROADMAP.md`, \
             not `Ring::new` or `cargo test -p x` or `a b/c` or `1/2`\n\n```\n`src/in_a_fence.rs`\n```\n",
        );
        let (p, refs) = check_text("fantasymapcraft-geom", &text, "Layer L1. Depends on: base. Used by: none.");
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(refs.tests, vec![("geom".into(), "it".into(), "ring::canonical_start".into())]);
        assert_eq!(refs.paths, vec!["src/ring.rs".to_string(), "docs/ROADMAP.md".to_string()]);
    }

    #[test]
    fn a_code_span_left_open_fails_so_no_reference_escapes_the_check() {
        assert!(!problems(&card("see `geom/it::ring::\ncanonical_start`\n")).is_empty());
        assert!(!problems(&card("```\n`geom/it::ring::hidden_by_an_open_fence`\n")).is_empty(), "a fence left open fails");
    }

    #[test]
    fn reads_stop_at_the_cap_and_only_regular_files_are_opened() {
        let at_cap = "x".repeat(64);
        assert_eq!(read_capped(at_cap.as_bytes(), 64).as_deref(), Ok(at_cap.as_str()));
        assert!(read_capped("x".repeat(10_000).as_bytes(), 64).is_err(), "one byte past the cap is refused");
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(open_regular(&dir.join("src")).is_err(), "a folder is refused");
        assert!(open_regular(&dir.join("Cargo.toml")).is_ok());
    }

    #[test]
    fn private_and_escaping_paths_are_refused() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let none = BTreeSet::new();
        assert!(path_problem("plan/DECISIONS.md", "", root, &none).is_some());
        assert!(path_problem("../Cargo.toml", "", root, &none).is_some());
        assert!(path_problem("src/no_such_file.rs", "", root, &none).is_some());
        assert!(path_problem("src/cards.rs", "", root, &none).is_none());
    }

    /// A throwaway folder in the temporary folder, removed first.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fmc-xtask-cards-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Runs git in `root`, whatever repository the environment points at.
    fn git_in(root: &Path, args: &[&str]) {
        let mut c = Command::new("git");
        c.args(args).current_dir(root);
        for v in ["GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR"] {
            c.env_remove(v);
        }
        assert!(c.status().unwrap().success(), "git {args:?}");
    }

    #[test]
    fn a_gitignored_path_is_refused_even_when_it_exists_here() {
        let root = scratch("ignored");
        let git = |args: &[&str]| git_in(&root, args);
        git(&["init", "-q"]);
        write(&root, ".gitignore", "/target\n");
        write(&root, "target/pipeline/sheet.png", "rendered here, not in a clean checkout\n");
        write(&root, "target/kept.md", "tracked despite the ignore rule\n");
        write(&root, "crates/x/src/lib.rs", "\n");
        git(&["add", "-f", "target/kept.md"]);
        let check = |path: &str| {
            let asked: BTreeSet<String> = candidates("crates/x", path).into_iter().collect();
            path_problem(path, "crates/x", &root, &ignored(&root, &asked).unwrap())
        };
        let generated = check("target/pipeline/sheet.png");
        assert!(root.join("target/pipeline/sheet.png").exists());
        assert!(generated.as_deref().is_some_and(|p| p.contains("without backticks")), "{generated:?}");
        assert!(check("target/pipeline/").is_some(), "an ignored folder too");
        assert!(check("target/kept.md").is_none(), "a tracked file is in every checkout");
        assert!(check("src/lib.rs").is_none(), "neither ignored nor missing");
        // A path outside the repository is refused on its own and not sent to git, which would abort
        // and leave the ignored path beside it unreported.
        let x = Member { name: "fantasymapcraft-geom".into(), dir: "crates/x".into(), deps: Vec::new() };
        write(&root, "crates/x/README.md", &card("`../README.md`, `/tmp/x.png` and `target/pipeline/sheet.png`\n"));
        let found = check_cards(&root, &[x], "[card](crates/x/README.md)").problems;
        assert!(!found.iter().any(|p| p.contains("can't ask git")), "{found:?}");
        assert_eq!(found.iter().filter(|p| p.contains("relative to the card's folder")).count(), 2, "{found:?}");
        assert!(found.iter().any(|p| p.contains("`target/pipeline/sheet.png`") && p.contains("without backticks")), "{found:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_pipeline_tools_card_is_checked_like_a_crates() {
        let root = scratch("pipelines");
        let tool = Member { name: "fantasymapcraft-packtool".into(), dir: "pipelines/packtool".into(), deps: Vec::new() };
        let long = card(&format!("`packtool/it::no_such_test`\n{}", "x\n".repeat(MAX_LINES))).replace("# fantasymapcraft-geom", "# fantasymapcraft-packtool");
        write(&root, "pipelines/packtool/README.md", &long);
        let found = check_cards(&root, &[tool], "[card](pipelines/packtool/README.md)");
        assert_eq!(found.cards, 1);
        assert!(found.problems.iter().any(|p| p.starts_with("pipelines/packtool/README.md: ") && p.contains("at most")), "{:?}", found.problems);
        let named = &found.wanted[&("fantasymapcraft-packtool".to_string(), "it".to_string())];
        assert!(named.iter().any(|(_, t)| t == "no_such_test"), "its tests are listed against the binary");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A repository with one crate, `geom` in crates/x, whose card is `card` with the dependency
    /// line `cargo metadata` would give it here; its companion is `companion`, if any.
    fn with_companion(name: &str, card_text: &str, companion: Option<&str>) -> (std::path::PathBuf, Found) {
        let root = scratch(name);
        git_in(&root, &["init", "-q"]);
        write(&root, "crates/x/src/lib.rs", "\n");
        write(&root, "crates/x/README.md", &card_text.replace("Depends on: base.", "Depends on: none."));
        if let Some(text) = companion {
            write(&root, &format!("crates/x/{COMPANION}"), text);
        }
        let x = Member { name: "fantasymapcraft-geom".into(), dir: "crates/x".into(), deps: Vec::new() };
        let found = check_cards(&root, &[x], "[card](crates/x/README.md)");
        (root, found)
    }

    fn of_companion(found: &Found) -> Vec<&String> {
        found.problems.iter().filter(|p| p.starts_with(&format!("crates/x/{COMPANION}: "))).collect()
    }

    #[test]
    fn a_linked_companion_is_checked_as_its_card_is_and_passes() {
        let linked = card("History: [status](STATUS.md).\n");
        let notes = "# geom: status\n\n`geom/it::ring::named_only_here` guards `src/lib.rs`.\n\n```\n`plan/in_a_fence.md`\n```\n";
        let (root, found) = with_companion("companion-ok", &linked, Some(notes));
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        assert_eq!((found.cards, found.companions), (1, 1));
        // A test named only in the companion is listed against its binary, as a card's is, so a
        // missing one fails there, blamed on the companion.
        let named = &found.wanted[&("fantasymapcraft-geom".to_string(), "it".to_string())];
        assert!(named.iter().any(|(file, t)| file.ends_with(COMPANION) && t == "ring::named_only_here"), "{named:?}");
        assert!(found.paths >= 1, "the companion's path is counted with the card's");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_companion_naming_a_private_or_missing_path_or_an_unknown_crate_fails() {
        let linked = card("History: [status](STATUS.md#history).\n");
        let fine = check_companion("`geom/it::a` in `src/lib.rs`\n").0;
        assert!(fine.is_empty(), "{fine:?}");
        for bad in ["`plan/DECISIONS.md`", "`src/no_such_file.rs`", "`../README.md`", "`nocrate/it::a_test`", "`geom/it::left\nopen`", "```\n`plan/hidden.md`"]
        {
            let (root, found) = with_companion("companion-bad", &linked, Some(&format!("# notes\n\n## History\n\n{bad}\n")));
            assert!(!of_companion(&found).is_empty(), "{bad}: {:?}", found.problems);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn an_unlinked_companion_a_link_to_none_and_a_companion_without_a_card_fail() {
        // A link only in a fenced block or a code span is no link a reader can follow.
        for unlinked in ["See STATUS.md.\n", "```\n[status](STATUS.md)\n```\n", "`[status](STATUS.md)`\n"] {
            let (root, found) = with_companion("companion-unlinked", &card(unlinked), Some("# notes\n"));
            assert!(of_companion(&found).iter().any(|p| p.contains("does not link it")), "{unlinked:?}: {:?}", found.problems);
            let _ = std::fs::remove_dir_all(&root);
        }

        let (root, found) = with_companion("companion-missing", &card("[status](STATUS.md)\n"), None);
        assert!(found.problems.iter().any(|p| p.starts_with("crates/x/README.md: ") && p.contains(COMPANION)), "{:?}", found.problems);
        let _ = std::fs::remove_dir_all(&root);

        // A crate whose card is gone, and a folder with no crate at all.
        let root = scratch("companion-orphans");
        write(&root, &format!("crates/x/{COMPANION}"), "# notes\n");
        write(&root, &format!("crates/gone/{COMPANION}"), "# notes\n");
        let x = Member { name: "fantasymapcraft-geom".into(), dir: "crates/x".into(), deps: Vec::new() };
        let found = check_cards(&root, &[x], "[card](crates/x/README.md)");
        assert!(found.problems.iter().any(|p| p.starts_with(&format!("crates/x/{COMPANION}: "))), "{:?}", found.problems);
        assert!(found.problems.iter().any(|p| p.starts_with(&format!("crates/gone/{COMPANION}: "))), "{:?}", found.problems);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_companion_by_topic_is_held_to_the_same_rules() {
        let x = || Member { name: "fantasymapcraft-geom".into(), dir: "crates/x".into(), deps: Vec::new() };
        let check = |text: &str, files: &[(&str, &str)]| {
            let root = scratch("companion-topics");
            git_in(&root, &["init", "-q"]);
            write(&root, "crates/x/src/lib.rs", "\n");
            write(&root, "crates/x/README.md", &card(text).replace("Depends on: base.", "Depends on: none."));
            for (name, notes) in files {
                write(&root, &format!("crates/x/{name}"), notes);
            }
            let found = check_cards(&root, &[x()], "[card](crates/x/README.md)");
            let _ = std::fs::remove_dir_all(&root);
            found
        };
        let both = "[a](STATUS.md), [b](STATUS-tiles.md#tiles)\n";
        let found = check(both, &[("STATUS.md", "# notes\n"), ("STATUS-tiles.md", "## Tiles\n\n`geom/it::ring::by_topic`\n")]);
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        assert_eq!(found.companions, 2);
        assert!(found.wanted.values().flatten().any(|(file, t)| file.ends_with("STATUS-tiles.md") && t == "ring::by_topic"), "its tests are checked");
        // Each fails on the topic's own file: unlinked, a wrong heading, a wrong path, gone, a name no link can give, and one too many.
        type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str);
        let cases: [Case; 6] = [
            ("[a](STATUS.md)\n", &[("STATUS.md", "x\n"), ("STATUS-tiles.md", "x\n")], "does not link it"),
            (both, &[("STATUS.md", "## Tiles\n"), ("STATUS-tiles.md", "x\n")], "STATUS-tiles.md#tiles"),
            (both, &[("STATUS.md", "x\n"), ("STATUS-tiles.md", "## Tiles\n\n`src/none.rs`\n")], "STATUS-tiles.md: "),
            (both, &[("STATUS.md", "x\n")], "links STATUS-tiles.md, which is not in"),
            ("[a](STATUS_old.md)\n", &[("STATUS_old.md", "x\n")], "does not link it"),
            (
                "[a](STATUS.md) [b](STATUS-a.md) [c](STATUS-b.md) [d](STATUS-c.md) [e](STATUS-d.md)\n",
                &[("STATUS.md", "x\n"), ("STATUS-a.md", "x\n"), ("STATUS-b.md", "x\n"), ("STATUS-c.md", "x\n"), ("STATUS-d.md", "x\n")],
                "at most",
            ),
        ];
        for (text, files, why) in cases {
            let found = check(text, files);
            assert!(found.problems.iter().any(|p| p.contains(why)), "{why}: {:?}", found.problems);
        }
    }

    /// A folder that can't be listed may hold a companion no one sees: refused, not taken as having none.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_listed_fails() {
        use std::os::unix::fs::PermissionsExt;
        let (root, _) = with_companion("companion-unlisted", &card(""), Some("x\n"));
        let dir = root.join("crates/x");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o311)).unwrap();
        let readable = std::fs::read_dir(&dir).is_ok();
        let x = Member { name: "fantasymapcraft-geom".into(), dir: "crates/x".into(), deps: Vec::new() };
        let found = check_cards(&root, &[x], "[card](crates/x/README.md)");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        // A privileged user lists it all the same, and then the unlinked companion is found.
        let why = if readable { "does not link it" } else { "can't list" };
        assert!(found.problems.iter().any(|p| p.contains(why)), "{:?}", found.problems);
    }

    /// A root folder or a folder in one that can't be looked at might hide a companion; a root that is not there can't.
    #[cfg(unix)]
    #[test]
    fn a_root_or_an_entry_that_cannot_be_read_fails_and_an_absent_root_does_not() {
        let root = scratch("orphans-unreadable");
        write(&root, "crates/x/README.md", "x\n");
        assert_eq!(orphans(&root, &[]), Vec::<String>::new(), "no apps/ and no pipelines/ here");
        write(&root, "pipelines", "a file, so it can't be listed\n");
        std::os::unix::fs::symlink("nowhere", root.join("crates/gone")).unwrap();
        let found = orphans(&root, &[]);
        let _ = std::fs::remove_dir_all(&root);
        assert!(matches!(&found[..], [a, b] if a.starts_with("crates/gone: can't list") && b.starts_with("pipelines/: can't list")), "{found:?}");
    }

    #[test]
    fn a_link_to_a_heading_the_companion_lacks_fails() {
        let notes = "# notes\n\n## Regression guards, by invariant\n\n## Recent maps (D179, #432)\n\n## Recent maps (D179, #432)\n\n```\n## In a fence\n```\n";
        let good = card("[a](STATUS.md#regression-guards-by-invariant), [b](STATUS.md#recent-maps-d179-432-1)\n");
        let (root, found) = with_companion("companion-anchors", &good, Some(notes));
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        let _ = std::fs::remove_dir_all(&root);
        for gone in ["regression-guards", "recent-maps-d179-432-2", "in-a-fence"] {
            let (root, found) = with_companion("companion-anchors", &card(&format!("[a](STATUS.md#{gone})\n")), Some(notes));
            assert!(found.problems.iter().any(|p| p.starts_with("crates/x/README.md: ") && p.contains(gone)), "{gone}: {:?}", found.problems);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn a_companion_past_its_cap_fails_and_one_at_it_passes() {
        let linked = card("[status](STATUS.md)\n");
        let at_cap = "x".repeat(MAX_COMPANION_BYTES as usize);
        let (root, found) = with_companion("companion-at-cap", &linked, Some(&at_cap));
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        let _ = std::fs::remove_dir_all(&root);
        let (root, found) = with_companion("companion-past-cap", &linked, Some(&format!("{at_cap}x")));
        assert!(!of_companion(&found).is_empty(), "{:?}", found.problems);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_dependency_line_separates_normal_and_dev_users() {
        let m = |name: &str, deps: &[(&str, Option<&str>)]| Member {
            name: name.into(),
            dir: format!("crates/{}", short(name)),
            deps: deps.iter().map(|(d, k)| (d.to_string(), k.map(str::to_string))).collect(),
        };
        let members = [
            m("fantasymapcraft-base", &[("fantasymapcraft-testkit", Some("dev"))]),
            m("fantasymapcraft-geom", &[("fantasymapcraft-base", None), ("kurbo", None), ("fantasymapcraft-testkit", Some("dev"))]),
            m("fantasymapcraft-testkit", &[("fantasymapcraft-base", None), ("fantasymapcraft-geom", None)]),
        ];
        assert_eq!(dep_line("fantasymapcraft-geom", &members), "Layer L1. Depends on: base. Used by: testkit.");
        assert_eq!(
            dep_line("fantasymapcraft-testkit", &members),
            "Test support, a dev-dependency only. Depends on: base, geom. Used by: none. Dev-dependency of: base, geom."
        );
    }
}
