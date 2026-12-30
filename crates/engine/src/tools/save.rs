//! `map.save`: the committed map written to a map file the caller names, for a caller that has no window to save from (the
//! command line and an agent; AGENTS.md rule 14).
//!
//! It is the window's Save ([`crate::destination`], then [`Session::save_over`]): a whole bundle through the caller's file
//! authority, written beside the destination and put in its place, then marked in the recovery folder; a failed write leaves the old file. Edits still
//! pending are not in it, and it says so. The registry hands it to the session, which holds what the host gives it to write
//! with ([`Saving`]); its `run` is never called.
//!
//! **What it replaces.** A new name only while no file has it. A file already there only when it is as this session last wrote
//! it there, or when `replace` says so; and then only a map file this build reads, whose map no other window or session has
//! open. A picture, a map only a later program reads or anything else is left as it is. A map file that an older program reads
//! and could no longer read then is replaced only when `replace_older` says so too (D304).

use std::sync::Arc;

use fantasymapcraft_base::io::{Found, IoRefusal, Name, OwnedDir, PathRequest};
use fantasymapcraft_base::{Arg, Message, WallClock};
use fantasymapcraft_format::Stamp;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::export::check_out;
use super::map::SAVE;
use crate::destination::{May, Raise, Unclaimed, claim, replaceable};
use crate::error::ToolError;
use crate::session::{LOCK_NAME, NOT_SAVED, Session};
use crate::tool::{Outcome, ParamType, ToolSpec, parse_params};
use crate::tx::{Authority, Tx};

/// The app-private folder that belongs to a map id, whose lock says who has that map open.
pub type MapFolders = Arc<dyn Fn(&Name) -> Result<OwnedDir, IoRefusal> + Send + Sync>;

/// What a host gives a session so that `map.save` can write map files ([`Session::with_saving`]).
#[derive(Clone)]
pub struct Saving {
    /// The host's name and version, stored in the file.
    pub app: String,
    pub clock: Arc<dyn WallClock>,
    pub folders: MapFolders,
}

impl std::fmt::Debug for Saving {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Saving").field("app", &self.app).finish_non_exhaustive()
    }
}

/// `map.save`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveMap {
    /// The map file to write, usually ending in `.fmap`.
    pub out: String,
    /// Whether to write over a map file already there that this session did not write itself. Refused without it; a file that is
    /// not a map, or a map open elsewhere, is never replaced.
    #[serde(default)]
    pub replace: bool,
    /// Whether to write over a map file made with an older version of FantasyMapCraft, which can no longer open it then; it says
    /// `replace` too. Refused without it: name a new file to keep the older one.
    #[serde(default)]
    pub replace_older: bool,
}

impl ParamType for SaveMap {
    fn check(&self) -> Result<(), ToolError> {
        check_out(&self.out)
    }
}

/// Never called: it runs through the session.
pub(super) fn through_session(_: &mut Tx<'_>, _: &Authority, _: &Value) -> Result<Outcome, ToolError> {
    Err(ToolError::internal("A map is saved through its session."))
}

/// Runs `spec` on `session` if it is `map.save` (its parameters already checked).
pub(crate) fn admit(session: &mut Session, spec: &ToolSpec, params: &Value, authority: &Authority) -> Option<Result<Outcome, ToolError>> {
    (spec.id == SAVE).then(|| save(session, params, authority))
}

