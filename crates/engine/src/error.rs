//! Why a command was refused or failed, and why a spec was not registered; each with its
//! `base::Explain` message.

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_doc::MapKind;

use crate::tool::Status;

/// The longest detail or name an error repeats back, in bytes; longer ones are cut with "…".
pub const MAX_ECHO: usize = 200;

/// `s` cut to at most [`MAX_ECHO`] bytes at a character boundary.
pub(crate) fn echo(s: &str) -> String {
    if s.len() <= MAX_ECHO {
        return s.to_owned();
    }
    let mut end = MAX_ECHO;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", s.get(..end).unwrap_or_default())
}

/// Why a command did not run, or failed.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ToolError {
    /// No command has this id or CLI name (cut to [`MAX_ECHO`]).
    UnknownTool {
        name: String,
    },
    /// The parameters are longer than the command accepts.
    TooLarge {
        max_bytes: u32,
    },
    /// The parameters nest arrays and objects deeper than the command accepts.
    TooDeep {
        max_depth: u8,
    },
    /// The parameter text is not JSON.
    BadJson {
        detail: String,
    },
    /// The parameters do not fit the command's schema or checks.
    BadParams {
        /// The complete translatable diagnostic; `Explain` returns it without a wrapper.
        detail: Message,
    },
    /// The command needs an open map and there is none.
    NoMap,
    /// The command needs the map's look, and it is not loaded.
    NoLook,
    /// The command does not work on maps of this kind.
    WrongMode {
        tool: &'static str,
        kind: MapKind,
    },
    /// The command reads or writes files and its caller has no file authority.
    NoFileAccess {
        tool: &'static str,
    },
    /// The command is registered but cannot do this yet; `what` says why (its partial status).
    NotYet {
        tool: &'static str,
        what: &'static str,
    },
    Cancelled,
    /// `map.new` while a map is open: a session holds one map.
    MapOpen,
    /// Something the job or preview read was changed by a commit since it was pinned (§3.6).
    BaseChanged,
    /// A preview token this session does not keep: made by another session, dropped as one of
    /// more than its last `max` previews, or damaged.
    UnknownPreview {
        max: u32,
    },
    /// The invocation id was used before with other parameters (cut to [`MAX_ECHO`]).
    InvocationReused {
        invocation: String,
    },
    /// Too many transactions are pending.
    Busy {
        max: u32,
    },
    /// Too many failures are waiting to be reported: settle the session first.
    Unreported {
        max: u32,
    },
    /// The invocation ledger is full of pending invocations: a new named one waits for them.
    LedgerFull {
        max: u32,
    },
    /// The invocation was withdrawn before it committed; a retry with the same id says so again.
    Withdrawn {
        tx: u64,
    },
    /// The transaction is not pending (it settled, or never existed), or cannot be withdrawn.
    NotPending {
        tx: u64,
    },
    /// The transaction was admitted but has not committed: not success (§3.2).
    StillPending {
        tx: u64,
    },
    /// Undo with no pending transaction and no step to undo.
    NothingToUndo,
    /// Redo with no step to redo.
    NothingToRedo,
    /// Redo while edits are pending: the next one to commit clears redo.
    RedoWaits,
    /// Not now: the journal's write is out, or what must be written first, or computed on the
    /// host's lanes, still waits ([`crate::Session::set_writes_apart`]). Never a request's final
    /// answer.
    StillSaving,
    /// Not now: other packs while an edit is open, waits or is being saved ([`crate::Session::set_packs`]). Never a request's final
    /// answer.
    EditsPending,
    /// A stroke while the strokes that wait for the disk leave no room for another
    /// ([`crate::session::MAX_BACKLOG`]).
    DiskBehind,
    /// Undo while a stroke is being drawn (§3.3).
    StrokeOpen,
    /// A job needing `needed` bytes would take the session's working memory past its budget
    /// (§3.3).
    OverBudget {
        needed: u64,
        budget: u64,
    },
    /// The session's memory could not be measured within its limit, so a job's fit within the
    /// budget is unknown and the job is refused (§3.3).
    MemoryUnknown,
    /// Not saved: the recovery folder's journal could not write, or is fenced after a disk error
    /// (§3.2); `detail` is its own words, in English (cut to [`MAX_ECHO`]). The map is read-only
    /// until [`crate::Session::resolve`] succeeds.
    NotSaved {
        detail: String,
    },
    /// Transaction `tx`'s journal write failed and whether it is saved is unknown (§3.2
    /// `InDoubt`); `detail` is the journal's words (cut to [`MAX_ECHO`]).
    InDoubt {
        tx: u64,
        detail: String,
    },
    /// Another session or process holds the map's recovery folder (§6.3: one writer per map).
    Locked,
    /// The map is closing: no new edits are admitted.
    Closing,
    /// The recovery folder cannot be used as asked (`detail` in English, cut to [`MAX_ECHO`]):
    /// it holds no map, or one of another version, is damaged, or the session has one already.
    RecoveryFolder {
        detail: String,
    },
    /// A file the command was given could not be opened, read or written: refused by the
    /// caller's file authority, or failed in the system. `detail` is the refusal's own message
    /// (`IoRefusal`'s `Explain`: a sentence keyed by its kind, the system's words and the path a
    /// literal cut to [`MAX_ECHO`]).
    File {
        detail: Message,
    },
    /// Not a refusal: others changed a map's file while it was being saved, and what is in it now, and what beside it, is not
    /// what it would be after a save or a refusal ([`fantasymapcraft_base::io::Doubt`], whose sentence `detail` is).
    FileInDoubt {
        detail: Message,
    },
    /// A lower layer refused or failed, in its own words.
    Failed(Message),
}

