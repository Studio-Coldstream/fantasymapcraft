//! The semantic hash (architecture §2.6): BLAKE3 of the canonical encoding of a map's undoable
//! content. Equal content gives equal hashes however it was built or shared; any change to content
//! changes it (barring a BLAKE3 collision).
//!
//! **Left out** (bookkeeping meant to change, and identity): object generations, the id
//! allocator, journal sequence numbers, view ids, timestamps, history, and the map's [`MapId`](fantasymapcraft_base::MapId)
//! (a copy of a map has the same content under another id).
//!
//! **The encoding** is defined here, not by serde, so a serde attribute or format change cannot
//! move the hash. It is written straight into the hasher, never buffered.
//!
//! - The hasher is BLAKE3 in key-derivation mode with the context [`CONTEXT`]; the first bytes
//!   are the encoding version [`ENCODING`] as a `u32`.
//! - Integers are fixed-width little-endian in their declared width (`u8`, `u16`, `u32`, `u64`,
//!   `i16`, `i64`); ids are their `u64` value; a length or count is a `u64`.
//! - `bool` is one byte, 0 or 1. An `f64` is its IEEE-754 bits as a `u64`, with −0 written as +0
//!   (stored values are never NaN).
//! - A text is its byte length then its UTF-8 bytes. A list is its count then its items in stored
//!   order (which is canonical wherever order has no meaning: objects by id, packs by id, rings in
//!   `geom`'s canonical order). An `Option` is a byte 0, or a byte 1 then the value. An enum is a
//!   `u8` tag (the variant's position, as listed in its definition) then the variant's fields.
//! - A struct is its fields in this order:
//!   - map: meta (kind, title, extent `[min x, min y, max x, max y]`, seed, grid (cell `log2` as
//!     `u32`), min feature, max extent), look (below), packs (id, version, content hash's 32 bytes), core
//!     layers, objects, paper, settings (clip, then the map's seed and 1.0, where a grain was), generation records
//!     (recipe, recipe version, seed, params (name, value), packs, outputs);
//!   - core layer: kind (its stable id as a text), visible, locked, nodes, insert into; node: id,
//!     parent, name, visible, locked, opacity (`u8`), kind (user layer with its object ids, or
//!     group);
//!   - object: id, name, locked, payload: painted (tag 0): kind, then base, entries and outline as
//!     `brush-model` declares their fields, recursively; instance (tag 1): choice (slot (tag 0):
//!     slot, variant seed; pinned (tag 1): pack (as in packs), symbol), xform (x, y, rotation
//!     `u16`, scale `u32`, flip), area (an `Option` of the area's id then the slot's cell `[x, y]`
//!     as `i32`s and ordinal `u32`), placement (pinned, tombstone, moved, scaled, variant, 2 added to the last when coloured); fill
//!     area (tag 2): shape (a region), mix (symbol as in an instance's choice, weight `u32`, 2³¹ added when its
//!     role colours follow),
//!     spacing, density, size (two `u32`), rotation (two `u16`), flip, edge falloff, then, only
//!     when the area has sources, the byte 2 (a value no `bool` has) and its sources (role: area 0,
//!     bound 1, avoid 2; then an object (tag 0) or a layer (tag 1) and its id, or a core layer
//!     (tag 2) and its stable id as a text), then, only when it adapts, the byte 3, then keep on land, seed, recipe version `u32`; line (tag 3): shape (river (tag 0): preset (amplitude,
//!     wavelength, mouth width, taper, jaggedness, irregularity), mouth (first 0, last 1), recipe
//!     version `u32`; route (tag 1): class
//!     (road 0, trail 1, sea route 2), style (casing, fill, dash: an `Option` of width, on, off)),
//!     steps (points), seed, then, only when a route meets junctions, the byte 3 (a tag no end
//!     has) and its junctions (step `u32`, junction id), then, only when a street has rows of
//!     houses, the byte 4 (another such tag), its step keys (`u32` each) and its rows (side (left 0, right 1), the two
//!     keys it lies between as an `Option`, then its style: only when terraced, `u64::MAX` (a count no mix has), then
//!     mix as a fill area's, set-back, stagger, least and greatest gap, yards, least and greatest yard, density,
//!     variety, seed), then ends (two, each free (tag 0), coast
//!     (tag 1) or joins (tag 2) then the id); label (tag 4): text, style, anchor (point (tag 0) then the point; curve (tag 1) then
//!     its points), align (start 0, centre 1, end 2), overrides (size scale and letter spacing,
//!     each an `Option`, offset, flip); realm (tag 5): colour, parent (an `Option` of the id),
//!     intent (a region); decoration (tag 6): scale bar (tag 1; 0 was a compass, which is an instance): at (a point), length, divisions `u8`, style;
//!     frame (tag 2): frame (pack, id), inset, or with a thickness (tag 3): the same, then it; junction (tag 7): at (a point);
//!   - paper: id, preset (pack, id), recipe version, params (age, edge jaggedness, edge wear,
//!     stains, foxing, folds cols and rows, burn, tint, grain), seed, 0 (where a frame was), surface (turns,
//!     looseness, taper, skew, waviness, edges top, bottom, left, right, corner curl, end flares,
//!     seed), 0 (where a wear was).
//!
//! Turned point labels use payload tag 8, their nonzero `u16` turn, then the old label fields. A label with a letter
//! weight of its own or without its halo is tag 15: its `u16` turn (0 too), the weight and its pointer line's object, each
//! an `Option`, whether it has no halo, then those fields. One with a halo of a width of its own is tag 16: that width, then
//! as tag 15. One whose halo has a colour of its own is tag 17: the colour's four bytes, then the label as without it.
//! Zero turns retain payload tag 4 and its exact bytes. Biomes are tag 9, surfaces 10, quarters 11 (area, house
//! style, back buildings (mix, least and greatest yard, how full), trees (mix, share)), town walls 12 (steps, keys,
//! closed, width, spacing, tower, gate, body). A label with a pointer line (R6 C8) is tag 13: its `u16` turn (0 too),
//! the old label fields, then the id it points to. A key of places is decoration tag 4: at (a point), style, title (an
//! `Option` of a text), order (a list of ids). Wall plans are tag 14 (cell `log2` `u32`; walls (id, a, b, support's two
//! points, material (stone 0, timber 1), blocks, left and right rooms each an `Option` of the id, free); rooms (id, floor
//! (flagstone 0, planks 1, dirt 2, grass 3)); openings (id, host, at `i64`, width `i64`, kind (door 0, double door 1,
//! secret door 2, window 3, arch 4, portcullis 5), state (closed 0, open 1, locked 2, and 4 more where it faces its wall's left, 8 its right)); next wall, room and opening
//! ids); the next is 18.
//!
//! A grid with units (R7 §3) is written as the byte 2 (no `Option` begins with it), the cell `log2` `u32`, the
//! amount `f64` and the unit (feet 0, metres 1); a grid without them as before.
//!
//! **Additive extensions** (no new encoding version): R5 LI5a's junctions are a payload of their
//! own tag and a line field written only when not empty, R5 RI's reference picture is written after
//! the rest only when there is one, and R5 SC4's fill area sources are
//! written only when not empty, each under a tag or byte that no value can begin with at that
//! place, so every map without them keeps its encoding and its hash, and no two maps share one.
//! A frame's thickness is the same: a frame that has one takes the decoration tag 3. So are its corners: a frame with an
//! ornament there takes the tag 6: frame, inset, thickness (an `Option`), then the ornament's slot and variant seed; one with a size of its own the tag 7: the
//! same, then the size.
//! One that ends the map is the tag 8, then the frame as without that. A title with lettering or a panel of its own is the tag 9:
//! its weight, its letters' colour, its outline (width, colour) and its panel's colour, each an `Option`, then the title as
//! without them.
//! P1b-O6's settled base runs are the same: a base run's `settled` is written, only when set,
//! after its seed under the byte 2 (no `Option`, the overrides' first field, begins with it), then
//! its draw scale (an `Option`) and its segments `u64`.
//!
//! R6 C4's rows of houses are the same: a line field written only when a street has some, or keys for a quarter's.
//!
//! R5 CO2a's shore tips are the same: a polygon entry with tips takes the entry tag 2 (a ribbon is
//! 0, a polygon without tips 1), its fields as before, then its tip table; a settled run with tips
//! takes the byte 3 where one without starts with 2, then the same fields and its tip table. The
//! table is `brush-model`'s counted stream (`Tips::counted_stream`: draw scale bits `u64`, run
//! count `u64`, then each run's first segment `u64` and brush as a brush is written here), the
//! one its content key reads.
//!
//! R4 K1's look is the same: a map with no look or one look for all six groups and no overrides
//! writes its look as before (an `Option` of one pack item); any other look writes the byte 2
//! (no `Option` begins with it), its six groups and its overrides. An object's style overrides
//! are written, only when it has some, after its lock under the byte 255 (no payload's tag), then
//! its role colours (role, the four bytes of the colour).
//!
//! Every struct, the map included, is taken apart with a full pattern, so adding a field to any of them stops the
//! build here until the field is either encoded or left out on purpose.

