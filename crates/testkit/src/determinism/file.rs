//! One target's determinism file, `target/determinism/<target>.json`, and the comparison of two
//! (D45: Linux, Windows and macOS at P1 exit, one commit).
//!
//! The file holds the target triple, the commit and whether the tree was dirty, the replay's
//! settings, the result, and per case its input hash and its outputs' hashes in order. Two files
//! are compared case by case in the first file's order; the first case that differs is named with
//! its first differing output (or its input, when the two targets read the corpus differently).

use serde_json::{Value, json};

use super::{CaseResult, Config};

/// The file's format and version.
pub const FORMAT: (&str, u32) = ("fantasymapcraft-determinism", 1);

/// Where and from what a file was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// The target triple the replay was built for.
    pub target: String,
    pub commit: String,
    pub dirty: bool,
    /// "debug" or "release".
    pub profile: String,
}

/// The file for `results`, run under `config`.
pub fn json(header: &Header, config: &Config, results: &[CaseResult]) -> Value {
    let cases: Vec<Value> = results
        .iter()
        .map(|r| {
            let outputs: Vec<Value> = r.outputs.iter().map(|o| json!({ "name": o.name, "hash": o.hash })).collect();
            let mut case = json!({
                "name": r.name,
                "input": r.input,
                "runs": r.runs,
                "jobs_per_call": r.jobs_per_call,
                "threads": r.threads,
                "seconds": (r.seconds * 10.0).round() / 10.0,
                "outputs": outputs,
            });
            if let Some(d) = &r.difference {
                case["difference"] = json!({ "run": d.run, "against": d.against, "output": d.output });
            }
            if let Some(e) = &r.error {
                case["error"] = json!(e);
            }
            case
        })
        .collect();
    let failed = results.iter().filter(|r| !r.passes()).count();
    json!({
        "format": FORMAT.0,
        "version": FORMAT.1,
        "target": header.target,
        "commit": header.commit,
        "dirty": header.dirty,
        "profile": header.profile,
        "splits": config.splits.iter().map(|s| s.name()).collect::<Vec<_>>(),
        "workers": [1, config.workers],
        "result": if failed == 0 { "pass" } else { "fail" },
        "failed": failed,
        "cases": cases,
    })
}

/// What [`compare`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// Each file's target, commit (with `-dirty`) and result.
    pub sides: [String; 2],
    /// Cases in both files.
    pub compared: usize,
    /// The first case that differs, with its first differing output, in words.
    pub first: Option<String>,
    /// Every case that differs or is in one file only, by name.
    pub differing: Vec<String>,
    /// Why a file is no evidence even where it agrees: its run failed, or a case failed or has no
    /// outputs. Any of these fails the comparison.
    pub problems: Vec<String>,
    /// What else a reader must know: different commits.
    pub notes: Vec<String>,
}

impl Comparison {
    /// Both files passed with outputs for every case, the same cases on both sides, equal hashes.
    pub fn equal(&self) -> bool {
        self.first.is_none() && self.differing.is_empty() && self.problems.is_empty()
    }
}

/// A case of a file: name, input and outputs.
struct Case<'a> {
    name: &'a str,
    input: &'a str,
    outputs: Vec<(&'a str, &'a str)>,
}

