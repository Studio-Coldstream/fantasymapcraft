//! Selecting on the canvas (R5 V2c; the V2 brief §3, C2, C6; D157): hover, click, Shift-click,
//! a box, Escape, the selection's outlines (a name's is a box round it, never over its letters) and tag, and pruning. What is hit and what a box holds
//! are `tools::interact::select`'s, the code `object.at` and `object.within` run (C3), with the
//! canvas's tolerance: 4 points at the view's scale.
//!
//! **The index on a worker.** A hit index costs about what one tile's display list does (#337:
//! derive's whole-map realm and water-line work), seconds on a large coast, so it is built on a
//! [`Worker`] from a snapshot of the map, look and packs, never on the frame. It serves one key:
//! the session's view, the digest of its look and packs ([`Inputs::digest`], computed once per
//! view, never per pointer event) and an area. The area is the view rounded out to a grid of half
//! its longer side and kept to the map, so a pan inside it and a zoom in reuse it, and a pan or
//! zoom out past it builds anew. Only the newest key is built: a build that no longer serves is
//! dropped, which cancels it, and one index is kept, with the one before it until the next is there: where only symbols changed
//! it is made of that one ([`HitIndex::followed`]). Builds run only with Select in hand. What it
//! holds is counted with the caches, and the tiles' allowance is what is left beside it.
//!
//! **The pending path.** While the index for the view is not built, pointer selection pauses:
//! hover shows nothing, a click or Space at the cursor selects nothing, and the status line says
//! "Finding objects on the map…"; Escape stops the build (a click on the map starts it again).
//! A drag press made while it builds is held instead (#533): the status line says "Getting the
//! selection ready…", and the move or box is replayed once the index serves the view — a changed
//! selection or view, tool change, focus loss, Escape, or a build that stops drops it, said.
//! Lassos are refused while building, with a request to draw again once ready. A
//! build refused for its budget pauses it there and says so. A box's containment runs on a worker
//! too (a line or realm checked whole can take seconds); Escape stops it and the selection stays.
//! It starts only on the committed view, so the snapshot it reads is the map the session pins for
//! it, and waits, saying why, while edits are pending, while its index is built, or while
//! [`MAX_STOPPED`] stopped boxes still run. What its worker holds (the index, the extents with the
//! most the query can add, the pinned map) is counted until it exits, though the box is stopped
//! (Escape, a newer gesture, an edit making its view obsolete) or the canvas reset (the editor
//! keeps it then: [`Select::retire`]). Every gesture bumps a generation, and a box's result applies
//! only to the gesture that drew it, so an older box never overwrites a newer click.
//!
//! **Gestures** (D157, D159 with D343's exception). Select is the default tool. A click selects the topmost unlocked
//! object of the active core layer that is seen under the pointer (a town under a realm's wash, not a tree under the title box or a
//! name: what is drawn over it there is taken then), or, when that layer has none there, the
//! topmost unlocked object of any other, or clears the selection on empty map. Two things a click does not take (D365), and says how they are
//! picked: land outside its own tab ([`land`]), which a box, Ctrl A, Layers and Search take as ever; and what lies under a locked thing that is seen
//! there. Shift adds or
//! removes it, by the same rule; hover names what a click would select. One in another core layer
//! enters that layer (D21), and the layers holding selected objects get a dot
//! on their tabs (Q3). A drag starting on empty map or on the ground (land, sea: a painted area)
//! draws the shape the context bar's switch names ([`Mode`], Q2: Box · Polygon · Lasso, kept
//! between uses), which selects what is wholly inside it (Shift adds); with Alt held, or "Only the
//! active layer" ticked, a click, a drag and a shape find only the active layer's objects, and what is there in another is said.
//! With Shift held a drag draws the shape wherever it starts, over objects too. A drag from a selected object moves
//! the whole selection; an unselected foreground object is selected on drag start. Translated
//! outlines preview the move, committed once on release through `object.move`; a few placed
//! symbols and names are drawn moved too ([`Select::moving_by`], `app::draft`, #783, #782). Land and water move
//! once they are selected, and box-select before that, as other unselected area interiors do;
//! mark groups and the frame always box-select. Escape cancels a move, then a
//! shape being drawn, then a containment check, then a build, then clears the selection.
//!
//! **Shapes** (V2d). A box and a lasso are dragged; a lasso keeps a point every few screen points
//! and closes back to its first. A polygon is placed point by point: a click (or Space at the
//! keyboard cursor) on empty map or the ground starts it, each click after adds a point, and a
//! click on its first point, a double-click or Ctrl Enter closes it and selects; Enter places a
//! point at the keyboard cursor in any mode (the keyboard path for shapes, 03b §12), Backspace
//! takes the last back. Every shape is checked by `HitIndex::within`, as `object.within` runs it,
//! on the shape kept to the area the index searched. The objects inside a shape but left out
//! (locked, or not checked whole) are outlined, named with why on a small card over the canvas
//! (Q5) and in the announcement; the next gesture puts the card away. Ctrl A ([`Select::all`])
//! selects every unlocked, shown object of the active layer, without the index.
//!
//! **Pruning** (C6). On every change of the session's view (an edit, undo, redo, an agent's
//! command), never on a pan or zoom, the selection keeps only the objects still on the map,
//! unlocked, in unlocked and shown layers, and says which left and why.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{Pos2, Rect, RichText, Stroke, Ui, Vec2};
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Explain, ObjectId, QUANTA_PER_MU, Quanta, TxId};
use fantasymapcraft_derive::{DeriveError, Fonts, NoProgress, ViewId, Work};
use fantasymapcraft_doc::{CoreKind, CoreLayer, Decoration, LayerId, LayerNode, LineShape, Map, Object, PaintedKind, Payload, SurfaceKind};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_tools::interact::overlay::{self, Geom, Overlay, Style};
use fantasymapcraft_tools::interact::select::{Extents, Found, Hit, HitIndex, Inputs, MAX_TOLERANCE_MU, Picked, Selection, Within, allowance};
use fantasymapcraft_tools::interact::shape::{MAX_POINTS, Shape};
use fantasymapcraft_tools::object::is_tombstone;

use super::Scene;
use super::overlay::OnScreen;
use crate::app::beside::NotNow;
use crate::app::shown::Moment;
use crate::i18n::{message, tr, trf};
use crate::icons;
use crate::jobs::Worker;
use crate::theme::Tokens;
use fantasymapcraft_engine::{HostWork, Pinned, ToolError};
use fantasymapcraft_pack::{Look, Pack};

/// The canvas's pick tolerance, in points (C3).
const TOLERANCE_PT: f64 = 4.0;
/// The most names an announcement lists before "and n more".
const NAMED: usize = 3;
/// The most lines the left-out card lists before "and n more".
const CARD_LINES: usize = 6;
/// How far apart, in points, a lasso keeps its points.
pub(super) const LASSO_PT: f64 = 4.0;
/// How near its first point, in points, a click closes a polygon: half the 24-point hit target
/// (01-ux-concept §6.1).
const CLOSE_PT: f32 = 12.0;

/// The shape a drag or the keyboard draws (Q2): one Select tool, with this switch on its context
/// bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Box,
    Polygon,
    Lasso,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Box, Mode::Polygon, Mode::Lasso];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Box => tr("Box"),
            Mode::Polygon => tr("Polygon"),
            Mode::Lasso => tr("Lasso"),
        }
    }

    /// Its icon (IC1); Polygon has none and is said in words (C13).
    fn icon(self) -> Option<&'static str> {
        match self {
            Mode::Box => Some("select-box"),
            Mode::Polygon => None,
            Mode::Lasso => Some("select-lasso"),
        }
    }

    /// What it does, for the context bar.
    pub fn hint(self, finish: &str) -> String {
        match self {
            Mode::Box => tr("Click to select, or drag a box. Drag with Shift to add more, even starting on an object.").to_owned(),
            Mode::Polygon => trf("Click or Enter adds a point. The first point, a double-click or {finish} closes.", &[("finish", finish)]),
            Mode::Lasso => tr("Drag round what to select.").to_owned(),
        }
    }

    /// `boxed` for a box, `shaped` for a polygon or lasso: the words a box has always had.
    fn says(self, boxed: &'static str, shaped: &'static str) -> &'static str {
        if self == Mode::Box { tr(boxed) } else { tr(shaped) }
    }
}

/// What the Select tool keeps between uses, a map replaced too (Q2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    /// Only the active layer's objects are selected and dragged, as with Alt held.
    pub only_active: bool,
    /// Rooms are moved and copied without what stands in them.
    pub leave_contents: bool,
}

/// What a move is of: objects, and rooms of the Battle map's plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    pub ids: Vec<ObjectId>,
    pub rooms: Vec<u64>,
}

/// A shape being dragged, in map units.
#[derive(Clone, Debug)]
enum Drawing {
    Box([f64; 2], [f64; 2]),
    Lasso(Vec<[f64; 2]>),
}

/// A shape released, as drawn: a box, or a polygon's or lasso's points.
#[derive(Clone, Debug)]
enum Captured {
    Rect(GridRect),
    Ring(Vec<GridPoint>),
}

/// The objects inside a shape but left out, shown on the card (Q5) and outlined.
struct LeftOut {
    ids: BTreeSet<ObjectId>,
    /// "Vey, label: Names is locked", one an object.
    lines: Vec<String>,
}

/// `n / d` rounded to the nearest integer (`d` not 0).
fn div_round(n: i128, d: i128) -> i128 {
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    (2 * n + d).div_euclid(2 * d)
}

/// `found` without what lies wholly past `drawn`, where nothing is seen of it.
fn seen_in(index: &HitIndex, found: Within, drawn: GridRect) -> Within {
    let all: BTreeSet<ObjectId> = found.inside.iter().chain(&found.locked).chain(found.unchecked.iter().map(|(h, _)| h)).map(|h| h.object).collect();
    let mut bounds: BTreeMap<ObjectId, GridRect> = BTreeMap::new();
    for (id, o) in index.outlines_of(|id| all.contains(&id).then_some(Style::Hover)) {
        let b = match &o.geom {
            Geom::Region(r) => r.bounds(),
            Geom::Box(c) => GridRect::bounding(c.iter().copied()),
        };
        if let Some(b) = b {
            bounds.entry(id).and_modify(|all| *all = all.union(b)).or_insert(b);
        }
    }
    let seen = |h: &Hit| bounds.get(&h.object).is_none_or(|b| b.intersects(&drawn));
    Within {
        inside: found.inside.into_iter().filter(seen).collect(),
        locked: found.locked.into_iter().filter(seen).collect(),
        unchecked: found.unchecked.into_iter().filter(|(h, _)| seen(h)).collect(),
        ..found
    }
}

/// `ring` clipped to `r` (Sutherland–Hodgman, one side of `r` at a time): what it holds inside
/// `r`, exactly, under the non-zero rule too (the bridges it leaves along a side hold no area). A
/// crossing is rounded to the nearest quantum along its side. Review round 1: clamping each point
/// on its own could hold map the ring never enclosed.
fn clip(ring: &[GridPoint], r: GridRect) -> Vec<GridPoint> {
    let mut out = ring.to_vec();
    for (along_x, bound, below) in [(true, r.min().x, false), (true, r.max().x, true), (false, r.min().y, false), (false, r.max().y, true)] {
        let input = std::mem::take(&mut out);
        let Some(&last) = input.last() else { break };
        let at = |p: GridPoint| if along_x { p.x } else { p.y };
        let other = |p: GridPoint| if along_x { p.y } else { p.x };
        let inside = |p: GridPoint| if below { at(p) <= bound } else { at(p) >= bound };
        // Where a→b meets the side; one end is inside and one outside, so they differ there.
        let cross = |a: GridPoint, b: GridPoint| {
            let (ca, cb, oa, ob) = (i128::from(at(a)), i128::from(at(b)), i128::from(other(a)), i128::from(other(b)));
            let o = i64::try_from(oa + div_round((ob - oa) * (i128::from(bound) - ca), cb - ca)).unwrap_or(bound);
            if along_x { GridPoint::new(bound, o) } else { GridPoint::new(o, bound) }
        };
        let mut prev = last;
        for &p in &input {
            match (inside(prev), inside(p)) {
                (true, true) => out.push(p),
                (true, false) => out.push(cross(prev, p)),
                (false, true) => {
                    out.push(cross(prev, p));
                    out.push(p);
                }
                (false, false) => {}
            }
            prev = p;
        }
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// What a drag starts a selection shape on while it is not selected: painted stacks and the frame.
fn ground(map: &Map, id: ObjectId) -> bool {
    map.object(id).is_some_and(|o| matches!(o.payload(), Payload::Painted { .. } | Payload::Decoration(Decoration::Frame(_))))
}

/// The ground that moves once it is selected (R5 CO2b): land and water, whole.
fn landmass(map: &Map, id: ObjectId) -> bool {
    map.object(id).is_some_and(|o| matches!(o.payload(), Payload::Painted { kind: PaintedKind::Region, .. }))
}

/// Whether `h` is a piece of the ground its map lies on, in the lowest layer that things are drawn in: the land and its ground colours of
/// a World map, the gardens and fields of a City, the ground of a Battle map. It lies under all else, so a click that misses a thing
/// meets it (D365).
fn land(map: &Map, h: &Hit) -> bool {
    let area = || map.object(h.object).is_some_and(|o| matches!(o.payload(), Payload::Painted { .. } | Payload::Biome(_) | Payload::Surface(_)));
    core_of(map, h.layer).is_some_and(|core| matches!(core, CoreKind::WorldLand | CoreKind::CityGround | CoreKind::BattleGround)) && area()
}

/// The first of `hits` over `target` that is locked and hides what is under it, so that a click takes nothing there (D365).
fn barred(hits: &[Hit], target: Option<ObjectId>) -> Option<Hit> {
    hits.iter().take_while(|h| Some(h.object) != target).find(|h| h.locked && h.hides).copied()
}

/// What a click takes, or why it takes nothing of what it meets.
#[derive(Clone, Copy, Debug)]
enum Aim {
    Takes(Hit),
    /// A locked thing is seen there.
    Locked(Hit),
    /// Land, and the tab in front is another.
    Land(Hit),
    Nothing,
}

impl Aim {
    fn hit(self) -> Option<Hit> {
        if let Aim::Takes(h) = self { Some(h) } else { None }
    }

    /// Why nothing is taken, and how it is picked all the same.
    fn why(self, map: &Map) -> Option<String> {
        let said = |h: Hit| {
            let core = core_of(map, h.layer);
            (label(map, h.object, core), core.map_or("", |c| tr(c.english_name())))
        };
        match self {
            Aim::Land(h) => {
                let (name, layer) = said(h);
                let args = [("name", name.as_str()), ("layer", layer)];
                Some(trf(
                    "{name} is not selected by a click here. To pick it, click it on the {layer} tab, draw a box round it, or choose it in Layers.",
                    &args,
                ))
            }
            Aim::Locked(h) => {
                let (name, _) = said(h);
                let own = map.object(h.object).is_some_and(|o| o.locked());
                let place = map.layers().iter().find_map(|core| Some((core, core.node(h.layer)?))).filter(|(core, node)| !own && core.is_locked(node.id));
                Some(match place {
                    Some((core, node)) => {
                        let args = [("name", name.as_str()), ("layer", &locker(core, node))];
                        trf("{name} is in “{layer}”, which is locked, so nothing is selected here. Unlock “{layer}” in Layers first.", &args)
                    }
                    None => trf("{name} is locked, so nothing is selected here. Unlock it in Layers first.", &[("name", &name)]),
                })
            }
            Aim::Takes(_) | Aim::Nothing => None,
        }
    }
}

/// The name of what locks `node`: the nearest locked layer or group from it up.
fn locker(core: &CoreLayer, node: &LayerNode) -> String {
    let mut at = Some(node);
    for _ in 0..=core.nodes.len() {
        match at {
            Some(n) if n.locked => return n.name.clone(),
            Some(n) => at = n.parent.and_then(|p| core.node(p)),
            None => break,
        }
    }
    tr(core.kind.english_name()).to_owned()
}

/// The left-out card's lines: each locked object with what locks it, then each one not checked
/// with why; `None` when nothing was left out.
fn left_out(map: &Map, locked: &[ObjectId], unchecked: &[(ObjectId, String)]) -> Option<LeftOut> {
    if locked.is_empty() && unchecked.is_empty() {
        return None;
    }
    let at = places(map, &locked.iter().copied().collect());
    let mut lines = Vec::new();
    for id in locked {
        let place = at.get(id);
        let why = match (place, map.object(*id)) {
            (_, Some(o)) if o.locked() => tr("it is locked").to_owned(),
            (Some((core, _)), _) if core.locked => trf("{layer} is locked", &[("layer", tr(core.kind.english_name()))]),
            (Some((core, node)), _) => trf("{layer} is locked", &[("layer", &locker(core, node))]),
            (None, _) => tr("it is locked").to_owned(),
        };
        lines.push(trf("{name}: {why}", &[("name", &label(map, *id, place.map(|(c, _)| c.kind))), ("why", &why)]));
    }
    for (id, why) in unchecked {
        lines.push(trf("{name}: not checked whole ({why})", &[("name", &label(map, *id, core_of_object(map, *id))), ("why", why)]));
    }
    let ids = locked.iter().copied().chain(unchecked.iter().map(|(id, _)| *id)).collect();
    Some(LeftOut { ids, lines })
}

/// The core layer holding object `id`.
fn core_of_object(map: &Map, id: ObjectId) -> Option<CoreKind> {
    map.layers().iter().find(|c| c.nodes.iter().any(|n| n.objects().contains(&id))).map(|c| c.kind)
}

/// What the hit index and a box's check read: the map at `view` in `look` with `packs`, its labels
/// laid out in the session's faces (`fonts`), as `object.at` and `object.within` read a session.
pub(super) fn inputs<'a>(map: &'a Map, view: ViewId, look: &'a Look, packs: &'a [Arc<Pack>], fonts: &'a Fonts) -> Result<Inputs<'a>, ToolError> {
    let mut inputs = Inputs::new(map, view, Some(look), packs)?;
    inputs.fonts = fonts;
    Ok(inputs)
}

/// What an index serves: the session's view, its look and packs' digest, and an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    view: ViewId,
    digest: [u8; 32],
    area: GridRect,
}

/// What the view needs of an index: its view, digest and the map area on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Need {
    view: ViewId,
    digest: [u8; 32],
    /// The map area on screen that is drawn, the page and what lies beside it; `None` when the view is off that.
    area: Option<GridRect>,
}

/// Whether `outer` holds all of `inner`.
fn holds(outer: GridRect, inner: GridRect) -> bool {
    outer.contains(inner.min()) && outer.contains(inner.max())
}

fn meet(a: GridRect, b: GridRect) -> Option<GridRect> {
    let lo = GridPoint::new(a.min().x.max(b.min().x), a.min().y.max(b.min().y));
    let hi = GridPoint::new(a.max().x.min(b.max().x), a.max().y.min(b.max().y));
    (lo.x <= hi.x && lo.y <= hi.y).then(|| GridRect::new(lo, hi))
}

impl Key {
    fn serves(&self, need: &Need) -> bool {
        self.view == need.view && self.digest == need.digest && need.area.is_none_or(|a| holds(self.area, a))
    }
}

/// What the canvas draws at a zoom and in a view ([`super::Canvas::reach`]).
#[derive(Clone, Copy, Debug)]
pub(super) struct Reach {
    /// All the tiles that are on screen, together; `None` where none is, though a tile of the page's may go on there.
    pub seen: Option<GridRect>,
    /// All the tiles the page has at this zoom, on screen or not.
    pub all: GridRect,
    /// The side of one, in quanta.
    pub tile: i64,
}

/// The area an index is built for: `view` rounded out to a grid of half its longer side (a power
/// of two of quanta), kept to `extent`: the map's page and what is drawn beside it, and room for a zoom ([`Select::reach`]).
fn area_for(view: GridRect, extent: GridRect) -> Option<GridRect> {
    let side = (view.max().x - view.min().x).max(view.max().y - view.min().y).max(2);
    let s = u64::try_from(side / 2).ok()?.checked_next_power_of_two().and_then(|s| i64::try_from(s).ok())?;
    let down = |v: i64| v.div_euclid(s).saturating_mul(s);
    let up = |v: i64| v.div_euclid(s).saturating_add(i64::from(v.rem_euclid(s) != 0)).saturating_mul(s);
    let r = GridRect::new(GridPoint::new(down(view.min().x), down(view.min().y)), GridPoint::new(up(view.max().x), up(view.max().y)));
    meet(r, extent)
}

