//! Decorations: the scale bar, the frame, the title box and the key of places on a
//! map's finish layer (architecture §2.3; N-W-14, N-W-22, N-C-12), stored as intent. How each is drawn, the scale bar's
//! figures in the map's real units, a frame fitted to the page and the key's numbers are derived
//! (EX3; R6 C8).
//!
//! **The key of places** ([`PlaceKey`]) stores where its panel stands, its text style, its heading
//! and the user's order, nothing else: which objects are places ([`places`]) and their numbers
//! ([`numbered`]) are worked out from the map each time, keyed by the objects' ids, so a place
//! added, moved or deleted is numbered again at once, and an edit to anything else changes no
//! number. Reading order goes by rows [`READING_ROW_MU`] high from the top of the page, not by the
//! page's size, so a page made larger or smaller renumbers only the places it moves past the top. A
//! map has one key: the one with the lowest id ([`place_key`]), which is the one drawn.

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::check::{int, point, range, stored_struct, text};
use crate::label::{MAX_LABEL_HALO, MAX_LETTER_WEIGHT, MIN_LABEL_HALO};
use crate::unwritable;
use crate::{CoreKind, DocError, Map, MapKind, Object, PackItemRef, Payload, RefId, SurfaceKind, SymbolChoice};

/// The longest scale bar, in map units: the widest extent the limits allow.
pub const MAX_SCALE_BAR_MU: f64 = (1u64 << 21) as f64;
/// The most divisions of a scale bar.
pub const MAX_DIVISIONS: u8 = 20;
/// The widest inset of a frame from the page's edge, in map units.
pub const MAX_FRAME_INSET_MU: f64 = 10_000.0;
/// The thinnest and the thickest a frame is drawn, 1 being as its style is made.
pub const MIN_FRAME_THICKNESS: f64 = 0.25;
pub const MAX_FRAME_THICKNESS: f64 = 8.0;

stored_struct! {
    /// A scale bar: where it starts, how long it is, its divisions and its style.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct ScaleBar via RawScaleBar = "RawScaleBar", checked |s| s.validate();
    {
        /// Its left end, inside the map's limits.
        #[serde(with = "point")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Position")]
        pub at: GridPoint,
        /// More than 0, at most [`MAX_SCALE_BAR_MU`]; its figures say this in the map's units.
        #[schemars(range(max = MAX_SCALE_BAR_MU), extend("exclusiveMinimum" = 0))]
        pub length_mu: f64,
        /// 1 to [`MAX_DIVISIONS`].
        #[schemars(range(min = 1, max = MAX_DIVISIONS))]
        pub divisions: u8,
        /// Its style, in the look.
        pub style: RefId,
    }
}

impl ScaleBar {
    pub fn validate(&self) -> Result<(), DocError> {
        if self.length_mu <= 0.0 {
            return Err(DocError::OutOfRange { field: "scale bar length" });
        }
        range("scale bar length", self.length_mu, 0.0, MAX_SCALE_BAR_MU)?;
        int("scale bar divisions", self.divisions.into(), 1, MAX_DIVISIONS.into())
    }
}

/// The pack of the frames the app draws itself, until packs define frames of their own.
pub const OWN_FRAMES: &str = "fantasymapcraft";

/// A frame the app draws itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameStyle {
    /// One line.
    Plain,
    /// A broad line with a fine one inside it.
    Double,
    /// Boxes in turn dark and light between two lines, as a scale bar's.
    Checked,
}

impl FrameStyle {
    pub const ALL: [FrameStyle; 3] = [FrameStyle::Plain, FrameStyle::Double, FrameStyle::Checked];

    /// Its id in [`OWN_FRAMES`]: what a map stores, so it never changes.
    pub fn id(self) -> &'static str {
        match self {
            FrameStyle::Plain => "frame.plain",
            FrameStyle::Double => "frame.double",
            FrameStyle::Checked => "frame.checked",
        }
    }

    /// As a map stores it.
    pub fn reference(self) -> Result<PackItemRef, DocError> {
        Ok(PackItemRef { pack: RefId::new(OWN_FRAMES)?, id: RefId::new(self.id())? })
    }

    /// The style a map stores as `frame`; `None` for one a pack defines, or one added later.
    pub fn of(frame: &PackItemRef) -> Option<FrameStyle> {
        Self::ALL.into_iter().find(|s| frame.pack.as_str() == OWN_FRAMES && frame.id.as_str() == s.id())
    }
}

