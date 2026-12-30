//! Regression (E13, P1b-C0): every corpus case of a run against the baseline, "P1-X + D80", and
//! its recorded waivers (`testdata/conformance/baseline-p1x.json`, [`p1x`]). No case passing at the
//! baseline may fail, and the waivers apply unchanged: a failing handoff is waived only when a
//! waiver names its brush, its event and every criterion it fails.
//!
//! **The baseline's provenance.** Our own output: `cargo xtask conformance` run on the hardware
//! adapter at `510d4b6` (#94: P1-X with D80's brush ends; its header holds the adapter and the land
//! mode), its `report.json` reduced to each case's verdict and failing (event, criterion) pairs, as
//! P1-X's at `6b87acf` was (decision D152 re-recorded it; P1-X's file is in the history). The
//! waivers are decision D76 A's recorded findings: the marks' drying, seal and re-wetting
//! residuals, and the pen-up flush overshoots. B.3a and B.3 item 4 ran after it (#96), so the
//! baseline holds none: their verdicts stay in the main report. The file changes only by an owner's
//! decision; new cases are new coverage ([`super::coverage`]).
//!
//! **Adapters.** A baseline's verdicts hold on the adapter it was recorded on. A run on another
//! adapter (llvmpipe, say) is compared against the baseline recorded on its own adapter when one is
//! included ([`baseline_for`]); otherwise against the hardware one, which stays authoritative, and
//! then a case passing there and failing here is **incomparable**, not a regression: reported as a
//! lead, it does not fail the run ([`Comparison::incomparable`]).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;

use super::report::Header;
use super::run::CaseResult;

/// The format name and version of a baseline file.
pub const BASELINE_FORMAT: (&str, u32) = ("fantasymapcraft-conformance-baseline", 1);

/// A recorded run's verdicts and the waivers recorded with it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    pub format: String,
    pub version: u32,
    pub name: String,
    pub commit: String,
    pub adapter: String,
    pub software: bool,
    pub land: String,
    pub source: String,
    pub waivers: Vec<Waiver>,
    pub cases: Vec<BaselineCase>,
}

/// A waiver: failures of `criteria` at `events` of `brushes`, by `decision`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waiver {
    pub decision: String,
    pub what: String,
    pub brushes: Vec<String>,
    pub events: Vec<String>,
    pub criteria: Vec<String>,
}

impl Waiver {
    pub fn covers(&self, brush: &str, event: &str, criterion: &str) -> bool {
        self.brushes.iter().any(|b| b == brush) && self.events.iter().any(|e| e == event) && self.criteria.iter().any(|c| c == criterion)
    }
}

/// One case of the baseline.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaselineCase {
    pub scene: String,
    pub brush: String,
    pub zoom: u32,
    pub pass: bool,
    pub measured: bool,
    /// The (event, criterion) pairs it failed.
    pub failing: Vec<[String; 2]>,
}

/// A baseline from its bytes.
pub fn read(bytes: &[u8]) -> Result<Baseline, String> {
    let b: Baseline = serde_json::from_slice(bytes).map_err(|e| format!("not a conformance baseline: {e}"))?;
    if (b.format.as_str(), b.version) != BASELINE_FORMAT {
        return Err(format!("a baseline of format {} version {}; the harness reads {BASELINE_FORMAT:?}", b.format, b.version));
    }
    Ok(b)
}

/// The baseline ("P1-X + D80") and its waivers.
pub fn p1x() -> Result<Baseline, String> {
    read(P1X)
}

const P1X: &[u8] = include_bytes!("../../testdata/conformance/baseline-p1x.json");

/// The baselines the harness carries, the authoritative one (P1-X + D80's, on the hardware
/// adapter) first. A baseline recorded on another adapter is added here, its file beside it.
const BASELINES: [&[u8]; 1] = [P1X];

/// The baseline a run on `adapter` (`software` or not) is compared against: the one recorded on
/// that adapter, else the authoritative one (the comparison then says it is incomparable).
pub fn baseline_for(adapter: &str, software: bool) -> Result<Baseline, String> {
    let all: Vec<Baseline> = BASELINES.iter().map(|b| read(b)).collect::<Result<_, _>>()?;
    let own = all.iter().position(|b| b.adapter == adapter && b.software == software).unwrap_or(0);
    all.into_iter().nth(own).ok_or_else(|| "no baseline".to_owned())
}

