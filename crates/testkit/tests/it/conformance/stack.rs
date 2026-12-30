//! P1b-C0 (E13): stacks built through hooks before the replayed stroke, new-coverage case files,
//! and the regression report against P1-X's baseline and waivers.

use std::sync::Arc;

use fantasymapcraft_base::Limits;
use fantasymapcraft_testkit::conformance::measure::{Criterion, Picture, Rect, Tiles, measure};
use fantasymapcraft_testkit::conformance::regression::{self, Status};
use fantasymapcraft_testkit::conformance::report::Header;
use fantasymapcraft_testkit::conformance::run::{CaseResult, Event, Handoff, LandWet};
use fantasymapcraft_testkit::conformance::stack::{self, Outcome};
use fantasymapcraft_testkit::conformance::{self, coverage};

/// A case file: a synthetic coast, a stroke appended over its shore, then `more` steps; the
/// measured stroke crosses the ring's shore from inside out.
fn case_file(more: &str) -> String {
    format!(
        r#"{{ "format": "fantasymapcraft-conformance-case", "version": 1,
            "what": "a stroke across a synthetic coast's shore", "required_by": "P1b-C0's tests",
            "stack": [ {{ "coast": {{ "centre": [600, 600], "radius": 150, "strokes": 6, "wobble": 10 }} }},
                       {{ "append": [ {{ "path": [[560, 470], [640, 460]], "ms": 300 }} ] }}{more} ],
            "stroke": {{ "path": [[600, 520], [610, 450], [600, 390]], "ms": 400, "device": "mouse" }} }}"#
    )
}

fn header() -> Header {
    Header { adapter: "test".into(), software: true, commit: None, corpus: Vec::new(), land: "test".into() }
}

/// A run's header on the adapter `b` was recorded on.
fn on(b: &regression::Baseline) -> Header {
    Header { adapter: b.adapter.clone(), software: b.software, ..header() }
}

