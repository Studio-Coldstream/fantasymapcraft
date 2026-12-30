//! A clean close, and the file that is to hold the map after it: gone, changed or not to be read, the recovery folder has the only
//! copy there is, which a close is not to take away.
//!
//! **At a close, a quit and whatever replaces the map** the file is read once more, on a thread of its own: its length and time tell
//! nothing here, as another program may keep both. The frame waits for that a moment ([`LOOK_WAIT`]).
//!
//! - *It holds the map*: the recovery folder is cleared as ever.
//! - *It is gone, or holds something else*: the close asks, with Save as first. Closed without saving, the map goes for good, so
//!   what somebody deleted on purpose is asked about once and never offered again.
//! - *It is about to be opened under another name*: it was renamed. Nothing is closed for that: once the file is read to be opened, and it is
//!   the map, the open map goes by that name. What is read then decides, not what the close read; holding something else, it is another
//!   file, and the close asks.
//! - *It cannot be read, or its folder is not there, or no answer comes*, as on a drive that is away: nothing is asked. The map stays
//!   in its recovery folder with a note of its file ([`Session::close_keeping`]), which is said. Without a recovery folder
//!   there is nothing to keep it in, so that is asked as well.
//!
//! **At the next start** the files of such maps are looked at beside the frames, each on a thread of its own: a map whose file holds it goes
//! without a word, the others are offered as each is known, with what is wrong with their file, and one whose file does not
//! answer in time ([`LOOK_WAIT`]) as one that cannot be read; Skip offers one no more. Opening the file clears its map as well
//! ([`Session::attach`]).

use std::time::Duration;

use fantasymapcraft_base::blake3;
use fantasymapcraft_base::io::{Authority as Files, OwnedDir, PathRequest, RefusalKind};
use fantasymapcraft_derive::CancelToken;
use fantasymapcraft_engine::{InFile, LeftNote, Session};

use super::{After, Editor, Prompt, RecoverEntry};
use crate::i18n::trf;
use crate::jobs::Worker;

/// The longest a close, or the offer of a kept map, waits to hear of its file: past it the file is one that cannot be read, and the map is kept.
const LOOK_WAIT: Duration = Duration::from_secs(2);

/// Why a file does not hold a map that was saved in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// No file is there, in a folder that is.
    Gone,
    /// It holds something else.
    Changed,
    /// Nobody can say.
    Unread,
}

/// What a file read to be opened is to the open map ([`Editor::is_renamed`]).
pub(super) enum Renamed {
    /// The open map's own, under another name.
    Same,
    Another,
    /// Another, and the open map is in no file: the close asks.
    Asked,
}

/// The maps that were kept because their file could not be read, until their files are looked at.
#[derive(Default)]
pub(crate) struct LeftFiles {
    waiting: Vec<(String, OwnedDir, LeftNote)>,
    looks: Vec<LeftLook>,
}

/// A look at the file of one kept map.
struct LeftLook {
    /// How the map is offered should its file not answer; `None` where it was offered and left before.
    unread: Option<RecoverEntry>,
    /// When it began.
    since: Duration,
    look: Worker<Option<RecoverEntry>>,
}

/// How the kept map `id` is offered, `out` being wrong with its file; not at all once it was left.
fn offered(id: &str, note: &LeftNote, out: Out) -> Option<RecoverEntry> {
    (!note.declined).then(|| RecoverEntry { file: Some((note.file.path.clone(), out)), ..RecoverEntry::new(id.to_owned()) })
}

impl LeftFiles {
    /// Takes the map `id` if its folder has a note of its file: whether it did.
    pub(super) fn take(&mut self, id: &str, folder: OwnedDir) -> bool {
        let Some(note) = Session::left_note(&folder) else { return false };
        self.waiting.push((id.to_owned(), folder, note));
        true
    }
}

fn hash_of(files: &dyn Files, req: &PathRequest) -> Result<[u8; 32], RefusalKind> {
    let mut source = files.open_read(req).map_err(|e| e.kind())?;
    let (mut hash, mut chunk) = (blake3::Hasher::new(), vec![0u8; 64 << 10]);
    loop {
        let n = source.read(&mut chunk).map_err(|e| e.kind())?;
        match chunk.get(..n) {
            Some([]) => return Ok(hash.finalize()),
            Some(read) => hash.update(read),
            None => return Err(RefusalKind::Io),
        };
    }
}