/// Whether a run on `header`'s adapter can be judged against `baseline`: the same adapter, and
/// both software or both not.
pub fn comparable(header: &Header, baseline: &Baseline) -> bool {
    header.adapter == baseline.adapter && header.software == baseline.software
}

/// A case against the baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Passing, as at the baseline.
    Pass,
    /// Passing, failing at the baseline.
    Fixed,
    /// Failing only on waived handoffs (the waivers' decisions and what they waive).
    Waived(Vec<String>),
    /// Failing, as at the baseline (not a regression); the (event, criterion) pairs failing now
    /// that did not then, unwaived, for review.
    FailingAtBaseline(Vec<String>),
    /// Passing at the baseline, failing now: what fails, unwaived.
    Regression(Vec<String>),
    /// Passing at the baseline, failing now on another adapter than the baseline's: what fails,
    /// unwaived; a lead, not a regression.
    Incomparable(Vec<String>),
    /// Not in the baseline (a probe, another recording, a scene added since).
    New,
}

impl Status {
    pub fn word(&self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Fixed => "fixed since the baseline",
            Status::Waived(_) => "waived",
            Status::FailingAtBaseline(_) => "failing at the baseline",
            Status::Regression(_) => "REGRESSION",
            Status::Incomparable(_) => "incomparable (another adapter)",
            Status::New => "new (no baseline)",
        }
    }
}

/// One case's row.
#[derive(Clone, Debug)]
pub struct Row {
    pub scene: String,
    pub brush: String,
    pub zoom: u32,
    pub status: Status,
}

/// A run against a baseline: a row per result, the baseline's cases the run did not have, and why
/// the run is not comparable with the baseline, if it is not.
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub rows: Vec<Row>,
    pub not_run: Vec<(String, String, u32)>,
    /// Set when the run is on another adapter than the baseline's: no row is then a regression.
    pub incomparable: Option<String>,
}

impl Comparison {
    pub fn incomparables(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| matches!(r.status, Status::Incomparable(_)))
    }

    pub fn regressions(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| matches!(r.status, Status::Regression(_)))
    }

    pub fn passes(&self) -> bool {
        self.regressions().next().is_none()
    }
}

/// `results` (the corpus's cases, not new coverage) of a run on `header`'s adapter against
/// `baseline`; on another adapter than the baseline's, what would be a regression is incomparable.
pub fn compare(baseline: &Baseline, header: &Header, results: &[CaseResult]) -> Comparison {
    let incomparable = (!comparable(header, baseline)).then(|| {
        format!(
            "this run is on {}{}, the baseline on {}{}",
            header.adapter,
            if header.software { " (software)" } else { "" },
            baseline.adapter,
            if baseline.software { " (software)" } else { "" }
        )
    });
    let key = |s: &str, b: &str, z: u32| (s.to_owned(), b.to_owned(), z);
    let base: BTreeMap<(String, String, u32), &BaselineCase> = baseline.cases.iter().map(|c| (key(&c.scene, &c.brush, c.zoom), c)).collect();
    let mut rows = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for r in results {
        let k = key(&r.scene, &r.brush, r.zoom);
        seen.insert(k.clone());
        let status = match base.get(&k) {
            None => Status::New,
            Some(b) => match status(baseline, b, r) {
                Status::Regression(why) if incomparable.is_some() => Status::Incomparable(why),
                s => s,
            },
        };
        rows.push(Row { scene: r.scene.clone(), brush: r.brush.clone(), zoom: r.zoom, status });
    }
    let not_run = baseline.cases.iter().map(|c| key(&c.scene, &c.brush, c.zoom)).filter(|k| !seen.contains(k)).collect();
    Comparison { rows, not_run, incomparable }
}

