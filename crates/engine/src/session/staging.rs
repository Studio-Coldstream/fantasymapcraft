//! Staging a transaction's stored result: its command run against its base, an undo's or redo's
//! patches, its patches applied again on a new base, and its outcome as JSON.

use std::sync::Arc;

use fantasymapcraft_base::{CommandId, ObjectId, TxId};
use fantasymapcraft_derive::{CancelToken, Progress, ViewId};
use fantasymapcraft_doc::{Bookkeeping, Generations, Map};
use fantasymapcraft_format::Patch;
use serde_json::{Value, json};

use super::{Env, Input, Move, PhaseWatch, Staged};
use crate::error::ToolError;
use crate::rekey::{self, Remap};
use crate::tools::brush::token::{self, Ground};
use crate::tx::{Keys, Staging, Tx, TxState, apply_live, scratch_allocator};

/// Where an edit is computed: on `base` (view `base_view`), giving view `view`.
pub(super) struct At<'a> {
    pub(super) base: Option<&'a Map>,
    pub(super) base_view: ViewId,
    pub(super) view: ViewId,
    pub(super) cancel: &'a CancelToken,
    pub(super) progress: &'a dyn Progress,
}

/// `map`, an edit's result, refused where a layer lies between those of a group it is not in ([`Map::check_groups`]).
fn grouped(map: Option<&Map>) -> Result<(), ToolError> {
    map.map_or(Ok(()), |m| m.check_groups().map_err(|e| ToolError::from_explain(&e)))
}

/// Runs an edit's command against its base, staging its patches with the ids reserved for it.
pub(super) fn run_edit(env: &Env<'_>, input: &Input, at: At<'_>, generations: &mut Generations) -> Result<Staged, ToolError> {
    let At { base, base_view, view, cancel, progress } = at;
    if let Some(m) = &input.history {
        return stage_history(m, base, view, generations, env.watch.as_ref());
    }
    if let (Some(job), Some(map)) = (&input.stroke, base) {
        super::strokes::refuse_locked(map, &job.start)?;
    }
    if let Some(bound) = &input.preview {
        // A previewed stroke stages only on a base where what its preview read is unchanged, with
        // the ids its preview showed (§3.6).
        let map = base.ok_or(ToolError::NoMap)?;
        let ground = Ground {
            map,
            look: crate::looks::drawn(Some(map), env.packs, env.look),
            packs: env.packs,
            versions: env.strokes.versions(),
            nonce: env.nonce,
            dependents: env.dependents,
        };
        token::check(bound, &input.params, &ground, Some(input.reserved.map_or(0, |r| r.0)))?;
    }
    let (first, end) = match input.reserved {
        Some((f, e)) => (Some(f), e),
        None => (None, 0),
    };
    let bk = Bookkeeping { ids: scratch_allocator(first), generations: std::mem::take(generations) };
    let mut tx = Tx {
        history: None,
        fonts: env.fonts,
        tool: input.spec.id,
        status: input.spec.status,
        map: base.cloned(),
        view: base_view,
        look: env.look,
        packs: env.packs,
        not_offered: env.not_offered,
        cancel,
        progress,
        edit: Some(Staging::new(input.tx, env.nonce, first.unwrap_or(end), end, bk)),
        job: None,
        strokes: Some(env.strokes),
        edit_limit: env.edit_limit,
        ladders: Some(env.ladders),
        deep: input.deep.as_deref(),
        deep_progress: input.deep_progress.as_ref(),
        watch: env.watch.clone(),
        new_look: env.new_look,
        room: None,
    };
    let result = match &input.stroke {
        Some(job) => crate::stroke::stage(&mut tx, job),
        None => (input.spec.run)(&mut tx, &input.authority, &input.params),
    };
    let Tx { map, edit, .. } = tx;
    let Some(s) = edit else { return Err(ToolError::internal("An edit lost its staging.")) };
    *generations = s.bk.generations;
    let outcome = result?;
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    grouped(map.as_ref())?;
    Ok(Staged {
        view,
        map,
        patches: s.patches,
        writes: s.writes,
        reads: s.reads,
        provisional: s.provisional,
        reported: s.reported,
        seed: s.seed,
        value: outcome.value,
        notices: outcome.notices,
        awaiting: s.awaiting,
        ladders: s.ladders,
        still: s.still,
        step: s.step,
    })
}

/// Stages an undo or redo: the patches from `base` to the step's map, checked by applying them
/// through `doc`'s edits; its view is the step's map itself, so it shares the history's nodes.
/// (The patches give that map's content; `format::diff` is tested to.)
fn stage_history(m: &Move, base: Option<&Map>, view: ViewId, generations: &mut Generations, watch: Option<&Arc<dyn PhaseWatch>>) -> Result<Staged, ToolError> {
    let from = base.ok_or(ToolError::NoMap)?;
    let patches = fantasymapcraft_format::diff(from, &m.target).map_err(|e| ToolError::from_explain(&e))?;
    let mut bk = Bookkeeping { ids: scratch_allocator(None), generations: std::mem::take(generations) };
    let mut map = from.clone();
    let mut writes = Keys::NONE;
    let result = (|| {
        let mut left = patches.as_slice();
        while let Some(first) = left.first() {
            let run = match first {
                Patch::ObjectRemove { .. } => left.iter().take_while(|p| matches!(p, Patch::ObjectRemove { .. })).count(),
                Patch::ObjectRestore { layer, .. } => left.iter().take_while(|p| matches!(p, Patch::ObjectRestore { layer: l, .. } if l == layer)).count(),
                _ => 1,
            };
            // A run of these changes only which objects a layer holds, never which core layer holds a node or another object: what each
            // writes on the map before the run is what it writes on the one before it.
            writes.extend(&rekey::writes_of_run(&left[..run], &map));
            map = Patch::apply_all(&left[..run], &map, &mut bk, &mut |map, id, content, bk| {
                let _checked = super::phases::within(watch, super::Phase::Object);
                map.with_object_edited(id, content, bk, &mut fantasymapcraft_brush_model::CheckWork::default())
            })
            .map_err(|e| ToolError::from_explain(&e))?;
            left = &left[run..];
        }
        Ok::<(), ToolError>(())
    })();
    *generations = bk.generations;
    result?;
    Ok(Staged {
        view,
        map: Some(m.target.clone()),
        patches,
        writes,
        reads: Keys::NONE,
        provisional: Vec::new(),
        reported: Vec::new(),
        seed: None,
        value: json!({ m.direction.field(): m.name, "of": m.of.get(), "steps": m.steps }),
        notices: Vec::new(),
        awaiting: None,
        ladders: Vec::new(),
        still: false,
        step: None,
    })
}