use std::fmt;

use fantasymapcraft_base::blake3::Hasher;
use fantasymapcraft_base::{ObjectId, Seed};
use fantasymapcraft_brush_model::outline::{OutlineRing, OwnerInterval};
use fantasymapcraft_brush_model::painted::RunOutput;
use fantasymapcraft_brush_model::recipe::Curve;
use fantasymapcraft_brush_model::{
    Base, BaseRun, BaseRunContent, BrushRef, Channel, Device, Entry, EntryContent, Knot, Mode, Outline, Overrides, Owner, OwnerSpan, Painted, Part,
    PolygonEntry, Ribbon, SettledRun, Tips,
};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Ring};

use crate::paper::{Folds, GroundCover, MapDistance, PaperMarks, RollEdges};
use crate::travel::{GridShape, TravelGrid};
use crate::{
    Align, BackBuildings, Biome, DashPattern, Decoration, Frame, FrameCorners, FrameOutside, Junction, Label, LabelAnchor, LabelOverrides, Line, LineEnd,
    LineShape, LineSide, PlaceKey, Quarter, QuarterTrees, Realm, RiverBridge, RiverPreset, RoadBridges, RoadRoom, RouteClass, RouteStyle, ScaleBar,
    StepJunction, StreetHouses, StreetSide, Surface, SurfaceKind, TitleBorder, TitleBox, TownWall,
};
use crate::{CellGrid, FloorKind, GridUnits, LengthUnit, OpeningKind, OpeningState, PlanOpening, PlanRoom, PlanWall, WallMaterial, WallPlan, WallSide};
use crate::{
    CoreLayer, FillArea, FillSource, GenerationRecord, HouseRow, HouseStyle, LayerId, LayerNode, LookOverrides, Map, MapKind, MapLook, MapMeta, MapSettings,
    MixItem, NodeKind, Object, ObjectContent, PackItemRef, PackRef, PaintedKind, PaperParams, PaperSheet, Payload, PlacementOverrides, RecipeParam, RefId,
    ReferencePicture, ReferencePlace, RoleColour, RollSurface, SlotKey, SourceRef, SourceRole, StyleOverrides, SymbolChoice, Xform,
};

/// The BLAKE3 key-derivation context of the semantic hash; changing it changes every hash.
pub const CONTEXT: &[u8] = b"FantasyMapCraft 2026-11-21 doc semantic hash";
/// The version of the encoding below; it changes whenever the encoding does.
pub const ENCODING: u32 = 2;

/// The byte an object's style overrides are written under, before its payload: no payload's tag.
const STYLE_TAG: u8 = 0xff;

/// A map's semantic hash.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemanticHash(pub [u8; 32]);

impl fmt::Display for SemanticHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for SemanticHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SemanticHash({self})")
    }
}

/// The semantic hash of `map` (see the [module](self) docs).
pub fn semantic_hash(map: &Map) -> SemanticHash {
    let mut c = Canon(Hasher::new_derive_key(CONTEXT));
    c.u32(ENCODING);
    map_content(&mut c, map);
    SemanticHash(c.0.finalize())
}

/// The canonical writer.
struct Canon(Hasher);

impl Canon {
    fn bytes(&mut self, b: &[u8]) {
        self.0.update(b);
    }
    fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }
    fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.bytes(&v.to_le_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.bytes(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.bytes(&v.to_le_bytes());
    }
    fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }
    fn f64(&mut self, v: f64) {
        // −0 and +0 are one value; adding 0.0 turns −0 into +0 and leaves every other value.
        self.u64((v + 0.0).to_bits());
    }
    fn len(&mut self, n: usize) {
        self.u64(crate::check::len64(n));
    }
    fn text(&mut self, s: &str) {
        self.len(s.len());
        self.bytes(s.as_bytes());
    }
    fn id(&mut self, id: ObjectId) {
        self.u64(id.raw());
    }
    fn seed(&mut self, s: Seed) {
        self.u64(s.0);
    }
    fn option<T>(&mut self, v: Option<&T>, f: impl FnOnce(&mut Self, &T)) {
        match v {
            None => self.u8(0),
            Some(v) => {
                self.u8(1);
                f(self, v);
            }
        }
    }
    fn list<'a, T: 'a>(&mut self, items: impl ExactSizeIterator<Item = &'a T>, mut f: impl FnMut(&mut Self, &T)) {
        self.len(items.len());
        for item in items {
            f(self, item);
        }
    }
    fn point(&mut self, p: GridPoint) {
        self.i64(p.x);
        self.i64(p.y);
    }
    fn ref_id(&mut self, r: &RefId) {
        self.text(r.as_str());
    }
}

