//! The display list (architecture §5.1): what every back end draws, built once from a view's
//! stored and derived geometry with colours resolved from the look.
//!
//! ```text
//! DisplayList { items, defs, view_id, lod }
//! Item = Path { geom, fill | stroke, paint } | Instance { symbol, xform, paints } | Glyphs { run }
//!      | Group { layer: CoreKind, object: Option<ObjectId>, consequence, opacity, clip: Option<ClipRef>, items }
//! ```
//!
//! Geometry is in quanta (1/1024 map unit, `y` down) on the stored grid, so it is canonical before
//! rasterisation (§4.3). Colours are sRGB with straight alpha, as the look writes them; back ends
//! blend premultiplied in sRGB (§5.4).
//!
//! A [`DisplayList`] is valid by construction ([`DisplayList::new`]): its groups nest at most
//! [`MAX_DEPTH`] deep, it has at most [`MAX_ITEMS`] items, and every clip and symbol it uses is in
//! its [`Defs`]. Back ends can rely on that.
//!
//! **Symbol instances** (R4-R1a): an [`Item::Instance`] draws a symbol of the [`Defs`] (a pack's
//! art, or a [`crate::Placeholder`] for a missing one) through an [`Xform`] from the symbol's box
//! to the map, each part in the paint its role has in the instance's [`RolePaints`] (none: not
//! drawn). The list checks an instance before any back end works on it: the transform's scale and
//! reach (at most [`MAX_INSTANCE_SCALE`] and [`MAX_INSTANCE_REACH`]), that the paints are for the
//! symbol's mode, and every pattern they use. It reports the placeholders it draws
//! ([`DisplayList::placeholders`]).
//!
//! **Glyphs** (R5-TE2): an [`Item::Glyphs`] is one label's glyph outlines ([`GlyphRun`]), on the
//! grid, filled in one colour; its halo is an ordinary filled path beneath it.
//!
//! **Status.** Builders emit paths, groups, instances for placed symbols (R5-SC3) and glyph runs
//! for labels (R5-TE2). Paints are flat colours and [`crate::Pattern`]s; gradients come with the
//! features that need them.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{ObjectId, Quanta, blake3};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_geom::MultiPolygon;
use fantasymapcraft_pack::{Colour, Symbol};

use crate::DeriveError;
use crate::symbols::{Pattern, Placeholder, PlaceholderUse, RolePaints, SymbolDef};

/// The deepest groups nest in a display list.
pub const MAX_DEPTH: u64 = 16;
/// The most items, counting those inside groups, a display list holds.
pub const MAX_ITEMS: u64 = 1 << 22;
/// The most clips a display list defines: every symbol whose foot melts into the ground has one or two of its own.
pub const MAX_CLIPS: u64 = 1 << 20;
/// The most symbols, and the most patterns, a display list defines.
pub const MAX_DEFS: u64 = 1 << 16;
/// The largest an instance's transform may scale: no entry of its linear part past this.
pub const MAX_INSTANCE_SCALE: f64 = 1024.0;
/// The farthest an instance's transform may move its symbol, in quanta from the origin on each
/// axis (2⁴⁰, past any map's extent; coordinates stay exact in `f64`).
pub const MAX_INSTANCE_REACH: f64 = 1_099_511_627_776.0;
/// The coarsest level of detail.
pub const MAX_LOD_LEVEL: u8 = 15;

/// The speculative or committed view a list was built from (§2.6, §3.6); the engine issues these,
/// and results are tagged with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(pub u64);

/// A level of detail (HP-12 rule 4, 5): 0 is full detail, each level up coarser, to
/// [`MAX_LOD_LEVEL`]. Exports use the level of their resolution, never a screen cache's.
///
/// **P0c:** the builders have no simplification pyramid yet, so every level draws full detail
/// (correct, only slower on the canvas). The level is recorded in the list and its cache key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lod(u8);

impl Lod {
    pub const FULL: Lod = Lod(0);

    pub fn new(level: u8) -> Result<Lod, DeriveError> {
        if level <= MAX_LOD_LEVEL { Ok(Lod(level)) } else { Err(DeriveError::OutOfRange { field: "lod" }) }
    }

    pub fn level(self) -> u8 {
        self.0
    }
}

/// A group's opacity, 0 (invisible) to 1 (opaque).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Opacity(f64);