fn status(baseline: &Baseline, b: &BaselineCase, r: &CaseResult) -> Status {
    if let Some(e) = &r.error {
        let why = vec![format!("not measured: {e}")];
        return if b.measured && b.pass { Status::Regression(why) } else { Status::FailingAtBaseline(why) };
    }
    if r.passes() {
        return if b.pass { Status::Pass } else { Status::Fixed };
    }
    let mut unwaived: Vec<(String, String)> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for h in r.handoffs.iter().filter(|h| !h.failures.is_empty()) {
        for c in &h.failures {
            let (event, criterion) = (h.event.name(), c.name());
            match baseline.waivers.iter().find(|w| w.covers(&r.brush, event, criterion)) {
                Some(w) => {
                    let w = format!("{}: {}", w.decision, w.what);
                    if !used.contains(&w) {
                        used.push(w);
                    }
                }
                None => unwaived.push((event.to_owned(), criterion.to_owned())),
            }
        }
    }
    if !r.stack.as_ref().is_none_or(super::stack::StackReport::built) {
        unwaived.push(("stack".to_owned(), "not built yet".to_owned()));
    }
    unwaived.sort();
    unwaived.dedup();
    if unwaived.is_empty() {
        return Status::Waived(used);
    }
    if b.pass {
        return Status::Regression(unwaived.iter().map(|(e, c)| format!("{e}: {c}")).collect());
    }
    let then: Vec<(String, String)> = b.failing.iter().map(|[e, c]| (e.clone(), c.clone())).collect();
    Status::FailingAtBaseline(unwaived.iter().filter(|p| !then.contains(p)).map(|(e, c)| format!("{e}: {c}")).collect())
}

/// The counts of each status, per brush and zoom.
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    cases: usize,
    pass: usize,
    fixed: usize,
    waived: usize,
    failing: usize,
    regressions: usize,
    incomparable: usize,
    new: usize,
}

/// The regression report, as Markdown.
pub fn markdown(header: &Header, baseline: &Baseline, c: &Comparison) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Regression against {} (E13)\n", baseline.name);
    let _ = writeln!(
        s,
        "- This run: **{}**{}, commit `{}`",
        header.adapter,
        if header.software { " (software)" } else { "" },
        header.commit.as_deref().unwrap_or("unknown")
    );
    let _ = writeln!(s, "- Land wet: {}", header.land);
    let short = &baseline.commit[..baseline.commit.len().min(7)];
    let _ = writeln!(s, "- Baseline: {} at `{short}` on **{}**; land wet: {}", baseline.name, baseline.adapter, baseline.land);
    if let Some(why) = &c.incomparable {
        let _ = writeln!(
            s,
            "- **Another adapter than the baseline's** ({why}): no baseline was recorded on this one, so a case passing at the baseline and failing here is **incomparable**, a lead, not a regression, and does not fail the run."
        );
    }
    if header.land != baseline.land {
        let _ = writeln!(s, "- **Land drawn otherwise than at the baseline**: land rows are not comparable.");
    }
    let _ = writeln!(
        s,
        "- Rule: no case passing at {} fails; a failing handoff is waived only when a waiver names its brush, its event and every criterion it fails. B.3a and B.3 item 4 have no baseline (they ran after {}): their verdicts are in report.md.",
        baseline.name, baseline.name
    );
    let regressions = c.regressions().count();
    let _ = writeln!(
        s,
        "- **Verdict: {}** ({regressions} regressions, {} incomparable; {} baseline cases not run)\n",
        verdict(c),
        c.incomparables().count(),
        c.not_run.len()
    );
    let _ = writeln!(s, "## Waivers ({})\n", baseline.name);
    for w in &baseline.waivers {
        let _ = writeln!(s, "- {}: {} — {} at {}, {}", w.decision, w.what, w.brushes.join(", "), w.events.join(", "), w.criteria.join(", "));
    }
    let mut groups: BTreeMap<(String, u32), Counts> = BTreeMap::new();
    for r in &c.rows {
        let g = groups.entry((r.brush.clone(), r.zoom)).or_default();
        g.cases += 1;
        match r.status {
            Status::Pass => g.pass += 1,
            Status::Fixed => g.fixed += 1,
            Status::Waived(_) => g.waived += 1,
            Status::FailingAtBaseline(_) => g.failing += 1,
            Status::Regression(_) => g.regressions += 1,
            Status::Incomparable(_) => g.incomparable += 1,
            Status::New => g.new += 1,
        }
    }
    let _ = writeln!(s, "\n## Per brush and zoom\n");
    let _ = writeln!(s, "| Brush | Zoom | Cases | Pass | Fixed | Waived | Failing at the baseline | Regressions | Incomparable | New |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|");
    for ((brush, zoom), g) in &groups {
        let _ = writeln!(
            s,
            "| {brush} | {zoom}× | {} | {} | {} | {} | {} | **{}** | {} | {} |",
            g.cases, g.pass, g.fixed, g.waived, g.failing, g.regressions, g.incomparable, g.new
        );
    }
    let section = |s: &mut String, title: &str, pick: &dyn Fn(&Status) -> Option<String>| {
        let rows: Vec<String> = c.rows.iter().filter_map(|r| pick(&r.status).map(|why| format!("- {} · {} · {}×{why}", r.scene, r.brush, r.zoom))).collect();
        if !rows.is_empty() {
            let _ = writeln!(s, "\n## {title} ({})\n\n{}", rows.len(), rows.join("\n"));
        }
    };
    let list = |v: &Vec<String>| if v.is_empty() { String::new() } else { format!(": {}", v.join("; ")) };
    section(&mut s, "Regressions", &|st| if let Status::Regression(v) = st { Some(list(v)) } else { None });
    section(&mut s, "Incomparable: passing at the baseline on its adapter, failing here", &|st| {
        if let Status::Incomparable(v) = st { Some(list(v)) } else { None }
    });
    section(&mut s, "Fixed since the baseline", &|st| (*st == Status::Fixed).then(String::new));
    section(&mut s, "Failing at the baseline, with new unwaived failures", &|st| match st {
        Status::FailingAtBaseline(v) if !v.is_empty() => Some(list(v)),
        _ => None,
    });
    section(&mut s, "Waived", &|st| if let Status::Waived(v) = st { Some(list(v)) } else { None });
    section(&mut s, "New (no baseline)", &|st| (*st == Status::New).then(String::new));
    if !c.not_run.is_empty() {
        let _ = writeln!(s, "\n## Baseline cases not run ({})\n", c.not_run.len());
        for (scene, brush, zoom) in &c.not_run {
            let _ = writeln!(s, "- {scene} · {brush} · {zoom}×");
        }
    }
    s
}