fn map_content(c: &mut Canon, map: &Map) {
    let Map { meta: m, look, packs, layers, objects, paper: sheet, reference, settings, records } = map;
    meta(c, m);
    map_look(c, look);
    c.list(packs.iter(), pack_ref);
    c.list(layers.iter(), core_layer);
    c.len(objects.len());
    for o in objects.iter() {
        object(c, o);
    }
    c.option(sheet.as_deref(), paper);
    // `houses_settled` and `houses_lacking` are bookkeeping (R6): they choose how the next plan of a town's houses is worked out, never what it gives.
    let MapSettings {
        clip_to_paper,
        content_scale,
        map_scale,
        symbol_scale,
        distance,
        paper_marks,
        ground,
        ground_drawn_as,
        colours,
        cell_sized,
        raised_rocks,
        houses_settled: _,
        houses_lacking: _,
        travel_grid,
    } = settings;
    c.bool(*clip_to_paper);
    // Where every map had a grain that nothing was drawn by, made of its seed and never changed: a map from then is the map it was.
    c.seed(m.seed);
    c.f64(1.0);
    c.list(records.iter(), record);
    // Additive extension after the old encoding: absent settings retain their exact hash.
    if let Some(scale) = content_scale {
        c.u8(2);
        c.f64(*scale);
    }
    // D217's two numbers, likewise additive after the anchor: a map written before them (both
    // absent) keeps its hash until a scale is edited, and each number hashes apart under its
    // own tag (no value above begins with 3 or 4 there).
    if let Some(scale) = map_scale {
        c.u8(3);
        c.f64(*scale);
    }
    if let Some(scale) = symbol_scale {
        c.u8(4);
        c.f64(*scale);
    }
    // R5 EX3: map distance unit and scale, additive after the scale numbers (no value above
    // begins with 5 there), so every map without one keeps its exact hash.
    if let Some(MapDistance { unit, per_mu }) = distance.as_deref() {
        c.u8(5);
        c.text(unit);
        c.f64(*per_mu);
    }
    // R5 RI: the reference picture, additive after the distance in the same way. Its file by its
    // own BLAKE3 hash, so hashing a map does not read the file again.
    if let Some(ReferencePicture { name, size_px: [w, h], file, place }) = reference.as_deref() {
        c.u8(6);
        c.text(name);
        c.u32(*w);
        c.u32(*h);
        c.bytes(&file.hash());
        let ReferencePlace { centre, width_mu, rotation, opacity, visible, locked } = place;
        c.point(*centre);
        c.f64(*width_mu);
        c.u16(*rotation);
        c.u8(*opacity);
        c.bool(*visible);
        c.bool(*locked);
    }
    // D240: where the paper's marks go and whether they show, additive after the reference
    // picture (no value above begins with 7 there), so every map that has set none keeps its
    // exact hash.
    if let Some(PaperMarks { over_all, visible }) = paper_marks {
        c.u8(7);
        c.bool(*over_all);
        c.bool(*visible);
    }
    // R6 C10: additive after the marks, as they are after what is before them.
    if let Some(cover) = ground {
        c.u8(8);
        // D263 6a: stone beside grass, so a grass map's hash is as it was.
        c.u8(match cover {
            GroundCover::Grass => 1,
            GroundCover::Stone => 2,
        });
    }
    // #787: the user's own colours, additive after the ground, in their order.
    if let Some(colours) = colours.as_deref().filter(|c| !c.is_empty()) {
        c.u8(9);
        c.u64(colours.len() as u64);
        for crate::OwnColour { name, rgb } in colours {
            c.text(name);
            c.bytes(rgb);
        }
    }
    // R7 B5: a Battle map whose symbols are sized in its cells, additive after the colours (no value above
    // begins with 10 there), so every map made before keeps its exact hash.
    if *cell_sized {
        c.u8(10);
    }
    // N-W-16: the travel grid, additive after the cells in the same way.
    if let Some(TravelGrid { shape, cell_mu, numbers, opacity, offset_mu }) = travel_grid {
        c.u8(11);
        c.u8(match shape {
            GridShape::Square => 1,
            GridShape::HexPointed => 2,
            GridShape::HexFlat => 3,
        });
        c.f64(*cell_mu);
        c.bool(*numbers);
        c.u8(*opacity);
        // D333: additive in the same way, so a grid that is not moved keeps its hash.
        if let Some([right, down]) = offset_mu {
            c.u8(12);
            c.f64(*right);
            c.f64(*down);
        }
    }
    // D347: additive after the travel grid (no value above begins with 13 there), so every map made before keeps its exact hash.
    if *raised_rocks {
        c.u8(13);
    }
    if let Some(item) = ground_drawn_as {
        c.u8(14);
        item_ref(c, item);
    }
}

fn pack_ref(c: &mut Canon, p: &PackRef) {
    // The name is no content: whoever has the pack's hash has the name with it.
    let PackRef { id, version, content_hash, name: _ } = p;
    c.ref_id(id);
    c.u32(*version);
    c.bytes(content_hash);
}

fn record(c: &mut Canon, r: &GenerationRecord) {
    let GenerationRecord { recipe, recipe_version, seed, params, packs, outputs } = r;
    c.ref_id(recipe);
    c.u32(*recipe_version);
    c.seed(*seed);
    c.list(params.iter(), |c, p| {
        let RecipeParam { name, value } = p;
        c.ref_id(name);
        c.f64(*value);
    });
    c.list(packs.iter(), pack_ref);
    c.list(outputs.iter(), |c, o| c.id(*o));
}

