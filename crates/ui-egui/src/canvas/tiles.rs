//! The tiles: drawing an area of the map, the tiles kept within their bound (the cache allowance
//! for egui textures, the atlas's slots on the GPU path), and drawing the tiles on screen: as egui
//! images, or placed in the GPU canvas's target and composited.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::ObjectId;
use std::sync::Arc;

use egui::{Color32, Pos2, Rect, TextureHandle, TextureOptions, Ui};
use fantasymapcraft_base::units::Mu;
use fantasymapcraft_base::{Explain, Quanta};
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, DeriveError, DisplayList, GivenCoasts, GivenEdge, GivenLands, GivenSet, Item, LandSettings, LeaveOut, Lod, NoProgress,
    Opacity, Output, Partition, Pixels, Target, View, ViewId, Work, build_display_list_given_leaving_out, build_display_list_leaving_out,
    build_host_list_leaving_out, coast_lands, land_keys, pinned_packs, refit_area, refit_list,
};
use fantasymapcraft_doc::{CoreKind, Map};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::Look;
use fantasymapcraft_render::CpuBackend;

use super::gpu::{self, GpuCanvas};
use super::lane::{self, Batch, Done, Form, Job, MAX_BATCH, Pieces, Taken};
use super::list_room::{self, LEAST, NotMade, Room};
use super::select::Reach;
use super::{Canvas, Grid, Held, MAX_TILES, PixelGrid, Scene, TILE, TILE_BYTES, Tile, TileKey, UPLOAD_PARTS, present};
use crate::app::FramePart;
use crate::app::parts::within;
use crate::i18n::{message, tr};

thread_local! {
    /// Whether this thread is running an editor frame ([`on_frame`]).
    static ON_FRAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Lists built and tiles rendered on this thread while it ran a frame.
    static FRAME_WORK: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// Marks this thread as running an editor frame until the guard is dropped: a list built or a
/// tile rendered meanwhile is counted ([`frame_work`]; the frame should do neither).
pub(crate) struct OnFrame(bool);

impl Drop for OnFrame {
    fn drop(&mut self) {
        ON_FRAME.with(|f| f.set(self.0));
    }
}

pub(crate) fn on_frame() -> OnFrame {
    OnFrame(ON_FRAME.with(|f| f.replace(true)))
}

/// Lands whose edge a canvas list worked out itself, in this process (a host's list never does:
/// `derive::LandUse::derived`).
static EDGES_DERIVED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The lands whose edge a canvas list, on the frame or the tile lane, worked out itself in this
/// process (tests: none, ever; edges are the edge lane's, [`super::edges`]).
pub fn edges_derived() -> u64 {
    EDGES_DERIVED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The lists built and the tiles rendered on this thread while it ran an editor frame (tests).
pub fn frame_work() -> (u64, u64) {
    FRAME_WORK.with(std::cell::Cell::get)
}

/// Counts a list built (`list`) or a tile rendered on the frame.
fn count_frame_work(list: bool) {
    if ON_FRAME.with(std::cell::Cell::get) {
        FRAME_WORK.with(|w| {
            let (l, t) = w.get();
            w.set(if list { (l + 1, t) } else { (l, t + 1) });
        });
    }
}

/// The map area tile `key` covers, as [`Canvas::cpu_tiles`] and [`Canvas::gpu_tiles`] place it.
pub(super) fn key_area(key: TileKey) -> Option<GridRect> {
    let (x, y) = (key.x, key.y);
    match key.grid {
        Grid::Level(level) => {
            let side = f64::from(TILE) / 2f64.powi_exact(level);
            grid_rect([x as f64 * side, y as f64 * side, (x + 1) as f64 * side, (y + 1) as f64 * side])
        }
        Grid::Quanta(q) => {
            let corner = |c: i64| c.checked_mul(gpu::SIDE)?.checked_mul(i64::from(q));
            Some(GridRect::new(GridPoint::new(corner(x)?, corner(y)?), GridPoint::new(corner(x + 1)?, corner(y + 1)?)))
        }
    }
}

fn grid_rect(r: [f64; 4]) -> Option<GridRect> {
    let a = GridPoint::from_mu(Mu(r[0]), Mu(r[1])).ok()?;
    let b = GridPoint::from_mu(Mu(r[2]), Mu(r[3])).ok()?;
    (a.x < b.x && a.y < b.y).then(|| GridRect::new(a, b))
}

/// What the canvas's lists are given, each worked out off the frame: its coast treatments (for
/// the stored outlines, [`super::coasts`]) and its lands' rough edges ([`super::edges`]).
#[derive(Clone)]
pub(super) struct Given {
    pub coasts: GivenCoasts,
    /// `None`: lands are drawn flat ([`super::edges::ROUGH_CANVAS`] off), and the list says so.
    pub lands: Option<Arc<GivenLands>>,
}

impl Given {
    /// Everything the canvas works out for `scene`'s view, worked out here: what it draws at rest.
    fn at_rest(scene: Scene<'_>) -> Given {
        let Scene { map, look, packs, .. } = scene;
        let settings = LandSettings::painted();
        let pinned = pinned_packs(map);
        let brushes = super::edges::brushes(packs, &pinned);
        let mut lands = GivenLands::new(settings);
        let cancel = CancelToken::new();
        for id in super::edges::drawn_regions(map) {
            let Ok(edge) = GivenEdge::work_out(map, &brushes, &settings, id) else { continue };
            let set = land_keys(map, look, &brushes, &settings, id).filter(|_| !edge.is_refused()).and_then(|keys| {
                let mut work = Work::new(Budget::new(super::coasts::COAST_STEPS).ok()?, &cancel, &NoProgress);
                GivenSet::work_out(&edge, keys.consequence.set(), &mut work).ok()
            });
            lands.give_edge(Arc::new(edge));
            if let Some(set) = set {
                lands.give_set(Arc::new(set));
            }
        }
        let mut coasts = GivenCoasts::only_given();
        for land in coast_lands(map, look) {
            let worked = Budget::new(super::coasts::COAST_STEPS)
                .and_then(|b| fantasymapcraft_derive::GivenCoast::work_out_flat(map, &land, &mut Work::new(b, &cancel, &NoProgress)));
            match worked {
                Ok(coast) => {
                    coasts.insert(land.id, coast);
                }
                Err(e) => coasts.refuse_in(map, land.id, message(&e.message())),
            }
        }
        Given { coasts, lands: Some(Arc::new(lands)) }
    }
}

/// Draws `area` of `scene`'s map into `width × height` pixels, its labels in the scene's faces,
/// as the canvas draws it at rest: its lands `rough`, as the export draws them, or smooth, with
/// every edge and coast treatment it works out worked out; tests compare the canvas with it. What
/// is not drawn yet comes back too.
pub fn draw(scene: Scene<'_>, rough: bool, area: GridRect, width: u32, height: u32) -> Result<(Pixels, Vec<Told>), String> {
    let cancel = CancelToken::new();
    let given = rough.then(|| Given::at_rest(scene));
    let built = build(scene, given.as_ref(), (&LeaveOut::NOTHING, None), area, pixel_of(area, width), None, &cancel).map_err(NotMade::said)?.0;
    Ok((render(&built.list, area, width, height, &cancel)?, said(&built)))
}

/// [`draw`] of `part`, `width × height` pixels of it, from the one list made for the whole of `area` at the same scale: what of a map's
/// drawing follows from where a list ends is told by comparing it with `part` drawn alone, on the same pixels (tests).
pub fn draw_part(scene: Scene<'_>, rough: bool, area: GridRect, part: GridRect, width: u32, height: u32) -> Result<Pixels, String> {
    render(&list_of(scene, rough, area, pixel_of(part, width))?, part, width, height, &CancelToken::new())
}

/// The list [`draw`] draws `area` from, for pixels `pixel` wide (tests: what lies at a pixel says how it may round).
pub fn list_of(scene: Scene<'_>, rough: bool, area: GridRect, pixel: Quanta) -> Result<DisplayList, String> {
    let given = rough.then(|| Given::at_rest(scene));
    Ok(build(scene, given.as_ref(), (&LeaveOut::NOTHING, None), area, pixel, None, &CancelToken::new()).map_err(NotMade::said)?.0.list)
}

/// The canvas's other layers stepped back (R5 V3h, design 03-editor §4): a view setting, kept by
/// the editor, never in the document or an export. `percent` is the opacity the other layers are
/// drawn at; the paper is never dimmed but while it is the `active` layer, when the others are
/// dimmed more strongly (the percent squared).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dim {
    pub active: CoreKind,
    pub percent: u8,
}

impl Dim {
    /// The factor core layer `layer` is drawn at, `None` for at full strength.
    pub(crate) fn factor(self, layer: CoreKind) -> Option<Opacity> {
        let paper = |k: CoreKind| matches!(k, CoreKind::WorldPaper | CoreKind::CityPaper);
        let k = f64::from(self.percent.min(100)) / 100.0;
        let f = if layer == self.active {
            return None;
        } else if paper(self.active) {
            k * k
        } else if paper(layer) {
            return None;
        } else {
            k
        };
        Opacity::new(f).ok()
    }
}

/// [`draw`] with only what is `given` (the canvas's coast treatments and edges), leaving out what
/// `leave` names; for the rolled paper, whose worker may cancel it.
pub(super) fn draw_given(
    scene: Scene<'_>,
    given: &Given,
    (leave, dim): (&LeaveOut, Option<Dim>),
    area: GridRect,
    width: u32,
    height: u32,
    cancel: &CancelToken,
) -> Result<(Pixels, Vec<Told>), String> {
    let built = build(scene, Some(given), (leave, dim), area, pixel_of(area, width), None, cancel).map_err(NotMade::said)?.0;
    Ok((render(&built.list, area, width, height, cancel)?, said(&built)))
}

/// [`overview`] from a list made for it alone, in the lane's `room`.
pub(super) fn overview_given(
    scene: Scene<'_>,
    given: &Given,
    without: (&LeaveOut, Option<Dim>),
    area: GridRect,
    (width, height): (u32, u32),
    picture: Option<[u32; 2]>,
    (room, cancel): (&Room, &CancelToken),
) -> Result<OverviewDrawn, NotMade> {
    room.make(cancel, |its| {
        let (built, needed) = build(scene, Some(given), without, area, pixel_of(area, width), Some(its), cancel)?;
        Ok(OverviewDrawn { short: leaves_out(&built).then(|| room.again(needed)), ..overview(&built.list, area, width, height, picture, cancel)? })
    })
}

/// The list with only what is `given`, leaving out what `leave` names, for `area` drawn `width` pixels wide, made in `room`
/// on the tile lane ([`super::lane`]), which may cancel it.
fn built_given(
    scene: Scene<'_>,
    given: &Given,
    (leave, dim): (&LeaveOut, Option<Dim>),
    area: GridRect,
    width: u32,
    room: list_room::Given,
    cancel: &CancelToken,
) -> Result<fantasymapcraft_derive::Built, NotMade> {
    Ok(build(scene, Some(given), (leave, dim), area, pixel_of(area, width), Some(room), cancel)?.0)
}

/// The navigator's picture of the whole map and each core layer's alone (R5 V3g), drawn from one
/// list.
pub(super) struct OverviewDrawn {
    pub map: Pixels,
    pub layers: Vec<(CoreKind, Pixels)>,
    /// What the canvas is to have free before it is worth making again, where it leaves out objects there was no room for.
    pub short: Option<u64>,
}

impl OverviewDrawn {
    /// What its pixels hold, in bytes.
    pub fn bytes(&self) -> u64 {
        let len = |p: &Pixels| u64::try_from(p.rgba().len()).unwrap_or(u64::MAX);
        self.layers.iter().map(|(_, p)| len(p)).fold(len(&self.map), u64::saturating_add)
    }
}

/// `list` over `area`, `width × height`, and with `picture` each core layer alone at that size.
fn overview(list: &DisplayList, area: GridRect, width: u32, height: u32, picture: Option<[u32; 2]>, cancel: &CancelToken) -> Result<OverviewDrawn, String> {
    let map = render(list, area, width, height, cancel)?;
    Ok(OverviewDrawn { map, layers: picture.map(|size| layer_pictures(list, area, size, cancel)).unwrap_or_default(), short: None })
}

/// Each core layer of `list` alone over `area`, `size` pixels (R5 V3g, the layer tabs): its
/// groups, nothing else. A layer the list draws nothing of has no picture, and neither has one
/// whose picture cannot be drawn (cancelled, or refused by the renderer): its tab shows a blank
/// one, as for an empty layer, and the next picture of the map tries again.
fn layer_pictures(list: &DisplayList, area: GridRect, size: [u32; 2], cancel: &CancelToken) -> Vec<(CoreKind, Pixels)> {
    let of = |i: &Item| if let Item::Group { layer, .. } = i { Some(*layer) } else { None };
    let layers: BTreeSet<CoreKind> = list.items().iter().filter_map(of).collect();
    layers
        .into_iter()
        .filter_map(|k| {
            let items = list.items().iter().filter(|i| of(i) == Some(k)).cloned().collect();
            let alone = DisplayList::new(items, list.defs().clone(), list.view_id(), list.lod()).ok()?;
            Some((k, render(&alone, area, size[0], size[1], cancel).ok()?))
        })
        .collect()
}

/// What `built` does not show as asked, in the editor's language (rule 16). Coast treatments the
/// canvas refused (`Notice::CoastLeftOut`) are left to its own notes ([`super::Canvas::coast_notes`]),
/// which count every land of the view, so they are said once; that the list draws the paper's roll
/// flat is too ([`super::roll`] draws it over the tiles, or says why not).
fn said(built: &fantasymapcraft_derive::Built) -> Vec<Told> {
    use fantasymapcraft_derive::Notice;
    let elsewhere = |n: &Notice| match n {
        // Counted over the whole map by the editor, which tells it with the way to keep them.
        Notice::CoastLeftOut { .. } | Notice::Redrawn { .. } => true,
        Notice::PaperNotDrawn { what } => what.param() == "paper.roll",
        _ => false,
    };
    let of = |n: &Notice| match n {
        // Each name by itself, with its place.
        Notice::LabelWarnings { labels, count, .. } | Notice::LabelsPlainer { labels, count, .. } => {
            let more = count.saturating_sub(labels.len() as u64);
            let more = (more > 0).then(|| {
                message(&fantasymapcraft_base::Message::plural("{n} more name is not drawn as asked.", "{n} more names are not drawn as asked.", more))
            });
            labels.iter().map(|l| Told { text: message(&l.for_a_person()), object: Some(l.id), lacks: None }).chain(more.map(Told::from)).collect()
        }
        // A pack made by others may be found and added.
        n @ fantasymapcraft_derive::Notice::PackNotHere { pack, name, version, symbols, names, border, .. } if pack.contains('.') => {
            let lacks = Lacks {
                pack: pack.clone(),
                name: name.clone(),
                version: version.map(|v| v.version),
                content_hash: version.map(|v| v.content_hash),
                symbols: *symbols,
                names: *names,
                border: *border,
            };
            vec![Told { lacks: Some(lacks), ..Told::from(message(&n.for_a_person())) }]
        }
        n => vec![Told::from(message(&n.for_a_person()))],
    };
    built.notices.iter().filter(|n| !elsewhere(n)).flat_map(of).collect()
}

/// Whether `built` was made without some object there was no room for.
fn leaves_out(built: &fantasymapcraft_derive::Built) -> bool {
    built.notices.iter().any(|n| matches!(n, fantasymapcraft_derive::Notice::NoRoom { .. }))
}

/// Something the canvas has to tell of the map, and the object it is about, where it is about one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Told {
    pub text: String,
    pub object: Option<ObjectId>,
    /// The package made by others that the map is not drawn whole for want of.
    pub lacks: Option<Lacks>,
}

/// A package made by others that a map uses and that is not here.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lacks {
    pub pack: String,
    /// The name it gave itself, as the map keeps it.
    pub name: Option<String>,
    pub version: Option<u32>,
    pub content_hash: Option<[u8; 32]>,
    /// How many symbols of the map are boxes for that, and how many names in plain letters.
    pub symbols: u64,
    pub names: u64,
    /// Whether its title box should have a border of it.
    pub border: bool,
}

impl Lacks {
    /// What it is called: by the name it gave itself, else by its id, which is then all that is known of it.
    pub(crate) fn name(&self) -> String {
        self.name.clone().unwrap_or_else(|| crate::i18n::package_name(&self.pack))
    }

    /// Whether it is that very package.
    pub(crate) fn is(&self, key: &fantasymapcraft_pack::PackKey) -> bool {
        self.pack == key.id.as_str() && self.version == Some(key.version) && self.content_hash == Some(key.content_hash)
    }
}

impl From<String> for Told {
    fn from(text: String) -> Told {
        Told { text, object: None, lacks: None }
    }
}

/// A pixel of `area` drawn `width` pixels wide, in quanta.
fn pixel_of(area: GridRect, width: u32) -> Quanta {
    Quanta((area.max().x - area.min().x) / i64::from(width.max(1)))
}

/// `scene`'s display list for `area` as a screen of `pixel` quanta a pixel shows it (its coasts
/// and lines refitted, R5 CO2c), its labels laid out in the scene's faces (the session's: a
/// canvas tile draws labels as `render.preview` and the exports do): a host's list
/// (`derive::build_host_list`) with only what is `given` (the canvas's, worked out off the frame:
/// a build never works an edge or a treatment out, and draws a land given no edge flat), or with
/// `None` the whole flat list, worked out here, which says that it is. Made in `room`, if it is to keep to one
/// ([`super::list_room`]), and with it what it needed of them.
fn build(
    scene: Scene<'_>,
    given: Option<&Given>,
    (leave, dim): (&LeaveOut, Option<Dim>),
    area: GridRect,
    pixel: Quanta,
    room: Option<list_room::Given>,
    cancel: &CancelToken,
) -> Result<(fantasymapcraft_derive::Built, u64), NotMade> {
    count_frame_work(true);
    let Scene { map, view, look, packs, fonts, .. } = scene;
    let mut work = Work::new(Budget::default(), cancel, &NoProgress);
    if let Some(room) = room {
        work = work.in_room(room.bytes);
        if room.last {
            work = work.leaving_out();
        }
    }
    let view = View { id: view, map, packs, fonts, workers: &fantasymapcraft_derive::InOrder };
    let stored = refit_area(area, pixel, map);
    let built = match given {
        Some(Given { coasts, lands: Some(lands) }) => {
            let pinned = pinned_packs(map);
            let brushes = super::edges::brushes(packs, &pinned);
            build_host_list_leaving_out(view, look, (&brushes, lands, coasts, leave), Lod::FULL, stored, &Partition::none(), &mut work).map(|b| {
                let derived = b.used.values().filter(|u| u.derived).count();
                EDGES_DERIVED.fetch_add(u64::try_from(derived).unwrap_or(u64::MAX), std::sync::atomic::Ordering::Relaxed);
                b.built
            })
        }
        Some(Given { coasts, lands: None }) => {
            build_display_list_given_leaving_out(view, look, (coasts, leave), Lod::FULL, stored, &Partition::none(), &mut work)
        }
        None => build_display_list_leaving_out(view, look, leave.clone(), Lod::FULL, stored, &Partition::none(), &mut work),
    };
    built
        .and_then(|b| {
            let mut list = refit_list(b.list, area, pixel, map, &mut work)?;
            list.thin_fades(pixel);
            if let Some(dim) = dim {
                list.fade_layers(|layer| dim.factor(layer));
            }
            Ok((fantasymapcraft_derive::Built { list, ..b }, work.room_needed()))
        })
        .map_err(|e| match e {
            DeriveError::OutOfRoom { needed, .. } => NotMade::NoRoom(needed),
            e => NotMade::Said(message(&e.message())),
        })
}

