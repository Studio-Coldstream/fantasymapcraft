//! What a symbol instance needs beside its symbol (architecture §5.1, R4 plan §4.1 R1a): the
//! paint of each colour role ([`RolePaints`]), pattern paints ([`Pattern`]), and the marked
//! placeholder drawn where a symbol is missing ([`Placeholder`]).
//!
//! **Paints are resolved before the list is built.** A symbol's parts carry a colour role, never a
//! colour (`pack::symbol`); the look's palettes say what each role is painted with. The builder
//! resolves that once per look ([`RolePaints::from_palettes`]) and every instance carries the
//! result behind an `Arc`, so `derive` stays a pure function of its inputs and the back ends draw
//! without knowing packs or looks. A role with no paint draws nothing (R4 plan E5).
//!
//! **Patterns** are tiles of filled marks over an optional ground, repeated from the origin of the
//! space they are used in: map quanta for a path, the symbol's box for an instance's part (so a
//! pattern turns and scales with its instance, as SVG's `userSpaceOnUse` does inside a
//! `<symbol>`). Packs name patterns by id only until the pack format defines them (FL1); whoever
//! defines them adds them to the list's [`crate::Defs`]. Until then a role a palette paints with a
//! pattern is drawn in its print grey ([`pattern_grey`]), reported, so a print look reads without
//! colour (05-themes §4.1); but a symbol's shaded parts painted with `stipple` are drawn as dots,
//! ordinary parts in a solid colour ([`crate::stipple`]).
//!
//! **Placeholders** stand for a symbol a pack cannot find or refuses (R5 plan §3.5): a box with a
//! frame and a cross in fixed colours that no look uses, so it is never taken for art, drawn at
//! the instance's place and size. The list reports every one it draws
//! ([`crate::DisplayList::placeholders`]), never silently (AGENTS.md rule 15).

use std::sync::Arc;

use fantasymapcraft_base::{Arg, Explain, Message, Quanta};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};
use fantasymapcraft_pack::symbol::MAX_SIZE;
use fantasymapcraft_pack::{Colour, Geometry, ItemId, Mode, PackError, Palette, Role, Symbol, palette_for};

use crate::DeriveError;
use crate::list::{Paint, PatternRef};

/// The widest a symbol's line parts may be drawn, in quanta of the symbol's box.
pub const MAX_LINE_WIDTH: i64 = MAX_SIZE;
/// The most marks a pattern's tile may have.
pub const MAX_PATTERN_MARKS: u64 = 64;
/// The most points a pattern's tile may have over all its marks.
pub const MAX_PATTERN_POINTS: u64 = 1 << 12;
/// The longest reference a placeholder reports, in bytes.
pub const MAX_REFERENCE: usize = 256;

/// The paint of each colour role an instance's symbol may use, and the width its line parts are
/// drawn at (in quanta of the symbol's box, so it scales with the instance). Roles of one mode,
/// each at most once; a role without a paint draws nothing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RolePaints {
    mode: Mode,
    /// Sorted by role, each once.
    paints: Vec<(Role, Paint)>,
    line_width: Quanta,
}

impl RolePaints {
    /// The paints of `paints` for `mode`'s symbols, lines `line_width` quanta wide. Refused when a
    /// role is not one of `mode`'s (by name), a role is given twice, or the width is not 1 to
    /// [`MAX_LINE_WIDTH`].
    pub fn new(mode: Mode, paints: impl IntoIterator<Item = (Role, Paint)>, line_width: Quanta) -> Result<RolePaints, DeriveError> {
        if !(1..=MAX_LINE_WIDTH).contains(&line_width.0) {
            return Err(DeriveError::OutOfRange { field: "instance.line_width" });
        }
        let mut sorted: Vec<(Role, Paint)> = Vec::new();
        for (role, paint) in paints {
            if !role.is_of(mode) {
                return Err(DeriveError::Look(PackError::RoleNotInMode { role: role.as_str(), mode: mode.id() }));
            }
            match sorted.binary_search_by_key(&role, |&(r, _)| r) {
                Ok(_) => return Err(DeriveError::OutOfRange { field: "instance.paints" }),
                Err(at) => sorted.insert(at, (role, paint)),
            }
        }
        Ok(RolePaints { mode, paints: sorted, line_width })
    }