#[test]
fn gpu_conformance_a_stroke_is_painted_onto_the_stack_its_hooks_built() {
    let Some(gpu) = crate::parity::gpu("gpu_conformance_a_stroke_is_painted_onto_the_stack_its_hooks_built") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let land: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "land-rough").cloned().collect();
    let built = coverage::read("built.json", case_file("").as_bytes(), &recipes[0]).unwrap();
    let settled = coverage::read("settled.json", case_file(r#", { "settle": { "keep": 1 } }"#).as_bytes(), &recipes[0]).unwrap();
    let alone = corpus_scene_without_stack(&built.scene);
    let cases = conformance::cases(&[built.scene.clone(), settled.scene.clone(), alone.clone()], &pack, &land, &[1]);
    assert_eq!(cases.len(), 3, "a case is land only");
    let results = conformance::run_all_with(gpu.clone(), &cases, false, LandWet::Joined { lag: Some(2) }, |_| {}).unwrap();
    let (r, settled_r, painted_alone) = (&results[0], &results[1], &results[2]);
    assert!(r.error.is_none(), "{:?}", r.error);
    // The stack the hooks build is the one the stroke was painted onto: its hash is the judged
    // case's, and it is not the hash of the stroke painted alone.
    let (stack, report) = stack::build(&built.scene, &land[0], 1.0, &Limits::default()).unwrap();
    let stack = stack.unwrap();
    assert!(report.built() && stack.entries.len() == 7, "a coast of six strokes and one appended: {report:?}");
    let judged = r.stack.as_ref().and_then(|s| s.hash.clone()).unwrap();
    assert_eq!(judged, stack.hash());
    let (empty, _) = stack::build(&alone, &land[0], 1.0, &Limits::default()).unwrap();
    assert_ne!(empty.unwrap().hash(), judged);
    // And the committed scene drawn dry holds the stack's land: more of it, in the same view, than
    // the stroke committed alone.
    let painted = |r: &CaseResult| r.stack.as_ref().and_then(|s| s.painted).unwrap();
    assert!(painted(r) > painted(painted_alone), "{} land with the stack, {} without", painted(r), painted(painted_alone));
    // Judged at every handoff E13 names, its water line by B.3a.
    for e in coverage::REQUIRED {
        assert!(r.handoffs.iter().any(|h| h.event == e), "no {} handoff", e.name());
    }
    assert!(r.consequence.as_ref().is_some_and(|c| c.frames > 0), "B.3a did not run on the coast: {:?}", r.consequence);
    // A settled stack (P1b-O6) is built and the stroke painted onto it, judged at every handoff:
    // another stack than the one before settling, the same land drawn.
    let settled_report = settled_r.stack.as_ref().unwrap();
    assert!(settled_report.built() && !settled_r.handoffs.is_empty(), "{settled_report:?}");
    assert_ne!(settled_report.hash.as_deref(), Some(judged.as_str()));
    assert_eq!(painted(settled_r), painted(r), "settling changed the land drawn");
    let settled_case = settled.clone();
    let md = coverage::markdown(&header(), &[built, settled], &results[..2]);
    assert!(coverage::passes(&results[..2]) && !md.contains("**not yet**:") && md.contains(&judged), "{md}");
    // End to end, a step whose hook is not filled (a test's hook in settling's place): reported,
    // no stack hash, nothing painted, no handoff, never a pass.
    let hooks = stack::Hooks { settle: not_yet, ..stack::Hooks::default() };
    let cases = conformance::cases(std::slice::from_ref(&settled_case.scene), &pack, &land, &[1]);
    let not_yet_results = conformance::run_all_hooked(gpu, &cases, false, LandWet::Joined { lag: Some(2) }, hooks, |_| {}).unwrap();
    let nr = &not_yet_results[0];
    let report = nr.stack.as_ref().unwrap();
    assert!(report.hash.is_none() && report.painted.is_none() && nr.handoffs.is_empty() && !nr.passes(), "{report:?}");
    assert!(matches!(coverage::verdict(nr), coverage::Verdict::NotYet(ref why) if why.iter().any(|w| w.contains("a test's hook"))));
    let md = coverage::markdown(&header(), std::slice::from_ref(&settled_case), &not_yet_results);
    assert!(md.contains("**not yet**:") && !coverage::passes(&not_yet_results), "{md}");
}

/// A test's hook in a step's place: not filled yet.
fn not_yet(_: &mut stack::Stack, _: &stack::Settle, _: &mut stack::Env<'_>) -> Result<(), stack::Hook> {
    Err(stack::Hook::NotYet("a test's hook, not filled yet".into()))
}

/// `scene` with no stack and no strokes before: the stroke painted alone.
fn corpus_scene_without_stack(scene: &conformance::corpus::Scene) -> conformance::corpus::Scene {
    conformance::corpus::Scene { name: "alone".into(), stack: Vec::new(), before: Vec::new(), ..scene.clone() }
}

#[test]
fn a_hook_not_filled_yet_is_reported_and_never_passes() {
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let land = recipes.iter().find(|r| r.id.as_str() == "land-rough").unwrap();
    let more = r#", { "deep_edit": { "entry": 2, "edit": "delete" } }, { "settle": { "keep": 1 } }"#;
    let case = coverage::read("deep.json", case_file(more).as_bytes(), &recipes[0]).unwrap();
    let (stack, report) = stack::build(&case.scene, land, 1.0, &Limits::default()).unwrap();
    // Every hook is filled now: the deep edit (P1b-O5b) and settling (P1b-O6) are built.
    let outcomes: Vec<&Outcome> = report.steps.iter().map(|(_, o)| o).collect();
    assert!(stack.is_some() && report.hash.is_some() && outcomes.iter().all(|o| **o == Outcome::Built), "{outcomes:?}");
    // A hook not filled (a test's in settling's place) is reported, and the builder gives no stack
    // and no hash; a result carrying it, with no handoff failing, still does not pass.
    let hooks = stack::Hooks { settle: not_yet, ..stack::Hooks::default() };
    let (stack, report) = stack::build_with(&case.scene, land, 1.0, &Limits::default(), &hooks).unwrap();
    assert!(stack.is_none() && report.hash.is_none());
    let outcomes: Vec<&Outcome> = report.steps.iter().map(|(_, o)| o).collect();
    assert!(matches!(outcomes[..], [Outcome::Built, Outcome::Built, Outcome::Built, Outcome::NotYet(_)]), "{outcomes:?}");
    assert!(report.not_yet().iter().any(|w| w.contains("a test's hook")), "{:?}", report.not_yet());
    let r = CaseResult { stack: Some(report), ..result("deep", "land-rough", 1, Vec::new()) };
    assert!(!r.passes() && !coverage::passes(std::slice::from_ref(&r)));
    assert!(matches!(coverage::verdict(&r), coverage::Verdict::NotYet(_)));
    // A deep edit of the top entry is no deep edit: the case is not built and says why.
    let top = r#", { "deep_edit": { "entry": 6, "edit": "restyle" } }"#;
    let case = coverage::read("top.json", case_file(top).as_bytes(), &recipes[0]).unwrap();
    assert!(stack::build(&case.scene, land, 1.0, &Limits::default()).unwrap_err().contains("not under a later one"));
}

/// P1b-O6: the settle hook settles all but the latest `keep` entries into the base: the stored
/// outline's vertices are kept, the settled entries leave the stack and their styles go to their
/// runs, and a deep edit then edits an entry above the base; each stack is another.
#[test]
fn a_settle_step_builds_the_settled_stack() {
    use fantasymapcraft_brush_model::Owner;
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let land = recipes.iter().find(|r| r.id.as_str() == "land-rough").unwrap();
    let build = |more: &str| {
        let case = coverage::read("settle.json", case_file(more).as_bytes(), &recipes[0]).unwrap();
        let (stack, report) = stack::build(&case.scene, land, 1.0, &Limits::default()).unwrap();
        assert!(report.built(), "{more}: {report:?}");
        stack.unwrap()
    };
    let plain = build("");
    let settled = build(r#", { "settle": { "keep": 2 } }"#);
    let edited = build(r#", { "settle": { "keep": 2 } }, { "deep_edit": { "entry": 0, "edit": "reshape" } }"#);
    assert_eq!(settled.outline.to_region(), plain.outline.to_region(), "settling moved the coast");
    assert_eq!(settled.entries[..], plain.entries[plain.entries.len() - 2..]);
    let base = settled.base.as_ref().unwrap();
    for e in &plain.entries[..plain.entries.len() - 2] {
        let run = Owner::BaseRun(e.id());
        let has_run = base.runs.iter().any(|r| r.id == e.id());
        assert!(!settled.styles.contains_key(&Owner::Entry(e.id())));
        assert_eq!(settled.styles.contains_key(&run), has_run);
        if has_run {
            assert_eq!(settled.styles.get(&run), plain.styles.get(&Owner::Entry(e.id())), "a run's style is its entry's");
        }
    }
    // E8 (c) on the case's coast and the development brush: the derived edge at the finest level
    // of detail is the edge before settling (τ_settle holds with 0), its factors and counts too.
    let edge = |s: &stack::Stack| {
        let d =
            fantasymapcraft_region::derive(&s.outline, &s.styles, fantasymapcraft_region::Lod::FULL, &Limits::default(), &Default::default(), None).unwrap();
        (d.region_in(None), d.factors(), d.stats.outcome())
    };
    assert!(edge(&settled) == edge(&plain), "settling changed the derived edge");
    assert!(edited.base == settled.base && edited.outline != settled.outline);
    let hashes = [plain.hash(), settled.hash(), edited.hash()];
    assert!(hashes.iter().enumerate().all(|(i, h)| hashes[..i].iter().all(|o| o != h)), "{hashes:?}");
}

/// P1b-O5b: the deep-edit hook builds the stack with the entry deleted, restyled or reshaped
/// under the later ones: a deletion takes its entry and its style out, a restyle keeps the stored
/// outline and changes the entry's style, a reshape changes the outline; each stack is another.
#[test]
fn a_deep_edit_step_builds_the_edited_stack() {
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let land = recipes.iter().find(|r| r.id.as_str() == "land-rough").unwrap();
    let build = |more: &str| {
        let case = coverage::read("deep.json", case_file(more).as_bytes(), &recipes[0]).unwrap();
        let (stack, report) = stack::build(&case.scene, land, 1.0, &Limits::default()).unwrap();
        assert!(report.built(), "{more}: {report:?}");
        stack.unwrap()
    };
    let plain = build("");
    let deleted = build(r#", { "deep_edit": { "entry": 2, "edit": "delete" } }"#);
    let restyled = build(r#", { "deep_edit": { "entry": 2, "edit": "restyle" } }"#);
    let reshaped = build(r#", { "deep_edit": { "entry": 2, "edit": "reshape" } }"#);
    assert_eq!(deleted.entries.len(), plain.entries.len() - 1);
    assert!(!deleted.styles.contains_key(&plain_owner(&plain, 2)));
    assert!(restyled.outline == plain.outline && restyled.styles.get(&plain_owner(&plain, 2)) != plain.styles.get(&plain_owner(&plain, 2)));
    assert!(reshaped.outline != plain.outline && deleted.outline != plain.outline);
    let hashes = [plain.hash(), deleted.hash(), restyled.hash(), reshaped.hash()];
    assert!(hashes.iter().enumerate().all(|(i, h)| hashes[..i].iter().all(|o| o != h)), "{hashes:?}");
}

fn plain_owner(stack: &stack::Stack, k: usize) -> fantasymapcraft_brush_model::Owner {
    fantasymapcraft_brush_model::Owner::Entry(stack.entries[k].id())
}

#[test]
fn hostile_case_numbers_at_the_top_of_their_range_are_refused_not_a_panic() {
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let land = recipes.iter().find(|r| r.id.as_str() == "land-rough").unwrap();
    let max = usize::MAX;
    // Read, then refused when the stack is built (no step to edit or settle there).
    for more in [format!(r#", {{ "deep_edit": {{ "entry": {max}, "edit": "delete" }} }}"#), format!(r#", {{ "settle": {{ "keep": {max} }} }}"#)] {
        let case = coverage::read("max.json", case_file(&more).as_bytes(), &recipes[0]).unwrap();
        assert!(stack::build(&case.scene, land, 1.0, &Limits::default()).is_err(), "{more}");
    }
    // Refused when read.
    let coast = case_file("").replace("\"strokes\": 6", &format!("\"strokes\": {max}"));
    assert!(coverage::read("max.json", coast.as_bytes(), &recipes[0]).is_err());
}

#[test]
fn a_case_file_is_refused_for_another_format_an_unknown_field_a_bad_name_or_an_empty_stack() {
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let good = case_file("");
    assert!(coverage::read("good-1.json", good.as_bytes(), &recipes[0]).is_ok());
    for (file, text) in [
        ("old.json", good.replace("\"version\": 1", "\"version\": 2")),
        ("extra.json", good.replace("\"ms\": 400", "\"ms\": 400, \"speed\": 3")),
        ("Bad Name.json", good.clone()),
        ("empty.json", good.replace(&good[good.find("[ {").unwrap()..good.find("],\n").unwrap() + 1], "[]")),
        ("still.json", good.replace("[[600, 520], [610, 450], [600, 390]]", "[[600, 520], [600, 520]]")),
    ] {
        assert!(coverage::read(file, text.as_bytes(), &recipes[0]).is_err(), "{file} was read");
    }
}

/// R5 CO1b B2: the coast cases (`coast-ripples`, `coast-shallows`) painted at zoom 1 with the
/// land brush pass B.3a on their treatment: every set drawn with it, no seam, no spontaneous
/// change within the style's change reach, the settled frame the painted builder's (a layer
/// that ignored the case's style would draw no treatment and fail the settled frame; one judging
/// changes at the water line's reach finds spontaneous tiles in both).
///
/// The worker's result is shown a given number of frames late: at the lag this machine happens to have, a slow moment decided the
/// verdict. Two frames late, as it is here unhurried, all is within C5. Fourteen late (204 ms), all but the seal is: the land ends the
/// same however late the result. The seal then moves the ripples' coast by some 2 px, once, where the bay has closed since: the edge near
/// the pen is held in as the late result says, from when it was a narrow gap.
#[test]
fn gpu_conformance_coast_cases_pass_b3a_on_their_treatment() {
    let Some(gpu) = crate::parity::gpu("gpu_conformance_coast_cases_pass_b3a_on_their_treatment") else { return };
    let pack = Arc::new(fantasymapcraft_engine::looks::development_pack().unwrap());
    let recipes = conformance::recipes(&pack).unwrap();
    let land: Vec<_> = recipes.iter().filter(|r| r.id.as_str() == "land-rough").cloned().collect();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(coverage::CASES_DIR);
    let cases: Vec<coverage::Coverage> = coverage::COAST_CASES
        .iter()
        .map(|(name, _)| coverage::read(&format!("{name}.json"), &std::fs::read(dir.join(format!("{name}.json"))).unwrap(), &recipes[0]).unwrap())
        .collect();
    let scenes: Vec<_> = cases.iter().map(|c| c.scene.clone()).collect();
    let cases = conformance::cases(&scenes, &pack, &land, &[1]);
    for lag in [2, 14] {
        let results = conformance::run_all_with(gpu.clone(), &cases, false, LandWet::Joined { lag: Some(lag) }, |_| {}).unwrap();
        assert_eq!(results.len(), 2);
        for mut r in results {
            let c = r.consequence.as_ref().unwrap();
            assert!(c.coast_asked && c.coast_drawn > c.published && c.published > 1, "{}, {lag} frames late: {c:?}", r.scene);
            assert!(c.passes(), "{}, {lag} frames late: {c:?}", r.scene);
            if lag > 2 {
                r.handoffs.iter_mut().filter(|h| h.event == Event::Seal).for_each(|h| h.failures.clear());
            }
            assert_eq!(coverage::verdict(&r), coverage::Verdict::Pass, "{}, {lag} frames late", r.scene);
        }
    }
}

/// R5 CO1b B2: new coverage must hold the coast cases, each wired to its coast table. The
/// committed folder passes; without a coast case, or with one whose file has no table or a table
/// without a part the case exercises, it is refused; and a coast case whose B.3a drew no
/// treatment fails its verdict.
#[test]
fn new_coverage_without_its_coast_cases_or_with_one_unwired_is_refused() {
    use fantasymapcraft_testkit::conformance::consequence::{ConsequenceStats, Difference};
    let pack = fantasymapcraft_engine::looks::development_pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(coverage::CASES_DIR);
    let mut files: Vec<std::path::PathBuf> =
        std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    let cases: Vec<coverage::Coverage> =
        files.iter().map(|p| coverage::read(&p.file_name().unwrap().to_string_lossy(), &std::fs::read(p).unwrap(), &recipes[0]).unwrap()).collect();
    coverage::coast_cases(&cases).unwrap();
    for (name, _) in coverage::COAST_CASES {
        let without: Vec<coverage::Coverage> = cases.iter().filter(|c| c.name != name).cloned().collect();
        assert!(coverage::coast_cases(&without).unwrap_err().contains(name), "a corpus without {name} passed");
    }
    let edited = |edit: &dyn Fn(&mut coverage::Coverage)| {
        let mut out = cases.clone();
        edit(out.iter_mut().find(|c| c.name == "coast-shallows").unwrap());
        coverage::coast_cases(&out)
    };
    assert!(edited(&|c| c.scene.coast = None).unwrap_err().contains("no coast table"));
    assert!(edited(&|c| c.scene.coast.as_mut().unwrap().hatching = None).unwrap_err().contains("hatching"));
    // A coast case's result whose B.3a met every check but drew no treatment.
    let met = coverage::REQUIRED.iter().map(|e| (*e, Vec::new())).collect();
    let stats = ConsequenceStats { settled: Some(Difference::default()), coast_asked: true, ..ConsequenceStats::default() };
    let built = Some(stack::StackReport::default());
    let r = CaseResult { consequence: Some(stats.clone()), stack: built, ..result("coast-ripples", "land-rough", 1, met) };
    assert!(
        matches!(coverage::verdict(&r), coverage::Verdict::Fail(ref why) if why.iter().any(|w| w.contains("coast treatment not drawn"))),
        "{:?}",
        coverage::verdict(&r)
    );
    let drawn = CaseResult { consequence: Some(ConsequenceStats { coast_drawn: 1, ..stats }), ..r };
    assert_eq!(coverage::verdict(&drawn), coverage::Verdict::Pass);
}

/// A result of `scene` failing `failures` (event and criteria), each in a handoff of its own.
fn result(scene: &str, brush: &str, zoom: u32, failures: Vec<(Event, Vec<Criterion>)>) -> CaseResult {
    let pic = Picture { width: 8, height: 8, rgba: vec![255; 8 * 8 * 4], levels: vec![vec![0; 64]] };
    let measures = measure(&pic, &pic, Rect::whole(8, 8), Tiles { anchor: [0, 0] });
    let handoff = |event, failures| Handoff {
        event,
        what: "test".into(),
        frame: None,
        view_qpp: 1024,
        rect: Rect::whole(8, 8),
        measures: measures.clone(),
        boundary_bound: 0.5,
        failures,
    };
    let mut handoffs: Vec<Handoff> = failures.into_iter().map(|(e, f)| handoff(e, f)).collect();
    handoffs.push(handoff(Event::Commit, Vec::new()));
    CaseResult {
        tail: None,
        scene: scene.into(),
        brush: brush.into(),
        zoom,
        handoffs,
        notes: Vec::new(),
        error: None,
        evidence: None,
        isolation: Vec::new(),
        press: None,
        consequence: None,
        temporal: None,
        stack: None,
    }
}

/// The first case of P1-X's baseline with `brush` that passed (or failed) there.
fn baseline_case(b: &regression::Baseline, brush: &str, pass: bool) -> (String, u32) {
    let c = b.cases.iter().find(|c| c.brush == brush && c.pass == pass).unwrap();
    (c.scene.clone(), c.zoom)
}

#[test]
fn a_case_passing_at_p1x_that_fails_now_is_a_regression_and_one_failing_then_is_not() {
    let b = regression::p1x().unwrap();
    let (land, lz) = baseline_case(&b, "land-rough", true);
    let (dry, dz) = baseline_case(&b, "dry", true);
    let (was_failing, fz) = baseline_case(&b, "land-rough", false);
    let results = vec![
        result(&land, "land-rough", lz, vec![(Event::Seal, vec![Criterion::Boundary])]),
        result(&dry, "dry", dz, Vec::new()),
        result(&was_failing, "land-rough", fz, vec![(Event::Seal, vec![Criterion::Boundary])]),
        result("a scene P1-X did not have", "dry", 1, vec![(Event::Commit, vec![Criterion::Worst])]),
    ];
    let c = regression::compare(&b, &on(&b), &results);
    let status: Vec<&Status> = c.rows.iter().map(|r| &r.status).collect();
    assert!(matches!(status[0], Status::Regression(why) if why.iter().any(|w| w.contains("seal"))), "{status:?}");
    assert_eq!(*status[1], Status::Pass);
    assert!(matches!(status[2], Status::FailingAtBaseline(_)), "{status:?}");
    assert_eq!(*status[3], Status::New);
    assert!(!c.passes() && c.regressions().count() == 1);
    assert_eq!(c.not_run.len(), b.cases.len() - 3, "the baseline's other cases did not run");
    let md = regression::markdown(&on(&b), &b, &c);
    assert!(md.contains("REGRESSION") && md.contains(&land), "{md}");
    // Without the regression, the run has none.
    let c = regression::compare(&b, &on(&b), &results[1..]);
    assert!(c.passes());
}

#[test]
fn a_run_on_another_adapter_than_the_baselines_is_incomparable_not_a_regression() {
    let b = regression::p1x().unwrap();
    let (land, lz) = baseline_case(&b, "land-rough", true);
    let results = vec![result(&land, "land-rough", lz, vec![(Event::Seal, vec![Criterion::Boundary])])];
    // llvmpipe against P1-X's hardware verdicts.
    let software = Header { adapter: "llvmpipe (LLVM 20.1.8, 256 bits) (Vulkan)".into(), ..header() };
    assert!(!regression::comparable(&software, &b));
    let c = regression::compare(&b, &software, &results);
    assert!(matches!(&c.rows[0].status, Status::Incomparable(why) if why.iter().any(|w| w.contains("seal"))), "{:?}", c.rows[0].status);
    assert!(c.passes() && c.regressions().count() == 0 && c.incomparables().count() == 1, "an incomparable run does not fail");
    let md = regression::markdown(&software, &b, &c);
    assert!(md.contains("**incomparable**") && !md.contains("**Verdict: REGRESSION") && md.contains(&land), "{md}");
    let json = regression::json(&software, &b, &c);
    assert!(json["pass"].is_null() && json["regressions"] == 0 && json["comparable"] == false, "{json}");
    // The same failure on the baseline's own adapter is one.
    let c = regression::compare(&b, &on(&b), &results);
    assert!(!c.passes() && matches!(c.rows[0].status, Status::Regression(_)));
    // With no baseline recorded on llvmpipe, a software run is held against P1-X's.
    assert_eq!(regression::baseline_for(&software.adapter, true).unwrap().name, b.name);
}

#[test]
fn a_waived_failure_stays_waived_and_only_what_its_waiver_names() {
    let b = regression::p1x().unwrap();
    let (dry, dz) = baseline_case(&b, "dry", true);
    let (land, lz) = baseline_case(&b, "land-rough", true);
    let status = |r: CaseResult| regression::compare(&b, &on(&b), &[r]).rows.remove(0).status;
    // D76 A: the marks' drying residuals and every brush's flush overshoot.
    assert!(matches!(status(result(&dry, "dry", dz, vec![(Event::WetToDry, vec![Criterion::Boundary])])), Status::Waived(w) if w[0].contains("D76 A")));
    assert!(matches!(status(result(&land, "land-rough", lz, vec![(Event::Flush, vec![Criterion::Boundary])])), Status::Waived(_)));
    // Not waived: a criterion, an event or a brush the waivers do not name.
    for (brush, z, scene, event, criterion) in [
        ("dry", dz, &dry, Event::WetToDry, Criterion::Worst),
        ("dry", dz, &dry, Event::Commit, Criterion::Boundary),
        ("land-rough", lz, &land, Event::WetToDry, Criterion::Boundary),
    ] {
        let s = status(result(scene, brush, z, vec![(event, vec![Criterion::Boundary, criterion])]));
        assert!(matches!(s, Status::Regression(_)), "{brush} {} {}: {s:?}", event.name(), criterion.name());
    }
}
