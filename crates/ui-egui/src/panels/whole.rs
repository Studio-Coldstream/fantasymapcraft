//! Size and turn of a whole selection in Properties: what its box on the map does ([`crate::canvas::transform`]), by number. Shown where
//! something is selected that is no symbol and no name, as land has no size of its own to show: both begin at none, 100 % and 0°, and are
//! that again once they are done.

use egui::Ui;

use super::form::{self, Folds, Row};
use crate::app::Editor;
use crate::canvas::transform::{Change, SIZE_STEP, TURN_STEP};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

/// The least and most the slider makes a selection, as shares of its size now; the box and a number typed go further.
const SHARES: std::ops::RangeInclusive<f64> = 10.0..=1000.0;

impl Editor {
    /// The section, where the selection's box holds more than symbols and names; about the `one` thing selected alone, or all of several.
    pub(super) fn whole_size(&mut self, ui: &mut Ui, t: &Tokens, one: bool) {
        let Some(has_lines) = self.canvas.transform.holds_others() else {
            self.canvas.transform.asked = None;
            self.canvas.transform.due = None;
            return;
        };
        self.ask_due();
        let title = if one { tr("Size and turn") } else { tr("The whole selection") };
        let name = if one { tr("Size") } else { tr("Size of all") };
        form::section(ui, t, ("whole", title), Folds::Open, None, |ui| {
            let asked = self.canvas.transform.asked.unwrap_or_default();
            let percent = |v: f64| format!("{v:.0} %");
            let degrees = |v: f64| format!("{v:.0}°");
            let told_percent = |v: f64| trf("{n} % of its size", &[("n", &format!("{v:.0}"))]);
            let told_degrees = |v: f64| trf("{n}° clockwise", &[("n", &format!("{v:.0}"))]);
            let size = form::Amount {
                name,
                about: tr("Makes all that is selected larger or smaller round its middle, as the corners of its box do. 100 % is as it is now."),
                range: SHARES,
                // A double takes as much of the slider as a half, and an arrow makes the step of + and −.
                step: None,
                shown: &percent,
                told: &told_percent,
                unit: "%",
                mixed: false,
                enabled: true,
            };
            let mut share = asked.factor * 100.0;
            let set = form::row(ui, t, Row { label: name, note: Some(tr("100 % is as it is now.")), ..Row::default() }, |ui, _| {
                form::amount(ui, t, &size, form::Room::of(ui), &mut share)
            });
            if set.steps != 0 {
                for _ in 0..set.steps.unsigned_abs() {
                    share = if set.steps > 0 { share * SIZE_STEP } else { share / SIZE_STEP };
                }
                self.ask_done(Change { factor: share / 100.0, degrees: 0.0 });
            }
            self.ask_whole(&set, Change { factor: share / 100.0, ..asked }, |typed| Change { factor: typed / 100.0, degrees: 0.0 });

            if has_lines {
                let mut widths = self.canvas.transform.line_widths;
                let r = form::row(ui, t, "", |ui, _| ui.checkbox(&mut widths, tr("Line widths too")));
                let r = r.on_hover_text(tr("Resizing then makes rivers, roads and town walls wider or narrower as well."));
                if r.changed() {
                    self.canvas.transform.line_widths = widths;
                    self.say(tr(if widths {
                        "Line widths too: on. Lines grow as wide as they grow long."
                    } else {
                        "Line widths too: off. Lines keep their widths."
                    }));
                }
            }

            let asked = self.canvas.transform.asked.unwrap_or_default();
            let turn = form::Amount {
                name: tr("Turn"),
                about: tr("Turns all that is selected round its middle, as the round handle of its box does: clockwise, below 0 the other way."),
                range: -180.0..=180.0,
                step: Some(TURN_STEP),
                shown: &degrees,
                told: &told_degrees,
                unit: "°",
                mixed: false,
                enabled: true,
            };
            let mut by = asked.degrees;
            let set = form::row(ui, t, tr("Turn"), |ui, _| form::amount(ui, t, &turn, form::Room::of(ui), &mut by));
            self.ask_whole(&set, Change { degrees: by.round(), ..asked }, |typed| Change { degrees: typed, factor: 1.0 });

            // What is not carried stays where it is.
            if let Some(stays) = self.canvas.transform.stays().map(str::to_owned) {
                form::words(ui, t, &stays);
            }
        });
    }

    /// What was done to one of the two: previewed while it is dragged, done as it is let go, stepped or typed.
    fn ask_whole(&mut self, set: &form::Set, now: Change, typed: impl Fn(f64) -> Change) {
        let done = match set.typed {
            Some(Ok(v)) => Some(typed(v)),
            Some(Err(())) => None,
            None if set.response.dragged() => {
                self.canvas.transform.asked = (!now.is_none()).then_some(now);
                return;
            }
            None if set.response.drag_stopped() || set.response.changed() => Some(now),
            None => return,
        };
        if let Some(change) = done {
            self.ask_done(change);
        } else {
            self.canvas.transform.asked = None;
        }
    }

    /// Makes the change let go while the box was away, once it is back; none where something else is selected by then.
    fn ask_due(&mut self) {
        let Some((change, of)) = self.canvas.transform.due.clone() else { return };
        let same = of == self.canvas.select.ids();
        if same && !self.canvas.transform.ready() && self.canvas.select.building() {
            return;
        }
        self.canvas.transform.due = None;
        self.canvas.transform.asked = None;
        if same {
            self.ask_done(change);
        }
    }

    /// Makes the change, and has the two begin at none again.
    fn ask_done(&mut self, change: Change) {
        if !self.canvas.transform.ready() && self.canvas.select.building() {
            self.canvas.transform.asked = Some(change);
            self.canvas.transform.due = Some((change, self.canvas.select.ids()));
            return;
        }
        self.canvas.transform.asked = None;
        if let Some(commit) = self.canvas.transform.whole(change) {
            self.transform_symbols(&commit);
        }
    }
}
