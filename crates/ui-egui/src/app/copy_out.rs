//! What a button copies for other programs: said to be copied only once the system's clipboard has it.
//!
//! egui hands a text to the window after the frame, and tells nobody whether the system took it. The host knows ([`ClipboardWatch`]): the text is
//! said to be copied on the next frame if nothing went wrong between, and else is shown, to be copied by hand.

use super::{Editor, Prompt};
use crate::i18n::tr;

/// How often the system's clipboard has not taken a text so far, or `None` where there is none to reach.
pub type ClipboardWatch = Box<dyn Fn() -> Option<u64>>;

#[derive(Default)]
pub(crate) struct CopyOut {
    watch: Option<ClipboardWatch>,
    going: Option<Going>,
    /// What came of the last one, for the window it was asked in; whether it is copied.
    pub(crate) told: Option<(&'static str, bool)>,
}

struct Going {
    text: String,
    /// What is said once it is there.
    said: &'static str,
    failed: Option<u64>,
    /// The frame it was handed over in.
    frame: u64,
}

impl Editor {
    /// Lets the editor know whether the system's clipboard takes what is copied; a host that cannot tell gives none.
    pub fn set_clipboard_watch(&mut self, watch: ClipboardWatch) {
        self.copying.watch = Some(watch);
    }

    /// How it stands with the clipboard now; as if nothing had failed where the host cannot tell.
    fn clipboard_failures(&self) -> Option<u64> {
        self.copying.watch.as_ref().map_or(Some(0), |watch| watch())
    }

    /// Copies `text` for other programs, and says `said` when it is copied.
    pub(crate) fn copy_out(&mut self, ctx: &egui::Context, text: String, said: &'static str) {
        ctx.copy_text(text.clone());
        self.copying.told = None;
        ctx.request_repaint();
        self.copying.going = Some(Going { text, said, failed: self.clipboard_failures(), frame: ctx.cumulative_frame_nr() });
    }

    /// Says what came of it, once the window has had its frame.
    pub(crate) fn copied_out(&mut self, ctx: &egui::Context) {
        let Some(going) = self.copying.going.take_if(|g| g.frame != ctx.cumulative_frame_nr()) else { return };
        let now = self.clipboard_failures();
        if now.is_some() && now == going.failed {
            self.copying.told = Some((going.said, true));
            return self.say(going.said);
        }
        let not = tr("The clipboard could not be reached, so nothing was copied.");
        self.copying.told = Some((not, false));
        self.warn(not);
        if self.prompt.is_none() {
            self.prompt = Some(Prompt::NotCopied(going.text));
        }
    }
}
