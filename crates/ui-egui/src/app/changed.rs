//! The map's own file, changed by another program or computer (#1001): a sync program that brings in a copy edited elsewhere is
//! the ordinary case.
//!
//! **At a save** the file is looked at before it is written over, as every destination is
//! ([`destination`](fantasymapcraft_engine::destination)). Where it is this map but no longer as this editor last read or wrote it,
//! by its content, nothing is written and a question gives three ways on, of which none loses anything: save under another name,
//! open what is there, or save here.
//!
//! - **Opening the changed file.** Both are one map to the editor, and a map has one recovery folder, so the edits cannot wait in
//!   it while the other is open: they are written to a map file of their own first, "<name> (my edits)", in your maps. Refused
//!   while something waits that a file cannot hold (strokes caught when the editor stopped).
//! - **Saving here.** The version there is written to a file of its own first, "<name> (changed elsewhere)", byte for byte, and
//!   only once that is on the disk is the map saved over the very file the question was about; changed once more, it is asked
//!   about once more. An editor with no data folder, which cannot tell whether another window has the map open, does not offer
//!   it.
//!
//! Either way it is said where the other version is, or the edits, with a button beside it that opens them ([`Way`]).
//!
//! **Early.** When the window gets the focus back the file is looked at beside the frames: its length and time, and its content
//! only when those are not as they were. A change is said once, in the message line. What cannot be read says nothing: a drive
//! that is away is no change. One look is out at a time, so a slow drive holds up nothing.

use std::sync::Arc;

use fantasymapcraft_base::io::{Authority as Files, FileStamp, Found, IoRefusal, PathRequest, ReplaceTarget};
use fantasymapcraft_base::{Explain, blake3};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_engine::{Session, ToolError};
use fantasymapcraft_format::BundleLimits;

use super::{After, Editor, Focus, IN_A_PAGE, Prompt, Replacing};
use crate::app::files::{plain, read_file};
use crate::i18n::{message, tr, trf};
use crate::jobs::Worker;

/// The answer to [`Prompt::Changed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangedChoice {
    /// Saves to the file, the version there kept in a file of its own.
    SaveHere,
    SaveAs,
    /// Opens the file as it is there now, this session's edits kept in a file of their own.
    Open,
    Cancel,
}

/// What a look at the map's file found: its length and time, and the hash of its content where it was read.
type Seen = (FileStamp, Option<[u8; 32]>);

/// What is kept in a file of its own beside the map's.
#[derive(Clone, Copy)]
enum Kept {
    /// The edits made here.
    Mine,
    /// The version put there by another program or computer.
    Theirs,
}

impl Kept {
    /// What its file is called without its ending, after the map file `stem`: the `n`th such name.
    fn called(self, stem: &str, n: u32) -> String {
        let count = n.to_string();
        let of = [("name", stem), ("n", count.as_str())];
        match (self, n) {
            (Kept::Mine, 1) => trf("{name} (my edits)", &[("name", stem)]),
            (Kept::Mine, _) => trf("{name} (my edits {n})", &of),
            (Kept::Theirs, 1) => trf("{name} (changed elsewhere)", &[("name", stem)]),
            (Kept::Theirs, _) => trf("{name} (changed elsewhere {n})", &of),
        }
    }
}

/// The name of the file at `path` without its ending.
pub(crate) fn stem(path: &str) -> &str {
    std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or_default()
}

/// The name of the file at `path`.
pub(crate) fn file_name(path: &str) -> &str {
    std::path::Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or_default()
}

/// What the button beside a message about the changed file does, for as long as the message is there.
#[derive(Clone, Debug)]
pub(crate) enum Way {
    /// Asks what to do about the file, which has this content.
    Ask([u8; 32]),
    /// Opens the file the edits made here were kept in.
    OpenMine(String),
    /// Opens the file the version put there by another was kept in.
    OpenTheirs(String),
}

impl Way {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Way::Ask(_) => tr("Choose…"),
            Way::OpenMine(_) => tr("Open my edits"),
            Way::OpenTheirs(_) => tr("Open the other version"),
        }
    }
}