fn meta(c: &mut Canon, m: &MapMeta) {
    // `id` is identity, not content.
    let MapMeta { id: _, kind, title, extent, seed, grid, min_feature_mu, limits } = m;
    c.u8(match kind {
        MapKind::World => 0,
        MapKind::City => 1,
        MapKind::Battle => 2,
    });
    c.text(title);
    c.point(extent.min());
    c.point(extent.max());
    c.seed(*seed);
    match grid {
        None => c.u8(0),
        Some(CellGrid { size, units: None }) => {
            c.u8(1);
            c.u32(size.log2());
        }
        Some(CellGrid { size, units: Some(GridUnits { amount, unit }) }) => {
            c.u8(2);
            c.u32(size.log2());
            c.f64(*amount);
            c.u8(match unit {
                LengthUnit::Feet => 0,
                LengthUnit::Metres => 1,
            });
        }
    }
    c.f64(*min_feature_mu);
    c.i64(limits.max_extent_mu());
}

/// The map's look: as before K1 (an `Option` of one look) for the default and for one look in
/// every group with no overrides; otherwise the byte 2 (a value no `Option` begins with), each
/// group (an `Option`, in [`LookGroup::ALL`]'s order) and the overrides (role colours, grid
/// opacity an `Option` of a `u8`); with packs named to fill it, the byte 3, the same, then those
/// packs' ids; with outlines of its own for some text styles, the byte 4, those (style, width `u32`), or where one has
/// a colour the byte 5, those (style, width and colour each an `Option`), then the same.
fn map_look(c: &mut Canon, l: &MapLook) {
    if l.is_default() {
        return c.option(None::<&PackItemRef>, item_ref);
    }
    if let Some(one) = l.single() {
        return c.option(Some(one), item_ref);
    }
    let MapLook { colours, paper_frame, edges, lines, text, symbols, overrides, filled_from } = l;
    let LookOverrides { colours: own, grid_opacity, outlines } = overrides;
    if !outlines.is_empty() {
        // The byte 4 begins a look with outlines of its own for some text styles: they, then the look as without them. Where one
        // has a colour the byte is 5, and each has its width and its colour as options.
        let coloured = outlines.iter().any(|o| o.colour.is_some());
        c.u8(if coloured { 5 } else { 4 });
        c.list(outlines.iter(), |c, crate::StyleOutline { style, width, colour }| {
            c.ref_id(style);
            if coloured {
                c.option(width.as_ref(), |c, w| c.u32(u32::from(*w)));
                c.option(colour.as_ref(), |c, rgba| c.bytes(rgba));
            } else {
                c.u32(u32::from(width.unwrap_or(0)));
            }
        });
    }
    c.u8(if filled_from.is_empty() { 2 } else { 3 });
    for g in [colours, paper_frame, edges, lines, text, symbols] {
        c.option(g.as_ref(), item_ref);
    }
    role_colours(c, own);
    c.option(grid_opacity.as_ref(), |c, o| c.u8(*o));
    if !filled_from.is_empty() {
        c.list(filled_from.iter(), Canon::ref_id);
    }
}

fn role_colours(c: &mut Canon, colours: &[RoleColour]) {
    c.list(colours.iter(), |c, r| {
        let RoleColour { role, rgba } = r;
        c.ref_id(role);
        c.bytes(rgba);
    });
}

fn item_ref(c: &mut Canon, r: &PackItemRef) {
    let PackItemRef { pack, id } = r;
    c.ref_id(pack);
    c.ref_id(id);
}

fn layer_id(c: &mut Canon, id: &LayerId) {
    c.id(id.0);
}

fn core_layer(c: &mut Canon, l: &CoreLayer) {
    let CoreLayer { kind, visible, locked, nodes, insert_into } = l;
    c.text(kind.id());
    c.bool(*visible);
    c.bool(*locked);
    c.list(nodes.iter(), node);
    layer_id(c, insert_into);
}

fn node(c: &mut Canon, n: &LayerNode) {
    let LayerNode { id, parent, name, visible, locked, opacity, size_multiplier, kind } = n;
    layer_id(c, id);
    c.option(parent.as_ref(), layer_id);
    c.text(name);
    c.bool(*visible);
    c.bool(*locked);
    c.u8(*opacity);
    if let Some(scale) = size_multiplier {
        c.u8(2); // Neither node kind begins with this tag.
        c.f64(*scale);
    }
    match kind {
        NodeKind::Layer { objects } => {
            c.u8(0);
            c.list(objects.iter(), |c, o| c.id(*o));
        }
        NodeKind::Group => c.u8(1),
    }
}