pub(super) fn render(list: &DisplayList, area: GridRect, width: u32, height: u32, cancel: &CancelToken) -> Result<Pixels, String> {
    count_frame_work(false);
    let target = Target::raster(area, width, height).map_err(|e| message(&e.message()))?;
    match CpuBackend.render(list, target, cancel, &NoProgress).map_err(|e| message(&e.message()))? {
        Output::Pixels(p) => Ok(p),
        _ => Err(tr("The renderer returned a document for a raster.").to_owned()),
    }
}

/// The user layer of the land core layer that strokes paint into, decided once a frame from the
/// map (R5 V4c, decision C9): the layer holding the land a stroke paints ([`super::brush::land_target`];
/// the layer new objects go into when there is none), its objects, and its opacity as drawn: the
/// product of its and its groups' opacities, 0 when one of them is hidden. Where every land layer shown is opaque their objects are
/// all in it, as what the Sea brush takes away from: its stroke is seen in each of them. Those of them that are locked, by themselves or
/// with their layer, are `kept`: no stroke takes away from them, so they are drawn below the stroke too ([`split_of`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LandLayer {
    pub node: fantasymapcraft_doc::LayerId,
    pub objects: BTreeSet<ObjectId>,
    pub kept: BTreeSet<ObjectId>,
    pub opacity: f32,
}

impl LandLayer {
    /// The land layer strokes paint into on `map`, `own` where that is worked in, and alone where they take away from it alone; `None` with no
    /// land core layer.
    pub fn of(map: &Map, own: Option<(fantasymapcraft_doc::LayerId, bool)>) -> Option<LandLayer> {
        let core = map.layer(CoreKind::WorldLand)?;
        let target = super::brush::land_target(map, own.map(|o| o.0));
        let node = target.and_then(|id| core.nodes.iter().find(|n| n.objects().contains(&id))).or_else(|| core.node(own.map_or(core.insert_into, |o| o.0)))?;
        let opacity_of = |node: &fantasymapcraft_doc::LayerNode| {
            let mut opacity = 1.0_f64;
            let mut at = Some(node);
            // Parents come before their children, at most the tree's depth.
            for _ in 0..core.nodes.len() {
                let Some(n) = at else { break };
                opacity *= if n.visible { f64::from(n.opacity) / f64::from(fantasymapcraft_doc::layer::FULL_OPACITY) } else { 0.0 };
                at = n.parent.and_then(|p| core.node(p));
            }
            opacity.clamp(0.0, 1.0)
        };
        let opacity = opacity_of(node);
        let shown = || core.nodes.iter().filter(|n| !n.objects().is_empty() && opacity_of(n) > 0.0);
        let as_one = !own.is_some_and(|o| o.1) && opacity >= 1.0 && shown().all(|n| opacity_of(n) >= 1.0);
        let nodes: Vec<_> = if as_one { shown().collect() } else { vec![node] };
        let (mut objects, mut kept) = (BTreeSet::new(), BTreeSet::new());
        for n in nodes {
            let locked = core.is_locked(n.id);
            objects.extend(n.objects().iter().copied());
            kept.extend(n.objects().iter().copied().filter(|id| locked || map.object(*id).is_some_and(|o| o.locked())));
        }
        Some(LandLayer { node: node.id, objects, kept, opacity: opacity as f32 })
    }
}

/// An area of the map drawn in three parts at the land layer strokes paint into (R5 V4c,
/// [`super::wet`]): what lies below it, its own items alone, and what lies above it, each `None`
/// when it draws nothing there. The land part is drawn without the sheet's clip and at full
/// opacity: a frame applies both once to the part, by the paper mask and at [`LandLayer::opacity`],
/// as `render` applies them to the composed layer. Drawn so, over each other in that order, they
/// are [`draw`]'s picture.
pub struct SplitDrawing {
    pub below: Option<Pixels>,
    pub land: Option<Pixels>,
    pub above: Option<Pixels>,
    /// The sheet's coverage where the core layers are clipped to it (D17a; its alpha, the clip
    /// filled): the land part's mask. `None` where they are not clipped.
    pub sheet: Option<Pixels>,
    /// Whether the core layers are clipped to the paper's sheet: the land part is then masked by
    /// `sheet`.
    pub clipped: bool,
    /// Whether the land core layer's items here mix the layer strokes paint into with another
    /// (a group holding both): it cannot be split here, and a frame that needs it is simplified.
    pub mixed: bool,
}

/// What a top-level item of the land core group belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Belongs {
    /// The layer strokes paint into.
    Layer,
    /// Anything else (other layers' objects, every water line).
    Other,
    /// Both: a group holding the layer and another's objects.
    Mixed,
}

/// What `item` (a child of the land core group) belongs to: an object's group by its object, a
/// consequence (a water line, a coast treatment) by its object when `lift` (else to the others),
/// a layer's or group's group by the objects inside.
fn belongs(item: &Item, layer: &BTreeSet<ObjectId>, lift: bool) -> Belongs {
    match item {
        Item::Group { object: Some(id), consequence, .. } if lift || !*consequence => {
            if layer.contains(id) {
                Belongs::Layer
            } else {
                Belongs::Other
            }
        }
        Item::Group { object: None, consequence: false, items, .. } => {
            let (mut mine, mut theirs) = (false, false);
            for b in items.iter().map(|i| belongs(i, layer, lift)) {
                mine |= b != Belongs::Other;
                theirs |= b != Belongs::Layer;
            }
            match (mine, theirs) {
                (true, true) => Belongs::Mixed,
                (true, false) => Belongs::Layer,
                _ => Belongs::Other,
            }
        }
        _ => Belongs::Other,
    }
}

/// `item` with every layer's or group's opacity inside it full (its translucent groups' opacities
/// are the layer's, applied once by the frame).
fn opaque(item: Item) -> Item {
    match item {
        Item::Group { layer, object: None, consequence, clip, items, .. } => {
            Item::Group { layer, object: None, consequence, opacity: Opacity::OPAQUE, clip, items: items.into_iter().map(opaque).collect() }
        }
        other => other,
    }
}

/// One build of a view's display list for every tile on screen (UT3): the tiles of that view are
/// drawn from it, instead of each building the whole view again for its own area (on a generated
/// World map most of a tile's time was its build, the coast's water line worked out whole for
/// every tile near it, so a view change cost a build per tile on screen). Kept while the canvas
/// draws that view with those tiles on screen, counted with the canvas's caches, and only while it
/// fits within their allowance beside the tiles on screen: it never takes a tile's room (a frame
/// holds the list it built for its own tiles even when it cannot be kept).
pub(super) struct Listed {
    pub(super) view: ViewId,
    /// The canvas's coast treatments it was built with ([`super::coasts::Coasts::generation`]),
    /// its lands' edges ([`super::edges::Edges::generation`]), what it left out (#676), and what
    /// they were (a drawing that builds its own area's list builds with them).
    pub(super) coasts: u64,
    pub(super) lands: u64,
    pub(super) leave: LeaveOut,
    /// The other layers stepped back (R5 V3h), as it was built.
    pub(super) dim: Option<Dim>,
    given: Given,
    /// The area the tiles on screen cover, which the list was built for.
    pub(super) area: GridRect,
    /// The tiles' quanta a pixel, which its coasts and lines were refitted for.
    pub(super) pixel: Quanta,
    /// The list, or why it could not be built (each tile is then built for its own area).
    built: Result<fantasymapcraft_derive::Built, NotMade>,
    notices: Vec<Told>,
    bytes: u64,
    /// What it needed while it was made.
    needed: u64,
    /// What the canvas is to have free before it is worth making again, where it could not be made or leaves something out.
    short: Option<u64>,
}

impl Listed {
    /// Built on the tile lane ([`super::lane`]), which may cancel it.
    pub(super) fn new(
        scene: Scene<'_>,
        (given, coasts, lands): (&Given, u64, u64),
        (leave, dim): (LeaveOut, Option<Dim>),
        area: GridRect,
        pixel: Quanta,
        room: &Room,
        cancel: &CancelToken,
    ) -> Listed {
        let view = scene.view;
        // What it is to be tried again in is told before the batch holds it: the next takes its place.
        let make = |its| {
            let (built, needed) = build(scene, Some(given), (&leave, dim), area, pixel, Some(its), cancel)?;
            let short = leaves_out(&built).then(|| room.again(needed));
            Ok((built, needed, short))
        };
        let size = |built: &fantasymapcraft_derive::Built| built.list.retained_bytes().unwrap_or(u64::MAX);
        let built = room.make_kept(cancel, make, |(built, ..)| size(built));
        let (needed, short) = match &built {
            Ok((_, needed, short)) => (*needed, *short),
            Err(NotMade::NoRoom(least)) => (0, Some(*least)),
            Err(NotMade::Said(_)) => (0, None),
        };
        let built = built.map(|(built, ..)| built);
        let notices = built.as_ref().map(said).unwrap_or_default();
        let bytes = built.as_ref().map_or(0, size);
        Listed { view, coasts, lands, leave, dim, given: given.clone(), area, pixel, built, notices, bytes, needed, short }
    }

    /// The bytes it keeps, for the memory ledger.
    pub(super) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// [`overview`] from this list, or, when it could not be built, from one built for `area`
    /// alone, as [`Listed::draw`] does: the map and the layers' pictures from the same list.
    pub(super) fn overview(
        &self,
        scene: Scene<'_>,
        area: GridRect,
        (width, height): (u32, u32),
        picture: Option<[u32; 2]>,
        room: &Room,
        cancel: &CancelToken,
    ) -> Result<OverviewDrawn, NotMade> {
        match &self.built {
            Ok(b) => Ok(OverviewDrawn { short: self.short, ..overview(&b.list, area, width, height, picture, cancel)? }),
            Err(_) => {
                let scene = Scene { view: self.view, ..scene };
                overview_given(scene, &self.given, (&self.leave, self.dim), area, (width, height), picture, (room, cancel))
            }
        }
    }

    /// Whether the list could not be built, so that each drawing from it builds its own area's.
    pub(super) fn failed(&self) -> bool {
        self.built.is_err()
    }

    /// `area` (inside the area it was built for) drawn into `width × height` pixels, with the
    /// notices of the tiles on screen; built for `area` alone, in `room`, when the list could not be built.
    /// `cancel` is the lane's batch's: a cancelled batch stops in the renderer or the build.
    fn draw(&self, scene: Scene<'_>, area: GridRect, [width, height]: [u32; 2], room: &Room, cancel: &CancelToken) -> Result<(Pixels, Vec<Told>), NotMade> {
        match &self.built {
            Ok(b) => Ok((render(&b.list, area, width, height, cancel)?, self.notices.clone())),
            Err(_) => room.make(cancel, |given| {
                let built = built_given(Scene { view: self.view, ..scene }, &self.given, (&self.leave, self.dim), area, width, given, cancel)?;
                Ok((render(&built.list, area, width, height, cancel)?, said(&built)))
            }),
        }
    }

    /// `area` split at `layer`, as [`draw_split`] splits it; without land `out`'s coast groups
    /// when it is given (the live coast draws them, [`super::live`]).
    fn draw_split(
        &self,
        scene: Scene<'_>,
        area: GridRect,
        size: [u32; 2],
        (layer, out): (&LandLayer, Option<ObjectId>),
        room: &Room,
        cancel: &CancelToken,
    ) -> Result<(SplitDrawing, Vec<Told>), NotMade> {
        let scene = Scene { view: self.view, ..scene };
        match &self.built {
            Ok(b) => Ok((split_of(b, scene.map, area, size, layer, out, cancel)?, self.notices.clone())),
            Err(_) => room.make(cancel, |given| {
                let (built, _) = build(scene, Some(&self.given), (&self.leave, self.dim), area, self.pixel, Some(given), cancel)?;
                Ok((split_of(&built, scene.map, area, size, layer, out, cancel)?, said(&built)))
            }),
        }
    }

    /// Tile `area` drawn on the tile lane, whole or split at the land layer (`split`: the layer,
    /// and the land whose coast groups are drawn out of its parts, the live coast's), and how many
    /// drawings that took (each built its own area's list when this one could not be built), under
    /// the batch's `cancel`.
    pub(super) fn draw_tile(
        &self,
        scene: Scene<'_>,
        area: GridRect,
        split: Option<(&LandLayer, Option<ObjectId>)>,
        room: &Room,
        cancel: &CancelToken,
    ) -> (Result<Pieces, NotMade>, u64) {
        let drawings = std::cell::Cell::new(0u64);
        let whole = |said: bool| -> Result<(Parts, Vec<Told>), NotMade> {
            drawings.set(drawings.get() + 1);
            let (pixels, notices) = self.draw(scene, area, [TILE, TILE], room, cancel)?;
            Ok((vec![(gpu::WHOLE, pixels)], if said { notices } else { Vec::new() }))
        };
        let drawn = (|| -> Result<Pieces, NotMade> {
            Ok(match split {
                Some((layer, out)) => {
                    drawings.set(drawings.get() + 1);
                    let (d, said) = self.draw_split(scene, area, [TILE, TILE], (layer, out), room, cancel)?;
                    let s = gpu::Split {
                        out: out.is_some(),
                        below: d.below.is_some(),
                        land: d.land.is_some(),
                        above: d.above.is_some(),
                        sheet: d.sheet.is_some(),
                        clipped: d.clipped,
                        mixed: d.mixed,
                    };
                    if d.mixed {
                        // Not split here: held whole, and the frame says why it is simplified.
                        Pieces { parts: whole(false)?.0, split: Some(s), notices: said }
                    } else {
                        let parts: Parts = [(gpu::BELOW, d.below), (gpu::LAND, d.land), (gpu::ABOVE, d.above), (gpu::SHEET, d.sheet)]
                            .into_iter()
                            .filter_map(|(k, p)| Some((k, p?)))
                            .collect();
                        Pieces { parts, split: Some(s), notices: said }
                    }
                }
                None => {
                    let (parts, notices) = whole(true)?;
                    Pieces { parts, split: None, notices }
                }
            })
        })();
        (drawn, drawings.get())
    }
}

/// [`draw`]'s picture of `area` split at the land layer strokes paint into, `layer` (see
/// [`SplitDrawing`]).
pub fn draw_split(scene: Scene<'_>, area: GridRect, size: [u32; 2], layer: &LandLayer) -> Result<(SplitDrawing, Vec<Told>), String> {
    let cancel = CancelToken::new();
    let given = super::edges::ROUGH_CANVAS.then(|| Given::at_rest(scene));
    let (built, _) = build(scene, given.as_ref(), (&LeaveOut::NOTHING, None), area, pixel_of(area, size[0]), None, &cancel).map_err(NotMade::said)?;
    Ok((split_of(&built, scene.map, area, size, layer, None, &cancel)?, said(&built)))
}

/// `items` without land `id`'s coast groups (its water line and coast treatment), at any depth.
fn without_coast(items: &[Item], id: ObjectId) -> Vec<Item> {
    items
        .iter()
        .filter(|item| !matches!(item, Item::Group { object: Some(o), consequence: true, .. } if *o == id))
        .map(|item| match item {
            Item::Group { layer, object: None, consequence, opacity, clip, items } => {
                Item::Group { layer: *layer, object: None, consequence: *consequence, opacity: *opacity, clip: *clip, items: without_coast(items, id) }
            }
            other => other.clone(),
        })
        .collect()
}

/// `items` without what draws nothing in `area`: a path whose rings' bounds, grown by its stroke's
/// width, miss it, and a group left with nothing (symbols and text are kept). A list built for
/// the tiles on screen holds every tile's items; a tile's split part holds only its own, as a list
/// built for the tile alone does, so a part is drawn only where it has ink.
fn cull(items: &[Item], area: &GridRect) -> Vec<Item> {
    let meets = |geom: &fantasymapcraft_geom::MultiPolygon, grow: i64| {
        geom.rings().map(fantasymapcraft_geom::Ring::bounds).reduce(GridRect::union).is_some_and(|b| {
            let (lo, hi) = (b.min(), b.max());
            let grown = GridRect::new(
                GridPoint::new(lo.x.saturating_sub(grow), lo.y.saturating_sub(grow)),
                GridPoint::new(hi.x.saturating_add(grow), hi.y.saturating_add(grow)),
            );
            grown.intersects(area)
        })
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Item::Path { geom, style, .. } => {
                let grow = match style {
                    fantasymapcraft_derive::PathStyle::Fill => 0,
                    fantasymapcraft_derive::PathStyle::Stroke { width } => width.0,
                    // A pixel wide at any zoom: the list's area holds it (the Battle grid's lines span the map).
                    fantasymapcraft_derive::PathStyle::Hairline => 0,
                };
                if meets(geom, grow) {
                    out.push(item.clone());
                }
            }
            Item::Group { layer, object, consequence, opacity, clip, items } => {
                let kept = cull(items, area);
                if !kept.is_empty() || items.is_empty() {
                    out.push(Item::Group { layer: *layer, object: *object, consequence: *consequence, opacity: *opacity, clip: *clip, items: kept });
                }
            }
            other => out.push(other.clone()),
        }
    }
    out
}

/// Whether the layer's consequences go with its own items in a split ([`split_of`]): as
/// [`super::coasts::COVER_UNDER_THE_PEN`] chooses, and only while the layer is drawn opaque, so
/// the part's one opacity is theirs too.
fn lifts(layer: &LandLayer) -> bool {
    super::coasts::COVER_UNDER_THE_PEN && layer.opacity >= 1.0
}

/// Whether a wet stroke on `map` may leave the old coast's water line and treatment showing
/// under it until the pen lifts: when its layer's consequences are not lifted ([`lifts`]), or
/// another land layer not drawn with it holds land, whose consequences can lie between the layer's and keep them
/// below in [`split_of`] (said, rule 15; a guess ahead of the split, never short of it).
pub(crate) fn shows_through(map: &Map, own: Option<(fantasymapcraft_doc::LayerId, bool)>) -> bool {
    let Some(layer) = LandLayer::of(map, own) else { return false };
    !lifts(&layer) || map.layer(CoreKind::WorldLand).is_some_and(|c| c.nodes.iter().any(|n| n.objects().iter().any(|o| !layer.objects.contains(o))))
}