impl Opacity {
    pub const OPAQUE: Opacity = Opacity(1.0);

    pub fn new(value: f64) -> Result<Opacity, DeriveError> {
        if (0.0..=1.0).contains(&value) { Ok(Opacity(value)) } else { Err(DeriveError::OutOfRange { field: "opacity" }) }
    }

    pub fn get(self) -> f64 {
        self.0
    }
}

/// How a path is painted: its area, a line along its rings of `width` quanta (more than 0), or a hairline
/// along them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PathStyle {
    Fill,
    Stroke {
        width: Quanta,
    },
    /// Straight lines one pixel wide at any scale (one CSS pixel in a vector file), for rules such as the Battle
    /// grid. Each ring stands for one line, [`hairline`]: the top side of its bounding box when it is at least as
    /// wide as tall, else the left side; a line a quantum wide is kept as a ring that thin, so the list's geometry
    /// stays regions. Every back end draws that one line, so no zoom draws a ring's two long sides as two lines.
    /// In a raster it covers the pixel row or column just after the line, so one on a pixel edge is crisp.
    Hairline,
}

/// The line a [`PathStyle::Hairline`] ring within `bounds` stands for: its bounding box's top side when the box is
/// at least as wide as tall, else its left side; from the lesser end to the greater.
pub fn hairline(bounds: fantasymapcraft_geom::GridRect) -> [fantasymapcraft_geom::GridPoint; 2] {
    let (lo, hi) = (bounds.min(), bounds.max());
    if hi.x - lo.x >= hi.y - lo.y { [lo, fantasymapcraft_geom::GridPoint::new(hi.x, lo.y)] } else { [lo, fantasymapcraft_geom::GridPoint::new(lo.x, hi.y)] }
}

/// What a path, or a symbol's part, is painted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    Solid(Colour),
    /// A pattern of the list's [`Defs`], tiled from the origin of the space it is used in.
    Pattern(PatternRef),
}

/// A pattern of the list's [`Defs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PatternRef(u32);

impl PatternRef {
    /// Its index in [`Defs::patterns`].
    pub fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// A clip region of the list's [`Defs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClipRef(u32);

/// A symbol of the list's [`Defs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolRef(u32);

impl SymbolRef {
    /// Its index in [`Defs::symbols`].
    pub fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// An affine map `[a, b, c, d, e, f]` (`x' = a·x + c·y + e`, `y' = b·x + d·y + f`, in quanta),
/// every entry finite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xform([f64; 6]);

impl Xform {
    pub const IDENTITY: Xform = Xform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn new(m: [f64; 6]) -> Result<Xform, DeriveError> {
        if m.iter().all(|v| v.is_finite()) { Ok(Xform(m)) } else { Err(DeriveError::OutOfRange { field: "xform" }) }
    }

    pub fn get(self) -> [f64; 6] {
        self.0
    }

    /// Where `(x, y)` goes.
    pub fn apply(self, x: f64, y: f64) -> [f64; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }
}

/// A label's glyphs, laid out by `text` (R5-TE2): their outlines on the grid as one region,
/// filled by the non-zero rule in one colour. Back ends draw it as outlines (a raster fill, SVG
/// and PDF paths), never as live text, so a label looks the same everywhere and needs no font.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    ink: Arc<MultiPolygon>,
    colour: Colour,
}

impl GlyphRun {
    /// The run of `ink` in `colour`; refused when `ink` is empty (a label that draws nothing has
    /// no run).
    pub fn new(ink: Arc<MultiPolygon>, colour: Colour) -> Result<GlyphRun, DeriveError> {
        if ink.is_empty() { Err(DeriveError::OutOfRange { field: "glyphs" }) } else { Ok(GlyphRun { ink, colour }) }
    }

    /// Every glyph's outline, in quanta on the grid.
    pub fn ink(&self) -> &Arc<MultiPolygon> {
        &self.ink
    }

