//! Wet strokes on the GPU canvas (architecture §5.3; CONCEPT §2.8; R5 V4c): each pending Land or
//! Sea stroke drawn wet from the engine's stroke session, in a `gpu` wet overlay, until every tile
//! on screen shows it dry.
//!
//! **What is drawn wet.** A stroke's capsules (`gpu`'s capsule wet pass), from the chain the
//! stroke session grows: its stable vertices, its provisional tail and the predicted tip while the
//! pen is down; at pen-up its finished chain after the Hand's flush, without the tip (it is never
//! stored). The canvas's
//! dry tiles draw land with its rough edge ([`super::edges`]), and the wet stroke is smooth (D196):
//! its tiles wait for the edge, so its shore turns rough once, when they come in. A land drawn
//! smooth (past the edge's budget) is the flat fill of its stored outline, the land with the
//! stroke's body added or taken away, which is what its capsules cover: there nothing moves. Rough
//! to the pen (D63) is #328's last part.
//!
//! **The target run.** The user layer of the land core layer that strokes paint into is one target
//! run (`gpu::TargetRun`): its own tiles are that layer's items drawn alone (without the sheet's
//! clip and at full opacity), an Add stroke draws its coverage in the land fill over them, a Sea
//! stroke (`Remove`) erases them by its coverage and nothing of the other layers (D24; other land
//! objects of the same user layer too while it is wet, #330). What lies below it and above it are
//! static runs. The paper mask clips the run once, and the run is drawn at the layer's opacity,
//! decided once a frame from the map (decision C9), as `render` clips and fades the composed
//! layer.
//!
//! **The handoff is per tile** (decision C8: no engine query). Tiles are drawn from the newest
//! view the session gives, each tagged with its view. When the canvas first sees a view it notes
//! which of the wet strokes that view holds: a stroke committed, or sealed with its stored result
//! computed (`Session::is_evaluating` false); an open stroke, or one still evaluating, is not in
//! it. A tile of that view takes in the contributions after the longest run of them, from the
//! first, that the view holds (`gpu::Cells`). Strokes on one land object take their results in
//! admission order, so there the strokes a view holds are such a run, and a stroke is never drawn
//! both wet and dry in one tile, and never missing from one. Strokes on different objects (two
//! strokes that each make a new land object, say) may take their results out of order: a view may
//! hold a later stroke and not an earlier one, and that later stroke is then drawn wet over its own
//! dry ink in that view's tiles until the earlier one is in. That errs on the safe side: doubled,
//! never missing, and seen only at its edge, or where the land fill is translucent (a stated
//! limit). A stroke no longer pending is dropped once every tile on screen shows it dry; a
//! cancelled or failed one at once.
//!
//! **Memory (D135).** Each overlay holds 20 bytes a pixel of the canvas (`WetOverlay::bytes`),
//! reported with the canvas's other textures. An overlay that does not fit what the ledger leaves
//! is not made, and the frame is drawn simplified (see [`super::gpu`]).

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU, TxId};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_engine::{SealedStroke, StrokeEvent, StrokeOutput, StrokeSession};
use fantasymapcraft_gpu::{Gpu, Wet, WetOverlay, WetView};

use crate::i18n::tr;

/// The most strokes drawn wet at once; past it the frame is simplified.
pub const MAX_WET_STROKES: usize = 16;

/// Where a wet stroke is in the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeState {
    /// The pen is down, or the stroke waits for its stored result: no view holds it yet.
    Waiting,
    /// Its stored result is in the newest view (sealed with the result computed, or committing).
    Applied,
    /// Committed and settled (or settled too long ago to tell).
    Committed,
    /// Cancelled, failed or withdrawn: drawn no more.
    Gone,
}

