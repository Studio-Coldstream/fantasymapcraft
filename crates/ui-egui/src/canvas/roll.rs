//! The rolled paper on the canvas (D239 RP2e; D26: the roll is always shown). The tiles draw the
//! sheet flat; over them, where a roll has moved the paper, the canvas lays the same rolled view the
//! exports draw (`render::rolled::draw_over`): the paper curled up and the table where it was,
//! opaque, and the shadow on the sheet beside it. The flat part of the sheet stays the tiles' own.
//!
//! **Off the frame.** A [`Worker`] makes the rolled sheet's mesh, the flat picture of the paper the
//! roll shows (a list of its own: what is rolled up may lie off screen) and the view over it, once the
//! tiles on screen are drawn. One at a time: one whose map, zoom or paper changed is cancelled, and the
//! next starts once it has ended. Meanwhile the picture before stays, in its place on the map; before
//! the first, the tiles show the sheet flat. The mesh is kept while the paper stays as it is.
//!
//! **What a picture covers.** The part of the page on screen and an eighth more each way, so a small
//! pan draws nothing again; where the rolls neither show nor darken anything, nothing.
//!
//! **Looking under it** (D26). What the roll hides can be neither seen nor edited where it is drawn:
//! a press there, or a tap of Space with the cursor there, does nothing and says so, and a stroke
//! that goes there ends where it goes out of sight ([`Roll::hides`]). With the peek on ([`Roll::peek`], the View menu's and the Paper sheet's *Look
//! under the rolled paper*) the roll is not drawn, and the flat sheet is seen and edited whole.
//!
//! **Beyond the map** (D330). Where the map lies whole on its paper the rolls stand past its page, and with them the picture: from the
//! page's edge on it is all this picture's, paper, roll and table, and on the page only the shadow. Nothing is hidden, so nothing is refused
//! and there is nothing to look under.
//!
//! **Counted** with the canvas's caches: the mesh, the picture shown, and while one is drawn the
//! working memory it was allowed: at most a [`SHARE`]th of the allowance, or what making the mesh
//! takes when there is none yet (not started where that does not fit). A view that does not fit is
//! drawn coarser, which the canvas says; one that fits at no size is not drawn, said too (rule 15).

use std::sync::Arc;

use egui::{Color32, Painter, Pos2, Rect, TextureHandle};
use fantasymapcraft_base::Explain;
use fantasymapcraft_base::parallel::Threads;
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_derive::{
    Budget, CancelToken, LeaveOut, MAX_RASTER_SIDE, NoProgress, Pixels, RolledPaper, Work,
    rolled::{beyond, making_bytes, mesh_bytes, no_room},
    rolled_paper,
};
use fantasymapcraft_doc::PaperSheet;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_render::rolled::{MAX_ROLLED_PIXELS, Over, Picture, Surface, Zone, draw_bytes, draw_over, front_area, over_area};

use super::tiles::{Dim, Given, draw_given, texture};
use super::{Canvas, Scene, TILE_BYTES, lane};
use crate::i18n::{message, tr, trf};
use crate::jobs::Worker;

/// The share of the canvas's cache allowance a picture being drawn may work in (one over this).
const SHARE: u64 = 3;

/// The most threads a picture is drawn on.
const THREADS: usize = 4;

/// The bytes a flat picture's pixel holds while it is drawn: its own, and its renderer's.
const FLAT_PIXEL: u64 = 12;

/// How many times a view is made coarser by half to fit before it is given up.
const COARSER: u32 = 6;

/// What an edit where the roll hides the map is told: how to reach it. `chord` is the peek's key.
pub(super) fn hidden_said(chord: Option<String>) -> String {
    let chord = chord.unwrap_or_default();
    if chord.is_empty() {
        return tr("The rolled paper hides the map here. Turn on Look under the rolled paper in the View menu to work under it.").to_owned();
    }
    trf("The rolled paper hides the map here. Press {chord} to look under it.", &[("chord", &chord)])
}

/// What a picture is drawn for: the paper and page it rolls, what the tiles draw (their
/// generation), the window (within the page) and the quanta a pixel has, and the table's colour.
#[derive(Clone, PartialEq)]
struct Key {
    paper: PaperSheet,
    page: GridRect,
    generation: u64,
    window: GridRect,
    pixel: i64,
    table: [u8; 3],
}