/// A file's side, its cases and its problems; an error is a file that is not a well-formed one.
fn read<'a>(which: &str, v: &'a Value) -> Result<(String, Vec<Case<'a>>, Vec<String>), String> {
    if v["format"].as_str() != Some(FORMAT.0) || v["version"].as_u64() != Some(u64::from(FORMAT.1)) {
        return Err(format!("{which}: not a determinism file of {FORMAT:?}"));
    }
    let text = |k: &str| v[k].as_str().ok_or_else(|| format!("{which}: no {k}"));
    let (target, commit, result) = (text("target")?, text("commit")?, text("result")?);
    let dirty = v["dirty"].as_bool().ok_or_else(|| format!("{which}: no dirty flag"))?;
    let side = format!("{target} at {commit}{} ({}, {result})", if dirty { "-dirty" } else { "" }, v["profile"].as_str().unwrap_or("?"));
    let mut problems = Vec::new();
    if result != "pass" {
        problems.push(format!("{which} ({target}): its own run failed ({result})"));
    }
    let list = v["cases"].as_array().filter(|c| !c.is_empty()).ok_or_else(|| format!("{which}: no cases"))?;
    let mut cases: Vec<Case<'a>> = Vec::new();
    for c in list {
        let name = c["name"].as_str().ok_or_else(|| format!("{which}: a case without a name"))?;
        if cases.iter().any(|x| x.name == name) {
            return Err(format!("{which}: {name}: twice"));
        }
        let input = c["input"].as_str().filter(|i| !i.is_empty()).ok_or_else(|| format!("{which}: {name}: no input hash"))?;
        let outputs = c["outputs"]
            .as_array()
            .ok_or_else(|| format!("{which}: {name}: no outputs list"))?
            .iter()
            .map(|o| Some((o["name"].as_str()?, o["hash"].as_str()?)))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("{which}: {name}: an output without a name or hash"))?;
        if let Some(e) = c["error"].as_str() {
            problems.push(format!("{which}: {name}: could not run: {e}"));
        } else if let Some(d) = c.get("difference") {
            problems.push(format!("{which}: {name}: its runs differed: {d}"));
        } else if outputs.is_empty() {
            problems.push(format!("{which}: {name}: no outputs"));
        }
        cases.push(Case { name, input, outputs });
    }
    Ok((side, cases, problems))
}

/// Compares two determinism files (their parsed JSON). An error is a file that is not a
/// well-formed one; a failed run or a case without outputs is a problem, which fails it too.
pub fn compare(a: &Value, b: &Value) -> Result<Comparison, String> {
    let (side_a, cases_a, mut problems) = read("the first file", a)?;
    let (side_b, cases_b, problems_b) = read("the second file", b)?;
    problems.extend(problems_b);
    let mut notes = Vec::new();
    if a["commit"] != b["commit"] || a["dirty"] != b["dirty"] {
        notes.push("the files are of different commits (or one tree was dirty): a difference may be a change of code, not of target".into());
    }
    let mut first = None;
    let mut differing = Vec::new();
    let mut compared = 0;
    for ca in &cases_a {
        let Some(cb) = cases_b.iter().find(|c| c.name == ca.name) else {
            differing.push(ca.name.to_owned());
            first.get_or_insert_with(|| format!("{}: only in the first file", ca.name));
            continue;
        };
        compared += 1;
        let what = if ca.input != cb.input {
            Some("its input (the corpus was read differently, before any engine code ran)".to_owned())
        } else {
            (0..ca.outputs.len().max(cb.outputs.len())).find_map(|i| match (ca.outputs.get(i), cb.outputs.get(i)) {
                (Some(x), Some(y)) if x == y => None,
                (Some(x), Some(y)) if x.0 == y.0 => Some(x.0.to_owned()),
                (Some(x), Some(y)) => Some(format!("{} (the second file has {} there)", x.0, y.0)),
                (Some(x), None) => Some(format!("{} (missing from the second file)", x.0)),
                (None, Some(y)) => Some(format!("{} (only in the second file)", y.0)),
                (None, None) => None,
            })
        };
        if let Some(what) = what {
            differing.push(ca.name.to_owned());
            first.get_or_insert_with(|| format!("{}: {what}", ca.name));
        }
    }
    for cb in cases_b.iter().filter(|cb| !cases_a.iter().any(|ca| ca.name == cb.name)) {
        differing.push(cb.name.to_owned());
        first.get_or_insert_with(|| format!("{}: only in the second file", cb.name));
    }
    Ok(Comparison { sides: [side_a, side_b], compared, first, differing, problems, notes })
}