    /// `mode`'s roles painted as a look's palettes paint them (05-themes §1.6, `pack::palette_for`):
    /// from `colours` where it paints the role, else from `symbols`. A colour paints as itself; a
    /// pattern id as `pattern` defines it, and one `pattern` does not define in the role's print
    /// grey ([`pattern_grey`]). Also returns the roles whose pattern is not drawn, for the caller
    /// to report. Refused when a palette is of another mode, or breaks `pack`'s palette rules
    /// (`Palette::validate`: an alpha on a role drawn opaque, say), however it was made.
    pub fn from_palettes(
        mode: Mode,
        colours: Option<&Palette>,
        symbols: Option<&Palette>,
        line_width: Quanta,
        mut pattern: impl FnMut(&ItemId) -> Option<PatternRef>,
    ) -> Result<(RolePaints, Vec<Role>), DeriveError> {
        if colours.into_iter().chain(symbols).any(|p| p.mode != mode) {
            return Err(DeriveError::OutOfRange { field: "palette.mode" });
        }
        // A palette's fields are public, so one may reach here unchecked: hold both to `pack`'s
        // rules (an alpha only on a translucent role among them) before painting with them.
        for palette in colours.into_iter().chain(symbols) {
            palette.validate().map_err(DeriveError::Look)?;
        }
        let mut paints = Vec::new();
        let mut greyed = Vec::new();
        for &role in mode.roles() {
            let Some((palette, _)) = palette_for(role, colours, symbols) else { continue };
            match palette.paint(role) {
                Some(fantasymapcraft_pack::Paint::Colour(c)) => paints.push((role, Paint::Solid(*c))),
                Some(fantasymapcraft_pack::Paint::Pattern(id)) => match pattern(id) {
                    Some(r) => paints.push((role, Paint::Pattern(r))),
                    None => {
                        paints.extend(pattern_grey(palette, role).map(|grey| (role, Paint::Solid(grey))));
                        greyed.push(role);
                    }
                },
                None => {}
            }
        }
        Ok((RolePaints::new(mode, paints, line_width)?, greyed))
    }

    /// These paints with each of `colours`' roles painted in its colour instead (an object's own
    /// colours, R4 K1's `StyleOverrides`, SC5): every other role, and the line width, unchanged.
    /// Refused as [`RolePaints::new`] refuses (a role not of the mode).
    pub fn with_colours(&self, colours: &[(Role, Colour)]) -> Result<RolePaints, DeriveError> {
        let kept = self.paints.iter().filter(|(role, _)| !colours.iter().any(|(r, _)| r == role)).copied();
        let mut own: Vec<(Role, Colour)> = colours.to_vec();
        own.sort_by_key(|&(r, _)| r);
        own.dedup_by_key(|&mut (r, _)| r);
        RolePaints::new(self.mode, kept.chain(own.into_iter().map(|(r, c)| (r, Paint::Solid(c)))), self.line_width)
    }

    /// These paints but for `role`, which is painted with nothing: the parts in it are not drawn.
    pub fn without(&self, role: Role) -> RolePaints {
        RolePaints { mode: self.mode, paints: self.paints.iter().filter(|(r, _)| *r != role).copied().collect(), line_width: self.line_width }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// What `role` is painted with; `None` draws nothing.
    pub fn paint(&self, role: Role) -> Option<Paint> {
        self.paints.binary_search_by_key(&role, |&(r, _)| r).ok().and_then(|i| self.paints.get(i)).map(|&(_, p)| p)
    }

    /// Whether nothing is painted: a drawing in them draws nothing.
    pub fn is_empty(&self) -> bool {
        self.paints.is_empty()
    }

    /// Every role painted, in role order.
    pub fn paints(&self) -> &[(Role, Paint)] {
        &self.paints
    }

    /// How wide line parts are drawn, in quanta of the symbol's box.
    pub fn line_width(&self) -> Quanta {
        self.line_width
    }

    /// The bytes this value owns on the heap (its paint list, by capacity).
    pub fn heap_bytes(&self) -> Option<u64> {
        u64::try_from(self.paints.capacity()).ok()?.checked_mul(u64::try_from(size_of::<(Role, Paint)>()).ok()?)
    }
}

/// What a role `palette` paints with a pattern is drawn in where the pattern is not (FL1):
/// its print grey (`pack::Palette::print`) as an opaque solid colour, so a print look reads
/// without colour (05-themes §4.1). `None` when the palette gives the role no print grey (a
/// validated palette gives every role it paints one).
pub fn pattern_grey(palette: &Palette, role: Role) -> Option<Colour> {
    palette.print(role).map(|p| Colour([p.grey, p.grey, p.grey, 0xff]))
}

/// A pattern paint (see the [module](self) docs): marks in a tile `tile.x × tile.y` quanta,
/// repeated from the origin, over `ground` when there is one, and the id a palette names it by
/// (if any), which back ends use only to name it to the user.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pattern {
    tile: GridPoint,
    ground: Option<Colour>,
    marks: Vec<(Arc<MultiPolygon>, Colour)>,
    id: Option<ItemId>,
}

