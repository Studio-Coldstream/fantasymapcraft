//! The determinism replay (P1-D1): batch splits and worker counts on scripted corpus cases, a
//! burst that runs jobs at once, land runs that meet the coast before them, an injected
//! nondeterminism caught, the replay's limits, and the comparison of two targets' files.

use std::time::Duration;

use fantasymapcraft_brush_model::{BrushId, BrushRef};
use fantasymapcraft_testkit::conformance::{self, corpus};
use fantasymapcraft_testkit::determinism::file::{self, Header};
use fantasymapcraft_testkit::determinism::{self, Case, CaseResult, Config, Output, Split};

/// The scripted cases at the drawing zoom whose names hold one of `names`.
fn scripted(names: &[&str]) -> (fantasymapcraft_pack::Pack, Vec<Case>) {
    let pack = determinism::pack().unwrap();
    let recipes = conformance::recipes(&pack).unwrap();
    let scenes = corpus::scripted(&recipes[0]);
    let cases: Vec<Case> = determinism::cases(&scenes, &recipes, &[1]).into_iter().filter(|c| names.iter().any(|n| c.name.contains(n))).collect();
    assert!(!cases.is_empty());
    (pack, cases)
}

#[test]
fn batch_splits_and_one_or_many_workers_give_identical_hashes() {
    // Every brush: marks erased across (two strokes on one group), land in two strokes.
    let (pack, cases) = scripted(&["erasing across a stroke (marks)", "a channel 3 mu wide (land)"]);
    assert_eq!(cases.len(), 3, "solid-rough and dry on marks, land-rough on land");
    let config = Config::default();
    for r in determinism::run_all(&cases, &pack, &config, 3, |_| {}) {
        assert!(r.passes(), "{}: {:?} {:?}", r.name, r.difference, r.error);
        assert_eq!(r.runs, 2 * config.splits.len(), "{}: every split on one worker and many", r.name);
        let hash = |name: &str| r.outputs.iter().find(|o| o.name == name).map(|o| o.hash.clone());
        assert!(hash("stroke 1: map").is_some() && hash("stroke 1: map") != hash("stroke 2: map"), "{}: the second stroke changed the map", r.name);
        assert!(hash("display list").is_some(), "{}", r.name);
        let schedules = r.outputs.iter().filter(|o| o.name.ends_with(": tails shown")).count();
        assert_eq!(schedules, config.splits.len(), "{}: each split's tails are compared between worker counts", r.name);
    }
}

#[test]
fn an_injected_nondeterminism_is_caught_and_named() {
    let (pack, cases) = scripted(&["erasing across a stroke (marks) · dry", "a channel 3 mu wide (land)"]);
    let land = cases.iter().find(|c| c.name.contains("land")).unwrap().name.clone();
    let config = Config { inject: Some(land.clone()), ..Config::default() };
    let results = determinism::run_all(&cases, &pack, &config, 2, |_| {});
    let caught = results.iter().find(|r| r.name == land).unwrap();
    let d = caught.difference.as_ref().unwrap_or_else(|| panic!("the injected case passed: {caught:?}"));
    assert!(d.run.contains("workers") && d.against.contains("1 worker"), "{d:?}");
    let last = cases.iter().find(|c| c.name == land).unwrap().steps.len();
    assert_eq!(d.output, format!("stroke {last}: map"), "the first output of the stroke it moved");
    assert!(results.iter().filter(|r| r.name != land).all(CaseResult::passes), "the other case is untouched");
}

#[test]
fn a_burst_runs_several_jobs_in_one_call_on_several_threads() {
    let (pack, cases) = scripted(&["a burst of the gestures"]);
    let r = determinism::run_case(&cases[0], &pack, &Config::default());
    assert!(r.passes(), "{}: {:?} {:?}", r.name, r.difference, r.error);
    assert!(r.jobs_per_call > 1 && r.threads > 1, "jobs at once: {} a call on {} threads", r.jobs_per_call, r.threads);
    let has = |what: &str| r.outputs.iter().any(|o| o.name.ends_with(what));
    assert!(has(": land edge") && has(": marks ink"), "land and marks were in flight together");
    assert!(r.outputs.iter().any(|o| o.name == "at rest: map"), "nothing was waited for until the end");
}