    pub fn colour(&self) -> Colour {
        self.colour
    }
}

/// One thing to draw, in z-order within its list (first is bottom).
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Path {
        geom: Arc<MultiPolygon>,
        style: PathStyle,
        paint: Paint,
    },
    /// A symbol of the [`Defs`] drawn through `xform`, from its box (quanta, `(0, 0)` to its
    /// size) to the map: placing its anchor is part of the transform. Each part is drawn in its
    /// role's paint in `paints`, and not at all if the role has none; a placeholder draws in its
    /// own colours.
    Instance {
        symbol: SymbolRef,
        xform: Xform,
        paints: Arc<RolePaints>,
    },
    Glyphs {
        run: GlyphRun,
    },
    /// Items drawn together: a core layer's content (`object: None`), one object's, or (with
    /// `consequence`) what is derived from one object's outline rather than drawn by its
    /// strokes, such as its water line: its consequence set (§5.3), which a canvas draws in a
    /// consequence run while the object is a pending target. `opacity` applies to the group as a
    /// whole, `clip` to everything in it: to each, or for a symbol's ground to all as one
    /// ([`Item::clips_as_one`]).
    Group {
        layer: CoreKind,
        object: Option<ObjectId>,
        /// The object's consequences, not the object itself; only with an `object`.
        consequence: bool,
        opacity: Opacity,
        clip: Option<ClipRef>,
        items: Vec<Item>,
    },
}

impl Item {
    /// Whether this is a symbol's ground as it melts into what it stands on: a clipped group of one object's symbols alone. A
    /// back end lays the clip on what they come to, not on each, or its edge would be painted once for each of them.
    pub fn clips_as_one(&self) -> bool {
        matches!(self, Item::Group { object: Some(_), clip: Some(_), items, .. } if items.iter().all(|i| matches!(i, Item::Instance { .. })))
    }
}

/// What items refer to: clip regions, symbols and patterns, each defined once (§5.2:
/// `<defs>`/`<use>`). A symbol or placeholder equal to one already defined is not defined again
/// ([`Defs::add_symbol`]), so however a list is made, many instances of one symbol share one
/// entry: one `<symbol>` in SVG, one line in [`DisplayList::placeholders`], and only distinct
/// symbols count towards [`MAX_DEFS`].
#[derive(Clone, Default, PartialEq)]
pub struct Defs {
    clips: Vec<Arc<MultiPolygon>>,
    symbols: Vec<SymbolDef>,
    patterns: Vec<Arc<Pattern>>,
    /// Each symbol definition by the digest of its content ([`digest`]), for the lookup only:
    /// never iterated, so nothing drawn depends on its order.
    symbol_ids: BTreeMap<[u8; 32], SymbolRef>,
}

/// The definitions, without the lookup (which follows from them).
impl std::fmt::Debug for Defs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Defs").field("clips", &self.clips).field("symbols", &self.symbols).field("patterns", &self.patterns).finish()
    }
}

/// A `std::hash::Hasher` over BLAKE3, so a definition's derived `Hash` gives a digest of its
/// content. The digest is only a lookup key within one process: a hit is confirmed by comparing
/// the definitions, so what is shared never rests on the digest alone.
struct Digest(blake3::Hasher);

impl std::hash::Hasher for Digest {
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    fn finish(&self) -> u64 {
        let [a, b, c, d, e, f, g, h, ..] = self.0.finalize();
        u64::from_le_bytes([a, b, c, d, e, f, g, h])
    }
}

/// The digest of a symbol definition's content: its kind, then the symbol or placeholder.
fn digest(def: &SymbolDef) -> [u8; 32] {
    use std::hash::Hash;
    let mut h = Digest(blake3::Hasher::new_derive_key(b"fantasymapcraft derive symbol definition v1"));
    match def {
        SymbolDef::Art(symbol) => {
            0u8.hash(&mut h);
            symbol.hash(&mut h);
        }
        SymbolDef::Placeholder(placeholder) => {
            1u8.hash(&mut h);
            placeholder.hash(&mut h);
        }
    }
    h.0.finalize()
}

fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

impl Defs {
    /// Defines a clip region; refused past [`MAX_CLIPS`].
    pub fn add_clip(&mut self, clip: Arc<MultiPolygon>) -> Result<ClipRef, DeriveError> {
        let n =
            u32::try_from(self.clips.len()).ok().filter(|&n| u64::from(n) < MAX_CLIPS).ok_or(DeriveError::TooMany { field: "defs.clips", max: MAX_CLIPS })?;
        self.clips.push(clip);
        Ok(ClipRef(n))
    }

    /// Defines a symbol, or gives the one already defined when an equal symbol is (equal
    /// content, whatever its allocation); refused past [`MAX_DEFS`] distinct symbols
    /// (placeholders included).
    pub fn add_symbol(&mut self, symbol: Arc<Symbol>) -> Result<SymbolRef, DeriveError> {
        self.add_symbol_def(SymbolDef::Art(symbol))
    }

