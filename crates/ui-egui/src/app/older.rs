//! A map made with an older version of the program (D304): opening it changes nothing in its file, and it is saved in a newer
//! form only to a new file, unless the person says that the old one may go.
//!
//! **At a save** the destination is looked at before it is written over ([`destination`](fantasymapcraft_engine::destination)).
//! Where an older program opens the file there and could not open what is to be written, nothing is written and a question gives
//! two ways on: a new file, "<name> (updated)", beside the old one, which stays byte for byte as it is; or the old file
//! replaced. Where the map in it is another than the open one that is said, and the new file is "<name> 2": no update of it. The first is what Enter does. From then on the map is that file: later saves, the title bar, the recent maps and
//! what is recovered are all of it. It is asked about every such file, however it came to be the destination: the map's own at
//! a save or a close, one chosen in Save as, one chosen for a map recovered after a crash.
//!
//! **A newer program's file** is written over by nobody. Where a save was to go to one, a question says so by its name, that the open
//! map is not saved yet, and leads to another name ([`Prompt::Newer`]).
//!
//! A map that uses nothing newer than its file already does is saved in place, and nothing is asked. In a browser a save is a
//! download, which replaces nothing.

use fantasymapcraft_base::Message;
use fantasymapcraft_engine::Session;
use fantasymapcraft_format::BundleLimits;

use super::{After, Editor, Focus, Prompt, Replacing};
use crate::app::changed::stem;
use crate::i18n::{message, tr, trf};

/// The most characters of a file's name on a button: the whole name is in what it does.
const ON_A_BUTTON: usize = 24;

/// The answer to [`Prompt::Older`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OlderChoice {
    /// Saves to a new file, under the name the question gives; the old one stays.
    NewFile,
    /// Saves over the old file.
    Replace,
    Cancel,
}

/// That the older file at `path`, with the content `there`, may be replaced: by one save, tried once.
#[derive(Clone, Debug)]
pub(crate) struct Agreed {
    path: String,
    there: [u8; 32],
}

/// The question about an older file at `path` with `there` in it, by its hash.
#[derive(Clone, Debug, PartialEq)]
pub struct OlderFile {
    pub path: String,
    pub there: [u8; 32],
    /// Whether it is the open map's own file.
    pub own: bool,
    /// Whether the map in it is another than the open one.
    pub other: bool,
    /// What the open map uses that an older version does not know, as it stands in a sentence; `None` where only the file's own form is old.
    pub uses: Option<String>,
    /// The new file that is offered: its name without its ending, and where it is; `None` when no name is free.
    pub new: Option<(String, String)>,
    /// What a close was asked for.
    pub then: Option<After>,
    /// Where the keyboard goes back to.
    pub back: Focus,
}

/// The question about a file at `path` that a save was to go to and nobody writes over: a newer program's, or one that another
/// program put there while the map was being saved.
#[derive(Clone, Debug, PartialEq)]
pub struct NewerFile {
    pub path: String,
    /// What made it, a sentence that names it.
    pub why: String,
    /// What a close was asked for.
    pub then: Option<After>,
    /// Where the keyboard goes back to.
    pub back: Focus,
}

/// The older file that stays beside the one the map is being saved to.
#[derive(Clone, Debug)]
pub(crate) struct Stays {
    path: String,
    other: bool,
}

impl Stays {
    /// That the map was saved to `path`, and that this one is as it was.
    pub(super) fn said(&self, path: &str) -> String {
        let of = [("new", stem(path)), ("old", stem(&self.path))];
        if self.other {
            trf("Saved as “{new}”. “{old}” is unchanged.", &of)
        } else {
            trf("Saved as “{new}”. Your old file “{old}” is unchanged.", &of)
        }
    }
}

impl Editor {
    /// Nothing was written: the file at `path`, whose content is `there`, is an older version's, which could not open it once it
    /// is written over. Asks what to do; `then` is what a close was asked for.
    pub(super) fn ask_older(&mut self, path: &str, there: [u8; 32], then: Option<After>) {
        if self.prompt.is_some() {
            return self.warn(trf("Nothing was written to {path}: it was made with an older version. Save again to choose.", &[("path", path)]));
        }
        let back = self.canvas.region_focus.unwrap_or(Focus::Tab(self.layer));
        let (own, other) = (self.is_own_file(path), self.holds_another_map(path));
        let uses = self.session.map().and_then(fantasymapcraft_format::needed).map(|(names, _)| names);
        self.prompt = Some(Prompt::Older(OlderFile { path: path.to_owned(), there, own, other, uses, new: self.free_beside_older(path, other), then, back }));
    }