impl Key {
    /// Whether a picture of `self` still serves `wanted`, which shows `seen` of the page.
    fn serves(&self, wanted: &Key, seen: GridRect) -> bool {
        self.window.contains(seen.min()) && self.window.contains(seen.max()) && Key { window: wanted.window, ..self.clone() } == *wanted
    }
}

/// Where a view hides the flat sheet: a bit a pixel, set where it is opaque.
#[derive(Default)]
struct Hidden {
    width: usize,
    height: usize,
    bits: Vec<u64>,
}

impl Hidden {
    fn of(p: &Pixels) -> Hidden {
        let bits = p.rgba().chunks(64 * 4).map(|w| w.chunks(4).enumerate().fold(0, |b, (i, c)| b | u64::from(c.get(3) == Some(&255)) << i)).collect();
        Hidden { width: p.width() as usize, height: p.height() as usize, bits }
    }

    /// Whether the pixel over `p`, a share of the view each way, hides what is under it.
    fn holds(&self, p: [f64; 2]) -> bool {
        if !p.iter().all(|v| (0.0..1.0).contains(v)) {
            return false;
        }
        let i = (p[1] * self.height as f64) as usize * self.width + (p[0] * self.width as f64) as usize;
        self.bits.get(i / 64).is_some_and(|b| b >> (i % 64) & 1 == 1)
    }
}

/// A view drawn: its pixels and where they lie on the page (none where the roll shows nothing), and
/// whether it is coarser than asked.
struct Drawn {
    view: Option<(Pixels, GridRect)>,
    hidden: Hidden,
    coarser: bool,
}

/// A rolled sheet's mesh, kept for its paper and page; `None` when that paper cannot be rolled.
type Mesh = Option<Arc<RolledPaper>>;

/// What a worker hands back: the mesh it made or was given, and the view.
type Outcome = Result<(Mesh, Drawn), String>;

/// The picture shown.
struct Shown {
    key: Key,
    view: Option<(TextureHandle, GridRect)>,
    hidden: Hidden,
    coarser: bool,
    /// Tests: the view's pixels, kept when the canvas keeps its tiles' ([`Canvas::keep_tile_copies`]).
    copy: Option<Pixels>,
}

/// The canvas's rolled paper (see the [module](self) docs).
#[derive(Default)]
pub(super) struct Roll {
    mesh: Option<(PaperSheet, GridRect, Mesh)>,
    shown: Option<Shown>,
    running: Option<(Key, Worker<Outcome>)>,
    /// A cancelled worker, until it has ended.
    stopping: Option<Worker<Outcome>>,
    /// What the worker under way or stopping was allowed, in bytes.
    allowed: u64,
    /// What could not be drawn, and why: not tried again until it changes.
    failed: Option<(Key, String)>,
    /// What was wanted last frame and is not shown yet.
    wanted: bool,
    /// Whether the user looks under the roll: it is not drawn, and the flat sheet is edited whole.
    pub peek: bool,
    /// Pictures drawn (tests).
    pub drawn: u64,
}

fn held_by(mesh: &RolledPaper) -> u64 {
    let m = &mesh.mesh;
    ((m.positions.len() + m.normals.len()) * 24 + m.flat.len() * 16 + m.triangles.len() * 12) as u64
}

impl Roll {
    /// The bytes it holds, and those the worker under way may work in.
    pub fn bytes(&self) -> u64 {
        let mesh = self.mesh.as_ref().and_then(|(_, _, m)| m.as_deref()).map_or(0, held_by);
        let shown = self.shown.as_ref().and_then(|s| s.view.as_ref()).map_or(0, |(t, _)| t.size().iter().fold(4, |b, &n| b * n as u64));
        let hidden = self.shown.as_ref().map_or(0, |s| s.hidden.bits.len() as u64 * 8);
        mesh + shown + hidden + self.allowed
    }

    /// Its picture is gone with the graphics device: it is drawn again.
    pub(super) fn forget_picture(&mut self) {
        self.shown = None;
    }

