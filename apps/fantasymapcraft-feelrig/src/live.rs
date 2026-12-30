//! A frame's pointer events into the rig: input stage A as the window runs it, and as the tests
//! drive it with a clock of their own.
//!
//! - **Mouse** (D48, the main device): the primary button's press starts a stroke of device
//!   `Mouse`, moves while it is held add samples, the release ends it.
//! - **Touch with a force** is a pen (device `Pen`, pressure from the force). As spike S-pen found
//!   (Phase 2 §5), the contact's first event's pressure is not used (the stroke starts at the
//!   first move), and zero-pressure samples at the end are dropped, so a stroke does not end in a
//!   point. **Touch without a force** is drawn as a mouse stroke, and the status line says
//!   "Pen pressure is not available here yet; drawing as a mouse". egui's pointer events made
//!   from a touch are ignored while the touch draws.
//! - **Waiting to dry.** A gesture that starts while [`crate::vector::MAX_DRYING`] strokes are
//!   drying waits, with the side, recipe and knobs of its press: its samples are stamped and held
//!   in the queue (bounded: a gesture that outgrows it while waiting is dropped, and the status
//!   line says so), and the stroke is drawn from all of them as soon as a stroke has dried. Its
//!   release (or a focus loss) **freezes** it: it takes no more input, and is drawn and ended when
//!   it begins. One stroke waits at most: a press while one waits is ignored, with a message.
//! - **Focus lost.** When the window loses focus mid-stroke a release may never arrive, so the
//!   stroke is ended at the last sample kept (recorded as cut, with a message) and the gesture is
//!   forgotten: moving back over the window draws nothing until the next press.
//! - Every event is stamped ([`Stamper`]), each sample carries the view's scale at its time, and
//!   samples go through the [`SampleQueue`]; at the end of the frame the queue is drained into
//!   [`Rig::feed`]. A queue that overflows ends the stroke at the last sample kept.

use fantasymapcraft_base::{Sample, Tool};
use fantasymapcraft_stroke::Device;

use crate::input::{Overflow, PointerEvent, SampleQueue, Stamper, Stamping, TouchPhase};
use crate::rig::{Finished, FrameReport, Rig, StrokeConfig};

/// What the open gesture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesture {
    Mouse,
    /// A touch drawn as a mouse stroke (no force).
    TouchAsMouse,
    Pen,
    /// The rig ended the stroke (or refused it); the rest of the gesture is ignored.
    Ignored {
        touch: bool,
    },
}

/// One frame's outcome.
#[derive(Debug, Default)]
pub struct LiveFrame {
    /// One report per feed (more than one when a stroke ended and another began in the frame).
    pub reports: Vec<FrameReport>,
    /// The oldest and newest stamp of the samples fed, in clock milliseconds.
    pub oldest_ms: Option<f64>,
    pub newest_ms: Option<f64>,
    pub finished: Vec<Finished>,
    pub messages: Vec<String>,
}

/// Input stage A's state between frames (see the [module](self) docs).
#[derive(Debug, Default)]
pub struct Live {
    stamper: Stamper,
    queue: SampleQueue,
    gesture: Option<Gesture>,
    /// A pen's zero-pressure samples, held until a pressed one follows.
    zeros: Vec<Sample>,
    /// The gesture is waiting for a stroke to dry before it can begin.
    waiting: Option<Waiting>,
}

/// A gesture held until the rig can begin it.
#[derive(Clone, Debug)]
struct Waiting {
    device: Device,
    /// The side, recipe and knobs of its press.
    config: StrokeConfig,
    /// Its samples, once its release (or a focus loss) froze it; until then they are in the queue.
    frozen: Option<Vec<Sample>>,
}