/// The regression report, as JSON.
pub fn json(header: &Header, baseline: &Baseline, c: &Comparison) -> serde_json::Value {
    let rows: Vec<serde_json::Value> = c
        .rows
        .iter()
        .map(|r| {
            let why = match &r.status {
                Status::Waived(v) | Status::FailingAtBaseline(v) | Status::Regression(v) | Status::Incomparable(v) => v.clone(),
                Status::Pass | Status::Fixed | Status::New => Vec::new(),
            };
            serde_json::json!({ "scene": r.scene, "brush": r.brush, "zoom": r.zoom, "status": r.status.word(), "why": why })
        })
        .collect();
    serde_json::json!({
        "adapter": header.adapter, "software": header.software, "commit": header.commit, "land": header.land,
        "baseline": { "name": baseline.name, "commit": baseline.commit, "adapter": baseline.adapter, "software": baseline.software, "land": baseline.land },
        "comparable": c.incomparable.is_none(), "incomparable_why": c.incomparable,
        "verdict": verdict(c), "regressions": c.regressions().count(), "incomparable": c.incomparables().count(),
        // No verdict on another adapter: neither a pass nor a failure.
        "pass": c.incomparable.is_none().then(|| c.passes()),
        "cases": rows,
        "not_run": c.not_run.iter().map(|(s, b, z)| serde_json::json!({ "scene": s, "brush": b, "zoom": z })).collect::<Vec<_>>(),
    })
}

/// The comparison's verdict in words.
pub fn verdict(c: &Comparison) -> &'static str {
    if !c.passes() {
        "REGRESSION"
    } else if c.incomparable.is_some() {
        "incomparable (another adapter than the baseline's)"
    } else {
        "no regression"
    }
}