    /// Whether the map in the file at `path` is known to be another than the open one.
    fn holds_another_map(&self, path: &str) -> bool {
        let id = |s: &Session| s.map().map(|m| m.meta().id);
        let bytes = super::files::read_file(self.host.files.as_ref(), path).ok();
        let there = bytes.and_then(|bytes| Session::from_bundle(&bytes, None, &BundleLimits::default()).ok());
        there.is_some_and(|there| id(&there) != id(&self.session))
    }

    /// Nothing was written: the file at `path` is nobody's to write over, as `why` says. Asks for another name; `then` is what a close
    /// was asked for.
    pub(super) fn ask_newer(&mut self, path: &str, why: &Message, then: Option<After>) {
        let why = message(why);
        if self.prompt.is_some() {
            return self.warn(format!("{why} {}", tr("Nothing was written to it. Save again under another name.")));
        }
        let back = self.canvas.region_focus.unwrap_or(Focus::Tab(self.layer));
        self.prompt = Some(Prompt::Newer(NewerFile { path: path.to_owned(), why, then, back }));
    }

    /// Answers [`Prompt::Newer`]: asks for another name to save under with `elsewhere`, or goes back.
    pub fn answer_newer(&mut self, elsewhere: bool) {
        let Some(Prompt::Newer(NewerFile { path, then, back, .. })) = self.prompt.take_if(|p| matches!(p, Prompt::Newer(_))) else { return };
        self.focus = Some(back);
        match (elsewhere, then) {
            (true, None) => self.save(true),
            (true, Some(then)) => self.save_elsewhere_and_go(then),
            (false, Some(then)) => self.prompt = Some(Prompt::CloseUnsaved { then }),
            (false, None) => self.say(trf("Nothing was saved, and {path} was left as it was.", &[("path", &path)])),
        }
    }

    /// Answers [`Prompt::Older`].
    pub fn answer_older(&mut self, choice: OlderChoice) {
        let Some(Prompt::Older(OlderFile { path, there, own, other, new, then, back, .. })) = self.prompt.take_if(|p| matches!(p, Prompt::Older(_))) else {
            return;
        };
        self.focus = Some(back);
        match (choice, new, then) {
            // Taken since it was offered: another is.
            (OlderChoice::NewFile, Some((_, to)), then) if self.there(&to) == Ok(true) => self.ask_older(&path, there, then),
            (OlderChoice::NewFile, Some((_, to)), then) => {
                self.older_stays = Some(Stays { path, other });
                match then {
                    Some(then) => self.save_new_and_go(then, to),
                    None => self.save_file(to, Some(Replacing::Map)),
                }
                self.older_stays = None;
            }
            (OlderChoice::Replace, _, then) => {
                let path = self.path().filter(|_| own).map_or(path, str::to_owned);
                self.older_agreed = Some(Agreed { path: path.clone(), there });
                match then {
                    Some(then) => self.save_and_go(then, (!own).then_some(path)),
                    None if own => self.save(false),
                    None => self.save_file(path, None),
                }
                self.end_agreement();
            }
            (_, _, Some(then)) => self.prompt = Some(Prompt::CloseUnsaved { then }),
            (_, _, None) => self.say(trf("Nothing was saved, and {path} was left as it was.", &[("path", &path)])),
        }
    }

    /// Takes what was agreed to for the attempt to save to `path`: good for this one alone, and for no other place, whatever is
    /// there.
    pub(super) fn take_agreement(&mut self, path: &str) -> Option<[u8; 32]> {
        self.older_agreed.take().filter(|agreed| agreed.path == path).map(|agreed| agreed.there)
    }

    /// The save it was agreed to for was made, or was not to be: it is asked about again the next time. One that is only put off
    /// ([`super::engine::AfterWait`]) still has it.
    pub(super) fn end_agreement(&mut self) {
        if self.engine.after_wait.is_none() {
            self.older_agreed = None;
        }
    }

    /// A free name beside the map file `path`, for the map it holds once updated or, with `other`, for another map: the name
    /// without its ending, and the path.
    fn free_beside_older(&self, path: &str, other: bool) -> Option<(String, String)> {
        let folder = std::path::Path::new(path).parent().unwrap_or_else(|| std::path::Path::new(""));
        (1..=99u32).find_map(|n| {
            let name = match n {
                _ if other => trf("{name} {n}", &[("name", stem(path)), ("n", &(n + 1).to_string())]),
                1 => trf("{name} (updated)", &[("name", stem(path))]),
                _ => trf("{name} (updated {n})", &[("name", stem(path)), ("n", &n.to_string())]),
            };
            let to = folder.join(format!("{name}.fmap")).display().to_string();
            (self.there(&to) != Ok(true)).then_some((name, to))
        })
    }
}