/// The looks at the map's file, and what became of a change found.
#[derive(Default)]
pub(crate) struct FileWatch {
    look: Option<(String, Worker<Option<Seen>>)>,
    /// How the file looked when its content was last known to be this editor's, and that content's hash.
    stamp: Option<(String, FileStamp, [u8; 32])>,
    /// The content already told of.
    told: Option<[u8; 32]>,
    /// The file found changed elsewhere, and the content this editor had read or written there last until then
    /// ([`Editor::changed_elsewhere`]).
    changed: Option<(String, [u8; 32])>,
    /// Where the version another put there was kept, until a save says so.
    theirs: Option<String>,
    /// What can be done about the announcement numbered so ([`Editor::said_seq`]).
    way: Option<(u64, Way)>,
    /// What was said of the last save.
    saved: Option<SaidSaved>,
}

/// An announcement that the map was saved, which holds until it is edited again.
struct SaidSaved {
    /// Its number ([`Editor::said_seq`]).
    said: u64,
    /// The map as it was then.
    view: ViewId,
    /// What holds after that too, as the line shows it and whole.
    stays: Option<(String, String)>,
}

/// Looks at the file at `path`, last known to look like `known`.
fn look_at(files: &dyn Files, path: &str, known: Option<FileStamp>) -> Option<Seen> {
    let stamp = files.stat(&PathRequest::new(path).ok()?).ok()?;
    if known == Some(stamp) {
        return Some((stamp, None));
    }
    read_file(files, path).ok().map(|bytes| (stamp, Some(blake3::hash(&bytes))))
}

