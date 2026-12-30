//! Memory for what the canvas works out beside the frames and the session does not know of: the hit index's build and the
//! Biome brush's rough edge (#344, #1002). Each piece reserves what it may take, and counts the map it reads, on the session
//! before it starts ([`Session::reserve_for_host`]), and holds both until it has ended: one that was cancelled, its map edited
//! meanwhile or the tool put away, is counted as long as it runs. At most [`MOST`] of a kind run, the cancelled ones among them;
//! the next waits. Where there is no room, none starts, and whoever asked says so.

use fantasymapcraft_doc::Map;
use fantasymapcraft_engine::{HostWatch, HostWork, Session};

use super::Editor;

/// The most pieces of a kind under way: the newest, and one before it that has not ended yet.
const MOST: usize = 2;

/// What is worked out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    HitIndex,
    RoughStroke,
    Crop,
}

/// Why a piece does not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotNow {
    /// [`MOST`] of its kind have not ended: it is to be asked again.
    Waits,
    /// It would take the session past its budget.
    NoRoom,
}

struct Out {
    kind: Kind,
    watch: HostWatch,
    /// Which map it is of ([`Editor::adoptions`]), and what that took: once its session is gone, no other counts it.
    adoption: u64,
    map: u64,
}

/// The pieces under way.
#[derive(Default)]
pub(crate) struct Beside(Vec<Out>);

impl Beside {
    fn reserve(&mut self, session: &mut Session, adoption: u64, kind: Kind, (map, bytes): (&Map, u64), caches: u64) -> Result<HostWork, NotNow> {
        self.0.retain(|o| o.watch.running());
        if self.0.iter().filter(|o| o.kind == kind).count() >= MOST {
            return Err(NotNow::Waits);
        }
        let work = session.reserve_for_host(map, bytes, caches).map_err(|_| NotNow::NoRoom)?;
        self.0.push(Out { kind, watch: work.watch(), adoption, map: session.memory().committed });
        Ok(work)
    }

    /// Whether any has not ended.
    pub(crate) fn running(&self) -> bool {
        self.0.iter().any(|o| o.watch.running())
    }

    /// What those of the map of `adoption` reserved on its session.
    fn reserved(&self, adoption: u64) -> u64 {
        self.0.iter().filter(|o| o.adoption == adoption).map(|o| o.watch.bytes()).fold(0, u64::saturating_add)
    }

    /// What those of maps closed since hold.
    fn outliving(&self, adoption: u64) -> u64 {
        let of = |o: &Out| if o.watch.running() { o.watch.bytes().saturating_add(o.map) } else { 0 };
        self.0.iter().filter(|o| o.adoption != adoption).map(of).fold(0, u64::saturating_add)
    }
}

impl Editor {
    /// Starts the hit index's build the canvas asked for on its last frame, if any. Before this frame's allowances are set, so
    /// that they leave what is reserved for it.
    pub(crate) fn start_hit_index(&mut self, map: &Map, view: fantasymapcraft_derive::ViewId, look: &fantasymapcraft_pack::Look) {
        if self.canvas.select.refused_beside.is_some_and(|kept| self.caches_kept() < kept) {
            self.canvas.select.try_again();
        }
        let map_bytes = self.session.memory().committed;
        let Some([least, most]) = self.canvas.select.wants_build(map_bytes) else { return };
        let work = self.reserve_beside(Kind::HitIndex, map, most).or_else(|why| match why {
            // In what there is, if that may do: the build keeps to it.
            NotNow::NoRoom => {
                let free = self.session.cache_allowance().saturating_sub(self.caches_kept());
                if free >= least { self.reserve_beside(Kind::HitIndex, map, free.min(most)) } else { Err(why) }
            }
            NotNow::Waits => Err(why),
        });
        self.canvas.select.refused_beside = matches!(work, Err(NotNow::NoRoom)).then(|| self.caches_kept());
        let packs = self.session.packs().to_vec();
        let fonts = self.session.fonts().unwrap_or_else(|_| fantasymapcraft_derive::Fonts::none());
        let scene = crate::canvas::Scene { map, view, look, packs: &packs, fonts, gpu: None };
        self.canvas.select.start_build(&scene, map_bytes, work);
    }

    /// Reserves `bytes` for a piece of `kind` that reads `map`, the open map at whatever view.
    pub(crate) fn reserve_beside(&mut self, kind: Kind, map: &Map, bytes: u64) -> Result<HostWork, NotNow> {
        let caches = self.caches_kept();
        self.beside.reserve(&mut self.session, self.adoptions, kind, (map, bytes), caches)
    }

    /// What the caches hold that does not give way: what the canvas keeps past what is on screen does.
    fn caches_kept(&self) -> u64 {
        self.cached_bytes().saturating_sub(self.canvas.bytes()).saturating_add(self.canvas.kept_on_screen())
    }

    /// What the engine's batches out and the pieces beside the frames have reserved of the open map's session.
    pub(crate) fn reserved_out(&self) -> u64 {
        self.session.work_reserved().saturating_add(self.beside.reserved(self.adoptions))
    }

    /// How many pieces have not ended, and what they reserved (tests).
    #[doc(hidden)]
    pub fn work_beside(&self) -> (usize, u64) {
        let out = self.beside.0.iter().filter(|o| o.watch.running());
        out.fold((0, 0), |(n, bytes), o| (n + 1, bytes.saturating_add(o.watch.bytes())))
    }

    /// What pieces still under way of maps closed since hold.
    pub(crate) fn outliving_bytes(&self) -> u64 {
        self.beside.outliving(self.adoptions)
    }
}