#[test]
fn each_land_run_meets_the_coast_the_strokes_before_it_made() {
    let pack = determinism::pack().unwrap();
    let brush = BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 };
    let deep = determinism::deep_stack();
    let case = |(name, steps): (String, Vec<determinism::Step>)| Case { name, zoom: 1, steps, actions: Vec::new(), session: Vec::new() };
    let whole: Vec<Case> = determinism::land_runs("deep", &deep, &brush, deep.len()).into_iter().map(case).collect();
    let runs: Vec<Case> = determinism::land_runs("deep", &deep, &brush, 4).into_iter().map(case).collect();
    assert_eq!((whole.len(), runs.len()), (1, 3));
    let config = Config { splits: vec![Split::Recorded], ..Config::default() };
    let all: Vec<Case> = whole.iter().chain(&runs).cloned().collect();
    let results = determinism::run_all(&all, &pack, &config, 4, |_| {});
    assert!(results.iter().all(CaseResult::passes), "{results:?}");
    let reference = &results[0];
    let mut compared = 0;
    for r in &results[1..] {
        for o in r.outputs.iter().filter(|o| o.name.starts_with("stroke ")) {
            let same = reference.outputs.iter().find(|x| x.name == o.name).unwrap_or_else(|| panic!("{}: {} is not in the whole run", r.name, o.name));
            assert_eq!(same.hash, o.hash, "{}: {} differs from the whole stack's", r.name, o.name);
            compared += 1;
        }
    }
    let names = |r: &CaseResult, n: &str| r.outputs.iter().any(|o| o.name == n);
    assert!(names(&results[2], "stroke 4: map") && names(&results[2], "stroke 4: land edge"), "the preloaded state is hashed");
    assert!(names(&results[2], "stroke 5: land outline") && compared >= 12 * 3, "every stroke was measured once");
}

#[test]
fn too_many_workers_are_refused_and_a_case_past_its_deadline_fails_by_name() {
    let (pack, cases) = scripted(&["a tight turn (marks) · dry"]);
    let many = determinism::run_case(&cases[0], &pack, &Config { workers: determinism::MAX_WORKERS + 1, ..Config::default() });
    assert!(many.error.as_deref().is_some_and(|e| e.contains("2 to 16")), "{many:?}");
    let late = determinism::run_all(&cases, &pack, &Config { deadline: Duration::ZERO, ..Config::default() }, 1, |_| {});
    assert_eq!(late[0].name, cases[0].name);
    assert!(late[0].error.as_deref().is_some_and(|e| e.contains("deadline")), "{:?}", late[0]);
}

#[test]
fn matching_failed_runs_or_missing_outputs_do_not_compare_equal() {
    let header = Header { target: "x86_64-unknown-linux-gnu".into(), commit: "abc".into(), dirty: false, profile: "debug".into() };
    let config = Config::default();
    let mut failed = result("one", "i1", &[]);
    failed.error = Some("recorded frames, 1 worker: stroke 1: refused".into());
    let a = file::json(&header, &config, &[failed.clone()]);
    let c = file::compare(&a, &a.clone()).unwrap();
    assert!(!c.equal() && c.first.is_none(), "{c:?}");
    assert!(c.problems.iter().any(|p| p.contains("could not run: recorded frames")), "the diagnostics are kept: {:?}", c.problems);
    let empty = file::json(&header, &config, &[result("one", "i1", &[])]);
    let c = file::compare(&empty, &empty.clone()).unwrap();
    assert!(!c.equal() && c.problems.iter().any(|p| p.ends_with("one: no outputs")), "{c:?}");
    let mut broken = file::json(&header, &config, &[result("one", "i1", &["a"])]);
    broken["dirty"] = serde_json::Value::Null;
    assert!(file::compare(&broken, &a).is_err(), "a file without its dirty flag is refused");
    broken["dirty"] = false.into();
    broken["cases"] = serde_json::json!([]);
    assert!(file::compare(&broken, &a).is_err(), "a file without cases is refused");
}

fn result(name: &str, input: &str, hashes: &[&str]) -> CaseResult {
    let outputs = hashes.iter().enumerate().map(|(i, h)| Output { name: format!("output {i}"), hash: (*h).into() }).collect();
    CaseResult {
        name: name.into(),
        input: input.into(),
        outputs,
        runs: 6,
        difference: None,
        error: None,
        jobs_per_call: 3,
        threads: 3,
        seconds: 0.0,
        finals_published: None,
    }
}

