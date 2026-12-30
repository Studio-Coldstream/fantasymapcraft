//! What the canvas draws over the map for interaction (R5 V2b2; the V2 brief §2): plain data in
//! map units, made by `tools::interact` and drawn by the editor's painter (V2c), which is the only
//! place that knows egui. Selection draws outlines, its shape and the tag; V5's transform box draws
//! `Corner`, `Side` and `Rotate` handles and ghosts; V6's point editing draws `Point` handles with
//! a magnetic state; V8's previews draw ghosts. Nothing here is in history or the file.
//!
//! Styles name a role, never a colour: the canvas paints each from its theme's tokens, dashed or
//! ringed as well as coloured, so no state is told by colour alone (AGENTS.md rule 21).

use std::sync::Arc;

use fantasymapcraft_base::{Message, ObjectId};
use fantasymapcraft_derive::{DisplayList, Opacity};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

/// The role an overlay is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    /// Under the pointer: what a click would select.
    Hover,
    Selected,
    /// Selected and holding keyboard focus.
    Focused,
    /// A selection shape being drawn.
    Marquee,
    /// The box round a selected thing that does not fill it.
    Thin,
    /// Inside a shape but left out (locked, or not checked), and said so.
    LeftOut,
}

/// What an outline follows.
#[derive(Clone, Debug, PartialEq)]
pub enum Geom {
    /// An area or a line's band, as the display list draws it (shared, not copied).
    Region(Arc<MultiPolygon>),
    /// A symbol's drawn box, its corners in order.
    Box([GridPoint; 4]),
}

/// The outline of something an object draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub geom: Geom,
    pub style: Style,
}

/// A shape as captured: a box's corners, a polygon's points or a lasso's samples, open while it is
/// drawn and closed once it is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub ring: Vec<GridPoint>,
    pub closed: bool,
    pub style: Style,
}

/// A handle's id, stable while its object keeps its points, so a handle can be a focusable node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HandleId {
    pub object: ObjectId,
    pub index: u32,
}

/// What dragging a handle does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandleKind {
    /// One point of a path (V6).
    Point,
    /// A road junction point (V6): distinct in shape from an ordinary point handle.
    Junction,
    /// A transform box's corner: scale (V5).
    Corner,
    /// A transform box's side: stretch (V5).
    Side,
    /// A transform box's turning handle (V5).
    Rotate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandleState {
    Idle,
    Hover,
    Focused,
    Pressed,
    /// A point drawn towards a snap target (V6).
    Magnetic,
}

/// A handle: drawn 10 px wide and hit within 24 px by the canvas (01-ux-concept §6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pub id: HandleId,
    pub at: GridPoint,
    pub kind: HandleKind,
    pub state: HandleState,
}

/// A tag beside the selection naming it ("Mirewood, forest").
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub anchor: GridPoint,
    pub text: Message,
    /// What it names, which it never covers: it stands below it, or beside it where there is more room.
    pub around: Option<GridRect>,
    /// What it keeps off where there is room: the other names on the map.
    pub clear_of: Arc<[GridRect]>,
    /// How it stands and is drawn.
    pub look: TagLook,
}

/// What a tag is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TagLook {
    /// The name of what may have a turning handle above it.
    #[default]
    Name,
    /// The name of a room, close to it, or in it where another is all round.
    Room,
    /// Why something cannot be done: drawn as a warning, with a sign.
    Warning,
}

impl Tag {
    /// One that stands under `anchor`, whatever is there.
    pub fn at(anchor: GridPoint, text: Message) -> Tag {
        Tag { anchor, text, around: None, clear_of: Arc::default(), look: TagLook::Name }
    }

    /// [`Self::at`], for why something cannot be done.
    pub fn warning(anchor: GridPoint, text: Message) -> Tag {
        Tag { look: TagLook::Warning, ..Tag::at(anchor, text) }
    }
}

/// A preview drawn translucent: what a move or a placement would draw (V5, V8).
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    pub list: DisplayList,
    pub opacity: Opacity,
}

/// Everything drawn over the map in one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    pub outlines: Vec<Outline>,
    pub shapes: Vec<Shape>,
    pub handles: Vec<Handle>,
    pub tags: Vec<Tag>,
    pub ghosts: Vec<Ghost>,
}