fn object(c: &mut Canon, o: &Object) {
    // The generation is cache identity, not content.
    c.id(o.id());
    let ObjectContent { name, locked, style, payload } = o.content();
    c.text(name);
    c.bool(*locked);
    // Additive (R4 K1): only when the object has some, under a byte no payload's tag is.
    let StyleOverrides { colours } = style;
    if !colours.is_empty() {
        c.u8(STYLE_TAG);
        role_colours(c, colours);
    }
    match payload {
        Payload::Painted { kind, painted: p } => {
            c.u8(0);
            c.u8(match kind {
                PaintedKind::Region => 0,
                PaintedKind::MarkGroup => 1,
            });
            painted(c, p);
        }
        Payload::Instance { choice, xform, area, placement } => {
            c.u8(1);
            symbol(c, choice);
            xform_of(c, xform);
            c.option(area.as_ref(), |c, (id, slot)| {
                c.id(*id);
                let SlotKey { cell: [cx, cy], ordinal } = slot;
                c.i32(*cx);
                c.i32(*cy);
                c.u32(*ordinal);
            });
            let PlacementOverrides { pinned, tombstone, moved, scaled, variant, coloured } = placement;
            for v in [pinned, tombstone, moved, scaled] {
                c.bool(*v);
            }
            // One byte for both: `coloured` as its second bit, so without it the encoding is as it was.
            c.u8(u8::from(*variant) | u8::from(*coloured) << 1);
        }
        Payload::FillArea(f) => {
            c.u8(2);
            fill_area(c, f);
        }
        Payload::Line(l) => {
            c.u8(3);
            line(c, l);
        }
        Payload::Label(l) => {
            // Tag 8 adds a point turn without changing the old label encoding; tag 13 a pointer
            // line, with the turn always; tag 15 a letter weight or no halo, with both always; tag 16 a
            // halo's width, then as tag 15; tag 17 a halo's colour, then the label as without it.
            if let Some(rgba) = l.overrides.halo_colour {
                c.u8(17);
                c.bytes(&rgba);
            }
            match l.leader {
                leader if l.overrides.weight.is_some() || l.overrides.bare || l.overrides.halo.is_some() => {
                    c.u8(if l.overrides.halo.is_some() { 16 } else { 15 });
                    if let Some(halo) = l.overrides.halo {
                        c.f64(halo);
                    }
                    c.u16(l.overrides.rotation);
                    c.option(l.overrides.weight.as_ref(), |c, w| c.f64(*w));
                    c.option(leader.as_ref(), |c, to| c.id(*to));
                    c.bool(l.overrides.bare);
                    label(c, l);
                }
                Some(to) => {
                    c.u8(13);
                    c.u16(l.overrides.rotation);
                    label(c, l);
                    c.id(to);
                }
                None => {
                    c.u8(if l.overrides.rotation == 0 { 4 } else { 8 });
                    if l.overrides.rotation != 0 {
                        c.u16(l.overrides.rotation);
                    }
                    label(c, l);
                }
            }
        }
        Payload::Realm(r) => {
            c.u8(5);
            let Realm { colour, parent, intent } = r;
            c.ref_id(colour);
            c.option(parent.as_ref(), |c, id| c.id(*id));
            region(c, intent);
        }
        Payload::Decoration(d) => {
            c.u8(6);
            decoration(c, d);
        }
        Payload::Junction(j) => {
            c.u8(7);
            let Junction { at } = j;
            c.point(*at);
        }
        // Tag 8 is a turned label.
        Payload::Biome(b) => {
            c.u8(9);
            let Biome { colour, softness, area } = b;
            c.ref_id(colour);
            c.u32(*softness);
            region(c, area);
        }
        Payload::Surface(s) => {
            if let Some(item) = &s.drawn_as {
                c.u8(32);
                item_ref(c, item);
            }
            c.u8(10);
            let Surface { kind, softness, area, water_through, drawn_as: _ } = s;
            c.u8(match kind {
                SurfaceKind::Square => 0,
                SurfaceKind::Garden => 1,
                SurfaceKind::Field => 2,
                SurfaceKind::Water => 3,
                SurfaceKind::Quay => 4,
                SurfaceKind::Flagstone => 5,
                SurfaceKind::Planks => 6,
                SurfaceKind::Dirt => 7,
                SurfaceKind::Grass => 8,
                SurfaceKind::Pit => 9,
                SurfaceKind::Cave => 10,
                SurfaceKind::Bog => 11,
                SurfaceKind::Stone => 12,
                SurfaceKind::Rock => 13,
                SurfaceKind::DeepWater => 14,
            });
            region(c, area);
            // Only a soft edge is said, so an area without one hashes as it did before there were any.
            if *softness > 0 {
                c.u32(*softness);
            }
            // Past any softness, which rock has none of.
            if *water_through {
                c.u32(u32::MAX);
            }
        }
        Payload::Quarter(q) => {
            c.u8(11);
            let Quarter { area, style, backs: BackBuildings { mix, yard_mu: [least, most], full }, trees: QuarterTrees { mix: kinds, share } } = q;
            region(c, area);
            house_style(c, style);
            mixed(c, mix);
            for v in [least, most, full] {
                c.f64(*v);
            }
            mixed(c, kinds);
            c.f64(*share);
        }
        Payload::Wall(w) => {
            c.u8(12);
            let TownWall { steps, keys, closed, width_mu, spacing_mu, tower, gate, body } = w;
            c.list(steps.iter(), |c, p| c.point(*p));
            c.list(keys.iter(), |c, k| c.u32(*k));
            c.bool(*closed);
            c.f64(*width_mu);
            c.f64(*spacing_mu);
            symbol(c, tower);
            symbol(c, gate);
            region(c, body);
        }
        Payload::WallPlan(p) => {
            // 14: tag 13 is a label with a pointer line (R6 C8).
            c.u8(if p.drawing_refs().next().is_some() { 33 } else { 14 });
            wall_plan(c, p);
        }
    }
}

fn wall_plan(c: &mut Canon, p: &WallPlan) {
    let WallPlan { cell_log2, walls, rooms, openings, next_wall, next_room, next_opening } = p;
    c.u32(*cell_log2);
    c.list(walls.iter(), |c, w| {
        let PlanWall { id, a, b, support, material, blocks, left, right, free, drawn_as: _ } = w;
        c.u64(*id);
        c.point(*a);
        c.point(*b);
        c.point(support[0]);
        c.point(support[1]);
        c.u8(match material {
            WallMaterial::Stone => 0,
            WallMaterial::Timber => 1,
        });
        c.bool(*blocks);
        c.option(left.as_ref(), |c, r| c.u64(*r));
        c.option(right.as_ref(), |c, r| c.u64(*r));
        c.bool(*free);
    });
    c.list(rooms.iter(), |c, r| {
        let PlanRoom { id, floor, drawn_as: _ } = r;
        c.u64(*id);
        c.u8(match floor {
            FloorKind::Flagstone => 0,
            FloorKind::Planks => 1,
            FloorKind::Dirt => 2,
            FloorKind::Grass => 3,
        });
    });
    c.list(openings.iter(), |c, o| {
        let PlanOpening { id, host, at, width, kind, state, faces } = o;
        c.u64(*id);
        c.u64(*host);
        c.i64(*at);
        c.i64(*width);
        c.u8(match kind {
            OpeningKind::Door => 0,
            OpeningKind::DoubleDoor => 1,
            OpeningKind::SecretDoor => 2,
            OpeningKind::Window => 3,
            OpeningKind::Arch => 4,
            OpeningKind::Portcullis => 5,
        });
        let state = match state {
            OpeningState::Closed => 0,
            OpeningState::Open => 1,
            OpeningState::Locked => 2,
        };
        let faces = match faces {
            None => 0,
            Some(WallSide::Left) => 4,
            Some(WallSide::Right) => 8,
        };
        c.u8(state + faces);
    });
    c.u64(*next_wall);
    c.u64(*next_room);
    c.u64(*next_opening);
    if p.drawing_refs().next().is_some() {
        c.len(walls.iter().filter(|w| w.drawn_as.is_some()).count());
        for w in walls.iter().filter(|w| w.drawn_as.is_some()) {
            c.u64(w.id);
            if let Some(item) = &w.drawn_as {
                item_ref(c, item);
            }
        }
        c.len(rooms.iter().filter(|r| r.drawn_as.is_some()).count());
        for r in rooms.iter().filter(|r| r.drawn_as.is_some()) {
            c.u64(r.id);
            if let Some(item) = &r.drawn_as {
                item_ref(c, item);
            }
        }
    }
}

fn xform_of(c: &mut Canon, x: &Xform) {
    let Xform { x, y, rotation, scale, flip } = x;
    c.i64(*x);
    c.i64(*y);
    c.u16(*rotation);
    c.u32(*scale);
    c.bool(*flip);
}

