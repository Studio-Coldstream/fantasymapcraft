//! FantasyMapCraft `engine` (layer 7): the one engine the desktop app, the CLI and MCP drive
//! (architecture §0 point 1, §3).
//!
//! - [`tool`]: [`ToolSpec`], the command spec of §3.1, with its [`Effects`], [`ModeSet`], [`Area`],
//!   [`Status`], [`ParamLimits`] and [`Params`] (the schema and checks of one parameter type);
//! - [`registry`]: the [`Registry`], one line per area, checked at registration, in id order,
//!   found by id or CLI name, described for every interface, and invoked with parameters bounded
//!   (length, nesting) before they are parsed and checked before `run`;
//! - [`schema`]: validation of parameters against the schema a spec advertises, before serde
//!   reads them (registration refuses a schema with a keyword it does not enforce);
//! - [`session`]: the [`Session`] and its transaction sequencer (§3.2, §3.6): `TxId`s in
//!   admission order, speculative views, tagged results, read/write sets, `Committing` with its
//!   `CommandId` and re-keyed ids, rebase on withdrawal and failure, pins for jobs;
//! - [`tx`]: what a command runs against: [`Tx`], [`Authority`], [`ReadWriteSet`] in semantic
//!   [`Keys`], [`TxState`] and [`Tag`];
//! - [`ledger`]: the session's invocation ledger (retries apply nothing twice), backed by the
//!   journal's durable ledger when the map has a recovery folder;
//! - durability ([`Session::attach`], [`Session::recover`], [`Session::save_to`],
//!   [`Session::close`], [`Session::resolve`]): every commit written and synced in the map's
//!   recovery folder through `journal`, as `format` 0 patches, before it is reported; checkpoints
//!   as bundles; recovery with its report; saves to the user's file; the close barrier;
//!   the folder's lock (one writer per map);
//! - [`history`]: the committed steps undo and redo move between, as snapshots that share
//!   structure, with their names and origins;
//! - [`memory`]: the working-memory ledger, measured by retained ownership, which drops history
//!   steps (announced) to keep within its limits;
//! - [`stroke`]: strokes as transactions (engine PR 5): [`StrokeSession`] (`begin`, `push`, `seal`,
//!   `cancel`), the ribbon in linked parts, the per-stroke sample limit, and the
//!   [`StrokeEvaluator`] behind which the stored result is computed;
//! - [`schedule`]: the bounded scheduler (P1-8): the open land stroke's tail, sealed strokes'
//!   stored results and the derived looks (land edges, water lines, mark ink) as tagged jobs on
//!   the host's workers, merged in order; the overload ladder and its trace;
//! - [`dependents`]: what re-arranges itself when what it reads changes (R5 AD1a), run once as
//!   an edit commits, in its undo step, within the edit's ids, work and size;
//! - [`tools`]: the first commands (roadmap §10.1 P0c) and `brush.stroke`;
//! - [`looks`]: the flat development looks the CLI and MCP draw with until packs are loaded;
//! - errors: [`ToolError`] and [`Refusal`] for invocations, [`RegistryError`] for registration,
//!   each with its `base::Explain` message.
//!
//! **Status: engine PR 4 of 4** (roadmap §10.1 P0c), and the CLI and MCP PR: the registry, the
//! specs, the transaction sequencer, history, the memory ledger and durability. Queries
//! (`map.describe`, `render.preview`) read the newest view. The P0c edits (`map.new`, `layer.*`,
//! `paper.set`, `land.fill_polygon`) and `history.undo` and `history.redo` are transactions that
//! commit as patches: durable in the map's recovery folder before they are reported
//! (`"saved": true`) once the session has one, in memory only otherwise (`"saved": false`, with a
//! notice). The exports (`export.png`, `export.svg`, `export.pdf`, `export.glb`) are jobs on the pinned committed map that
//! write through the caller's file authority ([`Authority::with_files`]), atomically. `settings.set`
//! changes the app's settings ([`settings`]), which the registry holds. Interactive tools are not here yet.
//!
//! **Engine PR 5** (P1 PR 7): strokes as transactions. `brush.stroke` and [`StrokeSession`] paint
//! mark groups with the development brushes: open at pen-down, sealed at pen-up, committed in
//! admission order as one undo step. No stroke
//! durability yet (D44): sealed strokes commit through the ordinary path; an open one is cancelled
//! by a close or a save (until P1b-D1, which journals sealed strokes: [`crate::stroke`]). P1-C2 adds the revision of a stroke's wet input
//! ([`StrokeOutput::revision`]) and the tag of a worker's rough tail ([`TailTag`]): the interface
//! the region scheduler (P1-8) is built on.
//!
//! **Engine PR 6** (P1 PR 8): the full evaluators and the scheduler. `brush.stroke` is `Ready`
//! for the three development brushes: marks with their dry body checked, land through the region
//! stack (its rough edge and water line derived); sealed strokes' stored results, the open land
//! stroke's worker tail and the derived looks run on the host's workers by priority, tagged per
//! object and revision, merged in order ([`schedule`]); previews and exports draw marks, land
//! edges and water lines.
//!
//! **P1b-T4** (from the card's Status): `src/tools/settle.rs` and `src/stroke/settle.rs`
//! (`painted.settle`, a deep job); a commit that takes a stack to 4,096 entries admits its settle
//! (`src/session/commit.rs`), and past it strokes are refused (`stroke::STACK_FULL`); results warn
//! from 256 entries (`settle_advice`).
//!
//! **R5 V3b**: `map.set_title` names the map, trimmed and never empty, and journals the result as
//! `format`'s `MapTitle`, which writes only [`Key::Title`]: a pending edit that does not read the
//! title is not rebased, and no dependent wakes for it. Undo and redo put back any stored title
//! exactly (`format::diff`).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod agent;
pub mod dependents;
pub mod destination;
mod error;
pub mod history;
pub mod ledger;
pub mod looks;
pub mod memory;
pub mod registry;
mod rekey;
pub mod schema;
pub mod session;
pub mod settings;
pub mod stroke;
pub mod tool;
pub mod tools;
pub mod tx;