impl Editor {
    /// Looks at the map's file when the window gets the focus back, and says once what a look found.
    pub(crate) fn watch_file(&mut self, ctx: &egui::Context) {
        if let Some(seen) = self.watch.look.as_ref().and_then(|(_, w)| w.poll()) {
            self.looked(seen);
        }
        let back = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))));
        if !back || IN_A_PAGE || self.watch.look.is_some() || self.saving_file() || self.last_known().is_none() {
            return;
        }
        let Some(path) = self.path().map(str::to_owned) else { return };
        let known = self.known_stamp(&path);
        let (files, at) = (Arc::clone(&self.host.files), path.clone());
        // Without a thread there is no look; a save still looks.
        let look = Worker::start_waking("look at the map file", ctx.clone(), move |_: &_| look_at(files.as_ref(), &at, known));
        self.watch.look = look.ok().map(|w| (path, w));
    }

    /// How the file at `path` looked when its content was last read and was this editor's, if it was.
    fn known_stamp(&self, path: &str) -> Option<FileStamp> {
        let ours = self.last_known();
        self.watch.stamp.as_ref().filter(|(of, _, content)| of == path && Some(*content) == ours).map(|(_, stamp, _)| *stamp)
    }

    /// Waits for a look at the map's file that is out (tests); whether none is.
    pub fn wait_for_look(&mut self, within: std::time::Duration) -> bool {
        if let Some(seen) = self.watch.look.as_ref().and_then(|(_, w)| w.wait(within)) {
            self.looked(seen);
        }
        self.watch.look.is_none()
    }

    /// A look ended. It is of the file as it was then: where the map or its file was replaced since, or a write of ours is out, it
    /// says nothing.
    fn looked(&mut self, seen: Result<Option<Seen>, String>) {
        let Some((path, _)) = self.watch.look.take() else { return };
        let ours = self.last_known().filter(|_| self.path() == Some(path.as_str()) && !self.saving_file());
        let (Some(ours), Ok(Some((stamp, read)))) = (ours, seen) else { return };
        match read {
            Some(there) if there != ours && !self.session.writes_in_doubt().contains(&there) => self.tell_changed(&path, there),
            read => {
                // Only for the content it was read with: not one of a write in doubt.
                self.watch.stamp = read.is_none_or(|there| there == ours).then_some((path, stamp, ours));
                // Put back as this editor knows it: another change is news again.
                (self.watch.changed, self.watch.told) = (None, None);
            }
        }
    }

    /// Whether another program or computer changed the map's file and nothing was done about it yet: saving to the file, to
    /// another, and opening what is there each settle it.
    pub(crate) fn changed_elsewhere(&self) -> bool {
        self.watch.changed.as_ref().is_some_and(|(path, ours)| self.path() == Some(path) && self.last_known() == Some(*ours))
    }

    fn found_changed(&mut self, path: &str) {
        self.watch.changed = self.last_known().map(|ours| (path.to_owned(), ours));
    }

    fn tell_changed(&mut self, path: &str, there: [u8; 32]) {
        self.found_changed(path);
        if self.watch.told.replace(there) != Some(there) {
            let short = if self.has_unsaved_edits() {
                tr("This map was changed elsewhere. Your edits here are safe; Save asks what to do.")
            } else {
                tr("This map was changed elsewhere. Save asks what to do.")
            };
            self.say_hint(short.to_owned(), format!("{short} {}", trf("Its file is {path}.", &[("path", path)])));
            self.watch.way = Some((self.said_seq, Way::Ask(there)));
        }
    }

    /// Nothing was written: the map's file has `there` in it, which is not what this editor last read or wrote. Asks what to do;
    /// `then` is what a close was asked for.
    pub(super) fn ask_changed(&mut self, there: [u8; 32], then: Option<After>) {
        let Some(path) = self.path().map(str::to_owned) else { return };
        self.watch.told = Some(there);
        self.found_changed(&path);
        if self.prompt.is_some() {
            return self.warn(trf("Nothing was written to {path}: it was changed by another program or computer. Save again to choose.", &[("path", &path)]));
        }
        let back = self.canvas.region_focus.unwrap_or(Focus::Tab(self.layer));
        let [mine, theirs] = [Kept::Mine, Kept::Theirs].map(|what| self.free_beside(&path, what).map_or_else(|| what.called(stem(&path), 1), |(name, _)| name));
        let bytes = read_file(self.host.files.as_ref(), &path).ok().filter(|bytes| blake3::hash(bytes) == there);
        let saved = bytes.and_then(|bytes| fantasymapcraft_format::bundle::saved_ms(&bytes));
        self.prompt = Some(Prompt::Changed { path, there, then, back, mine, theirs, saved });
    }

    /// Whether [`Prompt::Changed`] may offer to save here: not where no lock tells whether another window has the map open.
    pub(crate) fn may_save_here(&self) -> bool {
        self.host.app.is_some()
    }

    /// Answers [`Prompt::Changed`].
    pub fn answer_changed(&mut self, choice: ChangedChoice) {
        let Some(Prompt::Changed { path, there, then, back, .. }) = self.prompt.take_if(|p| matches!(p, Prompt::Changed { .. })) else { return };
        self.focus = Some(back);
        match (choice, then) {
            (ChangedChoice::SaveHere, then) if self.may_save_here() => self.save_here(&path, there, then),
            (ChangedChoice::SaveAs, None) => self.save(true),
            (ChangedChoice::SaveAs, Some(then)) => self.save_elsewhere_and_go(then),
            (ChangedChoice::Open, _) => self.open_changed(&path),
            (ChangedChoice::Cancel | ChangedChoice::SaveHere, Some(then)) => self.prompt = Some(Prompt::CloseUnsaved { then }),
            (ChangedChoice::Cancel | ChangedChoice::SaveHere, None) => {
                self.say(trf("Nothing was saved, and {path} was left as it was.", &[("path", &path)]));
            }
        }
    }

    /// Asks for the file to save the open map to, saves it there, closes it and does `then`.
    pub(super) fn save_elsewhere_and_go(&mut self, then: After) {
        match self.ask_map_file() {
            Ok(Some(named)) if named.completed && self.there(&named.path) != Ok(false) => self.ask_replace(named.path, Replacing::Closing(then)),
            Ok(Some(named)) => self.save_and_go(then, Some(named.path)),
            Ok(None) => self.prompt = Some(Prompt::CloseUnsaved { then }),
            Err(why) => self.warn(trf("Nothing was saved: {why}", &[("why", &why)])),
        }
    }

    /// Saves over the changed file, whose content is `there`, once that is kept in a file of its own; then does `then`.
    fn save_here(&mut self, path: &str, there: [u8; 32], then: Option<After>) {
        // Changed again, gone or not to be read, it is not what was agreed to: the save looks for itself, and asks or says so.
        let bytes = read_file(self.host.files.as_ref(), path).ok().filter(|bytes| blake3::hash(bytes) == there);
        if let Some(bytes) = bytes {
            match self.keep_theirs(path, &bytes) {
                Ok(kept) => self.watch.theirs = Some(kept),
                Err(why) => {
                    return self.warn(trf("Nothing was saved: the changed version could not be kept in a file of its own ({why}).", &[("why", &why)]));
                }
            }
            // Kept, it is what this editor knows of its file: that very content is written over.
            self.knows_file(there);
        }
        let Some(then) = then else { return self.save(false) };
        let kept = self.watch.theirs.as_deref().map(kept_there);
        self.save_and_go(then, None);
        if let Some(kept) = kept
            && let Some((said, bad)) = self.said.take_if(|(said, _)| !said.contains(&kept))
        {
            self.set_said(format!("{said} {kept}"), bad);
        }
    }

    /// Says of a save that went well what is to be said: `head`, that it was, `more`, and once where the version it wrote over
    /// was kept. That it was saved is said until the map is edited again ([`Editor::drop_saved`]).
    pub(super) fn say_saved(&mut self, head: Option<String>, more: Vec<String>) {
        let theirs = self.watch.theirs.take();
        let mut stays = more.join(" ");
        match &theirs {
            // Whole paths are too long for the line.
            Some(to) if more.is_empty() => {
                let short = trf("The changed version is kept as “{name}”.", &[("name", stem(to))]);
                let kept = kept_there(to);
                let whole = head.iter().chain([&kept]).map(String::as_str).collect::<Vec<_>>().join(" ");
                self.say_hint(format!("{} {short}", tr("Saved.")), whole);
                self.watch.way = Some((self.said_seq, Way::OpenTheirs(to.clone())));
                self.watch.saved = Some(SaidSaved { said: self.said_seq, view: self.session.committed_revision(), stays: Some((short, kept)) });
                return;
            }
            Some(to) => stays = format!("{stays} {}", kept_there(to)),
            None if head.is_none() && more.is_empty() => return,
            None => {}
        }
        self.say(head.iter().map(String::as_str).chain([stays.as_str()]).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "));
        let stays = (!stays.is_empty()).then(|| (stays.clone(), stays));
        self.watch.saved = Some(SaidSaved { said: self.said_seq, view: self.session.committed_revision(), stays });
    }

    /// The message line no longer says that the map was saved once it was edited since; what else the save said stays.
    pub(crate) fn drop_saved(&mut self) {
        let Some(SaidSaved { said, stays, .. }) = self.watch.saved.take_if(|s| s.said != self.said_seq || s.view != self.session.committed_revision()) else {
            return;
        };
        if said == self.said_seq {
            if let Some((short, _)) = &stays {
                self.said_short = (said, short.clone());
            }
            self.said = stays.map(|(_, whole)| (whole, false));
        }
    }

    /// Opens the map's own file as it is there now, in place of the open map, whose edits go to a map file of their own first.
    fn open_changed(&mut self, path: &str) {
        let not = |why: &str| trf("{path} was not opened: {why}", &[("path", path), ("why", why)]);
        if !self.finish_edits() {
            return;
        }
        if !self.session.recovered_strokes().is_empty() {
            return self.warn(not(tr("strokes caught when the editor stopped wait to be restored or discarded.")));
        }
        // Known to open before anything is put away for it.
        let there = read_file(self.host.files.as_ref(), path)
            .and_then(|bytes| Session::from_bundle(&bytes, None, &BundleLimits::default()).map_err(|e| message(&e.message())));
        if let Err(why) = there {
            return self.warn(not(&why));
        }
        let lost = self.settle_leaving(true);
        if !self.finish_edits() {
            return;
        }
        let kept = if self.has_unsaved_edits() {
            match self.keep_mine(path) {
                Ok(kept) => Some(kept),
                Err(why) => return self.warn(not(&trf("your edits could not be kept in a file of their own ({why}).", &[("why", &why)]))),
            }
        } else {
            None
        };
        let (before, was) = (self.adoptions, self.map_title());
        let backed_up = self.open_again(path);
        let (said, bad) = self.said.take().unwrap_or_default();
        if self.adoptions == before {
            // What is said is why it was not opened.
            let kept = kept.map(|kept| trf("Your edits are in {kept}.", &[("kept", &kept)])).unwrap_or_default();
            return self.set_said(format!("{kept} {said}").trim().to_owned(), bad);
        }
        self.focus = Some(Focus::Canvas);
        let now = self.map_title();
        let opened =
            if now == was { tr("Opened the changed file.").to_owned() } else { trf("Opened the changed file, now named “{name}”.", &[("name", &now)]) };
        let mut short = opened.clone();
        if let Some(kept) = &kept {
            short = format!("{opened} {}", trf("Your edits are in “{name}”.", &[("name", stem(kept))]));
        }
        if let Some(lost) = &lost {
            short = format!("{short} {}", super::files::not_kept(lost));
        }
        // That edits are backed up is no news here; that they are not is.
        if backed_up {
            let whole = kept.as_ref().map(|kept| trf("Your edits are in {kept}.", &[("kept", kept)]));
            let lost = lost.map(|lost| super::files::not_kept(&lost));
            self.say_hint(short, std::iter::once(opened).chain(whole).chain(lost).collect::<Vec<_>>().join(" "));
        } else {
            self.set_said(format!("{short} {said}"), bad);
        }
        self.watch.way = kept.map(|kept| (self.said_seq, Way::OpenMine(kept)));
    }

    /// What can be done about the message about the changed file, while the message line has it.
    pub(crate) fn way(&self) -> Option<&Way> {
        self.watch.way.as_ref().filter(|(said, _)| *said == self.said_seq && self.said.is_some()).map(|(_, way)| way)
    }

    /// Does what the button beside the message says.
    pub(crate) fn go_way(&mut self) {
        match self.way().cloned() {
            Some(Way::Ask(there)) => self.ask_changed(there, None),
            Some(Way::OpenMine(kept) | Way::OpenTheirs(kept)) => self.open_path(&kept),
            None => {}
        }
    }

    /// Lets the message about the changed file go.
    pub(crate) fn dismiss_way(&mut self) {
        (self.said, self.watch.way) = (None, None);
        self.focus = Some(Focus::Canvas);
    }

    /// A name for a new file that keeps `what` of the map file `path`, in your maps or, with none, beside it: the name without its
    /// ending, and the path. A number is in it where the plain name is taken.
    fn free_beside(&self, path: &str, what: Kept) -> Option<(String, String)> {
        let folder = self.maps_shown().map(std::path::PathBuf::from).or_else(|| std::path::Path::new(path).parent().map(std::path::Path::to_path_buf));
        let folder = folder.unwrap_or_default();
        (1..=99u32).find_map(|n| {
            let name = what.called(stem(path), n);
            let to = folder.join(format!("{name}.fmap")).display().to_string();
            (self.there(&to) != Ok(true)).then_some((name, to))
        })
    }

    /// [`Editor::free_beside`], to be written to.
    fn new_beside(&self, path: &str, what: Kept) -> Result<(String, ReplaceTarget), String> {
        let (_, to) = self.free_beside(path, what).ok_or_else(|| tr("no name is free").to_owned())?;
        let target = PathRequest::new(&to).and_then(|r| self.host.files.replace_target(&r)).map_err(|e: IoRefusal| plain(e.kind()))?;
        Ok((to, target))
    }

    /// Writes the open map to a new file of its own. Where it is.
    fn keep_mine(&mut self, path: &str) -> Result<String, String> {
        let stamp = self.stamp()?;
        let (to, target) = self.new_beside(path, Kept::Mine)?;
        self.session.save_copy_to(&target, &stamp).map_err(|e| match e {
            // Of the map's own journal it would be read-only; of a file beside it that is not so.
            ToolError::NotSaved { detail } => detail,
            e => message(&e.message()).trim_end_matches('.').to_owned(),
        })?;
        let title = self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default();
        self.remember_written_map(&to, &title);
        Ok(to)
    }

    /// Writes `bytes`, the map's file `path` as another put it there, to a new file of its own. Where it is, once it is there for
    /// good.
    fn keep_theirs(&mut self, path: &str, bytes: &[u8]) -> Result<String, String> {
        let (to, target) = self.new_beside(path, Kept::Theirs)?;
        target.write_durable_over(Found::Nothing, bytes).map_err(|e| plain(e.kind()))?;
        let title = Session::from_bundle(bytes, None, &BundleLimits::default()).ok().and_then(|s| s.map().map(|m| m.meta().title.clone()));
        self.remember_written_map(&to, &title.unwrap_or_default());
        Ok(to)
    }
}

/// What is said of the version another put in the map's file, kept at `to`.
fn kept_there(to: &str) -> String {
    trf("The version changed elsewhere is in {kept}.", &[("kept", to)])
}
