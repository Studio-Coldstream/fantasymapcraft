//! `history.undo`, `history.redo` and, over several steps at once, `history.undo_to` and
//! `history.redo_to`: transactions of the session's history ([`crate::history`]).
//! The registry hands them to the session, which knows the steps; their `run` is never called.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::error::ToolError;
use crate::history::Direction;
use crate::tool::{Area, Effects, ModeSet, NoParams, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec};
use crate::tx::{Authority, ReadWriteSet, Tx};

/// Undo of a step and all after it.
pub const UNDO_TO: &str = "history.undo_to";
/// Redo of the undone steps up to one.
pub const REDO_TO: &str = "history.redo_to";

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "history.undo",
        title: "Undo",
        summary: "Takes back the newest edit: withdraws it while it is pending, or else undoes the newest step of the map's history.",
        beginner: "Take back the last change.",
        area: Area::History,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<NoParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::writes_map,
        run: through_history,
    },
    ToolSpec {
        id: "history.redo",
        title: "Redo",
        summary: "Redoes the last undone step of the map's history, when no edit is pending.",
        beginner: "Bring back the change you took back.",
        area: Area::History,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<NoParams>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::writes_map,
        run: through_history,
    },
    ToolSpec {
        id: UNDO_TO,
        title: "Undo back to",
        summary: "Undoes a step of the map's history and every step after it, as one change. Needs the step's command number, which every edit's result gives; refused while an edit is pending.",
        beginner: "Go back to how the map was before a change you pick.",
        area: Area::History,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<ToStep>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::writes_map,
        run: through_history,
    },
    ToolSpec {
        id: REDO_TO,
        title: "Redo up to",
        summary: "Redoes the undone steps up to and with one of them, as one change. Needs that step's command number; refused while an edit is pending.",
        beginner: "Bring back several changes you took back.",
        area: Area::History,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<ToStep>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: ReadWriteSet::writes_map,
        run: through_history,
    },
];

/// `history.undo_to`'s and `history.redo_to`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToStep {
    /// The step, by the `command` number its edit's result gave.
    pub command: u64,
}

impl ParamType for ToStep {}

/// Which way the command `id` moves through history, if it is one of these.
pub(crate) fn direction(id: &str) -> Option<Direction> {
    match id {
        "history.undo" | UNDO_TO => Some(Direction::Undo),
        "history.redo" | REDO_TO => Some(Direction::Redo),
        _ => None,
    }
}

/// Never called: undo and redo are staged by the session from its history.
fn through_history(_: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    Err(ToolError::internal("Undo and redo run through the session's history."))
}