    /// Defines a placeholder for a missing symbol, drawn and reported in its place, or gives the
    /// one already defined for an equal placeholder (the same size, reference and reason);
    /// refused past [`MAX_DEFS`] distinct symbols.
    pub fn add_placeholder(&mut self, placeholder: Placeholder) -> Result<SymbolRef, DeriveError> {
        self.add_symbol_def(SymbolDef::Placeholder(placeholder))
    }

    fn add_symbol_def(&mut self, def: SymbolDef) -> Result<SymbolRef, DeriveError> {
        let key = digest(&def);
        let known = self.symbol_ids.get(&key).copied();
        if let Some(r) = known
            && self.symbol(r) == Some(&def)
        {
            return Ok(r);
        }
        let n =
            u32::try_from(self.symbols.len()).ok().filter(|&n| u64::from(n) < MAX_DEFS).ok_or(DeriveError::TooMany { field: "defs.symbols", max: MAX_DEFS })?;
        self.symbols.push(def);
        // On a digest shared by unequal definitions (never seen with BLAKE3) the first keeps the
        // key and this one is only not shared.
        if known.is_none() {
            self.symbol_ids.insert(key, SymbolRef(n));
        }
        Ok(SymbolRef(n))
    }

    /// Defines a pattern; refused past [`MAX_DEFS`] patterns.
    pub fn add_pattern(&mut self, pattern: Arc<Pattern>) -> Result<PatternRef, DeriveError> {
        let n = u32::try_from(self.patterns.len())
            .ok()
            .filter(|&n| u64::from(n) < MAX_DEFS)
            .ok_or(DeriveError::TooMany { field: "defs.patterns", max: MAX_DEFS })?;
        self.patterns.push(pattern);
        Ok(PatternRef(n))
    }

    /// How many clips, symbols and patterns are defined.
    pub(crate) fn counts(&self) -> [usize; 3] {
        [self.clips.len(), self.symbols.len(), self.patterns.len()]
    }

    /// Forgets what was defined past the first `to` of each: nothing may refer to it.
    pub(crate) fn back_to(&mut self, to: [usize; 3]) {
        let [clips, symbols, patterns] = to;
        self.clips.truncate(clips);
        self.symbols.truncate(symbols);
        self.patterns.truncate(patterns);
        self.symbol_ids.retain(|_, r| usize::try_from(r.0).is_ok_and(|n| n < symbols));
    }

    /// What the clips, symbols and patterns past the first `from` of each keep alive beside their own slots.
    pub(crate) fn bytes_from(&self, [clips, symbols, patterns]: [usize; 3]) -> Option<u64> {
        let mut t = Tally::new();
        for clip in self.clips.iter().skip(clips) {
            t = t.add(region_bytes(clip)?);
        }
        for symbol in self.symbols.iter().skip(symbols) {
            t = t.add(symbol.heap_bytes()?);
        }
        for pattern in self.patterns.iter().skip(patterns) {
            t = t.add_n(1, ARC_HEADER + size_of::<Pattern>()).add(pattern.heap_bytes()?);
        }
        t.get()
    }

    pub fn clip(&self, r: ClipRef) -> Option<&Arc<MultiPolygon>> {
        self.clips.get(usize::try_from(r.0).ok()?)
    }

    pub fn symbol(&self, r: SymbolRef) -> Option<&SymbolDef> {
        self.symbols.get(usize::try_from(r.0).ok()?)
    }

    pub fn pattern(&self, r: PatternRef) -> Option<&Arc<Pattern>> {
        self.patterns.get(usize::try_from(r.0).ok()?)
    }

    pub fn clips(&self) -> &[Arc<MultiPolygon>] {
        &self.clips
    }

    pub fn symbols(&self) -> &[SymbolDef] {
        &self.symbols
    }

    pub fn patterns(&self) -> &[Arc<Pattern>] {
        &self.patterns
    }
}

/// A checked display list (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    items: Vec<Item>,
    defs: Defs,
    view_id: ViewId,
    lod: Lod,
    /// Each placeholder drawn and its uses, in definition order.
    placeholders: Vec<(SymbolRef, u64)>,
}

/// How wide a band of a fade is on a screen, at least, where it has more than [`FEW_BANDS`].
const BAND_PX: f64 = 2.5;
const FEW_BANDS: usize = 4;