stored_struct! {
    /// A frame round the map, fitted to the page and the paper when it is drawn.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Frame via RawFrame = "RawFrame", checked |f| f.validate();
    {
        /// The frame a pack defines.
        pub frame: PackItemRef,
        /// How far inside the page's edge it is drawn, 0 to [`MAX_FRAME_INSET_MU`] map units.
        #[schemars(range(min = 0.0, max = MAX_FRAME_INSET_MU))]
        pub inset_mu: f64,
        /// How many times as thick as its style is made, [`MIN_FRAME_THICKNESS`] to
        /// [`MAX_FRAME_THICKNESS`]; `None` is 1, and the only way to say so, so one frame has one hash.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = MIN_FRAME_THICKNESS, max = MAX_FRAME_THICKNESS))]
        pub thickness: Option<f64>,
        /// The ornament at its four corners; plain corners when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub corners: Option<FrameCorners>,
        /// What is seen outside it; the map goes on there when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub outside: Option<FrameOutside>,
    }
}

/// What is seen outside a frame that ends the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrameOutside {
    /// The paper alone: the map is cut at the frame's outer line.
    Paper,
}

/// The kind of symbol a frame's corners are drawn from, when none other is named.
pub const CORNER_SLOT: &str = "ornament.corner";

/// The ornament at a frame's corners: one drawing of a kind of symbol, chosen as a placed symbol's is, for the lower left corner
/// and turned for the others. How large it is follows the frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameCorners {
    pub slot: RefId,
    pub variant_seed: Seed,
    /// How many times as large as the frame asks, [`MIN_CORNER_SIZE`] to [`MAX_CORNER_SIZE`]; `None` is 1, and the only way to
    /// say so, so one frame has one hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = MIN_CORNER_SIZE, max = MAX_CORNER_SIZE))]
    pub size: Option<f64>,
}

/// The smallest and the largest a corner's ornament is drawn, 1 being as the frame asks.
pub const MIN_CORNER_SIZE: f64 = 0.5;
pub const MAX_CORNER_SIZE: f64 = 2.0;

impl FrameCorners {
    /// How many times as large as the frame asks it is drawn.
    pub fn size(&self) -> f64 {
        self.size.unwrap_or(1.0)
    }
}

impl Frame {
    /// How many times as thick as its style is made it is drawn.
    pub fn thickness(&self) -> f64 {
        self.thickness.unwrap_or(1.0)
    }

    pub fn validate(&self) -> Result<(), DocError> {
        range("frame inset", self.inset_mu, 0.0, MAX_FRAME_INSET_MU)?;
        if self.thickness == Some(1.0) {
            return Err(DocError::OutOfRange { field: "frame thickness" });
        }
        if let Some(corners) = &self.corners {
            if corners.size == Some(1.0) {
                return Err(DocError::OutOfRange { field: "frame corner size" });
            }
            range("frame corner size", corners.size(), MIN_CORNER_SIZE, MAX_CORNER_SIZE)?;
        }
        range("frame thickness", self.thickness(), MIN_FRAME_THICKNESS, MAX_FRAME_THICKNESS)
    }
}

/// The longest title and the longest line under it, each in bytes.
pub const MAX_TITLE_TEXT: u64 = 256;
/// The smallest and the largest a title box is drawn, 1 being as its text style is made.
pub const MIN_TITLE_SIZE: f64 = 0.25;
pub const MAX_TITLE_SIZE: f64 = 8.0;

/// What a title box looks like round its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TitleBorder {
    /// One line.
    Plain,
    /// A broad line with a fine one inside it.
    Double,
    /// As `Double`, its corners cut in.
    Notched,
    /// A ribbon with its ends folded behind it.
    Banner,
}

