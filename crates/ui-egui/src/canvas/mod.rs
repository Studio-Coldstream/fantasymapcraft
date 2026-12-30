//! The canvas: the newest view of the map (committed and pending edits) drawn from CPU tiles
//! `render` draws, with pan and zoom, the polygon being placed, the brush's gesture, footprint and
//! readout ([`brush`]), a keyboard cursor, the brush picker ([`picker`]) and the navigator.
//!
//! **Pointer and keys.** The middle button's drag pans, and so does a drag with Space held; with
//! the Pan tool in hand the primary button's drag pans too. Select is the tool in hand when no
//! other is (D157): the primary button selects and draws a box, a lasso or a polygon's points, the
//! mode the context bar's switch names ([`select`]); Enter places a polygon point at the keyboard
//! cursor, Ctrl Enter closes it, Backspace takes a point back. The wheel zooms
//! around the pointer. A right-click opens a menu at the pointer in every tool ([`menu`], D19), so
//! the right button no longer pans. With the canvas focused, a tap of Space (pressed and released
//! with no drag or pointer press between) is the tools' key: a click at the keyboard cursor for
//! Select (a point in its Polygon mode), a polygon point, or the brush's pen down and up at the
//! keyboard cursor. The cursor follows the view when the view moves, unless a keyboard stroke is down, and
//! the view follows the cursor when a key moves it out of view.
//!
//! **Two paths** ([`gpu::Route`]). With the host's GPU ([`gpu::GpuHost`]) the tiles go into
//! `gpu`'s tile atlas and are composited into a target the size of the canvas, shown texel for
//! texel by a paint callback in egui's pass ([`gpu`], [`present`]; architecture §5.2, R5 V4b).
//! Without one (OpenGL, no adapter), or when the view or the memory left does not allow it, the
//! tiles are egui textures (§5.2's fallback), and the status line and the canvas's accessible name
//! say why. One tile source and one residency policy serve both. On the GPU path pending Land
//! and Sea strokes are drawn wet until their tiles show them dry ([`wet`], R5 V4c): the frame is
//! composited after the frame's strokes are fed ([`Canvas::finish`]).
//!
//! **Object nodes** ([`nodes`], R5 V2e): the active layer's objects in view and the selection,
//! each a focusable widget and AccessKit node under the canvas's, so Tab walks them.
//!
//! **Overlays** ([`overlay`], R5 V2c) are drawn by egui's painter after the paint callback's slot,
//! over both paths alike (C5): the selection's outlines, box and tag ([`select`]), and what a tool
//! sets with [`Canvas::set_overlay`] (V5's handles and ghosts, V6's points, V8's previews).
//!
//! **Tiles.** On the CPU path the map plane is cut into squares of [`TILE`] pixels at the zoom
//! level nearest above the view's (a power of two of pixels per map unit), scaled by egui; on the
//! GPU path into squares of [`TILE`] screen pixels at the view's own zoom, snapped to whole quanta
//! per pixel ([`gpu`]). A tile is keyed by its grid and place and remembers the generation it was
//! drawn at; when the session's view or the coast treatments change (a commit, an admitted edit,
//! an undo) the generation moves on, every tile is stale and is drawn again. Objects left out of
//! the tile lists while an overlay draws them changed (#676, [`crate::app::draft`]) are part of
//! what tiles are kept under: only the tiles those objects touch are drawn again, once when a
//! change begins and once when it is dropped, and never while its value changes. The tile lane
//! ([`lane`], #328 PR 2) builds the lists and draws the tiles off the frame; the frame uploads at
//! most [`UPLOAD_PARTS`] parts, beside the tiles shown, and swaps in the tiles a change touches
//! in one frame, the stale ones staying on screen until then.
//!
//! **Bounded.** On the CPU path at most [`MAX_TILES`] tiles are kept, and the tiles with the
//! navigator's image never hold more than the session's cache allowance (its memory budget less
//! what it holds), checked before each tile is added and whenever the allowance or the image
//! changes; on the GPU path the atlas's slots bound them, and the atlas is sized from what the
//! ledger leaves the GPU's textures. Past the limit the tile used longest ago that is not on
//! screen goes, whatever its grid. What the egui textures hold is reported to the session's memory
//! ledger as its caches, what the GPU's textures hold as its surfaces. Another frame is wanted
//! ([`Canvas::wants_frame`], asked for by the editor within its frame cap) only while a tile on
//! screen is missing or stale and can still be drawn, the lane has work under way or drawn, or a
//! stroke is drying.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2};
use fantasymapcraft_derive::ViewId;
use fantasymapcraft_doc::Map;
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_gpu::Gpu;
use fantasymapcraft_pack::{Look, Pack};

use crate::app::parts::within;
use crate::app::{Focus, FramePart};
use crate::i18n::{tr, trf};
use crate::theme::Tokens;

pub mod biome;
pub mod brush;
mod census;
pub(crate) mod changed;
mod coasts;
mod edges;
pub(crate) mod erase;
pub mod gpu;
mod lane;
pub(crate) mod lift;
mod list_room;
mod live;
pub(crate) mod menu;
mod navigator;
mod nodes;
pub mod overlay;
pub mod picker;
pub mod points;
pub mod present;
mod rectangle;
pub mod reference;
mod roll;
pub mod rooms;
pub mod select;
pub(crate) mod sight;
pub mod spray;
pub mod steps;
mod tiles;
pub mod transform;
pub mod wet;

use gpu::{CpuWhy, GpuCanvas, PixelGrid, Route};

pub use coasts::{COAST_STEPS, COAST_WAIT_MS, COVER_UNDER_THE_PEN, ENGINE_COAST_TREATMENTS, MAX_SHARE};
pub use edges::{EDGE_SHARE, EDGE_WAIT_MS, ROUGH_CANVAS};
pub(crate) use live::{Batch as LiveBatch, Verdict as LiveVerdict, said as live_said};
pub use live::{LIVE_MAX_VERTICES, LiveCounts, live_admits};
pub(crate) use tiles::{Dim, on_frame};
pub use tiles::{Lacks, LandLayer, SplitDrawing, Told, draw, draw_part, draw_split, edges_derived, frame_work, list_of};

/// A tile's side in pixels.
pub const TILE: u32 = 256;
/// The live coast's tiles drawn per frame at most ([`live`]); the rest on the next frames.
const TILES_PER_FRAME: usize = 6;
/// Tile parts uploaded per frame at most (#328 plan §2.4): the rest wait, drawn, for the next
/// frames.
pub const UPLOAD_PARTS: usize = 6;

/// What the canvas uploaded, frame by frame (tests and the budgets program).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uploads {
    /// Tile parts uploaded last frame, and the most in any one frame.
    pub last: usize,
    pub most: usize,
    /// Frames that ended with drawn tiles still waiting to be uploaded (the backlog carried to the
    /// next frame).
    pub carried: u64,
    /// Tiles drawn at a generation no longer current, for a place no longer on screen, in a form
    /// no longer wanted or by a batch cancelled, dropped before upload.
    pub dropped: u64,
    /// Batches the tile lane started.
    pub batches: u64,
    /// Tile parts uploaded in all.
    pub uploaded: u64,
}
/// Tiles kept at most: 64 MiB of pixels, room for the tiles of a 4K screen and some around them.
pub const MAX_TILES: usize = 256;
/// What one tile's pixels hold.
pub const TILE_BYTES: u64 = (TILE as u64) * (TILE as u64) * 4;
/// The zoom range, in screen points per map unit.
const MIN_SCALE: f64 = 1.0 / 256.0;
const MAX_SCALE: f64 = 256.0;

/// The grid a tile belongs to: on the CPU path a zoom level (2^level pixels per map unit), on the
/// GPU path the view's quanta per pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Grid {
    Level(i32),
    Quanta(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct TileKey {
    grid: Grid,
    x: i64,
    y: i64,
}

/// Where a tile's pixels are: an egui texture (CPU path) or the GPU canvas's atlas, under the keys
/// [`gpu::atlas_key`] gives: one whole tile (`None`), or the parts of a tile split at the land
/// layer ([`gpu::Split`], while strokes are drawn wet over it: [`wet`]).
enum Held {
    Texture(TextureHandle),
    Atlas(Option<gpu::Split>),
}

struct Tile {
    view: ViewId,
    /// The generation it was drawn at ([`Canvas::generation`]): the view and the coast treatments
    /// it was drawn with.
    generation: u64,
    /// The atlas's bank its parts are in (GPU path): a tile drawn again goes to the other bank,
    /// beside the one shown, until it is swapped in.
    bank: u8,
    held: Held,
    /// The frame it was last on screen.
    used: u64,
    /// What its drawing does not show as asked (rule 15).
    notices: Vec<Told>,
    /// Tests: the map area it covers and a copy of its pixels, while [`Canvas::keep_tile_copies`]
    /// is on (CPU path only; not counted, a test hook).
    copy: Option<(GridRect, fantasymapcraft_derive::Pixels)>,
}

/// What the canvas reports back to the editor for one frame.
#[derive(Default)]
pub struct Events {
    /// The active steps tool's point being dragged, by its place, and where it is now, in map units.
    pub move_point: Option<(usize, [f64; 2])>,
    /// The active steps tool's point taken out, by its place.
    pub remove_at: Option<usize>,
    /// A point placed for the active steps tool, in map units.
    pub point: Option<[f64; 2]>,
    /// A freehand path dragged and released on the canvas (map units): a lasso for
    /// `StepsKind::Fill`, a point tool's shape, or the line a label follows.
    pub lasso: Option<Vec<[f64; 2]>>,
    /// A rectangle dragged from corner to corner: the two corners, where they go.
    pub rect: Option<[[f64; 2]; 2]>,
    /// A point where an armed symbol should be placed, in map units.
    pub place: Option<[f64; 2]>,
    pub remove_point: bool,
    /// A room Join's node chose by keyboard ([`steps::StepsView::rooms`]).
    pub pick_room: Option<u64>,
    /// An opening's node chose by keyboard, to select alone: its plan and its id.
    pub pick_opening: Option<(fantasymapcraft_base::ObjectId, u64)>,
    /// An opening to slide one step along its wall the way of an arrow (screen directions, `y` down): its plan, its id
    /// and the arrow; from its node, or the canvas's arrows with it selected.
    pub slide_opening: Option<(fantasymapcraft_base::ObjectId, u64, [f64; 2])>,
    pub finish: bool,
    pub cancel: bool,
    /// Whether the canvas has keyboard focus.
    pub focused: bool,
    /// With a brush in hand: the frame's gesture, in order.
    pub pens: Vec<brush::Pen>,
    /// A right-click on the canvas, where: the menu of what is there opens, or the brush picker (D19).
    pub picker: Option<Pos2>,
    /// What selecting said this frame, in order ([`select`]).
    pub said: Vec<String>,
    /// The core layer of an object a click selected: the editor enters it (D21).
    pub enter: Option<fantasymapcraft_doc::CoreKind>,
    /// Escape on the canvas with a brush in hand (no stroke) or an armed symbol: back to Select (D157).
    pub escape: bool,
    /// An object node has the keyboard or was acted on ([`nodes`]): a layer it enters leaves the
    /// keyboard there.
    pub node: bool,
    /// Point-editing actions committed on the canvas this frame ([`points`]).
    pub point_actions: Vec<points::PointAction>,
    /// User asked to enter point editing from a focused road or river's object node (`Enter`).
    pub enter_points: bool,
    /// A selection dragged or nudged with Select: what it is and its offset in map units.
    pub move_objects: Option<(select::Chosen, [f64; 2])>,
    /// A room chosen by its node: its plan, its id, and whether it is added to what is selected or taken away.
    pub choose_room: Option<(fantasymapcraft_base::ObjectId, u64, bool)>,
    /// A room whose walls were moved by a handle: its id and the box round it now ([`rooms`]).
    pub resize_room: Option<(u64, rooms::Corners)>,
    /// For a move by an arrow: whether its press followed the last one's so closely, on the same
    /// selection, that they are one step (R5 CO2b). None for a drag.
    pub nudge: Option<bool>,
    /// Selected symbols turned or resized by the transform box's handles or keys ([`transform`]).
    pub transform: Option<transform::Commit>,
    /// The reference picture moved, resized or turned ([`reference`]).
    pub reference: Option<reference::Commit>,
}

/// Why a keyboard edit of the whole selection is refused (#613, as #332 refuses painting and
/// placement off screen): no part of it is in view, so the change would be unseen. Said once a
/// press, in the status line and the live region (`Events::said`).
pub(super) fn selection_out_of_view_said() -> String {
    tr("The selection is outside the visible canvas. Pan back to the map or use Fit before editing it.").to_owned()
}

/// Why inserting a point is refused (#613): the new point would land outside the visible
/// canvas. Said once a hold of Insert, in the status line and the live region (`Events::said`).
pub(super) fn point_out_of_view_said() -> String {
    tr("The point is outside the visible canvas. Pan back to the map or use Fit before editing it.").to_owned()
}

/// What the canvas shows of the brush in hand.
pub struct BrushView<'a> {
    /// The footprint's radius, in map units.
    pub radius: f64,
    /// That radius at the zoom and display density drawn, when it keeps its size on the screen
    /// (#654).
    pub kept: Option<&'a dyn Fn(f64, f64) -> f64>,
    /// The readout beside the footprint, until the first stroke.
    pub readout: Option<&'a str>,
    /// The gesture's path so far, in map units.
    pub path: &'a [[f64; 2]],
    /// Whether the GPU canvas draws its stroke wet (not the River brush's): otherwise the path is
    /// drawn as a thin dashed line.
    pub wet: bool,
    /// What a spray brush's stroke would place, drawn translucent ([`spray`]).
    pub ghosts: &'a [fantasymapcraft_tools::interact::overlay::Ghost],
    /// Which spray preview `ghosts` are (`canvas::spray`).
    pub ghosts_generation: u64,
    /// Where the symbols stand that a stroke would take away ([`erase`]), each marked with a cross.
    pub marks: &'a [[f64; 2]],
    /// Whether it is an eraser: it goes as far beside the page as something is seen, where a brush that paints stops at the page.
    pub rubs: bool,
}

/// How near one of the active steps tool's points a press takes hold of it, in screen points.
const STEP_REACH_PT: f32 = 10.0;
/// The most points the active steps tool marks one by one, and lets be moved.
const MAX_STEP_HANDLES: usize = 64;