/// One stroke drawn wet.
struct Drying {
    tx: TxId,
    /// The overlay's id (its contribution names it).
    id: ObjectId,
    erase: bool,
    /// The overlay; `None` when it could not be made (memory) or was let go (the canvas's size
    /// changed after the pen was lifted): the frame is then simplified.
    overlay: Option<WetOverlay>,
    /// Whether the pen is up: nothing more is fed.
    sealed: bool,
    /// Whether it is pending in the session (open, sealed or committing).
    pending: bool,
    /// The user layer it paints into: the one strokes painted into when the canvas first drew it.
    layer: Option<fantasymapcraft_doc::LayerId>,
    /// Why it is not drawn, said once.
    failed: Option<String>,
}

/// The strokes drawn wet, and which of them each view the canvas saw holds.
#[derive(Default)]
pub struct WetStrokes {
    strokes: Vec<Drying>,
    /// The strokes each view holds, noted when the canvas first saw it.
    holds: BTreeMap<ViewId, BTreeSet<TxId>>,
    /// The size and view the overlays are drawn at.
    size: Option<[u32; 2]>,
    view: Option<WetView>,
}

/// What one frame of the GPU canvas needs from the wet strokes.
pub struct Contributions<'a> {
    pub wet: Vec<Wet>,
    pub overlays: Vec<&'a WetOverlay>,
    /// Every stroke has an overlay drawn: the wet frame shows all of them.
    pub whole: bool,
}

impl WetStrokes {
    /// Whether any stroke is drawn wet.
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    /// How many strokes are drawn wet.
    pub fn len(&self) -> usize {
        self.strokes.len()
    }

    /// The transactions drawn wet, in admission order.
    pub fn txs(&self) -> Vec<TxId> {
        self.strokes.iter().map(|s| s.tx).collect()
    }

    /// What the overlays hold on the GPU, in bytes.
    pub fn bytes(&self) -> u64 {
        self.strokes.iter().filter_map(|s| s.overlay.as_ref()).fold(0, |t, o| t.saturating_add(o.bytes()))
    }

    /// Lets every overlay go (the canvas draws on the CPU).
    pub fn clear(&mut self) {
        self.strokes.clear();
        self.holds.clear();
        self.size = None;
        self.view = None;
    }

    /// The overlays at `size` and `view`: a new size lets the overlays of strokes whose pen is up
    /// go (they cannot be fed again; the frame is simplified until they dry), the open stroke's is
    /// made again at its next feed; a new view draws each overlay again from what it keeps.
    pub fn set_view(&mut self, gpu: &Gpu, size: [u32; 2], view: WetView) {
        if self.size != Some(size) {
            for s in &mut self.strokes {
                s.overlay = None;
                if s.sealed {
                    s.failed = Some(tr("the canvas changed size while strokes were drying").to_owned());
                }
            }
            self.size = Some(size);
        } else if self.view != Some(view) {
            for s in &mut self.strokes {
                if let Some(o) = &mut s.overlay
                    && let Err(e) = o.set_view(gpu, view)
                {
                    s.overlay = None;
                    s.failed = Some(e.to_string());
                }
            }
        }
        self.view = Some(view);
    }

    fn entry(&mut self, gpu: &Gpu, tx: TxId, erase: bool, room: u64) -> Option<&mut Drying> {
        let i = match self.strokes.iter().position(|s| s.tx == tx) {
            Some(i) => i,
            None => {
                let id = ObjectId::from_raw(tx.get())?;
                let failed = (self.strokes.len() >= MAX_WET_STROKES).then(|| tr("too many strokes are drying at once").to_owned());
                self.strokes.push(Drying { tx, id, erase, overlay: None, sealed: false, pending: true, layer: None, failed });
                self.strokes.len() - 1
            }
        };
        let (size, view) = (self.size?, self.view?);
        let s = self.strokes.get_mut(i)?;
        if s.overlay.is_none() && !s.sealed && s.failed.is_none() {
            // 20 bytes a pixel: the four sample textures and the area layer.
            let need = u64::from(size[0]) * u64::from(size[1]) * 20;
            if need > room {
                s.failed = Some(tr("too little memory is left for the wet strokes").to_owned());
            } else {
                match WetOverlay::new(gpu, s.id, size[0], size[1], view) {
                    Ok(o) => s.overlay = Some(o),
                    Err(e) => s.failed = Some(e.to_string()),
                }
            }
        }
        Some(s)
    }