    /// Whether a worker is busy, or a picture wanted and not started yet.
    pub fn working(&self) -> bool {
        self.running.is_some() || self.stopping.is_some() || self.wanted
    }

    /// What its drawing does not show as asked, in the user's words; nothing while the user looks
    /// under it.
    pub fn notice(&self) -> Option<String> {
        if self.peek {
            return None;
        }
        if let Some((_, why)) = &self.failed {
            return Some(format!("{} {why}", tr("The rolled paper could not be drawn here, so the sheet is shown flat:")));
        }
        let coarser = self.shown.as_ref().is_some_and(|s| s.coarser && s.view.is_some());
        coarser.then(|| tr("The rolled paper is drawn coarser than the map: there is no room for a finer picture.").to_owned())
    }

    /// Why it is not drawn, when that is final.
    pub fn failure(&self) -> Option<&str> {
        self.failed.as_ref().filter(|_| !self.peek).map(|(_, why)| why.as_str())
    }

    fn take(&mut self, ctx: &egui::Context, copies: bool) {
        if self.stopping.as_ref().is_some_and(|w| w.poll().is_some()) {
            self.stopping = None;
            self.allowed = 0;
        }
        let Some(done) = self.running.as_ref().and_then(|(_, w)| w.poll()) else { return };
        let Some((key, _)) = self.running.take() else { return };
        self.allowed = 0;
        match done.and_then(|r| r) {
            Ok((mesh, drawn)) => {
                self.failed = mesh.is_none().then(|| (key.clone(), tr("its shape cannot be worked out.").to_owned()));
                self.mesh = Some((key.paper.clone(), key.page, mesh));
                let copy = drawn.view.as_ref().filter(|_| copies).map(|(p, _)| p.clone());
                let view = drawn.view.map(|(p, area)| (texture(ctx, "rolled paper".to_owned(), &p), area));
                self.drawn += 1;
                self.shown = Some(Shown { key, view, hidden: drawn.hidden, coarser: drawn.coarser, copy });
            }
            Err(why) => {
                self.shown = None;
                self.failed = Some((key, why));
            }
        }
    }

    /// Cancels the worker under way when `stale` says so of what it draws.
    fn cancel_if(&mut self, stale: impl FnOnce(&Key) -> bool) {
        if self.running.as_ref().is_some_and(|(k, _)| stale(k))
            && let Some((_, w)) = self.running.take()
        {
            w.cancel();
            self.stopping = Some(w);
        }
    }

    /// For the canvas after this one (a map opened, closed or replaced): only the worker still
    /// running, cancelled and counted until it ends.
    fn retire(&mut self) -> Roll {
        self.cancel_if(|_| true);
        Roll { stopping: self.stopping.take(), allowed: self.allowed, ..Roll::default() }
    }

    /// Whether the roll drawn hides the flat sheet at the map point `p` (map units).
    pub fn hides(&self, p: [f64; 2]) -> bool {
        let Some(Shown { view: Some((_, area)), hidden, .. }) = self.shown.as_ref().filter(|_| !self.peek) else { return false };
        let (Ok(p), lo, hi) = (GridPoint::from_mu(Mu(p[0]), Mu(p[1])), area.min(), area.max()) else { return false };
        let share = |v: i64, lo: i64, hi: i64| (v as f64 - lo as f64) / (hi as f64 - lo as f64);
        hidden.holds([share(p.x, lo.x, hi.x), share(p.y, lo.y, hi.y)])
    }

    /// Lets everything go: the paper lies flat.
    fn clear(&mut self) {
        self.cancel_if(|_| true);
        self.mesh = None;
        self.shown = None;
        self.failed = None;
        self.wanted = false;
        self.peek = false;
    }
}

/// The least rectangle that holds both.
fn hull(a: GridRect, b: GridRect) -> GridRect {
    let (lo, hi) = (GridPoint::new(a.min().x.min(b.min().x), a.min().y.min(b.min().y)), GridPoint::new(a.max().x.max(b.max().x), a.max().y.max(b.max().y)));
    GridRect::new(lo, hi)
}