impl TitleBorder {
    pub const ALL: [TitleBorder; 4] = [TitleBorder::Plain, TitleBorder::Double, TitleBorder::Notched, TitleBorder::Banner];
}

stored_struct! {
    /// The map's title on a light panel (N-W-22): its text and a smaller line under it, as large as
    /// they are laid out.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct TitleBox via RawTitleBox = "RawTitleBox", checked |t| t.validate();
    {
        /// The middle of the panel's top edge, inside the map's limits: a longer text grows it to
        /// both sides, a larger one down.
        #[serde(with = "point")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Position")]
        pub at: GridPoint,
        /// 1 to [`MAX_TITLE_TEXT`] bytes, not blank, with no control character and none that turns the direction of text. Its
        /// own, not the map's title, so a map kept under a working name can be headed otherwise.
        #[schemars(length(min = 1, max = MAX_TITLE_TEXT))]
        pub text: String,
        /// The line under it, held to the same; none when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(length(min = 1, max = MAX_TITLE_TEXT))]
        pub subtitle: Option<String>,
        /// Its text style, in the look.
        pub style: RefId,
        pub border: TitleBorder,
        /// A border that a pack defines, drawn in place of `border`; without that pack `border` is drawn, and which pack is missing is said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub drawn_as: Option<PackItemRef>,
        /// How many times as large as its style is made, [`MIN_TITLE_SIZE`] to [`MAX_TITLE_SIZE`];
        /// `None` is 1, and the only way to say so, so one box has one hash.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = MIN_TITLE_SIZE, max = MAX_TITLE_SIZE))]
        pub size: Option<f64>,
        /// How much thicker than their face's the letters' strokes are, in ems, 0 to [`MAX_LETTER_WEIGHT`]; the style's when
        /// `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = 0.0, max = MAX_LETTER_WEIGHT))]
        pub weight: Option<f64>,
        /// The letters' colour, sRGB with straight alpha, 8 bits a channel, as every colour here; the style's when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub colour: Option<[u8; 4]>,
        /// The line round the letters; none when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub outline: Option<TitleOutline>,
        /// The panel's colour; the light its style is read on when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub panel: Option<[u8; 4]>,
    }
}

/// The line round a title's letters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TitleOutline {
    /// In ems of the letters, [`MIN_LABEL_HALO`] to [`MAX_LABEL_HALO`].
    #[schemars(range(min = MIN_LABEL_HALO, max = MAX_LABEL_HALO))]
    pub width: f64,
    pub colour: [u8; 4],
}

impl TitleBox {
    /// How many times as large as its style is made it is drawn.
    pub fn size(&self) -> f64 {
        self.size.unwrap_or(1.0)
    }

    pub fn validate(&self) -> Result<(), DocError> {
        for (field, t) in [("title text", Some(&self.text)), ("subtitle", self.subtitle.as_ref())] {
            let Some(t) = t else { continue };
            text(field, t, MAX_TITLE_TEXT)?;
            if t.trim().is_empty() || t.chars().any(unwritable) {
                return Err(DocError::BadText { field });
            }
        }
        if self.size == Some(1.0) {
            return Err(DocError::OutOfRange { field: "title size" });
        }
        if let Some(w) = self.weight {
            range("title letter weight", w, 0.0, MAX_LETTER_WEIGHT)?;
        }
        if let Some(o) = self.outline {
            range("title outline", o.width, MIN_LABEL_HALO, MAX_LABEL_HALO)?;
        }
        range("title size", self.size(), MIN_TITLE_SIZE, MAX_TITLE_SIZE)
    }
}

/// The most places a key lists, and the most it stores in the user's order.
pub const MAX_PLACES: usize = 999;
/// The longest heading of a key, in bytes.
pub const MAX_KEY_TITLE: u64 = 256;
/// How high a row of reading order is, in map units: places whose points lie in one are read
/// left to right.
pub const READING_ROW_MU: i64 = 128;

