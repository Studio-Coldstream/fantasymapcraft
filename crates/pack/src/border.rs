//! Borders of title boxes (`borders/<id>.toml`, docs/pack-format.md §5.5): a corner, pieces repeated along the edges and an ornament in the
//! middle of one, in parts of the title's size, drawn in the title's own ink and panel. `derive` puts them round a box of any size.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::{bounded, count, name, stored_struct};
use crate::symbol::{RawFill, RawLine, drawing_as_raw, drawing_from_raw};
use crate::{Geometry, ItemId, PackError};

/// The longest side of a piece, in 1,024ths of the title's size.
pub const MAX_BORDER_SIZE: i64 = 8192;
/// The shortest piece that is repeated: a long box asks for no more copies than this allows.
pub const MIN_BORDER_REPEAT: i64 = 256;
/// The most points of a border, all its pieces together.
pub const MAX_BORDER_POINTS: u64 = 4096;
/// The most parts of one piece.
pub const MAX_BORDER_PARTS: u64 = 32;

/// What a part is painted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BorderPaint {
    /// The ink of the title's text style.
    Ink,
    /// The box's own colour.
    Panel,
    /// That ink, thin over what lies under it.
    Shade,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BorderPart {
    pub paint: BorderPaint,
    pub geometry: Geometry,
}

/// One piece: its box, wide and high, and its parts in the order they are drawn, every point in the box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BorderPiece {
    size: [i64; 2],
    parts: Vec<BorderPart>,
}

impl BorderPiece {
    pub fn size(&self) -> [i64; 2] {
        self.size
    }
    pub fn parts(&self) -> &[BorderPart] {
        &self.parts
    }
    pub fn heap_bytes(&self) -> u64 {
        let buffers = self.parts.capacity() as u64 * size_of::<BorderPart>() as u64;
        self.parts.iter().fold(buffers, |n, p| n.saturating_add(p.geometry.heap_bytes().unwrap_or(u64::MAX)))
    }
    pub fn points(&self) -> u64 {
        self.parts.iter().map(|p| p.geometry.points().count() as u64).sum()
    }
}

/// A part as written, with exactly one of `fill` and `line`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBorderPart {
    role: BorderPaint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fill: Option<RawFill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line: Option<RawLine>,
}

fn parts<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RawBorderPart>, D::Error> {
    bounded(d, "border parts", MAX_BORDER_PARTS)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPiece {
    size: [i64; 2],
    #[serde(deserialize_with = "parts")]
    parts: Vec<RawBorderPart>,
}

impl<'de> Deserialize<'de> for BorderPiece {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = RawPiece::deserialize(d)?;
        let build = || -> Result<Self, PackError> {
            if raw.size.iter().any(|s| !(1..=MAX_BORDER_SIZE).contains(s)) {
                return Err(PackError::OutOfRange { field: "border piece size" });
            }
            count("border parts", raw.parts.len(), 1, MAX_BORDER_PARTS)?;
            let size = raw.size;
            let made = |(i, part): (usize, RawBorderPart)| {
                let geometry = drawing_from_raw(part.fill.as_ref(), part.line.as_ref(), size);
                let geometry = geometry.map_err(|fault| PackError::BorderPart { part: i as u64 + 1, size, fault })?;
                Ok(BorderPart { paint: part.role, geometry })
            };
            let parts = raw.parts.into_iter().enumerate().map(made).collect::<Result<Vec<_>, PackError>>()?;
            let piece = Self { size: raw.size, parts };
            if piece.points() > MAX_BORDER_POINTS {
                return Err(PackError::TooMany { field: "border points", max: MAX_BORDER_POINTS });
            }
            Ok(piece)
        };
        build().map_err(serde::de::Error::custom)
    }
}

impl Serialize for BorderPiece {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let part = |p: &BorderPart| {
            let (fill, line) = drawing_as_raw(&p.geometry);
            RawBorderPart { role: p.paint, fill, line }
        };
        RawPiece { size: self.size, parts: self.parts.iter().map(part).collect() }.serialize(s)
    }
}

fn uncut(cut: &i64) -> bool {
    *cut == 0
}

stored_struct! {
    /// The border of a title box, however long its text (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Border via RawBorder = "RawBorder", checked |b| b.validate();
    {
        pub id: ItemId,
        pub name: String,
        /// The upper left corner; the others are it mirrored.
        pub corner: BorderPiece,
        /// Repeated along the top edge, from corner to corner.
        pub top: BorderPiece,
        /// Repeated down the left edge, and mirrored on the right one.
        pub side: BorderPiece,
        /// Repeated along the bottom edge, drawn as for the top one and mirrored; `top` where left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bottom: Option<BorderPiece>,
        /// Once, in the middle of the top edge or, with `middle_bottom`, mirrored on the bottom one, over what is repeated there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub middle: Option<BorderPiece>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub middle_bottom: bool,
        /// How much of each corner of the box itself is cut off, straight across.
        #[serde(default, skip_serializing_if = "uncut")]
        pub cut: i64,
    }
}

impl Border {
    pub fn pieces(&self) -> impl Iterator<Item = &BorderPiece> {
        [&self.corner, &self.top, &self.side].into_iter().chain(self.bottom.iter()).chain(self.middle.iter())
    }
    pub fn heap_bytes(&self) -> u64 {
        self.pieces().fold(self.name.capacity() as u64, |n, p| n.saturating_add(p.heap_bytes()))
    }
    pub fn points(&self) -> u64 {
        self.pieces().map(BorderPiece::points).sum()
    }
    pub fn validate(&self) -> Result<(), PackError> {
        name("border name", &self.name)?;
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            return Err(PackError::Unreadable { field: "border name" });
        }
        if self.top.size[0] < MIN_BORDER_REPEAT || self.side.size[1] < MIN_BORDER_REPEAT || self.bottom.as_ref().is_some_and(|p| p.size[0] < MIN_BORDER_REPEAT)
        {
            return Err(PackError::OutOfRange { field: "border repeat" });
        }
        if !(0..=self.corner.size[0].min(self.corner.size[1])).contains(&self.cut) {
            return Err(PackError::OutOfRange { field: "border cut" });
        }
        if self.points() > MAX_BORDER_POINTS {
            return Err(PackError::TooMany { field: "border points", max: MAX_BORDER_POINTS });
        }
        Ok(())
    }
}

/// The border `id` of the pack `want`, and the pack that gives it: of `packs` that very one, else the newest version that may speak for it, and
/// of two contents of that the one with the greater hash, as a map's look is found (docs/map-format.md §4.4). `None` where that one has it not.
pub fn resolve_border<'a>(want: &crate::PackKey, id: &ItemId, packs: impl IntoIterator<Item = &'a crate::Pack>) -> Option<(&'a crate::Pack, &'a Border)> {
    let packs: Vec<_> = packs.into_iter().filter(|p| p.manifest().id == want.id).collect();
    let exact = packs.iter().find(|p| p.key() == *want);
    let newest = || packs.iter().filter(|p| p.may_speak_for(want.version)).max_by_key(|p| (p.manifest().version, p.content_hash()));
    let pack: &crate::Pack = exact.or_else(newest)?;
    pack.border(id).map(|border| (pack, border))
}