    /// The open stroke `stroke` as it stands (its chain, and `last`, the output of its last feed:
    /// the provisional tail and the predicted tip), drawn into its overlay while the pen is down.
    /// `room` is what the GPU's textures may still take, in bytes: an overlay that does not fit is
    /// not made.
    pub fn feed(&mut self, gpu: &Gpu, stroke: &StrokeSession, last: Option<&StrokeOutput>, erase: bool, room: u64) {
        let Some(chain) = stroke.chain() else { return };
        let Some(s) = self.entry(gpu, stroke.tx(), erase, room) else { return };
        if s.sealed {
            return;
        }
        let last = last.filter(|o| o.tx == stroke.tx());
        let tail = last.map_or(&[][..], |o| &o.tail[..]);
        let q = QUANTA_PER_MU as f64;
        let predicted = last.and_then(|o| o.predicted.first()).map(|p| [p.x * q, p.y * q]);
        if let Some(o) = &mut s.overlay
            && let Err(e) = o.update_parts(gpu, chain.stable_vertices(), tail, chain.evaluator().tolerance(), predicted)
        {
            s.overlay = None;
            s.failed = Some(e.to_string());
        }
    }

    /// Pen-up (`StrokeSession::seal`): the sealed stroke's whole final chain (after the Hand's
    /// flush) drawn into its overlay, with no provisional tail or predicted tip, and nothing more
    /// fed until its tiles dry.
    pub fn seal(&mut self, gpu: &Gpu, sealed: &SealedStroke, erase: bool, room: u64) {
        let Some(s) = self.entry(gpu, sealed.tx, erase, room) else { return };
        if s.sealed {
            return;
        }
        s.sealed = true;
        if let Some(o) = &mut s.overlay
            && let Err(e) = o.update_parts(gpu, &sealed.chain, &[], sealed.tolerance, None)
        {
            s.overlay = None;
            s.failed = Some(e.to_string());
        }
    }

    /// A stroke sealed at the per-stroke limit, continued or not (`StrokeEvent::Continued`,
    /// `StrokeEvent::Ended`): its whole final chain drawn, at `tolerance`, its brush's.
    pub fn continued(&mut self, gpu: &Gpu, event: &StrokeEvent, tolerance: fantasymapcraft_base::Mu, erase: bool, room: u64) {
        let (StrokeEvent::Continued { sealed, chain, .. } | StrokeEvent::Ended { sealed, chain, .. }) = event else { return };
        let Some(s) = self.entry(gpu, *sealed, erase, room) else { return };
        if s.sealed {
            return;
        }
        s.sealed = true;
        if let Some(o) = &mut s.overlay
            && let Err(e) = o.update_parts(gpu, chain, &[], tolerance, None)
        {
            s.overlay = None;
            s.failed = Some(e.to_string());
        }
    }

    /// Notes `layer`, the user layer strokes paint into now, as the layer of every wet stroke not
    /// noted yet (a stroke begun this frame); whether a wet stroke paints into another (the layer
    /// changed while it dried: its ink belongs to another run).
    pub fn note_layer(&mut self, layer: fantasymapcraft_doc::LayerId) -> bool {
        for s in &mut self.strokes {
            s.layer.get_or_insert(layer);
        }
        self.strokes.iter().any(|s| s.layer != Some(layer))
    }

    /// Escape: stroke `tx` withdrawn, drawn no more.
    pub fn cancel(&mut self, tx: TxId) {
        self.strokes.retain(|s| s.tx != tx);
    }