/// The items of the land layer strokes paint into, `mine`, in two: what is drawn of the `kept` objects (those locked) below the stroke, so
/// that what a stroke takes away from the others shows them as they will stay; and the layer's. A kept object no other's drawing meets is
/// below alone. One that others meet is in both, or it would lie under what it covers; its coast's ripples are the layer's alone then,
/// as drawn twice they would be darker.
fn kept_apart(mine: &[Item], kept: &BTreeSet<ObjectId>) -> (Vec<Item>, Vec<Item>) {
    if kept.is_empty() {
        return (Vec::new(), mine.to_vec());
    }
    let mut bounds: BTreeMap<ObjectId, Option<GridRect>> = BTreeMap::new();
    drawn_bounds(mine, &mut bounds);
    let (own, others): (Vec<_>, Vec<_>) = bounds.iter().partition(|(id, _)| kept.contains(id));
    let own: Vec<(ObjectId, GridRect)> = own.into_iter().filter_map(|(id, b)| b.map(|b| (*id, b))).collect();
    // One that has no bounds here may lie anywhere.
    let others: Option<Vec<GridRect>> = others.into_iter().map(|(_, b)| *b).collect();
    let apart = others.map_or_else(BTreeSet::new, |others| apart(&own, &others));
    let below = objects_of(mine, &|id, consequence| kept.contains(&id) && (apart.contains(&id) || !consequence));
    (below, objects_of(mine, &|id, _| !apart.contains(&id)))
}

/// The most pairs [`apart`] compares one by one.
const APART_PAIRS: usize = 1 << 14;
/// The squares to a side [`apart`] looks at many pieces by.
const APART_SQUARES: usize = 256;

/// Which of `own` meet none of `others`. Of many pieces it is asked by the squares they lie in, so one in the same square as another
/// is taken to meet it, and each piece costs the same however many there are.
fn apart(own: &[(ObjectId, GridRect)], others: &[GridRect]) -> BTreeSet<ObjectId> {
    let alone = |meets: &dyn Fn(&GridRect) -> bool| own.iter().filter(|(_, b)| !meets(b)).map(|(id, _)| *id).collect();
    if own.len().saturating_mul(others.len()) <= APART_PAIRS {
        return alone(&|b| others.iter().any(|o| o.intersects(b)));
    }
    let Some(all) = own.iter().map(|(_, b)| *b).reduce(GridRect::union) else { return BTreeSet::new() };
    let square = |v: i64, lo: i64, hi: i64| {
        let at = (i128::from(v) - i128::from(lo)) * APART_SQUARES as i128 / (i128::from(hi) - i128::from(lo) + 1);
        usize::try_from(at.clamp(0, APART_SQUARES as i128 - 1)).unwrap_or(0)
    };
    let squares = |b: &GridRect| {
        let across = |v: i64| square(v, all.min().x, all.max().x);
        let down = |v: i64| square(v, all.min().y, all.max().y);
        [across(b.min().x), down(b.min().y), across(b.max().x), down(b.max().y)]
    };
    // How many of the others lie in each square, by where each begins and ends; then how many up to each.
    const W: usize = APART_SQUARES + 1;
    let mut counts = vec![0i64; W * W];
    let mut add = |x: usize, y: usize, by: i64| {
        if let Some(c) = counts.get_mut(y * W + x) {
            *c += by;
        }
    };
    for b in others.iter().filter(|b| b.intersects(&all)) {
        let [x0, y0, x1, y1] = squares(b);
        add(x0, y0, 1);
        add(x1 + 1, y0, -1);
        add(x0, y1 + 1, -1);
        add(x1 + 1, y1 + 1, 1);
    }
    let summed = |cells: &[i64]| {
        let mut out = vec![0i64; W * W];
        for y in 0..W {
            let mut row = 0;
            for x in 0..W {
                row += cells.get(y * W + x).copied().unwrap_or(0);
                let above = if y == 0 { 0 } else { out.get((y - 1) * W + x).copied().unwrap_or(0) };
                if let Some(c) = out.get_mut(y * W + x) {
                    *c = row + above;
                }
            }
        }
        out
    };
    let up_to = summed(&summed(&counts));
    alone(&|b| {
        let [x0, y0, x1, y1] = squares(b);
        let at = |x: Option<usize>, y: Option<usize>| x.zip(y).and_then(|(x, y)| up_to.get(y * W + x)).copied().unwrap_or(0);
        let (x1, y1) = (Some(x1), Some(y1));
        let (x0, y0) = (x0.checked_sub(1), y0.checked_sub(1));
        at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0) > 0
    })
}

/// The bounds of what is drawn of each object in `items`, its coast's lines among it; `None` for one with something that has no bounds here.
fn drawn_bounds(items: &[Item], out: &mut BTreeMap<ObjectId, Option<GridRect>>) {
    fn of(items: &[Item]) -> Option<Vec<GridRect>> {
        let mut all = Vec::new();
        for item in items {
            match item {
                Item::Path { geom, style, .. } => {
                    let by = match style {
                        fantasymapcraft_derive::PathStyle::Stroke { width } => width.0,
                        _ => 0,
                    };
                    let grown = |b: GridRect| {
                        let (lo, hi) = (b.min(), b.max());
                        GridRect::new(
                            GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)),
                            GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)),
                        )
                    };
                    all.extend(geom.rings().map(fantasymapcraft_geom::Ring::bounds).reduce(GridRect::union).map(grown));
                }
                Item::Group { items, .. } => all.extend(of(items)?),
                _ => return None,
            }
        }
        Some(all)
    }
    for item in items {
        match item {
            Item::Group { object: Some(id), items, .. } => {
                let had = out.remove(id);
                let now = of(items).and_then(|b| b.into_iter().chain(had.flatten()).reduce(GridRect::union));
                out.insert(*id, if had == Some(None) { None } else { now });
            }
            Item::Group { object: None, items, .. } => drawn_bounds(items, out),
            _ => {}
        }
    }
}

/// `items` with only the objects' groups `keep` says, by object and whether it is a consequence (a coast's), at any depth.
fn objects_of(items: &[Item], keep: &impl Fn(ObjectId, bool) -> bool) -> Vec<Item> {
    let kept = |item: &Item| match item {
        Item::Group { object: Some(id), consequence, .. } => keep(*id, *consequence).then(|| item.clone()),
        Item::Group { layer, object: None, consequence, opacity, clip, items } => {
            let items = objects_of(items, keep);
            (!items.is_empty()).then_some(Item::Group { layer: *layer, object: None, consequence: *consequence, opacity: *opacity, clip: *clip, items })
        }
        other => Some(other.clone()),
    };
    items.iter().filter_map(kept).collect()
}

/// `area` of the list `built` split at `layer`, without land `out`'s coast groups when given.
fn split_of(
    built: &fantasymapcraft_derive::Built,
    map: &Map,
    area: GridRect,
    [width, height]: [u32; 2],
    layer: &LandLayer,
    out: Option<ObjectId>,
    cancel: &CancelToken,
) -> Result<SplitDrawing, String> {
    let order: Vec<CoreKind> = map.layers().iter().map(|c| c.kind).collect();
    let land_at = order.iter().position(|k| *k == CoreKind::WorldLand);
    let (mut below, mut land, mut above) = (Vec::new(), Vec::new(), Vec::new());
    // Cut to the sheet, or to what a frame that ends the map leaves of it: a wet stroke is masked by the same.
    let (clipped, mut mixed) = (built.content_clip.is_some(), false);
    let culled = cull(built.list.items(), &area);
    let culled = match out {
        Some(id) => without_coast(&culled, id),
        None => culled,
    };
    for item in &culled {
        let at = match item {
            Item::Group { layer, object: None, .. } => order.iter().position(|k| k == layer),
            _ => None,
        };
        match (at, land_at, item) {
            (Some(i), Some(l), Item::Group { layer: kind, object: None, consequence, opacity, clip, items }) if i == l => {
                // The land core group cut around the layer's items: before them below, after them
                // above, each piece with the core group's clip; the layer's own without it.
                let piece = |items: Vec<Item>, clip| Item::Group { layer: *kind, object: None, consequence: *consequence, opacity: *opacity, clip, items };
                // The layer's consequences (water lines, coast treatments, at the bottom of the
                // core group) go with its own items when it is drawn opaque and nothing of
                // another layer lies between (R5 CO1b B2 step 5a-ii): a Sea stroke's wet ink then
                // erases them under the pen and a Land stroke's covers them, so nothing floats.
                // Otherwise (another land layer's between, or the layer translucent, whose lines
                // and land are faded apart) they stay below, as before.
                let cut = |lift: bool| {
                    let kinds: Vec<Belongs> = items.iter().map(|i| belongs(i, &layer.objects, lift)).collect();
                    let first = kinds.iter().position(|b| *b != Belongs::Other);
                    let last = kinds.iter().rposition(|b| *b != Belongs::Other);
                    let mixed = first.zip(last).is_some_and(|(f, l)| kinds[f..=l].iter().any(|b| *b != Belongs::Layer));
                    (first, last, mixed)
                };
                let lifted = cut(lifts(layer));
                let (first, last, cut_mixed) = if lifted.2 { cut(false) } else { lifted };
                let (Some(first), Some(last)) = (first, last) else {
                    below.push(item.clone());
                    continue;
                };
                mixed |= cut_mixed;
                let (before, rest) = items.split_at(first);
                let (mine, after) = rest.split_at(last + 1 - first);
                if !before.is_empty() {
                    below.push(piece(before.to_vec(), *clip));
                }
                let (locked, mine) = kept_apart(mine, &layer.kept);
                if !locked.is_empty() {
                    below.push(piece(locked, *clip));
                }
                if !mine.is_empty() {
                    land.push(piece(mine.into_iter().map(opaque).collect(), None));
                }
                if !after.is_empty() {
                    above.push(piece(after.to_vec(), *clip));
                }
            }
            (Some(i), Some(l), _) if i > l => above.push(item.clone()),
            // Below the land layer, and anything before it in a list with no land layer.
            _ if land.is_empty() && above.is_empty() => below.push(item.clone()),
            _ => above.push(item.clone()),
        }
    }
    let part = |items: Vec<Item>| -> Result<Option<Pixels>, String> {
        if items.is_empty() {
            return Ok(None);
        }
        let list = DisplayList::new(items, built.list.defs().clone(), built.list.view_id(), built.list.lod()).map_err(|e| message(&e.message()))?;
        render(&list, area, width, height, cancel).map(Some)
    };
    // The sheet: its clip filled opaque, at the clip's coverage.
    let sheet = match built.content_clip.and_then(|c| built.list.defs().clip(c)) {
        Some(region) => part(vec![Item::Path {
            geom: Arc::clone(region),
            style: fantasymapcraft_derive::PathStyle::Fill,
            paint: fantasymapcraft_derive::Paint::Solid(fantasymapcraft_pack::Colour([255, 255, 255, 255])),
        }])?,
        None => None,
    };
    Ok(SplitDrawing { below: part(below)?, land: part(land)?, above: part(above)?, sheet, clipped, mixed })
}

pub(super) fn texture(ctx: &egui::Context, name: String, p: &Pixels) -> TextureHandle {
    let size = [usize::try_from(p.width()).unwrap_or(1), usize::try_from(p.height()).unwrap_or(1)];
    let image = egui::ColorImage::from_rgba_premultiplied(size, p.rgba());
    ctx.load_texture(name, image, TextureOptions::LINEAR)
}

/// A tile's drawn parts, each with its part's key ([`gpu::WHOLE`] and the others).
type Parts = Vec<(u32, Pixels)>;

/// Where a tile on screen is drawn: a rectangle in points (an egui texture, scaled), or a pixel of
/// the GPU canvas's target (an atlas tile, texel for texel).
#[derive(Clone, Copy)]
enum Place {
    Screen(Rect),
    Pixel(i32, i32),
}

/// A tile the lane drew, waiting to be uploaded: what it was drawn for and its pieces.
pub(super) struct Ready {
    area: GridRect,
    generation: u64,
    view: ViewId,
    form: Form,
    pieces: Pieces,
}

/// A tile that could not be drawn: at which generation, in which form, and why (said until it is
/// drawn; drawn again at the next generation or form).
pub(super) struct Failed {
    generation: u64,
    form: Form,
    why: String,
}

/// A tile on screen this frame: its key, map area and place, whether a wet stroke lies over it
/// (`split`) and whether its land's coast is drawn out of it there (`out`, the live coast's).
#[derive(Clone, Copy)]
pub(super) struct Want {
    key: TileKey,
    area: Option<GridRect>,
    place: Place,
    split: bool,
    out: bool,
}

/// What one frame of the tiles came to.
#[derive(Default)]
struct Tally {
    /// Tiles on screen not shown as they must be that can still be drawn.
    unfinished: usize,
    /// Tiles on screen not held at all, still to be drawn (one that failed or had no room is shown
    /// empty and said).
    missing: usize,
    /// A tile on screen the memory or the atlas could not take.
    blocked: bool,
    /// Whether one was for want of a texture or a slot, and one for want of memory to make its list in.
    slotless: bool,
    listless: bool,
    /// Whether what had too little memory is asked for again ([`Canvas::look_again`]).
    again: bool,
    notices: BTreeSet<Told>,
    seen: BTreeSet<TileKey>,
}

/// The navigator's picture asked of the lane: of view `key` (the view and the coast treatments'
/// redraw count), `width × height`, from the tiles' list when they cover the map.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct OverviewWant {
    pub key: (ViewId, u64),
    pub width: u32,
    pub height: u32,
    pub covers: bool,
    /// Each layer's picture's size, in pixels, when there is room for them (R5 V3g).
    pub picture: Option<[u32; 2]>,
}

/// What the canvas still has to do before it is drawn, as of the last frame.
#[derive(Clone, Copy, Default)]
pub(super) struct Outstanding {
    /// The generation the last frame of the tiles drew at; `None` when no frame has drawn them
    /// (or the last stopped before them: no grid, a failed device).
    pub drawn_at: Option<u64>,
    /// Tiles on screen not held yet, and held but not current (another generation or form).
    pub missing: usize,
    pub stale: usize,
    /// Tiles on screen that could not be drawn (said), and those the memory or the atlas had no
    /// room for (said): not asked again until something changes, and never counted as drawn.
    pub failed: usize,
    pub roomless: usize,
    /// The last wet strokes were let go after the frame was composited.
    pub let_go: bool,
}

/// The tiles of `visible` that cover some of the map, each with what it covers.
fn areas(visible: &[Want]) -> Vec<(TileKey, GridRect)> {
    visible.iter().filter_map(|w| Some((w.key, w.area?))).collect()
}

impl Canvas {
    /// The memory the tiles and the navigator may hold (the session's cache allowance): the
    /// navigator's image is deducted, and tiles past the new limit are dropped at once, those
    /// used longest ago first, on screen or not (those on screen are drawn again when there is
    /// room).
    pub fn set_allowance(&mut self, bytes: u64) {
        self.fit_roll(bytes);
        self.allowance = bytes;
        self.blocked.retain(|_, (_, least)| least.is_some());
        self.select.set_room(self.index_room());
        if self.overview_bytes() > bytes {
            self.overview = None;
            self.pictures.clear();
        }
        self.trim();
        self.lane.leave(self.beside_tiles(bytes));
    }

    /// What the map takes in the session's memory, which says what a first list may need ([`super::list_room`]).
    pub(crate) fn set_map_bytes(&mut self, bytes: u64) {
        self.map_bytes = bytes;
    }

    /// Asks again for what had too little memory once more is free than for its last try, by all it lacked then
    /// ([`Room::again`]), whatever gave it back: a change of the allowance, a picture uploaded or a cache that shrank. So
    /// nothing is tried twice in the same room. Whether anything is asked for again: the next frame is to see to it.
    fn look_again(&mut self) -> bool {
        if !self.lane.idle() {
            return false;
        }
        let (free, blocked) = (self.free_for_a_list(), self.blocked.len());
        self.blocked.retain(|_, (_, least)| least.is_none_or(|least| least > free));
        let mut again = self.blocked.len() < blocked;
        again |= self.overview_failed.take_if(|(_, why)| matches!(why, NotMade::NoRoom(least) if *least <= free)).is_some();
        // The navigator's picture that is not whole stays, and is said not to be, until another takes its place: no view has
        // the key it is given.
        if let Some((key, _)) = &mut self.overview
            && key.1 != u64::MAX
            && self.overview_short.is_some_and(|least| least <= free)
        {
            key.1 = u64::MAX;
            again = true;
        }
        // What was drawn without some of its objects is all drawn again.
        if self.left_out.take_if(|(at, least)| *at != self.generation || *least <= free).is_some_and(|(at, _)| at == self.generation) {
            self.listed = None;
            self.generation += 1;
            again = true;
        }
        again
    }

    /// The bytes the next batch's lists and tiles may take, beside what the canvas holds and what a closed map's batches do. The
    /// list kept is not counted: another is made only where it does not serve, and it goes first.
    fn free_for_a_list(&self) -> u64 {
        self.allowance.saturating_sub(self.planned().saturating_sub(self.listed_bytes())).saturating_sub(self.lane.closed_bytes())
    }

    /// What the canvas holds of `allowance` beside its tiles and their list, and what a closed map's batches do, is taken from it: what
    /// others are given beside the lists shows here.
    fn beside_tiles(&self, allowance: u64) -> i128 {
        [self.kept_beside(), self.overview_bytes(), self.lane.closed_bytes()].into_iter().fold(i128::from(allowance), |left, bytes| left - i128::from(bytes))
    }

    /// A frame begins: the lists being made take no more than they have until it has ended ([`super::list_room`]).
    pub(crate) fn pin_lists(&mut self) {
        self.lane.pin(true);
    }

    /// The frame has ended, with `allowance` for the caches: what is given out beside the lists since their batch began is taken from
    /// what they may still have.
    pub(crate) fn offer_lists(&mut self, allowance: u64) {
        self.lane.leave(self.beside_tiles(allowance));
        self.lane.pin(false);
    }

    /// What the lists being made take, and the drawings of batches let go that have not ended, counted with what the canvas holds
    /// ([`Canvas::bytes`]).
    pub(crate) fn making_bytes(&self) -> u64 {
        self.lane.making()
    }

    /// What the tiles under way will hold (tests).
    pub(crate) fn tiles_under_way(&self) -> u64 {
        self.lane.reserved()
    }

    /// The most the hit index may hold: what leaves the navigator's picture and one tile their room,
    /// since [`Canvas::trim`] never lets the index go (#804). Past it, selecting by pointer pauses,
    /// said ([`super::select`]), and the map is still drawn.
    pub(super) fn index_room(&self) -> u64 {
        // What a build under way reserved is its index's: the allowance leaves it out.
        self.allowance.saturating_sub(self.overview_needs).saturating_sub(TILE_BYTES).saturating_add(self.select.building_bytes())
    }