/// `r` rounded out to whole multiples of `q`.
fn on_pixels(r: GridRect, q: i64) -> GridRect {
    let down = |v: i64| v.div_euclid(q).saturating_mul(q);
    let up = |v: i64| v.saturating_add(q - 1).div_euclid(q).saturating_mul(q);
    GridRect::new(GridPoint::new(down(r.min().x), down(r.min().y)), GridPoint::new(up(r.max().x), up(r.max().y)))
}

/// `r`'s size in pixels of `q` quanta.
fn pixels_of(r: GridRect, q: i64) -> Option<[u32; 2]> {
    let side = |a: i64, b: i64| u32::try_from((b - a) / q).ok().filter(|n| (1..=MAX_RASTER_SIDE).contains(n));
    Some([side(r.min().x, r.max().x)?, side(r.min().y, r.max().y)?])
}

/// What a view is drawn within.
struct Limits {
    /// Working memory, in bytes.
    allowed: u64,
    /// The longest side of a texture.
    side: u32,
}

/// The worker's part: the mesh, unless it is given, and the view of it `key` asks for.
fn work_out(
    owned: &lane::Owned,
    given: &Given,
    (leave, dim): (&LeaveOut, Option<Dim>),
    key: &Key,
    mesh: Option<Mesh>,
    limits: &Limits,
    cancel: &CancelToken,
) -> Outcome {
    let scene = owned.scene();
    let threads = Threads(std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, THREADS)));
    let little = || tr("there is too little memory left for it.").to_owned();
    // A mesh given is the canvas's, counted there; one made here (within what was allowed for it) is
    // beside the view.
    let mut allowed = limits.allowed;
    let mesh = match mesh {
        Some(m) => m,
        None => {
            allowed = allowed.saturating_sub(mesh_bytes(key.page));
            let mut work = Work::new(Budget::default(), cancel, &NoProgress);
            rolled_paper(scene.map, &threads, &mut work).map_err(|e| message(&e.message()))?.map(Arc::new)
        }
    };
    let nothing = |mesh: Mesh| Ok((mesh, Drawn { view: None, hidden: Hidden::default(), coarser: false }));
    let Some(rolled) = mesh.clone() else { return nothing(mesh) };
    let m = &rolled.mesh;
    let surface = Surface { positions: &m.positions, flat: &m.flat, normals: &m.normals, triangles: &m.triangles, rim: &m.rim };
    let zones: Vec<Zone> = rolled.starts.iter().map(|&(origin, outward)| Zone { origin, outward }).collect();
    let Some(seen) = over_area(&surface, &zones, key.window) else { return nothing(mesh) };
    let front = front_area(&surface, &zones, seen, key.page);
    for halved in 0..=COARSER {
        let q = key.pixel.saturating_mul(1 << halved);
        let area = on_pixels(seen, q);
        // A pixel more each way: the picture is sampled between its pixels' centres.
        let flat = front.map(|f| on_pixels(GridRect::new(GridPoint::new(f.min().x - q, f.min().y - q), GridPoint::new(f.max().x + q, f.max().y + q)), q));
        let (Some([w, h]), Some(flat_size)) = (pixels_of(area, q), flat.map_or(Some([0, 0]), |f| pixels_of(f, q))) else { continue };
        let count = |[w, h]: [u32; 2]| u64::from(w) * u64::from(h);
        let (view, under) = (count([w, h]), count(flat_size));
        if w.max(h) > limits.side || view > MAX_ROLLED_PIXELS || draw_bytes(view).saturating_add(under.saturating_mul(FLAT_PIXEL)) > allowed {
            continue;
        }
        let picture = match flat {
            // What the list does not draw as asked, the tiles' own say.
            Some(f) => Some((draw_given(scene, given, (leave, dim), f, flat_size[0], flat_size[1], cancel)?.0, f)),
            None => None,
        };
        let picture = picture.as_ref().map(|(pixels, area)| Picture { pixels, area: *area });
        let over = Over { zones: &zones, table: key.table };
        let drawn = draw_over(&surface, picture.as_ref(), rolled.back, over, (area, [w, h]), &threads, cancel).map_err(|e| message(&e.message()))?;
        let hidden = Hidden::of(&drawn);
        return Ok((mesh, Drawn { view: Some((drawn, area)), hidden, coarser: halved > 0 }));
    }
    Err(little())
}