impl ToolError {
    /// A raw parameter diagnostic, echoed literally (in particular, serde errors).
    pub fn bad_params(detail: &str) -> ToolError {
        // Serde owns its error text; it is not ours to translate. Raw diagnostics stay literal.
        ToolError::BadParams { detail: Message::new("The parameters do not fit this command: {detail}").with("detail", Arg::Literal(echo(detail))) }
    }

    /// Builds a parameter message from the complete static key supplied by [`crate::invalid!`].
    #[doc(hidden)]
    pub fn invalid_message(field: &'static str, key: &'static str) -> ToolError {
        ToolError::BadParams { detail: Message::new(key).with("field", Arg::Literal(field.to_owned())) }
    }

    /// A failure of the engine's own bookkeeping, in English (a translation key).
    pub(crate) fn internal(what: &'static str) -> ToolError {
        ToolError::Failed(Message::new(what))
    }

    /// A file refusal, in its own words: its kind translated, its detail literal (#540).
    pub fn file(e: &fantasymapcraft_base::io::IoRefusal) -> ToolError {
        if let Some(doubt) = e.doubt() {
            return ToolError::FileInDoubt { detail: doubt.message() };
        }
        ToolError::File { detail: fantasymapcraft_base::io::IoRefusal::new(e.kind(), echo(e.detail())).message() }
    }

    /// The `status` an answer to a program gives this error.
    pub fn status(&self) -> &'static str {
        if matches!(self, ToolError::FileInDoubt { .. }) { "in_doubt" } else { "refused" }
    }

    /// A lower layer's refusal, in its own words.
    pub fn from_explain(e: &dyn Explain) -> ToolError {
        ToolError::Failed(e.message())
    }
}