    /// Whether the tiles kept and `more` slots fit: in the atlas's slots on the GPU path (a split
    /// tile takes a slot per part); as textures beside the navigator's image within the allowance
    /// and the cap on the CPU path (a texture a tile; a tile waiting to be swapped in holds one
    /// too).
    fn fits(&self, more: usize) -> bool {
        self.fits_past(more, 0)
    }

    /// [`Canvas::fits`], `past` bytes of what is beside the tiles not counted.
    fn fits_past(&self, more: usize, past: u64) -> bool {
        if self.route.is_gpu() {
            return self.slots_used().saturating_add(more) <= self.gpu.as_ref().map_or(0, GpuCanvas::slots);
        }
        let tiles = self.tiles.len().saturating_add(self.staged.len()).saturating_add(more);
        let bytes = u64::try_from(tiles).unwrap_or(u64::MAX).saturating_mul(TILE_BYTES).saturating_add(self.overview_bytes());
        let beside = self.beside().saturating_add(self.lane.reserved()).saturating_sub(past);
        tiles <= MAX_TILES && bytes <= self.allowance.saturating_sub(beside)
    }

    /// The bytes of the one tile in hand (drawn and not uploaded, or under way) when it is the
    /// only one: [`Canvas::ask`] asks one tile past the room left, so that the canvas still draws
    /// when a tile does not fit until older ones go (it is uploaded in their place, or left
    /// without room and said). 0 when more than one is in hand.
    fn lone_in_hand(&self) -> u64 {
        let under_way = self.lane.running.as_ref().map_or(0, |r| r.tiles().count());
        if self.ready.len() + under_way != 1 {
            return 0;
        }
        self.ready.values().map(|r| r.pieces.bytes()).fold(self.lane.reserved(), u64::saturating_add)
    }

    /// What the canvas's other caches hold beside the tiles: the Biome brush's strokes, the hit index, the ghosts (the placement
    /// ghost and a changed symbol too), the object nodes' payload extents, the list kept, the reference picture, the coast treatments, the
    /// live coast and the tiles drawn waiting to be uploaded.
    fn beside(&self) -> u64 {
        let listed = self.listed.as_ref().map_or(0, |l| l.bytes());
        self.kept_beside().saturating_add(listed).saturating_add(self.ready_bytes())
    }

    /// What [`Canvas::beside`] counts that [`Canvas::trim`] cannot let go: all but the list kept
    /// and the tiles drawn waiting to be uploaded.
    pub(super) fn kept_beside(&self) -> u64 {
        self.select
            .bytes()
            .saturating_add(self.ghosts.bytes())
            .saturating_add(self.place_ghost.bytes())
            .saturating_add(self.changed.bytes())
            .saturating_add(self.lift.as_ref().map_or(0, super::lift::Lift::bytes))
            .saturating_add(self.spray_ghosts.bytes())
            .saturating_add(self.nodes.bytes())
            .saturating_add(self.reference.bytes())
            .saturating_add(self.coasts.bytes())
            .saturating_add(self.edges.bytes())
            .saturating_add(self.live.bytes())
            .saturating_add(self.roll.bytes())
            .saturating_add(self.sweeps_bytes())
    }

    /// What the canvas holds ([`Canvas::bytes`]) and what the lane's tiles under way will hold
    /// when handed back, reserved within the allowance when their batch starts
    /// ([`lane::Lane::reserved`]): what the room left is measured against.
    fn planned(&self) -> u64 {
        self.bytes().saturating_add(self.lane.reserved())
    }

    /// What the tiles drawn and not yet uploaded hold, the navigator's picture too.
    fn ready_bytes(&self) -> u64 {
        let overview = self.overview_ready.as_ref().map_or(0, |(_, p)| p.bytes());
        self.ready.values().map(|r| r.pieces.bytes()).fold(overview, u64::saturating_add)
    }

    /// The atlas slots the tiles kept take (shown and waiting to be swapped in), and the live
    /// coast's ([`super::live`]).
    pub(crate) fn slots_used(&self) -> usize {
        let slots = |t: &Tile| if let Held::Atlas(split) = t.held { gpu::parts_of(split).len() } else { 0 };
        self.tiles.values().chain(self.staged.values()).map(slots).sum::<usize>() + self.live.slots()
    }

    /// Frees `tile`'s atlas slots (tile `key`, gone from the canvas).
    fn free(&mut self, key: TileKey, tile: &Tile) {
        if let (Held::Atlas(split), Grid::Quanta(q), Some(g)) = (&tile.held, key.grid, self.gpu.as_mut()) {
            for part in gpu::parts_of(*split) {
                if let Some(k) = gpu::atlas_key(q, part, key.x, key.y, tile.bank) {
                    g.remove(k);
                }
            }
        }
    }

    /// Drops tile `key` shown, freeing its atlas slots.
    pub(super) fn forget(&mut self, key: TileKey) {
        if let Some(t) = self.tiles.remove(&key) {
            self.free(key, &t);
        }
    }

    /// Drops tile `key` waiting to be swapped in, freeing its atlas slots.
    pub(super) fn unstage(&mut self, key: TileKey) {
        if let Some(t) = self.staged.remove(&key) {
            self.free(key, &t);
        }
    }

    /// Drops every tile (the path changed, or the faces): what the lane draws now is stale.
    pub(super) fn forget_all(&mut self) {
        let keys: Vec<TileKey> = self.tiles.keys().copied().collect();
        for k in keys {
            self.forget(k);
        }
        let keys: Vec<TileKey> = self.staged.keys().copied().collect();
        for k in keys {
            self.unstage(k);
        }
        self.ready.clear();
        self.failed.clear();
        self.unsplit.clear();
        self.listed = None;
        self.overview_ready = None;
        self.overview_failed = None;
        self.generation += 1;
        self.lane.cancel_all();
        self.live_reset();
    }

    /// Drops what the canvas holds until it fits (after the allowance fell, or the navigator's
    /// image took its share): the list, the drawings under way, the tiles drawn and not uploaded,
    /// then tiles, used longest ago first, on screen or not.
    pub(super) fn trim(&mut self) {
        // The list the tiles are drawn from goes first: it is built again when a tile needs it. On
        // the GPU path the tiles' bound is the atlas's slots, but the list is still a cache the
        // allowance holds. Then the drawings under way (their batch cancelled, what it hands back
        // dropped), then the tiles drawn and not uploaded: all drawn again when there is room. A
        // lone tile in hand stays, as [`Canvas::ask`] would ask it again
        // ([`Canvas::lone_in_hand`]); the navigator's picture keeps to its own share.
        let over = |c: &Canvas| {
            let lone = c.lone_in_hand();
            !c.fits_past(0, lone) || c.planned().saturating_sub(lone) > c.allowance
        };
        if over(self) {
            self.listed = None;
        }
        if over(self) && self.lone_in_hand() == 0 && self.lane.reserved() > 0 {
            self.lane.cancel_all();
        }
        if over(self) && self.lone_in_hand() == 0 && !self.ready.is_empty() {
            self.uploads.dropped += self.ready.len() as u64;
            self.ready.clear();
        }
        while !self.fits_past(0, self.lone_in_hand()) {
            let oldest = self.tiles.iter().chain(self.staged.iter()).min_by_key(|(_, t)| t.used).map(|(k, _)| *k);
            let Some(oldest) = oldest else { break };
            self.unstage(oldest);
            self.forget(oldest);
        }
    }

    /// The bytes of the navigator's overview image, as the allowance counts it (0 with none).
    pub(super) fn overview_bytes(&self) -> u64 {
        let bytes = |t: &TextureHandle| {
            let [w, h] = t.size();
            u64::try_from(w * h * 4).unwrap_or(u64::MAX)
        };
        let pictures = self.pictures.values().map(|(t, _)| bytes(t)).fold(0, u64::saturating_add);
        self.overview.as_ref().map_or(0, |(_, t)| bytes(t)).saturating_add(pictures)
    }

    /// What the egui textures (tiles, the navigator and the ghosts), the hit index and the tiles
    /// drawn waiting to be uploaded hold, in bytes, for the session's memory ledger's caches (the
    /// tiles under way are reserved within the allowance, not held: [`Canvas::planned`]); atlas
    /// tiles are in [`Canvas::surface_bytes`].
    pub fn bytes(&self) -> u64 {
        let textures = self.tiles.values().chain(self.staged.values()).filter(|t| matches!(t.held, Held::Texture(_))).count();
        u64::try_from(textures).unwrap_or(u64::MAX).saturating_mul(TILE_BYTES).saturating_add(self.overview_bytes()).saturating_add(self.beside())
    }

    /// How many tiles are kept.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// Makes room for `more` slots (one texture on the CPU path), counting what the tiles and the
    /// navigator hold now: drops the tile used longest ago that is not on screen this frame (shown
    /// or waiting to be swapped in), then (on the CPU path, where it shares the allowance with the
    /// textures) the list kept for the tiles, which never keeps a tile on screen out. Whether there
    /// is room.
    fn make_room(&mut self, more: usize) -> bool {
        while !self.fits(more) {
            let frame = self.frame;
            let oldest = self.tiles.iter().chain(self.staged.iter()).filter(|(_, t)| t.used < frame).min_by_key(|(_, t)| t.used).map(|(k, _)| *k);
            match oldest {
                Some(oldest) => {
                    self.unstage(oldest);
                    self.forget(oldest);
                }
                None if !self.route.is_gpu() && self.listed.is_some() => self.listed = None,
                None => return false,
            }
        }
        true
    }

    /// The area the tiles on screen cover, and what the textures of those not held yet will take
    /// (nothing on the GPU path, whose atlas is counted apart): what keeping a list must leave.
    pub(super) fn tiles_on_screen(&self, ui: &Ui, rect: Rect, map: &Map, extent: [f64; 4]) -> (Option<GridRect>, u64) {
        let visible =
            if self.route.is_gpu() { self.grid.map(|g| self.gpu_tiles(g, map.meta().extent)).unwrap_or_default() } else { self.cpu_tiles(ui, rect, extent) };
        let covered = visible.iter().filter_map(|(_, a, _)| *a).reduce(GridRect::union);
        let unheld = visible.iter().filter(|(k, a, _)| a.is_some() && !self.tiles.contains_key(k)).count();
        (covered, self.texture_bytes(unheld))
    }

    /// What `n` tiles' textures take: nothing on the GPU path.
    fn texture_bytes(&self, n: usize) -> u64 {
        if self.route.is_gpu() { 0 } else { u64::try_from(n).unwrap_or(u64::MAX).saturating_mul(TILE_BYTES) }
    }

    /// The tile level for this zoom: 2^level pixels per map unit, at or above the view's.
    fn level(&self, pixels_per_point: f32) -> i32 {
        let want = self.shown_scale * f64::from(pixels_per_point);
        let (mut level, mut px) = (0i32, 1.0f64);
        while px < want && level < 18 {
            px *= 2.0;
            level += 1;
        }
        while px / 2.0 >= want && level > -12 {
            px /= 2.0;
            level -= 1;
        }
        level
    }

    /// What the canvas draws of `map` this frame, on `rect`: whole tiles, those that meet the page where that is in view, so up to a tile's
    /// width beside it. With the map on paper only what lies on the paper is seen there, of what is drawn.
    pub(super) fn reach(&self, ui: &Ui, rect: Rect, map: &Map, extent: [f64; 4]) -> Reach {
        let (all, tile) = self.tiled(map.meta().extent);
        Reach { seen: self.tiles_on_screen(ui, rect, map, extent).0, all, tile }
    }

    /// The tiles of `page` at this zoom, together, and the side of one, in quanta.
    fn tiled(&self, page: GridRect) -> (GridRect, i64) {
        let side = match self.grid.filter(|_| self.route.is_gpu()) {
            Some(grid) => gpu::SIDE.saturating_mul(i64::from(grid.q)),
            None => {
                let side = f64::from(TILE) / 2f64.powi_exact(self.level(self.pixels_per_point as f32));
                ((side * fantasymapcraft_base::QUANTA_PER_MU as f64).round() as i64).max(1)
            }
        };
        let out = |v: i64, up: bool| (v.div_euclid(side) + i64::from(up && v.rem_euclid(side) != 0)).saturating_mul(side);
        let (lo, hi) = (page.min(), page.max());
        (GridRect::new(GridPoint::new(out(lo.x, false), out(lo.y, false)), GridPoint::new(out(hi.x, true), out(hi.y, true))), side)
    }

    /// The tiles on screen on the CPU path: their keys, map areas and screen rectangles.
    fn cpu_tiles(&self, ui: &Ui, rect: Rect, extent: [f64; 4]) -> Vec<(TileKey, Option<GridRect>, Place)> {
        let level = self.level(ui.ctx().pixels_per_point());
        let side = f64::from(TILE) / 2f64.powi_exact(level);
        let tl = self.to_map(rect, rect.min);
        let br = self.to_map(rect, rect.max);
        let (x0, y0) = (tl[0].max(extent[0]), tl[1].max(extent[1]));
        let (x1, y1) = (br[0].min(extent[2]), br[1].min(extent[3]));
        if x0 >= x1 || y0 >= y1 {
            return Vec::new();
        }
        let range = |a: f64, b: f64| ((a / side).floor() as i64)..=((b / side).ceil() as i64 - 1);
        let mut out = Vec::new();
        for ty in range(y0, y1) {
            for tx in range(x0, x1) {
                let area = [tx as f64 * side, ty as f64 * side, (tx + 1) as f64 * side, (ty + 1) as f64 * side];
                let r = Rect::from_min_max(self.to_screen(rect, [area[0], area[1]]), self.to_screen(rect, [area[2], area[3]]));
                out.push((TileKey { grid: Grid::Level(level), x: tx, y: ty }, grid_rect(area), Place::Screen(r)));
            }
        }
        out
    }

    /// The tiles on screen on the GPU path: [`TILE`]-pixel squares of the pixel grid that meet both
    /// the target and the map's extent, their areas in exact quanta and their pixels in the target.
    fn gpu_tiles(&self, grid: PixelGrid, extent: GridRect) -> Vec<(TileKey, Option<GridRect>, Place)> {
        let q = i64::from(grid.q);
        let [w, h] = self.px.map(i64::from);
        let (e0, e1) = (extent.min(), extent.max());
        let zx = (grid.offset[0].max(e0.x.div_euclid(q)), (grid.offset[0] + w).min(-(-e1.x).div_euclid(q)));
        let zy = (grid.offset[1].max(e0.y.div_euclid(q)), (grid.offset[1] + h).min(-(-e1.y).div_euclid(q)));
        if zx.0 >= zx.1 || zy.0 >= zy.1 {
            return Vec::new();
        }
        let side = gpu::SIDE;
        let mut out = Vec::new();
        for ty in zy.0.div_euclid(side)..=(zy.1 - 1).div_euclid(side) {
            for tx in zx.0.div_euclid(side)..=(zx.1 - 1).div_euclid(side) {
                let corner = |c: i64| c.checked_mul(side)?.checked_mul(q);
                let area = (|| Some(GridRect::new(GridPoint::new(corner(tx)?, corner(ty)?), GridPoint::new(corner(tx + 1)?, corner(ty + 1)?))))();
                let (Ok(x), Ok(y)) = (i32::try_from(tx * side - grid.offset[0]), i32::try_from(ty * side - grid.offset[1])) else { continue };
                out.push((TileKey { grid: Grid::Quanta(grid.q), x: tx, y: ty }, area, Place::Pixel(x, y)));
            }
        }
        out
    }

    /// The form tile `w` is asked of the lane in: split where a stroke lies over it (and its land's
    /// coast drawn out there, the live coast's), unless the atlas had no room to split it in this
    /// generation, which keeps it whole.
    fn asked(&self, w: &Want) -> Form {
        let kept_whole = self.unsplit.get(&w.key) == Some(&self.generation);
        if w.split && !kept_whole { Form { split: true, out: w.out } } else { Form::WHOLE }
    }

    /// Whether `t` (shown or waiting to be swapped in) is what tile `w` must show: of the current
    /// generation, in the form asked (a tile split, or kept whole for want of room, where a stroke
    /// lies over it; whole elsewhere; drawn out only where the live coast draws). A cell drawn out
    /// keeps its tile of an older view beneath the stroke until the live coast has handed off
    /// (`live_holds`): the wet stroke goes on erasing or covering the sets beneath there.
    fn current(&self, t: &Tile, w: &Want, live_holds: bool) -> bool {
        match t.held {
            Held::Texture(_) => t.generation == self.generation,
            Held::Atlas(s) => {
                let is_split = s.is_some();
                let is_out = s.is_some_and(|s| s.out);
                let kept_whole = self.unsplit.get(&w.key) == Some(&self.generation);
                (w.out && is_out && live_holds)
                    || (t.generation == self.generation && (w.split == is_split || (w.split && kept_whole && !is_split)) && is_out == (w.out && is_split))
            }
        }
    }

    /// Whether tile `w` fails in the form asked at this generation (shown empty and said, not
    /// drawn again until either changes).
    fn failed_now(&self, w: &Want) -> bool {
        self.failed.get(&w.key).is_some_and(|f| f.generation == self.generation && f.form == self.asked(w))
    }

