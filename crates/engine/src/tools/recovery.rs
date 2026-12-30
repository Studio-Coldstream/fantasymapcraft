//! `brush.recovered`, `brush.restore` and `brush.discard`: the strokes a crash caught, offered with
//! Restore or Discard (D66 Q3) as commands, so the CLI and MCP can make the choice the editor will
//! offer (AGENTS.md rule 14). The registry hands them to the session, which holds the recovery
//! folder ([`Session::recovered_strokes`], [`Session::restore_stroke`],
//! [`Session::discard_stroke`]); their `run` is never called.
//!
//! A restore commits as the stroke it restores (the transaction, and for a whole `brush.stroke`
//! request the request, it was sealed as), so its outcome is that stroke's. Restoring or
//! discarding a stroke that is not offered (never caught, or already restored or discarded) is
//! refused with the reason, and changes nothing.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use fantasymapcraft_base::TxId;
use fantasymapcraft_format::RecoveryTarget;

use super::english;
use crate::error::ToolError;
use crate::registry::Admission;
use crate::session::Session;
use crate::tool::{Area, Effects, ModeSet, NoParams, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, ReadWriteSet, Tx};

pub const RECOVERED: &str = "brush.recovered";
pub const RESTORE: &str = "brush.restore";
pub const DISCARD: &str = "brush.discard";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: RECOVERED,
        title: "Recovered strokes",
        summary: "Lists the strokes that were drawn but not saved when the editor stopped, in the order they were drawn: each with its tx, brush, sample count, the object it paints (none for a new one), and whether it can be restored, or why not. Restore one with brush.restore or drop it with brush.discard.",
        beginner: "See the strokes a crash caught.",
        area: Area::Brush,
        modes: ModeSet::ALL,
        effects: Effects::READ_ONLY,
        params: Params::of::<NoParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::none,
        run: through_session,
    },
    ToolSpec {
        id: RESTORE,
        title: "Restore stroke",
        summary: "Restores a stroke brush.recovered lists, by its tx: painted as it was drawn, with its own seed, so the map is the one it would have been without the crash. It commits as the stroke it restores; one already restored or discarded is refused.",
        beginner: "Bring back a stroke a crash caught.",
        area: Area::Brush,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<StrokeTx>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::writes_map,
        run: through_session,
    },
    ToolSpec {
        id: DISCARD,
        title: "Discard stroke",
        summary: "Discards a stroke brush.recovered lists, by its tx: it is never offered again and cannot be brought back. The map does not change. With \"saved\": false in the answer, that is still being written to disk: a crash before it is written may offer the stroke again.",
        beginner: "Drop a stroke a crash caught.",
        area: Area::Brush,
        modes: ModeSet::ALL,
        effects: Effects::EDITS.union(Effects::DESTRUCTIVE),
        params: Params::of::<StrokeTx>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::none,
        run: through_session,
    },
];

/// `brush.restore`'s and `brush.discard`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StrokeTx {
    /// The recovered stroke, by the `tx` brush.recovered lists it with.
    pub tx: u64,
}

impl ParamType for StrokeTx {
    fn check(&self) -> Result<(), ToolError> {
        if self.tx == 0 {
            return Err(crate::invalid!("tx", "must be a transaction id, which is never 0"));
        }
        Ok(())
    }
}

/// Never called: these run through the session's recovery folder.
fn through_session(_: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    Err(ToolError::internal("Recovered strokes are listed, restored and discarded through the session."))
}

/// Runs `spec` on `session` if it is one of these (its parameters already checked): the list and
/// a discard are done at once; a restore is admitted, pending, as the stroke it restores.
pub(crate) fn admit(session: &mut Session, spec: &ToolSpec, params: &Value, authority: &Authority) -> Option<Result<Admission, ToolError>> {
    let done = |value: Value| Admission::Done(Box::new(Outcome { value, image: None, notices: Vec::new(), status: spec.status }));
    let tx = || parse_params::<StrokeTx>(params).and_then(|p| TxId::new(p.tx).ok_or(crate::invalid!("tx", "must be a transaction id, which is never 0")));
    Some(match spec.id {
        RECOVERED => Ok(done(json!({ "strokes": listed(session) }))),
        RESTORE => tx().and_then(|tx| session.restore_stroke(tx, authority)).map(|admitted| Admission::Pending { admitted, spec: spec.id }),
        DISCARD => tx().and_then(|tx| {
            let mut value = json!({ "tx": tx.get(), "discarded": true });
            // Said as an undo says it: waiting for the disk, refused by nobody.
            if !session.discard_stroke(tx)? {
                value["saved"] = json!(false);
            }
            Ok(done(value))
        }),
        _ => return None,
    })
}

/// The offered strokes as JSON, in the order they were drawn.
fn listed(session: &Session) -> Vec<Value> {
    session
        .recovered_strokes()
        .into_iter()
        .map(|s| {
            let envelope = s.envelope.as_ref();
            json!({
                "tx": s.tx.get(),
                "brush": envelope.map(|e| json!({ "id": e.brush.id.as_str(), "version": e.brush.version })),
                "samples": envelope.map(|e| e.samples.len()),
                "object": envelope.and_then(|e| match e.target {
                    RecoveryTarget::Object(id) | RecoveryTarget::Through(id) | RecoveryTarget::Within(id) => Some(id.raw()),
                    RecoveryTarget::New { .. } => None,
                }),
                "invocation": envelope.and_then(|e| e.invocation.as_ref()).map(|i| i.as_str()),
                "restorable": s.mismatch.is_none(),
                "reason": s.mismatch.as_ref().map(english),
            })
        })
        .collect()
}