stored_struct! {
    /// A key of the map's places (R6 C8, N-C-12): a light panel listing each place by its number,
    /// the same number drawn on the place. See the [module](self) docs.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct PlaceKey via RawPlaceKey = "RawPlaceKey", checked |k| k.validate();
    {
        /// The panel's top left corner, inside the map's limits.
        #[serde(with = "point")]
        #[schemars(with = "fantasymapcraft_brush_model::outline::Position")]
        pub at: GridPoint,
        /// The text style of its entries and of the numbers on the map, in the look.
        pub style: RefId,
        /// Its heading, 1 to [`MAX_KEY_TITLE`] bytes, not blank, with no control character and none that turns the direction of
        /// text; none when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(length(min = 1, max = MAX_KEY_TITLE))]
        pub title: Option<String>,
        /// Places numbered first, in this order (at most [`MAX_PLACES`], each once); the rest
        /// follow in reading order. Ids no longer places are passed over.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(length(max = MAX_PLACES))]
        pub order: Vec<ObjectId>,
    }
}

impl PlaceKey {
    pub fn validate(&self) -> Result<(), DocError> {
        if let Some(t) = &self.title {
            text("key title", t, MAX_KEY_TITLE)?;
            if t.trim().is_empty() || t.chars().any(unwritable) {
                return Err(DocError::BadText { field: "key title" });
            }
        }
        if self.order.len() > MAX_PLACES {
            return Err(DocError::OutOfRange { field: "key order" });
        }
        let mut seen = self.order.clone();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() != self.order.len() {
            return Err(DocError::OutOfRange { field: "key order" });
        }
        Ok(())
    }
}

/// Whether object `id` of `map` is one of its places: on a City map, a building standing on its
/// own in the Buildings layer (not one of a row's or a quarter's, not deleted), but for a plain
/// house still named after its slot; or a square (of the Streets layer, or the Ground layer). It
/// looks the object's layer up; to ask of many, take [`places`] once.
pub fn is_place(map: &Map, id: ObjectId) -> bool {
    if map.kind() != MapKind::City {
        return false;
    }
    let Some(o) = map.object(id) else { return false };
    let core = |kind: CoreKind| map.layer(kind).is_some_and(|c| c.nodes.iter().any(|n| n.objects().contains(&id)));
    PLACE_LAYERS.into_iter().any(|kind| could_be_place(o, kind) && core(kind))
}

/// The layers a place may be in.
const PLACE_LAYERS: [CoreKind; 3] = [CoreKind::CityBuildings, CoreKind::CityStreets, CoreKind::CityGround];

/// Whether `o`, in core layer `core`, is a place ([`is_place`], the map's kind aside).
fn could_be_place(o: &Object, core: CoreKind) -> bool {
    match o.payload() {
        Payload::Instance { area: None, placement, .. } if !placement.tombstone && core == CoreKind::CityBuildings => {
            slot_of(o).is_none_or(|slot| !(slot.starts_with("town.house") && o.name() == slot))
        }
        Payload::Surface(s) => s.kind == SurfaceKind::Square && matches!(core, CoreKind::CityStreets | CoreKind::CityGround),
        _ => false,
    }
}

/// The slot or symbol id a building shows.
fn slot_of(o: &Object) -> Option<&str> {
    match o.payload() {
        Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, .. } => Some(slot.as_str()),
        Payload::Instance { choice: SymbolChoice::Pinned { symbol, .. }, .. } => Some(symbol.as_str()),
        _ => None,
    }
}

/// Every place of `map` ([`is_place`]), in reading order: rows [`READING_ROW_MU`] high from the
/// top of the page, top to bottom, each left to right, a tie by id. One pass over three layers.
pub fn places(map: &Map) -> Vec<ObjectId> {
    if map.kind() != MapKind::City {
        return Vec::new();
    }
    let top = map.meta().extent.min().y;
    let band = READING_ROW_MU.saturating_mul(fantasymapcraft_base::QUANTA_PER_MU).max(1);
    let mut all: Vec<((i64, i64), ObjectId)> = PLACE_LAYERS
        .into_iter()
        .filter_map(|k| map.layer(k).map(|c| (k, c)))
        .flat_map(|(k, c)| c.nodes.iter().flat_map(move |n| n.objects().iter().map(move |&id| (k, id))))
        .filter(|&(k, id)| map.object(id).is_some_and(|o| could_be_place(o, k)))
        .filter_map(|(_, id)| place_point(map, id).map(|p| ((p.y.saturating_sub(top).div_euclid(band), p.x), id)))
        .collect();
    all.sort_unstable();
    all.into_iter().map(|(_, id)| id).collect()
}