/// What is wrong with `file`, if it does not hold what it did: its content is read.
fn wrong_with(files: &dyn Files, file: &InFile) -> Option<Out> {
    let Ok(req) = PathRequest::new(&file.path) else { return Some(Out::Unread) };
    match hash_of(files, &req) {
        Ok(there) => (there != file.digest).then_some(Out::Changed),
        // A folder that is not there is a drive that is away, as far as anybody can tell.
        Err(RefusalKind::NotFound) if files.replace_target(&req).is_ok() => Some(Out::Gone),
        Err(_) => Some(Out::Unread),
    }
}

impl Editor {
    /// Before the open map, all of which is saved, is let go for `then`: whether the close goes on. Else it asks
    /// ([`Prompt::CloseUnsaved`], told by [`Editor::out_of_file`]).
    pub(super) fn file_holds_it(&mut self, then: &After) -> bool {
        (self.keep_beside, self.out_of_file, self.renamed) = (None, None, None);
        let (Some(path), false) = (self.path().map(str::to_owned), self.downloads()) else { return true };
        // Never without: a map with a file has what it last read or wrote there.
        let Some(digest) = self.last_known() else { return true };
        let file = InFile { path, digest };
        let out = match self.look_now(&file, then) {
            Ok((None, _)) => return true,
            Ok((Some(out), true)) => {
                self.renamed = Some((file, out));
                return true;
            }
            Ok((Some(out), false)) => out,
            Err(()) => Out::Unread,
        };
        self.not_held(file, out, then)
    }

    /// What is done about `file`, which does not hold the open map: whether the close goes on, keeping the map, or asks.
    fn not_held(&mut self, file: InFile, out: Out, then: &After) -> bool {
        if out == Out::Unread && self.recovery_keeps() {
            self.keep_beside = Some(file);
            return true;
        }
        self.out_of_file = Some((file, out));
        self.prompt = Some(Prompt::CloseUnsaved { then: then.clone() });
        false
    }

    /// The file at `path` was read to be opened and holds `bytes`. If the open map's own is out of its place, whether this is that file under
    /// another name (the open map goes by it from now on, and nothing is left to be opened), whether the open map may be let go
    /// for it, or, asked, not.
    pub(super) fn is_renamed(&mut self, path: &str, bytes: &[u8]) -> Renamed {
        let Some((file, out)) = self.renamed.take() else { return Renamed::Another };
        let same = blake3::hash(bytes) == file.digest && self.last_known() == Some(file.digest) && !self.has_unsaved_edits();
        if same {
            self.goes_by(path);
            return Renamed::Same;
        }
        if self.not_held(file, out, &After::Open(path.to_owned())) { Renamed::Another } else { Renamed::Asked }
    }

    /// Looks at `file` on a thread of its own and waits for that a moment: what is wrong with it, and whether the file that is about to be
    /// opened holds the map instead.
    fn look_now(&self, file: &InFile, then: &After) -> Result<(Option<Out>, bool), ()> {
        let (files, of) = (std::sync::Arc::clone(&self.host.files), file.clone());
        let opened = if let After::Open(path) = then { Some(InFile { path: path.clone(), digest: file.digest }) } else { None };
        let look = Worker::start("look at the map file before a close", move |_: &_| {
            let out = wrong_with(files.as_ref(), &of);
            (out, out.is_some() && opened.is_some_and(|opened| wrong_with(files.as_ref(), &opened).is_none()))
        });
        look.map_err(drop)?.wait(self.write_wait().min(LOOK_WAIT)).ok_or(())?.map_err(drop)
    }

    /// Why the close asks though every edit is saved: the map's file and what is wrong with it.
    pub(crate) fn out_of_file(&self) -> Option<(&str, Out)> {
        let (file, out) = self.out_of_file.as_ref()?;
        let still = self.path() == Some(&file.path) && self.last_known() == Some(file.digest) && !self.has_unsaved_edits();
        still.then_some((file.path.as_str(), *out))
    }