impl Pattern {
    /// Refused when a tile side is not 1 to `pack`'s largest symbol side, there are no marks or
    /// more than [`MAX_PATTERN_MARKS`], a mark is empty or leaves the tile, or the marks have
    /// more than [`MAX_PATTERN_POINTS`] points.
    pub fn new(tile: GridPoint, ground: Option<Colour>, marks: Vec<(Arc<MultiPolygon>, Colour)>) -> Result<Pattern, DeriveError> {
        if !((1..=MAX_SIZE).contains(&tile.x) && (1..=MAX_SIZE).contains(&tile.y)) {
            return Err(DeriveError::OutOfRange { field: "pattern.tile" });
        }
        let n = u64::try_from(marks.len()).unwrap_or(u64::MAX);
        if n == 0 || n > MAX_PATTERN_MARKS {
            return Err(DeriveError::OutOfRange { field: "pattern.marks" });
        }
        let mut points: u64 = 0;
        for (mark, _) in &marks {
            let Some(b) = mark.bounds() else { return Err(DeriveError::OutOfRange { field: "pattern.marks" }) };
            if b.min().x < 0 || b.min().y < 0 || b.max().x > tile.x || b.max().y > tile.y {
                return Err(DeriveError::OutOfRange { field: "pattern.marks" });
            }
            for ring in mark.rings() {
                points = points.saturating_add(u64::try_from(ring.points().len()).unwrap_or(u64::MAX));
            }
        }
        if points > MAX_PATTERN_POINTS {
            return Err(DeriveError::TooMany { field: "pattern points", max: MAX_PATTERN_POINTS });
        }
        Ok(Pattern { tile, ground, marks, id: None })
    }

    /// This pattern under the id a palette names it by (`pack::Paint::Pattern`), so a back end
    /// that draws it differently, or refuses it, can say which one it is.
    pub fn named(self, id: ItemId) -> Pattern {
        Pattern { id: Some(id), ..self }
    }

    /// The id it was [named](Pattern::named) by, if any.
    pub fn id(&self) -> Option<&ItemId> {
        self.id.as_ref()
    }

    /// The tile's far corner; its near corner is the origin.
    pub fn tile(&self) -> GridPoint {
        self.tile
    }

    pub fn ground(&self) -> Option<Colour> {
        self.ground
    }

    /// The marks in the tile, in drawing order, each with its colour.
    pub fn marks(&self) -> &[(Arc<MultiPolygon>, Colour)] {
        &self.marks
    }

    /// The points of all marks (at most [`MAX_PATTERN_POINTS`]).
    pub fn points(&self) -> u64 {
        self.marks.iter().flat_map(|(m, _)| m.rings()).map(|r| u64::try_from(r.points().len()).unwrap_or(u64::MAX)).fold(0, u64::saturating_add)
    }

    /// The bytes this pattern owns on the heap: its mark list, every mark's region (each counted
    /// whole, shared or not) and its id. `None` past `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        let mut total = u64::try_from(self.marks.capacity()).ok()?.checked_mul(u64::try_from(size_of::<(Arc<MultiPolygon>, Colour)>()).ok()?)?;
        total = total.checked_add(self.id.as_ref().map_or(0, ItemId::heap_bytes))?;
        for (mark, _) in &self.marks {
            total = total.checked_add(u64::try_from(2 * size_of::<usize>() + size_of::<MultiPolygon>()).ok()?)?.checked_add(mark.heap_bytes()?)?;
        }
        Some(total)
    }
}