#[test]
fn compare_names_the_first_differing_case_and_output() {
    let header = |target: &str| Header { target: target.into(), commit: "abc".into(), dirty: false, profile: "debug".into() };
    let config = Config::default();
    let ours = [result("one", "i1", &["a", "b"]), result("two", "i2", &["c", "d", "e"]), result("three", "i3", &["f"])];
    let a = file::json(&header("x86_64-unknown-linux-gnu"), &config, &ours);
    let same = file::compare(&a, &file::json(&header("aarch64-apple-darwin"), &config, &ours)).unwrap();
    assert!(same.equal() && same.compared == 3, "{same:?}");
    let theirs = [result("one", "i1", &["a", "b"]), result("two", "i2", &["c", "D", "E"]), result("three", "other", &["f"])];
    let c = file::compare(&a, &file::json(&header("x86_64-pc-windows-msvc"), &config, &theirs)).unwrap();
    assert!(!c.equal());
    assert_eq!(c.first.as_deref(), Some("two: output 1"), "the first differing case, at its first differing output");
    assert_eq!(c.differing, ["two", "three"]);
    let renamed = [result("one", "i1", &["a", "b"]), result("two", "i2", &["c", "d", "e"])];
    let gone = file::compare(&a, &file::json(&header("x86_64-pc-windows-msvc"), &config, &renamed)).unwrap();
    assert_eq!(gone.first.as_deref(), Some("three: only in the first file"));
    assert!(file::compare(&a, &serde_json::json!({ "format": "something else" })).is_err());
}

/// E14: commands change the recorded state; settle undo restores the input and redo restores
/// the settled output. All splits and worker counts must agree on each intermediate result.
/// Takes more than a second: both 12-stroke stacks and every command run under all six
/// split/worker combinations, including edge and water-line derivations at each rest.
#[test]
fn deep_edits_and_settle_undo_redo_replay_identically() {
    let (pack, cases) = scripted(&["deep-edit commands", "settle undo redo"]);
    assert_eq!(cases.len(), 2);
    let config = Config::default();
    for (case, result) in cases.iter().zip(determinism::run_all(&cases, &pack, &config, 2, |_| {})) {
        assert!(result.passes(), "{}: {:?} {:?}", result.name, result.difference, result.error);
        assert_eq!(result.runs, 2 * config.splits.len());
        let hashes: Vec<_> = result.outputs.iter().filter(|o| o.name.ends_with(": map")).map(|o| &o.hash).collect();
        let after = &hashes[case.steps.len()..];
        assert_eq!(after.len(), case.actions.len(), "every command was recorded");
        if case.name.contains("settle undo redo") {
            assert_ne!(after[0], hashes[case.steps.len() - 1], "settle changes the stack");
            assert_eq!(after[1], hashes[case.steps.len() - 1], "undo restores the stack before settling");
            assert_eq!(after[2], after[0], "redo restores the settled stack");
        } else {
            assert!(hashes.windows(2).all(|p| p[0] != p[1]), "every stroke and edit changes the map");
        }
    }
}

/// #328 PR 3a: every split also runs through the scheduler's lanes (the tail lane taken, run and
/// finished beside the bulk lane, off the calling thread), on one worker and many, and its
/// document and looks equal the runs on `Session::work`; the outputs recorded stay those runs'.
#[test]
fn the_lanes_runs_equal_the_work_runs() {
    let (pack, cases) = scripted(&["a burst of the gestures", "a channel 3 mu wide (land)"]);
    let config = Config { lanes: true, ..Config::default() };
    for r in determinism::run_all(&cases, &pack, &config, 3, |_| {}) {
        assert!(r.passes(), "{}: {:?} {:?}", r.name, r.difference, r.error);
        assert_eq!(r.runs, 4 * config.splits.len(), "{}: every split on one worker and many, by `work` and through the lanes", r.name);
        let plain = determinism::run_case(cases.iter().find(|c| c.name == r.name).unwrap(), &pack, &Config::default());
        assert_eq!(r.outputs, plain.outputs, "{}: the lanes runs changed what is recorded", r.name);
    }
}

/// #328 PR 3b1: every split also runs through the lanes with wet tails on (sealed land strokes get
/// final revisions on the tail lane), on one worker and many, and its document and looks equal the
/// runs on `Session::work`; the outputs recorded stay those runs'.
#[test]
fn the_wet_tails_runs_equal_the_work_runs() {
    let (pack, cases) = scripted(&["a burst of the gestures", "a channel 3 mu wide (land)"]);
    let config = Config { lanes: true, wet_tails: true, ..Config::default() };
    for r in determinism::run_all(&cases, &pack, &config, 3, |_| {}) {
        assert!(r.passes(), "{}: {:?} {:?}", r.name, r.difference, r.error);
        assert_eq!(r.runs, 6 * config.splits.len(), "{}: every split on one worker and many, by `work`, through the lanes and with wet tails", r.name);
        let plain = determinism::run_case(cases.iter().find(|c| c.name == r.name).unwrap(), &pack, &Config::default());
        assert_eq!(r.outputs, plain.outputs, "{}: the wet tails runs changed what is recorded", r.name);
        assert!(r.finals_published.is_some_and(|n| n > 0), "{}: a wet tails run published no final, so it proves nothing about them", r.name);
        assert!(plain.finals_published.is_none(), "{}: a run without wet tails counted finals", r.name);
    }
}