    /// One frame of the tiles on either path (#328 plan §2.4): what the lane handed back taken
    /// (what a change has left behind dropped), at most [`UPLOAD_PARTS`] parts uploaded, visible
    /// tiles first in `visible`'s order (the rest wait for the next frames), the tiles a change
    /// touches swapped in together, and the tiles still wanted asked of the lane. Nothing is drawn
    /// here.
    fn tile_frame(
        &mut self,
        ctx: &egui::Context,
        scene: Scene<'_>,
        visible: &[Want],
        live_holds: bool,
        layer: Option<&LandLayer>,
        out: Option<ObjectId>,
    ) -> Tally {
        let _part = within(self.parts.as_ref(), FramePart::Tiles);
        let covered = visible.iter().filter_map(|w| w.area).reduce(GridRect::union);
        let unheld = visible.iter().filter(|w| w.area.is_some() && !self.tiles.contains_key(&w.key)).count();
        self.take_lane(scene, self.texture_bytes(unheld));
        let frame = self.frame;
        for w in visible {
            for t in [self.tiles.get_mut(&w.key), self.staged.get_mut(&w.key)].into_iter().flatten() {
                t.used = frame;
            }
        }
        let mut tally = Tally::default();
        // A tile the memory or the atlas had no room for is asked again once the tiles on screen,
        // the generation or the allowance change, or the atlas has a slot free.
        let keys: Vec<TileKey> = visible.iter().map(|w| w.key).collect();
        if keys != self.on_screen {
            self.blocked.clear();
            self.on_screen = keys;
        }
        let generation = self.generation;
        self.blocked.retain(|_, (g, _)| *g == generation);
        if self.route.is_gpu() && !self.blocked.is_empty() && self.fits(1) {
            self.blocked.retain(|_, (_, least)| least.is_some());
        }
        self.reserve_swap(visible, live_holds);
        // Uploads, visible tiles first, within the cap.
        let mut parts = 0usize;
        for w in visible {
            let Some(split) = self.ready.get(&w.key).map(|r| r.pieces.split) else { continue };
            if split.is_some() && !self.split_leaves_room(w, split, visible) {
                self.unsplit.insert(w.key, self.generation);
            }
            let Some(r) = self.ready.get(&w.key) else { continue };
            if r.form != self.asked(w) {
                // Drawn for a form no longer wanted (a stroke came or dried meanwhile).
                self.ready.remove(&w.key);
                self.uploads.dropped += 1;
                continue;
            }
            let n = r.pieces.parts.len().max(1);
            if parts + n > UPLOAD_PARTS {
                break;
            }
            let Some(r) = self.ready.remove(&w.key) else { continue };
            parts += n;
            let part = within(self.parts.as_ref(), FramePart::Uploads);
            let uploaded = self.upload(ctx, w.key, r);
            drop(part);
            match uploaded {
                Ok(None) => {}
                Ok(Some(r)) => {
                    // No room: a split tile is drawn whole instead (the frame is simplified for
                    // it); a whole one is left empty and said, and asked again once something
                    // changes.
                    drop(r);
                    if w.split && self.unsplit.get(&w.key) != Some(&self.generation) {
                        self.unsplit.insert(w.key, self.generation);
                    } else {
                        self.blocked.insert(w.key, (self.generation, None));
                    }
                }
                Err(why) => {
                    self.failed.insert(w.key, Failed { generation: self.generation, form: self.asked(w), why });
                }
            }
        }
        self.swap(visible, live_holds);
        for w in visible {
            let shown = self.tiles.get(&w.key).is_some_and(|t| self.current(t, w, live_holds));
            let roomless = self.blocked.contains_key(&w.key);
            tally.blocked |= roomless;
            tally.slotless |= matches!(self.blocked.get(&w.key), Some((_, None)));
            tally.listless |= matches!(self.blocked.get(&w.key), Some((_, Some(_))));
            if !shown && !self.failed_now(w) && !roomless && w.area.is_some() {
                tally.unfinished += 1;
            }
            if w.area.is_some() && !self.tiles.contains_key(&w.key) && !self.failed.contains_key(&w.key) && !roomless {
                tally.missing += 1;
            }
            tally.seen.insert(w.key);
            if let Some(f) = self.failed.get(&w.key) {
                tally.notices.insert(f.why.clone().into());
            }
            if let Some(t) = self.tiles.get(&w.key) {
                tally.notices.extend(t.notices.iter().cloned());
            }
        }
        // Only tiles on screen are retried, so only theirs are kept; a tile drawn for a place now
        // off screen is dropped (drawn again if it comes back).
        if let Some(why) = self.overview_failure() {
            tally.notices.insert(why.into());
        }
        if self.overview.is_some() && self.overview_short.is_some() {
            tally.notices.insert(tr("The navigator's picture is not whole: too little memory is left to draw all of it.").to_owned().into());
        }
        self.failed.retain(|k, _| tally.seen.contains(k));
        let before = self.ready.len();
        self.ready.retain(|k, _| tally.seen.contains(k));
        self.uploads.dropped += (before - self.ready.len()) as u64;
        let waiting = visible.iter().filter(|w| self.ready.contains_key(&w.key)).count();
        self.count_uploads(parts, waiting);
        tally.again = self.look_again();
        self.ask(scene, visible, covered, layer, out, live_holds);
        // What is still to draw on screen; a tile that failed or had no room is not asked again
        // until something changes, but it is never drawn (#531, review of #328 PR 2).
        let on = |w: &&Want| w.area.is_some();
        let failed = visible.iter().filter(on).filter(|w| self.failed_now(w)).count();
        let roomless = visible.iter().filter(on).filter(|w| !self.failed_now(w) && self.blocked.contains_key(&w.key)).count();
        let waiting = |w: &Want| self.failed_now(w) || self.blocked.contains_key(&w.key);
        let stale = visible.iter().filter(on).filter(|w| !waiting(w) && self.tiles.get(&w.key).is_some_and(|t| !self.current(t, w, live_holds))).count();
        let missing = visible.iter().filter(on).filter(|w| !waiting(w) && !self.tiles.contains_key(&w.key)).count();
        self.outstanding = Outstanding { drawn_at: Some(self.generation), missing, stale, failed, roomless, let_go: false };
        self.shown_generations = visible.iter().filter_map(|w| self.tiles.get(&w.key).map(|t| t.generation)).collect::<BTreeSet<u64>>().into_iter().collect();
        tally
    }

    /// What the canvas's lists are given now: its coast treatments and its lands' edges.
    pub(super) fn given(&self) -> Given {
        Given { coasts: self.coasts.given().clone(), lands: self.edges.lands() }
    }

    /// The navigator's redraw count: the coast treatments' and the edges' counts, added (each
    /// only grows, so the sum changes whenever either does).
    pub(super) fn redraws(&self) -> u64 {
        self.coasts.generation().wrapping_add(self.edges.generation())
    }

    /// Edges kept or let go change `touched` (#328 PR 4a): the tiles that meet it, shown, waiting
    /// to be swapped in, drawn or failed, are left at the generation before and drawn again (the
    /// ready and staged ones dropped, the shown ones kept until the change is swapped in whole);
    /// the others are of the new one, so they stay.
    pub(super) fn lands_arrived(&mut self, touched: &[GridRect]) {
        self.invalidate_touched(touched, false);
    }

    /// Sets the objects left out of the canvas's tile lists (#676), each with its stored map-space
    /// bounds (when known). Unchanged, this does nothing (no tile is drawn again while a held value
    /// changes); when the set changes, only the tiles touching the objects added or removed are
    /// drawn again (or all tiles if any changed object's bounds are unknown). Past
    /// `derive::MAX_LEAVE_OUT` objects, nothing is left out.
    pub(crate) fn set_leave_out(&mut self, items: impl IntoIterator<Item = (ObjectId, Option<GridRect>)>) {
        let mut ids = Vec::new();
        let mut bounds = BTreeMap::new();
        for (id, rect) in items {
            ids.push(id);
            if let Some(r) = rect {
                bounds.insert(id, r);
            }
        }
        let next = match LeaveOut::of_objects(ids) {
            Ok(l) => l,
            Err(_) => {
                bounds.clear();
                LeaveOut::NOTHING
            }
        };
        if next == self.leave_out {
            for (id, r) in bounds {
                self.leave_out_bounds.insert(id, r);
            }
            return;
        }
        let mut touched = Vec::new();
        let mut all = false;
        for &id in next.objects() {
            if !self.leave_out.contains(id) {
                match bounds.get(&id).or_else(|| self.leave_out_bounds.get(&id)) {
                    Some(&r) => touched.push(r),
                    None => all = true,
                }
            }
        }
        for &id in self.leave_out.objects() {
            if !next.contains(id) {
                match self.leave_out_bounds.get(&id).or_else(|| bounds.get(&id)) {
                    Some(&r) => touched.push(r),
                    None => all = true,
                }
            }
        }
        self.leave_out = next;
        self.leave_out_bounds = bounds;
        if all {
            self.generation += 1;
        } else if !touched.is_empty() {
            self.invalidate_touched(&touched, true);
        }
    }

    /// Steps back the layers but `dim`'s active one (R5 V3h), or none: when that changes, every
    /// tile is drawn again (those shown kept until then), the navigator's picture not.
    pub(crate) fn set_dim(&mut self, dim: Option<Dim>) {
        if dim != self.dim {
            self.dim = dim;
            self.generation += 1;
        }
    }

    /// Bumps the tiles' generation so only the tiles meeting `touched` (grown by a 1-pixel pad
    /// when `pad` is set, for anti-aliased edges on tile seams) are drawn again; every other tile
    /// of the generation before stays current.
    fn invalidate_touched(&mut self, touched: &[GridRect], pad: bool) {
        let (old, new) = (self.generation, self.generation + 1);
        self.generation = new;
        let stays = |k: &TileKey| {
            key_area(*k).is_some_and(|a| {
                let area = if pad {
                    let px = ((a.max().x - a.min().x) / i64::from(TILE)).max(1);
                    let (lo, hi) = (a.min(), a.max());
                    GridRect::new(
                        GridPoint::new(lo.x.saturating_sub(px), lo.y.saturating_sub(px)),
                        GridPoint::new(hi.x.saturating_add(px), hi.y.saturating_add(px)),
                    )
                } else {
                    a
                };
                !touched.iter().any(|t| t.intersects(&area))
            })
        };
        for (k, t) in self.tiles.iter_mut().chain(self.staged.iter_mut()) {
            if t.generation == old && stays(k) {
                t.generation = new;
            }
        }
        for (k, r) in &mut self.ready {
            if r.generation == old && stays(k) {
                r.generation = new;
            }
        }
        for (k, f) in &mut self.failed {
            if f.generation == old && stays(k) {
                f.generation = new;
            }
        }
        for (k, g) in self.unsplit.iter_mut().chain(self.blocked.iter_mut().map(|(k, (g, _))| (k, g))) {
            if *g == old && stays(k) {
                *g = new;
            }
        }
    }

    /// Takes what the lane handed back: a list (kept for later batches when it fits beside what
    /// the canvas holds and `reserve` bytes more), tiles of the current generation (others are
    /// dropped: a change left them behind), and the navigator's picture of the view drawn.
    pub(super) fn take_lane(&mut self, scene: Scene<'_>, reserve: u64) {
        let (coasts, lands) = (self.coasts.generation(), self.edges.generation());
        let Taken { done, dropped } = self.lane.take();
        self.uploads.dropped += dropped;
        // A list is kept only after the tiles handed back with it are counted: their reservation
        // was let go when they arrived, and the list must not take that room (review of #328
        // PR 2). The navigator's picture, which replaces the one shown within its own share, is
        // taken after.
        let (mut lists, mut overviews) = (Vec::new(), Vec::new());
        for done in done {
            match done {
                Done::Listed(l) => lists.push(l),
                Done::Tile { key, area, generation, view, form, drawn } => {
                    if generation != self.generation {
                        self.uploads.dropped += 1;
                        continue;
                    }
                    match drawn {
                        Ok(pieces) => {
                            self.failed.remove(&key);
                            if self.ready.insert(key, Ready { area, generation, view, form, pieces }).is_some() {
                                self.uploads.dropped += 1;
                            }
                        }
                        Err(NotMade::NoRoom(least)) => {
                            self.blocked.insert(key, (generation, Some(least)));
                        }
                        Err(NotMade::Said(why)) => {
                            self.failed.insert(key, Failed { generation, form, why });
                        }
                    }
                }
                Done::Overview { view, redraws: drawn_at, drawn } => overviews.push((view, drawn_at, drawn)),
            }
        }
        // A change since: what waits is dropped.
        let generation = self.generation;
        let before = self.ready.len();
        self.ready.retain(|_, r| r.generation == generation);
        self.uploads.dropped += (before - self.ready.len()) as u64;
        for l in lists {
            if l.needed > 0 {
                self.list_need = Some((l.needed, self.map_bytes));
            }
            if let Some(least) = l.short.filter(|_| l.view == scene.view) {
                self.left_out = Some((self.generation, least));
            }
            if l.view == scene.view && l.coasts == coasts && l.lands == lands && l.leave == self.leave_out && l.dim == self.dim {
                self.keep_listed(Some(l), reserve);
            }
        }
        for (view, drawn_at, drawn) in overviews {
            if (view, drawn_at) == (scene.view, self.redraws()) {
                match drawn {
                    Ok(p) => self.overview_ready = Some(((view, drawn_at), p)),
                    // Not asked again for this view: the navigator keeps its old picture, and the
                    // failure is said and final ([`Canvas::overview_failure`]).
                    Err(why) => self.overview_failed = Some(((view, drawn_at), why)),
                }
            }
        }
        let behind: Vec<TileKey> = self.staged.iter().filter(|(_, t)| t.generation != generation).map(|(k, _)| *k).collect();
        for k in behind {
            self.unstage(k);
        }
    }

    /// Whether the atlas holds tile `w` split as `split` and still has a slot for every other tile on screen that is not
    /// held: a tile split takes none of them its place, or they would be empty while the stroke is wet.
    fn split_leaves_room(&mut self, w: &Want, split: Option<gpu::Split>, visible: &[Want]) -> bool {
        let slots = |t: &Tile| if let Held::Atlas(s) = t.held { gpu::parts_of(s).len() } else { 1 };
        // What goes to make way: this tile as shown and as waiting, and the tiles shown whose replacements wait.
        let going = self.tiles.iter().filter(|(k, _)| **k == w.key || self.staged.contains_key(k)).map(|(_, t)| slots(t)).sum::<usize>()
            + self.staged.get(&w.key).map_or(0, slots);
        let held = |k: &TileKey| self.tiles.contains_key(k) || self.staged.contains_key(k);
        let others = visible.iter().filter(|o| o.key != w.key && o.area.is_some() && !held(&o.key) && !self.failed_now(o)).count();
        self.make_room((gpu::parts_of(split).len() + others).saturating_sub(going))
    }

    /// Uploads tile `key` drawn (`r`), to be swapped in with the rest of its change
    /// ([`Canvas::swap`]): beside the tile shown, if any, in the room [`Canvas::reserve_swap`]
    /// found. Where there is none beside it after all (the allowance fell meanwhile), the change
    /// is drawn without the old picture ([`Canvas::squeeze`]) and this one goes in its tile's
    /// place. `r` back when there is no room at all.
    fn upload(&mut self, ctx: &egui::Context, key: TileKey, r: Ready) -> Result<Option<Ready>, String> {
        self.unstage(key);
        let n = if self.route.is_gpu() { gpu::parts_of(r.pieces.split).len() } else { 1 };
        let bank = self.tiles.get(&key).map_or(0, |t| 1 - t.bank);
        let mut staged = true;
        if !self.make_room(n) {
            let behind: Vec<TileKey> = self.tiles.iter().filter(|(_, t)| t.generation != self.generation).map(|(k, _)| *k).collect();
            self.squeeze(&behind);
            // The old tile's slots count as free.
            let old = self.tiles.get(&key).map_or(0, |t| if let Held::Atlas(s) = t.held { gpu::parts_of(s).len() } else { 1 });
            if !self.make_room(n.saturating_sub(old)) {
                return Ok(Some(r));
            }
            self.forget(key);
            staged = false;
        }
        let held = match key.grid {
            Grid::Level(level) => {
                let Some((_, pixels)) = r.pieces.parts.first() else { return Err(tr("The tile was drawn without pixels.").to_owned()) };
                Held::Texture(texture(ctx, format!("tile {level} {} {} {bank}", key.x, key.y), pixels))
            }
            Grid::Quanta(q) => {
                let g = self.gpu.as_mut().ok_or_else(|| tr("The graphics canvas is gone.").to_owned())?;
                for (part, pixels) in &r.pieces.parts {
                    let k = gpu::atlas_key(q, *part, key.x, key.y, bank)
                        .ok_or_else(|| tr("The tile is too far from the map's origin for the graphics canvas.").to_owned())?;
                    g.upload(k, pixels)?;
                }
                Held::Atlas(r.pieces.split)
            }
        };
        let copy = match (&held, self.copies, r.pieces.parts.into_iter().next()) {
            (Held::Texture(_), true, Some((_, pixels))) => Some((r.area, pixels)),
            _ => None,
        };
        let tile = Tile { view: r.view, generation: r.generation, bank, held, used: self.frame, notices: r.pieces.notices, copy };
        if staged {
            self.staged.insert(key, tile);
        } else {
            self.tiles.insert(key, tile);
        }
        Ok(None)
    }

    /// The room the tiles a change touches need to be swapped in together (#328 plan §2.4): while
    /// a tile on screen shows an older generation, every tile on screen still to come (drawn or
    /// not) needs a slot beside those shown. It is made now, from tiles off screen, before any
    /// replacement is uploaded; where the memory or the atlas cannot hold both pictures, the
    /// change is drawn without the old one ([`Canvas::squeeze`]).
    fn reserve_swap(&mut self, visible: &[Want], live_holds: bool) {
        let behind: Vec<TileKey> = visible
            .iter()
            .filter(|w| w.area.is_some() && self.tiles.get(&w.key).is_some_and(|t| t.generation != self.generation && !self.current(t, w, live_holds)))
            .map(|w| w.key)
            .collect();
        if behind.is_empty() {
            return;
        }
        let gpu = self.route.is_gpu();
        let need: usize = visible
            .iter()
            .filter(|w| {
                w.area.is_some()
                    && !self.tiles.get(&w.key).is_some_and(|t| self.current(t, w, live_holds))
                    && !self.staged.get(&w.key).is_some_and(|t| self.current(t, w, live_holds))
                    && !self.failed_now(w)
                    && !self.blocked.contains_key(&w.key)
            })
            .map(|w| {
                // On the CPU path a tile drawn or being drawn is counted already (beside the
                // tiles, in the bytes it holds); in the atlas it takes its slots when uploaded.
                let in_hand = self.ready.contains_key(&w.key) || self.lane.running.as_ref().is_some_and(|r| r.tiles().any(|k| *k == w.key));
                match (gpu, in_hand) {
                    (false, true) => 0,
                    (false, false) => 1,
                    (true, _) => slots_for(self.asked(w)),
                }
            })
            .sum();
        if !self.make_room(need) {
            self.squeeze(&behind);
        }
    }

    /// Draws the change without the old picture, for want of room for both: the tiles `behind`
    /// (of older generations) go, and those waiting are swapped in, so no frame shows tiles of two
    /// generations. The GPU canvas shows its last complete picture until the new one is complete
    /// ([`Canvas::draw_gpu`]); the CPU canvas shows the new tiles as they come. Said, as the
    /// canvas's memory limit, until every tile on screen is drawn (rule 15).
    fn squeeze(&mut self, behind: &[TileKey]) {
        for k in behind {
            self.forget(*k);
        }
        let waiting = std::mem::take(&mut self.staged);
        for (k, tile) in waiting {
            self.forget(k);
            self.tiles.insert(k, tile);
        }
        if !behind.is_empty() {
            self.squeezed = Some(self.generation);
        }
    }

    /// Whether the canvas says it reached its memory limit: a tile on screen had no room, or the
    /// change is drawn without the old picture and is not complete yet.
    fn short_of_room(&self, tally: &Tally) -> bool {
        tally.slotless || (self.squeezed == Some(self.generation) && self.outstanding.missing > 0)
    }

