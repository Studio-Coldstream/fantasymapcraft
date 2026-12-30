//! `scorecard`: `docs/scorecard.md` says what each promise of the app is checked by and what nobody has checked;
//! `docs/accessibility.md` does so for accessibility. Both are written by hand and held to what can be read off them:
//!
//! - every test and path they name exists, by the rules of an agent card ([`cards`]);
//! - every table has the columns [`COLUMNS`], and the state is one of [`STATES`]. A row that is `checked` or `partly` names a test, a
//!   path or a `cargo` command; one that is not `checked` says in its last column what is missing;
//! - a `cargo xtask` command they name is one this program has, and a `cargo run` command in a row runs an example a package here has.
//!
//! Whether a test shows what its row says is for the review: this is referential integrity, not truth.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::cards;
use crate::metadata::{self, array, str_of};

/// The page every other promise stands in, and the one of accessibility it links.
const PAGES: &[&str] = &["docs/accessibility.md", "docs/scorecard.md"];

/// A page's byte cap, checked while it is read.
const MAX_BYTES: u64 = 64 * 1024;

const COLUMNS: [&str; 4] = ["Promise", "State", "Checked by", "Not checked"];
const STATES: [&str; 3] = ["checked", "partly", "not checked"];

/// What a page may name: the program's own usage text, and every example as its package and name.
struct Known<'a> {
    usage: &'a str,
    examples: BTreeSet<(String, String)>,
}

pub fn run(root: &Path, usage: &str) -> Result<(), String> {
    let known = Known { usage, examples: examples(&metadata::load(root, &["--no-deps"])?) };
    let mut problems = Vec::new();
    let mut texts = Vec::new();
    let mut counts = BTreeMap::new();
    for page in PAGES {
        match cards::open_regular(&root.join(page)).and_then(|f| cards::read_capped(f, MAX_BYTES)) {
            Ok(text) => {
                let found = rows(&text, &known, &mut counts);
                problems.extend(found.into_iter().map(|p| format!("{page}: {p}")));
                texts.push((*page, text));
            }
            Err(e) => problems.push(format!("{page}: {e}")),
        }
    }
    problems.extend(cards::check_pages(root, &texts)?);
    if problems.is_empty() {
        let counts: Vec<String> = STATES.iter().map(|s| format!("{} {s}", counts.get(s).copied().unwrap_or(0))).collect();
        println!("scorecard: {} (referential integrity only, not truth)", counts.join(", "));
        return Ok(());
    }
    for p in &problems {
        eprintln!("scorecard: {p}");
    }
    Err(format!("{} problem(s); the rules are in xtask/src/scorecard.rs", problems.len()))
}

/// Every example of the workspace's packages.
fn examples(meta: &serde_json::Value) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for package in metadata::members(meta) {
        for target in array(package, "targets") {
            if array(target, "kind").any(|k| k == "example") {
                out.insert((str_of(package, "name").to_owned(), str_of(target, "name").to_owned()));
            }
        }
    }
    out
}

/// The `cargo` commands in the code spans of `cell`, each as its words after `cargo`; variables set before it are passed over.
fn cargo_commands(cell: &str) -> Vec<Vec<&str>> {
    let spans = cell.split('`').skip(1).step_by(2);
    spans
        .filter_map(|span| {
            let mut words = span.split_whitespace().skip_while(|w| w.contains('='));
            (words.next() == Some("cargo")).then(|| words.collect())
        })
        .collect()
}

/// What is wrong with a `cargo` command as something that checks a promise. `cargo xtask` names are checked wherever they stand.
fn command_problem(command: &[&str], known: &Known<'_>) -> Option<String> {
    let after = |flag: &str| command.iter().take_while(|w| **w != "--").skip_while(|w| **w != flag).nth(1).map(|w| (*w).to_owned());
    match command.first() {
        Some(&"xtask") => None,
        Some(&"run") => match (after("-p"), after("--example")) {
            (Some(package), Some(example)) if known.examples.contains(&(package.clone(), example.clone())) => None,
            (Some(package), Some(example)) => Some(format!("{package} has no example {example}")),
            _ => Some("a `cargo run` names its package with `-p` and its example with `--example`".into()),
        },
        _ => Some("a command here is `cargo xtask …` or `cargo run … -p … --example …`".into()),
    }
}

/// Whether `cells` are the line between a table's head and its rows.
fn is_rule(cells: &[&str]) -> bool {
    cells.iter().all(|c| {
        let dashes = c.strip_prefix(':').unwrap_or(c);
        let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
        !dashes.is_empty() && dashes.chars().all(|c| c == '-')
    })
}