fn save(session: &mut Session, params: &Value, authority: &Authority) -> Result<Outcome, ToolError> {
    let p = parse_params::<SaveMap>(params)?;
    let id = session.map().ok_or(ToolError::NoMap)?.meta().id;
    let saving = session.saves_with().cloned().ok_or_else(|| ToolError::Failed(Message::new("This program does not write map files by command.")))?;
    let files = authority.files(SAVE)?;
    let request = PathRequest::new(&p.out).map_err(|e| ToolError::file(&e))?;
    let target = files.replace_target(&request).map_err(|e| ToolError::file(&e))?;
    let now = saving.clock.unix_ms();
    let stamp = Stamp::new(saving.app.as_str(), now, now).map_err(|e| ToolError::from_explain(&e))?;
    let known = session.written_at(&p.out);
    let may = if p.replace || p.replace_older { May::Any } else { known.map_or(May::New, |_| May::Known) };
    let lock = |id: &Name| (saving.folders)(id)?.dir().try_lock(&Name::new(LOCK_NAME)?);
    let to = session.file_format().ok_or(ToolError::NoMap)?;
    let claim_with = |agreed| claim(&target, may, known, session.holds(), Some(&lock), Raise { to: &to, agreed });
    let claim = match claim_with(None) {
        // The very file that was looked at, and no other.
        Err(Unclaimed::Older(there)) if p.replace_older => claim_with(Some(there)),
        // Not to be written over at all, or not without more than `replace`: said at once.
        Err(Unclaimed::Taken) => Err(match replaceable(&target, Raise { to: &to, agreed: None }) {
            Err(why @ (Unclaimed::Newer(_) | Unclaimed::Older(_))) => why,
            _ => Unclaimed::Taken,
        }),
        claimed => claimed,
    }
    .map_err(|why| refused(why, &p.out, known.is_some()))?;
    let saved = session.save_over(&target, &stamp, claim.found());
    if saved.is_err()
        && let Ok(Found::File(there)) = target.find()
        && session.writes_in_doubt().contains(&there)
    {
        // Written, though the disk did not confirm it: it is this session's all the same.
        session.remember_written(&p.out, (id, there));
    }
    let saved = saved?;
    session.remember_written(&p.out, (id, saved.digest));
    let mut notices: Vec<Message> = saved.notices.into_iter().filter(|n| n.english() != NOT_SAVED).collect();
    if saved.pending > 0 {
        notices.push(Message::plural(
            "{n} edit still waits to be done and is not in the file.",
            "{n} edits still wait to be done and are not in the file.",
            saved.pending as u64,
        ));
    }
    let value = json!({ "out": p.out, "map": id.to_string(), "replaced": claim.found() != Found::Nothing });
    Ok(Outcome { notices, ..Outcome::value(value) })
}

/// The file as the caller named it, to be told.
fn told(out: &str) -> Arg {
    Arg::Text(out.to_owned())
}

/// Why `out` is not written over; `ours`: this session wrote it before.
fn refused(why: Unclaimed, out: &str, ours: bool) -> ToolError {
    let text = match why {
        Unclaimed::File(e) => return ToolError::file(&e),
        Unclaimed::Taken | Unclaimed::NotAsKnown(_) if ours => {
            Message::new("{out} was changed since this session wrote it, by another program or computer: give `replace` to write over it, or another name.")
                .with("out", told(out))
        }
        Unclaimed::Taken | Unclaimed::NotAsKnown(_) => {
            Message::new("{out} is already there and is not as this session wrote it: give `replace` to write over it, or another name.").with("out", told(out))
        }
        Unclaimed::NotAMap => Message::new("{out} is not a map file this version can read, so it is left as it is: give another name.").with("out", told(out)),
        Unclaimed::Newer(newer) => Message::new("{out} is left as it is: give another name. {why}").with("out", told(out)).with("why", newer.english()),
        Unclaimed::Older(_) => Message::new(
            "Older versions of FantasyMapCraft can open {out}, and could no longer once it is written over, so it is left as it is: name a new file and it stays, or give `replace_older` to write over it.",
        )
        .with("out", told(out)),
        Unclaimed::Open => Message::new("The map in {out} is open in another FantasyMapCraft window or program: give another name.").with("out", told(out)),
        Unclaimed::NoLocks => Message::new("Whether the map in {out} is open elsewhere cannot be told here: give another name.").with("out", told(out)),
        Unclaimed::Lock(e) => Message::new("Whether the map in {out} is open elsewhere could not be checked ({why}): give another name.")
            .with("out", told(out))
            .with("why", Arg::Literal(e.detail().to_owned())),
        Unclaimed::Changed => Message::new("{out} changed while it was being saved to: try again.").with("out", told(out)),
    };
    ToolError::Failed(text)
}