/// The area to build an index for, `seen` being what of `page` and beside it is seen now: [`area_for`] that. Where the view goes past the page,
/// it goes to the last tile there and two tiles more: for what is seen only in part there, as the tiles are twice as large after a step of the
/// zoom, and so that the view may shift about the page without another build.
pub(super) fn built_for(seen: GridRect, page: GridRect, reach: &Reach) -> Option<GridRect> {
    let room = reach.tile.saturating_mul(2);
    let (lo, hi, from, to) = (seen.min(), seen.max(), reach.all.min(), reach.all.max());
    let least = |v: i64, page: i64, tiles: i64| if v <= page { tiles.saturating_sub(room) } else { v };
    let most = |v: i64, page: i64, tiles: i64| if v >= page { tiles.saturating_add(room) } else { v };
    let view = GridRect::new(
        GridPoint::new(least(lo.x, page.min().x, from.x), least(lo.y, page.min().y, from.y)),
        GridPoint::new(most(hi.x, page.max().x, to.x), most(hi.y, page.max().y, to.y)),
    );
    let by = |p: GridPoint, d: i64| GridPoint::new(p.x.saturating_add(d), p.y.saturating_add(d));
    area_for(view, GridRect::new(by(from, -room), by(to, room)))
}

/// How a build ended, when it did not give an index.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stopped {
    /// Escape stopped it: a click on the map starts it again.
    Cancelled,
    /// Refused (its budget): paused for this key, with why.
    Refused(String),
    /// Not built for want of room, or built and larger than what the caches have left: not tried again before there are this many
    /// bytes, as every try frees what it reserved and would be the next one's cause.
    NoRoom(u64),
}

/// A build on its worker, which gives back what it reserved with what it built.
type Building = Worker<(HostWork, Built)>;

/// An index, with the room it needed where it was built whole.
type Built = Result<(HitIndex, Option<u64>), DeriveError>;
type Held = (Result<Option<Within>, DeriveError>, Extents);

/// The most stopped boxes whose workers may still run; past it a new box waits (review round 2).
const MAX_STOPPED: usize = 4;

/// Waits while the tests hold the canvas's workers, as between two checks of a long build (a
/// cancel is seen once it is let go). Development builds only: a release build compiles no wait.
pub(super) fn wait_while_held(hold: &std::sync::atomic::AtomicBool) {
    #[cfg(debug_assertions)]
    while hold.load(std::sync::atomic::Ordering::Relaxed) {
        std::thread::park_timeout(std::time::Duration::from_millis(2));
    }
    #[cfg(not(debug_assertions))]
    let _ = hold;
}

/// A box's containment on a worker. It holds what it reads until its worker exits, counted all
/// that while (review rounds 1 and 2): the index (though a newer one may have replaced it), the
/// extents moved in with the most the query can add to them, and the committed map, pinned in the
/// session's ledger, which is the snapshot it reads. A canvas reset hands it to the editor
/// ([`Select::retire`]), which counts it until it exits.
pub struct Boxing {
    worker: Worker<Held>,
    view: ViewId,
    shift: bool,
    mode: Mode,
    /// Whether the shape reached past the area searched and was cut to it (said, rule 15).
    cut: bool,
    /// The core layer it kept to (Alt), said with the result.
    only: Option<CoreKind>,
    /// The selection gesture it answers: a newer one supersedes it ([`Select::supersede`]).
    gesture: u64,
    index: Arc<HitIndex>,
    /// The extents' charge: what they held when moved in, and the most the query can add.
    extents: u64,
    /// The map it reads, as the session measured it when the box started: counted once the
    /// session that pins it is gone.
    map: u64,
    _pinned: Pinned,
}

impl Boxing {
    /// Whether its worker still runs; a result it gave is dropped.
    pub fn running(&self) -> bool {
        self.worker.poll().is_none()
    }

    /// What it holds once its canvas and session are gone: its index, its extents' charge and the
    /// map it reads.
    pub fn bytes(&self) -> u64 {
        self.index.bytes().unwrap_or(u64::MAX).saturating_add(self.extents).saturating_add(self.map)
    }
}

/// A box drawn and released, waiting for the editor to start its check ([`Select::start_box`]):
/// on a committed view with its index built, and fewer than [`MAX_STOPPED`] stopped boxes running.
struct Wanted {
    shape: Captured,
    mode: Mode,
    shift: bool,
    /// Only this core layer's objects (Alt, or "Only the active layer").
    only: Option<CoreKind>,
    gesture: u64,
}

/// A press of the primary button with Select in hand, until its release.
#[derive(Clone, Copy, Debug)]
enum Press {
    /// On empty map or the ground: a drag draws the mode's shape from here (map units).
    Empty([f64; 2]),
    /// No move target was resolved, or pointer selection paused.
    Other,
    /// On an object: a drag moves the selection from `from` to `to` (map units), by one
    /// `object.move` on release.
    Move { from: [f64; 2], to: [f64; 2] },
}

/// A press made while no index serves the view and one is being built (#533): where it began
/// and has been dragged to (map units), the selection generation and view it began on, and once
/// released, the modifiers at its release. Resolved by replaying press, drag and release once
/// the index is ready; dropped if the selection or view changes, or on Escape.
#[derive(Clone, Copy, Debug)]
struct HeldPress {
    from: [f64; 2],
    to: [f64; 2],
    generation: u64,
    view: ViewId,
    released: Option<(bool, bool)>,
    mode: Mode,
    /// Whether Alt was held at the press.
    alt: bool,
}

/// A click made while the index builds: where (map units), with Shift and Alt held or not, and in
/// which mode. Made again once the index serves the view. An edit under way changes nothing of it
/// (the click that closes the colour picker is an edit itself); a newer gesture drops it.
#[derive(Clone, Copy, Debug)]
struct HeldClick {
    at: [f64; 2],
    shift: bool,
    alt: bool,
    mode: Mode,
    /// The map it was made on: once that was changed by an undo or by another program, what lies there is no longer what was clicked.
    moment: Moment,
}

/// What a key pressed after a click is to do, with what the click took and nothing else.
#[derive(Debug)]
struct Due {
    then: Then,
    ids: Selection,
    moment: Moment,
}

/// What is at a point of the map.
pub(super) enum Under {
    /// Not known yet.
    Waits,
    Nothing,
    /// An object, its core layer, and whether it is locked.
    Object((ObjectId, Option<CoreKind>, bool)),
    /// A room of the Battle map's plan, its plan, and whether that is locked.
    Room((ObjectId, u64, bool)),
    /// A wall of it that stands on its own, or that is selected.
    Wall((ObjectId, u64, bool)),
}

/// What a key asks for of what a click before it selects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Then {
    Delete,
    Duplicate,
    Copy,
    /// Moved by these presses.
    Move(crate::keys::Nudge),
}

/// The pointer's place on screen, how the map lay, and what it was over (its label and layer).
struct Hovered {
    at: Pos2,
    on: OnScreen,
    layer: Option<CoreKind>,
    only: Option<CoreKind>,
    /// The selection it was said for.
    generation: u64,
    over: Option<(ObjectId, Part, String)>,
    /// Why a click takes nothing of what is there.
    why: Option<String>,
}

/// What of the object under the pointer a click would take: a room or a wall of a Battle map's plan, or all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    All,
    Room(u64),
    Wall { wall: u64, room: Option<u64> },
}

/// The outlines last drawn: for which index, selection generation and hovered object, with the
/// bounds of the selected ones (the tag's anchor).
struct Drawn {
    key: (usize, u64, Option<(ObjectId, Part)>, u64, bool),
    outlines: Vec<overlay::Outline>,
    bounds: Option<GridRect>,
    /// Where the names that are not selected are drawn, for the tag to keep off them.
    names: Arc<[GridRect]>,
}

/// What objects have in common when one is like another: the symbol, a river, the class of a road, the style of a name, else
/// what kind of object it is.
#[derive(Clone, Debug)]
enum Like {
    Slot(String),
    /// A symbol of its own, of one version of a pack.
    Pinned(String),
    River,
    Route(fantasymapcraft_doc::RouteClass),
    Name(String),
    Fill,
    /// A painted area of the Land layer, and one of a layer of water: a lake is not like the land it lies in.
    Land,
    Lake,
    Decoration(&'static str),
    Other(&'static str),
}

/// Symbols of two slots with one name are of one kind to who sees them: what a pack keeps for the maps that have it, and what it offers.
impl PartialEq for Like {
    fn eq(&self, other: &Like) -> bool {
        use crate::panels::library::slot_label;
        match (self, other) {
            (Like::Slot(a), Like::Slot(b)) => a == b || slot_label(a) == slot_label(b),
            (Like::Pinned(a), Like::Pinned(b)) | (Like::Name(a), Like::Name(b)) => a == b,
            (Like::Route(a), Like::Route(b)) => a == b,
            (Like::Decoration(a), Like::Decoration(b)) | (Like::Other(a), Like::Other(b)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

impl Like {
    /// What `o`, in layer `core`, is one of.
    fn of(o: &Object, core: CoreKind) -> Like {
        use fantasymapcraft_doc::SymbolChoice;
        match o.payload() {
            Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, .. } => Like::Slot(slot.as_str().to_owned()),
            Payload::Instance { choice: SymbolChoice::Pinned { symbol, .. }, .. } => Like::Pinned(symbol.as_str().to_owned()),
            Payload::Line(l) => match &l.shape {
                LineShape::River { .. } => Like::River,
                LineShape::Route { class, .. } => Like::Route(*class),
            },
            Payload::Label(l) => Like::Name(l.style.as_str().to_owned()),
            Payload::FillArea(_) => Like::Fill,
            Payload::Painted { kind: PaintedKind::Region, .. } => match core {
                CoreKind::WorldLand => Like::Land,
                CoreKind::WorldWater | CoreKind::CityWater => Like::Lake,
                _ => Like::Other(kind(o, Some(core))),
            },
            Payload::Decoration(_) => Like::Decoration(kind(o, Some(core))),
            _ => Like::Other(kind(o, Some(core))),
        }
    }

    /// This, with names one kind whatever their style.
    fn nameless(self) -> Like {
        if let Like::Name(_) = self { Like::Name(String::new()) } else { self }
    }

    /// `n` of them, as a list of what is selected says it, names together whatever their style.
    fn counted(&self, n: usize) -> String {
        let plural = |one: &'static str, many: &'static str| crate::i18n::message(&fantasymapcraft_base::Message::plural(one, many, n as u64));
        // One of a kind that has no word for many is counted as the others are.
        let called = |name: String| trf(if n == 1 { "{n} {name}" } else { "{n} × {name}" }, &[("n", &crate::i18n::integer(n as u64)), ("name", &name)]);
        match self {
            Like::Slot(slot) => match PLURALS.iter().find(|(s, ..)| s == slot) {
                Some((_, one, many, _)) => plural(one, many),
                None => called(crate::panels::library::slot_label(slot).to_lowercase()),
            },
            Like::Pinned(symbol) => called(symbol.clone()),
            Like::River => plural("{n} river", "{n} rivers"),
            Like::Route(fantasymapcraft_doc::RouteClass::Road) => plural("{n} road", "{n} roads"),
            Like::Route(fantasymapcraft_doc::RouteClass::Trail) => plural("{n} trail", "{n} trails"),
            Like::Route(fantasymapcraft_doc::RouteClass::SeaRoute) => plural("{n} sea route", "{n} sea routes"),
            Like::Route(fantasymapcraft_doc::RouteClass::MainStreet) => plural("{n} main street", "{n} main streets"),
            Like::Route(fantasymapcraft_doc::RouteClass::Street) => plural("{n} street", "{n} streets"),
            Like::Route(fantasymapcraft_doc::RouteClass::Alley) => plural("{n} alley", "{n} alleys"),
            Like::Name(_) => plural("{n} name", "{n} names"),
            Like::Fill => plural("{n} fill", "{n} fills"),
            Like::Land => plural("{n} piece of land", "{n} pieces of land"),
            Like::Lake => plural("{n} lake", "{n} lakes"),
            Like::Decoration(kind) | Like::Other(kind) => called((*kind).to_owned()),
        }
    }

    /// What selects them all, as a button and the menu say it.
    fn select_all_words(&self) -> String {
        match self {
            Like::Slot(slot) => match PLURALS.iter().find(|(s, ..)| s == slot) {
                Some((.., all)) => tr(all).to_owned(),
                None => trf("Select all like this: {what}", &[("what", &crate::panels::library::slot_label(slot))]),
            },
            Like::River => tr("Select all rivers").to_owned(),
            Like::Route(fantasymapcraft_doc::RouteClass::Road) => tr("Select all roads").to_owned(),
            Like::Route(fantasymapcraft_doc::RouteClass::Trail) => tr("Select all trails").to_owned(),
            Like::Route(fantasymapcraft_doc::RouteClass::SeaRoute) => tr("Select all sea routes").to_owned(),
            Like::Route(fantasymapcraft_doc::RouteClass::MainStreet) => tr("Select all main streets").to_owned(),
            Like::Route(fantasymapcraft_doc::RouteClass::Street) => tr("Select all streets").to_owned(),
            Like::Route(fantasymapcraft_doc::RouteClass::Alley) => tr("Select all alleys").to_owned(),
            Like::Other(what) if *what == tr("realm") => tr("Select all realms").to_owned(),
            Like::Other(what) if *what == tr("ground colour") => tr("Select all ground colours").to_owned(),
            Like::Name(style) => {
                trf("Select all names in the style {style}", &[("style", &crate::i18n::tr_text(&fantasymapcraft_tools::label::style_name(style)))])
            }
            Like::Fill => tr("Select all fills").to_owned(),
            Like::Land => tr("Select all land").to_owned(),
            Like::Lake => tr("Select all lakes").to_owned(),
            Like::Pinned(what) => trf("Select all like this: {what}", &[("what", what)]),
            Like::Decoration(what) | Like::Other(what) => trf("Select all like this: {what}", &[("what", what)]),
        }
    }

    /// What they are, in words.
    fn words(&self) -> String {
        match self {
            Like::Slot(slot) => format!("“{}”", crate::panels::library::slot_label(slot)),
            Like::Pinned(symbol) => format!("“{symbol}”"),
            Like::River => tr("river").to_owned(),
            Like::Route(class) => format!("“{}”", tr(crate::canvas::steps::RoadClass::from_stored(*class).label())),
            Like::Name(style) => trf("name in the style {style}", &[("style", &crate::i18n::tr_text(&fantasymapcraft_tools::label::style_name(style)))]),
            Like::Fill => tr("fill").to_owned(),
            Like::Land => tr("piece of land").to_owned(),
            Like::Lake => tr("lake").to_owned(),
            Like::Decoration(kind) | Like::Other(kind) => (*kind).to_owned(),
        }
    }
}

/// What the most common symbols are called when they are many: by slot, one and many counted, and what selects them all.
const PLURALS: [(&str, &str, &str, &str); 34] = [
    ("terrain.mountain", "{n} mountain", "{n} mountains", "Select all mountains"),
    ("terrain.mountain.low", "{n} low mountain", "{n} low mountains", "Select all low mountains"),
    ("terrain.hill", "{n} hill", "{n} hills", "Select all hills"),
    ("terrain.boulder", "{n} boulder", "{n} boulders", "Select all boulders"),
    ("tree.broadleaf", "{n} broadleaf tree", "{n} broadleaf trees", "Select all broadleaf trees"),
    ("tree.conifer", "{n} conifer", "{n} conifers", "Select all conifers"),
    ("tree.bush", "{n} bush", "{n} bushes", "Select all bushes"),
    ("settlement.hamlet", "{n} hamlet", "{n} hamlets", "Select all hamlets"),
    ("settlement.village", "{n} village", "{n} villages", "Select all villages"),
    ("settlement.town", "{n} town", "{n} towns", "Select all towns"),
    ("settlement.walled", "{n} walled town", "{n} walled towns", "Select all walled towns"),
    ("settlement.city", "{n} city", "{n} cities", "Select all cities"),
    ("landmark.castle", "{n} castle", "{n} castles", "Select all castles"),
    ("landmark.tower", "{n} tower", "{n} towers", "Select all towers"),
    ("prop.altar", "{n} altar", "{n} altars", "Select all altars"),
    ("prop.barrel", "{n} barrel", "{n} barrels", "Select all barrels"),
    ("prop.bed", "{n} bed", "{n} beds", "Select all beds"),
    ("prop.bench", "{n} bench", "{n} benches", "Select all benches"),
    ("prop.bookshelf", "{n} bookshelf", "{n} bookshelves", "Select all bookshelves"),
    ("prop.boulder", "{n} boulder", "{n} boulders", "Select all boulders"),
    ("prop.brazier", "{n} brazier", "{n} braziers", "Select all braziers"),
    ("prop.chair", "{n} chair", "{n} chairs", "Select all chairs"),
    ("prop.chest", "{n} chest", "{n} chests", "Select all chests"),
    ("prop.counter", "{n} counter", "{n} counters", "Select all counters"),
    ("prop.crate", "{n} crate", "{n} crates", "Select all crates"),
    ("prop.ladder", "{n} ladder", "{n} ladders", "Select all ladders"),
    ("prop.pillar", "{n} pillar", "{n} pillars", "Select all pillars"),
    ("prop.rack", "{n} rack", "{n} racks", "Select all racks"),
    ("prop.rug", "{n} rug", "{n} rugs", "Select all rugs"),
    ("prop.sarcophagus", "{n} sarcophagus", "{n} sarcophagi", "Select all sarcophagi"),
    ("prop.statue", "{n} statue", "{n} statues", "Select all statues"),
    ("prop.table", "{n} table", "{n} tables", "Select all tables"),
    ("prop.trapdoor", "{n} trapdoor", "{n} trapdoors", "Select all trapdoors"),
    ("prop.well", "{n} well", "{n} wells", "Select all wells"),
];

/// Why an object cannot be in the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeptOut {
    Gone,
    Locked,
    LayerLocked,
    FillHidden,
    FillLocked,
    LayerHidden,
}

impl KeptOut {
    pub(crate) fn hidden(self) -> bool {
        matches!(self, KeptOut::FillHidden | KeptOut::LayerHidden)
    }
}

/// Why `id` cannot be selected on `map`, where `at` has the place of each object asked about ([`places`]).
fn kept_out(map: &Map, at: &BTreeMap<ObjectId, (&CoreLayer, &LayerNode)>, id: ObjectId) -> Option<KeptOut> {
    // A fill's instance deleted stays as a tombstone: no longer on the map for the user.
    let Some(((core, node), object)) = at.get(&id).zip(map.object(id)).filter(|(_, o)| !is_tombstone(o)) else {
        return Some(KeptOut::Gone);
    };
    if object.locked() {
        Some(KeptOut::Locked)
    } else if core.is_locked(node.id) {
        Some(KeptOut::LayerLocked)
    } else if fantasymapcraft_tools::object::fill_hidden(map, object) {
        Some(KeptOut::FillHidden)
    } else if fantasymapcraft_tools::object::fill_owner(map, object).and_then(|f| map.object(f)).is_some_and(|f| f.locked()) {
        Some(KeptOut::FillLocked)
    } else if !shown(core, node) {
        Some(KeptOut::LayerHidden)
    } else {
        None
    }
}

/// Each of `ids` with why it cannot be selected on `map`, in their order.
pub(crate) fn selectable(map: &Map, ids: &[ObjectId]) -> Vec<(ObjectId, Option<KeptOut>)> {
    let at = places(map, &ids.iter().copied().collect());
    ids.iter().map(|id| (*id, kept_out(map, &at, *id))).collect()
}

/// How many `ids` are: "3 bushes", or "5 things" where they are of several kinds.
pub(crate) fn counted(map: &Map, ids: impl Iterator<Item = (ObjectId, CoreKind)>) -> String {
    counted_things(ids.filter_map(|(id, core)| map.object(id).map(|o| (&**o, core))))
}

/// The same of things of any map.
pub(crate) fn counted_things<'a>(things: impl Iterator<Item = (&'a Object, CoreKind)>) -> String {
    let kinds: Vec<Like> = things.map(|(o, core)| Like::of(o, core).nameless()).collect();
    match kinds.split_first() {
        Some((first, rest)) if rest.iter().all(|k| k == first) => first.counted(kinds.len()),
        _ => trf("{n} things", &[("n", &crate::i18n::integer(kinds.len() as u64))]),
    }
}

/// What `ids` are, each kind counted with the layer it is in: "10 mountains" in one of Terrain, the most first.
pub(crate) fn by_kind(map: &Map, ids: impl Iterator<Item = (ObjectId, (CoreKind, LayerId))>) -> Vec<(String, (CoreKind, LayerId))> {
    let mut kinds: Vec<(Like, (CoreKind, LayerId), usize)> = Vec::new();
    for (id, layer) in ids {
        let Some(like) = map.object(id).map(|o| Like::of(o, layer.0).nameless()) else { continue };
        match kinds.iter_mut().find(|(k, l, _)| *k == like && *l == layer) {
            Some((.., n)) => *n += 1,
            None => kinds.push((like, layer, 1)),
        }
    }
    kinds.sort_by_key(|(.., n)| std::cmp::Reverse(*n));
    kinds.into_iter().map(|(like, layer, n)| (like.counted(n), layer)).collect()
}

/// The canvas's selection state (see the [module](self) docs). Part of the canvas, so a map
/// replaced (new, open, recover, close) starts with none.
#[derive(Default)]
pub struct Select {
    /// The actual platform chord, supplied by the editor keymap before input and hints.
    pub(crate) finish_chord: String,
    selection: Selection,
    /// Each selected object's name as last seen, for saying it left once it is gone.
    names: BTreeMap<ObjectId, String>,
    /// The selected opening's name as last seen, likewise, and its outline.
    opening_name: Option<String>,
    opening_ring: Option<Vec<GridPoint>>,
    /// The selected rooms' and wall's names as last seen, likewise.
    part_names: BTreeMap<(bool, u64), String>,
    /// Where rooms go, on a Battle map: always to the plan's own points at least.
    pub(crate) room_snapper: Option<super::steps::Snapper>,
    /// How a move would leave the rooms it is of.
    tried: super::rooms::Tried,
    /// Where what is moved goes, on a Battle map with Snap to grid; set each frame.
    pub(crate) snapper: Option<super::steps::Snapper>,
    /// The point of what a drag holds that goes there ([`grip`]).
    grip: Option<[f64; 2]>,
    /// Bumped on every change of the selection, for the outlines' cache.
    generation: u64,
    /// The view the selection was last pruned for.
    pruned: Option<ViewId>,
    /// The layer the selection was last kept to, and in which generation ([`Select::keep_to`]).
    kept_to: Option<(CoreKind, u64)>,
    /// What this frame's pruning dropped.
    dropped: Vec<ObjectId>,
    /// What each undo or redo not settled yet took out of the selection, given back should it not
    /// happen ([`Select::give_back`]); forgotten once the user changes the selection.
    held: Vec<(TxId, Vec<ObjectId>)>,
    /// The core layers holding selected objects (dots on their tabs).
    touched: BTreeSet<CoreKind>,
    /// The layers its objects are in.
    layers: BTreeSet<(CoreKind, LayerId)>,
    /// [`Inputs::digest`] of the view it was computed for.
    digest: Option<(ViewId, [u8; 32], Option<[u8; 32]>)>,
    need: Option<Need>,
    index: Option<(Key, Arc<HitIndex>)>,
    /// The index of the view before, which the next is made of where little changed ([`HitIndex::followed`]).
    before: Option<Arc<HitIndex>>,
    /// The one a build under way was given to make the next of: held, and counted, until its worker lets it go.
    lent: std::sync::Weak<HitIndex>,
    /// The most room it is given whatever the canvas has (tests).
    pub(crate) room_cap: Option<u64>,
    /// The build the view needs, for the editor to start ([`Select::start_build`]).
    wants: Option<Need>,
    /// The build under way, with what it has reserved and the bytes of its map.
    build: Option<(Key, Building, [u64; 2])>,
    /// The room the last build needed, or had come to need when it ran out of it, and the bytes of its map: about what the next
    /// takes.
    last: Option<(u64, u64)>,
    /// What a build that ran out of its room needs at least, and of which view: less is not tried again.
    short: Option<(Key, u64)>,
    /// What the caches kept when no memory was to be had for a build: it is tried again once they keep less.
    pub(crate) refused_beside: Option<u64>,
    stopped: Option<(Key, Stopped)>,
    /// The payload extents containment reads, kept between boxes (counted with the caches).
    extents: Option<Extents>,
    boxing: Option<Boxing>,
    /// Boxes stopped (Escape, a newer gesture, an edit) whose workers have not exited yet: their
    /// results are dropped, and what they hold stays counted until they exit.
    abandoned: Vec<Boxing>,
    wanted: Option<Wanted>,
    /// Why the released box waits, when it is not for the index.
    waiting: Option<&'static str>,
    /// Bumped by every selection gesture (a click, Space, a press, Escape).
    gesture: u64,
    press: Option<Press>,
    /// Whether the press was made with Shift: the shape it draws adds to the selection.
    adds: bool,
    /// A press held while the index builds (#533), until [`Select::resolve_held`] replays it.
    held_press: Option<HeldPress>,
    /// The clicks held while the index builds, in order, until [`Select::click_held`] makes them.
    held_clicks: Vec<HeldClick>,
    /// What to do with what they select, and that once they are made ([`Select::take_due`]).
    then: Option<Then>,
    due: Option<Due>,
    /// Whether a menu is open: it names what it is about, so that has no tag, and a click is for the menu, so what lies under the pointer has
    /// no mark.
    pub(super) under_menu: bool,
    /// Whether the selection has no tag, as another says how large its room is becoming.
    pub(super) untagged: bool,
    /// What of the page and beside it the canvas draws this frame: what is seen there is taken hold of there. `None` before the first
    /// frame: the page.
    pub(super) reach: Option<Reach>,
    /// While a tool that draws is in hand what is selected stays so, but its marks do not lie over what is being drawn.
    pub(super) set_aside: bool,
    /// Whether it was chosen (from a menu, a search, Layers, a paste) with the tool in hand since that was taken or last drew: it is then
    /// no old one, and shown.
    pub(crate) chosen_now: bool,
    /// The map as it is this frame, by which held clicks are called off ([`Select::now`]).
    moment: Moment,
    /// Whether some were, until the editor says so ([`Select::take_called_off`]).
    called_off: bool,
    /// Where the last click selected one object, and which: there again it goes on to the one behind.
    last_click: Option<([f64; 2], ObjectId)>,
    /// The core layer a held click went to, for the canvas to enter ([`Clicked::enter`]).
    entered: Option<CoreKind>,
    notices: Vec<String>,
    /// A selection dragged and released: its ids and how far it moved (map units), until the
    /// canvas takes it ([`Select::take_move`]).
    moved: Option<(Chosen, [f64; 2])>,
    /// The box or lasso being dragged.
    drawing: Option<Drawing>,
    /// The polygon's points placed so far, in map units.
    polygon: Vec<[f64; 2]>,
    /// Where the next polygon point would go (the pointer, else the keyboard cursor): the
    /// polygon is drawn to it.
    pub(crate) tip: Option<[f64; 2]>,
    /// What the last shape or Ctrl A left out (Q5): the card, and outlines.
    left: Option<LeftOut>,
    /// The mode and "Only the active layer", kept between uses.
    pub settings: Settings,
    hover: Option<Hovered>,
    /// An object temporarily shown with the hover outline (e.g. the current Ctrl K search result),
    /// not selected, and its description for the status line.
    preview: Option<(ObjectId, String)>,
    drawn: Option<Drawn>,
    /// The active core layer, whose objects a click prefers where they are seen (D159, D343); set by the editor each frame.
    pub(crate) layer: Option<CoreKind>,
    /// While set, a worker (a build, a box's check) waits until it is cleared, as between two
    /// checks of a long build, cancelled or not; development builds only ([`wait_while_held`]).
    pub(crate) hold: Arc<std::sync::atomic::AtomicBool>,
    /// What the index and extents may hold: the canvas's cache allowance (`None`: no bound yet).
    room: Option<u64>,
    /// Whether Select was in hand last frame: only then is pointer selection paused or resumed.
    active: bool,
}

/// The core layer and layer node each of `ids` is in on `map`, in one walk of the layers.
pub(super) fn places<'m>(map: &'m Map, ids: &BTreeSet<ObjectId>) -> BTreeMap<ObjectId, (&'m CoreLayer, &'m LayerNode)> {
    let mut found = BTreeMap::new();
    if ids.is_empty() {
        return found;
    }
    for core in map.layers() {
        for node in &core.nodes {
            for id in node.objects() {
                if ids.contains(id) {
                    found.insert(*id, (core, node));
                }
            }
        }
    }
    found
}

/// Whether `node` is shown: its core layer, it and every group it is in visible and above 0 %.
pub(crate) fn shown(core: &CoreLayer, node: &LayerNode) -> bool {
    let mut at = Some(node);
    for _ in 0..=core.nodes.len() {
        match at {
            Some(n) if !n.visible || n.opacity == 0 => return false,
            Some(n) => at = n.parent.and_then(|p| core.node(p)),
            None => return core.visible,
        }
    }
    false
}

/// What an object is, in the word a person would use, the same wherever it is spoken of: "lake", "trail", "name".
fn kind(object: &Object, core: Option<CoreKind>) -> &'static str {
    match object.payload() {
        Payload::Painted { kind: PaintedKind::Region, .. } => match core {
            Some(CoreKind::WorldLand) => tr("land"),
            Some(CoreKind::WorldWater | CoreKind::CityWater) => tr("lake"),
            _ => tr("painted area"),
        },
        Payload::Painted { kind: PaintedKind::MarkGroup, .. } => tr("painted marks"),
        Payload::Instance { .. } => tr("symbol"),
        Payload::FillArea(_) => tr("fill"),
        Payload::Line(l) => match l.shape {
            LineShape::River { .. } => tr("river"),
            LineShape::Route { class, .. } => match class {
                fantasymapcraft_doc::RouteClass::Road => tr("road"),
                fantasymapcraft_doc::RouteClass::Trail => tr("trail"),
                fantasymapcraft_doc::RouteClass::SeaRoute => tr("sea route"),
                fantasymapcraft_doc::RouteClass::MainStreet => tr("main street"),
                fantasymapcraft_doc::RouteClass::Street => tr("street"),
                fantasymapcraft_doc::RouteClass::Alley => tr("alley"),
            },
        },
        Payload::Label(_) if core == Some(CoreKind::BattleNotes) => tr("note"),
        Payload::Label(_) => tr("name"),
        Payload::Realm(_) => tr("realm"),
        Payload::Biome(_) => tr("ground colour"),
        Payload::Surface(s) => match s.kind {
            SurfaceKind::Square => tr("square"),
            SurfaceKind::Garden => tr("garden"),
            SurfaceKind::Field => tr("field"),
            SurfaceKind::Water => tr("water"),
            SurfaceKind::Quay => tr("quay"),
            SurfaceKind::Flagstone => tr("flagstone"),
            SurfaceKind::Planks => tr("planks"),
            SurfaceKind::Dirt => tr("earth"),
            SurfaceKind::Grass => tr("grass"),
            SurfaceKind::Pit => tr("pit"),
            SurfaceKind::Cave => tr("cave"),
            SurfaceKind::Bog => tr("bog"),
            SurfaceKind::Stone => tr("stone"),
            SurfaceKind::Rock => tr("cliff"),
            SurfaceKind::DeepWater => tr("deep water"),
        },
        Payload::Decoration(d) => match d {
            Decoration::ScaleBar(_) => tr("scale bar"),
            Decoration::Frame(_) => tr("frame"),
            Decoration::PlaceKey(_) => tr("key of places"),
            Decoration::Title(_) => tr("title box"),
        },
        Payload::Junction(_) => tr("junction"),
        Payload::Quarter(_) => tr("quarter"),
        Payload::Wall(_) => tr("town wall"),
        Payload::WallPlan(_) => tr("rooms and walls"),
        _ => tr("object"),
    }
}