    /// Says that the map just closed is kept for recovery too, since `file` could not be read.
    pub(super) fn say_kept_beside(&mut self, file: &InFile) {
        let said = trf("{path} could not be read just now, so the map is kept for recovery too until its file is seen again.", &[("path", &file.path)]);
        self.warn(said.clone());
        self.kept_said = Some(said);
    }

    /// `text`, said of what follows a close, with what [`Editor::say_kept_beside`] said of the close.
    pub(super) fn after_close(&mut self, text: String) -> String {
        [Some(text), self.kept_said.take()].into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")
    }

    /// Looks at the files of the maps kept because their file could not be read, and offers those that no file holds, each once it is known.
    pub(super) fn poll_left_files(&mut self, ctx: &egui::Context) {
        let waiting = std::mem::take(&mut self.left_files.waiting);
        if waiting.is_empty() && self.left_files.looks.is_empty() {
            return;
        }
        let now = self.host.monotonic.now();
        let mut found = Vec::new();
        for (id, folder, note) in waiting {
            let unread = offered(&id, &note, Out::Unread);
            let (files, options) = (std::sync::Arc::clone(&self.host.files), self.durable_options());
            let look = options.and_then(|options| {
                Worker::start_waking("file of a map to recover", ctx.clone(), move |cancel: &CancelToken| {
                    if let Some(out) = wrong_with(files.as_ref(), &note.file) {
                        return offered(&id, &note, out);
                    }
                    // Offered by now, as its file took too long: it is the person's.
                    if cancel.is_cancelled() {
                        return None;
                    }
                    // A folder that cannot be cleared now is looked at again at the next start.
                    matches!(Session::clear_left(&folder, &note.file.digest, &options), Ok(false)).then(|| RecoverEntry::new(id))
                })
            });
            match look {
                Ok(look) => self.left_files.looks.push(LeftLook { unread, since: now, look }),
                Err(_) => found.extend(unread),
            }
        }
        self.left_files.looks.retain_mut(|of| match of.look.poll() {
            Some(entry) => {
                found.extend(entry.unwrap_or_else(|_| of.unread.take()));
                false
            }
            None if now.saturating_sub(of.since) < LOOK_WAIT => true,
            None => {
                found.extend(of.unread.take());
                false
            }
        });
        if !self.left_files.looks.is_empty() {
            // The look that ends wakes the frame itself; one that does not end cannot.
            ctx.request_repaint_after(LOOK_WAIT);
        }
        self.offer_left(found);
    }

    /// Adds `found` to the question which maps to recover, or asks it. Not over another question or an open map: the next start asks.
    fn offer_left(&mut self, found: Vec<RecoverEntry>) {
        if found.is_empty() || super::CANNOT_SAVE {
            return;
        }
        match &mut self.prompt {
            Some(Prompt::Recover(entries)) => entries.extend(found),
            None if self.session.map().is_none() => self.prompt = Some(Prompt::Recover(found)),
            _ => {}
        }
    }

    /// Waits a moment for the looks at the kept maps' files, each of which holds the lock of its folder while it clears it.
    pub(super) fn finish_left_files(&mut self) {
        self.wait_for_left_files(LOOK_WAIT);
    }

    /// Waits for the looks at the kept maps' files that are out (tests), for one that does not end `within` this at most and then for none
    /// after it; whether none is out.
    pub fn wait_for_left_files(&mut self, within: Duration) -> bool {
        let (mut within, mut found) = (within, Vec::new());
        self.left_files.looks.retain_mut(|of| match of.look.wait(within) {
            Some(entry) => {
                found.extend(entry.unwrap_or_else(|_| of.unread.take()));
                false
            }
            None => {
                within = Duration::ZERO;
                true
            }
        });
        self.offer_left(found);
        self.left_files.looks.is_empty()
    }

    /// The map `id` was offered and left: one that its file could not vouch for is not offered again.
    pub(super) fn decline_left(&self, id: &str) {
        let folder = self.host.app.as_ref().and_then(|app| app.folder(&fantasymapcraft_base::io::Name::new(id).ok()?).ok());
        // Not noted, it is offered once more.
        let _ = folder.map(|folder| Session::decline_left(&folder));
    }
}