/// The problems of `text`'s tables, and how many promises are in each state.
fn rows(text: &str, known: &Known<'_>, counts: &mut BTreeMap<&'static str, usize>) -> Vec<String> {
    let mut problems = Vec::new();
    let mut tables = 0;
    // The table the line before was in, if any: whether it is one of promises.
    let mut inside = None;
    for (n, line) in text.lines().enumerate().map(|(i, l)| (i + 1, l)) {
        for name in line.split("cargo xtask ").skip(1) {
            let name: String = name.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            let has = known.usage.lines().filter_map(|l| l.strip_prefix("  ")).any(|l| l.split(' ').next() == Some(&name));
            if !has {
                problems.push(format!("line {n}: there is no `cargo xtask {name}`"));
            }
        }
        let Some(cells) = line.strip_prefix('|').and_then(|l| l.trim_end().strip_suffix('|')) else {
            inside = None;
            continue;
        };
        let cells: Vec<&str> = cells.split('|').map(str::trim).collect();
        let Some(promises) = inside else {
            let promises = cells == COLUMNS;
            if promises {
                tables += 1;
            } else {
                problems.push(format!("line {n}: a table here has the columns {}", COLUMNS.join(", ")));
            }
            inside = Some(promises);
            continue;
        };
        if !promises || is_rule(&cells) {
            continue;
        }
        let &[promise, state, by, missing] = cells.as_slice() else {
            problems.push(format!("line {n}: a promise has four cells: {}", COLUMNS.join(", ")));
            continue;
        };
        let Some(state) = STATES.iter().find(|s| **s == state) else {
            problems.push(format!("line {n}: {promise}: the state is one of {}, not \"{state}\"", STATES.join(", ")));
            continue;
        };
        *counts.entry(*state).or_default() += 1;
        let (_, refs) = cards::check_companion(by);
        let commands = cargo_commands(by);
        problems.extend(commands.iter().filter_map(|c| command_problem(c, known)).map(|p| format!("line {n}: {promise}: {p}")));
        if *state != "not checked" && refs.tests.is_empty() && refs.paths.is_empty() && commands.is_empty() {
            problems.push(format!("line {n}: {promise}: is {state}, and names no test, path or command that checks it"));
        }
        if *state != "checked" && missing.chars().all(|c| !c.is_alphanumeric()) {
            problems.push(format!("line {n}: {promise}: is {state}, and does not say what is missing"));
        }
    }
    if tables == 0 {
        problems.push(format!("no table with the columns {}", COLUMNS.join(", ")));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: &str = "usage:\n\n  wasm                 builds\n";

    fn of(text: &str) -> Vec<String> {
        let known = Known { usage: USAGE, examples: [("testkit".to_owned(), "budgets".to_owned())].into() };
        rows(text, &known, &mut BTreeMap::new())
    }

    fn problems(row: &str) -> Vec<String> {
        of(&format!("| Promise | State | Checked by | Not checked |\n|:---|:---:|---|---|\n{row}\n"))
    }

    #[test]
    fn a_promise_names_what_checks_it_or_says_what_is_missing() {
        for good in [
            "| Undo | checked | `engine/it::history::undo` | |",
            "| Undo | partly | `cargo xtask wasm` | a person |",
            "| Undo | checked | `A=true cargo run --release -p testkit --example budgets -- --parts file` | |",
            "| Undo | not checked | | a person |",
        ] {
            assert_eq!(problems(good), Vec::<String>::new(), "{good}");
        }
        for bad in [
            "| Undo | checked | we tried it | |",
            "| Undo | partly | `engine/it::history::undo` | – |",
            "| Undo | not checked | | |",
            "| Undo | fine | `engine/it::history::undo` | |",
            "| Undo | checked | `engine/it::history::undo` |",
            "| Undo | checked | `cargo xtask wsam` | |",
            "| Undo | checked | `cargo run -p testkit --example gone` | |",
            "| Undo | checked | `cargo run -p testkit -- --example budgets` | |",
            "| Undo | checked | `cargo build` | |",
        ] {
            assert!(!problems(bad).is_empty(), "{bad}");
        }
        assert!(!of("Nothing is said here.\n").is_empty(), "a page without its table checks nothing");
        let good = "| Promise | State | Checked by | Not checked |\n|---|---|---|---|\n| Undo | checked | `cargo xtask wasm` | |\n";
        assert_eq!(of(good), Vec::<String>::new());
        let other = format!("{good}\n| Promise | Status | Checked by | Not checked |\n|---|---|---|---|\n| Redo | checked | | |\n");
        assert!(!of(&other).is_empty(), "a table with another head hides its rows");
    }
}