/// The outline, width and colour of `item`, if it may be a band of a fade.
fn band(item: &Item) -> Option<(&Arc<MultiPolygon>, i64, Colour)> {
    match item {
        Item::Path { geom, style: PathStyle::Stroke { width }, paint: Paint::Solid(c) } if c.0[3] < 255 => Some((geom, width.0, *c)),
        _ => None,
    }
}

/// [`DisplayList::thin_fades`] of `items`.
fn thin_fades(items: &mut Vec<Item>, pixel: Quanta) {
    for item in items.iter_mut() {
        if let Item::Group { items, .. } = item {
            thin_fades(items, pixel);
        }
    }
    let of_one = |a: &Item, b: &Item| {
        let (Some((one, wide, a)), Some((other, narrow, b))) = (band(a), band(b)) else { return false };
        Arc::ptr_eq(one, other) && narrow < wide && a.0[..3] == b.0[..3]
    };
    if !items.windows(2).any(|w| matches!(w, [a, b] if of_one(a, b))) {
        return;
    }
    let mut out = Vec::with_capacity(items.len());
    for run in items.chunk_by(of_one) {
        let widths: Vec<i64> = run.iter().filter_map(|i| band(i).map(|(_, w, _)| w)).collect();
        let step = match widths.as_slice() {
            [first, .., last] => (first - last) as f64 / 2.0 / (widths.len() - 1) as f64 / pixel.0.max(1) as f64,
            _ => f64::INFINITY,
        };
        let together = ((BAND_PX / step).round() as usize).min(run.len() / FEW_BANDS).max(1);
        for bands in run.chunks(together) {
            let Some((geom, _, c)) = bands.first().and_then(band).filter(|_| bands.len() > 1) else {
                out.extend(bands.iter().cloned());
                continue;
            };
            let all = || bands.iter().filter_map(band);
            let width = all().map(|(_, w, _)| w).sum::<i64>() / i64::try_from(bands.len()).unwrap_or(1);
            let through: f64 = all().map(|(_, _, c)| 1.0 - f64::from(c.0[3]) / 255.0).product();
            let [r, g, b, _] = c.0;
            let paint = Paint::Solid(Colour([r, g, b, ((1.0 - through) * 255.0).round() as u8]));
            out.push(Item::Path { geom: Arc::clone(geom), style: PathStyle::Stroke { width: Quanta(width.max(1)) }, paint });
        }
    }
    *items = out;
}

impl DisplayList {
    /// The list of `items` over `defs`: refused if groups nest deeper than [`MAX_DEPTH`], if
    /// there are more than [`MAX_ITEMS`] items, if an item uses a clip or symbol `defs` does not
    /// define, if a path is empty, if a stroke is not wider than 0, if a consequence group
    /// names no object, if an instance's transform scales past [`MAX_INSTANCE_SCALE`] or moves
    /// past [`MAX_INSTANCE_REACH`], or if its paints are for another mode than its symbol's.
    /// Walks the items without recursion, stopping at the first fault.
    pub fn new(items: Vec<Item>, defs: Defs, view_id: ViewId, lod: Lod) -> Result<DisplayList, DeriveError> {
        match check(&items, &defs) {
            Ok(placeholders) => Ok(DisplayList { items, defs, view_id, lod, placeholders }),
            Err(e) => {
                // A refused tree may nest arbitrarily deep; dropping it the ordinary way would
                // recurse once per level.
                drain(items);
                Err(e)
            }
        }
    }

    /// The bytes the list keeps alive, as an upper bound of what we account: its item buffers,
    /// every path's region (the `Arc`'s counts, the value, and its buffers by capacity), every
    /// instance's paints, and its definitions (clips, symbols with their ids and geometry,
    /// placeholders and patterns, and the symbols' lookup at twice its entries, for its nodes'
    /// slack). Geometry and paints shared by several items are counted once per use, but a region
    /// that paths next to each other share once. Allocator
    /// headers and fragmentation are not counted. `None` past `u64::MAX`.
    pub fn retained_bytes(&self) -> Option<u64> {
        let t = Tally::new()
            .add_n(self.items.capacity(), size_of::<Item>())
            .add(items_bytes(&self.items)?)
            .add_n(self.defs.clips.capacity(), size_of::<Arc<MultiPolygon>>())
            .add_n(self.defs.symbols.capacity(), size_of::<SymbolDef>())
            .add_n(self.defs.patterns.capacity(), size_of::<Arc<Pattern>>())
            // A B-tree's nodes are often only about half full, so its heap is up to about twice
            // its entries: count two entries' room for each, to keep this an upper bound.
            .add_n(self.defs.symbol_ids.len(), 2 * size_of::<([u8; 32], SymbolRef)>())
            .add_n(self.placeholders.capacity(), size_of::<(SymbolRef, u64)>());
        t.add(self.defs.bytes_from([0; 3])?).get()
    }