    /// Notes which strokes `view` holds, the first time the canvas sees it, from `state`; drops
    /// the strokes that are gone, and notes which are no longer pending.
    pub fn note_view(&mut self, view: ViewId, state: &dyn Fn(TxId) -> StrokeState) {
        let states: Vec<StrokeState> = self.strokes.iter().map(|s| state(s.tx)).collect();
        let mut keep = states.iter().map(|s| *s != StrokeState::Gone);
        self.strokes.retain(|_| keep.next().unwrap_or(true));
        let states: Vec<StrokeState> = states.into_iter().filter(|s| *s != StrokeState::Gone).collect();
        for (s, st) in self.strokes.iter_mut().zip(&states) {
            s.pending = *st != StrokeState::Committed;
        }
        if !self.holds.contains_key(&view) {
            let held =
                self.strokes.iter().zip(&states).filter(|(_, st)| matches!(st, StrokeState::Applied | StrokeState::Committed)).map(|(s, _)| s.tx).collect();
            self.holds.insert(view, held);
        }
    }

    /// The first contribution a tile drawn from `view` takes: how many of the wet strokes, from the
    /// first, that view holds.
    pub fn first_for(&self, view: ViewId) -> u32 {
        let Some(held) = self.holds.get(&view) else { return 0 };
        self.strokes.iter().take_while(|s| held.contains(&s.tx)).count() as u32
    }

    /// Drops the strokes no longer pending that every tile on screen (drawn from `shown`) holds.
    /// The views that lack one of them come back: a tile kept from one of those (off screen) must
    /// not be shown again, or the stroke would be missing there.
    pub fn retire(&mut self, shown: &BTreeSet<ViewId>) -> BTreeSet<ViewId> {
        let holds = &self.holds;
        let done = |s: &Drying| !s.pending && shown.iter().all(|v| holds.get(v).is_some_and(|h| h.contains(&s.tx)));
        let gone: Vec<TxId> = self.strokes.iter().filter(|s| done(s)).map(|s| s.tx).collect();
        if gone.is_empty() {
            return BTreeSet::new();
        }
        self.strokes.retain(|s| !gone.contains(&s.tx));
        let lacking = self.holds.iter().filter(|(_, held)| gone.iter().any(|t| !held.contains(t))).map(|(v, _)| *v).collect();
        if self.strokes.is_empty() {
            self.holds.clear();
        }
        lacking
    }

    /// Forgets what the views no tile is drawn from (`kept`, and the newest) held.
    pub fn forget_views(&mut self, kept: &BTreeSet<ViewId>) {
        self.holds.retain(|v, _| kept.contains(v));
    }

    /// The quanta each capsule of every wet stroke covers (its box grown by its radii), each
    /// `[x0, y0, x1, y1]`: the tiles they cross are drawn split.
    pub fn covered(&self) -> Vec<[f64; 4]> {
        let segments = self.strokes.iter().filter_map(|s| s.overlay.as_ref()).flat_map(|o| o.stable_segments().iter().chain(o.tail_segments()));
        segments
            .map(|s| {
                let r = s.r0.max(s.r1);
                [s.a[0].min(s.b[0]) - r, s.a[1].min(s.b[1]) - r, s.a[0].max(s.b[0]) + r, s.a[1].max(s.b[1]) + r]
            })
            .collect()
    }

    /// Why a stroke is not drawn wet, if one is not.
    pub fn failure(&self) -> Option<&str> {
        self.strokes.iter().find_map(|s| s.failed.as_deref().or(s.overlay.is_none().then_some("")))
    }

    /// The frame's contributions, in admission order: an Add in `colour` (premultiplied), a Sea
    /// stroke erasing.
    pub fn contributions(&self, colour: [u8; 4]) -> Result<Contributions<'_>, String> {
        let mut out = Contributions { wet: Vec::new(), overlays: Vec::new(), whole: true };
        for s in &self.strokes {
            let Some(o) = &s.overlay else {
                out.whole = false;
                continue;
            };
            let mode = serde_json::from_value(serde_json::json!(if s.erase { "remove" } else { "add" })).map_err(|e| e.to_string())?;
            out.wet.push(Wet::new(s.id, mode, if s.erase { [0; 4] } else { colour }).map_err(|e| e.to_string())?);
            out.overlays.push(o);
        }
        Ok(out)
    }
}