/// The core layer holding the layer node `node`.
fn core_of(map: &Map, node: fantasymapcraft_doc::LayerId) -> Option<CoreKind> {
    map.layers().iter().find(|c| c.node(node).is_some()).map(|c| c.kind)
}

/// An object as said and shown: "Mirewood, forest", or "forest 12" when it has no name.
pub(crate) fn label(map: &Map, id: ObjectId, core: Option<CoreKind>) -> String {
    let Some(o) = map.object(id) else { return trf("object {id}", &[("id", &id.raw().to_string())]) };
    let kind = kind(o, core);
    let name = crate::i18n::object_name(o);
    match name.as_str() {
        "" => trf("{kind} {id}", &[("kind", kind), ("id", &id.raw().to_string())]),
        // A name that only repeats the kind ("Land") is said once.
        name if name.eq_ignore_ascii_case(kind) => name.to_owned(),
        name => trf("{name}, {kind}", &[("name", name), ("kind", kind)]),
    }
}

/// The point of object `id` that goes to the lattice when it is moved (map units): a symbol's own place, an area's upper left corner.
/// `None` for what goes by no lattice: a name, a line.
fn grip(map: &Map, id: ObjectId) -> Option<[f64; 2]> {
    let at = match map.object(id)?.payload() {
        Payload::Instance { xform, .. } => xform.point(),
        Payload::Surface(s) => s.area.bounds()?.min(),
        _ => return None,
    };
    let (x, y) = at.to_mu();
    Some([x.0, y.0])
}

/// [`grip`] of room `id`: the upper left corner of the box round it.
fn room_grip(map: &Map, id: u64) -> Option<[f64; 2]> {
    Some(fantasymapcraft_tools::rooms::seen(map)?.room_box(id)?[0])
}

/// Every room of the map's plan that can be selected.
fn every_room(map: &Map) -> Vec<(ObjectId, u64)> {
    let plan = fantasymapcraft_tools::rooms::plan_object(map).filter(|p| super::rooms::plan_blocked(map, *p).is_none());
    let rooms = fantasymapcraft_tools::rooms::plan_of(map).map(|p| p.rooms.iter().map(|r| r.id).collect::<Vec<_>>()).unwrap_or_default();
    plan.map(|p| rooms.into_iter().map(|r| (p, r)).collect()).unwrap_or_default()
}

/// What a click takes of a plan, as said and shown.
fn part_label(map: &Map, part: Part) -> String {
    match part {
        Part::Room(room) => super::rooms::room_label(map, room),
        Part::Wall { wall, .. } => super::rooms::wall_label(map, wall),
        Part::All => String::new(),
    }
}

/// `lines`, each of something that left the selection, the first few of them in full; `None` with none.
fn gone_said(lines: &[String]) -> Option<String> {
    let mut said: Vec<String> = lines.iter().take(NAMED).cloned().collect();
    if lines.len() > NAMED {
        said.push(trf("{n} more left it too.", &[("n", &crate::i18n::integer((lines.len() - NAMED) as u64))]));
    }
    (!said.is_empty()).then(|| said.join(" "))
}

/// The outline round opening `id` of the map's plan: its gap along its wall, as wide across as along (a leaf swung
/// open reaches that far), with a point on the side it faces, in grid points.
fn opening_ring(map: &Map, id: u64) -> Option<Vec<GridPoint>> {
    let (o, w) = fantasymapcraft_tools::rooms::seen(map)?.opening(id)?;
    let len = w.length();
    if len <= 0.0 {
        return None;
    }
    let d = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
    let n = w.across(o.faces).map(|v| v * o.width);
    let at = |t: f64, k: f64| GridPoint::from_mu(Mu(w.a[0] + d[0] * t + n[0] * k), Mu(w.a[1] + d[1] * t + n[1] * k)).ok();
    [at(o.at, -1.0), at(o.at + o.width, -1.0), at(o.at + o.width, 1.0), at(o.at + o.width / 2.0, 1.45), at(o.at, 1.0)].into_iter().collect()
}

/// The way opening `id` faces, as said: "east", or "east, into room 2".
pub(crate) fn opening_faces_in(view: &fantasymapcraft_tools::rooms::Seen, id: u64) -> Option<String> {
    let (o, w) = view.opening(id)?;
    let [x, y] = w.across(o.faces);
    let side = match (x.abs() > y.abs(), x > 0.0, y > 0.0) {
        (true, true, _) => tr("east"),
        (true, false, _) => tr("west"),
        (false, _, true) => tr("south"),
        (false, _, false) => tr("north"),
    };
    Some(match view.room_at(view.before(id, false)?) {
        Some(room) => trf("{side}, into room {room}", &[("side", side), ("room", &room.to_string())]),
        None => side.to_owned(),
    })
}

/// Why opening `id` of plan object `plan` cannot be selected or edited now, if it cannot (review of #891): the map's
/// plan is another object or has no such opening (an id the plan reuses after an undo names another opening only in
/// another plan object, or after this one left: the selection is checked each time the map changes and before each
/// edit); the plan object or its layer is locked, or the Openings layer is; the plan's layer, a group it is in, or the
/// Openings layer is hidden.
pub(crate) fn opening_blocked(map: &Map, plan: ObjectId, id: u64) -> Option<&'static str> {
    if !fantasymapcraft_tools::rooms::seen(map).is_some_and(|v| v.opening(id).is_some()) {
        return Some(tr("it is no longer on the map"));
    }
    openings_blocked(map, plan)
}

/// Why the openings of plan object `plan` cannot be selected or edited now, if they cannot: it is not the map's plan,
/// it or its layer is locked or the Openings layer is, or its layer, a group it is in or the Openings layer is hidden.
pub(crate) fn openings_blocked(map: &Map, plan: ObjectId) -> Option<&'static str> {
    let at = places(map, &BTreeSet::from([plan]));
    let ours = fantasymapcraft_tools::rooms::plan_object(map) == Some(plan);
    let (Some(object), Some((core, node)), true) = (map.object(plan), at.get(&plan), ours) else {
        return Some(tr("it is no longer on the map"));
    };
    let openings = map.layer(CoreKind::BattleOpenings);
    if object.locked() {
        Some(tr("its rooms and walls were locked"))
    } else if core.is_locked(node.id) || openings.is_none_or(|c| c.locked) {
        Some(tr("its layer was locked"))
    } else if !shown(core, node) || openings.is_some_and(|c| !c.visible) {
        Some(tr("its layer was hidden"))
    } else {
        None
    }
}

/// A Battle plan's opening as said and shown: "Door, shut, on room 1's north wall".
pub(crate) fn opening_label(map: &Map, id: u64) -> String {
    match fantasymapcraft_tools::rooms::seen(map) {
        Some(view) => opening_label_in(&view, id),
        None => trf("opening {id}", &[("id", &id.to_string())]),
    }
}

/// [`opening_label`], of the plan as `view` sees it.
pub(crate) fn opening_label_in(view: &fantasymapcraft_tools::rooms::Seen, id: u64) -> String {
    use fantasymapcraft_doc::OpeningKind;
    use fantasymapcraft_tools::rooms::Side;
    let Some((o, _)) = view.opening(id) else { return trf("opening {id}", &[("id", &id.to_string())]) };
    let kind = match o.kind {
        OpeningKind::Door => tr("Door"),
        OpeningKind::DoubleDoor => tr("Double door"),
        OpeningKind::SecretDoor => tr("Secret door"),
        OpeningKind::Window => tr("Window"),
        OpeningKind::Arch => tr("Arch"),
        OpeningKind::Portcullis => tr("Portcullis"),
    };
    let state = opening_state_word(o.state);
    match view.opening_place(id) {
        Some((Some((room, side)), _)) => {
            let side = match side {
                Side::North => tr("north"),
                Side::East => tr("east"),
                Side::South => tr("south"),
                Side::West => tr("west"),
            };
            trf("{kind}, {state}, on room {room}'s {side} wall", &[("kind", kind), ("state", state), ("room", &room.to_string()), ("side", side)])
        }
        Some((None, wall)) => trf("{kind}, {state}, on wall {wall}", &[("kind", kind), ("state", state), ("wall", &wall.to_string())]),
        None => kind.to_owned(),
    }
}

/// An opening's state in a word: "shut", "open", "locked".
pub(crate) fn opening_state_word(state: fantasymapcraft_doc::OpeningState) -> &'static str {
    match state {
        fantasymapcraft_doc::OpeningState::Closed => tr("shut"),
        fantasymapcraft_doc::OpeningState::Open => tr("open"),
        fantasymapcraft_doc::OpeningState::Locked => tr("locked"),
    }
}

/// "A, B and 3 more".
fn names(list: &[String]) -> String {
    let shown: Vec<&str> = list.iter().take(NAMED).map(String::as_str).collect();
    match list.len().saturating_sub(NAMED) {
        0 => shown.join(", "),
        more => trf("{names} and {n} more", &[("names", &shown.join(", ")), ("n", &crate::i18n::integer(more as u64))]),
    }
}

/// What a click on the canvas came to.
#[derive(Default)]
pub struct Clicked {
    pub said: Option<String>,
    /// Whether it took what was clicked: it is selected, or with Shift no longer is. What waits for the click is done with that alone,
    /// so a click that takes nothing calls it off.
    pub took: bool,
    /// The core layer of an object a plain click selected: the editor enters it (D21).
    pub enter: Option<CoreKind>,
}

impl Select {
    /// The selected objects, by id.
    pub fn ids(&self) -> Vec<ObjectId> {
        self.selection.ids().collect()
    }

