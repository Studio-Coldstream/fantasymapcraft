//! New coverage (E13, P1b-C0): cases of a land stroke painted onto a built stack, one file each in
//! `testdata/conformance/cases/` (`<name>.json`, read by `fmc-conformance`), and their report.
//!
//! **Adding a case** is one new file there; no list names the cases. A case file:
//!
//! ```json
//! { "format": "fantasymapcraft-conformance-case", "version": 1,
//!   "what": "a land stroke appended across a synthetic coast's shore",
//!   "required_by": "P1b-O3",
//!   "stack": [ { "coast": { "centre": [600, 600], "radius": 300, "strokes": 8 } },
//!              { "append": [ { "path": [[500, 300], [700, 320]], "ms": 600 } ] },
//!              { "deep_edit": { "entry": 2, "edit": "delete" } },
//!              { "settle": { "keep": 1 } } ],
//!   "stroke": { "path": [[600, 200], [640, 300], [600, 420]], "ms": 900, "device": "mouse" },
//!   "coast": { "smoothing": 0.5, "ripples": { "count": 3, "first": 3.0, "spacing": 3.0, "growth": 1.2,
//!              "fade": 0.5, "pen": { "width": 0.3, "swell": 0.4, "wobble": 0.3, "breaks": 0.0 } } } }
//! ```
//!
//! `coast` (optional, R5 CO1b B2) is a look's coast table (`pack::CoastStyle`, as a look writes it
//! in TOML): B.3a then judges the treatment it draws beside the water line. Without it a case
//! judges the water line alone. The corpus must hold the coast cases of [`COAST_CASES`], each with
//! its table ([`coast_cases`]).
//!
//! Map units at the drawing zoom (the case runs at every zoom of [`super::ZOOMS`]); steps are
//! [`super::stack::Step`]s, strokes [`super::stack::Stroke`]s. A case is land only, with every
//! land brush. Its stroke is judged at every handoff (ink swap, flush, seal, commit, view change)
//! by C5 as D58 amends it, and its water line (and coast treatment) by B.3a; **no waiver applies** (waivers are the
//! regression report's, [`super::regression`]). A case whose stack has a step not built yet is
//! "not yet", never a pass.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use fantasymapcraft_brush_model::Recipe;
use fantasymapcraft_pack::CoastStyle;
use serde::Deserialize;

use super::corpus::{HandKnobs, Scene, Source, Target};
use super::report::Header;
use super::run::{CaseResult, Event};
use super::stack::{Outcome, Step, Stroke};

/// The format name and version a case file carries.
pub const CASE_FORMAT: (&str, u32) = ("fantasymapcraft-conformance-case", 1);

/// The folder of the case files, under the crate's folder.
pub const CASES_DIR: &str = "testdata/conformance/cases";

/// The handoffs every new-coverage case must meet and pass (E13; land's ink swap is wet→dry).
pub const REQUIRED: [Event; 5] = [Event::WetToDry, Event::Flush, Event::Seal, Event::Commit, Event::ViewChange];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    format: String,
    version: u32,
    what: String,
    required_by: String,
    stack: Vec<Step>,
    stroke: Stroke,
    #[serde(default)]
    coast: Option<CoastStyle>,
}

/// A part of a coast table a case exercises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoastPart {
    Ripples,
    Shallows,
    Hatching,
}

impl CoastPart {
    pub fn name(self) -> &'static str {
        match self {
            CoastPart::Ripples => "ripples",
            CoastPart::Shallows => "shallows",
            CoastPart::Hatching => "hatching",
        }
    }

    fn in_table(self, table: &CoastStyle) -> bool {
        match self {
            CoastPart::Ripples => table.ripples.is_some(),
            CoastPart::Shallows => table.shallows.is_some(),
            CoastPart::Hatching => table.hatching.is_some(),
        }
    }
}

/// The coast cases new coverage must hold (R5 CO1b B2, HP-02's treatments under B.3a), by name,
/// with the parts of its coast table each exercises.
pub const COAST_CASES: [(&str, &[CoastPart]); 2] = [("coast-ripples", &[CoastPart::Ripples]), ("coast-shallows", &[CoastPart::Shallows, CoastPart::Hatching])];

/// Refuses new coverage (`cases`, the whole folder) without a case of [`COAST_CASES`], or with one
/// not wired to its treatment: no coast table, or a table without a part the case exercises.
pub fn coast_cases(cases: &[Coverage]) -> Result<(), String> {
    for (name, parts) in COAST_CASES {
        let case = cases.iter().find(|c| c.name == name).ok_or_else(|| format!("new coverage has no {name} case ({name}.json in {CASES_DIR})"))?;
        let table = case.scene.coast.as_ref().ok_or_else(|| format!("{name}: the case has no coast table, so B.3a would judge its water line alone"))?;
        if let Some(p) = parts.iter().find(|p| !p.in_table(table)) {
            return Err(format!("{name}: its coast table has no {}", p.name()));
        }
    }
    Ok(())
}