pub use agent::{AgentCall, AgentClient};
pub use dependents::{DEPENDENT_IDS, Dependents};
pub use error::{MAX_ECHO, Refusal, RegistryError, ToolError};
pub use history::{Direction, DropReason, Dropped, History, Moved, Origin, Step};
pub use ledger::InvocationStatus;
pub use memory::{Accounts, MemoryLimits, MemoryReport};
pub use registry::{Admission, Call, Registry};
pub use session::schedule;
pub use session::schedule::{
    BatchToken, Class, Drawing, FinalRefused, FinalState, FinalUnmade, LOOK_LOST, LOST_LIMIT, Lane, LaneCounts, LookAtTake, LookState, ObjectLook, Overload,
    PinsView, UnmadeRecord, UnmadeWhy, WORK_LOST, WaterLeftOut, WorkBatch, WorkBudget, WorkDone, WorkReport, WorkTrace, jobs_run_here,
};
pub use session::{
    Admitted, AttachReport, Closed, Committed, Computed, DEFERRED_JOB_ALLOWANCE, DiskDone, DiskWrite, DurableOptions, EDIT_HEADER, EDIT_LIMIT, EditCost,
    HostWatch, HostWork, InFile, KEEP_MS, KEPT_NAME, LOCK_NAME, LeftMap, LeftNote, LookMismatch, Pin, Pinned, PreparedJob, Publication, Readied, Recovered,
    RecoveredStroke, Recovery, Reservation, SAVE_OF_ANOTHER_MAP, SaveSnapshot, SaveState, Saved, Session, Settled, TakeWrite, Taken, Unconfirmed, Written,
    folder_is_spent,
};
#[doc(hidden)]
pub use session::{Loaded, NotOffered, Phase, PhaseWatch};
pub use stroke::{
    BrushEvaluator, EditProgress, EntryContext, EntryEdit, EntryEdited, Painting, SealedStroke, SettleReport, StackSettled, StrokeContext, StrokeEvaluator,
    StrokeEvent, StrokeOutput, StrokeSession, StrokeStart, StrokeTail, StrokeTarget, TailTag, apply_entry, brush_recipe, edit_entry, edit_entry_in, entry_body,
    entry_key, settle_stack,
};
pub use tool::{
    Area, Caller, Effects, MAX_PARAM_BYTES, MAX_PARAM_DEPTH, ModeSet, NoParams, Outcome, ParamLimits, ParamType, Params, RunFn, Status, ToolSpec, parse_params,
    schema_of,
};
pub use tx::{AgentRequest, Authority, JobMemory, Key, Keys, NO_ROOM, ReadWriteSet, Tag, Tx, TxState};

mod fonts;
