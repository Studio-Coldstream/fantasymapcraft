//! Why a file, a patch or checkpoint content was refused (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message, ObjectId};
use fantasymapcraft_doc::{DocError, PayloadKind};

use crate::uses::Needs;

/// The longest parser detail an error keeps, in bytes, so a hostile file cannot make an error
/// message large.
pub const MAX_DETAIL: usize = 256;

/// A refusal from `format`. Nothing is repaired, clamped or guessed without saying so.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum FormatError {
    /// There is nothing in the file: a program that claims a new file's name before it writes was stopped in between.
    Empty,
    /// The bytes are not a file our writer could have made: `what` says which
    /// rule they break. Standard ZIP tools can open our files, but we do not open theirs.
    NotAMap {
        what: &'static str,
    },
    /// As [`FormatError::NotAMap`], of a pack file ([`crate::fmpack`]).
    NotAPack {
        what: &'static str,
    },
    /// The file, an entry or all entries together are larger than their limit; nothing of it was
    /// parsed.
    TooLarge {
        what: &'static str,
        max: u64,
    },
    /// The file has more entries than its limit; no entry was read.
    TooManyEntries {
        max: u64,
    },
    /// An entry name that a map file does not have.
    UnknownEntry {
        entry: String,
    },
    /// A required entry is missing.
    MissingEntry {
        entry: &'static str,
    },
    /// An entry's checksum does not match its bytes.
    Checksum {
        entry: String,
    },
    /// Only a later program can read the file, which is of a later version or uses a feature this build does not know; it was
    /// left untouched.
    Newer {
        version: u32,
        /// The program that wrote it, or `?`.
        app_version: String,
        needs: Needs,
    },
    /// A format version this build does not read.
    UnknownVersion {
        version: u32,
    },
    /// A version in development is for development builds only: release builds neither read nor write it.
    Unstable,
    /// `meta.json` and `document.json` disagree about `field`.
    Inconsistent {
        field: &'static str,
    },
    /// An entry could not be read as its kind (bad syntax, a missing field, a refused value).
    Parse {
        entry: &'static str,
        detail: String,
    },
    /// A value given to the writer is outside its range (a limit, the app version).
    OutOfRange {
        field: &'static str,
    },
    /// A patch names an id the session's allocator has already passed, or the edit produced
    /// another id than the patch recorded: replaying it would not give the same map.
    IdMismatch {
        expected: ObjectId,
    },
    /// A patch that needs a map was applied without one, or a map-creating patch to an existing
    /// map.
    NoMap,
    MapExists,
    /// A chunk patch ([`crate::Patch::PaintedEdit`]) met another version of painted object `id`
    /// than the one it was made against: applying it would not give the same object. On replay,
    /// the journal does not follow from the map it is replayed on.
    BaseMismatch {
        id: ObjectId,
    },
    /// The patches between two versions cannot express a change to `what` (undo and redo,
    /// [`crate::revert`]).
    NoPatch {
        what: &'static str,
    },
    /// The document refused the edit or the map.
    Doc(DocError),
    /// Something has a place in `of`, the street, quarter or wall it is of, of a kind this build does not know, or is of what places nothing
    /// ([`crate::check_places`]).
    UnknownPlace {
        of: ObjectId,
        kind: PayloadKind,
    },
    /// A Battle map's wall plan is not one: `battle` refused it.
    Plan(fantasymapcraft_battle::BattleError),
    /// `pack` refused what a pack file holds.
    Pack(fantasymapcraft_pack::PackError),
}