/// Where place `id` is: a building's point, a square's middle (of its bounds).
pub fn place_point(map: &Map, id: ObjectId) -> Option<GridPoint> {
    match map.object(id)?.payload() {
        Payload::Instance { xform, .. } => Some(xform.point()),
        Payload::Surface(s) => {
            let b = s.area.bounds()?;
            Some(GridPoint::new(b.min().x / 2 + b.max().x / 2, b.min().y / 2 + b.max().y / 2))
        }
        _ => None,
    }
}

/// How place `id` is named in a key: its object's name; a building still named after its slot or
/// symbol (`town.church`) by the slot's last part (`Church`); `Place` when it has no name.
pub fn place_name(map: &Map, id: ObjectId) -> String {
    let Some(o) = map.object(id) else { return "Place".to_owned() };
    let name = o.name().trim();
    if slot_of(o).is_some_and(|slot| slot == name) {
        let last = name.rsplit('.').next().unwrap_or(name).replace('_', " ");
        let mut chars = last.trim().chars();
        if let Some(c) = chars.next() {
            return c.to_uppercase().chain(chars).collect();
        }
    }
    if name.is_empty() { "Place".to_owned() } else { name.to_owned() }
}

/// The places a key numbers ([`numbered`]), the first number 1, and how many places there are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbered {
    /// At most [`MAX_PLACES`].
    pub places: Vec<ObjectId>,
    /// Every place of the map: more than `places` holds when there are over [`MAX_PLACES`].
    pub total: usize,
}

/// The places of `map` as a key numbers them: those in `order` that are places, in that order, then
/// the rest in reading order ([`places`]), at most [`MAX_PLACES`]; and how many there are in all.
pub fn numbered(map: &Map, order: &[ObjectId]) -> Numbered {
    let all = places(map);
    let total = all.len();
    let known: std::collections::BTreeSet<ObjectId> = all.iter().copied().collect();
    let mut first = std::collections::BTreeSet::new();
    let mut out: Vec<ObjectId> = order.iter().copied().filter(|id| known.contains(id) && first.insert(*id)).collect();
    out.extend(all.into_iter().filter(|id| !first.contains(id)));
    out.truncate(MAX_PLACES);
    Numbered { places: out, total }
}

/// The map's key of places: the one with the lowest id, the one drawn and edited; a second is not
/// drawn.
pub fn place_key(map: &Map) -> Option<(ObjectId, &PlaceKey)> {
    let finish = map.layers().iter().filter(|c| c.kind.accepts(crate::PayloadKind::Decoration));
    let ids = finish.flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter().copied()));
    ids.filter_map(|id| match map.object(id).map(|o| o.payload()) {
        Some(Payload::Decoration(Decoration::PlaceKey(k))) => Some((id, k)),
        _ => None,
    })
    .min_by_key(|(id, _)| *id)
}

/// A decoration of the map's finish.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Decoration {
    ScaleBar(ScaleBar),
    Frame(Frame),
    /// A key of places (R6 C8).
    PlaceKey(PlaceKey),
    /// The map's title on a panel (N-W-22).
    Title(TitleBox),
}

impl Decoration {
    /// Checks the values and the position against the map's limits.
    pub fn validate(&self, limits: &Limits) -> Result<(), DocError> {
        match self {
            Decoration::ScaleBar(s) => {
                s.validate()?;
                s.at.check(limits)?;
            }
            Decoration::Frame(f) => f.validate()?,
            Decoration::PlaceKey(k) => {
                k.validate()?;
                k.at.check(limits)?;
            }
            Decoration::Title(t) => {
                t.validate()?;
                t.at.check(limits)?;
            }
        }
        Ok(())
    }
}
