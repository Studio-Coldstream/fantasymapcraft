//! `assets [--base REV] [--write]`: rule 24 for the packs and the pipeline's records (R4 plan §3.5,
//! E2–E4), in `ci` and the gate.
//!
//! The record rules are packtool's: this runs `cargo run -p fantasymapcraft-packtool -- assets`
//! as a separate process and reads the TOML summary it prints (format 1). xtask does not link
//! packtool: the layer map makes a tool never depended on (`layers.rs`), and linking it would
//! build `render`, `text` and the rest into every `cargo xtask` command. `packtool assets` checks
//! every pack in `packs/` as `packtool check packs/<id>` does (rules 2–9; rule 6 rebuilds every
//! generated and derived file on this machine), rule 3 across packs, every snapshot's and sheet's
//! name against its hash, and rule 1 against the base: the gate's `origin/main`, or `--base`. Without
//! a base rule 1 is reported **not run**, never as held, and new approvals cannot be listed.
//!
//! What xtask adds is rule 4's second half and rule 7's report:
//!
//! - `ATTRIBUTION.md` covers every asset file: craft-xtask's `assets::run` with
//!   [`RowMode::Patterns`], every file below `packs/` and the policy's input roots counting (and,
//!   as everywhere, every file with an asset extension);
//! - its generated section ([`START`] to [`END`]) equals the rows packtool derives from the
//!   ledgers and records (`--write` writes it);
//! - the licences of `pipelines/policy.toml` are on AGENTS.md's list (`deny.toml`'s allow list,
//!   declared in AGENTS.md);
//! - [`REPORT`] lists every rule's verdict, every refusal and the receipts added since the base,
//!   with their sheets; the gate's report repeats its "New approvals" section.
//!
//! The same rules on Wine and the test boxes: the workspace's tests run
//! `packtool/it::assets::the_committed_packs_hold_on_this_target` there.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Stdio;

use craft_xtask::assets::{self, Policy, RowMode};
use craft_xtask::runner;

/// The attribution document.
pub const ATTRIBUTION: &str = "ATTRIBUTION.md";
/// The generated section of [`ATTRIBUTION`]: the packs' and records' rows.
pub const START: &str = "<!-- xtask packs: start -->";
pub const END: &str = "<!-- xtask packs: end -->";
/// The report, from the repository root.
pub const REPORT: &str = "target/assets/report.md";
/// The pipeline's policy.
const POLICY: &str = "pipelines/policy.toml";
/// The folder of built packs.
const PACKS: &str = "packs";
/// The summary format this reads.
const FORMAT: i64 = 1;
/// The heading of the report's section the gate repeats.
pub const NEW_APPROVALS: &str = "## New approvals (rule 7)";

/// What rule 1 compares with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// A revision (`--base`, or the gate's origin/main commit).
    Given(String),
    /// None given: rule 1 is reported not run (`ci` and `assets` without `--base`).
    NotGiven,
    /// The gate needs one and has none: the step fails, saying why.
    Missing(String),
}

/// A receipt added since the base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub pack: String,
    pub receipt: i64,
    pub asset: String,
    pub revision: i64,
    pub by: String,
    pub on: String,
    pub anchor: bool,
    pub sheet: Option<String>,
    pub pr: Option<i64>,
}

/// A rule's verdict as packtool gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub number: i64,
    pub name: String,
    pub verdict: String,
    pub why: String,
}

/// `packtool assets`' summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub base: Option<String>,
    pub passed: bool,
    pub nothing_to_check: bool,
    pub packs: Vec<String>,
    pub records: i64,
    pub attribution: String,
    pub notes: Vec<String>,
    pub rules: Vec<Verdict>,
    pub refusals: Vec<String>,
    pub approvals: Vec<Approval>,
}

fn field<'a>(t: &'a toml::Table, key: &str) -> Result<&'a toml::Value, String> {
    t.get(key).ok_or_else(|| format!("the summary has no `{key}`"))
}

fn text(t: &toml::Table, key: &str) -> Result<String, String> {
    field(t, key)?.as_str().map(str::to_owned).ok_or_else(|| format!("the summary's `{key}` is not text"))
}