/// The message for a touch without pressure.
pub const NO_PRESSURE: &str = "Pen pressure is not available here yet; drawing as a mouse.";
/// The message for a queue overflow.
/// The message for a gesture that waits for drying.
pub const WAITING: &str = "Strokes are still drying: this stroke is drawn as soon as one has dried.";
/// The message for a waiting gesture that outgrew the queue.
pub const WAITED_TOO_LONG: &str = "The waiting stroke was dropped: more input arrived than the queue holds while strokes dried.";
/// The message for a press while a stroke waits.
pub const ONE_WAITS: &str = "A stroke is already waiting for drying, so this one is not drawn.";
/// The message for focus lost mid-stroke.
pub const FOCUS_LOST: &str = "The window lost focus, so the stroke was ended at the last sample kept.";
pub const OVERFLOW: &str = "Input arrived faster than the rig could take it, so the stroke was ended at the last sample kept.";

impl Live {
    pub fn new() -> Live {
        Live::default()
    }

    /// How samples are stamped.
    pub fn stamping(&self) -> Stamping {
        Stamping::FrameSpread
    }

    /// Whether a gesture is waiting for a stroke to dry.
    pub fn waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Whether a gesture is drawing (or waiting to).
    pub fn drawing(&self) -> bool {
        self.waiting.is_some() || matches!(self.gesture, Some(Gesture::Mouse | Gesture::TouchAsMouse | Gesture::Pen))
    }

    /// Whether the gesture under way is the one waiting (not frozen yet).
    fn gathering(&self) -> bool {
        self.waiting.as_ref().is_some_and(|w| w.frozen.is_none())
    }

    /// Runs one frame's `events` (in canvas pixels, in order) drained at `now_ms`.
    pub fn frame(&mut self, rig: &mut Rig, events: &[PointerEvent], now_ms: f64) -> LiveFrame {
        let mut out = LiveFrame::default();
        self.admit(rig, &mut out);
        let times = self.stamper.stamp(events.len(), now_ms);
        for (e, &t) in events.iter().zip(&times) {
            self.event(rig, *e, t, &mut out);
        }
        self.feed(rig, &mut out);
        out
    }

    fn sample(rig: &Rig, pos: [f64; 2], t_ms: f64, pressure: Option<f32>, tool: Tool) -> Sample {
        let view = rig.view();
        let [x, y] = view.to_map(pos);
        Sample { t_ms, x, y, scale: view.scale(), pressure, tilt: None, twist: None, tool }
    }

    /// Begins a waiting gesture once the rig can take it: a frozen one is drawn and ended at once.
    fn admit(&mut self, rig: &mut Rig, out: &mut LiveFrame) {
        let Some(w) = &self.waiting else { return };
        if rig.must_wait_with(&w.config) {
            return;
        }
        let Some(w) = self.waiting.take() else { return };
        if let Err(e) = rig.pen_down_with(w.device, &w.config) {
            out.messages.push(e);
            match w.frozen {
                Some(_) => {}
                None => self.drop_gesture(false),
            }
            return;
        }
        if let Some(samples) = w.frozen {
            self.push_to_rig(rig, &samples, out);
            if rig.stroke_open() {
                match rig.pen_up() {
                    Ok(f) => out.finished.extend(f),
                    Err(e) => out.messages.push(e),
                }
            }
        }
    }

    /// Forgets the gesture's queued input; the rest of it is ignored (or nothing, if it is over).
    fn drop_gesture(&mut self, over: bool) {
        self.queue.reset();
        self.zeros.clear();
        self.waiting = None;
        let touch = matches!(self.gesture, Some(Gesture::Pen | Gesture::TouchAsMouse | Gesture::Ignored { touch: true }));
        self.gesture = if over { None } else { Some(Gesture::Ignored { touch }) };
    }

    /// The waiting gesture's release or focus loss: its samples set aside, the gesture over.
    fn freeze(&mut self) {
        let samples = self.queue.drain();
        if let Some(w) = &mut self.waiting {
            w.frozen = Some(samples);
        }
        self.zeros.clear();
        self.gesture = None;
    }