/// One new-coverage case: its name (the file's stem), what it covers, the PR that requires it, and
/// its scene.
#[derive(Clone, Debug)]
pub struct Coverage {
    pub name: String,
    pub what: String,
    pub required_by: String,
    pub scene: Scene,
}

/// The case of `file` (a file name `<name>.json`, the name lowercase letters, digits and `-`) from
/// its bytes; the Hand's defaults are `recipe`'s, as the scripted gestures' are. Refused: another
/// format or version, an unknown field, an empty stack, and a stroke or step out of bounds.
pub fn read(file: &str, bytes: &[u8], recipe: &Recipe) -> Result<Coverage, String> {
    let name = file
        .strip_suffix(".json")
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        .ok_or_else(|| format!("{file}: a case file is named <name>.json, the name in lowercase letters, digits and -"))?;
    let c: CaseFile = serde_json::from_slice(bytes).map_err(|e| format!("{file}: not a conformance case: {e}"))?;
    if (c.format.as_str(), c.version) != CASE_FORMAT {
        return Err(format!("{file}: a case of format {} version {}; the harness reads {CASE_FORMAT:?}", c.format, c.version));
    }
    if c.stack.is_empty() {
        return Err(format!("{file}: a new-coverage case builds a stack"));
    }
    for step in &c.stack {
        match step {
            Step::Coast(coast) => {
                coast.strokes().map_err(|e| format!("{file}: {e}"))?;
            }
            Step::Append(strokes) => {
                if strokes.is_empty() || strokes.len() > super::stack::MAX_STROKES {
                    return Err(format!("{file}: an append has 1 to {} strokes", super::stack::MAX_STROKES));
                }
                for s in strokes {
                    s.gesture().map_err(|e| format!("{file}: {e}"))?;
                }
            }
            Step::DeepEdit(_) | Step::Settle(_) => {}
        }
    }
    let gesture = c.stroke.gesture().map_err(|e| format!("{file}: its stroke: {e}"))?;
    let scene = Scene {
        name: name.to_owned(),
        source: Source::Case { file: file.to_owned() },
        targets: vec![Target::Land],
        before: Vec::new(),
        stack: c.stack,
        gesture,
        hand: HandKnobs::defaults(recipe),
        coast: c.coast,
    };
    Ok(Coverage { name: name.to_owned(), what: c.what, required_by: c.required_by, scene })
}

/// A new-coverage case's verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// What failed: handoffs (event and criteria), a required handoff not met, B.3a or `T_min`.
    Fail(Vec<String>),
    /// The steps whose hooks are not filled yet: nothing was painted.
    NotYet(Vec<String>),
    NotMeasured(String),
}

impl Verdict {
    pub fn word(&self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail(_) => "fail",
            Verdict::NotYet(_) => "not yet",
            Verdict::NotMeasured(_) => "not measured",
        }
    }
}

/// The verdict of a new-coverage case's result: every handoff within C5 (no waiver), each of
/// [`REQUIRED`] met, its water line (and coast treatment, which it must draw if it asks for one)
/// through B.3a and no tile flipping within `T_min`.
pub fn verdict(r: &CaseResult) -> Verdict {
    if let Some(s) = r.stack.as_ref().filter(|s| !s.built()) {
        return Verdict::NotYet(s.not_yet());
    }
    if let Some(e) = &r.error {
        return Verdict::NotMeasured(e.clone());
    }
    let mut why = Vec::new();
    if r.stack.is_none() {
        why.push("no stack was built".to_owned());
    }
    let mut failing: BTreeMap<Event, BTreeMap<&str, usize>> = BTreeMap::new();
    for h in r.handoffs.iter().filter(|h| !h.failures.is_empty()) {
        for c in &h.failures {
            *failing.entry(h.event).or_default().entry(c.name()).or_default() += 1;
        }
    }
    for (event, criteria) in &failing {
        let list: Vec<String> = criteria.iter().map(|(c, n)| format!("{c} ({n})")).collect();
        why.push(format!("{}: {}", event.name(), list.join(", ")));
    }
    for e in REQUIRED {
        if !r.handoffs.iter().any(|h| h.event == e) {
            why.push(format!("no {} handoff", e.name()));
        }
    }
    match &r.consequence {
        None => why.push("B.3a did not run".to_owned()),
        Some(c) if !c.passes() => why.push(format!(
            "B.3a: seam {} px, {} spontaneous tiles, settled {}{}{}",
            c.seam.pixels,
            c.spontaneous.len(),
            c.settled.map_or_else(|| "not reached".to_owned(), |d| format!("{} px over", d.pixels)),
            if c.coast_asked && c.coast_drawn == 0 { ", its coast treatment not drawn" } else { "" },
            c.error.as_ref().map_or_else(String::new, |e| format!(", {e}"))
        )),
        Some(_) => {}
    }
    if let Some(t) = r.temporal.as_ref().filter(|t| !t.flips.is_empty()) {
        why.push(format!("B.3 item 4: {} flips within T_min", t.flips.len()));
    }
    if why.is_empty() { Verdict::Pass } else { Verdict::Fail(why) }
}