    pub fn len(&self) -> usize {
        self.selection.len() + self.selection.rooms().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The selected rooms of the Battle map's plan, by their ids there.
    pub fn rooms(&self) -> Vec<u64> {
        self.selection.rooms().map(|(_, r)| r).collect()
    }

    /// The selected objects and rooms.
    pub fn chosen(&self) -> Chosen {
        Chosen { ids: self.ids(), rooms: self.rooms() }
    }

    /// The wall of the Battle map's plan selected alone, if one is: the plan's id and the wall's.
    pub fn wall(&self) -> Option<(ObjectId, u64)> {
        self.selection.wall().map(|(p, w, _)| (p, w))
    }

    /// The one room selected with nothing else, and its plan.
    pub(super) fn one_room(&self) -> Option<(ObjectId, u64)> {
        let mut rooms = self.selection.rooms();
        rooms.next().filter(|_| rooms.next().is_none() && self.selection.is_empty())
    }

    /// Selects `rooms` of the map's plan and `ids`, and nothing else. Whether that changed what is selected.
    pub(crate) fn select_rooms(&mut self, map: &Map, rooms: &[u64], ids: &[ObjectId]) -> bool {
        let Some(plan) = fantasymapcraft_tools::rooms::plan_object(map) else { return self.replace(map, ids) };
        let rooms: Vec<(ObjectId, u64)> = rooms.iter().map(|r| (plan, *r)).collect();
        self.supersede();
        let changed = self.selection.apply(Found::Things(ids, &rooms), false);
        if changed {
            self.changed(map);
        }
        changed
    }

    /// Selects wall `id` of plan `plan` alone; what is said.
    pub(crate) fn pick_wall(&mut self, map: &Map, plan: ObjectId, id: u64) -> String {
        let name = super::rooms::wall_label(map, id);
        if let Some(why) = super::rooms::part_blocked(map, plan, false, id) {
            return trf("{name} is not selected: {why}.", &[("name", &name), ("why", why)]);
        }
        self.supersede();
        if self.selection.apply(Found::Wall { plan, wall: id, room: None }, false) {
            self.changed(map);
        }
        trf("Selected {name}.", &[("name", &name)])
    }

    /// Selects room `id` of plan `plan` as a click on it does, or with `toggle` adds it or takes it away; what is said.
    pub(crate) fn pick_room(&mut self, map: &Map, plan: ObjectId, id: u64, toggle: bool) -> String {
        let name = super::rooms::room_label(map, id);
        if let Some(why) = super::rooms::part_blocked(map, plan, true, id) {
            return trf("{name} is not selected: {why}.", &[("name", &name), ("why", why)]);
        }
        self.supersede();
        if self.selection.apply(Found::Room(plan, id), toggle) {
            self.changed(map);
        }
        let n = crate::i18n::integer(self.len() as u64);
        match (toggle, self.selection.rooms().any(|r| r == (plan, id))) {
            (false, _) => trf("Selected {name}.", &[("name", &name)]),
            (true, true) => trf("Added {name}: {n} selected.", &[("name", &name), ("n", &n)]),
            (true, false) => trf("Removed {name}: {n} selected.", &[("name", &name), ("n", &n)]),
        }
    }

    /// Whether `id` is selected.
    pub fn contains(&self, id: ObjectId) -> bool {
        self.selection.contains(id)
    }

    /// The one opening of a Battle plan selected alone, if one is: the plan's id and the opening's.
    pub fn opening(&self) -> Option<(ObjectId, u64)> {
        self.selection.opening()
    }

    /// Drops the opening selected alone, which can no longer be edited ([`opening_blocked`]), as pruning would.
    pub(crate) fn forget_opening(&mut self, map: &Map) {
        if self.selection.retain_opening(|_, _| false) {
            self.refresh(map);
        }
    }

    /// Selects opening `id` of plan `plan` alone, as a click on it does; what is said. Not when it cannot be
    /// ([`opening_blocked`]): said why.
    pub(crate) fn select_opening(&mut self, map: &Map, plan: ObjectId, id: u64) -> String {
        if let Some(why) = opening_blocked(map, plan, id) {
            return trf("{name} is not selected: {why}.", &[("name", &opening_label(map, id)), ("why", why)]);
        }
        self.supersede();
        if self.selection.apply(Found::Opening(plan, id), false) {
            self.changed(map);
        }
        trf("Selected {name}.", &[("name", &opening_label(map, id))])
    }

    /// The look changed under the same view: the index's digest, which counts it, is worked out
    /// again, so an index (and a preview made from it) of the old look is not kept.
    pub(super) fn look_changed(&mut self) {
        self.digest = None;
    }

    /// Bumped on every change of the selection (the object nodes' membership follows it).
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// The core layers holding selected objects.
    pub fn touched(&self) -> &BTreeSet<CoreKind> {
        &self.touched
    }

    /// The user changed the selection.
    fn changed(&mut self, map: &Map) {
        self.held.clear();
        self.refresh(map);
    }

    /// The selection, or the map under it, is not what it was: what is read from both follows.
    fn refresh(&mut self, map: &Map) {
        self.generation = self.generation.wrapping_add(1);
        let ids: BTreeSet<ObjectId> = self.selection.ids().collect();
        let at = places(map, &ids);
        self.touched = at.values().map(|(c, _)| c.kind).collect();
        self.layers = at.values().map(|(c, n)| (c.kind, n.id)).collect();
        if self.selection.opening().is_some() {
            self.touched.insert(CoreKind::BattleOpenings);
        }
        self.part_names.clear();
        if self.selection.rooms().next().is_some() {
            let seen = fantasymapcraft_tools::rooms::seen(map).unwrap_or_default();
            self.part_names = self.selection.rooms().map(|(_, r)| ((true, r), super::rooms::room_label_in(map, &seen, r))).collect();
        }
        if let Some((_, wall, _)) = self.selection.wall() {
            self.part_names.insert((false, wall), super::rooms::wall_label(map, wall));
        }
        if !self.part_names.is_empty() {
            self.touched.insert(CoreKind::BattleWalls);
        }
        self.names.retain(|id, _| ids.contains(id));
        for (id, (core, _)) in at {
            self.names.insert(id, label(map, id, Some(core.kind)));
        }
        self.opening_name = self.selection.opening().map(|(_, o)| opening_label(map, o));
        self.opening_ring = self.selection.opening().and_then(|(_, o)| opening_ring(map, o));
    }

    /// Lets go of what is selected in layers other than `only`; what it says. Where all of it is, it was chosen there by name, in a
    /// search or in Layers, and stays, unless `only` was `entered` just now.
    fn keep_to(&mut self, map: &Map, only: CoreKind, entered: bool) -> Option<String> {
        // A room is its floor as well as its walls.
        let rooms = super::rooms::of_rooms(only);
        let there = |core: CoreKind| crate::app::tab_of(core) == Some(only);
        let there = |core: CoreKind| there(core) || rooms && core == CoreKind::BattleWalls && self.selection.ids().all(|id| !super::rooms::has_rooms(map, id));
        if self.touched.iter().all(|c| there(*c)) || !entered && !self.touched.iter().any(|c| there(*c)) {
            return None;
        }
        let ids: BTreeSet<ObjectId> = self.selection.ids().collect();
        let here: BTreeSet<ObjectId> = places(map, &ids).into_iter().filter(|(_, (core, _))| there(core.kind)).map(|(id, _)| id).collect();
        let had = self.held_count();
        let openings = there(CoreKind::BattleOpenings);
        self.selection.retain(|id| here.contains(&id));
        if !openings {
            self.selection.retain_opening(|_, _| false);
        }
        if !rooms {
            self.selection.retain_parts(|_, _, _| false);
        }
        self.changed(map);
        let gone = had - self.held_count();
        let said = fantasymapcraft_base::Message::plural(
            "{n} object in other layers is not selected any more, as only the active layer is selected from.",
            "{n} objects in other layers are not selected any more, as only the active layer is selected from.",
            gone as u64,
        );
        Some(crate::i18n::message(&said))
    }

    /// How many things are selected, a door or a wall alone among them.
    fn held_count(&self) -> usize {
        self.len() + usize::from(self.selection.opening().is_some()) + usize::from(self.selection.wall().is_some())
    }

    /// Once a frame: prunes after a change of the view, takes what the workers finished, and
    /// starts the build the view needs while Select is in hand (`active`). What it says, in order.
    pub fn frame(&mut self, scene: &Scene<'_>, on: &OnScreen, active: bool) -> Vec<String> {
        let mut said = std::mem::take(&mut self.notices);
        self.active = active;
        self.dropped.clear();
        if self.pruned != Some(scene.view) {
            said.extend(self.prune(scene.map));
            self.pruned = Some(scene.view);
            // What the card says may no longer hold (an object unlocked, deleted): it goes.
            if self.left.take().is_some() {
                self.generation = self.generation.wrapping_add(1);
            }
        }
        said.extend(self.take_box(scene));
        // With "Only the active layer" on, nothing of another layer stays selected: what is seen selected is what every key, drag
        // and command goes to.
        match self.only(false) {
            Some(only) if self.kept_to != Some((only, self.generation)) => {
                let entered = self.kept_to.is_none_or(|(kept, _)| kept != only);
                said.extend(self.keep_to(scene.map, only, entered));
                self.kept_to = Some((only, self.generation));
            }
            Some(_) => {}
            None => self.kept_to = None,
        }
        self.reap();
        // A box checked against an older view is stopped at once; what it holds stays counted
        // until its worker exits.
        if let Some(b) = self.boxing.take_if(|b| b.view != scene.view) {
            let mode = b.mode;
            self.abandon(b);
            said.push(
                mode.says("The map changed while the box was checked; draw it again.", "The map changed while the shape was checked; draw it again.")
                    .to_owned(),
            );
        }
        self.take_build();
        if !active {
            // Nothing is built or picked, and a build under way stops: the digest waits for Select
            // (a stroke changes the view every frame). A shape half drawn and the left-out card
            // are let go.
            (self.build, self.wants, self.before) = (None, None, None);
            self.drawing = None;
            said.extend(self.cancel_held("Drag cancelled: the tool changed."));
            self.forget_clicks();
            self.polygon.clear();
            if self.left.take().is_some() {
                self.generation = self.generation.wrapping_add(1);
            }
            return said;
        }
        // The faces are inputs too: labels are hit only where they are drawn in them.
        let faces = scene.fonts.digest();
        let digest = match self.digest {
            Some((v, f, d)) if v == scene.view && f == faces => d,
            _ => {
                let d = inputs(scene.map, scene.view, scene.look, scene.packs, scene.fonts).ok().and_then(|i| i.digest());
                self.digest = Some((scene.view, faces, d));
                d
            }
        };
        let Some(digest) = digest else {
            (self.need, self.wants) = (None, None);
            said.extend(self.cancel_held("Drag cancelled: the selection index could not be built."));
            self.forget_clicks();
            return said;
        };
        let seen = self.reach.map_or(Some(scene.map.meta().extent), |r| r.seen);
        let area = on.area().zip(seen).and_then(|(a, seen)| meet(a, seen));
        let need = Need { view: scene.view, digest, area };
        self.need = Some(need);
        // A new key drops the old index (one is kept) and any build that no longer serves.
        if self.index.as_ref().is_some_and(|(k, _)| k.view != need.view || k.digest != need.digest) {
            // Kept beside the next one only where there is room for both.
            let before = self.index.take().map(|(_, index)| index).or(self.before.take());
            self.before = before.filter(|b| b.bytes().is_some_and(|bytes| self.room.is_none_or(|room| bytes < room / 3)));
            self.drawn = None;
            self.hover = None;
        }
        if self.build.as_ref().is_some_and(|(k, ..)| !k.serves(&need)) {
            self.build = None;
        }
        if self.stopped.as_ref().is_some_and(|(k, _)| !k.serves(&need)) {
            self.stopped = None;
        }
        let served = self.index.as_ref().is_some_and(|(k, _)| k.serves(&need));
        self.wants = (!served && self.build.is_none() && self.stopped.is_none() && area.is_some()).then_some(need);
        said.extend(self.resolve_held(scene, on));
        said.extend(self.click_held(scene.map, on));
        said
    }

    /// Makes the held clicks, in order, once the index serves the view. What the last one says.
    /// Nothing to wait for (a build stopped or refused, which the status line says) drops them.
    fn click_held(&mut self, map: &Map, on: &OnScreen) -> Option<String> {
        if self.held_clicks.is_empty() || self.building() {
            return None;
        }
        let (mut held, then, mode) = (std::mem::take(&mut self.held_clicks), self.then.take(), self.settings.mode);
        self.ready()?;
        held.retain(|c| c.mode == mode);
        let (mut said, mut took) = (None, !held.is_empty());
        for c in held {
            let done = self.click(map, c.at, on, c.shift, c.alt);
            self.entered = done.enter.or(self.entered);
            took &= done.took;
            said = done.said;
        }
        if took {
            self.due = then.map(|then| Due { then, ids: self.selection.clone(), moment: self.moment });
        } else if then.is_some() {
            said = said.map(|said| format!("{said} {}", tr("So nothing was done with what was selected before.")));
        }
        said
    }

    /// The map as it is now: a click still held that was made on another, or before an undo or another program's edit, is called
    /// off with what waits for it, for what lies there now may be something else.
    pub(crate) fn now(&mut self, moment: Moment) {
        self.moment = moment;
        let off = self.held_clicks.iter().any(|c| c.moment != moment);
        if off {
            self.forget_clicks();
        }
        self.called_off |= off | self.due.take_if(|due| due.moment != moment).is_some();
    }

    /// Whether a click was called off since the last time ([`Select::now`]).
    pub(crate) fn take_called_off(&mut self) -> bool {
        std::mem::take(&mut self.called_off)
    }

    /// Drops the clicks held for the index. Whether there were any.
    pub(crate) fn drop_clicks(&mut self) -> bool {
        let any = !self.held_clicks.is_empty();
        self.forget_clicks();
        any
    }

    /// The clicks held go, and what was to be done with what they select.
    fn forget_clicks(&mut self) {
        self.held_clicks.clear();
        self.then = None;
    }

    /// Whether a click waits for the index.
    pub(crate) fn holding_click(&self) -> bool {
        !self.held_clicks.is_empty()
    }

    /// A key pressed after a click that still waits for the index: `then` is done once the click is made, with what it selected,
    /// and not with what is selected now. Whether it waits.
    pub(crate) fn hold_then(&mut self, then: Then) -> bool {
        if !self.holding_click() {
            return false;
        }
        self.then = Some(match (self.then, then) {
            (Some(Then::Move(a)), Then::Move(b)) => Then::Move(a.and(b)),
            _ => then,
        });
        true
    }

    /// What was to be done with what a held click selected, now that it is made; once, and only while that alone is selected.
    pub(crate) fn take_due(&mut self, wanted: impl Fn(Then) -> bool) -> Option<Then> {
        let due = self.due.take_if(|due| wanted(due.then))?;
        (due.ids == self.selection).then_some(due.then)
    }

    /// A click where the last one was selects the same again, and not what stands behind it.
    pub(super) fn click_anew(&mut self) {
        self.last_click = None;
    }

    /// The core layer a held click went to, once.
    pub(super) fn take_entered(&mut self) -> Option<CoreKind> {
        self.entered.take()
    }

    /// Drops a held pointer gesture once, with its reason.
    pub(super) fn cancel_held(&mut self, reason: &'static str) -> Option<String> {
        self.held_press.take()?;
        self.notices.retain(|s| s != tr("Getting the selection ready…"));
        self.press = None;
        Some(tr(reason).to_owned())
    }

    /// Replays the endpoints of a held move or box, including release modifiers.
    /// Lassos are refused while building because their path cannot be replayed from endpoints.
    fn resolve_held(&mut self, scene: &Scene<'_>, on: &OnScreen) -> Option<String> {
        let held = self.held_press?;
        if held.generation != self.generation || self.need.is_none_or(|n| n.view != held.view) || held.mode != self.settings.mode {
            return self.cancel_held("Drag cancelled: the selection or the view changed.");
        }
        if self.ready().is_none() {
            return if self.building() { None } else { self.cancel_held("Drag cancelled: the selection index could not be built.") };
        }
        self.held_press = None;
        self.press(scene.map, held.from, on, false, held.alt);
        self.drag(held.to, on);
        held.released.and_then(|(shift, alt)| self.release(shift, alt))
    }

    /// What to reserve for the build the view needs, on a map of `map` bytes, when one is to start: the least it is worth trying
    /// in, and what it is expected to need, by the last one's need and how much the map has grown since. The build keeps to what
    /// it gets ([`Work::in_room`]): one that needs more stops, and is begun again with more. Measured (#344): a first one needs
    /// up to four times the bytes of its map, but for long rivers and rough biomes, which take far more in the making.
    pub fn wants_build(&self, map: u64) -> Option<[u64; 2]> {
        let need = self.wants?;
        let least = self.short.as_ref().filter(|(key, _)| key.serves(&need)).map_or(256 << 10, |(_, needed)| *needed);
        let most = self.last.map_or(map.saturating_mul(4), |(needed, of)| {
            let grown = (map as f64 / of.max(1) as f64).max(1.0);
            // A float cast saturates.
            (needed as f64 * grown * 1.25) as u64
        });
        // With less room than that it is tried in what there is.
        let most = most.saturating_add(256 << 10);
        Some([least, self.room.map_or(most, |room| most.min(room))])
    }

    /// A build that had no room is asked for again.
    pub(crate) fn try_again(&mut self) {
        self.refused_beside = None;
        self.stopped.take_if(|(_, why)| matches!(why, Stopped::NoRoom(_)));
        self.wants = self.need.filter(|n| self.active && self.stopped.is_none() && self.build.is_none() && n.area.is_some() && self.ready().is_none());
    }

    /// What the build under way has reserved.
    pub(super) fn building_bytes(&self) -> u64 {
        self.build.as_ref().map_or(0, |(_, _, [bytes, _])| *bytes)
    }

    /// Starts the build the view needs in the memory reserved for it, which it holds until it has ended. Where that waits for
    /// others to end, it is asked for again; without room for it, selecting by pointer pauses, said, until there may be.
    pub(crate) fn start_build(&mut self, scene: &Scene<'_>, map_bytes: u64, work: Result<HostWork, NotNow>) {
        // The view may have changed since: the frame asks anew.
        let Some(need) = self.wants.filter(|n| n.view == scene.view) else { return };
        let Some(view_area) = need.area else { return };
        let page = scene.map.meta().extent;
        let reach = self.reach.unwrap_or(Reach { seen: Some(page), all: page, tile: 0 });
        let Some(area) = built_for(view_area, page, &reach) else { return };
        let key = Key { view: need.view, digest: need.digest, area };
        let work = match work {
            Ok(work) => work,
            Err(NotNow::Waits) => return,
            Err(NotNow::NoRoom) => {
                let least = self.room.map_or(0, |r| r.saturating_add(1));
                (self.wants, self.stopped) = (None, Some((key, Stopped::NoRoom(least))));
                return;
            }
        };
        self.wants = None;
        let bytes = work.bytes();
        let before = self.before.clone().filter(|b| b.area() == area);
        self.lent = before.as_ref().map(Arc::downgrade).unwrap_or_default();
        let (map, look, packs, fonts, hold) = (scene.map.clone(), scene.look.clone(), scene.packs.to_vec(), scene.fonts, Arc::clone(&self.hold));
        let started = Worker::start("hit index", move |cancel| {
            wait_while_held(&hold);
            let built = inputs(&map, key.view, &look, &packs, fonts).map_err(|_| DeriveError::OutOfRange { field: "look" }).and_then(|inputs| {
                let mut meter = Work::new(allowance(), cancel, &NoProgress).in_room(bytes);
                if let Some(index) = before.map(|b| b.followed(&inputs, &mut meter)).transpose()?.flatten() {
                    // What it took says nothing of what a whole build takes.
                    return Ok((index, None));
                }
                HitIndex::build(&inputs, area, &mut meter).map(|index| (index, Some(meter.room_needed())))
            });
            drop(map);
            (work, built)
        });
        match started {
            Ok(w) => self.build = Some((key, w, [bytes, map_bytes])),
            Err(e) => self.stopped = Some((key, Stopped::Refused(e))),
        }
    }

    /// Whether what stands at `at` (map units) is on the page of `map`, or beside it on a tile that is on screen.
    pub(super) fn shows(&self, map: &Map, at: [f64; 2]) -> bool {
        let Ok(p) = GridPoint::from_mu(Mu(at[0]), Mu(at[1])) else { return false };
        map.meta().extent.contains(p) || self.reach.and_then(|r| r.seen).is_some_and(|seen| seen.contains(p))
    }

    /// All the canvas has of `map` at this zoom: its page and what lies beside it on the same tiles.
    fn drawn_to(&self, map: &Map) -> GridRect {
        self.reach.map_or(map.meta().extent, |r| r.all)
    }

    /// The memory the caches have left changed: what the index and extents may hold. Past it the
    /// extents go, then the index, and pointer selection pauses until it changes again.
    pub fn set_room(&mut self, bytes: u64) {
        let bytes = self.room_cap.map_or(bytes, |cap| cap.min(bytes));
        self.room = Some(bytes);
        if matches!(self.stopped, Some((_, Stopped::NoRoom(least))) if bytes >= least) {
            self.stopped = None;
        }
        if self.bytes() > bytes {
            (self.extents, self.before) = (None, None);
        }
        let holds = self.bytes();
        if holds > bytes
            && let Some((key, _)) = self.index.take()
        {
            self.drawn = None;
            self.hover = None;
            self.stopped = Some((key, Stopped::NoRoom(holds)));
        }
    }

    pub(crate) fn take_build(&mut self) {
        let Some((key, w, [reserved, map])) = &self.build else { return };
        let Some(done) = w.poll() else { return };
        let (key, reserved, map) = (*key, *reserved, *map);
        self.build = None;
        // The memory reserved for it goes back as it is taken.
        let done = done.map(|(_, built)| built);
        match &done {
            Ok(Ok((_, Some(needed)))) => self.last = Some((*needed, map)),
            // Not known how much more it needs: twice as much at least.
            Ok(Err(DeriveError::OutOfRoom { needed, .. })) => {
                self.last = Some(((*needed).max(reserved.saturating_mul(2)), map));
                self.short = Some((key, *needed));
            }
            _ => {}
        }
        match done.map(|built| built.map(|(index, _)| index)) {
            // Where there is as much, it is begun again with more.
            Ok(Err(DeriveError::OutOfRoom { needed, .. })) if self.room.is_none_or(|room| room >= needed) => {}
            Ok(Err(DeriveError::OutOfRoom { needed, .. })) => self.stopped = Some((key, Stopped::NoRoom(needed))),
            Ok(Ok(index)) if self.room.is_some_and(|r| index.bytes().is_none_or(|b| b > r)) => {
                self.stopped = Some((key, Stopped::NoRoom(index.bytes().unwrap_or(u64::MAX))));
            }
            Ok(Ok(index)) => {
                self.index = Some((key, Arc::new(index)));
                self.before = None;
                self.drawn = None;
                self.hover = None;
            }
            Ok(Err(DeriveError::Cancelled)) => self.stopped = Some((key, Stopped::Cancelled)),
            Ok(Err(DeriveError::OverBudget { .. })) => {
                self.stopped = Some((key, Stopped::Refused(tr("Selecting by pointer is paused here: too much to search; zoom in.").to_owned())));
            }
            Ok(Err(e)) => self.stopped = Some((key, Stopped::Refused(message(&e.message())))),
            Err(e) => self.stopped = Some((key, Stopped::Refused(e))),
        }
    }

    /// The index that serves the view, when it is built.
    fn ready(&self) -> Option<&Arc<HitIndex>> {
        let need = self.need?;
        self.index.as_ref().filter(|(k, _)| k.serves(&need)).map(|(_, i)| i)
    }

    /// The outlines last drawn over the map (tests).
    pub(crate) fn marks(&self) -> &[overlay::Outline] {
        self.drawn.as_ref().map_or(&[], |d| &d.outlines)
    }

    /// Whether `id` is cut away whole by the paper's trim or a frame that ends the map; `None` when the index serving the view, if
    /// there is one, does not draw it.
    pub(crate) fn cut_away(&self, id: ObjectId) -> Option<bool> {
        self.ready()?.cut_away(id)
    }

    /// Whether pointer selection is paused: no index serves the view (pending, stopped or refused).
    pub fn paused(&self) -> bool {
        self.active && self.need.is_some_and(|n| n.area.is_some()) && self.ready().is_none()
    }

    /// Whether a hit index build for the view is under way: a press made now is held for it
    /// (#533), where one stopped or refused offers nothing to wait for.
    pub(crate) fn building(&self) -> bool {
        (self.build.is_some() || self.wants.is_some()) && self.ready().is_none()
    }

    /// Whether a press is held for the index being built (#533).
    pub(super) fn holding_press(&self) -> bool {
        self.held_press.is_some()
    }

    /// The area the index serving the view searches, when it is built (tests).
    pub fn index_area(&self) -> Option<GridRect> {
        self.ready().and(self.index.as_ref()).map(|(k, _)| k.area)
    }

    /// Whether a box or lasso is being dragged.
    pub fn drawing_box(&self) -> bool {
        self.drawing.is_some()
    }

    /// The polygon's points placed so far, in map units.
    pub fn polygon(&self) -> &[[f64; 2]] {
        &self.polygon
    }

    /// Whether a worker is busy (the editor asks for frames to see it finish).
    pub fn working(&self) -> bool {
        self.build.is_some()
            || self.wants.is_some()
            || self.boxing.is_some()
            || self.wanted.is_some()
            || self.held_press.is_some()
            || !self.abandoned.is_empty()
    }

    /// A newer selection gesture: the box being checked, if any, is stopped, and its result will
    /// be dropped (review round 1).
    fn supersede(&mut self) {
        self.chosen_now = true;
        self.gesture = self.gesture.wrapping_add(1);
        if let Some(said) = self.cancel_held("Drag cancelled: the selection or the view changed.") {
            self.notices.push(said);
        }
        self.forget_clicks();
        self.wanted = None;
        self.waiting = None;
        if self.left.take().is_some() {
            // The outlines drawn change.
            self.generation = self.generation.wrapping_add(1);
        }
        if let Some(b) = self.boxing.take() {
            self.abandon(b);
        }
    }

    /// Stops a box's check and keeps what it holds counted until its worker exits.
    fn abandon(&mut self, b: Boxing) {
        b.worker.cancel();
        self.abandoned.push(b);
    }

    /// Lets go of the stopped boxes whose workers have exited, taking back their extents.
    fn reap(&mut self) {
        let mut i = 0;
        while let Some(b) = self.abandoned.get(i) {
            match b.worker.poll() {
                None => i += 1,
                Some(done) => {
                    self.abandoned.swap_remove(i);
                    if let (Ok((_, extents)), None) = (done, &self.extents) {
                        self.extents = Some(extents);
                    }
                }
            }
        }
    }

    /// What the status line says of selecting by pointer, if anything: a box being checked, the
    /// index being built, stopped or refused.
    pub fn status(&self) -> Option<String> {
        if self.held_press.is_some() {
            return Some(tr("Getting the selection ready…").to_owned());
        }
        if let Some(b) = &self.boxing {
            return Some(b.mode.says("Finding what the box holds…", "Finding what the shape holds…").to_owned());
        }
        if let (Some(_), Some(why)) = (&self.wanted, self.waiting) {
            return Some(why.to_owned());
        }
        if !self.paused() {
            return None;
        }
        Some(match &self.stopped {
            Some((_, Stopped::Cancelled)) => tr("Finding objects stopped: click on the map to look again.").to_owned(),
            Some((_, Stopped::Refused(why))) => why.clone(),
            Some((_, Stopped::NoRoom(_))) => tr("Selecting by pointer is paused: too little memory is left to search the map.").to_owned(),
            None => tr("Finding objects on the map…").to_owned(),
        })
    }

    /// Whether [`Select::status`] says why finding objects stopped, and not that it goes on.
    pub fn stopped(&self) -> bool {
        let waits = self.held_press.is_some() || self.boxing.is_some() || self.wanted.is_some() && self.waiting.is_some();
        !waits && self.stopped.is_some() && self.paused()
    }

    /// What the pointer is over, for the status line: "Mirewood, forest · Terrain", or why a click takes nothing there.
    pub fn hover_text(&self) -> Option<&str> {
        let h = self.hover.as_ref()?;
        h.over.as_ref().map(|(.., s)| s.as_str()).or(h.why.as_deref())
    }

    /// Whether [`Select::hover_text`] says why a click takes nothing there, in words of its own.
    pub(crate) fn hover_refuses(&self) -> bool {
        self.hover.as_ref().is_some_and(|h| h.over.is_none() && h.why.is_some())
    }

    /// Sets or clears the temporarily shown object (e.g. the current search result), drawn with
    /// the hover outline without selecting it. Returns whether the preview changed.
    pub(crate) fn set_preview(&mut self, preview: Option<(ObjectId, String)>) -> bool {
        if self.preview == preview {
            return false;
        }
        self.preview = preview;
        true
    }

    /// The temporarily shown object's description for the status line, if any.
    pub fn preview_text(&self) -> Option<&str> {
        self.preview.as_ref().map(|(_, s)| s.as_str())
    }

    /// The drawn bounds of one object in the hit index serving the view, if present.
    pub(crate) fn object_bounds(&self, id: ObjectId) -> Option<GridRect> {
        let index = self.ready()?;
        index
            .outlines_of(|oid| (oid == id).then_some(Style::Hover))
            .into_iter()
            .filter_map(|(_, o)| match o.geom {
                Geom::Region(r) => r.bounds(),
                Geom::Box(c) => GridRect::bounding(c.iter().copied()),
            })
            .reduce(GridRect::union)
    }

    /// The tolerance at the view's scale, in quanta (C3).
    fn tolerance(on: &OnScreen) -> Quanta {
        let mu = (TOLERANCE_PT / on.scale).min(MAX_TOLERANCE_MU);
        Quanta((mu * QUANTA_PER_MU as f64).round() as i64)
    }

    /// Every object hit at `at` (map units), topmost first; `None` while paused.
    fn pick(&self, at: [f64; 2], on: &OnScreen) -> Option<Picked> {
        let index = self.ready()?;
        // Nothing is found where nothing is drawn.
        let p = GridPoint::from_mu(Mu(at[0]), Mu(at[1])).ok().filter(|p| self.reach.is_none_or(|r| r.seen.is_some_and(|seen| seen.contains(*p))));
        Some(p.and_then(|p| index.pick(p, Self::tolerance(on), None)).unwrap_or(Picked { hits: Vec::new(), skipped_marks: 0 }))
    }

    /// What a menu asked for at `at` is about.
    pub(super) fn under(&self, map: &Map, at: [f64; 2], on: &OnScreen) -> Under {
        let Some(picked) = self.pick(at, on) else { return if self.building() { Under::Waits } else { Under::Nothing } };
        // Land and sea are the ground, until they are selected; a lake is a thing on it, and so is a frame, hit on its lines alone.
        let thing = |h: &&Hit| {
            let lake = landmass(map, h.object) && core_of(map, h.layer) == Some(CoreKind::WorldWater);
            let frame = matches!(map.object(h.object).map(|o| o.payload()), Some(Payload::Decoration(_)));
            !ground(map, h.object) || lake || frame || self.selection.contains(h.object)
        };
        let own: Vec<LayerId> = self.layer.and_then(|k| map.layer(k)).map(|c| c.nodes.iter().map(|n| n.id).collect()).unwrap_or_default();
        let things = Picked { hits: picked.hits.iter().filter(thing).copied().collect(), skipped_marks: 0 };
        let hit = things.first_unlocked_in(&own).or_else(|| things.first_unlocked()).or_else(|| things.hits.first()).copied();
        // The menu of a locked thing seen there is about that, and unlocks it.
        let hit = barred(&things.hits, hit.map(|h| h.object)).or(hit);
        hit.map_or(Under::Nothing, |h| match self.part_of(map, &h) {
            // The one selected, or one that stands on its own.
            _ if h.part.wall.is_some_and(|(w, free)| free || self.wall() == Some((h.object, w))) => {
                h.part.wall.map_or(Under::Nothing, |(w, _)| Under::Wall((h.object, w, h.locked)))
            }
            Part::Room(room) | Part::Wall { room: Some(room), .. } => Under::Room((h.object, room, h.locked)),
            _ => Under::Object((h.object, core_of(map, h.layer), h.locked)),
        })
    }

    /// What a click selects of `picked` (D159, D343): the active core layer's topmost unlocked hit, unless another layer's drawing
    /// hides it there ([`Picked::first_unlocked_in`]), else the topmost unlocked hit of any layer; of the active one alone with "Only the active layer"
    /// ticked or `alt` held. A locked thing seen over it stops the click, and land is taken on its own tab alone (D365).
    fn aim(&self, map: &Map, picked: &Picked, alt: bool) -> Aim {
        let (hits, target) = match self.only(alt) {
            Some(only) => {
                let seen: Vec<Hit> = self.seen(map, picked, only).collect();
                let target = seen.iter().find(|h| !h.locked).copied();
                (seen, target)
            }
            None => {
                let own: Vec<LayerId> = self.layer.and_then(|k| map.layer(k)).map(|c| c.nodes.iter().map(|n| n.id).collect()).unwrap_or_default();
                (picked.hits.clone(), picked.first_unlocked_in(&own).or_else(|| picked.first_unlocked()).copied())
            }
        };
        if let Some(h) = barred(&hits, target.map(|h| h.object)) {
            return Aim::Locked(h);
        }
        // Of a locked thing that hides nothing, a realm's wash, say, it is told where nothing else is there.
        let target = target.or_else(|| hits.first().copied()).or_else(|| picked.hits.first().filter(|h| land(map, h)).copied());
        match target {
            None => Aim::Nothing,
            Some(h) if h.locked => Aim::Locked(h),
            Some(h) if land(map, &h) && self.layer != core_of(map, h.layer) => Aim::Land(h),
            Some(h) => Aim::Takes(h),
        }
    }

    /// The next of what `picked` holds behind the one the last click took at the same place, while that is all that is selected:
    /// round to the front again after the last, and never the ground they stand on.
    fn behind(&self, map: &Map, picked: &Picked, at: [f64; 2], on: &OnScreen, alt: bool) -> Option<Hit> {
        let (was, id) = self.last_click?;
        let near = on.screen(was).distance(on.screen(at)) <= TOLERANCE_PT as f32;
        if !near || self.selection.len() != 1 || !self.selection.contains(id) {
            return None;
        }
        let of_layer: Vec<Hit> = match self.only(alt) {
            Some(only) => self.seen(map, picked, only).collect(),
            None => picked.hits.clone(),
        };
        // Not past a locked thing, which hides what is behind it.
        let there: Vec<Hit> =
            of_layer.into_iter().take_while(|h| !(h.locked && h.hides)).filter(|h| !h.locked && h.opening.is_none() && !ground(map, h.object)).collect();
        let last = there.iter().position(|h| h.object == id)?;
        there.get((last + 1) % there.len()).copied()
    }

    /// The hits of `picked` on the tab of the core layer `only`, topmost first. On a Battle map's Walls a hit may be of a door or a
    /// window; on Floors it is of the room.
    fn seen<'a>(&self, map: &'a Map, picked: &'a Picked, only: CoreKind) -> impl Iterator<Item = Hit> + use<'a> {
        let openings = only == CoreKind::BattleWalls;
        let of = move |h: &Hit| {
            let own = map.layers().iter().filter(|c| crate::app::tab_of(c.kind) == Some(only)).any(|c| c.node(h.layer).is_some());
            own || only == CoreKind::BattleFloors && h.part.room.is_some()
        };
        picked.hits.iter().filter(move |h| of(h)).map(move |h| {
            let mut h = *h;
            h.opening = h.opening.filter(|_| openings);
            h
        })
    }

    /// What a click on `h` takes of it: of a plan's rooms the one there, or the wall there when a room it is of, on either side, is all
    /// that is selected; a wall that stands on its own at once.
    fn part_of(&self, map: &Map, h: &Hit) -> Part {
        let part = h.part;
        let Some(Payload::WallPlan(plan)) = map.object(h.object).map(|o| o.payload()) else { return Part::All };
        let chosen = self.one_room().filter(|(p, _)| *p == h.object).map(|(_, r)| r);
        let of_chosen = |id: u64| chosen.filter(|_| plan.walls.iter().any(|w| w.id == id && (w.left == chosen || w.right == chosen)));
        match (part.room, part.wall) {
            (_, Some((wall, true))) => Part::Wall { wall, room: None },
            (_, Some((wall, _))) if of_chosen(wall).is_some() => Part::Wall { wall, room: chosen },
            (Some(room), _) => Part::Room(room),
            _ => Part::All,
        }
    }

    /// The pointer at `pos` (`None`: not over the canvas): what a click there would select.
    pub fn hover(&mut self, map: &Map, on: &OnScreen, pos: Option<Pos2>, alt: bool) {
        // While a shape is drawn or a polygon placed, a click adds to it: hover names nothing.
        let Some(pos) = pos.filter(|_| self.drawing.is_none() && self.polygon.is_empty()) else {
            self.hover = None;
            return;
        };
        if self
            .hover
            .as_ref()
            .is_some_and(|h| h.at == pos && h.on == *on && h.layer == self.layer && h.only == self.only(alt) && h.generation == self.generation)
        {
            return;
        }
        let aim = self.pick(on.map(pos), on).map_or(Aim::Nothing, |p| self.aim(map, &p, alt));
        let why = aim.why(map);
        let over = aim.hit().map(|h| match h.opening {
            Some((o, _)) => (h.object, Part::All, format!("{} · {}", opening_label(map, o), tr(CoreKind::BattleWalls.english_name()))),
            None if self.part_of(map, &h) != Part::All => {
                let part = self.part_of(map, &h);
                let mut said = part_label(map, part);
                // A drag draws a box from one that is not selected, though a person would try to move it at once.
                if let Part::Room(room) = part
                    && !self.selection.rooms().any(|r| r == (h.object, room))
                {
                    said = format!("{said} · {}", tr("click it, then drag to move it"));
                }
                (h.object, part, said)
            }
            None => {
                let core = core_of(map, h.layer);
                let layer = core.map_or("", |c| tr(c.english_name()));
                let label = label(map, h.object, core);
                // "Land" on the Land layer is said once.
                (h.object, Part::All, if label == layer { label } else { format!("{label} · {layer}") })
            }
        });
        self.hover = Some(Hovered { at: pos, on: *on, layer: self.layer, only: self.only(alt), generation: self.generation, over, why });
    }

    /// A click, or Space at the keyboard cursor, at `at` (map units), with Shift and Alt held or
    /// not. In Polygon mode one on empty map or the ground places the polygon's first point, and
    /// every one after another point.
    pub fn click(&mut self, map: &Map, at: [f64; 2], on: &OnScreen, shift: bool, alt: bool) -> Clicked {
        if self.settings.mode == Mode::Polygon {
            let starts = || self.pick(at, on).is_some_and(|p| self.aim(map, &p, alt).hit().is_none_or(|h| ground(map, h.object)));
            if !self.polygon.is_empty() || starts() {
                return Clicked { said: self.point(at, on, shift, alt), ..Clicked::default() };
            }
        }
        let mut held = std::mem::take(&mut self.held_clicks);
        self.supersede();
        self.due = None;
        let Some(picked) = self.pick(at, on) else {
            let cancelled = matches!(self.stopped, Some((_, Stopped::Cancelled)));
            // A build is under way, or starts again for this click: the click is made once it is
            // ready. Without Shift it selects anew, so the ones before it no longer count; in
            // Polygon mode each places a point.
            if self.building() || cancelled {
                let mode = self.settings.mode;
                if !shift && mode != Mode::Polygon {
                    held.clear();
                }
                held.push(HeldClick { at, shift, alt, mode, moment: self.moment });
                self.held_clicks = held;
            }
            if cancelled {
                // A click starts a stopped build again.
                self.stopped = None;
            }
            return Clicked { said: self.status().or_else(|| Some(tr("Finding objects on the map…").to_owned())), ..Clicked::default() };
        };
        let behind = self.behind(map, &picked, at, on, alt).filter(|_| !shift);
        let aim = behind.map_or_else(|| self.aim(map, &picked, alt), Aim::Takes);
        let hit = aim.hit();
        self.last_click = hit.filter(|h| !shift && h.opening.is_none()).map(|h| (at, h.object));
        // A door, window or arch is selected alone (R7), unless its layer is locked; with Shift, its plan.
        if let Some((h, (o, locked))) = hit.and_then(|h| h.opening.map(|o| (h, o))).filter(|_| !shift) {
            let name = opening_label(map, o);
            if locked {
                let changed = self.selection.clear();
                if changed {
                    self.changed(map);
                }
                let locked = trf("{name} is in the locked Openings layer, so it is not selected.", &[("name", &name)]);
                return Clicked { said: Some(if changed { format!("{locked} {}", tr("Selection cleared.")) } else { locked }), ..Clicked::default() };
            }
            if let Some(why) = opening_blocked(map, h.object, o) {
                return Clicked { said: Some(trf("{name} is not selected: {why}.", &[("name", &name), ("why", why)])), ..Clicked::default() };
            }
            if self.selection.apply(Found::Opening(h.object, o), false) {
                self.changed(map);
            }
            return Clicked { said: Some(trf("Selected {name}.", &[("name", &name)])), took: true, enter: Some(CoreKind::BattleOpenings) };
        }
        // Of a plan a room, or one wall (D334).
        if let Some((h, part)) = hit.map(|h| (h, self.part_of(map, &h))).filter(|(_, p)| *p != Part::All) {
            let enter = self.layer.is_none_or(|l| !super::rooms::of_rooms(l)).then_some(CoreKind::BattleWalls).filter(|_| !shift);
            let said = match part {
                Part::Room(room) => self.pick_room(map, h.object, room, shift),
                Part::Wall { room: Some(room), .. } if shift => self.pick_room(map, h.object, room, true),
                Part::Wall { wall, room } if !shift => {
                    if self.selection.apply(Found::Wall { plan: h.object, wall, room }, false) {
                        self.changed(map);
                    }
                    let said = trf("Selected {name}.", &[("name", &super::rooms::wall_label(map, wall))]);
                    if room.is_some() { format!("{said} {}", tr("Escape goes back to the room.")) } else { said }
                }
                _ => tr("A wall is selected alone: click it without Shift.").to_owned(),
            };
            return Clicked { said: Some(said), took: true, enter };
        }
        // What is there in another layer is told of, so the click is not taken for a miss, and what is selected stays.
        if let (None, Some(only)) = (hit, self.only(alt))
            && self.seen(map, &picked, only).next().is_none()
            && let Some(h) = picked.hits.iter().find(|h| !ground(map, h.object))
        {
            let core = core_of(map, h.layer);
            let said = if self.settings.only_active {
                "{name} is in {layer}. Switch to {layer}, or untick “Only the active layer”."
            } else {
                "{name} is in {layer}. Switch to {layer}, or click without Alt."
            };
            let (name, layer) = (label(map, h.object, core), core.map_or("", |c| tr(c.english_name())));
            return Clicked { said: Some(trf(said, &[("name", &name), ("layer", layer)])), ..Clicked::default() };
        }
        let had = self.held_count();
        let changed = self.selection.apply(Found::Click(hit.map(|h| h.object)), shift);
        if changed {
            self.changed(map);
        }
        let core = hit.and_then(|h| core_of(map, h.layer));
        let name = hit.map(|h| label(map, h.object, core));
        let n = crate::i18n::integer(self.len() as u64);
        let said = match (hit, name, shift) {
            (Some(h), Some(name), true) if self.selection.contains(h.object) => trf("Added {name}: {n} selected.", &[("name", &name), ("n", &n)]),
            (Some(_), Some(name), true) => trf("Removed {name}: {n} selected.", &[("name", &name), ("n", &n)]),
            (Some(_), Some(name), false) => trf("Selected {name}.", &[("name", &name)]),
            _ => match aim.why(map) {
                Some(why) if changed => format!("{why} {}", tr("Selection cleared.")),
                Some(why) => why,
                None if !shift && had > 0 => tr("Selection cleared.").to_owned(),
                None => tr("Nothing here to select.").to_owned(),
            },
        };
        // Its pointer line was hit: the frame leaves none of the name itself.
        let cut = hit.is_some_and(|h| self.selection.contains(h.object) && self.cut_away(h.object) == Some(true));
        let said = if cut { format!("{said} {}", tr("Its letters lie outside the frame: only its pointer line is seen.")) } else { said };
        // A river's points are not shown until they are asked for.
        let river = |id: ObjectId| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Line(l)) if matches!(l.shape, LineShape::River { .. }));
        let said = if self.selection.len() == 1 && hit.is_some_and(|h| self.selection.contains(h.object) && river(h.object)) {
            format!("{said} {}", tr("E shows its points, to edit them."))
        } else {
            said
        };
        Clicked { said: Some(said), took: hit.is_some(), enter: hit.filter(|_| !shift).and(core) }
    }

    /// A primary press at `at` (map units): on empty map, or on the ground (a painted area: land,
    /// sea) that is not selected, a drag draws the mode's shape. Selected movable objects move, a
    /// selected landmass too; unselected symbols, labels, lines and what finishes the map but its frame select and move, while unselected area interiors draw a selection shape.
    /// With `shift` the drag draws the shape wherever it starts, and adds; with `alt`, as with "Only the active layer" ticked, it
    /// finds only that layer's objects.
    pub fn press(&mut self, map: &Map, at: [f64; 2], on: &OnScreen, shift: bool, alt: bool) {
        if matches!(self.drawing, Some(Drawing::Lasso(_))) {
            return;
        }
        if !self.polygon.is_empty() {
            // A press while points are being placed starts no move and draws no shape: a click
            // still places its point (`click`), but a drag does nothing, and is said once on its
            // release (#447 item 2). Remembered as an empty press so that release can say it;
            // `drag` draws nothing for it while the polygon stands.
            self.press = Some(Press::Empty(at));
            return;
        }
        self.supersede();
        self.adds = shift;
        if shift {
            self.press = Some(Press::Empty(at));
            return;
        }
        let picked = self.pick(at, on);
        // No index serves the view and one is being built: hold the press (#533) and replay it
        // when the index is ready, rather than losing the drag.
        if picked.is_none()
            && self.building()
            && let Some(need) = self.need
        {
            if self.settings.mode == Mode::Lasso {
                self.notices.push(tr("Lasso unavailable while finding objects: wait, then draw it again.").to_owned());
                self.press = None;
                return;
            }
            self.notices.push(tr("Getting the selection ready…").to_owned());
            self.held_press = Some(HeldPress { from: at, to: at, generation: self.generation, view: need.view, released: None, mode: self.settings.mode, alt });
        }
        // Land and water that are selected, and of the active layer, are dragged by any part of them, also where something stands on them.
        let own = |h: &&Hit| core_of(map, h.layer) == self.layer && landmass(map, h.object);
        let held = picked.iter().flat_map(|p| &p.hits).find(|h| !h.locked && self.selection.contains(h.object) && own(h)).copied();
        let hit = held.or_else(|| match picked.as_ref().map(|p| self.aim(map, p, alt)) {
            Some(Aim::Takes(h)) => Some(h),
            // Chosen by a box or in Layers, land goes with the rest of the selection.
            Some(Aim::Land(h)) if self.selection.contains(h.object) => Some(h),
            _ => None,
        });
        let of_layer = |id: ObjectId| self.only(alt).is_none_or(|only| core_of_object(map, id).and_then(crate::app::tab_of) == Some(only));
        // Fills have no painted body in the display list: their selected area still owns a drag.
        if picked.is_some()
            && !hit.is_some_and(|h| self.selection.contains(h.object) && ground(map, h.object))
            && GridPoint::from_mu(Mu(at[0]), Mu(at[1])).ok().is_some_and(|p| {
                self.selection.ids().any(|id| {
                    map.object(id).is_some_and(|o| match o.payload() {
                        Payload::FillArea(f) if of_layer(id) => {
                            fantasymapcraft_tools::realm::cut::spot(&f.shape, i128::from(p.x), i128::from(p.y), 1)
                                != fantasymapcraft_tools::realm::cut::Spot::Outside
                        }
                        _ => false,
                    })
                })
            })
        {
            let said = self.only(alt).and_then(|only| self.keep_to(map, only, true));
            self.notices.extend(said);
            self.grip = None;
            self.press = Some(Press::Move { from: at, to: at });
            return;
        }
        // A selected room moves by all of it, its walls too; another is dragged across, as an area is.
        let room = hit.filter(|h| h.opening.is_none() && h.part.room.is_some_and(|r| self.selection.rooms().any(|s| s == (h.object, r))));
        if let Some(h) = room {
            if let Some(only) = self.only(alt) {
                let said = self.keep_to(map, only, true);
                self.notices.extend(said);
            }
            self.grip = h.part.room.and_then(|r| room_grip(map, r));
            self.press = Some(Press::Move { from: at, to: at });
            return;
        }
        let movable = hit.filter(|h| {
            let selected = self.selection.contains(h.object);
            (selected && landmass(map, h.object))
                || !ground(map, h.object)
                    && (selected
                        || map
                            .object(h.object)
                            .is_some_and(|o| matches!(o.payload(), Payload::Instance { .. } | Payload::Label(_) | Payload::Line(_) | Payload::Decoration(_))))
        });
        if let Some(h) = movable {
            if !self.selection.contains(h.object) {
                self.replace(map, &[h.object]);
            } else if let Some(only) = self.only(alt) {
                // With Alt too a drag moves the active layer's objects alone: the others are let go of first, so what is shown
                // moving is what is moved.
                let said = self.keep_to(map, only, true);
                self.notices.extend(said);
            }
        }
        let empty = picked.is_some() && movable.is_none();
        self.grip = movable.and_then(|h| grip(map, h.object));
        self.press = Some(match movable {
            Some(_) => Press::Move { from: at, to: at },
            None if empty => Press::Empty(at),
            None => Press::Other,
        });
    }

    /// The pointer dragged to `to` (map units) since the press: a box grows, a lasso keeps a point
    /// every [`LASSO_PT`] points (thinned by half when full); a polygon is placed by clicks.
    pub fn drag(&mut self, to: [f64; 2], on: &OnScreen) {
        if let Some(Press::Move { from, to: at }) = &mut self.press {
            // What is held goes to the lattice, and the rest with it.
            let snapper = if self.selection.rooms().next().is_some() { self.room_snapper } else { self.snapper };
            *at = match (snapper, self.grip) {
                (Some(snapper), Some(grip)) => {
                    let there = snapper.at([grip[0] + to[0] - from[0], grip[1] + to[1] - from[1]]);
                    [from[0] + there[0] - grip[0], from[1] + there[1] - grip[1]]
                }
                _ => to,
            };
            return;
        }
        let Some(Press::Empty(from)) = self.press else {
            if let Some(held) = &mut self.held_press {
                held.to = to;
            }
            return;
        };
        if !self.polygon.is_empty() {
            // A drag while points are being placed draws no shape (#447 item 2): its release
            // says so (`release`).
            return;
        }
        match (self.settings.mode, &mut self.drawing) {
            // A left-drag box-selects (D157): in Polygon mode too, while no polygon is begun.
            (Mode::Box, d) => *d = Some(Drawing::Box(from, to)),
            (Mode::Polygon, d) if self.polygon.is_empty() => *d = Some(Drawing::Box(from, to)),
            (Mode::Lasso, Some(Drawing::Lasso(points))) => {
                let far = points.last().is_none_or(|l| on.screen(*l).distance(on.screen(to)) >= LASSO_PT as f32);
                if far {
                    if points.len() >= MAX_POINTS {
                        let mut i = 0;
                        points.retain(|_| {
                            i += 1;
                            i % 2 == 1
                        });
                    }
                    points.push(to);
                }
            }
            (Mode::Lasso, d) => *d = Some(Drawing::Lasso(vec![from, to])),
            (Mode::Polygon, _) => {}
        }
    }

    /// The core layer that clicks, drags and shapes keep to: the active one with Alt held or "Only the active layer" ticked.
    fn only(&self, alt: bool) -> Option<CoreKind> {
        self.layer.filter(|_| alt || self.settings.only_active)
    }

    /// The drag ended: a box or lasso selects what is wholly inside it, on a worker
    /// ([`Select::start_box`]). What it says now.
    pub fn release(&mut self, shift: bool, alt: bool) -> Option<String> {
        if self.held_press.is_some() {
            // The pointer went up while the index still builds (had it been ready, `frame`
            // would have resolved the press): keep holding it, modifiers and all, for the replay.
            if let Some(held) = &mut self.held_press {
                held.released = Some((shift, alt));
            }
            self.press = None;
            return None;
        }
        let press = self.press.take();
        let shift = std::mem::take(&mut self.adds) || shift;
        let Some(drawing) = self.drawing.take() else {
            return match press {
                Some(Press::Move { from, to, .. }) => {
                    if from != to {
                        self.moved = Some((self.chosen(), [to[0] - from[0], to[1] - from[1]]));
                    }
                    None
                }
                Some(Press::Other) if !self.paused() => Some(tr("Nothing movable was found at the start of the drag.").to_owned()),
                Some(Press::Other) => self.status(),
                Some(Press::Empty(_)) if !self.polygon.is_empty() => {
                    Some(tr("A drag does nothing while a polygon is placed: click to add points; Escape cancels it.").to_owned())
                }
                _ => None,
            };
        };
        let to = |p: [f64; 2]| GridPoint::from_mu(Mu(p[0]), Mu(p[1])).ok();
        let (shape, mode) = match drawing {
            Drawing::Box(a, b) => {
                let (Some(p), Some(q)) = (to(a), to(b)) else { return None };
                (Captured::Rect(GridRect::new(p, q)), Mode::Box)
            }
            Drawing::Lasso(points) => {
                let ring: Vec<GridPoint> = points.into_iter().filter_map(to).collect();
                if ring.len() < 3 {
                    return Some(tr("The lasso is too small: drag round what to select.").to_owned());
                }
                (Captured::Ring(ring), Mode::Lasso)
            }
        };
        self.wanted = Some(Wanted { shape, mode, shift, only: self.only(alt), gesture: self.gesture });
        self.waiting = None;
        self.resume();
        None
    }

    /// A selection dragged and released (what it is and its offset, in map units), for `object.move` or `battle.move_rooms`.
    pub fn take_move(&mut self) -> Option<(Chosen, [f64; 2])> {
        self.moved.take()
    }

    /// How far the presses `nudge` move the selection from where it is shown (map units): a point on the screen each, of `scale` a map
    /// unit, and a farther one eight. On a Battle map with Snap to grid, where all of it goes by that, a step of the lattice each and
    /// four, and to the lattice, as a drag takes it there: the first step of what stands off it is to the next line that way.
    pub fn nudge_by(&self, map: &Map, nudge: crate::keys::Nudge, scale: f64) -> [f64; 2] {
        // With a room among them they go by its corner.
        let (snapper, held) = match self.selection.rooms().next() {
            Some((_, room)) => (self.room_snapper, room_grip(map, room)),
            None => {
                let mut grips = self.selection.ids().map(|id| grip(map, id));
                (self.snapper, grips.next().flatten().filter(|_| grips.all(|g| g.is_some())))
            }
        };
        let (Some(snapper), Some(held)) = (snapper, held) else { return nudge.steps(8.0).map(|d| d / scale) };
        let by = self.moving_by().map_or([0.0; 2], |(_, by)| by);
        let (at, steps, step) = ([held[0] + by[0], held[1] + by[1]], nudge.steps(4.0), snapper.step());
        let next = |v: f64, n: f64| {
            let line = v / step;
            let from = if (line - line.round()).abs() < 1e-6 || n == 0.0 {
                line.round()
            } else if n > 0.0 {
                line.floor()
            } else {
                line.ceil()
            };
            (from + n) * step
        };
        let to = snapper.at([next(at[0], steps[0]), next(at[1], steps[1])]);
        [to[0] - at[0], to[1] - at[1]]
    }

    /// Accumulates a keyboard move in the same outline preview as a drag.
    pub fn nudge(&mut self, delta: [f64; 2]) {
        let press = self.press.get_or_insert(Press::Move { from: [0.0; 2], to: [0.0; 2] });
        if let Press::Move { to, .. } = press {
            to[0] += delta[0];
            to[1] += delta[1];
        }
    }

    /// The selection being dragged or nudged and by how much (map units), while it is moved
    /// (#783: its placed symbols are drawn there, [`crate::app::draft`]).
    pub fn moving_by(&self) -> Option<(Chosen, [f64; 2])> {
        match self.press {
            Some(Press::Move { from, to }) if from != to => Some((self.chosen(), [to[0] - from[0], to[1] - from[1]])),
            _ => None,
        }
    }

    /// Why the rooms being moved cannot go where they are shown.
    pub(crate) fn refused(&self) -> Option<&str> {
        self.tried.refused().filter(|_| self.moving())
    }

    /// Whether the selection is being dragged.
    pub fn moving(&self) -> bool {
        matches!(self.press, Some(Press::Move { .. }))
    }

    /// A shape released or closed asks for the index: a build Escape stopped starts again, so the
    /// shape is not lost on the click the status line would ask for (review round 1).
    fn resume(&mut self) {
        if matches!(self.stopped, Some((_, Stopped::Cancelled))) {
            self.stopped = None;
        }
    }

    /// Places a polygon point at `at` (map units), Select in Polygon mode from then; on its first
    /// point (within [`CLOSE_PT`]) it closes the polygon instead ([`Select::close`]). What it says.
    pub fn point(&mut self, at: [f64; 2], on: &OnScreen, shift: bool, alt: bool) -> Option<String> {
        self.supersede();
        let switched = std::mem::replace(&mut self.settings.mode, Mode::Polygon) != Mode::Polygon;
        let near = |p: &[f64; 2]| on.screen(*p).distance(on.screen(at)) <= CLOSE_PT;
        if self.polygon.len() >= 3 && self.polygon.first().is_some_and(near) {
            return self.close(shift, alt);
        }
        // A double-click's second press, or Enter twice in one place: no point of no length.
        if self.polygon.last().is_some_and(|l| on.screen(*l).distance(on.screen(at)) < 2.0) {
            return None;
        }
        if self.polygon.len() >= MAX_POINTS {
            return Some(trf("A polygon holds at most 4096 points: {finish} closes it.", &[("finish", &self.finish_chord)]));
        }
        self.polygon.push(at);
        let said = match self.polygon.len() {
            1 => trf(
                "Polygon: first point placed. Place more by clicking or with Enter at the cursor; close with a click on the first point, a double-click or {finish}; Backspace takes one back; Escape cancels.",
                &[("finish", &self.finish_chord)],
            ),
            n => trf("Point {n} placed.", &[("n", &n.to_string())]),
        };
        // The remembered mode never changes unsaid (Enter in Box or Lasso mode).
        Some(if switched { format!("{} {said}", tr("The selection shape is now Polygon.")) } else { said })
    }

    /// Closes the polygon (Ctrl Enter, a double-click, a click on its first point): it selects what
    /// is wholly inside, on a worker. What it says now.
    pub fn close(&mut self, shift: bool, alt: bool) -> Option<String> {
        match self.polygon.len() {
            0 => return Some(tr("Place the polygon's points first: Enter places one at the cursor.").to_owned()),
            1 | 2 => return Some(tr("A polygon needs three points or more to close.").to_owned()),
            _ => {}
        }
        let ring: Vec<GridPoint> = std::mem::take(&mut self.polygon).into_iter().filter_map(|p| GridPoint::from_mu(Mu(p[0]), Mu(p[1])).ok()).collect();
        self.supersede();
        self.wanted = Some(Wanted { shape: Captured::Ring(ring), mode: Mode::Polygon, shift, only: self.only(alt), gesture: self.gesture });
        self.resume();
        None
    }

    /// Backspace: takes the polygon's last point back. What it says; `None` with no polygon.
    pub fn unplace(&mut self) -> Option<String> {
        self.polygon.pop()?;
        Some(trf("Point removed: {n} left.", &[("n", &self.polygon.len().to_string())]))
    }

    /// Whether a released box waits for [`Select::start_box`].
    pub fn wants_box(&self) -> bool {
        self.wanted.is_some()
    }

    /// Starts the released box's check on a worker once it can (review round 2): the view must be
    /// the session's `committed` one, so the snapshot the worker reads is the map `pin` pins (with
    /// the session's measure of it), its index must be built, and fewer than [`MAX_STOPPED`]
    /// stopped boxes may still run, here or with the editor (`elsewhere`). Until then it waits,
    /// and the status line says why. What it says if it cannot start.
    pub fn start_box(&mut self, scene: &Scene<'_>, committed: ViewId, elsewhere: usize, pin: &mut dyn FnMut() -> (Pinned, u64)) -> Option<String> {
        if self.wanted.as_ref()?.gesture != self.gesture {
            self.wanted = None;
            return None;
        }
        self.waiting = None;
        let mode = self.wanted.as_ref()?.mode;
        if scene.view != committed {
            self.waiting = Some(mode.says("The box waits for the edits under way to be applied…", "The shape waits for the edits under way to be applied…"));
            return None;
        }
        if self.abandoned.len().saturating_add(elsewhere) >= MAX_STOPPED {
            self.waiting = Some(mode.says("The box waits for earlier boxes to stop…", "The shape waits for earlier shapes to stop…"));
            return None;
        }
        let (key, index) = match (&self.index, self.ready()) {
            (Some((k, _)), Some(i)) => (*k, Arc::clone(i)),
            _ => return None,
        };
        let w = self.wanted.take()?;
        // The shape kept to the area the index searched, which goes on a little past what is drawn, for what is seen in part there.
        let limits = scene.map.meta().limits;
        // Cut is said only where it loses map: past what is drawn there is nothing to select.
        let extent = self.drawn_to(scene.map);
        if self.reach.is_some_and(|r| r.seen.is_none()) {
            return Some(tr("Nothing of the shape lies in the area searched; draw it again.").to_owned());
        }
        let (shape, cut) = match &w.shape {
            Captured::Rect(rect) => (Shape::rect(meet(*rect, key.area)?, &limits), meet(*rect, extent).is_some_and(|r| !holds(key.area, r))),
            Captured::Ring(ring) => {
                // Cut where the area searched loses some of what is drawn.
                let on_map = clip(ring, extent);
                let kept = clip(ring, key.area);
                if kept.len() < 3 {
                    return Some(tr("Nothing of the shape lies in the area searched; draw it again.").to_owned());
                }
                let cut = clip(&on_map, key.area) != on_map;
                (Shape::ring(&kept, &limits), cut)
            }
        };
        let shape = match shape {
            Ok(s) => s,
            Err(e) => return Some(message(&e.message())),
        };
        // The Walls tab has the Openings layer's too, and a room is as much of the Floors.
        let kept = |only: CoreKind| {
            let of_tab = CoreKind::ALL.iter().copied().filter(move |c| crate::app::tab_of(*c) == Some(only));
            of_tab.chain(super::rooms::of_rooms(only).then_some(CoreKind::BattleWalls)).collect::<BTreeSet<_>>()
        };
        let layers: Option<Vec<LayerId>> =
            w.only.map(|k| kept(k).into_iter().filter_map(|k| scene.map.layer(k)).flat_map(|c| c.nodes.iter().map(|n| n.id)).collect());
        let (pinned, map) = pin();
        let snapshot = pinned.map.clone().filter(|_| pinned.view == scene.view)?;
        let (look, packs, fonts, view, hold) = (scene.look.clone(), scene.packs.to_vec(), scene.fonts, scene.view, Arc::clone(&self.hold));
        let mut extents = self.extents.take().unwrap_or_default();
        let charge = extents.bytes().saturating_add(Extents::bound(snapshot.objects().len()));
        let worker_index = Arc::clone(&index);
        let started = Worker::start("box selection", move |cancel| {
            wait_while_held(&hold);
            let found = match inputs(&snapshot, view, &look, &packs, fonts) {
                Ok(inputs) => worker_index
                    .within(&inputs, &shape, layers.as_deref(), &mut extents, &mut Work::new(allowance(), cancel, &NoProgress))
                    .map(|found| found.map(|found| seen_in(&worker_index, found, extent))),
                Err(_) => Err(DeriveError::OutOfRange { field: "look" }),
            };
            (found, extents)
        });
        match started {
            Ok(worker) => {
                self.boxing =
                    Some(Boxing { worker, view, shift: w.shift, mode, cut, only: w.only, gesture: w.gesture, index, extents: charge, map, _pinned: pinned });
                None
            }
            Err(e) => Some(e),
        }
    }

    /// Hands over every box worker still alive (the one being checked is stopped first), for the
    /// editor to keep and count until each exits: the canvas is being reset (review round 2).
    pub fn retire(&mut self) -> Vec<Boxing> {
        self.supersede();
        std::mem::take(&mut self.abandoned)
    }

    /// Takes a finished box: applies what it holds and says so, with what was left out and why.
    fn take_box(&mut self, scene: &Scene<'_>) -> Option<String> {
        let done = self.boxing.as_ref()?.worker.poll()?;
        let Boxing { view, shift, mode, cut, only, gesture, .. } = self.boxing.take()?;
        let (found, extents) = match done {
            Ok(r) => r,
            Err(e) => return Some(e),
        };
        self.extents = Some(extents);
        let map = scene.map;
        if gesture != self.gesture {
            // A newer gesture superseded it (normally it was stopped then, and is reaped instead).
            return None;
        }
        if view != scene.view {
            return Some(
                mode.says("The map changed while the box was checked; draw it again.", "The map changed while the shape was checked; draw it again.")
                    .to_owned(),
            );
        }
        let within = match found {
            Ok(Some(w)) => w,
            Ok(None) => {
                return Some(
                    mode.says("The box reaches past the area searched; draw it again.", "The shape reaches past the area searched; draw it again.").to_owned(),
                );
            }
            Err(DeriveError::Cancelled) => return None,
            Err(e) => return Some(crate::i18n::message_about(&e.message(), map)),
        };
        // A plan's rooms are selected, not the plan; a room is the Floors layer's as much as the Walls layer's, a plan with none is not.
        let whole = |h: &&Hit| !super::rooms::has_rooms(map, h.object) && only.is_none_or(|k| core_of(map, h.layer).and_then(crate::app::tab_of) == Some(k));
        let ids: Vec<ObjectId> = within.inside.iter().filter(whole).map(|h| h.object).collect();
        if self.selection.apply(Found::Things(&ids, &within.rooms), shift) {
            self.changed(map);
        }
        let n = crate::i18n::integer(self.len() as u64);
        let first = match within.rooms.first() {
            Some((_, room)) if ids.is_empty() => super::rooms::room_label(map, *room),
            _ => ids.first().map(|id| label(map, *id, within.inside.iter().find(|h| h.object == *id).and_then(|h| core_of(map, h.layer)))).unwrap_or_default(),
        };
        let rooms: Vec<u64> = within.rooms.iter().map(|(_, r)| *r).collect();
        let mut said = match (ids.len() + rooms.len(), shift) {
            (0, false) => mode
                .says("Nothing lies wholly inside the box: the selection is cleared.", "Nothing lies wholly inside the shape: the selection is cleared.")
                .to_owned(),
            (0, true) => mode.says("Nothing lies wholly inside the box.", "Nothing lies wholly inside the shape.").to_owned(),
            (k, true) => trf("Added {k}: {n} selected.", &[("k", &crate::i18n::integer(k as u64)), ("n", &n)]),
            (1, false) => trf("Selected {name}.", &[("name", &first)]),
            (_, false) if ids.is_empty() => trf("Selected {name}.", &[("name", &super::rooms::rooms_label(map, &rooms))]),
            (k, false) => trf("Selected {k} objects.", &[("k", &crate::i18n::integer(k as u64))]),
        };
        let locked: Vec<String> = within.locked.iter().map(|h| label(map, h.object, core_of(map, h.layer))).collect();
        if !locked.is_empty() {
            said = format!("{said} {}", trf("Left out, locked: {names}.", &[("names", &names(&locked))]));
        }
        let unchecked: Vec<String> =
            within.unchecked.iter().map(|(h, why)| format!("{} ({})", label(map, h.object, core_of(map, h.layer)), message(why))).collect();
        if !unchecked.is_empty() {
            said = format!("{said} {}", trf("Left out, not checked: {names}.", &[("names", &names(&unchecked))]));
        }
        if let Some(core) = only {
            said = format!("{said} {}", trf("Searched in “{layer}” only.", &[("layer", tr(core.english_name()))]));
        }
        if cut {
            said = format!("{said} {}", mode.says("Only the part of the box in view was searched.", "Only the part of the shape in view was searched."));
        }
        // The card names each with why (Q5); the outlines show where they are.
        let locked: Vec<ObjectId> = within.locked.iter().map(|h| h.object).collect();
        let unchecked: Vec<(ObjectId, String)> = within.unchecked.iter().map(|(h, why)| (h.object, message(why))).collect();
        self.left = left_out(map, &locked, &unchecked);
        self.generation = self.generation.wrapping_add(1);
        Some(said)
    }

    /// Escape with Select in hand: stops a shape being drawn or placed, then one being checked,
    /// then a build, then clears the selection. What it says; `None` when there was nothing to stop
    /// or clear.
    pub fn escape(&mut self, map: &Map) -> Option<String> {
        if matches!(self.press, Some(Press::Move { .. })) {
            self.press = None;
            return Some(tr("Move cancelled: the objects stay where they were.").to_owned());
        }
        if self.held_press.is_some() {
            // Through `cancel_held`, so a waiting notice queued this frame is removed with
            // the press and is not said after the cancellation (#616).
            return self.cancel_held("Drag cancelled.");
        }
        self.forget_clicks();
        let drawn = match (self.drawing.take(), self.wanted.take()) {
            (Some(Drawing::Box(..)), _) | (None, Some(Wanted { mode: Mode::Box, .. })) => Some(Mode::Box),
            (Some(Drawing::Lasso(_)), _) => Some(Mode::Lasso),
            (None, Some(w)) => Some(w.mode),
            (None, None) => None,
        };
        if let Some(mode) = drawn {
            self.press = None;
            self.waiting = None;
            return Some(mode.says("Box cancelled.", "Shape cancelled.").to_owned());
        }
        if !self.polygon.is_empty() {
            self.polygon.clear();
            // A press remembered while the polygon stood (#447 item 2) is let go with it, so
            // the drag still under way after this Escape draws nothing either.
            self.press = None;
            return Some(tr("Polygon cancelled.").to_owned());
        }
        if let Some(b) = self.boxing.take() {
            let mode = b.mode;
            self.abandon(b);
            return Some(
                mode.says("Box selection cancelled; the selection is as it was.", "Shape selection cancelled; the selection is as it was.").to_owned(),
            );
        }
        // One that waits for others to end before it starts is stopped as one under way is.
        let waits = || self.wants.and_then(|n| Some(Key { view: n.view, digest: n.digest, area: n.area? }));
        if let Some(key) = self.build.as_ref().map(|(key, ..)| *key).or_else(waits) {
            (self.build, self.wants) = (None, None);
            self.stopped = Some((key, Stopped::Cancelled));
            return Some(tr("Finding objects stopped: click on the map to look again.").to_owned());
        }
        self.supersede();
        // From a wall back to the room it is of.
        if let Some((plan, _, Some(room))) = self.selection.wall() {
            return Some(self.pick_room(map, plan, room, false));
        }
        if self.selection.clear() {
            self.changed(map);
            return Some(tr("Selection cleared.").to_owned());
        }
        None
    }

    /// Selects nothing: a box or shape being drawn or worked out goes too. Whether anything was selected.
    pub fn none(&mut self, map: &Map) -> bool {
        self.supersede();
        self.drawing = None;
        self.polygon.clear();
        let had = self.selection.clear();
        if had {
            self.changed(map);
        }
        had
    }

    /// Ctrl A (01-ux-concept §6.1): selects every unlocked object (tombstones aside) in a shown
    /// layer or group of the active core layer, from the map (no index needed), and leaves out the
    /// locked ones, named on the card. What it says.
    pub fn all(&mut self, map: &Map) -> String {
        self.supersede();
        self.drawing = None;
        self.polygon.clear();
        let Some(kind) = self.layer else { return tr("Enter a layer first: Ctrl A selects all in it.").to_owned() };
        let Some(core) = map.layer(kind) else { return trf("There is nothing in “{layer}”.", &[("layer", tr(kind.english_name()))]) };
        let (mut ids, mut locked) = (Vec::new(), Vec::new());
        for node in core.nodes.iter().filter(|n| shown(core, n)) {
            for &id in node.objects() {
                match map.object(id) {
                    // A tombstone stands for no symbol and is not drawn: never selected.
                    Some(o) if is_tombstone(o) => {}
                    Some(o) if o.locked() || core.is_locked(node.id) => locked.push(id),
                    // Its rooms, below.
                    Some(_) if super::rooms::has_rooms(map, id) => {}
                    Some(_) => ids.push(id),
                    None => {}
                }
            }
        }
        let rooms = if super::rooms::of_rooms(core.kind) { every_room(map) } else { Vec::new() };
        // A layer with nothing to select leaves the selection as it was.
        if ids.len() + rooms.len() > 0 && self.selection.apply(Found::Things(&ids, &rooms), false) {
            self.changed(map);
        }
        self.left = left_out(map, &locked, &[]);
        self.generation = self.generation.wrapping_add(1);
        let layer = tr(core.kind.english_name());
        let of_rooms: Vec<u64> = rooms.iter().map(|(_, r)| *r).collect();
        let mut said = match ids.len() + rooms.len() {
            n if n > 0 && ids.is_empty() => trf("Selected {name}.", &[("name", &super::rooms::rooms_label(map, &of_rooms))]),
            0 => trf("Nothing to select in “{layer}”; the selection is as it was.", &[("layer", layer)]),
            n => message(
                &fantasymapcraft_base::message::Message::plural("Selected the one object in “{layer}”.", "Selected all {n} objects in “{layer}”.", n as u64)
                    .with("layer", layer),
            ),
        };
        if !locked.is_empty() {
            let names: Vec<String> = locked.iter().map(|id| label(map, *id, Some(core.kind))).collect();
            said = format!("{said} {}", trf("Left out, locked: {names}.", &[("names", &self::names(&names))]));
        }
        said
    }

    /// What each of those selected is one of.
    fn likes(&self, map: &Map) -> Vec<Like> {
        let ids: Vec<ObjectId> = self.selection.ids().collect();
        crate::app::cores_of(map, &ids).into_iter().filter_map(|(id, core)| Some(Like::of(map.object(id)?, core))).collect()
    }

    /// What selecting every object like those selected is called: what it takes, by name.
    pub(crate) fn like_words(&self, map: &Map) -> String {
        if self.selection.is_empty() && self.selection.rooms().next().is_some() {
            return tr("Select all rooms").to_owned();
        }
        let mut kinds: Vec<Like> = Vec::new();
        for like in self.likes(map) {
            if !kinds.contains(&like) {
                if !kinds.is_empty() {
                    return tr("Select all of these kinds").to_owned();
                }
                kinds.push(like);
            }
        }
        kinds.first().map_or_else(|| tr("Select all like this").to_owned(), Like::select_all_words)
    }

    /// Selects every object like those selected ([`Like`]), whatever layer it is in, or in the active one alone with "Only the
    /// active layer" ticked: shown and unlocked, the locked ones named on the card. What it says.
    pub fn like(&mut self, map: &Map) -> String {
        if self.selection.is_empty() && self.selection.rooms().next().is_some() {
            let rooms: Vec<u64> = every_room(map).into_iter().map(|(_, r)| r).collect();
            self.select_rooms(map, &rooms, &[]);
            return trf("Selected {name}.", &[("name", &super::rooms::rooms_label(map, &rooms))]);
        }
        let mut kinds: Vec<Like> = Vec::new();
        for like in self.likes(map) {
            if !kinds.contains(&like) {
                kinds.push(like);
            }
        }
        if kinds.is_empty() {
            return tr("Select an object first: this selects every one like it.").to_owned();
        }
        self.supersede();
        self.drawing = None;
        self.polygon.clear();
        let only = self.only(false);
        let (mut ids, mut locked) = (Vec::new(), Vec::new());
        for core in map.layers().iter().filter(|c| only.is_none_or(|k| k == c.kind)) {
            for node in core.nodes.iter().filter(|n| shown(core, n)) {
                for &id in node.objects() {
                    let Some(o) = map.object(id).filter(|o| !is_tombstone(o) && kinds.contains(&Like::of(o, core.kind))) else { continue };
                    if o.locked() || core.is_locked(node.id) {
                        locked.push(id);
                    } else {
                        ids.push(id);
                    }
                }
            }
        }
        if !ids.is_empty() && self.selection.apply(Found::Shape(&ids), false) {
            self.changed(map);
        }
        self.left = left_out(map, &locked, &[]);
        self.generation = self.generation.wrapping_add(1);
        let what = names(&kinds.iter().map(Like::words).collect::<Vec<_>>());
        let n = ids.len() as u64;
        let mut said = match only {
            Some(only) => message(
                &fantasymapcraft_base::message::Message::plural("Selected {n} in “{layer}”, every {what}.", "Selected {n} in “{layer}”, every {what}.", n)
                    .with("layer", tr(only.english_name()))
                    .with("what", what.clone()),
            ),
            None => message(
                &fantasymapcraft_base::message::Message::plural("Selected {n} on the map, every {what}.", "Selected {n} on the map, every {what}.", n)
                    .with("what", what),
            ),
        };
        if !locked.is_empty() {
            let named: Vec<String> = locked.iter().map(|id| label(map, *id, None)).collect();
            said = format!("{said} {}", trf("Left out, locked: {names}.", &[("names", &names(&named))]));
        }
        said
    }

    /// The context bar with Select in hand (Q2): Box · Polygon · Lasso, a switch whose left and
    /// right arrows move the choice with the focus; "Only the active layer (Alt)". `focus`: the bar takes the keyboard (F6), on the chosen mode. What it says, and
    /// whether one of its controls has the keyboard.
    pub fn bar(&mut self, ui: &mut Ui, t: &Tokens, focus: bool) -> (Option<String>, bool) {
        let (mut said, mut focused) = (None, false);
        ui.label(RichText::new(tr("Select")).strong());
        let step = ui.input(|i| match (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)) {
            (true, false) => -1,
            (false, true) => 1,
            _ => 0,
        });
        let mut chosen = None;
        // One radio group, named, so a reader says "Selection shape" and the place in it (rule 21).
        let around = 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
        let need: f32 = Mode::ALL
            .iter()
            .map(|m| {
                let icon = if m.icon().is_some() { 20.0 + ui.spacing().icon_spacing } else { 0.0 };
                let text = egui::WidgetText::from(m.name()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button).size().x;
                icon + text + around
            })
            .sum();
        crate::panels::wrap_if_needed(ui, need);
        ui.scope(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(egui::accesskit::Role::RadioGroup);
                n.set_label(tr("Selection shape"));
            });
            for (i, mode) in Mode::ALL.into_iter().enumerate() {
                let on = self.settings.mode == mode;
                let ink = if on { t.on_accent } else { t.text };
                let text = RichText::new(mode.name()).color(ink);
                let r = match mode.icon() {
                    Some(icon) => ui.add(egui::Button::image_and_text(icons::image(ui.ctx(), icon, 20.0).tint(ink), text).selected(on)),
                    None => ui.add(egui::Button::new(text).selected(on)),
                };
                let named = format!("{}, {}", mode.name(), tr("selection shape"));
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &named));
                if on && focus {
                    r.request_focus();
                }
                if r.clicked() {
                    chosen = Some(mode);
                }
                // The arrows move the choice where egui moves the focus: to the next or previous.
                if r.has_focus() && step != 0 {
                    chosen = i.checked_add_signed(step).and_then(|j| Mode::ALL.get(j)).copied();
                }
                focused |= r.has_focus();
            }
        });
        if let Some(mode) = chosen.filter(|m| *m != self.settings.mode) {
            self.settings.mode = mode;
            self.polygon.clear();
            said = Some(trf("{mode}: {hint}", &[("mode", mode.name()), ("hint", &mode.hint(&self.finish_chord))]));
        }
        let mut only = self.settings.only_active;
        let r = ui.checkbox(&mut only, tr("Only the active layer (Alt)")).on_hover_text(tr("With Alt held, a click or a drag does this once."));
        if r.changed() {
            self.settings.only_active = only;
            said = Some(
                if only {
                    tr("Clicks, drags and shapes find only what is in the active layer.")
                } else {
                    tr("Clicks, drags and shapes find what is in every layer, the active one's first.")
                }
                .to_owned(),
            );
        }
        focused |= r.has_focus();
        (said, focused)
    }

    /// The left-out card (Q5) over the canvas's top-left corner: what the last shape or Ctrl A
    /// left out, each with why, and Close. Whether Close was pressed (the canvas takes the keyboard
    /// back).
    pub fn card(&mut self, ui: &Ui, canvas: Rect, t: &Tokens) -> bool {
        let Some(left) = &self.left else { return false };
        let mut close = false;
        let width = (canvas.width() - 24.0).clamp(120.0, 360.0);
        egui::Area::new(ui.scope_id().with("left-out")).order(egui::Order::Middle).fixed_pos(canvas.min + Vec2::splat(12.0)).constrain_to(canvas).show(
            ui.ctx(),
            |ui| {
                egui::Frame::new().fill(t.card).stroke(Stroke::new(1.0, t.card_border)).corner_radius(t.r()).inner_margin(8.0).show(ui, |ui| {
                    ui.set_max_width(width);
                    // The card is one named group, so Close is heard with what it closes.
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                        n.set_role(egui::accesskit::Role::Group);
                        n.set_label(tr("Left out of the selection"));
                    });
                    ui.label(RichText::new(tr("Left out of the selection")).strong());
                    for line in left.lines.iter().take(CARD_LINES) {
                        ui.label(line);
                    }
                    if let Some(more) = left.lines.len().checked_sub(CARD_LINES).filter(|n| *n > 0) {
                        ui.label(RichText::new(trf("and {n} more", &[("n", &crate::i18n::integer(more as u64))])).color(t.text_dim));
                    }
                    let r = ui.button(tr("Close"));
                    let named = format!("{}, {}", tr("Close"), tr("the list of what was left out"));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &named));
                    close = r.clicked();
                });
            },
        );
        if close {
            self.left = None;
            self.generation = self.generation.wrapping_add(1);
        }
        close
    }

    /// Drops what is no longer on the map, is locked, or is in a locked or hidden layer (C6);
    /// what it says.
    fn prune(&mut self, map: &Map) -> Option<String> {
        if let Some((plan, id)) = self.selection.opening() {
            let why = opening_blocked(map, plan, id);
            let name = self.opening_name.clone().unwrap_or_else(|| trf("opening {id}", &[("id", &id.to_string())]));
            if let Some(why) = why {
                self.selection.retain_opening(|_, _| false);
                self.refresh(map);
                return Some(trf("{name} left the selection: {why}.", &[("name", &name), ("why", why)]));
            }
            // Its kind, state or wall may have changed: its name follows.
            self.refresh(map);
            return None;
        }
        let mut whys = Vec::new();
        self.selection.retain_parts(|plan, room, id| {
            let why = super::rooms::part_blocked(map, plan, room, id);
            whys.extend(why.map(|why| (room, id, why)));
            why.is_none()
        });
        let name = |(room, id, why): &(bool, u64, &'static str)| {
            let name = self.part_names.get(&(*room, *id)).cloned().unwrap_or_else(|| super::rooms::room_label(map, *id));
            trf("{name} left the selection: {why}.", &[("name", &name), ("why", why)])
        };
        let mut lines: Vec<String> = whys.iter().map(name).collect();
        if self.selection.is_empty() {
            if self.is_empty() && self.selection.wall().is_none() && lines.is_empty() {
                return None;
            }
            // Its floor or its size may have changed: its name follows.
            self.refresh(map);
            return gone_said(&lines);
        }
        let ids: BTreeSet<ObjectId> = self.selection.ids().collect();
        let at = places(map, &ids);
        let why = |id: ObjectId| -> Option<&'static str> {
            Some(match kept_out(map, &at, id)? {
                KeptOut::Gone => tr("it is no longer on the map"),
                KeptOut::Locked => tr("it was locked"),
                KeptOut::LayerLocked => tr("its layer was locked"),
                KeptOut::FillHidden => tr("its fill was hidden"),
                KeptOut::FillLocked => tr("its fill was locked"),
                KeptOut::LayerHidden => tr("its layer was hidden"),
            })
        };
        let gone: Vec<(ObjectId, &'static str)> = ids.iter().filter_map(|&id| why(id).map(|w| (id, w))).collect();
        if gone.is_empty() {
            self.refresh(map);
            return gone_said(&lines);
        }
        let dropped: BTreeSet<ObjectId> = gone.iter().map(|(id, _)| *id).collect();
        self.dropped = self.selection.retain(|id| !dropped.contains(&id));
        lines.extend(gone.iter().map(|(id, why)| {
            let name = self.names.get(id).cloned().unwrap_or_else(|| label(map, *id, None));
            trf("{name} left the selection: {why}.", &[("name", &name), ("why", why)])
        }));
        self.refresh(map);
        gone_said(&lines)
    }

    /// Keeps what this frame's pruning dropped until the undo or redo `tx`, which took it, settles.
    pub(crate) fn hold_dropped(&mut self, tx: TxId) {
        if !self.dropped.is_empty() {
            self.held.push((tx, std::mem::take(&mut self.dropped)));
        }
    }

    /// Whether the undo or redo `tx` took something out of the selection that it may give back.
    pub(crate) fn holds(&self, tx: TxId) -> bool {
        self.held.iter().any(|(t, _)| *t == tx)
    }

    /// The undo or redo `tx` happened: what it took stays out of the selection.
    pub(crate) fn let_go(&mut self, tx: TxId) {
        self.held.retain(|(t, _)| *t != tx);
    }

    /// The undo or redo `tx` failed or was withdrawn: what it took out of the selection and `map`
    /// has again is selected again, unless the user changed the selection since. The next frame
    /// prunes it as ever.
    pub(crate) fn give_back(&mut self, map: &Map, tx: TxId) {
        let back: Vec<ObjectId> = self.held.extract_if(.., |(t, _)| *t == tx).flat_map(|(_, ids)| ids).filter(|id| map.object(*id).is_some()).collect();
        if self.selection.apply(Found::Shape(&back), true) {
            self.pruned = None;
            self.refresh(map);
        }
    }

    /// The box round what is drawn of `ids`, as far as the index has it.
    pub(crate) fn box_round(&self, ids: &[ObjectId]) -> Option<GridRect> {
        let index = self.ready()?;
        // Of a plan the rooms selected.
        let rooms = self.part_marks(index).into_iter().filter_map(|m| m.bounds());
        index.boxes_of(|id| ids.contains(&id)).into_values().chain(rooms).reduce(GridRect::union)
    }

    /// What the selection draws over the map: the selected objects' outlines, the hovered one's,
    /// the box being drawn and the tag (nothing of what the index has not built yet).
    /// `scale` is the screen's points per map unit.
    pub fn overlay(&mut self, map: &Map, scale: f64) -> Overlay {
        let mut o = Overlay::default();
        let to = |p: &[f64; 2]| GridPoint::from_mu(Mu(p[0]), Mu(p[1])).ok();
        match &self.drawing {
            Some(Drawing::Box(a, b)) => {
                if let (Some(p), Some(q)) = (to(a), to(b)) {
                    let r = GridRect::new(p, q);
                    let ring = vec![r.min(), GridPoint::new(r.max().x, r.min().y), r.max(), GridPoint::new(r.min().x, r.max().y)];
                    o.shapes.push(overlay::Shape { ring, closed: true, style: Style::Marquee });
                }
            }
            Some(Drawing::Lasso(points)) => o.shapes.push(overlay::Shape { ring: points.iter().filter_map(to).collect(), closed: true, style: Style::Marquee }),
            None => {}
        }
        if !self.polygon.is_empty() {
            // The points placed, then a line on to where the next would go.
            let ring = self.polygon.iter().chain(&self.tip).filter_map(to).collect();
            o.shapes.push(overlay::Shape { ring, closed: false, style: Style::Marquee });
        }
        for id in self.selection.ids().filter(|_| !self.set_aside) {
            if let Some(Payload::FillArea(fill)) = map.object(id).map(|o| o.payload()) {
                let offset = match self.press {
                    Some(Press::Move { from, to }) => GridPoint::from_mu(Mu(to[0] - from[0]), Mu(to[1] - from[1])).ok(),
                    _ => None,
                }
                .unwrap_or(GridPoint::new(0, 0));
                for ring in fill.shape.rings() {
                    o.shapes.push(overlay::Shape {
                        ring: ring.points().iter().map(|p| GridPoint::new(p.x.saturating_add(offset.x), p.y.saturating_add(offset.y))).collect(),
                        closed: true,
                        style: Style::Selected,
                    });
                }
            }
        }
        if let Some(ring) = self.opening_ring.clone().filter(|_| !self.set_aside) {
            let anchor = ring.iter().copied().max_by_key(|p| (p.y, p.x));
            o.shapes.push(overlay::Shape { ring, closed: true, style: Style::Selected });
            if let Some(anchor) = anchor {
                let text = self.opening_name.clone().unwrap_or_default();
                o.tags.push(overlay::Tag::at(anchor, fantasymapcraft_base::Message::new("{what}").with("what", text)));
            }
        }
        let Some(index) = self.ready().cloned() else { return o };
        // Preview translated outlines only; the engine receives one command on release.
        if let Some(Press::Move { from, to, .. }) = self.press
            && from != to
        {
            let by = |v: f64| (v * QUANTA_PER_MU as f64).round() as i64;
            let (dx, dy) = (by(to[0] - from[0]), by(to[1] - from[1]));
            let at = |p: &GridPoint| GridPoint::new(p.x.saturating_add(dx), p.y.saturating_add(dy));
            let rooms = self.rooms();
            if !rooms.is_empty() {
                let marks = self.part_marks(&index);
                let going = fantasymapcraft_tools::room_carry::Going::By([to[0] - from[0], to[1] - from[1]]);
                match self.tried.at(map, self.generation, &rooms, going, !self.settings.leave_contents) {
                    Ok(shown) => o.shapes.extend(super::rooms::shapes(&shown.mark, GridPoint::new(0, 0), Style::Marquee)),
                    Err(why) => {
                        o.shapes.extend(super::rooms::shapes(&marks, GridPoint::new(dx, dy), Style::LeftOut));
                        let under = marks.iter().filter_map(|m| m.bounds()).reduce(GridRect::union);
                        let anchor = under.map(|b| at(&GridPoint::new(b.min().x.midpoint(b.max().x), b.max().y)));
                        o.tags.extend(anchor.map(|a| overlay::Tag::warning(a, fantasymapcraft_base::Message::new("{what}").with("what", why.clone()))));
                    }
                }
            }
            let marked = index.outlines_of(|id| self.selection.contains(id).then_some(Style::Selected));
            for (_, outline) in super::transform::names_boxed(map, marked, scale).iter() {
                match &outline.geom {
                    Geom::Region(region) => {
                        for ring in region.rings() {
                            o.shapes.push(overlay::Shape { ring: ring.points().iter().map(at).collect(), closed: true, style: Style::Marquee });
                        }
                    }
                    Geom::Box(corners) => o.shapes.push(overlay::Shape { ring: corners.iter().map(at).collect(), closed: true, style: Style::Marquee }),
                }
            }
        }
        let hovered = self
            .preview
            .as_ref()
            .map(|(id, _)| (*id, Part::All))
            .or_else(|| self.hover.as_ref().and_then(|h| h.over.as_ref()).map(|(id, part, _)| (*id, *part)))
            .filter(|(id, part)| {
                let selected = match *part {
                    Part::All => self.selection.contains(*id),
                    // Nor the room of the wall selected, whose outline would hide that wall's.
                    Part::Room(room) => {
                        let of_wall = |wall: u64| {
                            let plan = fantasymapcraft_tools::rooms::plan_of(map);
                            plan.and_then(|p| p.walls.iter().find(|w| w.id == wall)).is_some_and(|w| [w.left, w.right].contains(&Some(room)))
                        };
                        self.selection.rooms().any(|r| r == (*id, room)) || self.wall().is_some_and(|(_, wall)| of_wall(wall))
                    }
                    Part::Wall { wall, .. } => self.wall() == Some((*id, wall)),
                };
                !self.under_menu && !selected
            });
        // How far rooms are being moved: they are marked where they go, with their name.
        let away = match self.press {
            Some(Press::Move { from, to }) if from != to && self.selection.rooms().next().is_some() => {
                let by = |v: f64| (v * QUANTA_PER_MU as f64).round() as i64;
                Some(GridPoint::new(by(to[0] - from[0]), by(to[1] - from[1])))
            }
            _ => None,
        };
        let key = (Arc::as_ptr(&index) as usize, self.generation, hovered, scale.to_bits(), self.set_aside);
        if self.drawn.as_ref().is_none_or(|d| d.key != key) {
            let (sel, left) = (&self.selection, self.left.as_ref().filter(|_| !self.set_aside).map(|l| &l.ids));
            let found = index.outlines_of(|id| {
                if sel.contains(id) {
                    (!self.set_aside).then_some(Style::Selected)
                } else if left.is_some_and(|l| l.contains(&id)) {
                    Some(Style::LeftOut)
                } else {
                    (Some((id, Part::All)) == hovered).then_some(Style::Hover)
                }
            });
            let mut found = super::transform::names_boxed(map, found, scale);
            // A plan's rooms and walls, each by its own mark.
            let mut parts = |plan: ObjectId, marks: Vec<Arc<fantasymapcraft_geom::MultiPolygon>>, style: Style| {
                found.extend(marks.into_iter().map(|m| (plan, overlay::Outline { geom: Geom::Region(m), style })));
            };
            if let Some(plan) = fantasymapcraft_tools::rooms::plan_object(map).filter(|_| !self.set_aside) {
                // A wall alone is the strongest mark there is.
                parts(plan, self.part_marks(&index), if self.wall().is_some() { Style::Focused } else { Style::Selected });
            }
            match hovered {
                Some((plan, Part::Room(room))) => parts(plan, index.part_marks(plan, &BTreeSet::from([room]), None), Style::Hover),
                Some((plan, Part::Wall { wall, .. })) => parts(plan, index.part_marks(plan, &BTreeSet::new(), Some(wall)), Style::Hover),
                _ => {}
            }
            let bounds = found
                .iter()
                .filter(|(_, o)| matches!(o.style, Style::Selected | Style::Focused))
                .filter_map(|(_, o)| match &o.geom {
                    Geom::Region(r) => r.bounds(),
                    Geom::Box(c) => GridRect::bounding(c.iter().copied()),
                })
                .reduce(GridRect::union);
            // Of what lies wholly past the paper's edge or a frame nothing is seen, so nothing is marked: its tag alone says where it is.
            let bounds = bounds.or_else(|| {
                let mut extents = Extents::default();
                let hidden = self.selection.ids().filter(|id| !self.set_aside && index.cut_away(*id).is_some()).filter_map(|id| map.object(id));
                hidden.filter_map(|o| extents.extent(o)).reduce(GridRect::union)
            });
            let other = |id: ObjectId| !self.selection.contains(id) && matches!(map.object(id).map(|o| o.payload()), Some(Payload::Label(_)));
            let mut names: Vec<GridRect> = if bounds.is_some() { index.boxes_of(other).into_values().collect() } else { Vec::new() };
            // A room's name keeps off the other rooms, which it might be taken to name.
            let of_plan = self.selection.rooms().next().is_some() || self.wall().is_some();
            if let Some(seen) = fantasymapcraft_tools::rooms::seen(map).filter(|_| of_plan) {
                let chosen = self.rooms();
                let corner = |p: [f64; 2]| GridPoint::from_mu(Mu(p[0]), Mu(p[1])).ok();
                let others = seen.rooms.iter().filter(|(id, _)| !chosen.contains(id)).filter_map(|(id, _)| seen.room_box(*id));
                names.extend(others.filter_map(|[a, b]| Some(GridRect::new(corner(a)?, corner(b)?))));
            }
            let names = names.into();
            self.drawn = Some(Drawn { key, outlines: found.into_iter().map(|(_, o)| o).collect(), bounds, names });
        }
        if let Some(d) = &self.drawn {
            o.outlines.clone_from(&d.outlines);
            if away.is_some() {
                o.outlines.retain(|o| o.style != Style::Selected);
            }
            // The menu says what it is about, and would cover the tag that says it too.
            if let Some(b) = d.bounds.filter(|_| !self.under_menu && !self.untagged && self.refused().is_none()) {
                let to = |p: GridPoint| away.map_or(p, |by| GridPoint::new(p.x.saturating_add(by.x), p.y.saturating_add(by.y)));
                let b = GridRect::new(to(b.min()), to(b.max()));
                let anchor = GridPoint::new(b.min().x + (b.max().x - b.min().x) / 2, b.max().y);
                let text = fantasymapcraft_base::Message::new("{what}").with("what", self.tag_text(map));
                let rooms = self.selection.is_empty() && !self.part_names.is_empty();
                let look = if rooms { overlay::TagLook::Room } else { overlay::TagLook::Name };
                o.tags.push(overlay::Tag { anchor, text, around: Some(b), clear_of: Arc::clone(&d.names), look });
            }
        }
        o
    }

    /// What marks the selected rooms, each by itself with the walls it shares too, or the wall selected alone.
    fn part_marks(&self, index: &HitIndex) -> Vec<Arc<fantasymapcraft_geom::MultiPolygon>> {
        match self.wall() {
            Some((plan, wall)) => index.part_marks(plan, &BTreeSet::new(), Some(wall)),
            None => self.selection.rooms().flat_map(|(plan, room)| index.part_marks(plan, &BTreeSet::from([room]), None)).collect(),
        }
    }

    /// The tag's words: the object's name, or how many and in which layers.
    fn tag_text(&self, map: &Map) -> String {
        if let Some(name) = self.part_names.values().next().filter(|_| self.len() < 2) {
            return name.clone();
        }
        if self.selection.is_empty() {
            return super::rooms::rooms_label(map, &self.rooms());
        }
        let mut ids = self.selection.ids();
        match (ids.next(), ids.next().map(|_| ()).or((self.len() > 1).then_some(()))) {
            (Some(id), None) => self.names.get(&id).cloned().unwrap_or_else(|| label(map, id, None)),
            _ => {
                // As everywhere, by the layer where a tab has several and all of it is in one.
                let name = |core: &CoreKind| {
                    let mut own = self.layers.iter().filter(|(c, _)| c == core);
                    let one = own.next().filter(|_| own.next().is_none()).map(|(_, layer)| *layer);
                    crate::app::to_layer::place_painted(map, *core, one)
                };
                let layers: Vec<String> = self.touched.iter().map(name).collect();
                let layers = match layers.split_last() {
                    Some((last, rest)) if !rest.is_empty() => trf("{some} and {last}", &[("some", &rest.join(", ")), ("last", last)]),
                    _ => layers.join(""),
                };
                trf("{n} objects · {layers}", &[("n", &crate::i18n::integer(self.len() as u64)), ("layers", &layers)])
            }
        }
    }

    /// What it holds for the session's caches: the index and the payload extents.
    pub fn bytes(&self) -> u64 {
        let size = |i: &Arc<HitIndex>| i.bytes().unwrap_or(u64::MAX);
        let lent = self.lent.upgrade();
        let mut counted: Vec<&Arc<HitIndex>> = self.index.iter().map(|(_, i)| i).chain(&self.before).collect();
        let apart = lent.as_ref().filter(|l| !counted.iter().any(|c| Arc::ptr_eq(c, l)));
        counted.extend(apart);
        let mut total = counted.iter().map(|i| size(i)).fold(0u64, u64::saturating_add);
        total = total.saturating_add(self.extents.as_ref().map_or(0, Extents::bytes));
        // A box's worker holds its index and extents until it exits (review round 1).
        for b in self.boxing.iter().chain(&self.abandoned) {
            if !counted.iter().any(|c| Arc::ptr_eq(c, &b.index)) {
                total = total.saturating_add(size(&b.index));
                counted.push(&b.index);
            }
            total = total.saturating_add(b.extents);
        }
        total
    }
}