/// R5 DT: the session of commands that makes the reference World map (generation, outline to land,
/// biomes, rivers, scatter, roads, realms, labels) makes it alike on one worker, on many and with
/// nothing worked out ahead; a command given otherwise on many workers is caught at that command.
#[test]
fn the_reference_map_is_made_alike_by_every_run() {
    let pack = determinism::pack().unwrap();
    let case = determinism::reference_map().unwrap();
    let r = determinism::run_case(&case, &pack, &Config::default());
    assert!(r.passes(), "{:?} {:?}", r.difference, r.error);
    let hash = |name: &str| &r.outputs.iter().find(|o| o.name.ends_with(name)).unwrap_or_else(|| panic!("no {name}")).hash;
    for tool in ["world.generate", "land.outline", "biome.paint", "river.draw", "scatter.fill", "route.draw", "realm.draw", "label.add"] {
        assert_ne!(hash(&format!("{tool}: map")), hash("map.new: map"), "{tool}");
    }
    assert!(r.threads > 1, "the many workers worked at once");
    let injected = determinism::run_case(&case, &pack, &Config { inject: Some(case.name.clone()), ..Config::default() });
    let d = injected.difference.expect("the moved symbol is caught");
    assert!(d.run.contains("workers") && d.output.ends_with("symbol.place: map"), "{d:?}");
}

/// #870 (HP-09 §5 test 6): the reference town is made alike on one worker, on many and with nothing
/// worked out ahead, and its outputs name every house, back building, tree, tower and gate, landmark and
/// street by id, so two targets' files are compared object by object.
#[test]
fn the_reference_town_is_made_alike_by_every_run() {
    let pack = determinism::pack().unwrap();
    let case = determinism::reference_town().unwrap();
    let r = determinism::run_case(&case, &pack, &Config::default());
    assert!(r.passes(), "{:?} {:?}", r.difference, r.error);
    let objects =
        |core: &str, name: &str| r.outputs.iter().filter(|o| o.name.starts_with("object ") && o.name.contains(&format!(" in {core} ({name}"))).count();
    assert!(objects("city.buildings", "town.house") > 20 && objects("city.buildings", "town.tree") > 0, "houses and trees: {:?}", r.outputs);
    assert!(objects("city.walls", "town.gate") >= 2 && objects("city.walls", "town.tower") > 2 && objects("city.streets", "") >= 3, "{:?}", r.outputs);
    let landmarks = objects("city.buildings", "") - objects("city.buildings", "town.") - objects("city.buildings", "Quarter");
    assert!(landmarks > 0, "a landmark, a building with a name of its own: {:?}", r.outputs);
    let hash = |name: &str| &r.outputs.iter().find(|o| o.name.ends_with(name)).unwrap_or_else(|| panic!("no {name}")).hash;
    for tool in ["houses.row", "houses.quarter", "walls.draw", "houses.landmarks", "route.edit"] {
        assert_ne!(hash(&format!("{tool}: map")), hash("map.new: map"), "{tool}");
    }
}

/// R7's exit check: the reference dungeon is made alike on one worker, on many and with nothing worked out ahead, its
/// plan, caves and scattered props among the outputs.
#[test]
fn the_reference_dungeon_is_made_alike_by_every_run() {
    let pack = determinism::pack().unwrap();
    let r = determinism::run_case(&determinism::reference_dungeon().unwrap(), &pack, &Config::default());
    assert!(r.passes(), "{:?} {:?}", r.difference, r.error);
    for (core, name) in [("battle.walls", "Rooms and walls"), ("battle.ground", "Flooded grotto"), ("battle.props", "prop.rubble"), ("battle.notes", "")] {
        assert!(r.outputs.iter().any(|o| o.name.starts_with("object ") && o.name.contains(&format!(" in {core} ({name}"))), "{core}: {:?}", r.outputs);
    }
}
