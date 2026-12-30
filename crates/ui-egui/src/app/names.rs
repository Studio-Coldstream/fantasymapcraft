//! The names files are written under (#667): a name chosen in a dialog without its format's ending
//! gets it, a completed name that is taken is asked about here (the system's dialog asked about the
//! name as typed), and the name an export suggests.

use fantasymapcraft_base::io::{PathRequest, RefusalKind};
use fantasymapcraft_engine::tools::map::UNTITLED;
use serde_json::Value;

use super::{Choice, Editor, ExportFormat, Focus, Prompt, Replacing};
use crate::i18n::{tr, trf};

/// The ending of a map's file.
const MAP: &str = "fmap";

/// A file the user chose to write, with its ending; `completed` when the ending was added here,
/// so nobody has been asked yet about a file already at `path`.
pub(super) struct Named {
    pub path: String,
    pub completed: bool,
}

impl Named {
    /// `path` as a file of the format whose ending is `ending`: kept as it is when it has that
    /// ending, in any letter case, and else completed with it. Any other ending is part of the
    /// name and stays: `harbour.v2` gives `harbour.v2.fmap`, and `harbour.png` as a PDF
    /// `harbour.png.pdf`.
    pub fn new(mut path: String, ending: &str) -> Named {
        let completed = !has_ending(&path, ending);
        if completed {
            if !path.ends_with('.') {
                path.push('.');
            }
            path.push_str(ending);
        }
        Named { path, completed }
    }
}

fn has_ending(name: &str, ending: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ending))
}

impl Editor {
    /// Asks where to write the open map: the title as the suggested name, in your maps folder.
    /// `None` when nothing was chosen; `Err` says why the dialog could not answer.
    pub(super) fn ask_map_file(&mut self) -> Result<Option<Named>, String> {
        let suggested = format!("{}.{MAP}", super::files::file_stem(&self.map_title()));
        let start = self.maps_shown();
        match self.host.dialogs.save_map(&suggested, start.as_deref()) {
            Choice::Chosen(path) => Ok(Some(Named::new(path, MAP))),
            Choice::Cancelled | Choice::Later => Ok(None),
            Choice::Failed(why) => Err(why),
        }
    }

    pub(super) fn map_title(&self) -> String {
        self.session.map().map(|m| m.meta().title.clone()).unwrap_or_default()
    }

    /// The open map's title as it is shown: one a person gave as it is; while it has none, its file's name, and before it has a
    /// file the default one in the editor's language.
    pub(crate) fn shown_title(&self) -> Option<String> {
        let title = self.session.map()?.meta().title.as_str();
        Some(if title == UNTITLED { self.map_file().unwrap_or_else(|| tr(UNTITLED).to_owned()) } else { title.to_owned() })
    }

    /// The name of the open map's file, without its folder.
    fn map_file(&self) -> Option<String> {
        let path = self.path()?;
        std::path::Path::new(path).file_name()?.to_str().map(str::to_owned)
    }

    /// The name of the open map's file where the title does not say it already.
    pub(crate) fn file_beside_title(&self) -> Option<String> {
        let (title, file) = (self.map_title(), self.map_file()?);
        let stem = if has_ending(&file, MAP) { &file[..file.len() - MAP.len() - 1] } else { file.as_str() };
        (title != UNTITLED && stem != title).then_some(file)
    }

    /// The name an export to `format` suggests: the map's title as a file name can hold it, or, while that is the default
    /// one, the name of the map's file if it has one.
    pub(super) fn export_name(&self, format: ExportFormat) -> String {
        let title = self.map_title();
        let file = self.path().filter(|_| title == UNTITLED).and_then(|p| std::path::Path::new(p).file_name()).and_then(|n| n.to_str());
        let stem = file.map(|n| if has_ending(n, MAP) { &n[..n.len() - MAP.len() - 1] } else { n }).filter(|s| !s.is_empty());
        format!("{}.{}", stem.map_or_else(|| super::files::file_stem(&title), str::to_owned), format.extension())
    }

    /// Runs the export `tool` to the file `named`, asking first when the completed name is taken.
    pub(super) fn export_named(&mut self, tool: &'static str, params: Value, named: Named) {
        if named.completed {
            match self.there(&named.path) {
                Ok(true) => return self.ask_replace(named.path, Replacing::Export { tool, params }),
                Ok(false) => {}
                Err(kind) => {
                    let why = super::files::plain(kind);
                    return self.export_refusal(trf("Nothing was exported to {path}: {why}.", &[("path", &named.path), ("why", &why)]));
                }
            }
        }
        self.run(tool, params);
    }

    /// Whether a file is at `path`, or why that cannot be told.
    pub(super) fn there(&self, path: &str) -> Result<bool, RefusalKind> {
        match PathRequest::new(path).and_then(|r| self.host.files.identify(&r)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == RefusalKind::NotFound => Ok(false),
            Err(e) => Err(e.kind()),
        }
    }

    /// Asks whether to replace the file at `path`, then goes on with `then`. One question at a
    /// time: while another is open nothing is written, and that is said.
    pub(super) fn ask_replace(&mut self, path: String, then: Replacing) {
        if self.prompt.is_some() {
            return self.warn(trf("Nothing was written to {path}: answer the question that is open first.", &[("path", &path)]));
        }
        self.prompt = Some(Prompt::Replace { path, then });
    }

    /// The open map is closed, as it is before another replaces it: a question about a file to
    /// write it to goes with it, unanswered, so an answer never writes another map there.
    pub(super) fn drop_replace_question(&mut self) {
        self.prompt.take_if(|p| matches!(p, Prompt::Replace { .. } | Prompt::Changed { .. } | Prompt::Older(_) | Prompt::Newer(_)));
    }

    /// Answers the question whether to replace the file a completed name names: yes goes on with
    /// what asked, under the same checks as a name typed whole; no leaves the file as it was (a
    /// close asks again what to do with the edits).
    pub fn answer_replace(&mut self, replace: bool) {
        let Some(Prompt::Replace { path, then }) = self.prompt.take_if(|p| matches!(p, Prompt::Replace { .. })) else { return };
        if !matches!(then, Replacing::Closing(_)) {
            // The keyboard goes back from the question to the open sheet (Export's), or the tabs.
            self.focus = Some(if self.sheet.is_some() { Focus::SheetStart } else { Focus::Tab(self.layer) });
        }
        match then {
            Replacing::Closing(then) if replace => self.save_and_go(then, Some(path)),
            Replacing::Closing(then) => self.prompt = Some(Prompt::CloseUnsaved { then }),
            Replacing::Map if replace => self.save_file(path, None),
            Replacing::Export { tool, params } if replace => self.run(tool, params),
            Replacing::Map => self.say(trf("Nothing was saved, and {path} was left as it was.", &[("path", &path)])),
            Replacing::Export { .. } => self.say(trf("Nothing was exported, and {path} was left as it was.", &[("path", &path)])),
        }
    }
}