/// What active tool the canvas draws and drives this frame (with [`ToolView::None`], `pan` says
/// whether Pan or Select is in hand).
pub enum ToolView<'a> {
    None,
    Steps(steps::StepsView<'a>),
    Brush(BrushView<'a>),
    /// A tool that acts where it is clicked, or at the keyboard cursor with Space: an armed symbol
    /// (placed there, its ghost drawn there first: R5 V5a; or where it would be moved to beside a
    /// street, R6 C3).
    Place(Option<&'a overlay::PlaceGhost>, Option<[f64; 2]>),
    /// The Label tool: as [`ToolView::Place`] (its text field opens there), and a primary drag
    /// draws the line the name follows ([`Events::lasso`]). By keyboard, Enter puts a point of the
    /// line at the cursor ([`Events::point`]) and Backspace takes the last back; these are the
    /// points put down so far.
    Label(&'a [[f64; 2]]),
    /// The Reference picture tool: drags and keys place the picture ([`reference`]).
    Reference,
    /// The Generate or Dress tool, whose proposal the tiles show: Enter keeps it ([`Events::finish`]), Escape
    /// discards it ([`Events::escape`]).
    ///
    /// With the area the land is kept to, outlined, when one was drawn.
    Proposal(&'a [[f64; 2]]),
}

/// What is drawing on the canvas now, by pointer or by keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesture {
    Pointer,
    Keys,
}

/// The scene the tiles are drawn from: the scale `candidate`'s map and view in `scene`'s place
/// while it is of `scene`'s view (D217, [`crate::app::draft::Candidate`]), else `scene`.
fn tiles_scene<'a>(candidate: Option<&'a crate::app::draft::Candidate>, scene: Scene<'a>) -> Scene<'a> {
    match candidate {
        Some(c) if c.of == scene.view => Scene { map: &c.map, view: c.view, ..scene },
        _ => scene,
    }
}

/// What the canvas draws: a view of the map, in a look.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub map: &'a Map,
    pub view: ViewId,
    pub look: &'a Look,
    /// The session's loaded packs, in order: where placed symbols resolve.
    pub packs: &'a [Arc<Pack>],
    /// The session's label faces (`Session::fonts`, the host's, loaded once per process): the
    /// tiles draw labels in them and the hit index hits them, as `render.preview`, the exports
    /// and `object.at` do.
    pub fonts: &'static fantasymapcraft_derive::Fonts,
    /// The host's GPU, if it has one.
    pub gpu: Option<&'a gpu::GpuHost>,
}

/// What the GPU canvas shows, last frame (tests and tools).
pub struct Shown {
    /// The map area the target holds, and its pixels.
    pub area: GridRect,
    pub pixels: fantasymapcraft_derive::Pixels,
    /// How the target is shown: texel for texel (`None`), or an older view's picture warped to the
    /// view (see [`present::CanvasCallback`]).
    pub warp: Option<[f32; 3]>,
    /// Whether the picture holds every tile of its view.
    pub complete: bool,
    /// The canvas's top-left corner on screen, in points.
    pub corner: Pos2,
}

/// The most quanta per pixel the GPU path draws at (a 64 Mi-quanta tile side).
const MAX_Q: f64 = (1 << 18) as f64;

/// The canvas's view and its tiles.
pub struct Canvas {
    /// The step the arrows move the keyboard cursor, in map units, when the tool in hand puts its points on a lattice
    /// (a Battle map's cells, halves, quarters or eighths, [`crate::app::battle`]); else a step of the screen.
    pub(crate) lattice: Option<f64>,
    /// What a virtual tabletop will see, drawn over the map while the Export sheet offers it.
    pub(crate) sight: Option<Arc<sight::Seen>>,
    /// The layer of land worked in, where there are several, and whether what is drawn takes away from it alone (the Eraser).
    pub(crate) own_land: Option<(fantasymapcraft_doc::LayerId, bool)>,
    /// The map point at the centre, in map units.
    center: [f64; 2],
    /// The window the canvas was last drawn in ([`Canvas::stand_still`]).
    window: Rect,
    /// How wide the side panel open beside the canvas is; 0 with none.
    pub(crate) beside: f32,
    /// Whether what stands round the canvas still finds its place after another size of the window, or since the map was fitted.
    settling: bool,
    /// Screen points per map unit.
    scale: f64,
    fitted: bool,
    /// What there was to see at the last frame, in map units: the page, and the rolls beyond a map that lies whole on its paper.
    seen: Option<[f64; 4]>,
    pub(crate) fit_size: Option<(f64, f64)>,
    tiles: BTreeMap<TileKey, Tile>,
    /// The navigator's picture, and the view and coast treatments it was drawn from.
    overview: Option<((ViewId, u64), TextureHandle)>,
    /// Each core layer's picture alone, drawn with the navigator's (R5 V3g), and a digest of its
    /// pixels (tests tell pictures apart by it).
    pictures: BTreeMap<fantasymapcraft_doc::CoreKind, (TextureHandle, [u8; 32])>,
    /// Whether the pointer was used last, anywhere in the window, rather than a key ([`pointing_after`]).
    pointing: bool,
    /// The keyboard cursor, in map units.
    pub cursor: [f64; 2],
    /// What the map's drawing does not show as asked (rule 15): every notice of the tiles on
    /// screen and every tile that could not be drawn, each once, so a pan never drops a notice
    /// while what it is about is still in view.
    pub notices: Vec<Told>,
    /// Why each tile that could not be drawn was not, until it is.
    failed: BTreeMap<TileKey, tiles::Failed>,
    /// The region that had focus last frame, for F6.
    pub region_focus: Option<Focus>,
    /// The canvas rectangle, last frame.
    rect: Rect,
    /// Frames drawn, for the tiles' last use.
    frame: u64,
    /// Whether tiles on screen could not be drawn within the limit, last frame.
    pub over_limit: bool,
    /// Whether tiles on screen were not drawn for want of memory to make their list in, last frame.
    pub list_short: bool,
    /// Whether the map waits to be drawn until a closed one's batch gives its memory back.
    pub waits_for_closed: bool,
    /// The brush gesture under way, if any.
    gesture: Option<Gesture>,
    /// Physical pixels per point, last frame: brush samples are scaled in screen pixels.
    pixels_per_point: f64,
    /// What the tiles and the navigator may hold, in bytes.
    allowance: u64,
    /// The view the limit was last set for; `None` when what the session holds changed otherwise
    /// (a job's reservation taken or released), so the limit is set again on the next frame.
    pub allowance_for: Option<ViewId>,
    /// The allowances (caches, then surfaces) last measured, with what the engine's batches out
    /// had reserved then added back: the allowances are these less what is reserved now (#328 PR
    /// 3a fix round 1).
    pub allowance_base: (u64, u64),
    /// What the GPU's textures held when they were measured.
    pub allowance_surfaces: u64,
    /// The batches' reservations and one waiting stored result's room when the allowances were
    /// last set from [`Canvas::allowance_base`]; `None` after a fresh measurement.
    pub allowance_reserved: Option<(u64, u64)>,
    /// What the GPU's textures may hold, in bytes (the session's surface allowance).
    surface_allowance: u64,
    /// The GPU canvas, once the host's device is taken up.
    gpu: Option<GpuCanvas>,
    /// Why the GPU canvas failed, once it has (it is not tried again on this canvas).
    gpu_failed: Option<String>,
    /// The canvas size and allowance the device refused a target or atlas for, and why.
    refused: Option<(([u32; 2], u64), String)>,

    /// How the canvas drew last frame.
    route: Route,
    /// The view as drawn: on the GPU path the zoom snapped to whole quanta per pixel and the
    /// centre to the pixel grid ([`gpu`]); otherwise `scale` and `center` themselves.
    shown_scale: f64,
    /// A rectangle being dragged out by the steps tool.
    rect_drag: Option<rectangle::RectDrag>,
    shown_center: [f64; 2],
    /// The GPU path's pixel grid, last frame.
    grid: Option<PixelGrid>,
    /// How the target was shown last frame (see [`Shown::warp`]).
    warp: Option<[f32; 3]>,
    /// The canvas's size in physical pixels, rounded as egui rounds a viewport.
    px: [u32; 2],
    /// On the GPU path: the place in egui's paint list the canvas's paint callback goes, kept by
    /// [`Canvas::show`] for [`Canvas::finish`], which composites after the frame's strokes are fed.
    slot: Option<(egui::layers::ShapeIdx, Rect)>,
    /// Why the last frame was drawn simplified (wet strokes not drawn: §5.3's combined run), if
    /// it was; said in the status line (rule 15).
    pub simplified: Option<String>,
    /// Whether the canvas has work on screen it can still do (a tile to draw): it wants another
    /// frame, which the editor asks for within its frame cap.
    pub wants_frame: bool,
    /// Tiles a stroke lies over that the atlas had no room to split, drawn whole in the generation
    /// noted (the frame is simplified while they are on screen).
    unsplit: BTreeMap<TileKey, u64>,
    /// The brush picker, while it is open (D19, [`picker`]).
    pub(crate) picker: Option<picker::Picker>,
    /// The menu of what is under the pointer, while it is open, and one asked for that waits for what that is ([`menu`]).
    pub(crate) menu: Option<menu::Menu>,
    pub(crate) asked: Option<menu::Asked>,
    /// Space held down while the canvas has the keyboard, and whether a drag panned since: a
    /// release with no pan is a tap, the tools' key.
    space: Option<bool>,
    /// A press on the canvas closed the picker: the pointer does nothing else until released.
    swallow: bool,
    /// A press on the canvas asked the open picker to close (it does, in [`picker`]).
    pub(crate) dismissed: bool,
    /// The command search popup is open (set by the editor each frame): a press on the canvas is
    /// swallowed so closing the popup by clicking outside does not paint or change the selection.
    pub(crate) search_open: bool,
    /// Whether the canvas had the keyboard last frame.
    focused: bool,
    /// A row of the tree of Layers has the keyboard, or Properties is open (the editor says so before each
    /// [`Canvas::show`], #655): the selection's keys (nudge, turn, resize) then act as with the
    /// canvas focused; its own keys (arrows, Space, Enter) don't.
    pub(crate) layers_focused: bool,
    selection_nudge: bool,
    /// The selection generation and session view a held nudge began on (#447 item 1): a change
    /// to either drops it, said, as a held transform change is dropped.
    nudge_at: Option<(u64, fantasymapcraft_derive::ViewId)>,
    /// When the last nudge ended and what it moved, kept only while a press can join it and the
    /// selection stays; whether the one under way joins it.
    nudged: Option<(f64, select::Chosen)>,
    nudge_joins: bool,
    nudge_cancelled: bool,
    /// An out-of-view nudge refusal (#613) was said for the nudge keys held now: said once a
    /// press, and the held key starts nothing until let go, as a cancelled transform does.
    nudge_told: bool,
    /// Selecting: the selection, the hit index on its worker, hover and the box ([`select`]).
    pub(crate) select: select::Select,
    /// The Battle plan's openings as nodes, for the view they were read from ([`nodes`]).
    opening_marks: Option<(ViewId, Vec<nodes::OpeningMark>)>,
    room_marks: Option<(ViewId, Vec<nodes::RoomNode>)>,
    /// The map's plan as Door or window aims at it, for the view it was read from.
    plan_seen: Option<(ViewId, Option<fantasymapcraft_tools::rooms::Seen>)>,
    /// The handles of the one room selected.
    pub(crate) room_box: rooms::RoomBox,
    /// Rooms being moved, as they are seen where they go ([`lift`]).
    pub(crate) lift: Option<lift::Lift>,
    /// What could not be drawn so, until something else is to be.
    pub(crate) lift_failed: Option<lift::LiftKey>,
    /// Point editing for a selected road or river ([`points`], D166 J6 / R5 V6b).
    pub(crate) points: points::Points,
    /// The transform box of selected placed symbols ([`transform`], R5 V5b2).
    pub(crate) transform: transform::Transforming,
    /// The picture laid on the map to trace.
    pub(crate) reference: reference::Reference,
    /// The line a label follows, being dragged with the Label tool, in map units.
    line_drag: Option<Vec<[f64; 2]>>,
    /// Freehand points being dragged for Fill or a point tool, in map units.
    lasso: Option<Vec<[f64; 2]>>,
    steps_far: bool,
    steps_origin: Pos2,
    steps_click: Option<(f64, Pos2)>,
    /// The point of the active steps tool a drag moves, if it began on one, and where it was, for Escape.
    steps_moving: Option<(usize, [f64; 2])>,
    /// What a tool draws over the map besides the selection ([`Canvas::set_overlay`]).
    overlay: fantasymapcraft_tools::interact::overlay::Overlay,
    ghosts: overlay::Ghosts,
    /// A spray brush's ghosts ([`spray`]).
    spray_ghosts: overlay::Ghosts,
    /// The spray preview whose ghosts were drawn last, or why they could not be.
    pub(crate) spray_drawn: Option<(u64, Result<(), String>)>,
    /// The armed symbol's ghost (R5 V5a), where it was drawn last frame (map units: its anchor), and
    /// whether the pointer leads it (it moved over the canvas last) rather than the keyboard cursor.
    place_ghost: overlay::PlaceGhostTexture,
    ghost_at: Option<[f64; 2]>,
    ghost_pointer: bool,
    /// Where the pointer or the keyboard cursor leads the armed symbol, whatever its ghost does, the Houses tool or the Label tool.
    lead: Option<[f64; 2]>,
    /// The symbols Properties is changing, or has just changed, drawn over the map while the tiles
    /// do not have them (#651, #676, [`changed`]).
    pub(crate) changed: changed::ChangedSymbols,
    /// Objects left out of the canvas's tile lists while their overlay draws them changed (#676),
    /// and each one's stored map-space bounds (when known), so only the tiles they touch are drawn
    /// again when the set changes.
    leave_out: fantasymapcraft_derive::LeaveOut,
    /// The other layers stepped back in the tiles (R5 V3h).
    dim: Option<tiles::Dim>,
    leave_out_bounds: BTreeMap<fantasymapcraft_base::ObjectId, GridRect>,
    /// The map the tiles are drawn from while the map and symbol scales change in the Symbols
    /// sheet, in place of the scene's while it is of the scene's view (D217,
    /// [`crate::app::draft::Candidate`]); and how many were made, for their view ids.
    pub(crate) candidate: Option<crate::app::draft::Candidate>,
    pub(crate) candidates: u64,
    /// Whether last frame's outlines were simplified (past [`overlay::MAX_POINTS`]), to be said.
    pub outlines_simplified: bool,
    /// Whether a worker of the canvas is busy: the editor asks for frames to see it finish.
    pub working: bool,
    /// Whether the Pan tool is in hand when no brush or polygon is: a primary drag pans. Select
    /// is in hand otherwise (D157).
    pub(crate) pan: bool,
    /// The map's objects as keyboard-reachable nodes ([`nodes`], R5 V2e).
    nodes: nodes::Nodes,
    /// The display list the tiles on screen are drawn from, for the view drawn ([`tiles::Listed`]).
    listed: Option<Arc<tiles::Listed>>,
    /// The tile lane: where lists are built and tiles drawn, off the frame ([`lane`]); it counts
    /// the builds of a view's display list (its tiles' and the navigator's).
    lane: lane::Lane,
    /// Tiles the lane drew, waiting to be uploaded (a few parts a frame, [`UPLOAD_PARTS`]).
    ready: BTreeMap<TileKey, tiles::Ready>,
    /// Tiles uploaded beside the ones shown, waiting to be swapped in with the rest of their
    /// change ([`tiles`]).
    staged: BTreeMap<TileKey, Tile>,
    /// Tiles on screen the memory or the atlas had no room for, at the generation noted: not asked
    /// of the lane again until the tiles on screen (`on_screen`), the generation or the allowance
    /// change. With the bytes its list needs at least, for one whose list had no room
    /// ([`list_room`]): not asked again before there are as many.
    blocked: BTreeMap<TileKey, (u64, Option<u64>)>,
    /// What the last list of the tiles on screen needed while it was made, and what the map's own bytes were then
    /// ([`Canvas::set_map_bytes`]): what the next is expected to need.
    list_need: Option<(u64, u64)>,
    /// The generation whose tiles were drawn without some objects, for want of room, and the bytes they need at least: drawn
    /// again once there are as many.
    left_out: Option<(u64, u64)>,
    map_bytes: u64,
    on_screen: Vec<TileKey>,
    /// The generation whose change is drawn without the old picture, for want of room for both
    /// ([`Canvas::squeeze`]).
    squeezed: Option<u64>,
    /// The navigator's picture asked of the lane, and the one it drew, waiting to be shown.
    overview_want: Option<tiles::OverviewWant>,
    overview_ready: Option<((ViewId, u64), tiles::OverviewDrawn)>,
    /// The bytes the navigator's picture shown is worth making again in, where it leaves out objects there was no room for.
    overview_short: Option<u64>,
    /// What the navigator's picture takes at the size it is shown: kept free of the hit index.
    overview_needs: u64,
    /// The view whose picture the lane could not draw, and why (not asked again for it; said).
    overview_failed: Option<((ViewId, u64), list_room::NotMade)>,
    /// What the canvas still had to draw on screen last frame.
    outstanding: tiles::Outstanding,
    /// The identity of the faces the tiles and the navigator were drawn with
    /// ([`fantasymapcraft_derive::Fonts::digest`]): part of every tile's key, so faces that change
    /// draw every tile again.
    drawn_with: Option<[u8; 32]>,
    /// Tests: a copy of each CPU tile's pixels is kept beside its texture ([`Canvas::keep_tile_copies`]).
    copies: bool,
    /// The coast treatments the tiles draw, worked out off the frame ([`coasts`], R5 CO1b B2).
    pub(crate) coasts: coasts::Coasts,
    /// Whether the view's tiles wait this frame for a coast treatment ([`coasts::Coasts::holding`])
    /// or a rough edge ([`edges::Edges::holding`]).
    coast_hold: bool,
    /// The lands' rough edges the tiles draw, worked out off the frame ([`edges`], #328 PR 4a).
    pub(crate) edges: edges::Edges,
    /// The live coast under a wet land stroke ([`live`], R5 CO1b B2 step 5b).
    pub(crate) live: live::Live,
    /// The host's monotonic clock (the editor's): how long a view has waited for a treatment.
    pub(crate) clock: Option<Arc<dyn fantasymapcraft_base::Clock>>,
    /// The frame's record, when one is made ([`crate::app::parts`]): its uploads are told apart.
    pub(crate) parts: Option<std::sync::Arc<crate::app::parts::FrameParts>>,
    /// The tiles' generation: bumped by every change to what they draw (the view, the coast
    /// treatments drawn); a tile of an older one is drawn again.
    generation: u64,
    /// What the generation was last bumped for.
    generation_of: Option<(ViewId, u64)>,
    /// The generations of the tiles on screen last frame (tests).
    shown_generations: Vec<u64>,
    /// What was uploaded (tests and the budgets program).
    uploads: Uploads,
    /// The Biome brush's strokes drawn over the canvas ([`biome`]): those lifted and waiting for
    /// their tiles, then the open one's.
    pub(crate) sweeps: Vec<biome::Sweep>,
    /// The rolled paper laid over the tiles ([`roll`], D239 RP2e).
    roll: roll::Roll,
}

impl Default for Canvas {
    fn default() -> Canvas {
        Canvas {
            lattice: None,
            sight: None,
            own_land: None,
            center: [0.0, 0.0],
            window: Rect::NOTHING,
            beside: 0.0,
            settling: true,
            scale: 0.3,
            fitted: false,
            seen: None,
            fit_size: None,
            tiles: BTreeMap::new(),
            overview: None,
            pointing: false,
            cursor: [0.0, 0.0],
            notices: Vec::new(),
            failed: BTreeMap::new(),
            region_focus: None,
            rect: Rect::NOTHING,
            frame: 0,
            allowance: u64::MAX,
            over_limit: false,
            list_short: false,
            waits_for_closed: false,
            gesture: None,
            pixels_per_point: 1.0,
            allowance_for: None,
            allowance_base: (0, 0),
            allowance_surfaces: 0,
            allowance_reserved: None,
            surface_allowance: u64::MAX,
            gpu: None,
            gpu_failed: None,
            refused: None,
            route: Route::Cpu(CpuWhy::NoAdapter),
            shown_scale: 0.3,
            rect_drag: None,
            shown_center: [0.0, 0.0],
            grid: None,
            warp: None,
            px: [0, 0],
            slot: None,
            simplified: None,
            wants_frame: false,
            unsplit: BTreeMap::new(),
            picker: None,
            menu: None,
            asked: None,
            space: None,
            swallow: false,
            dismissed: false,
            search_open: false,
            focused: false,
            layers_focused: false,
            selection_nudge: false,
            nudge_at: None,
            nudged: None,
            nudge_joins: false,
            nudge_cancelled: false,
            nudge_told: false,
            select: select::Select::default(),
            opening_marks: None,
            room_marks: None,
            plan_seen: None,
            room_box: rooms::RoomBox::default(),
            lift: None,
            lift_failed: None,
            points: points::Points::default(),
            transform: transform::Transforming::default(),
            reference: reference::Reference::default(),
            line_drag: None,
            lasso: None,
            steps_far: false,
            steps_origin: Pos2::ZERO,
            steps_click: None,
            steps_moving: None,
            overlay: Default::default(),
            ghosts: overlay::Ghosts::default(),
            spray_ghosts: overlay::Ghosts::default(),
            spray_drawn: None,
            place_ghost: overlay::PlaceGhostTexture::default(),
            changed: changed::ChangedSymbols::default(),
            leave_out: fantasymapcraft_derive::LeaveOut::NOTHING,
            dim: None,
            leave_out_bounds: BTreeMap::new(),
            candidate: None,
            candidates: 0,
            ghost_at: None,
            ghost_pointer: false,
            lead: None,
            outlines_simplified: false,
            working: false,
            pan: false,
            nodes: nodes::Nodes::default(),
            listed: None,
            lane: lane::Lane::default(),
            ready: BTreeMap::new(),
            staged: BTreeMap::new(),
            blocked: BTreeMap::new(),
            list_need: None,
            left_out: None,
            map_bytes: 0,
            on_screen: Vec::new(),
            squeezed: None,
            overview_want: None,
            overview_ready: None,
            overview_short: None,
            overview_needs: 0,
            pictures: BTreeMap::new(),
            overview_failed: None,
            outstanding: tiles::Outstanding::default(),
            drawn_with: None,
            copies: false,
            coasts: coasts::Coasts::default(),
            coast_hold: false,
            edges: edges::Edges::default(),
            live: live::Live::default(),
            clock: None,
            parts: None,
            generation: 0,
            generation_of: None,
            shown_generations: Vec::new(),
            uploads: Uploads::default(),
            sweeps: Vec::new(),
            roll: roll::Roll::default(),
        }
    }
}

/// The tap of Space this frame's keys end, if they do: released with no pan and no pointer press since
/// it went down (`held` is `Some(true)` once one came; a Space drag pans). `pointer`: a pointer
/// button is down, so a Space going down now is no tap. A key repeat starts nothing. What comes back is
/// whether Shift or Ctrl was down when that Space went down, kept in `with` until it ends.
fn space_tap(i: &egui::InputState, held: &mut Option<bool>, with: &mut bool, pointer: bool) -> Option<bool> {
    let mut tap = None;
    for e in &i.events {
        match e {
            egui::Event::Key { key: egui::Key::Space, pressed: true, repeat: false, modifiers, .. } if held.is_none() => {
                *held = Some(pointer);
                *with = modifiers.ctrl || modifiers.shift;
            }
            egui::Event::Key { key: egui::Key::Space, pressed: false, .. } if held.take() == Some(false) => tap = Some(*with),
            _ => {}
        }
    }
    tap
}

/// Whether the pointer is what is used after `event`, as it `was` before it: a key that moves or uses the canvas's
/// cursor (with Ctrl too), any other key but a shortcut's and an assistive technology's action are the keyboard's.
fn pointing_after(was: bool, event: &egui::Event) -> bool {
    use egui::Key;
    match event {
        egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. } | egui::Event::Touch { .. } => true,
        egui::Event::Key { key: Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Enter | Key::Space, pressed: true, .. } => false,
        egui::Event::Key { pressed: true, modifiers, .. } if !modifiers.command => false,
        egui::Event::AccessKitActionRequest(_) => false,
        _ => was,
    }
}

/// A map rectangle in map units.
fn extent_mu(r: GridRect) -> [f64; 4] {
    let ((x0, y0), (x1, y1)) = (r.min().to_mu(), r.max().to_mu());
    [x0.0, y0.0, x1.0, y1.0]
}

/// Arrow presses on one selection at most this long apart, in seconds, are one step.
const NUDGE_JOIN_S: f64 = 0.5;

impl Canvas {
    /// A nudge let go of at `now` moved `moved`: whether it joins the last one.
    fn nudge_ended(&mut self, now: f64, moved: Option<&(select::Chosen, [f64; 2])>) -> Option<bool> {
        self.nudged = moved.map(|(ids, _)| (now, ids.clone()));
        moved.map(|_| self.nudge_joins)
    }

    /// Zooms by `factor` around the centre.
    pub fn zoom_by(&mut self, factor: f64) {
        self.scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
    }

    /// Zooms by `factor` from a key (`view.zoom_in`, `view.zoom_out`): about the keyboard cursor
    /// while the canvas has the keyboard and the cursor is in view, so its screen point and its
    /// map point stay; otherwise about the centre.
    pub fn zoom_by_key(&mut self, factor: f64) {
        let at = self.to_screen(self.rect, self.cursor);
        if !(self.focused && self.rect.shrink(24.0).contains(at)) {
            return self.zoom_by(factor);
        }
        let before = self.scale;
        self.zoom_by(factor);
        let k = before / self.scale;
        for a in 0..2 {
            self.center[a] = self.cursor[a] - (self.cursor[a] - self.center[a]) * k;
        }
    }

    /// How many screen points a map unit is drawn as.
    pub(crate) fn points_per_mu(&self) -> f64 {
        self.shown_scale
    }

    /// Fits the map into the canvas again on the next frame.
    pub fn refit(&mut self) {
        self.fitted = false;
    }

    /// Lays `area` (map units) as large as `rect` holds it, with a margin.
    fn fit(&mut self, rect: Rect, area: [f64; 4]) {
        let (w, h) = (area[2] - area[0], area[3] - area[1]);
        self.scale = (f64::from(rect.width()) / w).min(f64::from(rect.height()) / h).clamp(MIN_SCALE, MAX_SCALE) * 0.9;
        self.center = [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0];
        self.snap();
    }

    /// Moves the view so that all of `area` is in sight, and farther off where it does not fit; it stays where it holds it already.
    pub(crate) fn bring_in_sight(&mut self, area: fantasymapcraft_geom::GridRect) {
        let ((x0, y0), (x1, y1)) = (area.min().to_mu(), area.max().to_mu());
        let area = [x0.0, y0.0, x1.0, y1.0];
        if self.holds(self.rect, area) {
            return;
        }
        let was = self.scale;
        self.fit(self.rect, area);
        self.scale = self.scale.min(was);
        self.fitted = true;
    }

    /// Whether all of `area` (map units) is in `rect`.
    fn holds(&self, rect: Rect, area: [f64; 4]) -> bool {
        rect.contains(self.to_screen(rect, [area[0], area[1]])) && rect.contains(self.to_screen(rect, [area[2], area[3]]))
    }

    /// Centres the view on `centre` (map units) at `scale` screen points per map unit, or fits the
    /// map again with `None` (the budgets program).
    pub(crate) fn look_at(&mut self, at: Option<([f64; 2], f64)>) {
        self.seen = None;
        match at {
            Some((centre, scale)) => {
                self.center = centre;
                self.scale = scale.clamp(MIN_SCALE, MAX_SCALE);
                self.fitted = true;
            }
            None => self.fitted = false,
        }
    }

    /// Physical screen pixels per map unit, as drawn (the Hand's lengths are in screen pixels).
    pub fn pixels_per_unit(&self) -> f64 {
        self.shown_scale * self.pixels_per_point
    }

    /// Snap reach in map units at the canvas's current zoom (in screen points), for `route.draw` ends.
    pub fn snap_reach_mu(&self) -> f64 {
        steps::snap_reach_mu(self.shown_scale)
    }

    /// Forgets the brush gesture under way: the editor lifted the pen itself (a tool, layer or
    /// map change, `B` mid-stroke), so the next press or Space starts a new stroke.
    pub fn end_gesture(&mut self) {
        self.gesture = None;
    }

    /// Whether a pointer drag or freehand lasso is active on the canvas (#674).
    pub(crate) fn has_active_gesture(&self) -> bool {
        self.lasso.is_some()
            || self.line_drag.is_some()
            || self.select.moving()
            || self.select.drawing_box()
            || self.points.is_dragging()
            || self.reference.changing()
            || self.transform.dragging()
    }

    /// Whether a batch of tiles that has not ended draws `view`, so holds its map.
    pub(crate) fn draws(&self, view: ViewId) -> bool {
        self.lane.draws(view)
    }

    /// The zoom as drawn, as a percentage of one point per map unit.
    pub fn zoom_percent(&self) -> f64 {
        self.shown_scale * 100.0
    }

    /// The canvas scale as drawn, in screen points per map unit.
    pub(crate) fn view_scale(&self) -> f64 {
        self.shown_scale
    }

    /// How the map lies on the canvas as drawn.
    /// The part of the map that is seen: its upper left and lower right corner, in map units.
    pub(crate) fn seen(&self) -> rooms::Corners {
        let on = self.on_screen();
        [on.map(on.rect.min), on.map(on.rect.max)]
    }

    pub(crate) fn on_screen(&self) -> overlay::OnScreen {
        overlay::OnScreen { rect: self.rect, centre: self.shown_center, scale: self.shown_scale }
    }

    /// What a tool draws over the map besides the selection, from the next frame (V5's handles
    /// and ghosts, V6's points, V8's previews; tests draw every kind through it).
    pub fn set_overlay(&mut self, overlay: fantasymapcraft_tools::interact::overlay::Overlay) {
        self.overlay = overlay;
    }

    /// Why the ghosts could not be drawn, if they could not (rule 15).
    pub fn ghosts_failed(&self) -> Option<&str> {
        self.ghosts.failed.as_deref().or(self.place_ghost.failed.as_deref()).or(self.changed.failed()).or(self.spray_ghosts.failed.as_deref())
    }

    /// Whether `id` is currently left out of the canvas's tile lists.
    pub(crate) fn leaves_out(&self, id: fantasymapcraft_base::ObjectId) -> bool {
        self.leave_out.contains(id)
    }

    /// Where the pointer or the keyboard cursor led the armed symbol last frame, in map units.
    pub(crate) fn lead(&self) -> Option<[f64; 2]> {
        self.lead
    }

    /// Where the drag in hand began, in map units.
    pub(crate) fn drag_from(&self) -> Option<[f64; 2]> {
        self.lasso.as_ref().and_then(|l| l.first().copied())
    }

    /// Where the armed symbol's ghost was drawn last frame: its anchor, in map units (tests).
    pub fn ghost_at(&self) -> Option<[f64; 2]> {
        self.ghost_at
    }

    /// The map point in the middle of the view.
    pub(crate) fn middle(&self) -> [f64; 2] {
        self.shown_center
    }

    fn to_screen(&self, rect: Rect, p: [f64; 2]) -> Pos2 {
        let c = rect.center();
        let (s, o) = (self.shown_scale, self.shown_center);
        Pos2::new(c.x + ((p[0] - o[0]) * s) as f32, c.y + ((p[1] - o[1]) * s) as f32)
    }

    /// `p` moved into the part of the view the cursor is kept in (24 points inside the canvas),
    /// then onto the map.
    fn in_view(&self, rect: Rect, p: [f64; 2], extent: [f64; 4]) -> [f64; 2] {
        let inner = rect.shrink(24.0);
        if !inner.is_positive() || self.shown_scale <= 0.0 {
            return p;
        }
        let (lo, hi) = (self.to_map(rect, inner.min), self.to_map(rect, inner.max));
        let mut q = p;
        for a in 0..2 {
            q[a] = q[a].clamp(lo[a], hi[a]).clamp(extent[a], extent[a + 2]);
        }
        q
    }

    fn to_map(&self, rect: Rect, p: Pos2) -> [f64; 2] {
        let c = rect.center();
        let (s, o) = (self.shown_scale, self.shown_center);
        [o[0] + f64::from(p.x - c.x) / s, o[1] + f64::from(p.y - c.y) / s]
    }

    /// Takes the canvas's new place `rect` in the window `window`. When a side panel or a row of a bar comes or goes beside it, the
    /// map stays where it is on the screen, so a click or a stroke under way lands where it was aimed; another size of the window
    /// keeps the middle of the view, until the bars, whose rows follow a frame later, have settled in it.
    fn stand_still(&mut self, rect: Rect, window: Rect) {
        let (was, scale) = (std::mem::replace(&mut self.rect, rect), self.shown_scale);
        let same = std::mem::replace(&mut self.window, window) == window;
        self.settling = !same || !self.fitted || self.settling && was != rect;
        if !self.settling && was.is_positive() && rect.is_positive() && scale > 0.0 {
            let by = rect.center() - was.center();
            self.center[0] += f64::from(by.x) / scale;
            self.center[1] += f64::from(by.y) / scale;
        }
    }

    /// The view as drawn, from the view asked for (see [`Canvas::shown_scale`]). On the GPU path:
    /// `q` = quanta per physical pixel, rounded; a screen pixel `X` lies on zoomed pixel
    /// `X + centre·QPM/q − c·ppp` (`c` the rect's centre in points), so the centre is moved, by
    /// under half a pixel, until that is whole, and the target's pixel 0 is zoomed pixel
    /// `round(rect.min·ppp)` plus it.
    fn snap(&mut self) {
        let ppp = self.pixels_per_point;
        if !self.route.is_gpu() || self.rect.width() <= 0.0 || ppp <= 0.0 {
            (self.shown_scale, self.shown_center, self.grid) = (self.scale, self.center, None);
            return;
        }
        let qpm = fantasymapcraft_base::QUANTA_PER_MU as f64;
        let q = (qpm / (self.scale * ppp)).round().clamp(1.0, MAX_Q);
        let c = self.rect.center();
        let mut offset = [0i64; 2];
        for (a, (centre, min)) in [(f64::from(c.x), f64::from(self.rect.min.x)), (f64::from(c.y), f64::from(self.rect.min.y))].into_iter().enumerate() {
            let d = (self.center[a] * qpm / q - centre * ppp).round();
            self.shown_center[a] = (d + centre * ppp) * q / qpm;
            offset[a] = d as i64 + (min * ppp).round() as i64;
        }
        self.shown_scale = qpm / (q * ppp);
        self.grid = Some(PixelGrid { q: q as u32, offset });
    }

    /// How the canvas draws this frame, on `host`'s GPU when it can: makes the GPU canvas once,
    /// readies its target and atlas for the canvas's size, and forgets the tiles when the path
    /// changed or the atlas was made anew.
    fn choose_route(&mut self, host: Option<&gpu::GpuHost>) {
        let rect = self.rect;
        let ppp = self.pixels_per_point as f32;
        let side = |a: f32, b: f32| u32::try_from(((b * ppp).round() - (a * ppp).round()) as i64).unwrap_or(0).max(1);
        self.px = [side(rect.min.x, rect.max.x), side(rect.min.y, rect.max.y)];
        if self.gpu.is_none()
            && self.gpu_failed.is_none()
            && let Some(h) = host
        {
            match GpuCanvas::new(h) {
                Ok(g) => self.gpu = Some(g),
                Err(e) => self.gpu_failed = Some(e),
            }
        }
        // A device lost or failed while it drew: nothing is asked of it, and the picture goes on without it.
        if let Some(why) = host.and_then(|h| h.gpu.usable().err()) {
            self.gpu_failed = Some(why.to_string());
        }
        // egui-wgpu draws a window larger than the device's textures smaller than it is: only what goes by egui's own points is
        // in its place there, as the tiles of the CPU path do (#323).
        let window = [self.window.width(), self.window.height()].map(|s| (s * ppp).round() as u32);
        let too_large =
            host.map(|h| h.gpu.caps().max_texture_side()).filter(|max| window.iter().any(|side| side > max) && self.px.iter().all(|side| side <= max));
        let grow = self.over_limit;
        // A target or atlas the device refused is said once and not asked for again until the
        // view's size or the allowance changes.
        let asked = (self.px, self.surface_allowance);
        let refused = self.refused.as_ref().filter(|(at, _)| *at == asked).map(|(_, e)| e.clone());
        let mut lost = false;
        let route = match (&mut self.gpu, &self.gpu_failed, refused) {
            (_, Some(e), _) => Route::Cpu(CpuWhy::Failed(e.clone())),
            (None, None, _) => Route::Cpu(CpuWhy::NoAdapter),
            (Some(_), None, Some(e)) => Route::Cpu(CpuWhy::Failed(e)),
            (Some(_), None, None) if let Some(max) = too_large => Route::Cpu(CpuWhy::WindowTooLarge { width: window[0], height: window[1], max }),
            (Some(g), None, None) => match g.prepare(self.px[0], self.px[1], self.surface_allowance, grow) {
                Ok(remade) => {
                    if remade {
                        self.tiles.retain(|_, t| matches!(t.held, Held::Texture(_)));
                        self.staged.retain(|_, t| matches!(t.held, Held::Texture(_)));
                        self.blocked.clear();
                        lost = true;
                    }
                    self.refused = None;
                    g.route()
                }
                Err(CpuWhy::Failed(e)) => {
                    self.refused = Some((asked, e.clone()));
                    Route::Cpu(CpuWhy::Failed(e))
                }
                Err(why) => Route::Cpu(why),
            },
        };
        // The live coast's tiles went with the atlas.
        if lost {
            self.live_reset();
        }
        if route.is_gpu() != self.route.is_gpu() {
            self.forget_all();
        }
        if !route.is_gpu()
            && let Some(g) = &mut self.gpu
        {
            g.release();
            self.simplified = None;
        }
        self.route = route;
    }

    /// The window has another graphics device, or none ([`crate::lost`]): everything drawn is gone with the old one.
    pub(crate) fn graphics_changed(&mut self) {
        // First, so that nothing is taken back into it.
        self.gpu = None;
        self.gpu_failed = None;
        self.refused = None;
        self.forget_all();
        self.overview = None;
        self.pictures.clear();
        self.ghosts = overlay::Ghosts::default();
        self.spray_ghosts = overlay::Ghosts::default();
        self.place_ghost.clear();
        self.changed.forget_pictures();
        if let Some(lift) = &mut self.lift {
            lift.forget_pictures();
        }
        self.roll.forget_picture();
        self.reference.forget_texture();
        self.allowance_for = None;
    }

    /// How the canvas draws, and why on the CPU.
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// What the GPU's textures hold, in bytes, for the session's ledger (its surfaces).
    pub fn surface_bytes(&self) -> u64 {
        self.gpu.as_ref().map_or(0, GpuCanvas::bytes)
    }

    /// The most the GPU's textures may hold (the session's surface allowance), from the next frame.
    pub fn set_surface_allowance(&mut self, bytes: u64) {
        self.surface_allowance = bytes;
    }

    /// The GPU canvas's atlas slots (0 on the CPU path).
    pub fn atlas_slots(&self) -> usize {
        if self.route.is_gpu() { self.gpu.as_ref().map_or(0, GpuCanvas::slots) } else { 0 }
    }

    /// What the GPU canvas shows: the map area its target covers and the target read back (waits
    /// for the device); `None` on the CPU path. For tests and tools.
    pub fn picture(&self) -> Option<Result<Shown, String>> {
        if !self.route.is_gpu() {
            return None;
        }
        let g = self.gpu.as_ref()?;
        let picture = g.picture()?;
        let pixels = match g.read_back()? {
            Ok(p) => p,
            Err(e) => return Some(Err(e)),
        };
        let (grid, q) = (picture.grid, i64::from(picture.grid.q));
        let at = |x: i64, y: i64| fantasymapcraft_geom::GridPoint::new(x * q, y * q);
        let (w, h) = (i64::from(pixels.width()), i64::from(pixels.height()));
        let area = GridRect::new(at(grid.offset[0], grid.offset[1]), at(grid.offset[0] + w, grid.offset[1] + h));
        Some(Ok(Shown { area, pixels, warp: self.warp, complete: picture.complete, corner: self.rect.min }))
    }

    /// Draws the canvas into `ui`'s remaining space. `tool` is the active canvas tool (steps,
    /// brush or armed symbol; with [`ToolView::None`], `self.pan` says whether Pan or Select is in
    /// hand); `label` is the canvas's accessible state.
    pub fn show(&mut self, ui: &mut Ui, scene: Scene<'_>, tool: ToolView<'_>, label: &str, focus: bool, keys: &mut crate::keys::Keys) -> Events {
        let line = if let ToolView::Label(points) = &tool { Some(*points) } else { None };
        let tracing = matches!(tool, ToolView::Reference);
        let proposing = matches!(tool, ToolView::Proposal(_));
        let around: &[[f64; 2]] = if let ToolView::Proposal(p) = &tool { p } else { &[] };
        let ghost_to = if let ToolView::Place(_, to) = &tool { *to } else { None };
        let (steps, brush, placing, ghost) = match tool {
            ToolView::None | ToolView::Reference | ToolView::Proposal(_) => (None, None, false, None),
            ToolView::Steps(s) => (Some(s), None, false, None),
            ToolView::Brush(b) => (None, Some(b), false, None),
            ToolView::Place(g, _) => (None, None, true, g),
            ToolView::Label(_) => (None, None, true, None),
        };
        let map = scene.map;
        // What the tiles, the coast treatments and the navigator draw: the scale candidate in the
        // scene's place while it is of the scene's view (D217); hit testing stays with the scene.
        let candidate = self.candidate.clone();
        let tiles = tiles_scene(candidate.as_ref(), scene);
        let t = Tokens::get(ui.ctx());
        let mut events = Events::default();
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.stand_still(rect, ui.ctx().content_rect());
        self.pixels_per_point = f64::from(ui.ctx().pixels_per_point());
        self.choose_route(scene.gpu);
        // The faces are part of every tile's key: tiles drawn with other faces (none, before the
        // session had them) are drawn again, the navigator too.
        let faces = scene.fonts.digest();
        if self.drawn_with != Some(faces) {
            self.forget_all();
            self.overview = None;
            self.drawn_with = Some(faces);
        }
        self.snap();
        // The coast treatments (R5 CO1b B2): what the worker finished taken, the next started,
        // kept within their share of the allowance, and whether the view's tiles wait for one.
        let part = within(self.parts.as_ref(), FramePart::Coasts);
        let on = self.on_screen().area();
        self.coasts.frame(tiles.map, tiles.view, tiles.look, on, self.allowance);
        self.coasts.fit(self.allowance, tiles.map);
        // With no clock (a canvas drawn without the editor), nothing waits.
        let clock = self.clock.clone();
        let mut now = clock.map(|c| move || c.now().as_secs_f64() * 1000.0);
        // The wait is the stored view's: a scale candidate's fresh view each change (D217) does
        // not start it again.
        self.coast_hold = self.coasts.holding(tiles.map, scene.view, on, now.as_mut().map(|f| f as &mut dyn FnMut() -> f64));
        // The lands' rough edges (#328 PR 4a): what the worker finished taken, the next started,
        // and the tiles an edge kept or let go changes drawn again, the others kept.
        self.edges.frame(tiles.map, tiles.view, tiles.look, tiles.packs, on, self.allowance);
        let touched = self.edges.take_touched();
        if !touched.is_empty() {
            self.lands_arrived(&touched);
        }
        self.coast_hold = self.edges.holding(self.coast_hold, on, now.as_mut().map(|f| f as &mut dyn FnMut() -> f64));
        drop(part);
        let of = (tiles.view, self.coasts.generation());
        if self.generation_of != Some(of) {
            self.generation += 1;
            self.generation_of = Some(of);
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, label));
        // A primary press on the canvas gives it the keyboard, so Escape and Space act there next.
        if focus || response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            response.request_focus();
        }
        let extent = extent_mu(map.meta().extent);
        // The rolls beyond a map that lies whole on its paper (D330) are seen with it; it is worked on within its page.
        let seen = fantasymapcraft_derive::rolled::beyond(map).map_or(extent, |b| extent_mu(b.seen));
        if !self.fitted && rect.width() > 1.0 && rect.height() > 1.0 {
            self.fit(rect, seen);
            self.cursor = self.center;
            self.fitted = true;
        }
        // Rolls that come to lie past the page are brought into sight where all there was before them was.
        if let Some(before) = self.seen.replace(seen).filter(|b| *b != seen)
            && self.holds(rect, before)
            && !self.holds(rect, seen)
        {
            self.fit(rect, seen);
        }

        if self.fit_size.is_none() && rect.width() > 1.0 && rect.height() > 1.0 {
            // Even a supplied opening view takes its default from Fit, before zoom input.
            let saved = self.scale;
            let (w, h) = (seen[2] - seen[0], seen[3] - seen[1]);
            self.scale = (f64::from(rect.width()) / w).min(f64::from(rect.height()) / h).clamp(MIN_SCALE, MAX_SCALE) * 0.9;
            self.snap();
            self.fit_size = Some((self.shown_scale, self.pixels_per_point));
            self.scale = saved;
            self.snap();
        }

        // Input (see the module doc): the middle button's drag and a drag with Space held pan, and
        // the primary button's with Pan in hand; the wheel zooms around the pointer; a primary
        // click places a point or selects; a primary press paints; a primary drag with Select
        // draws a box; a right-click opens a menu.
        let tool = steps.is_some() || brush.is_some() || placing || tracing || proposing;
        let pan = self.pan;
        let selecting = !tool && !pan;
        let (space, down, released) = ui.input(|i| (i.key_down(egui::Key::Space), i.pointer.any_down(), i.pointer.any_released()));
        // Whether a stroke was under way as the frame began: an Escape that cancels it does not
        // also put the brush away.
        let stroking = self.gesture.is_some();
        if self.swallow && !down && !released {
            self.swallow = false;
        }
        // A press on the canvas while the picker is open closes it (the picker says so and gives
        // the canvas the keyboard) and does nothing else; a right press opens it again where it
        // is released.
        let popup = self.picker.is_some() || self.menu.is_some();
        // Nothing under a menu is marked but what it is about, whatever tool is in hand; the brushes are about nothing there.
        self.select.under_menu = popup;
        self.select.set_aside = self.picker.is_some() || tool && self.menu.is_none() && !self.select.chosen_now;
        if (popup && response.hovered() && ui.input(|i| i.pointer.any_pressed() && !i.pointer.button_pressed(egui::PointerButton::Secondary)))
            || (self.search_open && response.hovered() && ui.input(|i| i.pointer.any_pressed()))
        {
            if popup {
                self.dismissed = true;
            }
            self.swallow = true;
        }
        // A primary press where the rolled paper hides the map changes nothing under it, said (D26);
        // a drag that pans still does, and the reference picture lies over the roll.
        if !space
            && !pan
            && !tracing
            && !self.swallow
            && response.hovered()
            && ui.input(|i| i.pointer.primary_pressed())
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
            && self.roll.hides(self.to_map(rect, at))
        {
            self.swallow = true;
            events.said.push(roll::hidden_said(keys.chord_words("view.peek_roll")));
        }
        // A pointer press while Space is held makes its release no tap.
        if ui.input(|i| i.pointer.any_pressed())
            && let Some(panned) = &mut self.space
        {
            *panned = true;
        }
        let space_pan = space && self.gesture != Some(Gesture::Pointer);
        let pan = response.dragged_by(egui::PointerButton::Middle)
            || (space_pan && response.dragged())
            || (pan && !tool && response.dragged_by(egui::PointerButton::Primary) && !self.swallow);
        if pan {
            let d = response.drag_delta();
            self.center[0] -= f64::from(d.x) / self.shown_scale;
            self.center[1] -= f64::from(d.y) / self.shown_scale;
            self.snap();
            if space_pan && let Some(panned) = &mut self.space {
                *panned = true;
            }
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0
                && let Some(at) = response.hover_pos()
            {
                let before = self.to_map(rect, at);
                self.zoom_by(if scroll > 0.0 { 1.1 } else { 1.0 / 1.1 });
                self.snap();
                let after = self.to_map(rect, at);
                self.center[0] += before[0] - after[0];
                self.center[1] += before[1] - after[1];
                self.snap();
            }
        }
        // Selecting ([`select`]): once a frame the selection is pruned after an edit, what the
        // workers finished taken and the index the view needs started (with Select in hand).
        let on = self.on_screen();
        // Cancellation must precede index completion and any queued move taken below.
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let mut held_escape = self.select.holding_press() && escape;
        let clicks_dropped = selecting && escape && self.select.drop_clicks();
        if held_escape {
            events.said.extend(self.select.cancel_held("Drag cancelled."));
        } else if selecting && !response.has_focus() {
            events.said.extend(self.select.cancel_held("Drag cancelled: the canvas lost focus."));
        }
        let part = within(self.parts.as_ref(), FramePart::Selection);
        let drawn = self.reach(ui, rect, map, extent);
        self.select.reach = Some(drawn);
        // A menu waits for what is under it, whatever tool is in hand; a press or Escape calls it off.
        if escape || ui.input(|i| i.pointer.primary_pressed()) {
            self.asked = None;
        }
        events.said.extend(self.select.frame(&scene, &on, selecting || self.asked.is_some()));
        drop(part);
        // The layer a click held for the index went to, in the frame that made it.
        events.enter = self.select.take_entered();
        // Escape for a click whose index came this very frame is used up by it; while the index is
        // still being built, it goes on to stop the build.
        if clicks_dropped && !held_escape && !self.select.building() {
            events.said.push(tr("Click cancelled.").to_owned());
            held_escape = true;
        }
        // Validate any live point drag/nudge against the current view and selection.
        let editing_points = selecting && self.select.polygon().is_empty();
        self.points.follow(&self.select);
        let target_now = self.points.target(map, &self.select, editing_points);
        self.points.validate(scene.view, target_now);
        // The transform box (V5b2): with Select in hand, no polygon, box or move under way.
        let boxable = editing_points && !self.select.moving() && !self.select.drawing_box();
        events.said.extend(self.transform.update((map, scene.look, scene.packs), &self.select, scene.view, boxable));
        let room = self.select.one_room().filter(|_| boxable);
        events.said.extend(self.room_box.update(map, room, (scene.view.0, self.select.generation()), self.select.room_snapper));
        let transform_escaped = (self.transform.changing() || self.room_box.dragging()) && ui.input(|i| i.key_pressed(egui::Key::Escape));
        if transform_escaped {
            events.said.extend(self.transform.cancel());
            events.said.extend(self.room_box.cancel());
        }
        // The reference picture, over the map whichever tool is in hand; placed with its own.
        let picture = map.reference();
        events.said.extend(self.reference.frame(ui.ctx(), picture, tracing, self.allowance));
        let reference_escaped = escape && self.reference.changing();
        if reference_escaped {
            events.said.extend(self.reference.cancel());
        }
        if space || self.swallow {
            // Space in a drag pans from there: the drag's release would not be the picture's.
            if self.reference.dragging() {
                events.said.extend(self.reference.cancel());
            }
        } else if tracing && let Some(picture) = picture {
            events.reference = self.reference.pointer(ui, &response, &on, picture);
        }
        // The index is counted with the caches: the tiles keep to what is left beside it.
        self.trim();
        let mut points_used = points::PointerUse::default();
        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
        if selecting && !self.swallow && !space {
            if editing_points {
                points_used = self.point_pointer(ui, &response, map, scene.view, &on, &mut events);
            }
            // The transform box's handles come before Select's own gestures (a drag from the body
            // still moves).
            let (transform_used, transform_said) =
                if points_used.drag { (false, None) } else { self.transform.pointer(ui, &response, &on, &mut events.transform) };
            events.said.extend(transform_said);
            let (room_used, resized) = if points_used.drag || transform_used { (false, None) } else { self.room_box.pointer(ui, &response, &on) };
            events.resize_room = resized;
            let transform_used = transform_used || room_used;
            if !points_used.drag && !transform_used {
                if response.drag_started_by(egui::PointerButton::Primary)
                    && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                {
                    self.select.press(map, on.map(origin), &on, shift, alt);
                }
                if response.dragged_by(egui::PointerButton::Primary)
                    && let Some(at) = response.interact_pointer_pos()
                {
                    self.select.drag(on.map(at), &on);
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    events.said.extend(self.select.release(shift, alt));
                    events.move_objects = self.select.take_move();
                }
            }
            // In Polygon mode a double-click only closes the polygon (its first click placed a
            // point or closed it already); it never falls through to a click, which would begin a
            // new polygon and drop the shape just closed (review round 1).
            if !points_used.click && !transform_used {
                let polygon_mode = self.select.settings.mode == select::Mode::Polygon;
                if response.double_clicked_by(egui::PointerButton::Primary) && polygon_mode {
                    if self.select.polygon().len() >= 3 {
                        events.said.extend(self.select.close(shift, alt));
                    }
                } else if response.clicked()
                    && ui.input(|i| i.pointer.primary_clicked())
                    && let Some(at) = response.interact_pointer_pos()
                {
                    if response.double_clicked_by(egui::PointerButton::Primary) {
                        self.select.click_anew();
                    }
                    let c = self.select.click(map, on.map(at), &on, shift, alt);
                    self.points.undismiss();
                    events.said.extend(c.said);
                    events.enter = c.enter;
                }
            }
            // A press held for the index (#533) resolved in `frame` may have its move ready now,
            // with no drag stopping this frame to release it.
            if events.move_objects.is_none() {
                events.move_objects = self.select.take_move();
            }
        }
        let over = response.hover_pos().filter(|_| selecting && !response.dragged() && !self.points.is_dragging() && !self.transform.dragging());
        self.select.hover(map, &on, over, alt);
        // A polygon is drawn on to the pointer, or to the keyboard cursor while the canvas has it.
        self.select.tip = over.map(|p| on.map(p)).or(response.has_focus().then_some(self.cursor));
        // Escape stops a box being drawn wherever the keyboard is, as it cancels a brush's drag.
        if selecting
            && !response.has_focus()
            && (self.select.drawing_box() || self.select.moving() || self.select.holding_press())
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            events.said.extend(self.select.escape(map));
        }
        if !steps.as_ref().is_some_and(|s| s.accepts_lasso) {
            self.lasso = None;
            // A tool that draws no freehand line (Room, a Battle wall) still has corners a drag moves.
            if !steps.as_ref().is_some_and(|s| s.movable) {
                self.steps_moving = None;
            }
        }
        // Escape cancels a fill lasso drag wherever focus is, as it cancels a selection box drag.
        let mut lasso_escaped = false;
        if self.lasso.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.lasso = None;
            events.move_point = self.steps_moving.take();
            lasso_escaped = !steps.as_ref().is_some_and(|s| s.extends_lasso && !s.movable);
            events.said.push(tr("Drag cancelled.").to_owned());
        }
        // The line of a label being dragged goes with its tool, for a pan, whose view would bend
        // it, and with the window's focus, which may take the release; Escape drops it and keeps
        // the tool.
        if line.is_none() {
            self.line_drag = None;
        } else if self.line_drag.is_some()
            && (escape || space || pan || ui.input(|i| !i.focused || i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false)))))
        {
            self.line_drag = None;
            lasso_escaped |= escape;
            events.said.push(tr("Drag cancelled.").to_owned());
        }
        // A pan ends a point's drag, which would otherwise go on with the view's: the point goes back.
        if self.steps_moving.is_some() && (space || ui.input(|i| i.pointer.middle_down())) {
            self.lasso = None;
            events.move_point = self.steps_moving.take();
            events.said.push(tr("Drag cancelled.").to_owned());
        }
        // Point-tool gestures use their own click radius, independent of egui's hold timer.
        if let Some(steps) = &steps
            && steps.extends_lasso
        {
            if !space
                && !self.swallow
                && response.hovered()
                && ui.input(|i| i.pointer.primary_pressed())
                && let Some(origin) = ui.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => Some(*pos),
                        _ => None,
                    })
                })
            {
                let near = |p: &[f64; 2]| on.screen(*p).distance(origin) <= STEP_REACH_PT;
                self.steps_moving = steps
                    .points
                    .iter()
                    .rposition(near)
                    .filter(|_| steps.movable && steps.points.len() <= MAX_STEP_HANDLES)
                    .and_then(|i| Some((i, *steps.points.get(i)?)));
                self.lasso = Some(vec![on.map(origin)]);
                self.steps_far = false;
                self.steps_origin = origin;
            }
            if let Some(pts) = &mut self.lasso {
                let origin = self.steps_origin;
                let moves = ui.input(|i| {
                    i.events
                        .iter()
                        .filter_map(|e| match e {
                            egui::Event::PointerMoved(p) => Some(*p),
                            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => Some(*pos),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                });
                for at in moves {
                    self.steps_far |= origin.distance(at) > 12.0;
                    if pts.last().is_none_or(|p| on.screen(*p).distance(at) >= 1.5) {
                        if pts.len() >= fantasymapcraft_tools::scatter::MAX_LASSO_POINTS {
                            let mut index = 0;
                            pts.retain(|_| {
                                index += 1;
                                index % 2 == 1
                            });
                        }
                        pts.push(on.map(at));
                    }
                }
            }
            if let (Some((i, _)), Some(pts)) = (self.steps_moving, &self.lasso)
                && self.steps_far
            {
                events.move_point = pts.last().map(|p| (i, *p));
            }
            // A release can lose egui's drag ownership (Space or another button).
            if (!ui.input(|i| i.pointer.primary_down()) || response.drag_stopped())
                && let Some(mut pts) = self.lasso.take()
            {
                if self.steps_far {
                    if let Some(at) = ui.input(|i| i.pointer.latest_pos())
                        && pts.last().is_none_or(|p| on.screen(*p).distance(at) > 0.0)
                    {
                        if pts.len() >= fantasymapcraft_tools::scatter::MAX_LASSO_POINTS {
                            pts.pop();
                        }
                        pts.push(on.map(at));
                    }
                    match self.steps_moving.take() {
                        Some((i, _)) => events.move_point = pts.last().map(|p| (i, *p)),
                        None => events.lasso = Some(pts),
                    }
                    self.steps_click = None;
                } else {
                    let origin = self.steps_origin;
                    let now = ui.input(|i| i.time);
                    let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
                    let double = response.double_clicked_by(egui::PointerButton::Primary)
                        || self.steps_click.is_some_and(|(time, pos)| now - time <= delay && pos.distance(origin) <= 12.0);
                    let same = steps.points.last().is_some_and(|p| on.screen(*p).distance(origin) <= 12.0)
                        || (steps.closed && steps.points.len() >= 3 && on.screen(steps.points[0]).distance(origin) <= 12.0);
                    let triple = response.triple_clicked_by(egui::PointerButton::Primary);
                    // A click on a point that can be moved puts no other on it.
                    if !triple && (!double || !same) && self.steps_moving.take().is_none() {
                        events.point = Some(pts[0]);
                    }
                    events.finish = double || (triple && !steps.points.is_empty());
                    self.steps_click = if double { None } else { Some((now, origin)) };
                }
            }
        } else {
            self.steps_click = None;
        }
        lasso_escaped |=
            self.rect_pointer(ui, &response, &on, steps.as_ref().and_then(|s| Some((s.rect?, s.points.first().copied()))), (escape, space || pan), &mut events);
        // A click by the pointer itself: egui also reports Space and Enter on the focused canvas
        // as a click, and those are read as keys below.
        if let Some(steps) = &steps
            && !space
            && !self.swallow
            && !steps.extends_lasso
            && steps.rect.is_none()
        {
            // Corner handles of a tool with no freehand line (review of #885): a drag from one moves it, apart from
            // any drawing; Escape puts it back.
            if steps.movable && !steps.accepts_lasso {
                if response.drag_started_by(egui::PointerButton::Primary)
                    && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                {
                    self.steps_moving = steps
                        .points
                        .iter()
                        .rposition(|p| on.screen(*p).distance(origin) <= STEP_REACH_PT)
                        .filter(|_| steps.points.len() <= MAX_STEP_HANDLES)
                        .and_then(|i| Some((i, *steps.points.get(i)?)));
                }
                if let Some((i, from)) = self.steps_moving {
                    if escape {
                        self.steps_moving = None;
                        lasso_escaped = true;
                        events.move_point = Some((i, from));
                        events.said.push(tr("Drag cancelled.").to_owned());
                    } else if let Some(at) = response
                        .interact_pointer_pos()
                        .filter(|_| response.dragged_by(egui::PointerButton::Primary) || response.drag_stopped_by(egui::PointerButton::Primary))
                    {
                        events.move_point = Some((i, on.map(at)));
                    }
                    if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                        self.steps_moving = None;
                    }
                }
            }
            if steps.accepts_lasso {
                if response.drag_started_by(egui::PointerButton::Primary) {
                    if steps.points.is_empty() {
                        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                            self.lasso = Some(vec![self.to_map(rect, origin)]);
                        }
                    } else {
                        events.said.push(
                            tr("A drag does nothing while placing polygon points: click or Space to add points, Enter to fill, Escape to cancel.").to_owned(),
                        );
                    }
                }
                if response.dragged_by(egui::PointerButton::Primary)
                    && let Some(pts) = &mut self.lasso
                    && let Some(at) = response.interact_pointer_pos()
                {
                    let far = pts.last().is_none_or(|l| on.screen(*l).distance(at) >= select::LASSO_PT as f32);
                    if far {
                        if pts.len() >= fantasymapcraft_tools::scatter::MAX_LASSO_POINTS {
                            let mut i = 0;
                            pts.retain(|_| {
                                i += 1;
                                i % 2 == 1
                            });
                        }
                        pts.push(on.map(at));
                    }
                }
                if response.drag_stopped_by(egui::PointerButton::Primary)
                    && let Some(mut pts) = self.lasso.take()
                {
                    if let Some(at) = response.interact_pointer_pos()
                        && pts.len() < fantasymapcraft_tools::scatter::MAX_LASSO_POINTS
                        && pts.last().is_none_or(|l| on.screen(*l).distance(at) >= 1.0)
                    {
                        pts.push(on.map(at));
                    }
                    events.lasso = Some(pts);
                }
            }
            let primary_double = response.double_clicked_by(egui::PointerButton::Primary);
            let primary_triple = response.triple_clicked_by(egui::PointerButton::Primary);
            if primary_double || (primary_triple && !steps.points.is_empty()) {
                if let Some(at) = response.interact_pointer_pos() {
                    let click_dist = ui.ctx().options(|o| o.input_options.max_click_dist);
                    let same_as_last = steps.points.last().is_some_and(|&last| self.to_screen(rect, last).distance(at) <= click_dist);
                    let same_as_first = steps.closed
                        && steps.points.len() >= 3
                        && steps.points.first().is_some_and(|&first| self.to_screen(rect, first).distance(at) <= click_dist);
                    if !same_as_last && !same_as_first {
                        events.point = Some(self.to_map(rect, at));
                    }
                }
                events.finish = true;
            } else if primary_triple {
                // Ignore a third quick click after a double-click finished the shape so it does
                // not leave a stray first point of a new shape.
            } else if response.clicked()
                && ui.input(|i| i.pointer.primary_clicked())
                && let Some(at) = response.interact_pointer_pos()
            {
                events.point = Some(self.to_map(rect, at));
            }
        }
        if placing
            && response.clicked()
            && !space
            && !self.swallow
            && ui.input(|i| i.pointer.primary_clicked())
            && let Some(at) = response.interact_pointer_pos()
        {
            events.place = Some(self.to_map(rect, at));
        }
        if line.is_some() && !space && !self.swallow {
            self.label_drag(ui, &response, &on, &mut events);
        }
        if response.secondary_clicked() && !self.swallow && self.gesture != Some(Gesture::Pointer) {
            events.picker = response.interact_pointer_pos();
        }
        // The keyboard cursor follows the view (a pan, a zoom, the navigator) unless a keyboard
        // stroke is down. Clamping onto an off-screen map edge can still leave it unseen;
        // keyboard painting and placement below refuse that position.
        if self.gesture != Some(Gesture::Keys) {
            self.cursor = self.in_view(rect, self.cursor, extent);
        }
        if brush.is_some() {
            // An eraser reaches what is seen, its circle to the last tile's edge; what paints stops at the page.
            let to = match (brush.as_ref().filter(|b| b.rubs), drawn.seen) {
                (Some(b), Some(seen)) => {
                    let (seen, r) = (extent_mu(seen), b.kept.map_or(b.radius, |k| k(self.shown_scale, self.pixels_per_point)));
                    [extent[0].min(seen[0] + r), extent[1].min(seen[1] + r), extent[2].max(seen[2] - r), extent[3].max(seen[3] - r)]
                }
                _ => extent,
            };
            // With nothing of the map in view an eraser would take what is not seen.
            let blind = brush.as_ref().is_some_and(|b| b.rubs) && drawn.seen.is_none();
            if self.pointer_pens(ui, &response, rect, to, space || self.swallow || blind, &mut events.pens) {
                events.said.push(roll::hidden_said(keys.chord_words("view.peek_roll")));
            }
            // Keyboard painting ends where focus leaves the canvas: no pen stays down unseen.
            if self.gesture == Some(Gesture::Keys) && !response.has_focus() {
                events.pens.push(brush::Pen::Up(Some(self.cursor)));
                self.gesture = None;
            }
        } else {
            self.gesture = None;
        }
        events.focused = response.has_focus();
        self.focused = events.focused;
        self.pointing = ui.input(|i| i.events.iter().fold(self.pointing, pointing_after));
        // The selection's keys (nudge, turn and resize) are read here, the one shared path, with
        // the canvas focused, with a row of the tree of Layers holding the keyboard (#655) or beside Properties:
        // a text field holding it (a rename in the tree, say) keeps them, as the tree keeps its
        // plain arrows. The canvas's own keys below stay the canvas's.
        let selection_keys = response.has_focus() || (self.layers_focused && !ui.ctx().text_edit_focused());
        // A refusal latch lasts only while its key is down, read here on every frame — with no
        // focus or nothing selected too — so a release the handlers below never see cannot
        // swallow the next press (#613).
        let now = ui.input(|i| i.time);
        self.nudged.take_if(|(ended, ids)| now - *ended > NUDGE_JOIN_S || *ids != self.select.chosen());
        if !keys.canvas_nudge_held(ui.ctx()) {
            self.nudge_cancelled = false;
            self.nudge_told = false;
        }
        let arrow_down = ui.input(|i| [egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::ArrowUp, egui::Key::ArrowDown].iter().any(|k| i.key_down(*k)));
        if !keys.canvas_transform_held(ui.ctx()) {
            self.transform.let_go();
            if !arrow_down {
                self.reference.keys_up();
            }
        }
        if !response.has_focus() {
            events.reference = events.reference.or(self.reference.blurred());
        }
        // #447 item 1: a nudge held while the selection is emptied or changed, a polygon is
        // started, another tool is taken or the map itself changes is dropped, said once with
        // the reason, as a held R, + or − is since #479: its repeats are ignored until let go
        // (`nudge_cancelled`, cleared above once let go). Escape keeps its own path below, and a
        // release or a focus loss with nothing changed still commits below.
        if self.selection_nudge && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            let changed = self.nudge_at.is_some_and(|(generation, view)| generation != self.select.generation() || view != scene.view);
            let reason = if !selecting {
                Some(tr("Move cancelled: another tool was taken.").to_owned())
            } else if !self.select.polygon().is_empty() {
                Some(tr("Move cancelled: a polygon was started.").to_owned())
            } else if changed || self.select.is_empty() {
                Some(tr("Move cancelled: the selection or the map changed.").to_owned())
            } else {
                None
            };
            if let Some(reason) = reason {
                if self.select.moving() {
                    // Cancels the move preview only (its first priority); its words are not
                    // used: the reason above is said instead, once.
                    self.select.escape(map);
                }
                events.said.push(reason);
                self.nudge_cancelled = true;
                self.selection_nudge = false;
                self.nudge_at = None;
            }
        }
        if !selecting {
            if self.selection_nudge {
                // Escape in the same frame as the tool change: the drop above stood down for
                // it, so the cancellation is said here as Escape says it.
                if let Some(said) = self.select.escape(map) {
                    events.said.push(said);
                }
            }
            self.selection_nudge = false;
            self.nudge_at = None;
        }
        // An opening selected alone slides along its wall, a step a press (R7).
        if let Some((plan, id)) = self.select.opening().filter(|_| selecting && selection_keys && self.select.polygon().is_empty()) {
            let (nudge, _) = keys.canvas_nudge(ui.ctx());
            if !nudge.is_none() {
                events.slide_opening = Some((plan, id, nudge.steps(8.0)));
            }
        }
        // An arrow after a click that waits for the index moves what the click selects, once it has.
        let waits = selecting && selection_keys && self.select.holding_click() && !self.selection_nudge;
        if waits {
            let (nudge, _) = keys.canvas_nudge(ui.ctx());
            if !nudge.is_none() {
                self.select.hold_then(select::Then::Move(nudge));
            }
        }
        if let Some(select::Then::Move(by)) = self.select.take_due(|then| matches!(then, select::Then::Move(_)))
            && !self.select.is_empty()
        {
            events.move_objects = Some((self.select.chosen(), self.select.nudge_by(map, by, self.shown_scale)));
        }
        if !waits
            && selecting
            && selection_keys
            && !self.select.is_empty()
            && self.select.polygon().is_empty()
            && (!self.select.moving() || self.selection_nudge)
        {
            let (nudge, held) = keys.canvas_nudge(ui.ctx());
            // #613: a nudge that starts with no part of the selection in view is refused, said
            // once a press, and the held key starts nothing until let go. A nudge already under
            // way began in view and ends normally, wherever its own movement took it.
            let starting = !self.selection_nudge && !nudge.is_none();
            if starting && !self.nudge_told && self.select.selected_bounds(map).is_some_and(|b| !on.shows_bounds(b)) {
                self.nudge_told = true;
                events.said.push(selection_out_of_view_said());
            }
            if !self.nudge_cancelled && !self.nudge_told && !nudge.is_none() {
                if starting {
                    self.nudge_joins = self.nudged.take().is_some();
                }
                let by = self.select.nudge_by(map, nudge, self.shown_scale);
                self.select.nudge(by);
                self.nudge_at.get_or_insert((self.select.generation(), scene.view));
                self.selection_nudge = true;
            }
            if self.selection_nudge && !held && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.select.release(false, false);
                events.move_objects = self.select.take_move();
                events.nudge = self.nudge_ended(ui.input(|i| i.time), events.move_objects.as_ref());
                self.selection_nudge = false;
                self.nudge_at = None;
            }
        }
        if self.selection_nudge && !selection_keys {
            self.select.release(false, false);
            events.move_objects = self.select.take_move();
            events.nudge = self.nudge_ended(ui.input(|i| i.time), events.move_objects.as_ref());
            self.selection_nudge = false;
            self.nudge_at = None;
        }
        // R, Shift R, + and − turn and resize the selected symbols (V5b2), sent once let go,
        // with a layers-list row holding the keyboard as with the canvas focused (#655).
        if selecting && selection_keys && !self.select.moving() && !transform_escaped {
            let pressed = keys.canvas_transform(ui.ctx());
            // #613: whether any part of the selection is in view, asked only when a press still
            // needs admitting (bounds are walked only then, never merely because a change is
            // held); unknown bounds admit, so a press held for the index is decided once the
            // index serves the view.
            let in_view = if self.transform.admitting(pressed.0 != 0 || pressed.1 != 0) {
                self.select.selected_bounds(map).is_none_or(|b| on.shows_bounds(b))
            } else {
                true
            };
            events.said.extend(self.transform.keys(scene.view, self.select.generation(), self.select.building(), pressed, in_view, &mut events.transform));
        } else if !selection_keys {
            events.said.extend(self.transform.blurred());
        }
        if response.has_focus() {
            // The canvas reads the plain arrows and Escape itself (the cursor, the polygon tool,
            // the brush): egui would otherwise move focus with them or drop it. Tab and F6 still
            // leave the canvas, so this is no trap (rule 21).
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false })
            });
            let step = self.lattice.unwrap_or(16.0 / self.shown_scale);
            let before = self.cursor;
            // Space is a tap when released with no pan and no pointer press since it went down (a
            // Space drag pans); Space going down while a pointer button is down is no tap.
            let pointer = self.gesture == Some(Gesture::Pointer) || down;
            let mut tap = ui.input(|i| space_tap(i, &mut self.space, &mut false, pointer).is_some());
            if tap && !pan && !tracing && self.roll.hides(self.cursor) {
                tap = false;
                events.said.push(roll::hidden_said(keys.chord_words("view.peek_roll")));
            }
            ui.input(|i| {
                let fast = match (i.modifiers.shift, self.lattice) {
                    (false, _) => 1.0,
                    (true, None) => 8.0,
                    (true, Some(_)) => 4.0,
                };
                for (key, dx, dy) in
                    [(egui::Key::ArrowLeft, -1.0, 0.0), (egui::Key::ArrowRight, 1.0, 0.0), (egui::Key::ArrowUp, 0.0, -1.0), (egui::Key::ArrowDown, 0.0, 1.0)]
                {
                    if i.key_pressed(key) && !i.modifiers.alt && !tracing {
                        self.cursor[0] = (self.cursor[0] + dx * step * fast).clamp(extent[0], extent[2]);
                        self.cursor[1] = (self.cursor[1] + dy * step * fast).clamp(extent[1], extent[3]);
                    }
                }
                // On a lattice the cursor stands on it once an arrow moves it.
                if let Some(l) = self.lattice.filter(|_| self.cursor != before) {
                    self.cursor = [(self.cursor[0] / l).round() * l, (self.cursor[1] / l).round() * l];
                }
                // Follow an arrow move before deciding whether its new sample is visible.
                let at = self.to_screen(rect, self.cursor);
                if self.cursor != before && !rect.shrink(24.0).contains(at) {
                    self.center = self.cursor;
                }
                self.snap();
                let visible = rect.contains(self.to_screen(rect, self.cursor));
                let keyboard_edit = brush.is_some() || steps.is_some() || placing || selecting;
                if !visible && keyboard_edit && (tap || (selecting && i.key_pressed(egui::Key::Enter)) || self.gesture == Some(Gesture::Keys)) {
                    events
                        .said
                        .push(tr("The keyboard cursor is outside the visible canvas. Pan back to the map or use Fit before painting or placing.").to_owned());
                }
                if brush.is_some() {
                    if visible {
                        if self.key_pens(i, before, tap, &mut events.pens) {
                            events.said.push(roll::hidden_said(keys.chord_words("view.peek_roll")));
                        }
                    } else if self.gesture == Some(Gesture::Keys) {
                        // A pan or resize during a keyboard stroke must not add unseen ink.
                        events.pens.push(brush::Pen::Up(None));
                        self.gesture = None;
                    }
                    events.escape = !stroking && i.key_pressed(egui::Key::Escape);
                }
                if selecting {
                    let (shift, alt) = (i.modifiers.shift, i.modifiers.alt);
                    if tap && visible {
                        let c = self.select.click(map, self.cursor, &on, shift, alt);
                        events.said.extend(c.said);
                        events.enter = c.enter;
                    }
                    // The polygon by keyboard (03b §12): Enter places a point at the cursor, Ctrl
                    // Enter closes and selects, Backspace takes the last point back.
                    if visible && i.key_pressed(egui::Key::Enter) {
                        let said = if i.modifiers.command { self.select.close(shift, alt) } else { self.select.point(self.cursor, &on, shift, alt) };
                        events.said.extend(said);
                    }
                    if i.key_pressed(egui::Key::Backspace) {
                        events.said.extend(self.select.unplace());
                    }
                    if i.key_pressed(egui::Key::Escape) && !points_used.drag && !transform_escaped && !held_escape {
                        events.said.extend(self.select.escape(map));
                        self.nudge_cancelled |= self.selection_nudge;
                        self.selection_nudge = false;
                        self.nudge_at = None;
                    }
                }
                if steps.is_some() {
                    events.point = events.point.or((tap && visible).then_some(self.cursor));
                    events.remove_point = i.key_pressed(egui::Key::Backspace);
                    events.finish = events.finish || i.key_pressed(egui::Key::Enter);
                    events.cancel = !lasso_escaped && i.key_pressed(egui::Key::Escape);
                    // With one corner of a rectangle placed, Enter is the other, as Space is; its size is said as the cursor goes.
                    if let Some((snapper, first)) = steps.as_ref().and_then(|s| s.rect.zip(s.points.first())) {
                        let shown = snapper.corners(*first, self.cursor, false);
                        if (std::mem::take(&mut events.finish) || tap) && visible {
                            (events.point, events.rect) = (None, events.rect.or(Some(shown)));
                        }
                        if self.cursor != before {
                            events.said.push(steps::size_words(snapper.cells(shown)));
                        }
                    }
                }
                events.escape |= tracing && !reference_escaped && i.key_pressed(egui::Key::Escape);
                if proposing {
                    events.finish = i.key_pressed(egui::Key::Enter);
                    events.escape = i.key_pressed(egui::Key::Escape);
                }
                if placing {
                    events.place = events.place.or((tap && visible).then_some(self.cursor));
                    events.escape |= !lasso_escaped && i.key_pressed(egui::Key::Escape);
                }
                if line.is_some() {
                    events.point = (visible && i.key_pressed(egui::Key::Enter)).then_some(self.cursor);
                    events.remove_point = i.key_pressed(egui::Key::Backspace);
                }
            });
            if tracing && let Some(picture) = picture {
                let arrows = [
                    (egui::Key::ArrowLeft, [-1.0, 0.0]),
                    (egui::Key::ArrowRight, [1.0, 0.0]),
                    (egui::Key::ArrowUp, [0.0, -1.0]),
                    (egui::Key::ArrowDown, [0.0, 1.0]),
                ];
                let by = ui.input(|i| {
                    let step = if i.modifiers.shift { 10.0 } else { 1.0 };
                    let mut by = [0.0f64; 2];
                    for (key, to) in arrows {
                        let n = i.num_presses(key) as f64 * step;
                        by = [by[0] + to[0] * n, by[1] + to[1] * n];
                    }
                    by
                });
                let (turns, sizes, turning) = keys.canvas_transform(ui.ctx());
                let (commit, said) = self.reference.keys(&on, picture, by, (turns, sizes), arrow_down || turning);
                events.reference = events.reference.or(commit);
                events.said.extend(said);
            }
            // The keyboard cursor leads the ghost once a key moves it or places there.
            if self.cursor != before || tap {
                self.ghost_pointer = false;
            }
        } else {
            self.space = None;
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, t.backdrop);
        let sheet = Rect::from_min_max(self.to_screen(rect, [seen[0], seen[1]]), self.to_screen(rect, [seen[2], seen[3]]));
        painter.rect_filled(sheet, 0.0, t.card);
        self.wants_frame = false;
        if self.route.is_gpu() {
            // The overlays follow the view as drawn; the frame is composited by `finish`, after
            // the frame's strokes are fed, in this place of the paint list.
            if let (Some(g), Some(grid)) = (self.gpu.as_mut(), self.grid) {
                g.set_wet_view(self.px, grid);
            }
            self.slot = Some((painter.add(egui::Shape::Noop), rect));
        } else {
            self.slot = None;
            self.draw_tiles(ui, rect, tiles, extent);
        }
        // The rolled paper over the tiles and under every overlay, on both paths (D239 RP2e).
        self.roll_frame(&painter, tiles, sheet, t.card);
        painter.rect_stroke(sheet, 0.0, Stroke::new(1.0, t.card_border), egui::StrokeKind::Outside);

        // The overlays, over both paths (C5): a tool's ghosts under everything, the selection's
        // outlines, box and tag, then point handles (V6b) and what the tool draws over them.
        let on = self.on_screen();
        self.reference.draw(&painter, &on, picture);
        self.ghosts.draw(ui.ctx(), &painter, &on, self.px, &self.overlay.ghosts);
        self.spray_ghosts.draw(ui.ctx(), &painter, &on, self.px, brush.as_ref().map_or(&[], |b| b.ghosts));
        if let Some(b) = brush.as_ref() {
            if let Some(why) = &self.spray_ghosts.failed {
                self.spray_drawn = Some((b.ghosts_generation, Err(why.clone())));
            } else if self.spray_ghosts.shows(b.ghosts) {
                self.spray_drawn = Some((b.ghosts_generation, Ok(())));
            }
        }
        // With the pointer as it is in this frame, as the outline is.
        let by = self.select.moving_by().map(|(_, by)| by);
        if let Some(lift) = &mut self.lift {
            lift.by = by.filter(|_| !lift.made).unwrap_or(lift.by);
            lift.paint(&painter, &on);
        }
        self.changed.paint(&painter, &on);
        // The armed symbol's ghost (R5 V5a): under the pointer while it leads, at the keyboard cursor
        // while the canvas has the keyboard and the keys lead; hidden when the pointer leaves.
        if response.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
            self.ghost_pointer = true;
        }
        self.ghost_at = None;
        let lead = self.lead.take();
        match ghost {
            Some(g) => {
                let at = if self.ghost_pointer {
                    response.hover_pos().filter(|_| !response.dragged()).map(|p| self.to_map(rect, p))
                } else {
                    response.has_focus().then_some(self.cursor)
                };
                self.lead = at;
                // A ghost that faces a street is worked out from the lead before the next frame.
                if self.lead != lead {
                    ui.ctx().request_repaint();
                }
                if let Some(at) = at.map(|at| ghost_to.unwrap_or(at))
                    && self.place_ghost.draw(ui.ctx(), &painter, &on, g, at, &t).is_some()
                {
                    self.ghost_at = Some(at);
                }
            }
            None => {
                self.place_ghost.clear();
                // The street the Houses tool would work on, or a name would run along, is found from the lead in the same way.
                if steps.as_ref().is_some_and(|s| s.edges.is_some()) || line.is_some() {
                    let pointer = self.ghost_pointer.then(|| response.hover_pos().or_else(|| response.interact_pointer_pos())).flatten();
                    let keys = response.has_focus() && !self.ghost_pointer;
                    self.lead = pointer.map(|p| self.to_map(rect, p)).or_else(|| keys.then_some(self.cursor));
                    if self.lead != lead {
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        if let Some(seen) = &self.sight {
            sight::draw(&painter, &t, &on, seen);
        }
        self.select.untagged = self.room_box.sizing();
        let selected = self.select.overlay(map, self.scale);
        let points_overlay = self.points.target(map, &self.select, editing_points).map(|(id, line)| match points_used.overlay {
            Some((oid, sel_gen, o)) if oid == id && sel_gen == self.select.generation() => o,
            _ => self.points.overlay(map, id, line),
        });
        let boxed = self.transform.overlay(&on);
        let room_box = self.room_box.overlay(map, &on);
        let navigator = self.navigator_shown(rect, extent);
        self.outlines_simplified = overlay::draw_under(&painter, &t, &on, &selected, navigator)
            | overlay::draw(&painter, &t, &on, &self.overlay)
            | points_overlay.as_ref().is_some_and(|po| overlay::draw(&painter, &t, &on, po))
            | boxed.as_ref().is_some_and(|b| overlay::draw(&painter, &t, &on, b))
            | room_box.as_ref().is_some_and(|b| overlay::draw(&painter, &t, &on, b));
        let traced = picture.filter(|_| tracing).map(|p| self.reference.overlay(&on, p));
        if let Some(o) = &traced {
            overlay::draw(&painter, &t, &on, o);
        }
        self.reference.nodes(ui, &response, &on, picture, traced.as_ref());
        self.working = self.select.working() || self.coasts.working() || self.edges.working() || self.live.working() || self.lane.busy() || self.roll.working();

        for edge in steps.iter().filter_map(|s| s.edges).flatten() {
            painter.add(egui::Shape::line(edge.iter().map(|p| self.to_screen(rect, *p)).collect(), Stroke::new(4.0, t.marker)));
        }
        if around.len() >= 3 {
            painter.add(egui::Shape::closed_line(around.iter().map(|p| self.to_screen(rect, *p)).collect(), Stroke::new(2.0, t.marker)));
        }
        if let Some(steps) = &steps {
            let screen: Vec<Pos2> = steps.points.iter().map(|p| self.to_screen(rect, *p)).collect();
            let tip = response.hover_pos().filter(|_| !response.dragged()).or_else(|| response.has_focus().then(|| self.to_screen(rect, self.cursor)));
            if let Some(sides) = &steps.sides {
                let mut left = overlay::MAX_POINTS;
                let mut dashed = |a: Pos2, b: Pos2| {
                    let mut out = Vec::new();
                    overlay::dashes(&[a, b], rect, 4.0, 5.0, &mut left, &mut out);
                    painter.extend(out.into_iter().map(|ends| egui::Shape::line_segment(ends, Stroke::new(1.0, t.marker))));
                };
                for [a, b] in sides {
                    dashed(self.to_screen(rect, *a), self.to_screen(rect, *b));
                }
                // Where a next point would go.
                if let (Some(tip), Some(&first), Some(&last)) = (tip, screen.first(), screen.last())
                    && screen.iter().all(|p| p.distance(tip) > STEP_REACH_PT)
                {
                    dashed(last, tip);
                    dashed(tip, first);
                }
            } else if screen.len() >= 2 {
                painter.add(egui::Shape::line(screen.clone(), Stroke::new(2.0, t.marker)));
            }
            if let Some(snapper) = steps.rect {
                let dragged = self.rect_drag.and_then(rectangle::RectDrag::ends);
                // To the pointer or to the keyboard's cursor, whichever was used last: what a click or Space there draws.
                let over = response.hover_pos().filter(|_| self.pointing).map(|p| on.map(p));
                let to = over.or(response.has_focus().then_some(self.cursor));
                if let Some((from, to)) = dragged.or(steps.points.first().copied().zip(to)) {
                    let square = shift && (dragged.is_some() || over.is_some());
                    self.draw_rect(&painter, &t, rect, snapper, snapper.corners(from, to, square));
                }
            } else if let (Some(&first), Some(&last), None) = (screen.first(), screen.last(), &steps.sides) {
                if let Some(tip) = tip {
                    painter.line_segment([last, tip], Stroke::new(1.5, t.marker));
                    if steps.closed && screen.len() >= 2 {
                        painter.line_segment([tip, first], Stroke::new(1.0, t.marker));
                    }
                } else if steps.closed && screen.len() >= 3 {
                    painter.line_segment([last, first], Stroke::new(1.5, t.marker));
                }
            }
            // The door or window a click or Space puts there, and the way it faces.
            if let Some((cells, snapper)) = steps.opening {
                if self.plan_seen.as_ref().is_none_or(|(v, _)| *v != scene.view) {
                    self.plan_seen = Some((scene.view, fantasymapcraft_tools::rooms::seen(scene.map)));
                }
                let to = response.hover_pos().filter(|_| self.pointing).map(|p| on.map(p)).or(response.has_focus().then_some(self.cursor));
                if let (Some(to), Some((_, Some(seen)))) = (to, &self.plan_seen)
                    && let Some(aim) = steps::OpeningAim::at(seen, to, cells, snapper)
                {
                    self.draw_opening(&painter, &t, rect, snapper, &aim);
                }
            }
            // Join's rooms: a ring in each, filled when chosen, larger when its node has the keyboard.
            for room in steps.rooms {
                let at = self.to_screen(rect, room.at);
                let focused = ui.memory(|m| m.has_focus(steps::room_id(response.id, room.id)));
                let radius = if focused { 9.0 } else { 6.0 };
                painter.circle(at, radius, if room.chosen { t.marker } else { t.raised }, Stroke::new(2.0, t.marker));
                if focused {
                    painter.circle_stroke(at, radius + 4.0, Stroke::new(1.5, t.marker));
                }
            }
            // A drawn shape's points are too many to be handles: its line shows it.
            if screen.len() <= MAX_STEP_HANDLES {
                for (i, p) in screen.iter().enumerate() {
                    let focused = ui.memory(|m| m.has_focus(steps::step_id(response.id, i)));
                    let (radius, fill) = if focused { (7.0, t.marker) } else { (4.0, t.raised) };
                    painter.circle(*p, radius, fill, Stroke::new(2.0, t.marker));
                }
            }
        }
        if let Some(drag) = &self.line_drag {
            painter.add(egui::Shape::line(drag.iter().map(|p| self.to_screen(rect, *p)).collect(), Stroke::new(2.0, t.marker)));
        }
        if let Some(lasso) = self.lasso.as_ref().filter(|_| self.steps_moving.is_none()) {
            let screen: Vec<Pos2> = lasso.iter().map(|p| self.to_screen(rect, *p)).collect();
            if screen.len() >= 2 {
                painter.add(egui::Shape::line(screen.clone(), Stroke::new(2.0, t.marker)));
                if let Some(steps) = &steps {
                    if let (Some(prefix), Some(first)) = (steps.points.last(), screen.first()) {
                        painter.line_segment([self.to_screen(rect, *prefix), *first], Stroke::new(2.0, t.marker));
                    }
                    if steps.closed {
                        let first = steps.points.first().map(|p| self.to_screen(rect, *p)).or_else(|| screen.first().copied());
                        if let (Some(first), Some(&last)) = (first, screen.last()) {
                            painter.line_segment([last, first], Stroke::new(1.5, t.marker));
                        }
                    }
                }
            }
        }
        // The points of a label's line put down by keyboard, joined, and the cursor they lead to.
        if let Some(points) = line.filter(|p| !p.is_empty()) {
            let mut screen: Vec<Pos2> = points.iter().map(|p| self.to_screen(rect, *p)).collect();
            for p in &screen {
                painter.circle(*p, 4.0, t.raised, Stroke::new(2.0, t.marker));
            }
            screen.push(self.to_screen(rect, self.cursor));
            painter.add(egui::Shape::line(screen, Stroke::new(1.5, t.marker)));
        }
        // The selection polygon's points (its lines are the overlay's); once it can close, its
        // first point is ringed as the 24-point target a click closes it on.
        let placed = self.select.polygon();
        for (i, p) in placed.iter().enumerate() {
            let at = self.to_screen(rect, *p);
            painter.circle(at, 4.0, t.raised, Stroke::new(2.0, t.marker));
            if i == 0 && placed.len() >= 3 {
                painter.circle_stroke(at, 12.0, Stroke::new(1.5, t.marker));
            }
        }
        self.draw_sweeps(&painter, rect);
        if let Some(b) = &brush {
            let navigator = self.navigator_shown(rect, extent).map_or(Rect::NOTHING, |r| r.expand(3.0));
            self.draw_brush(&painter, &t, [rect, navigator], &response, b);
        }
        if response.has_focus() {
            // The keyboard cursor's cross, away while the pointer is what is used: it would look like part of the map.
            if !self.pointing {
                let c = self.to_screen(rect, self.cursor);
                let s = Stroke::new(2.0, t.marker);
                painter.line_segment([c - Vec2::new(10.0, 0.0), c + Vec2::new(10.0, 0.0)], s);
                painter.line_segment([c - Vec2::new(0.0, 10.0), c + Vec2::new(0.0, 10.0)], s);
            }
            // Focus shown by a ring, not by colour alone (rule 21).
            painter.rect_stroke(rect.shrink(1.5), 0.0, Stroke::new(3.0, t.marker), egui::StrokeKind::Inside);
        }
        let part = within(self.parts.as_ref(), FramePart::Picture);
        self.navigator(ui, rect, tiles, extent);
        if self.navigator_shown(rect, extent).is_none() && ui.memory(|m| m.has_focus(navigator::navigator_id(ui))) {
            // It stepped aside with the keyboard on it.
            response.request_focus();
        }
        drop(part);
        // What the last shape left out (Q5); its Close gives the keyboard back to the canvas.
        if self.select.card(ui, rect, &t) {
            response.request_focus();
        }
        // The objects as nodes, then any selected road or river's point handles, so Tab from the
        // canvas reaches them after its own controls and leaves cleanly after the last.
        self.object_nodes(ui, &response, &scene, selecting, &t, &mut events);
        self.room_box.nodes(ui, &response, self.rect);
        self.room_marks_nodes(ui, &response, &scene, selecting, &t, &mut events);
        self.opening_nodes(ui, &response, &scene, selecting, &t, &mut events);
        self.point_nodes(ui, &response, map, scene.view, editing_points, &mut events);
        if let Some(steps) = steps.as_ref().filter(|s| s.movable && s.points.len() <= MAX_STEP_HANDLES) {
            self.step_nodes(ui, &response, steps.points, extent, &mut events);
        }
        if let Some(steps) = steps.as_ref().filter(|s| !s.rooms.is_empty()) {
            self.room_nodes(ui, &response, steps.rooms, &mut events);
        }
        self.transform.nodes(ui, &response, rect);
        events
    }

    /// The GPU canvas's frame, after the frame's strokes were fed ([`Canvas::wet`]): the tiles on
    /// screen drawn (split at the land layer where a stroke is wet), the frame composited with the
    /// wet strokes and shown by the paint callback in the place [`Canvas::show`] kept. `state` says
    /// where each wet stroke is in the session, for the per-tile handoff ([`wet`]). Nothing on the
    /// CPU path, which drew in `show`.
    pub fn finish(&mut self, ui: &Ui, scene: Scene<'_>, state: &dyn Fn(fantasymapcraft_base::TxId) -> wet::StrokeState) {
        let Some((slot, rect)) = self.slot.take() else { return };
        if !self.route.is_gpu() {
            return;
        }
        let candidate = self.candidate.clone();
        let tiles = tiles_scene(candidate.as_ref(), scene);
        if let Some(g) = self.gpu.as_mut() {
            g.wet.note_view(tiles.view, state);
        }
        let _part = within(self.parts.as_ref(), FramePart::Picture);
        self.draw_gpu(ui, rect, tiles, slot);
    }

    /// The wet strokes' state for the editor to feed (`None` off the GPU path, where nothing is
    /// drawn wet), and what the GPU's textures may still take.
    pub fn wet(&mut self) -> Option<(&mut wet::WetStrokes, &Gpu, u64)> {
        if !self.route.is_gpu() {
            return None;
        }
        let allowance = self.surface_allowance;
        let g = self.gpu.as_mut()?;
        let room = allowance.saturating_sub(g.bytes());
        let (wet, gpu) = g.wet_parts();
        Some((wet, gpu, room))
    }

    /// Keeps (or stops keeping) the GPU canvas's frames for [`Canvas::check_frame`]: every tile
    /// is drawn again, so a copy of each is kept.
    pub fn record_frames(&mut self, on: bool) {
        self.forget_all();
        if let Some(g) = &mut self.gpu {
            g.set_recording(on);
        }
    }

    /// Every GPU canvas frame checked since the last call.
    pub fn frame_checks(&mut self) -> Vec<Result<gpu::FrameCheck, String>> {
        if !self.route.is_gpu() {
            return Vec::new();
        }
        self.gpu.as_mut().map(GpuCanvas::checks).unwrap_or_default()
    }

    /// While recording, whether each frame composited from now on is checked.
    pub fn check_frames(&mut self, on: bool) {
        if let Some(g) = &mut self.gpu {
            g.set_checking(on);
        }
    }

    /// The GPU canvas's last frame, checked (see [`gpu::FrameCheck`]).
    pub fn check_frame(&mut self) -> Option<Result<gpu::FrameCheck, String>> {
        if !self.route.is_gpu() {
            return None;
        }
        self.gpu.as_mut()?.check()
    }

    /// Caps the GPU canvas's atlas slots (tests: a small atlas beside room for the wet strokes); from
    /// the atlas's next remake, which this asks for.
    pub fn cap_atlas_slots(&mut self, cap: Option<u32>) {
        if let Some(g) = &mut self.gpu {
            g.cap_slots(cap);
            g.release();
        }
        self.forget_all();
    }

    /// Whether the canvas is drawn: every tile on screen of the view drawn at the current
    /// generation and uploaded, no worker holding work for it, no upload waiting and no stroke
    /// wet; otherwise what is outstanding, in English (tests and the budgets program).
    #[doc(hidden)]
    pub fn drawn(&self) -> Result<(), String> {
        let out = self.undrawn();
        if out.is_empty() { Ok(()) } else { Err(out.into_iter().map(|(o, _)| o).collect::<Vec<_>>().join("; ")) }
    }

    /// Whether the canvas has done all it can: [`Canvas::drawn`], or nothing left but tiles on
    /// screen that could not be drawn or had no room (said, and not asked again until something
    /// changes), which this gives back; otherwise what is still under way (tests that make a
    /// canvas fail or run short of memory).
    #[doc(hidden)]
    pub fn settled(&self) -> Result<Option<String>, String> {
        settle_of(self.undrawn())
    }

    /// The view the canvas drew last (`None` before its first frame).
    pub(crate) fn shown_view(&self) -> Option<ViewId> {
        self.generation_of.map(|(v, _)| v)
    }

    /// What keeps the canvas from being drawn, each with whether it is final.
    fn undrawn(&self) -> Vec<(String, bool)> {
        let mut out = self.outstanding();
        if self.coasts.working() {
            out.push(("a coast treatment is being worked out".to_owned(), false));
        }
        if self.edges.working() {
            out.push(("a rough edge is being worked out".to_owned(), false));
        }
        if self.live.working() {
            out.push(("the live coast is being worked out".to_owned(), false));
        }
        if self.roll.working() {
            out.push(("the rolled paper is being drawn".to_owned(), false));
        }
        if let Some(why) = self.roll.failure() {
            out.push((format!("the rolled paper could not be drawn: {why}"), true));
        }
        if self.wet_count() > 0 {
            out.push((format!("{} strokes are wet", self.wet_count()), false));
        }
        out
    }

    /// Tests: the hold on the tile lane ([`Canvas::hold_tiles`]).
    pub(crate) fn tiles_hold(&self) -> Arc<lane::Hold> {
        Arc::clone(&self.lane.hold)
    }

    /// Tests: the hold on the tile lane, carried over to the canvas of the next map.
    pub(crate) fn set_tiles_hold(&mut self, hold: Arc<lane::Hold>) {
        self.lane.hold = hold;
    }

    /// Tests: holds (or lets go) each tile the lane draws before it is handed to the frame.
    #[doc(hidden)]
    pub fn hold_tiles(&mut self, on: bool) {
        self.lane.hold.on.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Tests: waits at most `within` for the tile lane's work under way to end, taking what it
    /// drew without uploading it; whether it ended.
    #[doc(hidden)]
    pub fn wait_for_tiles(&mut self, within: std::time::Duration, scene: Scene<'_>) -> bool {
        let ended = self.lane.wait(within);
        let candidate = self.candidate.clone();
        self.take_lane(tiles_scene(candidate.as_ref(), scene), 0);
        ended
    }

    /// Tests: makes the tile lane wait `ms` before each drawing (development builds).
    #[doc(hidden)]
    pub fn slow_tile_lane(&mut self, ms: u64) {
        self.lane.hold.delay_ms.store(ms, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the GPU canvas's target holds a picture marked complete (`None` with none; tests).
    #[doc(hidden)]
    pub fn picture_complete(&self) -> Option<bool> {
        self.gpu.as_ref()?.picture().map(|p| p.complete)
    }

    /// Tests: makes each batch of the tile lane stop before its next tile, as a panic in a drawing
    /// would (`on`), or lets them run again.
    #[doc(hidden)]
    pub fn break_tile_lane(&mut self, on: bool) {
        self.lane.hold.fail.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Tests: each tile drawn from now on that reaches east of `x` map units is handed back failed;
    /// `None` ends it.
    #[doc(hidden)]
    pub fn fail_tiles_east_of(&mut self, x: Option<f64>) {
        let at = x.and_then(|x| fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::units::Mu(x), fantasymapcraft_base::units::Mu(0.0)).ok());
        let hold = &self.lane.hold;
        hold.fail_east_of.store(at.map_or(0, |p| p.x), std::sync::atomic::Ordering::Relaxed);
        hold.fail_east.store(at.is_some(), std::sync::atomic::Ordering::Relaxed);
    }

    /// Tests: the lane waits before it makes a list while `on`.
    pub fn hold_lists(&self, on: bool) {
        self.lane.hold.lists.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Tests: waits at most `within` until the tile lane holds a drawing ([`Canvas::hold_tiles`]);
    /// whether it does.
    #[doc(hidden)]
    pub fn wait_until_held(&self, within: std::time::Duration) -> bool {
        self.lane.wait_until_held(within)
    }

    /// The generations of the tiles on screen last frame, each once (tests).
    #[doc(hidden)]
    pub fn shown_generations(&self) -> &[u64] {
        &self.shown_generations
    }

    /// The tiles' generation now (tests).
    #[doc(hidden)]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// What the canvas uploaded, frame by frame (tests and the budgets program).
    #[doc(hidden)]
    pub fn uploads(&self) -> &Uploads {
        &self.uploads
    }

    /// How many times the canvas built a view's display list to draw its tiles or the navigator
    /// (each build works out the whole view; tests count them).
    pub fn builds(&self) -> u64 {
        self.lane.builds.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What the display list kept for the tiles holds, in bytes (0 when none is kept).
    pub fn listed_bytes(&self) -> u64 {
        self.listed.as_ref().map_or(0, |l| l.bytes())
    }

    /// How many tiles on the GPU path are held split at the land layer.
    pub fn split_tiles(&self) -> usize {
        self.tiles.values().filter(|t| matches!(t.held, Held::Atlas(Some(_)))).count()
    }

    /// Tests: keeps (or stops keeping) a copy of each CPU tile's pixels as it is drawn, for
    /// [`Canvas::tile_copy_at`]; every tile is drawn again.
    pub fn keep_tile_copies(&mut self, on: bool) {
        self.copies = on;
        self.forget_all();
    }

    /// Tests: the finest CPU tile drawn from `view` last on screen whose area holds map point `p`
    /// (map units): its area and a copy of its pixels, while [`Canvas::keep_tile_copies`] is on.
    pub fn tile_copy_at(&self, view: ViewId, p: [f64; 2]) -> Option<(GridRect, fantasymapcraft_derive::Pixels)> {
        let at = fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::units::Mu(p[0]), fantasymapcraft_base::units::Mu(p[1])).ok()?;
        self.tiles
            .iter()
            .filter(|(_, t)| t.view == view && t.used == self.frame)
            .filter_map(|(k, t)| t.copy.as_ref().filter(|(area, _)| area.contains(at)).map(|c| (k.grid, c)))
            .max_by_key(|(g, _)| *g)
            .map(|(_, c)| c.clone())
    }

    /// How many strokes are drawn wet (0 on the CPU path).
    pub fn wet_count(&self) -> usize {
        if self.route.is_gpu() { self.gpu.as_ref().map_or(0, |g| g.wet.len()) } else { 0 }
    }

    /// The canvas's rectangle on screen, last frame.
    pub fn screen_rect(&self) -> Rect {
        self.rect
    }

    /// The canvas's place on screen last frame, and its map point at a screen position: for
    /// tests that click points.
    pub fn screen_of(&self, p: [f64; 2]) -> Pos2 {
        self.to_screen(self.rect, p)
    }

    /// Draws every tile and the navigator again (the look changed under the same view).
    pub(crate) fn redraw(&mut self) {
        self.forget_all();
        self.overview = None;
        self.select.look_changed();
    }

    /// What the canvas says of the coast treatments of `map` (the map drawn), each a sentence for
    /// the status line and the canvas's name (rule 15): those left out because they were refused,
    /// and that the tiles are drawn without one still being worked out (past the wait); and of
    /// their rough edges ([`edges::Edges::notes`]).
    pub fn coast_notes(&self, map: &Map) -> Vec<String> {
        let mut notes = self.coasts.refusals(map);
        if self.coasts.late() {
            notes.push(tr("Coast ripples are still being worked out; they appear when ready.").to_owned());
        }
        notes.extend(self.edges.notes());
        notes
    }

    /// The allowance the canvas's caches keep to, in bytes.
    pub(crate) fn allowance(&self) -> u64 {
        self.allowance
    }

    /// Whether a wet stroke on `map` may leave the old coast's ripples showing under it until the
    /// pen lifts (they are not always covered or erased: `tiles::shows_through`).
    pub fn coast_shows_through(map: &Map) -> bool {
        tiles::shows_through(map, None)
    }

    /// The coast treatments refused since last asked, each said once (rule 21: the editor
    /// announces them in its live region).
    pub fn take_coast_refusals(&mut self) -> Vec<String> {
        self.coasts.take_fresh()
    }

    /// Tests: works out every coast treatment the view `view` of `map` in `look` still lacks,
    /// waiting at most `within` for each; whether none is left.
    #[doc(hidden)]
    pub fn wait_for_coasts(&mut self, map: &Map, view: ViewId, look: &Look, within: std::time::Duration) -> bool {
        self.coasts.wait(map, view, look, within)
    }

    /// Tests: works out every rough edge the view `view` of `map` in `look` with `packs` still
    /// lacks, waiting at most `within` for each; whether none is left.
    #[doc(hidden)]
    pub fn wait_for_edges(&mut self, map: &Map, view: ViewId, look: &Look, packs: &[Arc<fantasymapcraft_pack::Pack>], within: std::time::Duration) -> bool {
        self.edges.wait(map, view, look, packs, within)
    }

    /// Tests: whether land `id` is drawn rough (`Some(true)`), flat for good (`Some(false)`), or
    /// flat while its edge is worked out (`None`), as of the last frame.
    #[doc(hidden)]
    pub fn edge_state(&self, id: fantasymapcraft_base::ObjectId) -> Option<bool> {
        self.edges.state(id)
    }

    /// Tests: the edge budget the canvas draws lands with from now on.
    #[doc(hidden)]
    pub fn set_edge_budget(&mut self, budget: fantasymapcraft_region::EdgeBudget) {
        self.edges.set_edge_budget(budget);
    }

    /// Whether the canvas draws lands rough ([`edges::ROUGH_CANVAS`]).
    pub fn rough(&self) -> bool {
        self.edges.lands().is_some()
    }

    /// Tests: whether the canvas draws lands rough from now on ([`edges::ROUGH_CANVAS`]).
    #[doc(hidden)]
    pub fn set_rough(&mut self, on: bool) {
        self.edges.set_on(on);
    }

    /// What the coast treatments the canvas keeps hold, in bytes (counted with its caches).
    /// Tests: takes the coast worker's result, waiting at most `within`, starting nothing.
    #[doc(hidden)]
    pub fn wait_for_coast_worker(&mut self, within: std::time::Duration) -> bool {
        self.coasts.wait_running(within)
    }

    /// Tests: the redraw count of the coast treatments ([`coasts::Coasts::generation`]) and the
    /// lands whose treatment is kept.
    #[doc(hidden)]
    pub fn coast_state(&self) -> (u64, Vec<fantasymapcraft_base::ObjectId>) {
        (self.coasts.generation(), self.coasts.kept())
    }

    #[doc(hidden)]
    pub fn coast_bytes(&self) -> u64 {
        self.coasts.retained()
    }

    /// What a wet stroke's coast does on `map` drawn in `look`: treated live under the pen on
    /// the GPU path within the guard ([`live_admits`]), otherwise redrawn when the pen lifts.
    pub(crate) fn live_verdict(&self, map: &Map, look: &Look) -> LiveVerdict {
        match live::verdict_given((map, self.own_land), look, self.live.max_vertices, &self.coasts) {
            LiveVerdict::Live if !self.route.is_gpu() => LiveVerdict::PenUp,
            v => v,
        }
    }

    /// What the live coast says once each in the live region (rule 21): a stroke past the guard,
    /// an update refused.
    pub fn take_live_fresh(&mut self) -> Vec<String> {
        self.live.take_fresh()
    }

    /// Why the stroke drawn has no live coast after all (said while it is drawn, rule 15).
    pub fn live_note(&self) -> Option<&str> {
        self.live.note()
    }

    /// Tests: what the live coast did ([`LiveCounts`]).
    #[doc(hidden)]
    pub fn live_counts(&self) -> LiveCounts {
        self.live.counts.clone()
    }

    /// A sentence on what the canvas shows, for its accessible name.
    pub fn describe(&self, points: Option<usize>) -> String {
        let zoom = format!("{:.0}", self.zoom_percent());
        match points {
            Some(1) => trf("zoom {zoom} %, {n} point placed", &[("zoom", &zoom), ("n", "1")]),
            Some(n) => trf("zoom {zoom} %, {n} points placed", &[("zoom", &zoom), ("n", &n.to_string())]),
            None => trf("zoom {zoom} %", &[("zoom", &zoom)]),
        }
    }
}

/// What is left of `out` (each with whether it is final): `Ok(None)` when nothing, `Ok(Some(what))`
/// when only final items, otherwise what is still under way.
fn settle_of(out: Vec<(String, bool)>) -> Result<Option<String>, String> {
    let (last, under_way): (Vec<_>, Vec<_>) = out.into_iter().partition(|(_, last)| *last);
    let join = |v: Vec<(String, bool)>| v.into_iter().map(|(o, _)| o).collect::<Vec<_>>().join("; ");
    match (under_way.is_empty(), last.is_empty()) {
        (false, _) => Err(join(under_way)),
        (true, true) => Ok(None),
        (true, false) => Ok(Some(join(last))),
    }
}

impl Canvas {
    /// The Label tool's primary drag: the line a name follows, handed on at release. A drag no
    /// longer than a click's wobble is a click where it began.
    fn label_drag(&mut self, ui: &Ui, response: &egui::Response, on: &overlay::OnScreen, events: &mut Events) {
        const WOBBLE_PT: f32 = 12.0;
        let most = fantasymapcraft_doc::label::MAX_CURVE_POINTS as usize;
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.line_drag = ui.input(|i| i.pointer.press_origin()).map(|at| vec![on.map(at)]);
        }
        let Some(points) = &mut self.line_drag else { return };
        if let Some(at) = response.interact_pointer_pos()
            && points.last().is_none_or(|p| on.screen(*p).distance(at) >= 1.5)
        {
            if points.len() >= most {
                let mut i = 0;
                points.retain(|_| {
                    i += 1;
                    i % 2 == 1
                });
            }
            points.push(on.map(at));
        }
        let (down, released) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_released()));
        if down {
            return;
        }
        let Some(points) = self.line_drag.take() else { return };
        // The button went up with no release (the window lost the pointer): the line is not done.
        let Some(first) = points.first().copied().filter(|_| released) else {
            events.said.push(tr("Drag cancelled.").to_owned());
            return;
        };
        if points.iter().any(|p| on.screen(*p).distance(on.screen(first)) > WOBBLE_PT) {
            events.lasso = Some(points);
        } else {
            events.place = Some(first);
        }
    }

    pub(crate) fn take_steps_drag(&mut self) -> Option<Vec<[f64; 2]>> {
        let moving = self.steps_moving.take().is_some();
        self.lasso.take().filter(|_| !moving)
    }
}