/// Whether every new-coverage result passes (an empty run passes: no case was asked for).
pub fn passes(results: &[CaseResult]) -> bool {
    results.iter().all(|r| verdict(r) == Verdict::Pass)
}

fn case_of<'a>(cases: &'a [Coverage], r: &CaseResult) -> Option<&'a Coverage> {
    cases.iter().find(|c| c.name == r.scene)
}

/// The new-coverage report, as Markdown.
pub fn markdown(header: &Header, cases: &[Coverage], results: &[CaseResult]) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# New coverage (E13)\n");
    let _ = writeln!(s, "- Adapter: **{}**{}", header.adapter, if header.software { " (software: a regression run, not parity evidence)" } else { "" });
    let _ = writeln!(s, "- Commit: `{}`", header.commit.as_deref().unwrap_or("unknown"));
    let _ = writeln!(s, "- Land wet: {}", header.land);
    let _ = writeln!(
        s,
        "- Each case's stroke painted onto the stack its file builds, judged at every handoff ({}) by C5 as D58 amends it, with no waiver, and its water line (with its coast treatment, if its file has a coast table) by B.3a; a step whose hook is not filled yet is **not yet**, never a pass.",
        REQUIRED.iter().map(|e| e.name()).collect::<Vec<_>>().join(", ")
    );
    let _ = writeln!(s, "- Cases: {} files in `crates/testkit/{CASES_DIR}/`, {} results.\n", cases.len(), results.len());
    if results.is_empty() {
        let _ = writeln!(s, "No new-coverage case ran. P1b-O3 to O6 add theirs, one file each in `crates/testkit/{CASES_DIR}/`.");
        return s;
    }
    let _ = writeln!(s, "| Case | Brush | Zoom | Required by | Stack hash | Handoffs failing | B.3a | Flips within T_min | Verdict |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
    for r in results {
        let c = case_of(cases, r);
        let failing = r.handoffs.iter().filter(|h| !h.failures.is_empty()).count();
        let b3a = r.consequence.as_ref().map_or("—", |c| if c.passes() { "pass" } else { "fail" });
        let flips = r.temporal.as_ref().map_or_else(|| "—".to_owned(), |t| t.flips.len().to_string());
        let hash = r.stack.as_ref().and_then(|s| s.hash.as_deref()).map_or_else(|| "—".to_owned(), |h| format!("`{}`", &h[..h.len().min(12)]));
        let _ = writeln!(
            s,
            "| {} | {} | {}× | {} | {hash} | {failing}/{} | {b3a} | {flips} | **{}** |",
            r.scene,
            r.brush,
            r.zoom,
            c.map_or("?", |c| c.required_by.as_str()),
            r.handoffs.len(),
            verdict(r).word()
        );
    }
    for r in results {
        let _ = writeln!(s, "\n### {} · {} · {}×\n", r.scene, r.brush, r.zoom);
        if let Some(c) = case_of(cases, r) {
            let _ = writeln!(s, "{} (required by {}).\n", c.what, c.required_by);
        }
        for (what, o) in r.stack.iter().flat_map(|s| &s.steps) {
            let o = match o {
                Outcome::Built => "built".to_owned(),
                Outcome::NotYet(why) => format!("**not yet**: {why}"),
                Outcome::NotRun => "not run".to_owned(),
            };
            let _ = writeln!(s, "- Stack: {what}: {o}");
        }
        if let Some(h) = r.stack.as_ref().and_then(|s| s.hash.as_deref()) {
            let _ = writeln!(s, "- Painted onto the stack of hash `{h}`");
        }
        match verdict(r) {
            Verdict::Pass => {
                let _ = writeln!(s, "- Verdict: pass, {} handoffs", r.handoffs.len());
            }
            Verdict::Fail(why) | Verdict::NotYet(why) => {
                let _ = writeln!(s, "- Verdict: {}: {}", verdict(r).word(), why.join("; "));
            }
            Verdict::NotMeasured(e) => {
                let _ = writeln!(s, "- Verdict: not measured: {e}");
            }
        }
    }
    s
}

/// The new-coverage report, as JSON: each case's verdict and why, with its detail as
/// [`super::report::json`] gives it.
pub fn json(header: &Header, cases: &[Coverage], results: &[CaseResult]) -> serde_json::Value {
    let rows: Vec<serde_json::Value> = results
        .iter()
        .map(|r| {
            let c = case_of(cases, r);
            let v = verdict(r);
            let why = match &v {
                Verdict::Pass => Vec::new(),
                Verdict::Fail(w) | Verdict::NotYet(w) => w.clone(),
                Verdict::NotMeasured(e) => vec![e.clone()],
            };
            serde_json::json!({
                "case": r.scene, "brush": r.brush, "zoom": r.zoom,
                "what": c.map(|c| c.what.as_str()), "required_by": c.map(|c| c.required_by.as_str()),
                "stack_hash": r.stack.as_ref().and_then(|s| s.hash.as_deref()),
                "verdict": v.word(), "why": why,
            })
        })
        .collect();
    serde_json::json!({ "cases": rows, "detail": super::report::json(header, results) })
}