fn points(c: &mut Canon, p: &[GridPoint]) {
    c.list(p.iter(), |c, p| c.point(*p));
}

fn line(c: &mut Canon, l: &Line) {
    let Line { shape, steps, seed, ends, junctions, houses, bridges } = l;
    match shape {
        LineShape::River { preset, mouth, recipe_version } => {
            c.u8(0);
            let RiverPreset { amplitude_mu, wavelength_mu, mouth_width_mu, taper, jaggedness, irregularity, bank_mu: _ } = preset;
            for v in [amplitude_mu, wavelength_mu, mouth_width_mu, taper, jaggedness, irregularity] {
                c.f64(*v);
            }
            c.u8(match mouth {
                LineSide::First => 0,
                LineSide::Last => 1,
            });
            c.u32(*recipe_version);
        }
        LineShape::Route { class, style, .. } => {
            c.u8(1);
            c.u8(match class {
                RouteClass::Road => 0,
                RouteClass::Trail => 1,
                RouteClass::SeaRoute => 2,
                RouteClass::MainStreet => 3,
                RouteClass::Street => 4,
                RouteClass::Alley => 5,
            });
            let RouteStyle { casing_mu, fill_mu, dash } = style;
            c.f64(*casing_mu);
            c.f64(*fill_mu);
            c.option(dash.as_ref(), |c, d| {
                let DashPattern { width_mu, on_mu, off_mu } = d;
                for v in [width_mu, on_mu, off_mu] {
                    c.f64(*v);
                }
            });
        }
    }
    // An additive tag before the point count (whose bounded u64 starts below 4097).
    if let LineShape::Route { curve: Some(curve), .. } = shape {
        c.u64(u64::MAX);
        c.u8(match curve {
            crate::RouteCurve::Straight => 0,
            crate::RouteCurve::Smooth => 1,
        });
    }
    // The same for a river's own banks, under another count no line has.
    if let LineShape::River { preset: RiverPreset { bank_mu: Some(bank), .. }, .. } = shape {
        c.u64(u64::MAX - 1);
        c.f64(*bank);
    }
    points(c, steps);
    c.seed(*seed);
    // Only when not empty, under a tag no end has (an end's first byte is 0, 1 or 2): lines
    // without junctions keep their encoding.
    if !junctions.is_empty() {
        c.u8(3);
        c.list(junctions.iter(), |c, j| {
            let StepJunction { step, node } = j;
            c.u32(*step);
            c.id(*node);
        });
    }
    // The same, under another tag: streets without rows of houses keep their encoding.
    if let Some(StreetHouses { keys, rows }) = houses {
        c.u8(4);
        c.list(keys.iter(), |c, k| c.u32(*k));
        c.list(rows.iter(), |c, HouseRow { side, between, style }| {
            c.u8(match side {
                StreetSide::Left => 0,
                StreetSide::Right => 1,
            });
            c.option(between.as_ref(), |c, [first, last]| {
                c.u32(*first);
                c.u32(*last);
            });
            house_style(c, style);
        });
    }
    // And under another: roads whose bridges are as made keep theirs.
    if let Some(RoadBridges { size, over }) = bridges {
        c.u8(5);
        c.option(size.as_ref(), |c, s| c.f64(*s));
        c.list(over.iter(), |c, RiverBridge { river, size }| {
            c.id(*river);
            c.f64(*size);
        });
    }
    for e in ends {
        match e {
            LineEnd::Free => c.u8(0),
            LineEnd::Coast => c.u8(1),
            LineEnd::Joins(id) => {
                c.u8(2);
                c.id(*id);
            }
        }
    }
}

fn label(c: &mut Canon, l: &Label) {
    let Label { text, style, anchor, align, overrides, leader: _ } = l;
    c.text(text);
    c.ref_id(style);
    match anchor {
        LabelAnchor::Point(p) => {
            c.u8(0);
            c.point(*p);
        }
        LabelAnchor::Curve(p) => {
            c.u8(1);
            points(c, p);
        }
    }
    c.u8(match align {
        Align::Start => 0,
        Align::Centre => 1,
        Align::End => 2,
    });
    // The rest is written before the label, only when it has any.
    let LabelOverrides { size_scale, letter_spacing, offset_mu, flip, rotation: _, weight: _, bare: _, halo: _, halo_colour: _ } = overrides;
    for v in [size_scale, letter_spacing] {
        c.option(v.as_ref(), |c, v| c.f64(*v));
    }
    c.f64(*offset_mu);
    c.bool(*flip);
}

fn decoration(c: &mut Canon, d: &Decoration) {
    match d {
        // 0 was a compass, which is an instance now.
        Decoration::ScaleBar(s) => {
            c.u8(1);
            let ScaleBar { at, length_mu, divisions, style } = s;
            c.point(*at);
            c.f64(*length_mu);
            c.u8(*divisions);
            c.ref_id(style);
        }
        Decoration::Frame(f) => {
            let Frame { frame, inset_mu, thickness, corners, outside } = f;
            if let Some(FrameOutside::Paper) = outside {
                // Tag 8 is any frame that ends the map: that it does, then the frame as without it.
                c.u8(8);
            }
            c.u8(match (corners, thickness) {
                (Some(FrameCorners { size: Some(_), .. }), _) => 7,
                (Some(_), _) => 6,
                (None, Some(_)) => 3,
                (None, None) => 2,
            });
            item_ref(c, frame);
            c.f64(*inset_mu);
            if let Some(FrameCorners { slot, variant_seed, size }) = corners {
                c.option(thickness.as_ref(), |c, v| c.f64(*v));
                c.ref_id(slot);
                c.u64(variant_seed.0);
                if let Some(size) = size {
                    c.f64(*size);
                }
            } else if let Some(thickness) = thickness {
                c.f64(*thickness);
            }
        }
        Decoration::PlaceKey(k) => {
            c.u8(4);
            let PlaceKey { at, style, title, order } = k;
            c.point(*at);
            c.ref_id(style);
            c.option(title.as_ref(), |c, t: &String| c.text(t));
            c.u64(order.len() as u64);
            for &id in order {
                c.id(id);
            }
        }
        Decoration::Title(t) => {
            let TitleBox { at, text, subtitle, style, border, drawn_as, size, weight, colour, outline, panel } = t;
            if weight.is_some() || colour.is_some() || outline.is_some() || panel.is_some() {
                // Tag 9 is a title with lettering or a panel of its own: those, then the title as without them.
                c.u8(9);
                c.option(weight.as_ref(), |c, w| c.f64(*w));
                c.option(colour.as_ref(), |c, rgba| c.bytes(rgba));
                c.option(outline.as_ref(), |c, crate::finish::TitleOutline { width, colour }| {
                    c.f64(*width);
                    c.bytes(colour);
                });
                c.option(panel.as_ref(), |c, rgba| c.bytes(rgba));
            }
            if let Some(item) = drawn_as {
                // Tag 10 is a title in a pack's border: which, then the title as without it.
                c.u8(10);
                item_ref(c, item);
            }
            c.u8(5);
            c.point(*at);
            c.text(text);
            c.option(subtitle.as_ref(), |c, t: &String| c.text(t));
            c.ref_id(style);
            c.u8(match border {
                TitleBorder::Plain => 0,
                TitleBorder::Double => 1,
                TitleBorder::Notched => 2,
                TitleBorder::Banner => 3,
            });
            c.option(size.as_ref(), |c, v| c.f64(*v));
        }
    }
}