/// Why a placeholder stands in for a symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Missing {
    /// No loaded pack has it.
    NotFound,
    /// The version of its pack it was picked from is not loaded, and another that is does not record
    /// that the drawing is the same.
    OtherVersion,
    /// The version of its pack it was picked from is not loaded, and two others that claim to have the
    /// same drawing differ.
    Conflict,
    /// Its pack refused it (or the reference itself).
    Refused,
    /// It is for another kind of map.
    OtherMode,
    /// The pack it is from is not here, nor a version that may speak for it; or it is a slot that no pack asked before such a
    /// one has (`build/looks.rs`).
    NoPack,
    /// One of the symbols missing past the list's own placeholders (`MAX_PLACEHOLDERS`): they share
    /// this one, whatever they were.
    Others,
}

/// The magenta of a placeholder's frame and cross: no look paints with it.
pub const PLACEHOLDER_INK: Colour = Colour([0xd0, 0x10, 0x90, 0xff]);
/// The pale ground a placeholder's frame stands on, so it shows on any map.
pub const PLACEHOLDER_GROUND: Colour = Colour([0xff, 0xff, 0xff, 0xd0]);

/// The marked stand-in for a missing symbol (see the [module](self) docs): a box `size` quanta
/// across and down, in place of the symbol's box, and what it stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Placeholder {
    size: GridPoint,
    reference: String,
    missing: Missing,
}

/// One filled piece of a placeholder: closed rings of points in its box (filled by the non-zero
/// rule) and their colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceholderPiece {
    pub rings: Vec<Vec<GridPoint>>,
    pub colour: Colour,
}

impl Placeholder {
    /// A placeholder `size` quanta across and down (each 1 to `pack`'s largest symbol side) for
    /// `reference` (what was asked for, as the user would recognise it: at most
    /// [`MAX_REFERENCE`] bytes).
    pub fn new(size: GridPoint, reference: impl Into<String>, missing: Missing) -> Result<Placeholder, DeriveError> {
        if !((1..=MAX_SIZE).contains(&size.x) && (1..=MAX_SIZE).contains(&size.y)) {
            return Err(DeriveError::OutOfRange { field: "placeholder.size" });
        }
        let reference = reference.into();
        if reference.len() > MAX_REFERENCE {
            return Err(DeriveError::OutOfRange { field: "placeholder.reference" });
        }
        Ok(Placeholder { size, reference, missing })
    }

    pub fn size(&self) -> GridPoint {
        self.size
    }

    pub fn reference(&self) -> &str {
        &self.reference
    }

    pub fn missing(&self) -> Missing {
        self.missing
    }

    /// What is drawn, in drawing order: the pale ground over the whole box, then a frame and a
    /// cross from corner to corner in [`PLACEHOLDER_INK`], about a twelfth of the shorter side
    /// thick. Every point is in the box. The same for every back end.
    pub fn pieces(&self) -> Vec<PlaceholderPiece> {
        let (w, h) = (self.size.x, self.size.y);
        let t = (w.min(h) / 12).max(1);
        let p = GridPoint::new;
        let outer = vec![p(0, 0), p(w, 0), p(w, h), p(0, h)];
        let mut frame = vec![outer.clone()];
        if 2 * t < w.min(h) {
            // Wound the other way: a hole under the non-zero rule.
            frame.push(vec![p(t, t), p(t, h - t), p(w - t, h - t), p(w - t, t)]);
        }
        // Two bars, `t` wide along x, wound like the outer ring so they unite with it.
        let down = vec![p(0, 0), p(t, 0), p(w, h), p(w - t, h)];
        let up = vec![p(w - t, 0), p(w, 0), p(t, h), p(0, h)];
        let up = if twice_area(&up).signum() == twice_area(&outer).signum() { up } else { up.into_iter().rev().collect() };
        let down = if twice_area(&down).signum() == twice_area(&outer).signum() { down } else { down.into_iter().rev().collect() };
        vec![
            PlaceholderPiece { rings: vec![outer], colour: PLACEHOLDER_GROUND },
            PlaceholderPiece { rings: frame, colour: PLACEHOLDER_INK },
            PlaceholderPiece { rings: vec![down, up], colour: PLACEHOLDER_INK },
        ]
    }

