//! `painted.settle` (P1b-T4; D22, CONCEPT B.5): the oldest strokes of a land object settled into
//! its base, as runs that keep their look.
//!
//! **One transaction, one undo step** (rule 14). The command reads the object and waits, `Sealed`,
//! for its fold as a deep edit waits for its replay ([`crate::stroke::settle_stack`], a job the
//! scheduler or its commit runs, its working memory reserved against the room and charged as it
//! goes, with progress and Cancel, D66). Once folded it writes the settled stack
//! ([`settle_patch`]) and hands the session a checkpoint set over the new base in place of the
//! old one. Undo gives the object before, redo the settled one; neither folds again.
//!
//! **Fewer than asked.** `region::settle` refuses a prefix whose stored coast is not where its
//! fold puts it (a sliver, B.5.3) and settles the next smaller one, at most 15 fewer: the result
//! says how many were settled, and why fewer ([`crate::stroke::SettleReport`]).
//!
//! **Refused before any work, changing nothing:** a lock on the object or its layer (D54, at
//! admission and at every staging, as the command runs again there); an object that is not land;
//! `keep_latest` that leaves no stroke to settle.

use std::sync::Arc;

use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{DocError, Object, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_format::Patch;
use fantasymapcraft_region::SETTLE_KEEP;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::stroke::deep_done;
use crate::error::ToolError;
use crate::stroke::deep::DeepJob;
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, Tx, object_lock};

pub const SETTLE: &str = "painted.settle";

/// `painted.settle` (see the [module](self) docs).
pub const SPEC: ToolSpec = ToolSpec {
    id: SETTLE,
    title: "Settle old strokes",
    summary: "Settles the oldest strokes of a land object into its coast: their edges keep their look, but they can no longer be edited one by one. Leaves the latest `keep_latest` strokes (64 when left out) as they are; one undo step brings the strokes back.",
    beginner: "Fold old land strokes into the coast to keep edits quick.",
    area: Area::Painted,
    modes: ModeSet::WORLD,
    effects: Effects::EDITS,
    params: Params::of::<SettleParams>(),
    limits: ParamLimits { max_bytes: 1024, max_depth: 2 },
    status: Status::Ready,
    deps: super::stroke::edit_deps,
    run: settle,
};

/// `painted.settle`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettleParams {
    /// The land object.
    pub object: u64,
    /// The latest strokes left unsettled: 64 when left out, at most 4096.
    #[serde(default)]
    pub keep_latest: Option<u32>,
}

impl ParamType for SettleParams {
    fn check(&self) -> Result<(), ToolError> {
        if self.object == 0 {
            return Err(crate::invalid!("object", "must be an object id, which is never 0"));
        }
        if self.keep_latest.is_some_and(|k| u64::from(k) > fantasymapcraft_brush_model::painted::MAX_ENTRIES) {
            return Err(crate::invalid!("keep_latest", "must be at most 4096, the most strokes a land object holds"));
        }
        Ok(())
    }
}

/// The patch a settle of `object` to `settled` is journalled as: `format`'s `StackSettle` (D130,
/// from `format::painted_patch`, the one builder, which undo and redo use too): the base's change,
/// the stored outline's renamed chunks, never the entries kept above; or the object whole when no
/// such patch is found.
pub(crate) fn settle_patch(id: ObjectId, object: &Object, settled: &fantasymapcraft_brush_model::Painted) -> Patch {
    crate::stroke::patch_of(object, settled).unwrap_or_else(|| Patch::ObjectReplace {
        id,
        content: ObjectContent { payload: Payload::Painted { kind: PaintedKind::Region, painted: settled.clone() }, ..object.content().clone() },
    })
}

/// The name a notice gives a land object: its name and id.
pub(crate) fn named(object: &Object) -> String {
    format!("{} (object {})", object.content().name, object.id().raw())
}

fn settle(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SettleParams>(params)?;
    let id = ObjectId::from_raw(p.object).ok_or(crate::invalid!("object", "must be an object id, which is never 0"))?;
    let map = tx.map()?;
    if let Some(what) = object_lock(map, id) {
        return Err(ToolError::from_explain(&DocError::Locked { what }));
    }
    let object: Arc<Object> = map.object(id).cloned().ok_or(crate::invalid!("object", "names no object of this map"))?;
    let Payload::Painted { kind: PaintedKind::Region, painted } = object.payload() else { return Err(crate::invalid!("object", "is not a land object")) };
    let keep = p.keep_latest.map_or(SETTLE_KEEP, |k| k as usize);
    let strokes = painted.entries.len();
    if keep >= strokes {
        return Err(crate::invalid!("keep_latest", "leaves no older stroke to settle: the object holds no more strokes than that"));
    }
    let job = DeepJob::Settle { len: strokes - keep };
    let Some(done) = deep_done(tx, id, Arc::clone(&object), job)? else {
        return Ok(Outcome::value(json!({ "object": id.raw(), "keep_latest": keep, "settling": strokes - keep, "evaluating": true })));
    };
    // A cancellation through either handle is never published as a success.
    if tx.deep_progress().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let report = done.settled.clone().ok_or(ToolError::internal("A settle's fold gave no report."))?;
    let new = done.edited.painted.clone();
    let patch = settle_patch(id, &object, &new);
    let mut cost = crate::EditCost::new();
    let record = crate::stroke::record_bytes(&patch, crate::EDIT_LIMIT);
    crate::stroke::check_record(cost.add_stored(record).bytes(), tx.edit_limit())?;
    let whole = matches!(patch, Patch::ObjectReplace { .. });
    tx.apply(patch)?;
    tx.keep_checkpoints(id, done.checkpoints.clone())?;
    let w = done.edited.work;
    let refused: Vec<Value> = report
        .refused
        .iter()
        .map(|r| json!({ "prefix": r.len, "stroke": r.entry.raw(), "distance": if r.distance.is_finite() { json!(r.distance) } else { Value::Null } }))
        .collect();
    let value = json!({
        "object": id.raw(),
        "keep_latest": keep,
        "asked": report.asked,
        "settled": report.settled,
        "fewer": report.settled < report.asked,
        "refused": refused,
        "strokes": new.entries.len(),
        "base_runs": new.base.as_ref().map_or(0, |b| b.runs.len()),
        "from": w.from,
        "steps": w.steps,
        "checked": report.checked,
        "peak_bytes": done.edited.peak_bytes,
        "reserved_bytes": done.max_bytes,
        "restaged": done.restaged,
        "estimated_bytes": done.estimated,
        "record_bytes": record,
        "written_whole": whole,
    });
    Ok(Outcome { value, image: None, notices: report.notices(&named(&object)), status: Status::Ready })
}