    fn begin(&mut self, rig: &mut Rig, device: Device, gesture: Gesture, out: &mut LiveFrame) -> bool {
        let touch = matches!(gesture, Gesture::Pen | Gesture::TouchAsMouse);
        if self.waiting.is_some() {
            out.messages.push(ONE_WAITS.into());
            self.gesture = Some(Gesture::Ignored { touch });
            return false;
        }
        self.queue.reset();
        self.zeros.clear();
        let config = rig.stroke_config();
        if rig.must_wait_with(&config) {
            out.messages.push(WAITING.into());
            self.gesture = Some(gesture);
            self.waiting = Some(Waiting { device, config, frozen: None });
            return true;
        }
        match rig.pen_down_with(device, &config) {
            Ok(()) => {
                self.gesture = Some(gesture);
                true
            }
            Err(e) => {
                out.messages.push(e);
                self.gesture = Some(Gesture::Ignored { touch });
                false
            }
        }
    }

    fn queue(&mut self, rig: &mut Rig, s: Sample, out: &mut LiveFrame) {
        if self.queue.push(s) == Err(Overflow) {
            if self.gathering() {
                out.messages.push(WAITED_TOO_LONG.into());
                self.drop_gesture(false);
                return;
            }
            self.feed(rig, out);
            match rig.cut(OVERFLOW) {
                Ok(f) => out.finished.extend(f),
                Err(e) => out.messages.push(e),
            }
            let touch = matches!(self.gesture, Some(Gesture::Pen | Gesture::TouchAsMouse));
            self.gesture = Some(Gesture::Ignored { touch });
        }
    }

    fn end(&mut self, rig: &mut Rig, out: &mut LiveFrame) {
        if self.gathering() {
            self.freeze();
            return;
        }
        if self.waiting.is_some() {
            // The end of a gesture ignored while another waits.
            self.zeros.clear();
            self.gesture = None;
            return;
        }
        self.zeros.clear();
        self.feed(rig, out);
        if rig.stroke_open() {
            match rig.pen_up() {
                Ok(f) => out.finished.extend(f),
                Err(e) => out.messages.push(e),
            }
        }
        self.gesture = None;
    }

    fn event(&mut self, rig: &mut Rig, e: PointerEvent, t: f64, out: &mut LiveFrame) {
        let touching = matches!(self.gesture, Some(Gesture::Pen | Gesture::TouchAsMouse | Gesture::Ignored { touch: true }));
        match e {
            PointerEvent::Pressed { pos } if self.gesture.is_none() => {
                if self.begin(rig, Device::Mouse, Gesture::Mouse, out) {
                    let s = Self::sample(rig, pos, t, None, Tool::Mouse);
                    self.queue(rig, s, out);
                }
            }
            PointerEvent::Moved { pos } if self.gesture == Some(Gesture::Mouse) => {
                let s = Self::sample(rig, pos, t, None, Tool::Mouse);
                self.queue(rig, s, out);
            }
            PointerEvent::Released { pos } if !touching && self.gesture.is_some() => {
                if self.gesture == Some(Gesture::Mouse) {
                    let s = Self::sample(rig, pos, t, None, Tool::Mouse);
                    self.queue(rig, s, out);
                }
                self.end(rig, out);
            }
            PointerEvent::Touch { pos, phase, force } => self.touch(rig, pos, phase, force, t, out),
            PointerEvent::FocusLost => self.focus_lost(rig, out),
            _ => {}
        }
    }