impl Canvas {
    /// The rolled paper's frame: what its worker finished taken, the next started once the tiles on
    /// screen are drawn, and the picture painted over the tiles, within the page's rectangle `sheet`.
    pub(super) fn roll_frame(&mut self, painter: &Painter, scene: Scene<'_>, sheet: Rect, table: Color32) {
        let ctx = painter.ctx().clone();
        self.roll.take(&ctx, self.copies);
        let Some(paper) = scene.map.paper().filter(|p| p.surface.is_some() && !no_room(scene.map)) else {
            self.roll.clear();
            return;
        };
        // With the paper beyond a map that lies whole on it (D330): what is seen of it, and what is wound up.
        let page = beyond(scene.map).map_or(scene.map.meta().extent, |b| hull(b.seen, b.sheet));
        let on = self.on_screen();
        let seen = on.area().filter(|a| a.intersects(&page)).and_then(|a| {
            let (lo, hi) = (a.min(), a.max());
            let (p0, p1) = (page.min(), page.max());
            let r = [lo.x.max(p0.x), lo.y.max(p0.y), hi.x.min(p1.x), hi.y.min(p1.y)];
            (r[0] < r[2] && r[1] < r[3]).then(|| GridRect::new(GridPoint::new(r[0], r[1]), GridPoint::new(r[2], r[3])))
        });
        let Some(seen) = seen else {
            // The page is off screen: what is kept stays for when it comes back.
            self.roll.wanted = false;
            return;
        };
        let per_pixel = fantasymapcraft_base::QUANTA_PER_MU as f64 / (self.shown_scale * f64::from(ctx.pixels_per_point()));
        let pixel = (per_pixel.round().min(1e12) as i64).max(1);
        let (mx, my) = ((seen.max().x - seen.min().x) / 8, (seen.max().y - seen.min().y) / 8);
        let window = GridRect::new(
            GridPoint::new((seen.min().x - mx).max(page.min().x), (seen.min().y - my).max(page.min().y)),
            GridPoint::new((seen.max().x + mx).min(page.max().x), (seen.max().y + my).min(page.max().y)),
        );
        let [r, g, b, _] = table.to_array();
        let key = Key { paper: paper.clone(), page, generation: self.generation, window, pixel, table: [r, g, b] };
        self.roll.cancel_if(|k| !k.serves(&key, seen));
        let served = |k: &Key| k.serves(&key, seen);
        let shown = self.roll.shown.as_ref().is_some_and(|s| served(&s.key));
        let failed = self.roll.failed.as_ref().is_some_and(|(k, _)| served(k));
        if !failed {
            self.roll.failed = None;
        }
        // While the user looks under it, nothing is drawn; a picture kept shows what is there now, so
        // one from before an edit goes.
        if self.roll.peek && beyond(scene.map).is_none() {
            if !shown {
                self.roll.shown = None;
            }
            self.roll.wanted = false;
            return;
        }
        self.roll.wanted = !shown && !failed && self.roll.running.is_none();
        // The tiles first: they are what is worked on, and their list and pixels come and go meanwhile.
        if self.roll.wanted && self.roll.stopping.is_none() && !self.coast_hold && self.tiles_settled().is_ok() {
            self.start_roll(scene, key, &ctx);
        }
        if let Some(said) = self.roll.notice().filter(|n| !self.notices.iter().any(|t| t.text == *n)) {
            self.notices.push(said.into());
        }
        if let Some((t, area)) = self.roll.shown.as_ref().and_then(|s| s.view.as_ref()) {
            let at = |p: GridPoint| {
                let (Mu(x), Mu(y)) = p.to_mu();
                on.screen([x, y])
            };
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let clip = painter.clip_rect().intersect(sheet);
            painter.with_clip_rect(clip).image(t.id(), Rect::from_min_max(at(area.min()), at(area.max())), whole, Color32::WHITE);
        }
    }

    /// What the canvas keeps however little room there is for more: what is beside its tiles, the
    /// navigator's picture and the tiles on screen.
    pub(crate) fn kept_on_screen(&self) -> u64 {
        let tiles = if self.route.is_gpu() { 0 } else { self.on_screen.len() as u64 * TILE_BYTES };
        self.kept_beside().saturating_add(self.overview_bytes()).saturating_add(tiles)
    }