/// Where the file at `path` is, a sentence; nothing where its path has no folder.
fn folder_of(path: &str) -> String {
    let folder = std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    if folder.is_empty() { String::new() } else { trf("Its folder is {folder}.", &[("folder", &folder)]) }
}

/// `said`, those of its sentences that say something, as a text.
fn text(said: &[&str]) -> String {
    said.iter().copied().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// What `does`, and that what was asked for goes on after it where a close asked.
fn and_then(does: String, then: Option<&After>) -> String {
    if then.is_some() { text(&[&does, tr("Then the map closes.")]) } else { does }
}

fn nothing_saved(unsaved: bool) -> String {
    tr(if unsaved { "Nothing is saved yet; your edits stay open." } else { "Nothing is saved; the map stays open." }).to_owned()
}

impl NewerFile {
    /// The question's title and its text.
    pub(crate) fn asks(&self, unsaved: bool) -> (String, String) {
        let safe = if unsaved { tr("Your edits are safe.") } else { "" };
        (tr("Your map is not saved yet").to_owned(), text(&[safe, &self.why, tr("It was left as it is.")]))
    }

    /// The ways on, each with what it does: whether to save under another name; that is the one offered.
    pub(crate) fn ways(&self, unsaved: bool) -> [(bool, String, String); 2] {
        let new = and_then(tr("Your map goes in a file of its own.").to_owned(), self.then.as_ref());
        [(true, tr("Save under another name…").to_owned(), new), (false, tr("Cancel").to_owned(), nothing_saved(unsaved))]
    }
}

impl OlderFile {
    /// The question's title and its text.
    pub(crate) fn asks(&self, unsaved: bool) -> (String, String) {
        let name = [("name", stem(&self.path))];
        let title = match (self.other, self.own) {
            (true, _) => trf("“{name}” is another map", &name),
            _ if self.uses.is_some() => tr("Older versions cannot open this map").to_owned(),
            (false, true) => tr("This map was made with an older version").to_owned(),
            (false, false) => tr("That file was made with an older version").to_owned(),
        };
        let from = if let Some(uses) = self.uses.as_ref().filter(|_| !self.other) {
            let of = [("name", stem(&self.path)), ("uses", uses)];
            trf("The map now uses {uses}, which older versions of FantasyMapCraft do not know. Saved over “{name}”, they could no longer open that file.", &of)
        } else if self.other {
            trf("The file “{name}” holds a map of its own, from an older FantasyMapCraft, and not the one you are saving.", &name)
        } else {
            trf("“{name}” comes from an older FantasyMapCraft. Once it is saved with this version, older versions cannot open that file.", &name)
        };
        let safe = if unsaved { tr("Your edits are safe.") } else { tr("You have no unsaved edits here.") };
        (title, text(&[&from, &folder_of(&self.path), safe]))
    }

    /// The ways on, each with what it does; the first is the one offered.
    pub(crate) fn ways(&self, unsaved: bool) -> Vec<(OlderChoice, String, String)> {
        let (old, then) = (stem(&self.path), self.then.as_ref());
        let new = self.new.as_ref().map(|(name, _)| {
            let of = [("name", name.as_str()), ("old", old)];
            let does = if self.other {
                trf("Called “{name}”. “{old}” stays as it is.", &of)
            } else {
                trf("Called “{name}”. Your old file stays as it is, and people with an older version can still open it.", &of)
            };
            (OlderChoice::NewFile, tr("Save as a new file").to_owned(), and_then(does, then))
        });
        let (label, does) = if self.other {
            let mut short: String = old.chars().take(ON_A_BUTTON).collect();
            if short.len() < old.len() {
                short.push('…');
            }
            let does = trf("“{old}” is gone then; no copy of it is kept. Older versions can no longer open the file.", &[("old", old)]);
            (trf("Replace {name}", &[("name", &short)]), does)
        } else {
            let does = tr("Your old file is written over; no copy of it is kept. Older versions can no longer open it.");
            (tr("Replace the old file").to_owned(), does.to_owned())
        };
        new.into_iter()
            .chain([(OlderChoice::Replace, label, and_then(does, then)), (OlderChoice::Cancel, tr("Cancel").to_owned(), nothing_saved(unsaved))])
            .collect()
    }
}
