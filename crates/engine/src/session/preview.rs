//! Previews and their tokens (architecture §3.6, N8; P1b-T2): an edit staged on the newest view as
//! the next transaction would stage it, without admitting it, what it binds kept in the session's
//! table of recent previews, and the second check of a `brush.stroke`'s preview when it enters
//! `Committing`.

use fantasymapcraft_base::TxId;
use fantasymapcraft_derive::{CancelToken, Progress};
use fantasymapcraft_doc::Generations;
use serde_json::{Value, json};

use super::{At, Env, Input, Session, run_edit};
use crate::dependents::{IdBlock, StepInput};
use crate::error::ToolError;
use crate::tool::{Outcome, ToolSpec};
use crate::tools::brush::token::{self, Bound, Ground};
use crate::tx::Authority;

impl Session {
    /// Runs preview `spec` with `params` on the newest view as the next admission of edit `edit`
    /// would run: with its `TxId` and the ids `edit` would take, so its seed and ids are the ones
    /// `edit` would get if nothing is admitted before it. Nothing is admitted or reserved, and the
    /// session's bookkeeping is left as it was (it stages with a generation source of its own,
    /// then drops it); only what the preview binds is kept, in the table of recent previews, for
    /// its token. Its result has the ids it made, its resolved seed and its `preview_token` beside
    /// the command's own fields.
    pub(crate) fn preview(
        &mut self,
        spec: &ToolSpec,
        edit: &ToolSpec,
        params: &Value,
        authority: &Authority,
        cancel: &CancelToken,
        progress: &dyn Progress,
    ) -> Result<Outcome, ToolError> {
        let tx = TxId::new(self.next_tx).ok_or(ToolError::internal("The session has used every transaction id."))?;
        let (base, base_view) = self.base_of(self.pending.len());
        let deps = (edit.deps)(params, base.as_ref());
        let first = self.bk.ids.floor();
        let reserved = (deps.ids > 0).then(|| (first, first.saturating_add(u64::from(deps.ids))));
        let input = Input {
            tx,
            spec: *spec,
            params: params.clone(),
            authority: authority.clone(),
            reserved,
            dependent_ids: None,
            history: None,
            stroke: None,
            preview: None,
            deep: None,
            deep_progress: None,
        };
        let env = Env {
            fonts: self.fonts,
            look: self.look.as_deref(),
            packs: &self.packs,
            not_offered: &self.not_offered,
            nonce: self.nonce,
            strokes: &*self.strokes,
            edit_limit: self.edit_limit,
            ladders: &self.work.ladders,
            dependents: self.dependents.as_deref(),
            new_look: self.new_look,
            watch: self.phase_watch(),
        };
        let at = At { base: base.as_ref(), base_view, view: base_view, cancel, progress };
        // Scratch: a preview issues no generation of the session's, failed or not.
        let staged = run_edit(&env, &input, at, &mut Generations::default())?;
        let map = base.as_ref().ok_or(ToolError::NoMap)?;
        let seed = staged.seed.ok_or(ToolError::internal("A preview resolved no seed."))?;
        let whole = staged.reads.is_whole_map();
        let ground = Ground {
            map,
            look: crate::looks::drawn(Some(map), env.packs, env.look),
            packs: env.packs,
            versions: self.strokes.versions(),
            nonce: self.nonce,
            dependents: env.dependents,
        };
        let identity = token::identity(&ground, params, whole)?;
        let bound = Bound { first: reserved.map_or(0, |r| r.0), seed, whole, identity, request: token::request(params)? };
        let mut value = match staged.value {
            Value::Object(m) => m,
            _ => serde_json::Map::new(),
        };
        value.insert("ids".into(), super::staging::ids_value(&staged.reported));
        value.insert("seed".into(), json!(seed.0));
        value.insert("preview_token".into(), json!(self.previews.keep(&self.nonce, bound)?));
        let mut value = Value::Object(value);
        let mut notices = staged.notices;
        // What the stroke would re-arrange as it commits, as its commit runs it (R5 AD1a); the
        // token binds what that reads.
        if let (Some(d), Some(after)) = (env.dependents, staged.map.as_ref()) {
            let next = reserved.map_or(first, |r| r.1);
            let ids = IdBlock { next, end: next.saturating_add(crate::dependents::DEPENDENT_IDS) };
            let input = StepInput {
                before: map,
                after,
                primary: &staged.patches,
                tool: edit.id,
                ids,
                limit: self.edit_limit,
                packs: &self.packs,
                cancel,
                allowance: crate::dependents::WORK_ALLOWANCE,
            };
            let widen = crate::rekey::Remap::widest(&staged.provisional);
            if let Some(step) = crate::dependents::run_widened(d, input, &mut Generations::default(), Some(&widen))? {
                step.report_into(&mut value);
                notices.extend(self.untold(&step));
                notices.extend(step.notices);
            }
        }
        Ok(Outcome { value, image: None, notices, status: spec.status })
    }

    /// Checks what the oldest pending transaction's preview bound, if it is a `brush.stroke` sent
    /// with a preview token, against the committed map it is about to commit on (§3.6: the second
    /// check): [`ToolError::BaseChanged`] when what its preview read has changed since.
    pub(super) fn check_front_token(&self) -> Result<(), ToolError> {
        let Some(front) = self.pending.front() else { return Ok(()) };
        let Some(bound) = &front.input.preview else { return Ok(()) };
        let map = self.committed.as_ref().ok_or(ToolError::NoMap)?;
        let ground = Ground {
            map,
            look: crate::looks::drawn(Some(map), &self.packs, self.look.as_deref()),
            packs: &self.packs,
            versions: self.strokes.versions(),
            nonce: self.nonce,
            dependents: self.dependents.as_deref(),
        };
        token::check(bound, &front.input.params, &ground, None)
    }
}