fn symbol(c: &mut Canon, s: &SymbolChoice) {
    match s {
        SymbolChoice::Slot { slot, variant_seed } => {
            c.u8(0);
            c.ref_id(slot);
            c.seed(*variant_seed);
        }
        SymbolChoice::Pinned { pack, symbol } => {
            c.u8(1);
            pack_ref(c, pack);
            c.ref_id(symbol);
        }
    }
}

/// Set in a mix item's weight when its colours follow.
const COLOURED: u32 = 1 << 31;
const _: () = assert!(crate::object::MAX_WEIGHT < COLOURED);

fn mixed(c: &mut Canon, mix: &[MixItem]) {
    c.list(mix.iter(), |c, m| {
        let MixItem { symbol: s, weight, style: StyleOverrides { colours } } = m;
        symbol(c, s);
        // Colours only when there are some, marked in a bit no weight has.
        if colours.is_empty() {
            c.u32(*weight);
        } else {
            c.u32(*weight | COLOURED);
            role_colours(c, colours);
        }
    });
}

fn house_style(c: &mut Canon, s: &HouseStyle) {
    let HouseStyle { mix, set_back_mu, stagger_mu, gap_mu: [gap, widest], yards, yard_mu: [shallow, deep], density, variety, seed, terraced } = s;
    // Only when on, before the mix: `u64::MAX` is a count no mix has, so a style without it keeps its encoding.
    if *terraced {
        c.u64(u64::MAX);
    }
    mixed(c, mix);
    for v in [set_back_mu, stagger_mu, gap, widest, yards, shallow, deep, density, variety] {
        c.f64(*v);
    }
    c.seed(*seed);
}

fn fill_area(c: &mut Canon, f: &FillArea) {
    // `settled` is bookkeeping (R5 AD1c): it chooses how the next adapting edit is worked out, never
    // what it gives, so it is not content.
    let FillArea {
        shape,
        mix,
        spacing_mu,
        density,
        size,
        rotation,
        flip,
        edge_falloff,
        keep_on_land,
        seed,
        recipe_version,
        sources,
        adapts,
        hidden,
        roads,
        water,
        bank_mu,
        off_places,
        settled: _,
    } = f;
    region(c, shape);
    mixed(c, mix);
    c.f64(*spacing_mu);
    c.f64(*density);
    for s in size {
        c.u32(*s);
    }
    for r in rotation {
        c.u16(*r);
    }
    c.bool(*flip);
    c.f64(*edge_falloff);
    // Only when not empty, under a byte no `bool` is (keep on land's is 0 or 1): areas without
    // sources keep their encoding.
    if !sources.is_empty() {
        c.u8(2);
        c.list(sources.iter(), |c, s| {
            let FillSource { role, of } = s;
            c.u8(match role {
                SourceRole::Area => 0,
                SourceRole::Bound => 1,
                SourceRole::Avoid => 2,
            });
            match of {
                SourceRef::Object(id) => {
                    c.u8(0);
                    c.id(*id);
                }
                SourceRef::Layer(LayerId(id)) => {
                    c.u8(1);
                    c.id(*id);
                }
                SourceRef::Core(k) => {
                    c.u8(2);
                    c.text(k.id());
                }
            }
        });
    }
    // Only when on, under the byte 3, after the sources' 2 and before keep on land's 0 or 1:
    // at each position the four bytes are distinct, so the encoding stays one to one, and fills
    // stored before it (off) keep their encoding (R5 AD1a).
    if *adapts {
        c.u8(3);
    }
    // Additive tag, distinct from sources, adapts and keep_on_land; visible fills keep their hash.
    if *hidden {
        c.u8(4);
    }
    // The same: fills that say nothing of roads keep theirs.
    if let Some(room) = roads {
        c.u8(5);
        c.u8(match room {
            RoadRoom::Feet => 0,
            RoadRoom::Whole => 1,
        });
    }
    // And of water.
    if let Some(room) = water {
        c.u8(6);
        c.u8(match room {
            RoadRoom::Feet => 0,
            RoadRoom::Whole => 1,
        });
    }
    // And of the width of banks.
    if let Some(bank) = bank_mu {
        c.u8(7);
        c.f64(*bank);
    }
    // And of places.
    if *off_places {
        c.u8(8);
    }
    c.bool(*keep_on_land);
    c.seed(*seed);
    c.u32(*recipe_version);
}

fn paper(c: &mut Canon, p: &PaperSheet) {
    let PaperSheet { id, preset, recipe_version, params, seed, surface } = p;
    c.id(*id);
    item_ref(c, preset);
    c.u32(*recipe_version);
    let PaperParams { age, edge_jaggedness, edge_wear, stains, foxing, folds: Folds { cols, rows }, burn, tint, grain } = params;
    for v in [age, edge_jaggedness, edge_wear, stains, foxing] {
        c.f64(*v);
    }
    c.u8(*cols);
    c.u8(*rows);
    for v in [burn, tint, grain] {
        c.f64(*v);
    }
    c.seed(*seed);
    // Where a sheet could name a frame, and after its surface a wear: none did.
    c.u8(0);
    c.option(surface.as_ref(), |c, s| {
        let RollSurface { turns, looseness, taper, skew, waviness, edges: RollEdges { top, bottom, left, right }, corner_curl, end_flare, seed, whole_map } = s;
        for v in [turns, looseness, taper, skew, waviness] {
            c.f64(*v);
        }
        for e in [top, bottom, left, right] {
            c.bool(*e);
        }
        c.f64(*corner_curl);
        for v in end_flare {
            c.f64(*v);
        }
        c.seed(*seed);
        // D330: additive, so a sheet whose map runs into its rolls keeps its hash: what follows is 0 or 1.
        if *whole_map {
            c.u8(2);
        }
    });
    c.u8(0);
}