impl Explain for ToolError {
    fn message(&self) -> Message {
        let literal = |s: &str| Arg::Literal(s.to_owned());
        match self {
            ToolError::UnknownTool { name } => Message::new("There is no command called {name}.").with("name", literal(name)),
            ToolError::TooLarge { max_bytes } => {
                Message::new("The parameters are too long: this command takes at most {max} bytes.").with("max", i64::from(*max_bytes))
            }
            ToolError::TooDeep { max_depth } => {
                Message::new("The parameters are nested too deeply: this command takes at most {max} levels.").with("max", i64::from(*max_depth))
            }
            ToolError::BadJson { detail } => Message::new("The parameters are not valid JSON: {detail}").with("detail", literal(detail)),
            ToolError::BadParams { detail } => detail.clone(),
            ToolError::NoMap => Message::new("No map is open."),
            ToolError::NoLook => Message::new("The map's look is not loaded, so the map cannot be drawn."),
            ToolError::WrongMode { tool, kind } => {
                Message::new("{tool} does not work on {kind} maps.").with("tool", literal(tool)).with("kind", Arg::Text(kind.english().to_owned()))
            }
            ToolError::NoFileAccess { tool } => Message::new("{tool} needs access to files, which this caller has not been given.").with("tool", literal(tool)),
            ToolError::NotYet { tool, what } => {
                Message::new("{tool} is not finished. {what}").with("tool", literal(tool)).with("what", Arg::Text(Message::new(what).english()))
            }
            ToolError::Cancelled => Message::new("The command was cancelled."),
            ToolError::MapOpen => Message::new("A map is already open in this session; a new map needs a session of its own."),
            ToolError::BaseChanged => Message::new("The map changed under this result since it was made; make it again."),
            ToolError::UnknownPreview { max } => Message::new(
                "This preview token is not one of this session's last {max} previews: it is from another session, older, or damaged. Preview the stroke again.",
            )
            .with("max", i64::from(*max)),
            ToolError::InvocationReused { invocation } => {
                Message::new("The request id {id} was already used with other parameters.").with("id", literal(invocation))
            }
            ToolError::Busy { max } => Message::new("Too many edits are waiting: at most {max} can be pending.").with("max", i64::from(*max)),
            ToolError::Unreported { max } => Message::new(
                "Edits that failed while waiting have not been reported yet (at most {max} can wait with pending edits): settle pending failures first.",
            )
            .with("max", i64::from(*max)),
            ToolError::LedgerFull { max } => {
                Message::new("Too many requests with ids are waiting: at most {max} can be tracked. Try again when some have finished.")
                    .with("max", i64::from(*max))
            }
            ToolError::Withdrawn { tx } => {
                Message::new("This request was withdrawn as transaction {tx} before it was committed. Send it with a new request id to try again.")
                    .with("tx", literal(&format!("t{tx}")))
            }
            ToolError::NotPending { tx } => Message::new("Transaction {tx} is not pending, so it cannot be withdrawn.").with("tx", literal(&format!("t{tx}"))),
            ToolError::StillPending { tx } => Message::new("Transaction {tx} was accepted but is not committed yet.").with("tx", literal(&format!("t{tx}"))),
            ToolError::NothingToUndo => Message::new("There is nothing to undo."),
            ToolError::NothingToRedo => Message::new("There is nothing to redo."),
            ToolError::RedoWaits => Message::new("Redo is not available while edits are waiting to be committed."),
            ToolError::StillSaving => Message::new("Your last edits are still being saved. Try again in a moment."),
            ToolError::EditsPending => Message::new("Symbol packages change only between edits, and one is still under way. Try again in a moment."),
            ToolError::DiskBehind => Message::new("The disk is not keeping up: too many strokes wait to be saved. Draw on once some of them are."),
            ToolError::StrokeOpen => Message::new("Undo is not available while a stroke is being drawn."),
            ToolError::OverBudget { needed, budget } => Message::new(
                "This job needs {needed} more bytes of memory than the map's budget of {budget} bytes leaves free. Ask for something smaller, or save the map and open it again, which frees its undo history.",
            )
            .with("needed", literal(&needed.to_string()))
            .with("budget", literal(&budget.to_string())),
            ToolError::MemoryUnknown => Message::new(
                "The map's memory use could not be measured within the measuring limit, so new jobs are refused until it can be. Undo history can be cleared by closing the map.",
            ),
            ToolError::NotSaved { detail } => {
                Message::new("Not saved: the disk reported an error ({detail}). The map is read-only until this is resolved.").with("detail", literal(detail))
            }
            ToolError::InDoubt { tx, detail } => Message::new(
                "Not saved: the disk reported an error while transaction {tx} was being saved ({detail}), so it is not known whether it was. The map is read-only until this is resolved.",
            )
            .with("tx", literal(&format!("t{tx}")))
            .with("detail", literal(detail)),
            ToolError::Locked => Message::new("Another window or process is editing this map. Open it read-only, or switch to that window."),
            ToolError::Closing => Message::new("The map is closing, so no new edits are accepted."),
            ToolError::RecoveryFolder { detail } => Message::new("The map's recovery folder cannot be used: {detail}").with("detail", literal(detail)),
            ToolError::File { detail } | ToolError::FileInDoubt { detail } => detail.clone(),
            ToolError::Failed(m) => m.clone(),
        }
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for ToolError {}

/// A command that did not succeed: why, and the command's status when the command exists, so a
/// partial command says so with every refusal too (AGENTS.md rule 15).
#[derive(Clone, PartialEq)]
pub struct Refusal {
    pub error: ToolError,
    /// `None` when no command was found.
    pub status: Option<Status>,
}

// Keep the rendered diagnostic readable in debug output alongside its translation structure.
impl fmt::Debug for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Refusal");
        debug.field("error", &self.error).field("status", &self.status);
        if let ToolError::BadParams { detail } = &self.error {
            debug.field("english", &detail.english());
        }
        debug.finish()
    }
}