    /// Swaps the tiles waiting in for those shown. While a tile on screen shows an older
    /// generation (a change is being drawn), only once every tile on screen is ready, shown or
    /// waiting (or cannot be: failed or without room, said), and then all of them in this one
    /// frame, so no frame shows tiles of two generations. Otherwise (a new tile, a tile split or
    /// whole again) at once.
    fn swap(&mut self, visible: &[Want], live_holds: bool) {
        let behind = visible
            .iter()
            .any(|w| w.area.is_some() && self.tiles.get(&w.key).is_some_and(|t| t.generation != self.generation && !self.current(t, w, live_holds)));
        if behind {
            let ready = visible.iter().all(|w| {
                w.area.is_none()
                    || self.tiles.get(&w.key).is_some_and(|t| self.current(t, w, live_holds))
                    || self.staged.get(&w.key).is_some_and(|t| self.current(t, w, live_holds))
                    || self.failed_now(w)
                    || self.blocked.contains_key(&w.key)
            });
            if !ready {
                return;
            }
        }
        let staged = std::mem::take(&mut self.staged);
        for (key, tile) in staged {
            self.forget(key);
            self.tiles.insert(key, tile);
        }
        if behind {
            // A tile that failed or has no room is shown empty now, not as the older generation's,
            // which may show what is no longer on the map. (Tiles of older generations kept off
            // screen stay until room is needed: shown again, they are the old picture until their
            // change is swapped in.)
            let old = |w: &Want| self.tiles.get(&w.key).is_some_and(|t| t.generation != self.generation && !self.current(t, w, live_holds));
            let empty: Vec<TileKey> = visible.iter().filter(|w| self.failed_now(w) || self.blocked.contains_key(&w.key) && old(w)).map(|w| w.key).collect();
            for k in empty {
                self.forget(k);
            }
        }
    }

    /// Asks the lane for the tiles on screen still wanted (and the navigator's picture), when it
    /// is idle: a batch of what a change has left behind is cancelled first. Tiles of a new view
    /// wait for its coast treatments a while (the old picture kept, [`super::coasts`]). The
    /// navigator's picture, the whole map drawn at once, comes after every tile on screen: it is
    /// not asked while more tiles are to be drawn than a batch takes, and one drawn alone is
    /// cancelled, to be asked again, when a tile is wanted.
    pub(super) fn ask(
        &mut self,
        scene: Scene<'_>,
        visible: &[Want],
        covered: Option<GridRect>,
        layer: Option<&LandLayer>,
        out: Option<ObjectId>,
        live_holds: bool,
    ) {
        self.waits_for_closed = false;
        // A batch of an older generation, or whose tiles have all left the screen (and the
        // navigator's picture, if it draws one, is no longer wanted), is cancelled.
        let on: BTreeSet<TileKey> = visible.iter().map(|w| w.key).collect();
        let (generation, wanted) = (self.generation, self.overview_wanted());
        self.lane.cancel_if(|r| {
            let mut tiles = r.tiles().peekable();
            let left = tiles.peek().is_some() && !tiles.any(|k| on.contains(k)) && !(r.draws_overview() && wanted);
            r.generation != generation || left
        });
        let alone = self.lane.running.as_ref().is_some_and(|r| r.draws_overview() && r.tiles().next().is_none());
        if !self.lane.idle() && !alone {
            return;
        }
        let mut jobs = Vec::new();
        let mut asked = 0u64;
        let mut more = false;
        for w in visible {
            let Some(area) = w.area else { continue };
            let form = self.asked(w);
            let waits = self.coast_hold && self.tiles.get(&w.key).is_none_or(|t| t.generation != self.generation);
            let done = self.tiles.get(&w.key).is_some_and(|t| self.current(t, w, live_holds))
                || self.staged.get(&w.key).is_some_and(|t| self.current(t, w, live_holds))
                || self.ready.get(&w.key).is_some_and(|r| r.form == form)
                || self.failed_now(w)
                || self.blocked.contains_key(&w.key);
            if waits || done {
                continue;
            }
            // What the batch's tiles will hold until uploaded stays within the room the caches
            // have left (at least one tile while none waits, so the canvas goes on).
            let bytes = tile_bytes(form);
            let room = self.allowance.saturating_sub(self.planned()).saturating_sub(asked);
            if bytes > room && !(jobs.is_empty() && self.ready.is_empty()) {
                break;
            }
            asked = asked.saturating_add(bytes);
            jobs.push(Job::Tile { key: w.key, area, form, layer: layer.cloned().filter(|_| form.split), out: out.filter(|_| form.out) });
            if jobs.len() >= MAX_BATCH {
                more = true;
                break;
            }
        }
        if alone {
            if !jobs.is_empty() {
                self.lane.cancel_all();
            }
            return;
        }
        let overview = self
            .overview_want
            .filter(|o| !more && self.overview_wanted() && self.overview_ready.as_ref().is_none_or(|(k, _)| *k != o.key) && o.key.0 == scene.view);
        let tiles = !jobs.is_empty();
        if let Some(o) = overview {
            jobs.push(Job::Overview { width: o.width, height: o.height, covers: o.covers, picture: o.picture });
        }
        if jobs.is_empty() {
            return;
        }
        let extent = scene.map.meta().extent;
        let covered = match (covered, overview) {
            (Some(c), _) => c,
            (None, _) => extent,
        };
        let (coasts, lands) = (self.coasts.generation(), self.edges.generation());
        // Neither known: the navigator's picture alone, for which any list will do.
        let grid = visible.first().map(|w| w.key.grid).or(self.grid.map(|g| Grid::Quanta(g.q)));
        let pixel = grid.map(|g| match g {
            Grid::Quanta(q) => Quanta(i64::from(q)),
            Grid::Level(level) => Quanta((fantasymapcraft_base::QUANTA_PER_MU as f64 / 2f64.powi_exact(level)).round() as i64),
        });
        let listed = self.listed.clone().filter(|l| {
            l.view == scene.view
                && l.coasts == coasts
                && l.lands == lands
                && l.leave == self.leave_out
                && l.dim == self.dim
                && l.area == covered
                && pixel.is_none_or(|p| l.pixel == p)
        });
        // One of another view, or none: it serves nothing more, and leaves its room to the next.
        if listed.is_none() && (tiles || overview.is_some_and(|o| o.covers)) {
            self.listed = None;
        }
        // Beside a closed map's batch that has not ended, one starts where a plain list fits.
        let free = self.free_for_a_list();
        self.waits_for_closed = self.lane.closed_bytes() > 0 && free.saturating_sub(asked) < LEAST;
        if self.waits_for_closed {
            return;
        }
        let expected = self.list_need.map_or(self.map_bytes.saturating_mul(4), |(needed, of)| {
            // A float cast saturates.
            (needed as f64 * (self.map_bytes as f64 / of.max(1) as f64).max(1.0) * 1.25) as u64
        });
        let room = Arc::new(Room::new(expected.saturating_add(256 << 10), free, asked, listed.as_ref().map_or(0, |l| l.bytes())));
        let pixel = pixel.unwrap_or_else(|| pixel_of(covered, overview.map_or(TILE, |o| o.width)));
        // The lands the batch draws without a treatment still being worked out are drawn again
        // once it arrives.
        if tiles || overview.is_some_and(|o| o.covers) {
            self.coasts.drawn(scene.map, covered);
        }
        if overview.is_some_and(|o| !o.covers) {
            self.coasts.drawn(scene.map, extent);
        }
        let batch = Batch {
            scene: lane::Owned::of(scene),
            given: self.given(),
            leave: self.leave_out.clone(),
            dim: self.dim,
            coasts,
            lands,
            redraws: self.redraws(),
            generation: self.generation,
            covered,
            pixel,
            listed,
            room,
            jobs,
        };
        let beside = self.beside_tiles(self.allowance);
        let started = self.lane.start(batch, (free, beside), tile_bytes);
        self.uploads.batches = self.lane.batches;
        if let Err(why) = started {
            for w in visible {
                self.failed.insert(w.key, Failed { generation: self.generation, form: self.asked(w), why: why.clone() });
            }
        }
    }

    /// Keeps the list `held` for later batches when it fits within the allowance beside what the
    /// canvas holds and `reserve` bytes more (the textures the tiles on screen still need), so it
    /// never takes a tile's room; otherwise the next batch that needs it builds it again.
    ///
    /// On the GPU path the tiles in hand (drawn and not uploaded, or under way) are not counted
    /// against it: they leave the caches for the atlas once uploaded, the list is what makes a
    /// tile cheap to draw, and they are drawn again from it. When the list is kept and they no
    /// longer fit beside it, the batch under way is cancelled and tiles drawn are dropped until
    /// what the canvas holds is within the allowance. Without this, under a tight allowance each
    /// batch built the list again and dropped it, and the canvas could come to rest without it
    /// (#328 PR 2, the Windows box). On the CPU path the tiles are the caches' textures, and the
    /// list never takes their room.
    fn keep_listed(&mut self, held: Option<Arc<Listed>>, reserve: u64) {
        let Some(l) = held else { return };
        if self.listed.as_ref().is_some_and(|k| Arc::ptr_eq(k, &l)) {
            return;
        }
        self.listed = None;
        let in_hand = if self.route.is_gpu() { self.ready.values().map(|r| r.pieces.bytes()).fold(self.lane.reserved(), u64::saturating_add) } else { 0 };
        if self.planned().saturating_sub(in_hand).saturating_add(l.bytes()).saturating_add(reserve) > self.allowance {
            return;
        }
        self.listed = Some(l);
        self.lane.list_kept();
        if self.planned() > self.allowance && self.lane.reserved() > 0 {
            self.lane.cancel_all();
        }
        while self.planned() > self.allowance {
            let Some(k) = self.ready.keys().next().copied() else { break };
            self.ready.remove(&k);
            self.uploads.dropped += 1;
        }
    }

    /// The tiles on screen, in the order they are uploaded and asked for: those `wet` says a
    /// stroke lies over first, then from the centre outwards.
    fn order(visible: Vec<(TileKey, Option<GridRect>, Place)>, wet: impl Fn(&TileKey) -> (bool, bool)) -> Vec<Want> {
        let (n, sx, sy) = visible.iter().fold((0i64, 0i64, 0i64), |(n, x, y), (k, _, _)| (n + 1, x + k.x, y + k.y));
        let mut out: Vec<Want> = visible
            .into_iter()
            .map(|(key, area, place)| {
                let (split, out) = wet(&key);
                Want { key, area, place, split, out }
            })
            .collect();
        // Twice the distance from the centre, in tiles (exact).
        out.sort_by_key(|w| (!w.split, (2 * w.key.x * n - 2 * sx + n).abs().max((2 * w.key.y * n - 2 * sy + n).abs()), w.key));
        out
    }

    /// Whether the tiles on screen are done (tests): `Ok(None)` when every one is drawn and
    /// nothing of theirs is under way, `Ok(Some(what))` when only tiles that failed or had no
    /// room are left; otherwise what is still under way. Unlike [`Canvas::settled`], wet strokes,
    /// coast treatments and the live coast are not waited for.
    pub(crate) fn tiles_settled(&self) -> Result<Option<String>, String> {
        super::settle_of(self.outstanding())
    }

    /// Whether every tile on screen last frame was of the newest generation, none failed or without room, whatever else
    /// is under way (the navigator's picture).
    pub(crate) fn view_current(&self) -> bool {
        let o = &self.outstanding;
        o.drawn_at == Some(self.generation) && (o.missing, o.stale, o.failed, o.roomless) == (0, 0, 0, 0)
    }

    /// Tests: how many tiles of the map were on screen last frame.
    pub(crate) fn on_screen_count(&self) -> usize {
        self.on_screen.len()
    }

    /// Tests: the GPU path's tiles on screen of `map`, as a frame asks for them.
    #[cfg(test)]
    pub(super) fn wants_on_screen(&self, map: &Map) -> Vec<Want> {
        Self::order(self.grid.map(|g| self.gpu_tiles(g, map.meta().extent)).unwrap_or_default(), |_| (false, false))
    }