fn int(t: &toml::Table, key: &str) -> Result<i64, String> {
    field(t, key)?.as_integer().ok_or_else(|| format!("the summary's `{key}` is not a number"))
}

fn flag(t: &toml::Table, key: &str) -> Result<bool, String> {
    field(t, key)?.as_bool().ok_or_else(|| format!("the summary's `{key}` is not true or false"))
}

fn tables<'a>(t: &'a toml::Table, key: &str) -> Result<Vec<&'a toml::Table>, String> {
    let v = field(t, key)?;
    let items = v.as_array().ok_or_else(|| format!("the summary's `{key}` is not a list"))?;
    items.iter().map(|i| i.as_table().ok_or_else(|| format!("an item of the summary's `{key}` is not a table"))).collect()
}

fn texts(t: &toml::Table, key: &str) -> Result<Vec<String>, String> {
    let items = field(t, key)?.as_array().ok_or_else(|| format!("the summary's `{key}` is not a list"))?;
    items.iter().map(|i| i.as_str().map(str::to_owned).ok_or_else(|| format!("an item of the summary's `{key}` is not text"))).collect()
}

/// Reads `packtool assets`' summary; another format, or a summary missing a field, is refused.
pub fn parse_summary(text_in: &str) -> Result<Summary, String> {
    let t: toml::Table = toml::from_str(text_in).map_err(|e| format!("packtool's summary is not TOML: {e}"))?;
    let format = int(&t, "format")?;
    if format != FORMAT {
        return Err(format!("packtool's summary is format {format}; this xtask reads format {FORMAT}"));
    }
    let rules = tables(&t, "rule")?
        .into_iter()
        .map(|r| Ok(Verdict { number: int(r, "number")?, name: text(r, "name")?, verdict: text(r, "verdict")?, why: text(r, "why").unwrap_or_default() }))
        .collect::<Result<Vec<_>, String>>()?;
    if rules.len() != 9 {
        return Err(format!("packtool's summary gives {} rules, not R4 plan §3.5's nine", rules.len()));
    }
    let refusals = tables(&t, "refusal")?
        .into_iter()
        .map(|r| Ok(format!("{}: rule {}: {}", text(r, "subject")?, int(r, "rule")?, text(r, "detail")?)))
        .collect::<Result<Vec<_>, String>>()?;
    let approvals = tables(&t, "approval")?
        .into_iter()
        .map(|a| {
            Ok(Approval {
                pack: text(a, "pack")?,
                receipt: int(a, "receipt")?,
                asset: text(a, "asset")?,
                revision: int(a, "revision")?,
                by: text(a, "by")?,
                on: text(a, "on")?,
                anchor: flag(a, "anchor")?,
                sheet: a.get("sheet").and_then(toml::Value::as_str).map(str::to_owned),
                pr: a.get("pr").and_then(toml::Value::as_integer),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let summary = Summary {
        base: t.get("base").and_then(toml::Value::as_str).map(str::to_owned),
        passed: flag(&t, "passed")?,
        nothing_to_check: flag(&t, "nothing_to_check")?,
        packs: texts(&t, "packs")?,
        records: int(&t, "records")?,
        attribution: text(&t, "attribution")?,
        notes: texts(&t, "notes")?,
        rules,
        refusals,
        approvals,
    };
    validate_summary(&summary, &Base::NotGiven)?;
    Ok(summary)
}

/// Refuse a summary that contradicts its verdicts or omits the requested comparison.
fn validate_summary(s: &Summary, base: &Base) -> Result<(), String> {
    if matches!(base, Base::Given(_)) && (s.base.is_none() || s.rules.iter().any(|r| r.number == 1 && r.verdict == "not run")) {
        return Err("packtool omitted the requested rule 1 comparison".into());
    }
    if s.passed && (!s.refusals.is_empty() || s.rules.iter().any(|r| r.verdict == "fails" || (r.verdict == "not run" && !(r.number == 1 && s.base.is_none()))))
    {
        return Err("packtool's passed summary contradicts its rule verdicts or refusals".into());
    }
    Ok(())
}

const HEAD_ITSELF: &str = "compared with HEAD itself: nothing to compare";

fn label_self_comparison(root: &Path, rev: Option<&str>, summary: &mut Summary) -> Result<(), String> {
    if let Some(rev) = rev {
        let resolve = |r: &str| crate::gate::asset_commit(root, r);
        if !crate::select::dirty(root)? && resolve(rev).is_some_and(|b| Some(b) == resolve("HEAD")) {
            for rule in &mut summary.rules {
                if rule.number == 1 && matches!(rule.verdict.as_str(), "holds" | "nothing to check") {
                    rule.why = HEAD_ITSELF.into();
                }
            }
        }
    }
    Ok(())
}

fn missing_base_reason(base: &Base) -> Option<String> {
    match base {
        Base::Missing(why) => Some(format!("rule 1 could not run: {}", why.lines().next().unwrap_or_default())),
        _ => None,
    }
}

/// The policy's licences and input roots.
fn read_policy(root: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let text = std::fs::read_to_string(root.join(POLICY)).map_err(|e| format!("can't read {POLICY}: {e}"))?;
    let t: toml::Table = toml::from_str(&text).map_err(|e| format!("{POLICY}: {e}"))?;
    Ok((texts(&t, "licences").map_err(|e| format!("{POLICY}: {e}"))?, texts(&t, "input_roots").map_err(|e| format!("{POLICY}: {e}"))?))
}

/// Each policy licence that is not on our list: `deny.toml`'s allow list, declared in AGENTS.md's
/// "## This repository" (as `licences` holds the two to each other).
pub fn licence_problems(licences: &[String], agents: &str, allow: &[String]) -> Vec<String> {
    licences
        .iter()
        .filter(|l| !(allow.contains(l) && crate::licences::declared(agents, l)))
        .map(|l| format!("{POLICY} allows `{l}`, which is not on AGENTS.md's licence list"))
        .collect()
}

/// The folders whose every file is an asset: `packs/` and the input roots outside `target/`.
pub fn asset_folders(input_roots: &[String]) -> Vec<String> {
    let mut folders: Vec<String> =
        std::iter::once(PACKS.to_owned()).chain(input_roots.iter().filter(|r| r.as_str() != "target" && !r.starts_with("target/")).cloned()).collect();
    folders.sort();
    folders.dedup();
    folders
}

/// craft-xtask's attribution policy over `folders`: rows are patterns (a folder row covers what is
/// below it).
pub fn coverage_policy<'a>(folders: &'a [&'a str]) -> Policy<'a> {
    Policy { row_mode: RowMode::Patterns, all_files_under: folders, ..Policy::new(ATTRIBUTION) }
}

/// The generated section of the attribution document: `Ok(true)` when it is `rows`.
pub fn rows_current(doc: &str, rows: &str) -> Result<bool, String> {
    let (Some(a), Some(b)) = (doc.find(START), doc.find(END)) else {
        return Err(format!("{ATTRIBUTION} lacks the markers {START} and {END}"));
    };
    let section = doc.get(a + START.len()..b).ok_or_else(|| format!("{ATTRIBUTION}: {END} comes before {START}"))?;
    Ok(section == format!("\n{rows}"))
}

/// The report (see the [module](self) docs). `checks` are xtask's own rule 4 checks: what, and
/// the problems each found.
pub fn report(s: &Summary, base: &Base, checks: &[(&str, Vec<String>)], extra: &[String]) -> String {
    let passed = s.passed && checks.iter().all(|(_, p)| p.is_empty()) && extra.is_empty();
    let mut r = String::new();
    let _ = writeln!(r, "# Assets report\n");
    let _ = writeln!(r, "- Result: **{}**", if passed { "PASS" } else { "FAIL" });
    let _ = writeln!(
        r,
        "- Base source: {}",
        match base {
            Base::Given(b) => format!("requested revision `{b}`"),
            Base::NotGiven => "none".into(),
            Base::Missing(why) => why.lines().next().unwrap_or_default().to_owned(),
        }
    );
    let rule1 = match (&s.base, base) {
        (Some(_), _) if s.rules.iter().any(|v| v.number == 1 && v.why == HEAD_ITSELF) => HEAD_ITSELF.into(),
        (Some(b), _) => format!("against `{b}`"),
        (None, Base::Missing(why)) => format!("**not run**: {}", why.lines().next().unwrap_or_default()),
        (None, _) => "**not run**: no base given (`cargo xtask assets --base REV` or `cargo xtask ci --base REV`; the gate takes origin/main), so it is not reported as held".into(),
    };
    let _ = writeln!(r, "- Rule 1 (records are append-only): {rule1}");
    if s.nothing_to_check {
        let _ = writeln!(r, "- Packs: none. Nothing to check: no pack in `packs/` and no record in `pipelines/`");
    } else {
        let packs: Vec<String> = s.packs.iter().map(|p| format!("`{p}`")).collect();
        let _ = writeln!(r, "- Packs: {} ({}); records (snapshots and sheets): {}", s.packs.len(), packs.join(", "), s.records);
    }
    let _ = writeln!(r, "- Rules from `cargo run -p fantasymapcraft-packtool -- assets`; rule 4's ATTRIBUTION.md and licence-list half from xtask\n");
    let _ = writeln!(r, "## Rules (R4 plan §3.5)\n");
    let _ = writeln!(r, "| # | Rule | Verdict |\n|---|---|---|");
    for v in &s.rules {
        let why = if v.why.is_empty() { String::new() } else { format!(": {}", v.why.replace('|', "\\|")) };
        let _ = writeln!(r, "| {} | {} | {}{why} |", v.number, v.name, if v.number == 1 && v.why == HEAD_ITSELF { "nothing to compare" } else { &v.verdict });
    }
    for (what, problems) in checks {
        let verdict = if problems.is_empty() {
            if what.contains("; 0 asset file(s) here") { "nothing to check".to_owned() } else { "holds".to_owned() }
        } else {
            format!("fails ({})", problems.len())
        };
        let _ = writeln!(r, "| 4 | {what} | {verdict} |");
    }
    let mut all: Vec<&String> = s.refusals.iter().collect();
    all.extend(checks.iter().flat_map(|(_, p)| p));
    all.extend(extra);
    if !all.is_empty() {
        let _ = writeln!(r, "\n## Refusals\n");
        for p in all {
            let _ = writeln!(r, "- {p}");
        }
    }
    let _ = writeln!(r, "\n{NEW_APPROVALS}\n");
    if s.base.is_none() {
        let _ = writeln!(r, "- Not listed: rule 1 did not run, so the receipts added since a base cannot be told.");
    } else if s.approvals.is_empty() {
        let _ = writeln!(r, "- None since the base.");
    } else {
        for a in &s.approvals {
            let evidence = match (&a.sheet, a.pr) {
                (Some(sheet), _) => format!(", sheet `{sheet}`"),
                (None, Some(pr)) => format!(", pull request #{pr}"),
                (None, None) => String::new(),
            };
            let anchor = if a.anchor { ", anchor" } else { "" };
            let owner = if a.by == "owner" {
                " (the owner's: the coordinator checks the owner's tick on the dashboard before merging, and the PR quotes it)"
            } else {
                ""
            };
            let _ = writeln!(
                r,
                "- pack `{}` receipt {}: `{}` revision {} by {} on {}{evidence}{anchor}{owner}",
                a.pack, a.receipt, a.asset, a.revision, a.by, a.on
            );
        }
    }
    if !s.notes.is_empty() {
        let _ = writeln!(r, "\n## Notes\n");
        for n in &s.notes {
            let _ = writeln!(r, "- {n}");
        }
    }
    r
}

/// The report's new-approvals section, heading included, for the gate's report.
pub fn new_approvals_section(report: &str) -> Option<&str> {
    let start = report.find(NEW_APPROVALS)?;
    let rest = &report[start..];
    let end = rest[NEW_APPROVALS.len()..].find("\n## ").map_or(rest.len(), |i| i + NEW_APPROVALS.len() + 1);
    Some(rest[..end].trim_end())
}

/// `cargo run -p fantasymapcraft-packtool -- assets [--base REV]`: its exit code and standard output.
fn packtool(root: &Path, base: Option<&str>) -> Result<(Option<i32>, String), String> {
    let mut cmd = runner::cargo(root);
    cmd.args(["run", "--locked", "-p", "fantasymapcraft-packtool", "--", "assets"]);
    if let Some(rev) = base {
        cmd.args(["--base", rev]);
    }
    let label = format!("cargo run --locked -p fantasymapcraft-packtool -- assets{}", base.map_or_else(String::new, |b| format!(" --base {b}")));
    eprintln!("$ {label}");
    let out = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit()).output().map_err(|e| format!("can't run {label}: {e}"))?;
    Ok((out.status.code(), String::from_utf8(out.stdout).map_err(|_| format!("{label} printed a summary that is not UTF-8"))?))
}

/// `cargo xtask assets`: runs the checks, writes [`REPORT`] and prints it; with `write`, writes
/// the generated rows into [`ATTRIBUTION`] first (only when packtool refused nothing). A pass
/// returns a line for the gate's step.
pub fn run(root: &Path, base: &Base, write: bool) -> Result<String, String> {
    let report_path = root.join(REPORT);
    let _ = std::fs::remove_file(&report_path);
    let (licences, input_roots) = read_policy(root)?;
    let deny = crate::metadata::deny_config(root)?;
    let agents = std::fs::read_to_string(root.join("AGENTS.md")).map_err(|e| format!("can't read AGENTS.md: {e}"))?;
    let licence = licence_problems(&licences, &agents, &deny.allow);

    let folders = asset_folders(&input_roots);
    let folder_refs: Vec<&str> = folders.iter().map(String::as_str).collect();
    let rev = match base {
        Base::Given(rev) => Some(rev.as_str()),
        Base::NotGiven | Base::Missing(_) => None,
    };
    let (code, out) = packtool(root, rev)?;
    if !matches!(code, Some(0 | 1)) {
        return Err(format!("packtool assets could not run (exit {code:?}); see its message above"));
    }
    let mut summary = parse_summary(&out)?;
    validate_summary(&summary, base)?;
    label_self_comparison(root, rev, &mut summary)?;
    if (code == Some(0)) != summary.passed {
        return Err(format!("packtool assets exited {code:?} with a summary that says passed = {}", summary.passed));
    }

    let doc = std::fs::read_to_string(root.join(ATTRIBUTION)).map_err(|e| format!("can't read {ATTRIBUTION}: {e}"))?;
    let mut rows = Vec::new();
    let mut wrote = false;
    match rows_current(&doc, &summary.attribution) {
        Ok(true) => {}
        Ok(false) if write && summary.passed => {
            let spliced = crate::notices::splice(&doc, START, END, &summary.attribution)?;
            std::fs::write(root.join(ATTRIBUTION), spliced).map_err(|e| format!("can't write {ATTRIBUTION}: {e}"))?;
            wrote = true;
        }
        Ok(false) => {
            rows.push(format!("{ATTRIBUTION}'s generated pack rows differ from the ones the ledgers and records give: run `cargo xtask assets --write`"))
        }
        Err(e) => rows.push(e),
    }
    // After any write, so the rows just written count.
    let covered = assets::run(root, &coverage_policy(&folder_refs)).map_err(|e| format!("the attribution check could not run: {e}"))?;
    let coverage: Vec<String> = covered.violations.iter().map(|v| format!("{ATTRIBUTION}: {v}")).collect();
    let mut extra = Vec::new();
    if let Base::Missing(why) = base {
        extra.push(format!("rule 1 did not run: {}", why.lines().next().unwrap_or_default()));
    }
    let covers = format!("ATTRIBUTION.md covers every asset file (`packs/` and the input roots, by pattern; {} asset file(s) here)", covered.assets);
    let checks = [
        (covers.as_str(), coverage),
        ("ATTRIBUTION.md's generated pack rows equal the ledgers", rows),
        ("the policy's licences are on AGENTS.md's list", licence),
    ];
    let text = report(&summary, base, &checks, &extra);
    std::fs::create_dir_all(report_path.parent().unwrap_or(root))
        .and_then(|()| std::fs::write(&report_path, &text))
        .map_err(|e| format!("can't write {REPORT}: {e}"))?;
    println!("{text}");
    if wrote {
        println!("assets: wrote the generated rows of {ATTRIBUTION}");
    }
    let failed: usize = summary.refusals.len() + checks.iter().map(|(_, p)| p.len()).sum::<usize>() + extra.len();
    let rule1 = if summary.rules.iter().any(|v| v.number == 1 && v.why == HEAD_ITSELF) {
        format!("rule 1 {HEAD_ITSELF}")
    } else {
        summary.base.as_deref().map_or_else(|| "rule 1 not run (no base)".to_owned(), |b| format!("rule 1 against {b}"))
    };
    if let Some(reason) = missing_base_reason(base) {
        return Err(reason);
    }
    if failed > 0 || !summary.passed {
        return Err(format!("{failed} refusal(s); see {REPORT}"));
    }
    let what = if summary.nothing_to_check {
        "nothing to check (no pack, no record)".to_owned()
    } else {
        format!("{} pack(s), {} record(s)", summary.packs.len(), summary.records)
    };
    println!("assets: ok ({what}; {rule1}; {} new approval(s); report in {REPORT})", summary.approvals.len());
    Ok(format!(
        "{what}; {rule1}; {} new approval(s){}",
        summary.approvals.len(),
        if summary.notes.is_empty() { String::new() } else { format!("; {}", summary.notes.join("; ").replace("art relation finding(s)", "art note(s)")) }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A summary as `packtool assets` prints it (format 1), with `base`, its approvals and refusals.
    fn summary(base: Option<&str>, approvals: &str, refusals: &str) -> String {
        let base = base.map_or_else(String::new, |b| format!("base = \"{b}\"\n"));
        let passed = refusals.is_empty();
        let arrays = format!("{}{}", if approvals.is_empty() { "approval = []\n" } else { "" }, if refusals.is_empty() { "refusal = []\n" } else { "" });
        let mut s = format!(
            "format = 1\n{arrays}{base}passed = {passed}\nnothing_to_check = false\npacks = [\"world.parchment\"]\nrecords = 4\nattribution = \"rows\\n\"\nnotes = []\n"
        );
        for n in 1..=9 {
            let verdict = if n == 1 && base.is_empty() { "verdict = \"not run\"\nwhy = \"no base\"" } else { "verdict = \"holds\"" };
            s.push_str(&format!("\n[[rule]]\nnumber = {n}\nname = \"rule {n}\"\n{verdict}\nrefusals = 0\n"));
        }
        s + approvals + refusals
    }

    const OWNER: &str = "\n[[approval]]\npack = \"world.parchment\"\nreceipt = 7\nasset = \"symbols/hill.1.toml\"\nrevision = 1\nby = \"owner\"\non = \"2026-12-02\"\nanchor = true\nsheet = \"pipelines/approvals/sheets/ab.svg\"\n";
    const COORDINATOR: &str = "\n[[approval]]\npack = \"world.parchment\"\nreceipt = 8\nasset = \"pack.toml\"\nrevision = 2\nby = \"coordinator\"\non = \"2026-12-02\"\nanchor = false\npr = 200\n";

    #[test]
    fn summary_contract_refuses_missing_and_contradictory_data() {
        let golden = parse_summary(include_str!("../../pipelines/packtool/tests/summary-format-1.toml")).unwrap();
        assert!(golden.base.is_some());
        assert!(golden.approvals.iter().filter(|a| a.by == "owner").all(|a| a.sheet.is_some()));
        assert!(golden.approvals.iter().filter(|a| a.by == "coordinator").all(|a| a.pr.is_some()));
        assert!(!golden.passed && !golden.refusals.is_empty());
        assert!(golden.approvals.iter().any(|a| a.by == "owner"));
        assert!(golden.approvals.iter().any(|a| a.by == "coordinator"));
        let good = summary(Some("base"), "", "");
        assert!(parse_summary(&good.replace("approval = []\n", "")).is_err());
        assert!(parse_summary(&good.replace("refusal = []\n", "")).is_err());
        let mut not_run = parse_summary(&good).unwrap();
        not_run.passed = false;
        not_run.rules[0].verdict = "not run".into();
        assert!(validate_summary(&not_run, &Base::Given("base".into())).is_err());
        let dropped = parse_summary(&good.replace("base = \"base\"\n", "")).unwrap();
        assert!(validate_summary(&dropped, &Base::Given("base".into())).is_err());
        assert!(parse_summary(&good.replacen("verdict = \"holds\"", "verdict = \"fails\"", 1)).is_err());
        assert!(parse_summary(&good.replacen("verdict = \"holds\"", "verdict = \"not run\"", 1)).is_err());
        let mut s = parse_summary(&good).unwrap();
        s.rules[0].why = HEAD_ITSELF.into();
        let r = report(&s, &Base::Given("HEAD".into()), &[], &[]);
        assert!(r.contains(HEAD_ITSELF));
        assert!(!r.lines().find(|l| l.starts_with("| 1 |")).unwrap().contains("holds"));
    }

    #[test]
    fn missing_base_reports_a_one_line_reason() {
        let base = Base::Missing("can't fetch origin main: offline\nfatal: remote unavailable".into());
        let reason = missing_base_reason(&base).unwrap();
        assert!(reason.contains("can't fetch origin main: offline") && !reason.contains('\n'));
        let s = parse_summary(&summary(None, "", "")).unwrap();
        let r = report(&s, &base, &[], &[reason]);
        assert!(!r.contains("fatal: remote unavailable"));
    }

    #[test]
    fn only_a_clean_head_comparison_says_nothing_to_compare() {
        let root = std::env::temp_dir().join(format!("xtask-assets-self-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").current_dir(&root).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q"]);
        git(&["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "--allow-empty", "-qm", "base"]);
        let original = parse_summary(&summary(Some("HEAD"), "", "")).unwrap();
        let mut clean = original.clone();
        label_self_comparison(&root, Some("HEAD"), &mut clean).unwrap();
        let r = report(&clean, &Base::Given("HEAD".into()), &[], &[]);
        assert!(r.contains(HEAD_ITSELF));
        assert!(!r.lines().find(|l| l.starts_with("| 1 |")).unwrap().contains("holds"));
        std::fs::write(root.join("scratch"), "uncommitted").unwrap();
        let mut dirty = original;
        label_self_comparison(&root, Some("HEAD"), &mut dirty).unwrap();
        let r = report(&dirty, &Base::Given("HEAD".into()), &[], &[]);
        assert!(!r.contains(HEAD_ITSELF));
        assert!(r.lines().find(|l| l.starts_with("| 1 |")).unwrap().contains("holds"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn new_approvals_are_listed_in_the_report() {
        let s = parse_summary(&summary(Some("origin/main (abc1234)"), &format!("{OWNER}{COORDINATOR}"), "")).unwrap();
        let r = report(&s, &Base::Given("abc".into()), &[], &[]);
        let section = new_approvals_section(&r).unwrap();
        for want in ["symbols/hill.1.toml", "pipelines/approvals/sheets/ab.svg", "pack.toml", "#200", "owner's tick"] {
            assert!(section.contains(want), "{want} not in {section}");
        }
        assert!(!section.contains("## Rules") && !section.contains("## Notes"), "only the section: {section}");
        // None since the base, and none listable without one, read differently.
        let none = report(&parse_summary(&summary(Some("b"), "", "")).unwrap(), &Base::Given("b".into()), &[], &[]);
        assert!(new_approvals_section(&none).unwrap().contains("None since"));
        let unknown = report(&parse_summary(&summary(None, "", "")).unwrap(), &Base::NotGiven, &[], &[]);
        assert!(new_approvals_section(&unknown).unwrap().contains("Not listed"));
    }

    #[test]
    fn rule_1_without_a_base_is_reported_not_run_never_as_held() {
        let s = parse_summary(&summary(None, "", "")).unwrap();
        let r = report(&s, &Base::NotGiven, &[], &[]);
        let line = r.lines().find(|l| l.starts_with("- Rule 1")).unwrap();
        assert!(line.contains("not run") && !line.contains("holds"), "{line}");
        let row = r.lines().find(|l| l.starts_with("| 1 |")).unwrap();
        assert!(row.contains("not run"), "{row}");
        // In the gate a base is required: its absence is a failure, said as such.
        let r = report(&s, &Base::Missing("this repository has no origin/main".into()), &[], &["rule 1 did not run".into()]);
        assert!(r.contains("**FAIL**") && r.contains("no origin/main"), "{r}");
    }

    #[test]
    fn a_checkout_with_no_packs_says_there_is_nothing_to_check() {
        let text = summary(None, "", "").replace("nothing_to_check = false", "nothing_to_check = true").replace("[\"world.parchment\"]", "[]");
        let r = report(&parse_summary(&text).unwrap(), &Base::NotGiven, &[("coverage", Vec::new())], &[]);
        assert!(r.contains("Nothing to check") && r.contains("**PASS**"), "{r}");
        let r = report(&parse_summary(&text).unwrap(), &Base::NotGiven, &[("coverage; 0 asset file(s) here)", Vec::new())], &[]);
        assert!(r.contains("| 4 | coverage; 0 asset file(s) here) | nothing to check |"));
    }

    #[test]
    fn a_summary_of_another_format_or_missing_a_field_is_refused() {
        let good = summary(None, "", "");
        assert!(parse_summary(&good).is_ok());
        assert!(parse_summary(&good.replace("format = 1", "format = 2")).unwrap_err().contains("format 2"));
        assert!(parse_summary(&good.replace("passed = true\n", "")).is_err());
        let eight = good.replacen("[[rule]]\nnumber = 9", "[[ignored]]\nnumber = 9", 1);
        assert!(parse_summary(&eight).is_err(), "a summary without all nine rules");
        assert!(parse_summary("not toml = [").is_err());
        // A refusal makes the report fail and names it.
        let refused = summary(None, "", "\n[[refusal]]\nrule = 2\nsubject = \"symbols/hill.1.toml\"\ndetail = \"changed\"\n");
        let r = report(&parse_summary(&refused).unwrap(), &Base::NotGiven, &[], &[]);
        assert!(r.contains("**FAIL**") && r.contains("symbols/hill.1.toml: rule 2"), "{r}");
    }

    #[test]
    fn every_file_of_a_pack_or_record_folder_needs_an_attribution_row() {
        let folders =
            asset_folders(&["packs".into(), "pipelines/approvals".into(), "pipelines/snapshots".into(), "target/pipeline".into(), "targets/art".into()]);
        assert!(!folders.iter().any(|f| f == "target" || f.starts_with("target/")), "{folders:?}");
        assert!(folders.contains(&"targets/art".into()));
        let refs: Vec<&str> = folders.iter().map(String::as_str).collect();
        let policy = coverage_policy(&refs);
        let files: Vec<String> = ["packs/world.parchment/pack.toml", "pipelines/snapshots/ab.toml", "pipelines/policy.toml", "pipelines/packtool/src/main.rs"]
            .map(String::from)
            .to_vec();
        let md = "| Path | A |\n|---|---|\n| `packs/world.parchment/` | x |\n";
        let found = assets::check(&files, md, &policy, |_| true).unwrap();
        let missing: Vec<String> = found.violations.iter().map(ToString::to_string).collect();
        assert_eq!(found.assets, 2, "the pack's file and the snapshot are assets; the policy and code are not");
        assert!(missing.len() == 1 && missing[0].contains("pipelines/snapshots/ab.toml"), "{missing:?}");
    }

    #[test]
    fn the_generated_rows_must_equal_the_ledgers_and_licences_our_list() {
        let doc = format!("# A\n{START}\nold row\n{END}\n");
        assert!(!rows_current(&doc, "new row\n").unwrap());
        let written = crate::notices::splice(&doc, START, END, "new row\n").unwrap();
        assert!(rows_current(&written, "new row\n").unwrap());
        assert!(rows_current("# no markers\n", "x").is_err());
        let agents = "<!-- craft-agents:end -->\nours: `CC0-1.0`, `MIT`\n";
        let allow = vec!["CC0-1.0".to_owned(), "MIT".to_owned()];
        assert!(licence_problems(&["CC0-1.0".into()], agents, &allow).is_empty());
        assert_eq!(licence_problems(&["CC-BY-4.0".into()], agents, &allow).len(), 1, "not on the list");
        assert_eq!(licence_problems(&["MIT".into()], "<!-- craft-agents:end -->\n", &allow).len(), 1, "allowed but not declared");
    }
}