impl Explain for Refusal {
    fn message(&self) -> Message {
        self.error.message()
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for Refusal {}

/// Why a spec was not registered. Registration of an area is all or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegistryError {
    /// The id is not `<area>.<action>` or `<area>.<object>.<action>` of lower-case words, or is
    /// longer than 64 bytes (cut to [`MAX_ECHO`]).
    BadId { id: String },
    /// The id's first word is not the area it is registered in.
    WrongArea { id: &'static str, area: &'static str },
    /// Another spec has this id.
    Duplicate { id: &'static str },
    /// Another spec has this CLI name.
    CliNameTaken { id: &'static str, cli_name: String },
    /// A title, summary or beginner text is empty or too long.
    BadText { id: &'static str, field: &'static str },
    /// The parameter limits are outside the ceilings.
    BadLimits { id: &'static str },
    /// The spec works in no mode.
    NoModes { id: &'static str },
    /// The parameter schema is not an object schema, or uses a keyword or format the validator
    /// does not enforce ([`crate::schema::supported`]).
    BadSchema { id: &'static str },
}

impl Explain for RegistryError {
    fn message(&self) -> Message {
        let literal = |s: &str| Arg::Literal(s.to_owned());
        match self {
            RegistryError::BadId { id } => {
                Message::new("{id} is not a valid command id: use lower-case words such as area.action, at most 64 characters.").with("id", literal(id))
            }
            RegistryError::WrongArea { id, area } => Message::new("The command {id} is registered in the area {area}, but its id does not start with it.")
                .with("id", literal(id))
                .with("area", literal(area)),
            RegistryError::Duplicate { id } => Message::new("Two commands have the id {id}.").with("id", literal(id)),
            RegistryError::CliNameTaken { id, cli_name } => {
                Message::new("The command {id} has the command-line name {name}, which another command already has.")
                    .with("id", literal(id))
                    .with("name", literal(cli_name))
            }
            RegistryError::BadText { id, field } => {
                Message::new("The command {id} has an empty or too long {field}.").with("id", literal(id)).with("field", literal(field))
            }
            RegistryError::BadLimits { id } => Message::new("The command {id} has parameter limits outside the allowed range.").with("id", literal(id)),
            RegistryError::NoModes { id } => Message::new("The command {id} works in no mode.").with("id", literal(id)),
            RegistryError::BadSchema { id } => {
                Message::new("The command {id} has a parameter schema that is not an object or that cannot be checked.").with("id", literal(id))
            }
        }
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for RegistryError {}

/// A parameter refusal with a literal rule, expanded into a complete static translation key.
/// Keeping the prefix here preserves existing English without nested messages or runtime keys.
#[macro_export]
macro_rules! invalid {
    ($field:expr, $rule:literal $(,)?) => {
        $crate::ToolError::invalid_message($field, concat!("The parameters do not fit this command: `{field}` ", $rule))
    };
}