    /// The CPU path's tiles on screen: uploaded as textures (a few a frame) and painted as egui
    /// images.
    pub(super) fn draw_tiles(&mut self, ui: &Ui, rect: Rect, scene: Scene<'_>, extent: [f64; 4]) {
        // With the map off screen too: what the lane hands back is taken, what waits for tiles
        // no longer on screen let go, and the navigator's picture still asked.
        let visible = Self::order(self.cpu_tiles(ui, rect, extent), |_| (false, false));
        self.frame += 1;
        let tally = self.tile_frame(ui.ctx(), scene, &visible, false, None, None);
        let painter = ui.painter_at(rect);
        self.retire_changed(None, &areas(&visible));
        for w in &visible {
            if let (Some(Tile { held: Held::Texture(texture), .. }), Place::Screen(r)) = (self.tiles.get(&w.key), w.place) {
                painter.image(texture.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        }
        self.over_limit = self.short_of_room(&tally);
        self.list_short = tally.listless;
        self.notices = tally.notices.into_iter().chain(self.roll.notice().map(Told::from)).collect();
        // Only work on screen that can still be done asks for another frame, and the lane's.
        self.wants_frame = tally.again || (tally.unfinished > 0 && !tally.blocked) || self.lane_wants_frame();
    }

    /// Whether the lane's work asks for another frame: a batch under way, tiles drawn waiting to
    /// be uploaded or swapped in, or the navigator's picture.
    fn lane_wants_frame(&self) -> bool {
        self.lane.busy() || !self.ready.is_empty() || !self.staged.is_empty() || self.overview_wanted()
    }

    /// Whether the navigator's picture of the view is wanted and not yet drawn.
    fn overview_wanted(&self) -> bool {
        self.overview_want
            .is_some_and(|o| self.overview.as_ref().is_none_or(|(k, _)| *k != o.key) && self.overview_failed.as_ref().is_none_or(|(k, _)| *k != o.key))
    }

    /// Why the navigator's picture of the view it wants could not be drawn, if it could not: said
    /// with the canvas's notices, and final until the view changes.
    fn overview_failure(&self) -> Option<String> {
        let o = self.overview_want?;
        let (k, why) = self.overview_failed.as_ref()?;
        (*k == o.key && self.overview.as_ref().is_none_or(|(s, _)| *s != o.key))
            .then(|| format!("{} {}", tr("The navigator's picture could not be drawn:"), why.clone().said()))
    }

    /// The GPU path's frame (after the frame's strokes were fed): the tiles on screen uploaded, a
    /// few parts a frame, those a wet stroke lies over first and split at the land layer, the rest
    /// whole; then composited with the wet strokes and shown by the paint callback at `slot`.
    /// While the tiles of a new grid are drawn and the target holds a complete picture of another
    /// (a zoom), that picture is shown warped to the view instead (see [`gpu`]). A failure of the
    /// device is kept, and the next frame takes the CPU path and says so.
    pub(super) fn draw_gpu(&mut self, ui: &Ui, rect: Rect, scene: Scene<'_>, slot: egui::layers::ShapeIdx) {
        self.warp = None;
        let Some(grid) = self.grid else {
            self.outstanding.drawn_at = None;
            self.live.shown.clear();
            self.live.wanted.clear();
            return;
        };
        let visible = self.gpu_tiles(grid, scene.map.meta().extent);
        let q = i64::from(grid.q);
        // The tiles the wet strokes' capsules cross, in tile columns and rows of the grid.
        let side = (gpu::SIDE * q) as f64;
        let mut crossed: BTreeSet<(i64, i64)> = BTreeSet::new();
        for b in self.gpu.as_ref().map(|g| g.wet.covered()).unwrap_or_default() {
            let (x0, y0, x1, y1) = ((b[0] / side).floor() as i64, (b[1] / side).floor() as i64, (b[2] / side).floor() as i64, (b[3] / side).floor() as i64);
            // At most the tiles on screen: a capsule larger than the view is cut to it.
            let (vx, vy) = (visible.iter().map(|(k, _, _)| k.x), visible.iter().map(|(k, _, _)| k.y));
            let (lo, hi) = ((vx.clone().min(), vy.clone().min()), (vx.max(), vy.max()));
            let (Some(lx), Some(ly), Some(hx), Some(hy)) = (lo.0, lo.1, hi.0, hi.1) else { break };
            for y in y0.max(ly)..=y1.min(hy) {
                for x in x0.max(lx)..=x1.min(hx) {
                    crossed.insert((x, y));
                }
            }
        }
        let wet = |x: i64, y: i64| crossed.contains(&(x, y));
        // The layer strokes paint into, and its opacity, once a frame from the map (C9).
        let layer = LandLayer::of(scene.map, self.own_land);
        self.frame += 1;
        let view = scene.view;
        // The live coast under a wet land stroke (R5 CO1b B2 step 5b): its update taken and the
        // next started, and the cells drawn out, where its run draws the land's coast.
        let now = self.clock.as_ref().map(|c| c.now().as_secs_f64() * 1000.0);
        let window = (|| {
            let xs = visible.iter().map(|(k, _, _)| k.x);
            let ys = visible.iter().map(|(k, _, _)| k.y);
            Some([xs.clone().min()?, ys.clone().min()?, xs.max()?, ys.max()?])
        })();
        // With egui's animations off (reduced motion) or no clock, a set is shown at once.
        let form_ms = if now.is_some() && ui.style().animation_time > 0.0 { fantasymapcraft_gpu::T_FORM_MS } else { 0.0 };
        let out_cells = match (window, &layer) {
            (Some(window), Some(_)) => self.live_frame(&super::live::LiveFrame {
                map: scene.map,
                look: scene.look,
                packs: scene.packs,
                fonts: scene.fonts,
                view,
                grid,
                window,
                now: now.unwrap_or(0.0),
                form_ms,
            }),
            // No land layer to draw a live coast in (another map, one without land): a stroke's
            // live coast ends here and its tiles go.
            _ => {
                self.live_abandon();
                BTreeSet::new()
            }
        };
        let out_target = self.live_target();
        let live_holds = self.live_holds();
        // Those a stroke lies over first, so a stroke is drawn over the land layer's own tiles soonest.
        let visible = Self::order(visible, |k| {
            let out = out_cells.contains(&(k.x, k.y));
            (wet(k.x, k.y) || out, out)
        });
        let tally = self.tile_frame(ui.ctx(), scene, &visible, live_holds, layer.as_ref(), out_target);
        let mut unsplit = false;
        let mut cells: Vec<gpu::CellShown> = Vec::new();
        for w in &visible {
            let kept_whole = self.unsplit.get(&w.key) == Some(&self.generation);
            // A tile a stroke lies over shown whole: the frame is simplified.
            unsplit |= w.split && kept_whole && self.tiles.get(&w.key).is_some_and(|t| matches!(t.held, Held::Atlas(None)));
            if let (Some(tile), Place::Pixel(x, y)) = (self.tiles.get(&w.key), w.place)
                && let Held::Atlas(split) = &tile.held
            {
                cells.push(gpu::CellShown { col: w.key.x, row: w.key.y, x, y, view: tile.view, split: *split, bank: tile.bank });
            }
        }
        // Kept whole only while a stroke still lies over it in this generation.
        let generation = self.generation;
        self.unsplit.retain(|k, v| *v == generation && tally.seen.contains(k) && (wet(k.x, k.y) || out_cells.contains(&(k.x, k.y))));
        // The cells shown drawn out, where the live coast's run draws.
        let out_shown: Vec<(i64, i64)> = cells.iter().filter(|c| c.split.is_some_and(|s| s.out && !s.mixed)).map(|c| (c.col, c.row)).collect();
        self.live.shown.clone_from(&out_shown);
        // Wanted drawn out: each cell the run draws in but those drawn mixed, which never are.
        let mixed = |cell: &(i64, i64)| cells.iter().any(|c| (c.col, c.row) == *cell && c.split.is_some_and(|s| s.mixed));
        self.live.wanted.clear();
        self.live.wanted.extend(out_cells.iter().filter(|c| !mixed(c)));
        self.over_limit = self.short_of_room(&tally);
        self.list_short = tally.listless;
        self.notices = tally.notices.into_iter().chain(self.roll.notice().map(Told::from)).collect();
        // Complete: every tile on screen is held, or cannot be (failed, or a full atlas: said).
        // Not while others are still being drawn: with tiles drawn off the frame, a tile without
        // room no longer means the rest are there, and the held picture is shown instead of a
        // frame with holes (#328 PR 2, the Windows box: "never blank").
        let complete = tally.missing == 0;
        // Each wet stroke's layer is the one it was begun in (verify, V4): while the layer strokes
        // paint into is another, its wet ink cannot be drawn in this frame's run.
        let moved = match (&layer, self.gpu.as_mut()) {
            (Some(l), Some(g)) => g.wet.note_layer(l.node),
            _ => false,
        };
        let asks = gpu::FrameAsks {
            colour: land_colour(scene.look, scene.map),
            opacity: layer.as_ref().map_or(1.0, |l| l.opacity),
            simplify: if unsplit {
                Some(tr("the canvas's memory holds too few tiles to split under the wet strokes").to_owned())
            } else if moved {
                Some(tr("the land layer painted into changed while strokes were drying").to_owned())
            } else {
                self.live.overflow().map(str::to_owned)
            },
            live: self.live.run(grid, &out_shown, now.unwrap_or(0.0)),
        };
        let allowance = self.surface_allowance;
        let lane = self.lane_wants_frame();
        let was_wet = self.gpu.as_ref().is_some_and(|g| !g.wet.is_empty());
        let Some(g) = self.gpu.as_mut() else { return };
        let held = g.picture().filter(|p| p.complete);
        let mut composited = true;
        match held {
            Some(p) if !complete => {
                self.warp = gpu::warp(p.grid, grid);
                composited = false;
            }
            _ => {
                if let Err(e) = g.composite(&cells, grid, complete, &asks, allowance) {
                    self.gpu_failed = Some(e);
                    self.outstanding.drawn_at = None;
                    return;
                }
            }
        }
        self.simplified = g.simplified().map(str::to_owned);
        // The strokes every tile on screen shows dry go; a tile kept off screen that lacks one of
        // them goes too, so it is never shown without it.
        if composited {
            let shown: BTreeSet<ViewId> = cells.iter().map(|c| c.view).collect();
            let lacking = g.wet.retire(&shown);
            if !lacking.is_empty() {
                let stale: Vec<TileKey> = self
                    .tiles
                    .iter()
                    .chain(self.staged.iter())
                    .filter(|(k, t)| !tally.seen.contains(k) && lacking.contains(&t.view))
                    .map(|(k, _)| *k)
                    .collect();
                for k in stale {
                    self.unstage(k);
                    self.forget(k);
                }
            }
            if let Some(g) = self.gpu.as_mut() {
                let kept: BTreeSet<ViewId> = self.tiles.values().chain(self.staged.values()).map(|t| t.view).chain(std::iter::once(view)).collect();
                g.wet.forget_views(&kept);
            }
        }
        if composited {
            let on = self.on_screen();
            self.retire_changed(Some((&ui.painter_at(rect), &on)), &areas(&visible));
        }
        self.live_end(out_shown.len());
        // The last strokes let go this frame: the tiles on screen still split are no longer what
        // they must show (whole), though the frame's tally was made before.
        let split = if self.gpu.as_ref().is_some_and(|g| g.wet.is_empty()) && out_cells.is_empty() {
            visible.iter().filter(|w| self.tiles.get(&w.key).is_some_and(|t| matches!(t.held, Held::Atlas(Some(_))))).count()
        } else {
            0
        };
        self.outstanding.stale = self.outstanding.stale.max(split);
        // The frame composited before they were let go still shows them as wet strokes (and
        // simplified, if it was): the next frame composites without them.
        self.outstanding.let_go = was_wet && self.gpu.as_ref().is_some_and(|g| g.wet.is_empty());
        let drying = self.gpu.as_ref().is_some_and(|g| !g.wet.is_empty()) || self.live_busy(now.unwrap_or(0.0)) || split > 0 || self.outstanding.let_go;
        if let Some(g) = self.gpu.as_ref()
            && g.presents()
            && g.picture().is_some()
        {
            ui.painter_at(rect).set(slot, egui_wgpu::Callback::new_paint_callback(rect, present::CanvasCallback { rect, warp: self.warp }));
        }
        // Only work on screen that can still be done asks for another frame, and the lane's;
        // strokes drying ask too, until every tile shows them.
        self.wants_frame = tally.again || (tally.unfinished > 0 && !tally.blocked) || lane || drying;
    }

    /// The navigator's picture of the view, asked of the lane when it is not drawn: from the
    /// tiles' list when the tiles on screen cover the map (`covers`), else built for the map alone.
    /// Taken when the lane has drawn it; `None` until then (the old picture is kept meanwhile).
    pub(super) fn overview_of(&mut self, key: (ViewId, u64), width: u32, height: u32, covers: bool, picture: Option<[u32; 2]>) -> Option<OverviewDrawn> {
        if let Some((k, _)) = &self.overview_ready
            && *k == key
        {
            self.overview_want = None;
            return self.overview_ready.take().map(|(_, p)| p);
        }
        self.overview_want = Some(OverviewWant { key, width, height, covers, picture });
        None
    }

    /// Counts a frame's uploads: `parts` tile parts, with `waiting` drawn tiles on screen left for
    /// later frames.
    fn count_uploads(&mut self, parts: usize, waiting: usize) {
        self.uploads.last = parts;
        self.uploads.most = self.uploads.most.max(parts);
        self.uploads.uploaded = self.uploads.uploaded.saturating_add(u64::try_from(parts).unwrap_or(u64::MAX));
        self.uploads.carried += u64::from(waiting > 0);
    }

    /// What keeps the canvas from being drawn (see [`Canvas::drawn`]), as of the last frame and
    /// the lane now, each with whether it is final (a tile that failed or had no room: not
    /// drawn, and not asked again until something changes).
    pub(super) fn outstanding(&self) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        let Outstanding { drawn_at, missing, stale, failed, roomless, let_go } = self.outstanding;
        if drawn_at != Some(self.generation) {
            out.push(("no frame has drawn the tiles of the current view yet".to_owned(), false));
        }
        if let_go {
            out.push(("the frame shown still holds the strokes let go".to_owned(), false));
        }
        if missing > 0 {
            out.push((format!("{missing} tiles on screen are missing"), false));
        }
        if stale > 0 {
            out.push((format!("{stale} tiles on screen are of an older generation or form"), false));
        }
        if failed > 0 {
            out.push((format!("{failed} tiles on screen could not be drawn"), true));
        }
        if roomless > 0 {
            out.push((format!("{roomless} tiles on screen had no room in the canvas's memory"), true));
        }
        if let Some(r) = &self.lane.running {
            let n = r.tiles().count();
            out.push((format!("the tile lane is drawing {n} tiles{}", if r.draws_overview() { " and the navigator" } else { "" }), false));
        } else if self.lane.busy() {
            out.push(("the tile lane is stopping a batch a change left behind".to_owned(), false));
        }
        if !self.ready.is_empty() {
            out.push((format!("{} drawn tiles wait to be uploaded", self.ready.len()), false));
        }
        if !self.staged.is_empty() {
            out.push((format!("{} uploaded tiles wait to be swapped in", self.staged.len()), false));
        }
        if self.overview_wanted() {
            out.push(("the navigator's picture is being drawn".to_owned(), false));
        }
        if let Some(why) = self.overview_failure() {
            out.push((why, true));
        }
        out
    }
}

/// The atlas slots a tile in `form` takes at most on the GPU path (a split tile a part each).
fn slots_for(form: Form) -> usize {
    if form.split { 4 } else { 1 }
}

/// The bytes a tile drawn in `form` holds at most until uploaded.
fn tile_bytes(form: Form) -> u64 {
    TILE_BYTES * slots_for(form) as u64
}

/// The fill `derive` draws a core layer in when the look gives it none (`build::FALLBACK_FILL`, a
/// mid grey, reported as a notice).
const FALLBACK_FILL: [u8; 4] = [0x80, 0x80, 0x80, 0xff];

/// The land layer's fill of `map` in `look`, premultiplied: what a wet Land stroke is drawn in (the flat
/// fill the canvas's tiles draw land in; `derive`'s fallback when the look gives none).
fn land_colour(look: &Look, map: &Map) -> [u8; 4] {
    let fill = fantasymapcraft_derive::layer_colour(look, &map.look().overrides, CoreKind::WorldLand, fantasymapcraft_derive::Role::Fill);
    let c = fill.map_or(FALLBACK_FILL, |c| c.0);
    let a = f64::from(c[3]) / 255.0;
    [(f64::from(c[0]) * a).round() as u8, (f64::from(c[1]) * a).round() as u8, (f64::from(c[2]) * a).round() as u8, c[3]]
}

/// Exact powers of two (no maths library: canonical arithmetic, architecture §4.3).
trait PowExact {
    fn powi_exact(self, n: i32) -> f64;
}

impl PowExact for f64 {
    fn powi_exact(self, n: i32) -> f64 {
        let mut v = 1.0;
        for _ in 0..n.unsigned_abs() {
            v *= self;
        }
        if n < 0 { 1.0 / v } else { v }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::gpu::{PixelGrid, Route};
    use fantasymapcraft_derive::{NoProgress, ViewId};
    use fantasymapcraft_engine::{Authority, Caller, Session};

    /// Which of many pieces lie apart is found by squares: never one that meets another, and every one with a square between.
    #[test]
    fn of_many_pieces_those_apart_are_found_without_comparing_each_pair() {
        let mut seed = 7u64;
        let mut next = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            i64::try_from((seed >> 33) % u64::try_from(most).unwrap()).unwrap()
        };
        const WIDE: i64 = 1 << 20;
        let mut piece = || {
            let (x, y, w, h) = (next(WIDE), next(WIDE), 1 + next(WIDE / 200), 1 + next(WIDE / 200));
            GridRect::new(GridPoint::new(x, y), GridPoint::new(x + w, y + h))
        };
        let own: Vec<(ObjectId, GridRect)> = (1..=400).map(|i| (ObjectId::from_raw(i).unwrap(), piece())).collect();
        let others: Vec<GridRect> = (0..400).map(|_| piece()).collect();
        assert!(own.len() * others.len() > APART_PAIRS);
        let found = apart(&own, &others);
        // The pieces reach over a little more than the area they begin in.
        let square = (WIDE + WIDE / 100) / APART_SQUARES as i64 + 1;
        let near = |b: &GridRect, by: i64| {
            let grown = GridRect::new(GridPoint::new(b.min().x - by, b.min().y - by), GridPoint::new(b.max().x + by, b.max().y + by));
            others.iter().any(|o| o.intersects(&grown))
        };
        for (id, b) in &own {
            assert!(!(found.contains(id) && near(b, 0)), "{b:?} meets another");
            assert!(found.contains(id) || near(b, square), "{b:?} lies apart");
        }
        assert!(found.len() > 50 && found.len() < own.len(), "{}", found.len());
    }

    /// Review of #328 PR 2 (Codex 3): the tiles a batch is asked are reserved within the allowance
    /// until they arrive; an allowance that falls under them cancels the batch (what it hands back
    /// dropped), and one that falls under the tiles drawn and not uploaded drops them.
    #[test]
    fn an_allowance_that_falls_under_the_tiles_in_hand_lets_them_go() {
        let mut session = Session::new().with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap());
        fantasymapcraft_tools::registry()
            .unwrap()
            .invoke(&mut session, "map.new", serde_json::json!({"kind": "world"}), &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress)
            .unwrap();
        let map = session.map().unwrap();
        let scene =
            Scene { map, view: ViewId(1), look: session.look().unwrap(), packs: session.packs(), fonts: fantasymapcraft_derive::Fonts::none(), gpu: None };
        let (min, max) = (map.meta().extent.min(), map.meta().extent.max());
        let mut canvas = Canvas {
            route: Route::Gpu { device: "test".into(), software: true },
            grid: Some(PixelGrid { q: 1024, offset: [min.x / 1024, min.y / 1024] }),
            px: [((max.x - min.x) / 1024 + 2) as u32, ((max.y - min.y) / 1024 + 2) as u32],
            allowance: u64::MAX / 2,
            ..Default::default()
        };
        let wants = canvas.wants_on_screen(map);
        let covered = wants.iter().filter_map(|w| w.area).reduce(GridRect::union);
        let within = std::time::Duration::from_secs(120);

        // Under way (the lane holding its first drawing): reserved, then let go when the allowance
        // falls under them.
        canvas.lane.hold.on.store(true, std::sync::atomic::Ordering::Relaxed);
        canvas.ask(scene, &wants, covered, None, None, false);
        assert!(canvas.lane.wait_until_held(within), "the lane drew a tile");
        let reserved = canvas.lane.reserved();
        assert!(reserved > TILE_BYTES, "the batch's tiles are reserved: {reserved}");
        assert!(canvas.planned() >= reserved && canvas.bytes() < reserved, "reserved within the allowance, not held");
        canvas.set_allowance(reserved / 2);
        assert_eq!(canvas.lane.reserved(), 0, "the batch is cancelled");
        canvas.lane.hold.on.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(canvas.lane.wait(within));
        canvas.take_lane(scene, 0);
        assert!(canvas.ready.is_empty(), "what the cancelled batch drew is dropped");
        let dropped = canvas.uploads.dropped;
        assert!(dropped > 0, "and counted: the drawing held came back");

        // Drawn and not uploaded: the backlog goes when the allowance falls under it.
        canvas.set_allowance(u64::MAX / 2);
        canvas.ask(scene, &wants, covered, None, None, false);
        assert!(canvas.lane.wait(within));
        canvas.take_lane(scene, 0);
        assert!(canvas.ready.len() > 1, "a backlog of tiles drawn: {}", canvas.ready.len());
        assert_eq!(canvas.lane.reserved(), 0, "their reservation moved to what the canvas holds");
        let backlog = canvas.ready_bytes();
        assert!(canvas.bytes() >= backlog);
        canvas.set_allowance(backlog / 2);
        assert!(canvas.ready.is_empty(), "the backlog is dropped");
        assert!(canvas.uploads.dropped > dropped);
        assert!(canvas.bytes() <= backlog / 2, "what the canvas holds is within the allowance");
    }