/// What the selected objects draw in the index serving the view ([`Select::selected_boxes`]).
pub(super) struct Boxes {
    /// The index's identity, for caching.
    pub(super) index: usize,
    /// Symbols' drawn boxes, their corners in order (an object drawing several has several).
    pub(super) boxes: Vec<(ObjectId, [GridPoint; 4])>,
    /// Filled regions (a name's letters and its halo among them), shared, not copied.
    pub(super) regions: Vec<(ObjectId, Arc<fantasymapcraft_geom::MultiPolygon>)>,
}

/// The transform box's reads (R5 V5b2, [`super::transform`]).
impl Select {
    /// The bounds of the whole selection on `map`, for #613's out-of-view refusal: the union of
    /// each selected object's bounds in the index serving the view (its drawn outlines there), so
    /// it covers everything of theirs that could lie in view — the index's area holds the visible
    /// map, so what draws past it cannot lie in view; an object with no outline bounds there draws
    /// nothing in that area, and its payload extent joins instead. `Some` only when every selected
    /// object is accounted for this way: `None` while no index serves the view, when a selected
    /// object is off the map, or when one stores no extent (a frame, say) — the whole selection is
    /// then unknown, and nothing is refused for want of bounds.
    pub(super) fn selected_bounds(&self, map: &Map) -> Option<GridRect> {
        let index = self.ready()?;
        let mut drawn: BTreeMap<ObjectId, Option<GridRect>> = BTreeMap::new();
        for (id, o) in index.outlines_of(|id| self.selection.contains(id).then_some(Style::Selected)) {
            let b = match &o.geom {
                Geom::Region(r) => r.bounds(),
                Geom::Box(c) => GridRect::bounding(c.iter().copied()),
            };
            let slot = drawn.entry(id).or_default();
            if let Some(b) = b {
                *slot = Some(slot.map_or(b, |u| u.union(b)));
            }
        }
        let mut bounds: Option<GridRect> = self.part_marks(index).iter().filter_map(|m| m.bounds()).reduce(GridRect::union);
        let mut extents = Extents::default();
        for id in self.selection.ids() {
            let object = map.object(id)?;
            let b = match drawn.get(&id) {
                Some(Some(b)) => *b,
                _ => extents.extent(object)?,
            };
            bounds = Some(bounds.map_or(b, |u| u.union(b)));
        }
        bounds
    }