    /// Each top-level group of a layer `fade` gives a factor for drawn at that fraction of its
    /// opacity, the others as they are: a host's view of the list, such as an editor stepping back
    /// the layers it is not working on (never the export's). The list stays valid.
    pub fn fade_layers(&mut self, fade: impl Fn(CoreKind) -> Option<Opacity>) {
        for item in &mut self.items {
            if let Item::Group { layer, opacity, .. } = item
                && let Some(f) = fade(*layer)
            {
                *opacity = Opacity(opacity.0 * f.0);
            }
        }
    }

    /// Every region the list draws or clips by, for a change that leaves each non-empty.
    pub(crate) fn regions_mut(&mut self) -> Vec<&mut Arc<MultiPolygon>> {
        let mut out: Vec<&mut Arc<MultiPolygon>> = self.defs.clips.iter_mut().collect();
        let mut stack: Vec<&mut [Item]> = vec![&mut self.items];
        while let Some(items) = stack.pop() {
            for item in items {
                match item {
                    Item::Path { geom, .. } => out.push(geom),
                    Item::Group { items, .. } => stack.push(items),
                    Item::Instance { .. } | Item::Glyphs { .. } => {}
                }
            }
        }
        out
    }

    /// The bands of a fade that a screen of `pixel` quanta a pixel shows narrower than [`BAND_PX`] drawn as fewer, for each is a pass over
    /// what is drawn: neighbours as one, as wide as they are on the average and as strong as they are together. A fade is a run of lines
    /// along one outline in one colour, each narrower than the last and none opaque. For screens only: an export draws them all.
    pub fn thin_fades(&mut self, pixel: Quanta) {
        thin_fades(&mut self.items, pixel);
    }

    /// Every placeholder the list draws, with how many instances draw it, in definition order:
    /// what a host reports to the user (AGENTS.md rule 15). Empty when every symbol was found.
    pub fn placeholders(&self) -> impl Iterator<Item = PlaceholderUse<'_>> {
        self.placeholders.iter().filter_map(|&(r, uses)| match self.defs.symbol(r) {
            Some(SymbolDef::Placeholder(placeholder)) => Some(PlaceholderUse { placeholder, uses }),
            _ => None,
        })
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn defs(&self) -> &Defs {
        &self.defs
    }

    pub fn view_id(&self) -> ViewId {
        self.view_id
    }

    pub fn lod(&self) -> Lod {
        self.lod
    }
}

/// What `items` keep alive beside their own slots.
pub(crate) fn items_bytes(items: &[Item]) -> Option<u64> {
    let mut t = Tally::new();
    let mut stack: Vec<&[Item]> = vec![items];
    while let Some(items) = stack.pop() {
        // Paths one after another along one region, a fade's bands, share it.
        let mut last: Option<&Arc<MultiPolygon>> = None;
        for item in items {
            match item {
                Item::Path { geom, .. } if last.is_some_and(|l| Arc::ptr_eq(l, geom)) => {}
                Item::Path { geom, .. } => {
                    t = t.add(region_bytes(geom)?);
                    last = Some(geom);
                }
                Item::Group { items, .. } => {
                    t = t.add_n(items.capacity(), size_of::<Item>());
                    stack.push(items);
                }
                Item::Instance { paints, .. } => t = t.add_n(1, ARC_HEADER + size_of::<RolePaints>()).add(paints.heap_bytes()?),
                Item::Glyphs { run } => t = t.add(region_bytes(run.ink())?),
            }
        }
    }
    t.get()
}

/// The reference counts of an `Arc`'s allocation.
const ARC_HEADER: usize = 2 * size_of::<usize>();

/// A byte count that stays checked: `None` once it passes `u64::MAX`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tally(Option<u64>);

impl Tally {
    pub(crate) fn new() -> Self {
        Tally(Some(0))
    }