    /// #1013: the list a batch makes is counted beside what the canvas holds until the canvas keeps it, and that of a batch let go
    /// until the batch has ended; and so are the drawings such a batch has in hand (#536), though the canvas's tiles need not go for them.
    #[test]
    fn a_list_being_made_is_counted_until_it_is_kept_or_its_batch_ends() {
        let mut session = Session::new().with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap());
        fantasymapcraft_tools::registry()
            .unwrap()
            .invoke(&mut session, "map.new", serde_json::json!({"kind": "world"}), &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress)
            .unwrap();
        let map = session.map().unwrap();
        let scene =
            Scene { map, view: ViewId(1), look: session.look().unwrap(), packs: session.packs(), fonts: fantasymapcraft_derive::Fonts::none(), gpu: None };
        let (min, max) = (map.meta().extent.min(), map.meta().extent.max());
        let within = std::time::Duration::from_secs(120);
        for let_go in [false, true] {
            let mut canvas = Canvas {
                route: Route::Gpu { device: "test".into(), software: true },
                grid: Some(PixelGrid { q: 1024, offset: [min.x / 1024, min.y / 1024] }),
                px: [((max.x - min.x) / 1024 + 2) as u32, ((max.y - min.y) / 1024 + 2) as u32],
                allowance: u64::MAX / 2,
                ..Default::default()
            };
            let wants = canvas.wants_on_screen(map);
            let covered = wants.iter().filter_map(|w| w.area).reduce(GridRect::union);
            canvas.lane.hold.on.store(true, std::sync::atomic::Ordering::Relaxed);
            canvas.ask(scene, &wants, covered, None, None, false);
            assert!(canvas.lane.wait_until_held(within), "the list was made and a tile drawn");
            let made = canvas.making_bytes();
            assert!(made > 0 && canvas.bytes() == 0, "{made} beside {}", canvas.bytes());
            if let_go {
                let asked = canvas.lane.reserved();
                canvas.lane.cancel_all();
                let drawings = canvas.making_bytes() - made;
                assert!(drawings > 0 && drawings <= asked && canvas.lane.reserved() == 0, "its batch still holds the list, and {drawings} of {asked}");
            } else {
                canvas.take_lane(scene, 0);
                assert_eq!((canvas.making_bytes(), canvas.listed_bytes()), (0, made), "counted once");
            }
            canvas.lane.hold.on.store(false, std::sync::atomic::Ordering::Relaxed);
            assert!(canvas.lane.wait(within));
            assert_eq!(canvas.making_bytes(), 0);
        }
    }

    /// Review of #328 PR 2 (Codex verification 1, and the Windows box): a list handed back beside a
    /// batch's tiles never takes the caches past the allowance when the batch ends between
    /// frames, and it is kept where it fits beside what the canvas holds: the tiles in hand give
    /// way to it (they are drawn again from it), so the canvas does not come to rest without it.
    #[test]
    fn a_list_handed_back_beside_the_tiles_never_takes_the_caches_past_the_allowance() {
        let mut session = Session::new().with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap());
        fantasymapcraft_tools::registry()
            .unwrap()
            .invoke(&mut session, "map.new", serde_json::json!({"kind": "world"}), &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress)
            .unwrap();
        let map = session.map().unwrap();
        let scene =
            Scene { map, view: ViewId(1), look: session.look().unwrap(), packs: session.packs(), fonts: fantasymapcraft_derive::Fonts::none(), gpu: None };
        let (min, max) = (map.meta().extent.min(), map.meta().extent.max());
        let canvas_of = |allowance: u64| Canvas {
            route: Route::Gpu { device: "test".into(), software: true },
            grid: Some(PixelGrid { q: 1024, offset: [min.x / 1024, min.y / 1024] }),
            px: [((max.x - min.x) / 1024 + 2) as u32, ((max.y - min.y) / 1024 + 2) as u32],
            allowance,
            ..Default::default()
        };
        let within = std::time::Duration::from_secs(120);
        // What one batch of the tiles on screen reserves, holds drawn, and lists.
        let mut probe = canvas_of(u64::MAX / 2);
        let wants = probe.wants_on_screen(map);
        let covered = wants.iter().filter_map(|w| w.area).reduce(GridRect::union);
        probe.ask(scene, &wants, covered, None, None, false);
        let (reserved, asked) = (probe.lane.reserved(), probe.lane.running.as_ref().map_or(0, |r| r.tiles().count()));
        assert!(probe.lane.wait(within));
        probe.take_lane(scene, 0);
        let (drawn, listed) = (probe.ready_bytes(), probe.listed.as_ref().map_or(0, |l| l.bytes()));
        assert!(asked > 1 && probe.ready.len() == asked && listed > 0, "a batch of {asked} tiles and its list");

        // An allowance that holds the batch and the list, but not both: the batch ends before the
        // frame takes it, the list arriving first.
        let mut canvas = canvas_of(reserved.max(listed));
        assert!(drawn + listed > canvas.allowance);
        canvas.ask(scene, &wants, covered, None, None, false);
        assert_eq!(canvas.lane.reserved(), reserved, "the whole batch is asked");
        assert!(canvas.lane.wait(within));
        canvas.take_lane(scene, 0);
        assert!(canvas.listed.is_some(), "the list is kept: the tiles in hand give way to it");
        assert!(canvas.ready.len() < asked, "tiles drawn gave way: {} of {asked} kept", canvas.ready.len());
        assert!(canvas.bytes() <= canvas.allowance, "the caches stay within the allowance: {} of {}", canvas.bytes(), canvas.allowance);
    }

    /// A session with a map all land, and on it a river that takes far more to make than a list may always take.
    fn long_river() -> Session {
        let mut session = Session::new().with_look(fantasymapcraft_tools::packs::host_look(fantasymapcraft_doc::MapKind::World).unwrap());
        let steps: Vec<_> = (0..20).map(|i| [if i % 2 == 0 { -900 } else { 900 }, i * 90 - 850]).collect();
        for (tool, params) in [
            ("map.new", serde_json::json!({"kind": "world"})),
            ("land.fill_polygon", serde_json::json!({"rings": [[[-1000, -1000], [1000, -1000], [1000, 1000], [-1000, 1000]]]})),
            ("river.draw", serde_json::json!({ "steps": steps })),
        ] {
            let done = fantasymapcraft_tools::registry().unwrap().invoke(
                &mut session,
                tool,
                params,
                &Authority::without_files(Caller::Ui),
                &CancelToken::new(),
                &NoProgress,
            );
            done.unwrap();
        }
        session
    }

    fn scene_of(session: &Session, view: u64) -> Scene<'_> {
        let map = session.map().unwrap();
        Scene { map, view: ViewId(view), look: session.look().unwrap(), packs: session.packs(), fonts: fantasymapcraft_derive::Fonts::none(), gpu: None }
    }

    /// The four tiles that cover the map a pixel to four map units, as a frame of the CPU canvas wants them.
    fn four() -> Vec<Want> {
        let of = |(x, y)| {
            let key = TileKey { grid: Grid::Level(-2), x, y };
            Want { key, area: key_area(key), place: Place::Screen(Rect::NOTHING), split: false, out: false }
        };
        [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(of).into()
    }

    /// Frames until the canvas has nothing more to do, and what the last says.
    fn settle(canvas: &mut Canvas, scene: Scene<'_>, wants: &[Want]) -> Tally {
        let ctx = egui::Context::default();
        for _ in 0..100 {
            canvas.frame += 1;
            let tally = canvas.tile_frame(&ctx, scene, wants, false, None, None);
            if !canvas.lane.busy() && canvas.ready.is_empty() && canvas.staged.is_empty() {
                return tally;
            }
            assert!(canvas.lane.wait(std::time::Duration::from_secs(120)));
        }
        panic!("the canvas goes on for ever");
    }

    fn left_out(tally: &Tally) -> bool {
        tally.notices.iter().any(|n| n.text.contains("too little memory is left"))
    }

    /// Review of #1013: memory that comes back with no change of the allowance (a picture uploaded, a cache that shrank) is given
    /// to what was left out for want of it, and while none comes back nothing is tried again.
    #[test]
    fn what_was_left_out_is_drawn_once_any_memory_comes_back() {
        let session = long_river();
        let (scene, wants) = (scene_of(&session, 1), four());
        let hog = || {
            let pixels = Pixels::new(2048, 2048, vec![0; 2048 * 2048 * 4]).unwrap();
            Some(((ViewId(9), 0), OverviewDrawn { map: pixels, layers: Vec::new(), short: None }))
        };
        let mut canvas = Canvas { allowance: 26 << 20, overview_ready: hog(), ..Default::default() };
        assert!(left_out(&settle(&mut canvas, scene, &wants)), "the river does not fit beside the picture");
        let builds = canvas.lane.builds.load(std::sync::atomic::Ordering::Relaxed);
        for _ in 0..5 {
            assert!(left_out(&settle(&mut canvas, scene, &wants)));
        }
        assert_eq!(canvas.lane.builds.load(std::sync::atomic::Ordering::Relaxed), builds, "nothing came back, and it was made again");
        canvas.overview_ready = None;
        let tally = settle(&mut canvas, scene, &wants);
        assert!(!left_out(&tally) && canvas.tiles.len() == wants.len(), "{:?}", tally.notices);
    }

    /// Review of #1013: what does not fit is tried again each time more memory comes back, however often that was too little, and
    /// never without.
    #[test]
    fn what_does_not_fit_is_tried_again_only_and_always_when_there_is_more_room() {
        use std::sync::atomic::Ordering::Relaxed;
        let session = long_river();
        let (scene, wants) = (scene_of(&session, 1), four());
        let hog = |pieces: u32| {
            let pixels = Pixels::new(512, 1024 * pieces.max(1), vec![0; 512 * 1024 * 4 * pieces.max(1) as usize]).unwrap();
            (pieces > 0).then(|| ((ViewId(9), 0), OverviewDrawn { map: pixels, layers: Vec::new(), short: None }))
        };
        let mut canvas = Canvas { allowance: 64 << 20, overview_ready: hog(10), ..Default::default() };
        // Each lacks a map unit's worth of what it needs, whatever it gets.
        canvas.lane.hold.short_of.store(1 << 10, Relaxed);
        for left in (0..10).rev() {
            assert!(settle(&mut canvas, scene, &wants).listless);
            let batches = canvas.lane.batches;
            for _ in 0..5 {
                settle(&mut canvas, scene, &wants);
            }
            assert_eq!(canvas.lane.batches, batches, "tried again with no more room than before");
            canvas.overview_ready = hog(left);
            settle(&mut canvas, scene, &wants);
            assert!(canvas.lane.batches > batches, "not tried again though 2 MiB came back, {left} times 2 MiB before the last");
        }
        canvas.lane.hold.short_of.store(0, Relaxed);
        canvas.set_allowance(70 << 20);
        assert!(!settle(&mut canvas, scene, &wants).listless && canvas.tiles.len() == wants.len());
    }

    /// Review of #1013: the next map is drawn while a closed one's batch has not ended, where there is room beside it; without, it
    /// waits, and says so.
    #[test]
    fn a_closed_maps_batch_holds_up_the_next_only_for_want_of_room() {
        use std::sync::atomic::Ordering::Relaxed;
        let session = long_river();
        let within = std::time::Duration::from_secs(120);
        for (allowance, fits) in [(1u64 << 30, true), (9 << 20, false)] {
            let mut old = Canvas { allowance: 1 << 30, map_bytes: 4 << 20, ..Default::default() };
            let hold = Arc::clone(&old.lane.hold);
            hold.on.store(true, Relaxed);
            old.tile_frame(&egui::Context::default(), scene_of(&session, 1), &four(), false, None, None);
            assert!(old.lane.wait_until_held(within));
            let mut next = Canvas::default();
            next.succeed(old);
            next.lane.hold = Default::default();
            next.set_allowance(allowance);
            let (ctx, scene, wants) = (egui::Context::default(), scene_of(&session, 2), four());
            for _ in 0..2000 {
                next.frame += 1;
                next.tile_frame(&ctx, scene, &wants, false, None, None);
                if next.tiles.len() == wants.len() || !fits && next.frame > 20 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!((next.tiles.len() == wants.len(), next.waits_for_closed), (fits, !fits));
            assert!(next.making_bytes() > 4 << 20, "the closed map's is counted all the while");
            hold.on.store(false, Relaxed);
            settle(&mut next, scene, &wants);
            assert!(next.tiles.len() == wants.len() && !next.waits_for_closed);
        }
    }

    /// Review of #1013: a tile whose new version has no room shows nothing, said, and not the map as it was before the change.
    #[test]
    fn a_tile_without_room_does_not_show_the_map_before_a_change() {
        let mut session = long_river();
        let wants = four();
        let mut canvas = Canvas { allowance: 1 << 30, ..Default::default() };
        settle(&mut canvas, scene_of(&session, 1), &wants);
        assert_eq!(canvas.tiles.len(), wants.len());
        let undone = fantasymapcraft_tools::registry().unwrap().invoke(
            &mut session,
            "history.undo",
            serde_json::json!({}),
            &Authority::without_files(Caller::Ui),
            &CancelToken::new(),
            &NoProgress,
        );
        undone.unwrap();
        canvas.generation += 1;
        canvas.lane.hold.short_of.store(u64::MAX, std::sync::atomic::Ordering::Relaxed);
        let tally = settle(&mut canvas, scene_of(&session, 2), &wants);
        assert!(tally.listless && canvas.tiles.is_empty(), "{} tiles still show the river", canvas.tiles.len());
    }

    /// Review of #1013: with its map closed, a batch still drawing is counted, the map it reads too, until it has ended.
    #[test]
    fn a_closed_maps_batch_is_counted_until_it_ends() {
        let session = long_river();
        let within = std::time::Duration::from_secs(120);
        let mut old = Canvas { allowance: 1 << 30, map_bytes: 1 << 10, ..Default::default() };
        let hold = Arc::clone(&old.lane.hold);
        hold.on.store(true, std::sync::atomic::Ordering::Relaxed);
        old.tile_frame(&egui::Context::default(), scene_of(&session, 1), &four(), false, None, None);
        assert!(old.lane.wait_until_held(within));
        let (held, asked) = (old.making_bytes(), old.lane.reserved());
        let mut next = Canvas::default();
        next.succeed(old);
        let drawings = next.making_bytes() - held - (1 << 10);
        assert!(held > 0 && drawings > 0 && drawings <= asked, "its list, its map and the drawings in hand: {drawings} of {asked}");
        hold.on.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(next.lane.wait(within));
        assert_eq!(next.making_bytes(), 0);
    }

    /// Review of #1013: the navigator's picture made from a tiles' list that leaves something out is told from a whole one, and so
    /// said, until it is drawn again with all of it.
    #[test]
    fn a_navigators_picture_that_leaves_something_out_is_said_not_to_be_whole() {
        let session = long_river();
        let scene = scene_of(&session, 1);
        let extent = scene.map.meta().extent;
        let (given, cancel) = (Canvas::default().given(), CancelToken::new());
        let made = |bytes: u64| {
            let room = Room::new(0, bytes, 0, 0);
            let listed = Listed::new(scene, (&given, 0, 0), (LeaveOut::NOTHING, None), extent, pixel_of(extent, 256), &room, &cancel);
            assert_eq!(listed.built.as_ref().is_ok_and(leaves_out), bytes < 9 << 20);
            listed.overview(scene, extent, (256, 256), None, &room, &cancel)
        };
        assert_eq!(made(1 << 30).unwrap().short, None);
        let least = made(8 << 20).unwrap().short.unwrap();
        assert!(least > 8 << 20);
        let mut canvas = Canvas { allowance: least / 2, overview_short: Some(least), ..Default::default() };
        let picture = texture(&egui::Context::default(), "navigator".into(), &Pixels::new(1, 1, vec![0; 4]).unwrap());
        canvas.overview = Some(((ViewId(1), 0), picture));
        let said = |tally: &Tally| tally.notices.iter().any(|n| n.text.contains("not whole"));
        assert!(said(&settle(&mut canvas, scene, &[])) && canvas.overview.as_ref().is_some_and(|(k, _)| *k == (ViewId(1), 0)));
        canvas.set_allowance(1 << 30);
        settle(&mut canvas, scene, &[]);
        assert!(canvas.overview.as_ref().is_some_and(|(k, _)| *k != (ViewId(1), 0)), "asked for again");
        assert!(said(&settle(&mut canvas, scene, &[])), "it is still the one shown");
    }

    /// What is taken hold of is what the tiles on screen show, at any zoom, on either path: as far beside the page as they go where some of it
    /// is in view, and nothing where the view lies beside it, though a tile of the page's would go on there.
    #[test]
    fn what_is_taken_hold_of_is_what_the_tiles_on_screen_show() {
        let at = |x: i64, y: i64| GridPoint::new(x * 1024, y * 1024);
        let map = page_of(900);
        let page = map.meta().extent;
        let extent = super::super::extent_mu(page);
        egui::__run_test_ui(|ui| {
            let ppp = f64::from(ui.ctx().pixels_per_point());
            // At these zooms a tile goes on far past the page. The middle of the view, whether any of the page is in it, and of the strip.
            for (x, seen) in [(0.0, true), (880.0, true), (960.0, false), (5000.0, false)] {
                let side = 40.0;
                let rect = Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(side));
                let cpu = Canvas { shown_scale: 0.4, shown_center: [x, 0.0], pixels_per_point: ppp, rect, ..Default::default() };
                let q = 2560;
                let offset = [((x * 1024.0) / f64::from(q)) as i64 - 20, -20];
                let route = Route::Gpu { device: "test".into(), software: true };
                let gpu = Canvas { route, grid: Some(PixelGrid { q, offset }), px: [40, 40], ..Default::default() };
                for (path, canvas) in [("without graphics", cpu), ("with", gpu)] {
                    let reach = canvas.reach(ui, rect, &map, extent);
                    let tiles: Vec<_> = if canvas.route.is_gpu() { canvas.gpu_tiles(canvas.grid.unwrap(), page) } else { canvas.cpu_tiles(ui, rect, extent) };
                    assert_eq!(reach.seen, tiles.into_iter().filter_map(|(_, area, _)| area).reduce(GridRect::union), "{path} at {x}");
                    assert_eq!(reach.seen.is_some(), seen, "{path} at {x}");
                    assert!(reach.all.max().x > at(960, 0).x, "{path}: the strip goes on past {x}");
                }
            }
        });
    }

    /// With all the page on screen that is every tile of it, at any grid.
    #[test]
    fn with_the_page_on_screen_its_every_tile_is_seen() {
        let at = |x: i64, y: i64| GridPoint::new(x, y);
        let page = GridRect::new(at(-900 * 1024, -512 * 1024), at(900 * 1024, 700 * 1024));
        for q in [1000, 1024, 1536, 5000] {
            let grid = PixelGrid { q, offset: [page.min().x / i64::from(q) - 2000, page.min().y / i64::from(q) - 2000] };
            let canvas = Canvas { route: Route::Gpu { device: "test".into(), software: true }, grid: Some(grid), px: [8000, 8000], ..Default::default() };
            let all = canvas.gpu_tiles(grid, page).into_iter().filter_map(|(_, area, _)| area).reduce(GridRect::union);
            assert_eq!(all, Some(canvas.tiled(page).0), "{q}");
        }
        egui::__run_test_ui(|ui| {
            for scale in [0.05, 0.11, 0.4] {
                let rect = Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(4000.0));
                let canvas = Canvas { shown_scale: scale, pixels_per_point: f64::from(ui.ctx().pixels_per_point()), ..Default::default() };
                let tiles = canvas.cpu_tiles(ui, rect, super::super::extent_mu(page));
                assert_eq!(tiles.into_iter().filter_map(|(_, area, _)| area).reduce(GridRect::union), Some(canvas.tiled(page).0), "{scale}");
            }
        });
    }

    /// While all the page is in view, the index built once serves the view wherever it shifts and at the next step of the zoom, on either
    /// path: another build would mark nothing while it is made.
    #[test]
    fn an_index_of_the_whole_page_serves_while_the_view_shifts() {
        use super::super::select::built_for;
        let map = page_of(900);
        let page = map.meta().extent;
        let extent = super::super::extent_mu(page);
        egui::__run_test_ui(|ui| {
            let ppp = f64::from(ui.ctx().pixels_per_point());
            let rect = Rect::from_min_size(Pos2::ZERO, egui::Vec2::splat(800.0));
            // What is seen at a zoom, the view's middle `x` off the page's.
            let look = |gpu: bool, zoom: f64, x: f64| {
                let q = (1024.0 / zoom) as u32;
                let canvas = if gpu {
                    let offset = [((x * 1024.0) / f64::from(q)) as i64 - 400, -400];
                    Canvas {
                        route: Route::Gpu { device: "test".into(), software: true },
                        grid: Some(PixelGrid { q, offset }),
                        px: [800, 800],
                        ..Default::default()
                    }
                } else {
                    Canvas { shown_scale: zoom, shown_center: [x, 0.0], pixels_per_point: ppp, rect, ..Default::default() }
                };
                let reach = canvas.reach(ui, rect, &map, extent);
                let half = 400.0 / zoom;
                let view = grid_rect([x - half, -half, x + half, half]).unwrap();
                let (lo, hi) = (view.min(), view.max());
                let seen = reach.seen.unwrap();
                let at = |x: i64, y: i64| GridPoint::new(x, y);
                let seen = GridRect::new(at(lo.x.max(seen.min().x), lo.y.max(seen.min().y)), at(hi.x.min(seen.max().x), hi.y.min(seen.max().y)));
                (seen, reach)
            };
            for gpu in [false, true] {
                let (seen, reach) = look(gpu, 0.4, 0.0);
                let built = built_for(seen, page, &reach).unwrap();
                for (zoom, x) in [(0.4, 7.0), (0.4, -60.0), (0.4, 95.0), (0.41, 3.0), (0.33, 0.0), (0.33, 200.0), (0.5, 0.0)] {
                    let (seen, _) = look(gpu, zoom, x);
                    assert!(built.contains(seen.min()) && built.contains(seen.max()), "graphics {gpu}: at {zoom}, {x}: {seen:?} in {built:?}");
                }
            }
        });
    }

    /// A map whose page goes `half` map units each way from its middle.
    fn page_of(half: i64) -> Map {
        let mut session = Session::new();
        let params = serde_json::json!({"kind": "world", "half_extent_mu": half});
        let run = fantasymapcraft_tools::registry().unwrap();
        run.invoke(&mut session, "map.new", params, &Authority::without_files(Caller::Ui), &CancelToken::new(), &NoProgress).unwrap();
        session.map().unwrap().clone()
    }
}