    fn touch(&mut self, rig: &mut Rig, pos: [f64; 2], phase: TouchPhase, force: Option<f32>, t: f64, out: &mut LiveFrame) {
        match phase {
            TouchPhase::Start if self.gesture.is_none() => match force {
                // The contact's own pressure is not used: the stroke starts at the first move.
                Some(_) => {
                    self.begin(rig, Device::Pen, Gesture::Pen, out);
                }
                None => {
                    out.messages.push(NO_PRESSURE.into());
                    if self.begin(rig, Device::Mouse, Gesture::TouchAsMouse, out) {
                        let s = Self::sample(rig, pos, t, None, Tool::Mouse);
                        self.queue(rig, s, out);
                    }
                }
            },
            TouchPhase::Move => match self.gesture {
                Some(Gesture::Pen) => {
                    let p = force.map(|f| f.clamp(0.0, 1.0));
                    let s = Self::sample(rig, pos, t, p, Tool::Pen);
                    if p.is_some_and(|p| p <= 0.0) {
                        self.zeros.push(s);
                    } else {
                        for z in std::mem::take(&mut self.zeros) {
                            self.queue(rig, z, out);
                        }
                        self.queue(rig, s, out);
                    }
                }
                Some(Gesture::TouchAsMouse) => {
                    let s = Self::sample(rig, pos, t, None, Tool::Mouse);
                    self.queue(rig, s, out);
                }
                _ => {}
            },
            TouchPhase::End if self.gesture.is_some() => {
                if self.gesture == Some(Gesture::TouchAsMouse) {
                    let s = Self::sample(rig, pos, t, None, Tool::Mouse);
                    self.queue(rig, s, out);
                }
                self.end(rig, out);
            }
            TouchPhase::Cancel => {
                self.queue.reset();
                self.zeros.clear();
                self.waiting = None;
                rig.cancel();
                self.gesture = None;
            }
            _ => {}
        }
    }

    /// The window lost focus: the stroke ends at the last sample kept (see the [module](self) docs).
    fn focus_lost(&mut self, rig: &mut Rig, out: &mut LiveFrame) {
        if self.gathering() {
            // Drawn when it can begin, ending where it was when focus went.
            self.freeze();
            out.messages.push(FOCUS_LOST.into());
            return;
        }
        if self.waiting.is_some() {
            self.zeros.clear();
            self.gesture = None;
            return;
        }
        if !self.drawing() {
            self.gesture = None;
            return;
        }
        self.zeros.clear();
        self.feed(rig, out);
        if rig.stroke_open() {
            match rig.cut(FOCUS_LOST) {
                Ok(f) => out.finished.extend(f),
                Err(e) => out.messages.push(e),
            }
        }
        self.queue.reset();
        self.gesture = None;
    }

    /// Drains the queue into the rig.
    fn feed(&mut self, rig: &mut Rig, out: &mut LiveFrame) {
        if self.waiting.is_some() {
            return;
        }
        let samples = self.queue.drain();
        if !rig.stroke_open() {
            return;
        }
        self.push_to_rig(rig, &samples, out);
    }

    /// `samples` into the open stroke, reported in `out`.
    fn push_to_rig(&mut self, rig: &mut Rig, samples: &[Sample], out: &mut LiveFrame) {
        if let (Some(a), Some(b)) = (samples.first(), samples.last()) {
            out.oldest_ms = Some(out.oldest_ms.map_or(a.t_ms, |o| o.min(a.t_ms)));
            out.newest_ms = Some(out.newest_ms.map_or(b.t_ms, |n| n.max(b.t_ms)));
        }
        let report = rig.feed(samples);
        out.reports.push(report);
        if !rig.stroke_open() && self.drawing() {
            // The rig cut the stroke; the rest of the gesture is ignored.
            let touch = matches!(self.gesture, Some(Gesture::Pen | Gesture::TouchAsMouse));
            self.gesture = Some(Gesture::Ignored { touch });
        }
    }

    /// Esc: the open stroke dropped.
    pub fn cancel(&mut self, rig: &mut Rig) {
        let over = self.waiting.as_ref().is_some_and(|w| w.frozen.is_some());
        self.queue.reset();
        self.zeros.clear();
        self.waiting = None;
        rig.cancel();
        if over {
            self.gesture = None;
        } else if self.gesture.is_some() {
            let touch = matches!(self.gesture, Some(Gesture::Pen | Gesture::TouchAsMouse | Gesture::Ignored { touch: true }));
            self.gesture = Some(Gesture::Ignored { touch });
        }
    }
}