    pub(crate) fn add(self, n: u64) -> Self {
        Tally(self.0.and_then(|t| t.checked_add(n)))
    }

    /// Adds `count` things of `each` bytes.
    pub(crate) fn add_n(self, count: usize, each: usize) -> Self {
        let n = u64::try_from(count).ok().zip(u64::try_from(each).ok()).and_then(|(c, e)| c.checked_mul(e));
        match n {
            Some(n) => self.add(n),
            None => Tally(None),
        }
    }

    pub(crate) fn get(self) -> Option<u64> {
        self.0
    }
}

/// An `Arc<MultiPolygon>`'s allocation and everything it owns.
pub(crate) fn region_bytes(region: &MultiPolygon) -> Option<u64> {
    Tally::new().add_n(1, ARC_HEADER + size_of::<MultiPolygon>()).add(region.heap_bytes()?).get()
}

/// Drops `items` without recursion, however deep its groups nest.
fn drain(items: Vec<Item>) {
    let mut stack: Vec<Vec<Item>> = vec![items];
    while let Some(mut level) = stack.pop() {
        for item in level.drain(..) {
            if let Item::Group { items, .. } = item {
                stack.push(items);
            }
        }
    }
}

/// The checks of [`DisplayList::new`], walking the tree without recursion and refusing a group
/// before descending into it; the placeholders drawn, with their uses.
fn check(items: &[Item], defs: &Defs) -> Result<Vec<(SymbolRef, u64)>, DeriveError> {
    let mut placeholders: std::collections::BTreeMap<SymbolRef, u64> = std::collections::BTreeMap::new();
    let pattern = |paint: &Paint| match paint {
        Paint::Solid(_) => Ok(()),
        Paint::Pattern(r) => defs.pattern(*r).map(|_| ()).ok_or(DeriveError::UnknownRef { what: "pattern" }),
    };
    let mut seen: u64 = 0;
    // Each level being walked; the outermost is the list itself.
    let mut stack: Vec<std::slice::Iter<'_, Item>> = vec![items.iter()];
    while let Some(level) = stack.last_mut() {
        let Some(item) = level.next() else {
            stack.pop();
            continue;
        };
        seen = seen.checked_add(1).filter(|&n| n <= MAX_ITEMS).ok_or(DeriveError::TooMany { field: "display list items", max: MAX_ITEMS })?;
        match item {
            Item::Path { geom, style, paint } => {
                pattern(paint)?;
                if geom.is_empty() {
                    return Err(DeriveError::OutOfRange { field: "path" });
                }
                if let PathStyle::Stroke { width } = style
                    && width.0 <= 0
                {
                    return Err(DeriveError::OutOfRange { field: "stroke.width" });
                }
            }
            Item::Instance { symbol, xform, paints } => {
                let def = defs.symbol(*symbol).ok_or(DeriveError::UnknownRef { what: "symbol" })?;
                let [a, b, c, d, e, f] = xform.get();
                if [a, b, c, d].iter().any(|v| v.abs() > MAX_INSTANCE_SCALE) {
                    return Err(DeriveError::OutOfRange { field: "instance.scale" });
                }
                if [e, f].iter().any(|v| v.abs() > MAX_INSTANCE_REACH) {
                    return Err(DeriveError::OutOfRange { field: "instance.position" });
                }
                for (_, paint) in paints.paints() {
                    pattern(paint)?;
                }
                match def {
                    SymbolDef::Art(art) if art.mode() != paints.mode() => return Err(DeriveError::OutOfRange { field: "instance.paints.mode" }),
                    SymbolDef::Art(_) => {}
                    SymbolDef::Placeholder(_) => *placeholders.entry(*symbol).or_insert(0) += 1,
                }
            }
            Item::Glyphs { .. } => {}
            Item::Group { object, consequence, clip, items, .. } => {
                if *consequence && object.is_none() {
                    return Err(DeriveError::OutOfRange { field: "group.consequence" });
                }
                if let Some(c) = clip {
                    defs.clip(*c).ok_or(DeriveError::UnknownRef { what: "clip" })?;
                }
                if len64(stack.len()) > MAX_DEPTH {
                    return Err(DeriveError::TooDeep { max: MAX_DEPTH });
                }
                stack.push(items.iter());
            }
        }
    }
    Ok(placeholders.into_iter().collect())
}