impl FormatError {
    /// A parse error from `serde_json`, its detail cut to [`MAX_DETAIL`] bytes.
    pub(crate) fn parse(entry: &'static str, e: &serde_json::Error) -> Self {
        let mut detail = e.to_string();
        if detail.len() > MAX_DETAIL {
            let mut cut = MAX_DETAIL;
            while !detail.is_char_boundary(cut) {
                cut -= 1;
            }
            detail.truncate(cut);
        }
        FormatError::Parse { entry, detail }
    }
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn literal(s: &str) -> Arg {
    Arg::Literal(s.to_owned())
}

impl FormatError {
    /// What [`FormatError::Newer`] says of the map called `name`, as a sentence that another follows; `None` of any other refusal.
    pub fn newer(&self, name: &str) -> Option<Message> {
        let FormatError::Newer { version, app_version, needs } = self else { return None };
        let said = match (listed(needs), &needs.since) {
            (Some(names), Some(since)) => Message::new("“{name}” was made with a newer FantasyMapCraft ({since} or later; it uses {names}).")
                .with("since", literal(since))
                .with("names", literal(&names)),
            (Some(names), None) => Message::new("“{name}” was made with a newer FantasyMapCraft (it uses {names}).").with("names", literal(&names)),
            (None, Some(since)) => Message::new("“{name}” was made with a newer FantasyMapCraft ({since} or later).").with("since", literal(since)),
            (None, None) => Message::new("“{name}” was made with a newer FantasyMapCraft ({app}, map version {version}).")
                .with("app", literal(app_version))
                .with("version", i64::from(*version)),
        };
        Some(said.with("name", literal(name)))
    }
}

/// What a refusal calls the features a file needs, as they stand in a sentence; `None` when it names none.
pub(crate) fn listed(needs: &Needs) -> Option<String> {
    let in_a_sentence = |name: &String| {
        let mut letters = name.chars();
        match (letters.next(), letters.clone().next()) {
            // Not an abbreviation.
            (Some(first), Some(second)) if second.is_lowercase() => first.to_lowercase().chain(letters).collect(),
            _ => name.clone(),
        }
    };
    let mut said = needs.names.iter().map(in_a_sentence).collect::<Vec<String>>().join(", ");
    if needs.more {
        said.push_str(", …");
    }
    (!said.is_empty()).then_some(said)
}

impl Explain for FormatError {
    fn message(&self) -> Message {
        use FormatError as E;
        match self {
            E::Empty => Message::new("The file is empty: there is no map in it. Try another copy of it."),
            E::NotAMap { what } => Message::new("This is not a FantasyMapCraft map, or it is damaged: {what}.").with("what", literal(what)),
            E::NotAPack { what } => Message::new("This is not a FantasyMapCraft package, or it is damaged: {what}.").with("what", literal(what)),
            E::Pack(e) => e.message(),
            E::TooLarge { what, max } => {
                Message::new("The {what} is larger than {max} bytes; nothing of it was read.").with("what", literal(what)).with("max", count(*max))
            }
            E::TooManyEntries { max } => Message::new("The file has more than {max} entries; nothing of it was read.").with("max", count(*max)),
            E::UnknownEntry { entry } => Message::new("The file has an entry {entry} that this format does not have.").with("entry", literal(entry)),
            E::MissingEntry { entry } => Message::new("The file has no {entry}.").with("entry", literal(entry)),
            E::Checksum { entry } => Message::new("The entry {entry} is damaged: its checksum does not match.").with("entry", literal(entry)),
            E::Newer { version, app_version, needs } => match (listed(needs), &needs.since) {
                (Some(names), Some(since)) => Message::new(
                    "This map was made with a newer FantasyMapCraft ({since} or later; it uses {names}). Update the program to open it. The file has not been changed.",
                )
                .with("since", literal(since))
                .with("names", literal(&names)),
                (Some(names), None) => Message::new(
                    "This map was made with a newer FantasyMapCraft (it uses {names}). Update the program to open it. The file has not been changed.",
                )
                .with("names", literal(&names)),
                (None, Some(since)) => Message::new(
                    "This map was made with a newer FantasyMapCraft ({since} or later). Update the program to open it. The file has not been changed.",
                )
                .with("since", literal(since)),
                (None, None) => Message::new(
                    "This map was made with a newer FantasyMapCraft ({app}, map version {version}). Update the program to open it. The file has not been changed.",
                )
                .with("app", literal(app_version))
                .with("version", i64::from(*version)),
            },
            E::UnknownVersion { version } => {
                Message::new("This file is in format version {version}, which this build does not read.").with("version", i64::from(*version))
            }
            E::Unstable => Message::new("This map was saved by a trial version from before 0.2.0, whose map files were drafts. This version cannot open it. The file has not been changed."),
            E::NoPatch { what } => {
                Message::new("This step cannot be undone or redone: no patch can express its change to {what} yet.").with("what", literal(what))
            }
            E::Inconsistent { field } => Message::new("The file's summary and its document disagree about {field}.").with("field", literal(field)),
            E::Parse { entry, detail } => {
                Message::new("The entry {entry} could not be read: {detail}").with("entry", literal(entry)).with("detail", literal(detail))
            }
            E::OutOfRange { field } => Message::new("The value {field} is outside its allowed range.").with("field", literal(field)),
            E::IdMismatch { expected } => {
                Message::new("The journal edit expected the id {id}, which this session can no longer give.").with("id", literal(&expected.to_string()))
            }
            E::NoMap => Message::new("The journal edit needs a map, and there is none yet."),
            E::MapExists => Message::new("The journal edit creates a map, and there is one already."),
            E::BaseMismatch { id } => {
                Message::new("The journal edit changes object {id} as it was in another version: the journal does not follow from the map it is replayed on.")
                    .with("id", literal(&id.to_string()))
            }
            E::UnknownPlace { of, kind } => match kind {
                PayloadKind::Wall => Message::new("A tower or gate of the town wall {id} has a place there that this program does not know, so the map is not opened."),
                PayloadKind::Quarter => Message::new("A house or tree of the quarter {id} has a place there that this program does not know, so the map is not opened."),
                PayloadKind::Line => Message::new("A house of the street or line {id} has a place there that this program does not know, so the map is not opened."),
                _ => Message::new("Something belongs to {id}, which places nothing that this program knows, so the map is not opened."),
            }
            .with("id", literal(&of.to_string())),
            E::Doc(e) => e.message(),
            E::Plan(e) => e.message(),
        }
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for FormatError {}

impl From<DocError> for FormatError {
    fn from(e: DocError) -> Self {
        FormatError::Doc(e)
    }
}