    /// The canvas may hold `bytes` in all. The roll goes when it does not fit there beside what is on
    /// screen, to be drawn again in what is left; with more room than before, what did not fit is
    /// tried again.
    pub(super) fn fit_roll(&mut self, bytes: u64) {
        if bytes > self.allowance {
            self.roll.failed = None;
        } else if bytes < self.allowance && self.roll.bytes() > 0 && self.kept_on_screen() > bytes {
            self.roll.cancel_if(|_| true);
            self.roll.mesh = None;
            self.roll.shown = None;
        }
    }

    /// Takes over the roll's worker and the tile lane's batches still running for the canvas `old` this one replaces, and whether
    /// tests read its tiles.
    pub(crate) fn succeed(&mut self, mut old: Canvas) {
        self.copies = old.copies;
        self.roll = old.roll.retire();
        self.lane = old.lane.retire(old.map_bytes);
    }

    fn start_roll(&mut self, scene: Scene<'_>, key: Key, ctx: &egui::Context) {
        let kept = self.roll.mesh.take().filter(|(p, page, _)| *p == key.paper && *page == key.page);
        let mesh = kept.as_ref().map(|(_, _, m)| m.clone());
        self.roll.mesh = kept;
        // Beside it stays what is on screen: the tiles off screen are drawn again when needed.
        self.roll.allowed = 0;
        let room = self.allowance.saturating_sub(self.kept_on_screen());
        // Making the mesh takes the most, so it is started only where that fits.
        let making = if mesh.is_none() { making_bytes(&key.paper, key.page) } else { 0 };
        if making > room {
            self.roll.wanted = false;
            self.roll.shown = None;
            self.roll.failed = Some((key, tr("there is too little memory left for it.").to_owned()));
            return;
        }
        let allowed = (self.allowance / SHARE).min(room).max(making);
        self.roll.allowed = allowed;
        self.trim();
        // The lands drawn without a treatment still being worked out are drawn again once it comes.
        self.coasts.drawn(scene.map, key.page);
        let (owned, given, leave, dim) = (lane::Owned::of(scene), self.given(), self.leave_out.clone(), self.dim);
        let side = u32::try_from(ctx.input(|i| i.max_texture_side)).unwrap_or(MAX_RASTER_SIDE);
        let asked = key.clone();
        let started = Worker::start_waking("rolled paper", ctx.clone(), move |cancel| {
            work_out(&owned, &given, (&leave, dim), &asked, mesh, &Limits { allowed, side }, cancel)
        });
        self.roll.wanted = false;
        match started {
            Ok(w) => self.roll.running = Some((key, w)),
            Err(why) => {
                self.roll.allowed = 0;
                self.roll.failed = Some((key, why));
            }
        }
    }
}

impl Canvas {
    /// Ends the stroke under way where it goes under the rolled paper (`p`), at its last sample in
    /// sight: what cannot be seen is not painted. The rest of the press does nothing.
    pub(super) fn ends_under_roll(&mut self, p: [f64; 2], pens: &mut Vec<super::brush::Pen>) -> bool {
        let ends = self.roll.hides(p);
        if ends {
            pens.push(super::brush::Pen::Up(None));
            self.swallow = self.gesture.take() == Some(super::Gesture::Pointer);
        }
        ends
    }

    /// Whether the user looks under the rolled paper ([`Roll::peek`]).
    pub(crate) fn peeks(&self) -> bool {
        self.roll.peek
    }

    pub(crate) fn set_peek(&mut self, on: bool) {
        self.roll.peek = on;
    }

    /// Tests: the rolled paper's picture shown (kept while [`Canvas::keep_tile_copies`] is on): where
    /// it lies on the map, its pixels and how many were drawn so far. `None` when none is shown.
    #[doc(hidden)]
    pub fn rolled_picture(&self) -> Option<(GridRect, &Pixels, u64)> {
        let s = self.roll.shown.as_ref()?;
        Some((s.view.as_ref()?.1, s.copy.as_ref()?, self.roll.drawn))
    }

    /// Tests: the bytes the rolled paper holds.
    #[doc(hidden)]
    pub fn rolled_bytes(&self) -> u64 {
        self.roll.bytes()
    }
}
