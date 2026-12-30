//! Tests of the panic-hunt harness itself (`testkit::hunt`).

use std::sync::Arc;
use std::time::Duration;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::{Map, MapKind, semantic_hash};
use fantasymapcraft_engine::dependents::{Candidate, Dependents, IdBlock, PlanAt, Planned, Reason, Work};
use fantasymapcraft_engine::looks::{development, development_pack};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, NoParams, Outcome, ParamLimits, Params, Status, ToolSpec};
use fantasymapcraft_engine::{Authority, Call, Caller, Key, Keys, ReadWriteSet, Registry, Session, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::Pack;
use fantasymapcraft_testkit::hunt::{call, every_spec_survives_adversarial_parameters_from_its_schema};
use serde_json::{Value, json};

#[derive(Debug)]
struct RefusePaperClear;

impl Dependents for RefusePaperClear {
    fn discover(&self, before: &Map, after: &Map, _: &[Arc<Pack>], _: &mut Work) -> Result<Vec<Candidate>, ToolError> {
        if before.paper() != after.paper() {
            return Err(ToolError::Failed(Message::new("Deliberately refused after staging.")));
        }
        Ok(Vec::new())
    }

    fn plan(&self, _: &PlanAt<'_>, _: &Candidate, _: IdBlock, _: &mut Work) -> Planned {
        Planned::NotAdapted { reason: Reason::Failed, detail: None }
    }

    fn leave(&self, _: &Map, _: ObjectId, _: Reason) -> Result<Vec<Patch>, ToolError> {
        Ok(Vec::new())
    }

    fn not_adapted(&self, _: &Map, id: ObjectId, _: Reason, _: Option<&Message>) -> (Value, Message) {
        (json!({ "id": id.raw() }), Message::new("Not adapted."))
    }

    fn binding(&self, _: &Map, _: &[Arc<Pack>]) -> [u8; 32] {
        [0; 32]
    }
}

fn clear_paper_and_fail_at_commit(tx: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    tx.apply(Patch::Paper { sheet: None })?;
    Ok(Outcome::value(json!({})))
}

const BROKEN_SPEC: ToolSpec = ToolSpec {
    id: "map.broken",
    title: "Broken command",
    summary: "Stages a paper clear that fails during dependent discovery after an earlier edit has committed.",
    beginner: "A deliberately broken test command.",
    area: Area::Map,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<NoParams>(),
    limits: ParamLimits::SMALL,
    status: Status::Ready,
    deps: |_, _| ReadWriteSet::edits(Keys::of([Key::Paper]), 0),
    run: clear_paper_and_fail_at_commit,
};

fn world_with_paper() -> (Registry, Session) {
    let setup = Registry::with_all_tools().unwrap();
    let pack = development_pack().unwrap();
    let pack_id = pack.manifest().id.as_str().to_owned();
    let preset_id = pack.papers().next().unwrap().id.as_str().to_owned();
    let look = development(MapKind::World).unwrap();
    let mut s = Session::new().with_look(look).with_packs([pack]);
    call(&setup, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    call(&setup, &mut s, "paper.set", json!({ "pack": pack_id, "preset": preset_id })).unwrap();
    (setup, s)
}

/// Proves that `testkit::hunt` catches a refused command that leaves either the document's
/// semantic hash or the undo history changed.
#[test]
fn a_command_that_mutates_then_refuses_fails_the_hunt() {
    let mut broken = Registry::new();
    broken.register(Area::Map, &[BROKEN_SPEC]).unwrap();
    broken.register_dependents(Arc::new(RefusePaperClear));

    let authority = Authority::without_files(Caller::Mcp);
    let cancel = CancelToken::new();

    // 1. A refused call that changes the committed map's semantic hash fails the hunt.
    let (setup, mut map_mutated) = world_with_paper();
    setup
        .admit(
            &mut map_mutated,
            "map.set_title",
            json!({ "title": "Changed before refusal" }),
            &Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress },
        )
        .unwrap();
    let err =
        every_spec_survives_adversarial_parameters_from_its_schema(&broken, vec![map_mutated], vec![("map.broken", json!({}))], 4, Duration::from_secs(5))
            .expect_err("a refused command that changed the map must fail the hunt");
    assert!(err.contains("refused after changing the map"), "{err}");

    // 2. A refused call that leaves the committed and newest-view semantic hashes identical,
    //    yet records a step in the undo history, also fails the hunt.
    let (setup, mut history_mutated) = world_with_paper();
    setup
        .admit(
            &mut history_mutated,
            "layer.set_visible",
            json!({ "core": "world.water", "on": true }),
            &Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress },
        )
        .unwrap();
    assert_eq!(
        history_mutated.map().map(semantic_hash),
        history_mutated.view().0.map(semantic_hash),
        "staging the already-on visibility leaves the semantic hash unchanged"
    );
    let err =
        every_spec_survives_adversarial_parameters_from_its_schema(&broken, vec![history_mutated], vec![("map.broken", json!({}))], 4, Duration::from_secs(5))
            .expect_err("a refused command that changed the undo history must fail the hunt");
    assert!(err.contains("refused after changing the undo history"), "{err}");
}