    /// The drawn boxes and filled regions of the selected objects in the index serving the view,
    /// with the index's identity for caching; `None` while no index serves the view.
    pub(super) fn selected_boxes(&self) -> Option<Boxes> {
        let index = self.ready()?;
        let mut drawn = Boxes { index: Arc::as_ptr(index) as usize, boxes: Vec::new(), regions: Vec::new() };
        for (id, o) in index.outlines_of(|id| self.selection.contains(id).then_some(Style::Selected)) {
            match o.geom {
                Geom::Box(corners) => drawn.boxes.push((id, corners)),
                Geom::Region(region) => drawn.regions.push((id, region)),
            }
        }
        Some(drawn)
    }
}

/// Properties' actions (R5 V2f): kept apart, so the canvas lane's changes above merge past it.
impl Select {
    /// Makes the selection exactly `ids` (a paste's or a duplicate's copies): a gesture of its own,
    /// so no box being checked overwrites it. Whether it changed.
    pub fn replace(&mut self, map: &Map, ids: &[ObjectId]) -> bool {
        self.supersede();
        let changed = self.selection.apply(Found::Shape(ids), false);
        if changed {
            self.changed(map);
        }
        changed
    }

    /// What an object is, in a word, as the tag and hover say it (Properties' Kind).
    pub(crate) fn kind_word(object: &Object, core: Option<CoreKind>) -> &'static str {
        kind(object, core)
    }
}

#[cfg(test)]
mod word_tests {
    #[test]
    fn words_polygon_help_uses_the_macs_actual_finishing_chord() {
        let ctx = egui::Context::default();
        ctx.set_os(egui::os::OperatingSystem::Mac);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let keys = crate::keys::Keys::of(&ctx);
        let (_, finish) = keys.written(&ctx, "Cmd+Enter").unwrap();
        let hint = super::Mode::Polygon.hint(&finish);
        assert!(hint.contains(&finish), "the hint must describe {finish}: {hint}");
        let mut select = super::Select { finish_chord: finish.clone(), ..Default::default() };
        let on = super::OnScreen { rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 300.0)), centre: [0.0, 0.0], scale: 1.0 };
        let first = select.point([0.0, 0.0], &on, false, false).unwrap();
        assert!(first.contains(&finish), "{first}");
    }
}