// ---- brush-model types ------------------------------------------------------------------------

fn painted(c: &mut Canon, p: &Painted) {
    let Painted { base, entries, outline: o } = p;
    c.option(base.as_ref(), |c, b| {
        let Base { outline: o, runs } = b;
        outline(c, o);
        c.list(runs.iter(), base_run);
    });
    c.list(entries.iter(), entry);
    outline(c, o);
}

fn base_run(c: &mut Canon, r: &BaseRun) {
    let BaseRunContent { id, brush, seed, overrides: o, channels, settled } = &**r;
    c.id(*id);
    brush_ref(c, brush);
    c.seed(*seed);
    // A run settling made (P1b-O6), additively: the byte 2, which no `Option` (the overrides'
    // first field) begins with, then what its edge needs and its spans may name. One with shore
    // tips (R5 CO2a) takes the byte 3 instead, and its tip table after them: a run without tips
    // keeps its encoding.
    if let Some(SettledRun { draw_scale, segments, tips }) = settled {
        c.u8(if tips.is_some() { 3 } else { 2 });
        c.option(draw_scale.as_ref(), |c, d| c.f64(*d));
        c.u64(*segments);
        if let Some(t) = tips {
            tip_table(c, t);
        }
    }
    overrides(c, o);
    c.list(channels.iter(), |c, ch| {
        let Channel { output, samples } = ch;
        c.u8(match output {
            RunOutput::Size => 0,
            RunOutput::Load => 1,
            RunOutput::NibAngle => 2,
            RunOutput::Roughness => 3,
            RunOutput::Softness => 4,
            RunOutput::Scatter => 5,
        });
        c.list(samples.iter(), |c, [s, v]| {
            c.f64(*s);
            c.f64(*v);
        });
    });
}

fn entry(c: &mut Canon, e: &Entry) {
    match &**e {
        EntryContent::Ribbon(r) => {
            c.u8(0);
            ribbon(c, r);
        }
        EntryContent::Polygon(p) => {
            // A polygon fill with shore tips (R5 CO2a) takes the tag 2 and its tip table after its
            // fields: one without tips keeps its encoding.
            let PolygonEntry { id, brush, seed, mode: m, body, tips } = p;
            c.u8(if tips.is_some() { 2 } else { 1 });
            c.id(*id);
            brush_ref(c, brush);
            c.seed(*seed);
            mode(c, *m);
            region(c, body);
            if let Some(t) = tips {
                tip_table(c, t);
            }
        }
    }
}

/// A tip table as its counted stream ([`Tips::counted_stream`], the one its content key reads).
fn tip_table(c: &mut Canon, t: &Tips) {
    t.counted_stream(|b| c.bytes(b));
}

fn ribbon(c: &mut Canon, r: &Ribbon) {
    let Ribbon { id, brush, seed, hand_version, mode: m, draw_scale, lattice_pitch, device, parts, overrides: o } = r;
    c.id(*id);
    brush_ref(c, brush);
    c.seed(*seed);
    c.u32(*hand_version);
    mode(c, *m);
    c.f64(*draw_scale);
    c.u32(*lattice_pitch);
    c.u8(match device {
        Device::Pen => 0,
        Device::Mouse => 1,
        Device::Touch => 2,
        Device::Synthetic => 3,
    });
    c.list(parts.iter(), |c, p| {
        let Part { knots } = p;
        c.list(knots.iter(), knot);
    });
    overrides(c, o);
}

fn knot(c: &mut Canon, k: &Knot) {
    let Knot { x, y, u, dt_ms, pressure, tilt_x, tilt_y, twist, speed } = k;
    c.i64(*x);
    c.i64(*y);
    c.i64(*u);
    c.u32(*dt_ms);
    c.u16(*pressure);
    c.i16(*tilt_x);
    c.i16(*tilt_y);
    c.u16(*twist);
    c.u32(*speed);
}

fn mode(c: &mut Canon, m: Mode) {
    c.u8(match m {
        Mode::Add => 0,
        Mode::Remove => 1,
    });
}

fn brush_ref(c: &mut Canon, b: &BrushRef) {
    let BrushRef { id, version } = b;
    c.text(id.as_str());
    c.u32(*version);
}

fn overrides(c: &mut Canon, o: &Overrides) {
    let Overrides { size_scale, roughness, softness, pressure, moved } = o;
    // Only when moved (R5 CO2b), under the byte 4: no `Option` begins with it, nor does what a
    // settled run puts before its overrides (2 or 3).
    if *moved != [0; 2] {
        c.u8(4);
        c.point(GridPoint::new(moved[0], moved[1]));
    }
    for v in [size_scale, roughness, softness] {
        c.option(v.as_ref(), |c, v| c.f64(*v));
    }
    c.option(pressure.as_ref(), |c, curve: &Curve| {
        c.list(curve.points.iter(), |c, [x, y]| {
            c.f64(*x);
            c.f64(*y);
        });
    });
}

fn ring(c: &mut Canon, r: &Ring) {
    c.list(r.points().iter(), |c, p| c.point(*p));
}

fn region(c: &mut Canon, m: &MultiPolygon) {
    c.list(m.polygons().iter(), |c, p| {
        ring(c, p.outer());
        c.list(p.holes().iter(), ring);
    });
}

fn outline(c: &mut Canon, o: &Outline) {
    // As `region` would hash `o.to_region()`, read from the chunks without a copy.
    let view = |c: &mut Canon, r: OutlineRing<'_>| {
        c.len(r.len());
        r.points().for_each(|p| c.point(p));
    };
    c.len(o.polygons().len());
    for p in o.polygons() {
        view(c, p.outer());
        c.len(p.holes().len());
        p.holes().for_each(|h| view(c, h));
    }
    c.len(o.ring_count());
    for r in o.rings() {
        c.len(r.span_count());
        for s in r.spans() {
            let OwnerSpan { from, interval } = s;
            c.point(*from);
            let OwnerInterval { owner, segment, t } = interval;
            match owner {
                Owner::Entry(id) => {
                    c.u8(0);
                    c.id(*id);
                }
                Owner::BaseRun(id) => {
                    c.u8(1);
                    c.id(*id);
                }
            }
            c.u32(*segment);
            c.f64(t[0]);
            c.f64(t[1]);
        }
    }
}