    fn heap_bytes(&self) -> u64 {
        u64::try_from(self.reference.capacity()).unwrap_or(u64::MAX)
    }
}

fn twice_area(points: &[GridPoint]) -> i128 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)
        })
        .sum()
}

/// A symbol of a list's [`crate::Defs`]: a pack's art, or a placeholder for a missing one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SymbolDef {
    Art(Arc<Symbol>),
    Placeholder(Placeholder),
}

impl SymbolDef {
    /// The box's far corner; its near corner is the origin.
    pub fn size(&self) -> GridPoint {
        match self {
            SymbolDef::Art(s) => s.size(),
            SymbolDef::Placeholder(p) => p.size,
        }
    }

    /// The points of its geometry, each ring or line counting at least one: what drawing an
    /// instance of it walks.
    pub fn points(&self) -> u64 {
        let n = |len: usize| u64::try_from(len.max(1)).unwrap_or(u64::MAX);
        match self {
            SymbolDef::Art(art) => art
                .parts()
                .iter()
                .map(|part| match &part.geometry {
                    Geometry::Fill(region) => region.rings().map(|r| n(r.points().len())).fold(0, u64::saturating_add),
                    Geometry::Line(line) => n(line.points().len()),
                })
                .fold(0, u64::saturating_add),
            SymbolDef::Placeholder(p) => p.pieces().iter().flat_map(|piece| &piece.rings).map(|r| n(r.len())).fold(0, u64::saturating_add),
        }
    }

    /// The bytes the definition keeps alive beside itself, `None` past `u64::MAX`.
    pub(crate) fn heap_bytes(&self) -> Option<u64> {
        match self {
            SymbolDef::Art(s) => u64::try_from(2 * size_of::<usize>() + size_of::<Symbol>()).ok()?.checked_add(s.heap_bytes()?),
            SymbolDef::Placeholder(p) => Some(p.heap_bytes()),
        }
    }
}

/// A placeholder a list draws, and how many times: what the list reports (rule 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceholderUse<'a> {
    pub placeholder: &'a Placeholder,
    pub uses: u64,
}

impl Explain for PlaceholderUse<'_> {
    fn message(&self) -> Message {
        placeholder_message(&self.placeholder.reference, self.placeholder.missing, self.uses)
    }
}

/// What a list says of the placeholder for `reference`, drawn `uses` times: the same words for the
/// list's report and the builder's notice.
pub(crate) fn placeholder_message(reference: &str, missing: Missing, uses: u64) -> Message {
    let (one, other) = match missing {
        Missing::NotFound => (
            "The symbol {reference} was not found, so a marked placeholder is drawn in its place.",
            "The symbol {reference} was not found, so marked placeholders are drawn in its {n} places.",
        ),
        Missing::OtherVersion => (
            "The symbol {reference} is not known to be the same drawing in the version that is loaded, so a marked placeholder is drawn in its place.",
            "The symbol {reference} is not known to be the same drawing in the version that is loaded, so marked placeholders are drawn in its {n} places.",
        ),
        Missing::Conflict => (
            "The loaded versions of its package disagree on how the symbol {reference} is drawn, so a marked placeholder is drawn in its place.",
            "The loaded versions of its package disagree on how the symbol {reference} is drawn, so marked placeholders are drawn in its {n} places.",
        ),
        Missing::Refused => (
            "The symbol {reference} could not be read from its package, so a marked placeholder is drawn in its place.",
            "The symbol {reference} could not be read from its package, so marked placeholders are drawn in its {n} places.",
        ),
        Missing::OtherMode => (
            "The symbol {reference} is for another kind of map, so a marked placeholder is drawn in its place.",
            "The symbol {reference} is for another kind of map, so marked placeholders are drawn in its {n} places.",
        ),
        Missing::NoPack => (
            "The symbol {reference} is missing, for that package is not here, so a marked placeholder is drawn in its place.",
            "The symbol {reference} is missing, for that package is not here, so marked placeholders are drawn in its {n} places.",
        ),
        Missing::Others => (
            "Another symbol is missing too, so a marked placeholder is drawn in its place.",
            "{n} more symbols are missing too, so marked placeholders are drawn in their places.",
        ),
    };
    Message::plural(one, other, uses).with("reference", Arg::Literal(reference.to_owned()))
}