/// Applies a staged result's patches again on another base (re-keyed by `remap`), without running
/// the command: the result is the same, its view is new.
pub(super) fn reapply(
    input: &Input,
    staged: &Staged,
    remap: Option<&Remap>,
    base: Option<&Map>,
    generations: &mut Generations,
    view: ViewId,
    watch: Option<&Arc<dyn PhaseWatch>>,
) -> Result<Staged, ToolError> {
    let mut bk = Bookkeeping { ids: scratch_allocator(input.reserved.map(|r| r.0)), generations: std::mem::take(generations) };
    let mut map = base.cloned();
    let mut writes = Keys::NONE;
    let mut patches = Vec::with_capacity(staged.patches.len());
    let result = staged.patches.iter().try_for_each(|p| {
        let p = match remap {
            Some(r) => r.patch(p)?,
            None => p.clone(),
        };
        writes.extend(&rekey::writes(&p, map.as_ref()));
        map = Some(apply_live(&p, map.as_ref(), &mut bk, watch).map_err(|e| ToolError::from_explain(&e))?);
        patches.push(p);
        Ok(())
    });
    *generations = bk.generations;
    result?;
    grouped(map.as_ref())?;
    let id = |i: ObjectId| remap.map_or(i, |r| r.id(i));
    let reported = staged.reported.iter().map(|&(n, i)| (n, id(i))).collect();
    // Its own provisional ids stay provisional: they are keyed by its own transaction.
    Ok(Staged { view, map, patches, writes, reported, ..staged.clone() })
}

/// Lays `extra` (its dependents' patches, re-keyed by `remap`) on `staged`, as view `view`; new
/// objects take ids from `first` on. What they write.
pub(super) fn extend(
    staged: &mut Staged,
    extra: &[Patch],
    remap: &Remap,
    first: Option<u64>,
    generations: &mut Generations,
    view: ViewId,
) -> Result<Keys, ToolError> {
    let mut bk = Bookkeeping { ids: scratch_allocator(first), generations: std::mem::take(generations) };
    let mut map = staged.map.clone();
    let mut writes = Keys::NONE;
    let mut patches = Vec::with_capacity(extra.len());
    let result = extra.iter().try_for_each(|p| {
        let p = remap.patch(p)?;
        writes.extend(&rekey::writes(&p, map.as_ref()));
        map = Some(apply_live(&p, map.as_ref(), &mut bk, None).map_err(|e| ToolError::from_explain(&e))?);
        patches.push(p);
        Ok(())
    });
    *generations = bk.generations;
    result?;
    grouped(map.as_ref())?;
    staged.map = map;
    staged.patches.extend(patches);
    staged.writes.extend(&writes);
    staged.view = view;
    Ok(writes)
}

/// The ids an edit names, each under its name; of several under one name the first, and all of them in order under the
/// name with an `s` (`object`, `objects`).
pub(super) fn ids_value(reported: &[(&'static str, ObjectId)]) -> Value {
    let mut out = serde_json::Map::new();
    for (name, id) in reported {
        out.entry(*name).or_insert_with(|| json!(id.raw()));
        let all: Vec<u64> = reported.iter().filter(|(n, _)| n == name).map(|(_, i)| i.raw()).collect();
        if all.len() > 1 {
            out.entry(format!("{name}s")).or_insert_with(|| json!(all));
        }
    }
    Value::Object(out)
}

/// A transaction's result as JSON: the command's own fields, with its transaction, state,
/// command id, the ids it made, its resolved seed, and `saved`: whether it is durable in the map's
/// recovery folder once committed (a pending one is not saved yet).
pub(super) fn outcome_value(staged: &Staged, tx: TxId, command: Option<CommandId>, state: TxState, durable: bool) -> Value {
    let mut v = match &staged.value {
        Value::Object(m) => m.clone(),
        Value::Null => serde_json::Map::new(),
        other => [("result".to_owned(), other.clone())].into_iter().collect(),
    };
    v.insert("tx".into(), json!(tx.get()));
    v.insert("state".into(), json!(state.id()));
    if let Some(c) = command {
        v.insert("command".into(), json!(c.get()));
    }
    v.insert("ids".into(), ids_value(&staged.reported));
    if let Some(s) = staged.seed {
        v.insert("seed".into(), json!(s.0));
    }
    v.insert("saved".into(), json!(durable && state == TxState::Committed));
    Value::Object(v)
}
