//! Input stage A (P1 plan §3.4): egui's pointer events, stamped, through the raw sample queue.
//!
//! **Stamping.** egui hands a frame's events over together, without times (spike S-pen F1: every
//! event of a frame carries the frame's one stamp). The rig stamps them itself, with
//! [`Stamping::FrameSpread`]: the `n` positional events gathered at a frame's drain, at time `now`
//! on `platform`'s monotonic clock, get the times `start + (now − start) · (i + 1) / (n + 1)`, evenly
//! spaced **before** the drain and after `start`. `start` is the previous drain, but no earlier than
//! [`MAX_SPREAD_MS`] before `now` (after an idle wait the events arrived just before the frame, not
//! over the whole wait). **Saturation**: when that interval would space the stamps closer than
//! [`MIN_GAP_MS`] (a stall's backlog), `start` moves further back, to `now − (n + 1) · MIN_GAP_MS`,
//! but never to or before the last stamp given; when even that leaves less room, the stamps start
//! right after the last one and take half the room left before the drain (the other half stays for
//! the next drain, should the clock not have moved on), spaced more closely than the gap. So no
//! stamp is ever after its drain, and none goes back. Within a stroke no two samples share a time,
//! unless a clock stands still through dozens of drains with input in each, until no `f64` lies
//! between the last stamp and the drain: the stamps then repeat at the drain, which the Hand reads
//! as one sample (the newest). A clock that moves on, as `platform`'s does natively in nanoseconds,
//! never gets there. The times are **synthetic**: each recording and trace
//! says so. Device times per sample come with the pen reader (stage B, P1-R4).
//!
//! **The raw sample queue** ([`SampleQueue`]) holds a stroke's samples between their arrival and
//! the frame's drain: a ring of [`RING`] samples and a spill of at most [`SPILL`] more. Nothing is
//! dropped; a sample past the spill is refused ([`Overflow`]) and the stroke is ended at the last
//! sample kept, with a message.

use std::collections::VecDeque;

use fantasymapcraft_base::Sample;
use serde::{Deserialize, Serialize};

/// The ring's capacity, in samples.
pub const RING: usize = 4096;
/// The most samples the spill holds beyond the ring.
pub const SPILL: usize = 1 << 16;
/// The spacing stamps keep when the clock leaves room, in milliseconds: the Hand's shortest time
/// step (`stroke::MIN_DT_MS`). A stall's backlog may be spaced more closely, never equally.
pub const MIN_GAP_MS: f64 = 0.001;
/// How far back before a drain its events are spread at most, in milliseconds (two frames at
/// 60 Hz).
pub const MAX_SPREAD_MS: f64 = 34.0;

/// How the rig gave samples their times.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stamping {
    /// Synthetic: a frame's events spread evenly over the time since the previous drain (the
    /// [module](self) docs).
    FrameSpread,
}

impl Stamping {
    pub fn name(self) -> &'static str {
        match self {
            Stamping::FrameSpread => "frame_spread",
        }
    }
}

/// The [`Stamping::FrameSpread`] stamper.
#[derive(Clone, Debug, Default)]
pub struct Stamper {
    last_drain: Option<f64>,
    last_stamp: Option<f64>,
}

impl Stamper {
    pub fn new() -> Stamper {
        Stamper::default()
    }

    /// The times of `n` events drained at `now_ms`, in order (see the [module](self) docs). Call
    /// it at every drain, with `n = 0` when nothing arrived, so the next spread starts there.
    pub fn stamp(&mut self, n: usize, now_ms: f64) -> Vec<f64> {
        // A clock never goes back (`base::Clock`); one that seems to is read as standing still.
        let now = match (now_ms.is_finite(), self.last_drain) {
            (true, Some(d)) => now_ms.max(d),
            (true, None) => now_ms,
            (false, d) => d.unwrap_or(0.0),
        };
        let slots = (n + 1) as f64;
        let mut start = self.last_drain.map_or(now - MAX_SPREAD_MS, |d| d.max(now - MAX_SPREAD_MS));
        if (now - start) / slots < MIN_GAP_MS {
            start = now - slots * MIN_GAP_MS;
        }
        // Every earlier stamp is before an earlier drain, so there is room after the last one.
        // Normally the stamps take the slots `1..=n` of `n + 1` between `start` and the drain; when
        // they must start right after the last stamp, they take half the room left (the other half
        // stays for the next drain, should the clock not have moved on by then).
        let end = match self.last_stamp {
            Some(last) if start <= last => {
                start = last;
                last + (now - last) / 2.0
            }
            _ => start + (now - start) * n as f64 / slots,
        };
        let span = (end - start).max(0.0);
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let mut t = start + span * (i + 1) as f64 / n as f64;
            if let Some(last) = self.last_stamp
                && t <= last
            {
                t = last.next_up().min(now);
            }
            self.last_stamp = Some(t);
            out.push(t);
        }
        self.last_drain = Some(now);
        out
    }
}

/// A sample refused because the queue is full: the stroke ends at the last sample kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overflow;

/// The raw sample queue (see the [module](self) docs).
#[derive(Debug)]
pub struct SampleQueue {
    ring: VecDeque<Sample>,
    spill: Vec<Sample>,
    overflowed: bool,
}

impl Default for SampleQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl SampleQueue {
    pub fn new() -> SampleQueue {
        SampleQueue { ring: VecDeque::with_capacity(RING), spill: Vec::new(), overflowed: false }
    }

    /// Queues `s` after every sample queued before it. Refused, keeping nothing, once the ring and
    /// the spill are full; every later push is refused too until [`SampleQueue::reset`].
    pub fn push(&mut self, s: Sample) -> Result<(), Overflow> {
        if self.overflowed {
            return Err(Overflow);
        }
        if self.spill.is_empty() && self.ring.len() < RING {
            self.ring.push_back(s);
            return Ok(());
        }
        if self.spill.len() < SPILL {
            self.spill.push(s);
            return Ok(());
        }
        self.overflowed = true;
        Err(Overflow)
    }

    /// Every queued sample, oldest first; the queue is empty afterwards.
    pub fn drain(&mut self) -> Vec<Sample> {
        let mut out: Vec<Sample> = self.ring.drain(..).collect();
        out.append(&mut self.spill);
        out
    }

    /// Whether a sample was refused since the last reset.
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// Empties the queue and forgets an overflow: a new stroke.
    pub fn reset(&mut self) {
        self.ring.clear();
        self.spill.clear();
        self.overflowed = false;
    }

    pub fn len(&self) -> usize {
        self.ring.len() + self.spill.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A pointer event of one frame, in canvas pixels, as the window hands it to the rig.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerEvent {
    Moved {
        pos: [f64; 2],
    },
    /// The primary button.
    Pressed {
        pos: [f64; 2],
    },
    Released {
        pos: [f64; 2],
    },
    /// The window lost the keyboard focus (a release may never arrive).
    FocusLost,
    /// A touch or pen contact; `force` is the pressure where the platform gives one.
    Touch {
        pos: [f64; 2],
        phase: TouchPhase,
        force: Option<f32>,
    },
}

/// Where a touch is in its contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Start,
    Move,
    End,
    Cancel,
}
