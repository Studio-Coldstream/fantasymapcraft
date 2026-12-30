//! Palettes (`palettes/<id>.toml`): what each colour role of a mode is painted with, and how it
//! prints without colour (05-themes §1.1, §5.1).
//!
//! A palette is authored in Oklab by the pack pipeline (which checks contrast and colour-vision
//! separation there) and **stored in sRGB**: a role is painted with a [`Colour`] or a pattern id.
//! In a Battle palette a colour is opaque, but for the roles drawn translucent by design
//! ([`crate::TRANSLUCENT`]: the grid and cast shadows), which may take an alpha (D125). World and
//! City palettes may give any role one (`derive` judges a translucent halo on what shows through).
//! Its print mapping gives every role it paints a grey and, optionally, a pattern, so a map prints
//! in one action with nothing dropped. Pattern ids are names only until the pack format has
//! patterns (they are not resolved here).
//!
//! A palette may leave roles of its mode out: a look that takes its colours from one look and its
//! symbols from another paints such a role from the symbols look's palette ([`palette_for`],
//! 05-themes §1.6).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::{bounded_map, bounded_str, bounded_text, name, stored_struct};
use crate::manifest::MAX_ID;
use crate::{Colour, ItemId, Mode, PackError, Role};

/// The most roles a palette may paint (more than any mode's vocabulary has).
pub const MAX_PALETTE_ROLES: u64 = 64;

/// What a role is painted with: a colour, or a pattern named by id. Written `"#rrggbb"`,
/// `"#rrggbbaa"` or a pattern id (ids never start with `#`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    Colour(Colour),
    Pattern(ItemId),
}

impl Paint {
    pub fn parse(s: &str) -> Result<Paint, PackError> {
        if s.starts_with('#') { Colour::parse(s).map(Paint::Colour) } else { ItemId::new(s).map(Paint::Pattern) }
    }
}

impl fmt::Display for Paint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Paint::Colour(c) => c.fmt(f),
            Paint::Pattern(p) => p.fmt(f),
        }
    }
}

impl Serialize for Paint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Paint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Paint::parse(&bounded_text(d, "paint", MAX_ID)?).map_err(serde::de::Error::custom)
    }
}

/// How a role prints without colour: a grey level (0 black to 255 white) and, optionally, a
/// pattern drawn in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrintPaint {
    pub grey: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<ItemId>,
}

bounded_str!(max_name, "name", 256);

fn max_roles<'de, D: Deserializer<'de>, V: Deserialize<'de>>(d: D) -> Result<BTreeMap<Role, V>, D::Error> {
    bounded_map(d, "palette roles", MAX_PALETTE_ROLES)
}

stored_struct! {
    /// A palette (`palettes/<id>.toml`; see the [module](self) docs).
    #[doc = "Unstable: provisional schema (R4 S1), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Palette via RawPalette = "RawPalette", checked |p| p.validate();
    {
        pub id: ItemId,
        /// English name: the translation key. 1 to 64 characters.
        #[serde(deserialize_with = "max_name")]
        pub name: String,
        pub mode: Mode,
        /// Each role painted, at least one, every one of the mode's vocabulary.
        #[serde(deserialize_with = "max_roles")]
        pub roles: BTreeMap<Role, Paint>,
        /// The print mapping: exactly the roles of `roles`.
        #[serde(deserialize_with = "max_roles")]
        pub print: BTreeMap<Role, PrintPaint>,
    }
}

impl Palette {
    pub fn validate(&self) -> Result<(), PackError> {
        name("name", &self.name)?;
        crate::check::count("palette roles", self.roles.len(), 1, MAX_PALETTE_ROLES)?;
        for &role in self.roles.keys().chain(self.print.keys()) {
            role.check(self.mode)?;
        }
        if let Some(&role) = self.roles.keys().find(|r| !self.print.contains_key(r)).or_else(|| self.print.keys().find(|r| !self.roles.contains_key(r))) {
            return Err(PackError::PrintMapping { role: role.as_str() });
        }
        // In a Battle palette only a role drawn translucent by design takes an alpha
        // (`TRANSLUCENT`, D125). World and City palettes may carry one on any role: `derive`
        // judges a translucent halo on the ground it lets through.
        if let Some((&role, _)) =
            self.roles.iter().find(|(r, p)| self.mode == Mode::Battle && !r.is_translucent() && matches!(p, Paint::Colour(c) if c.0[3] != 255))
        {
            return Err(PackError::OpaqueRole { role: role.as_str() });
        }
        Ok(())
    }

    /// What `role` is painted with, if this palette paints it.
    pub fn paint(&self, role: Role) -> Option<&Paint> {
        self.roles.get(&role)
    }

    /// How `role` prints, if this palette paints it.
    pub fn print(&self, role: Role) -> Option<&PrintPaint> {
        self.print.get(&role)
    }
}

/// Which look's palette painted a role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintSource {
    /// The palette of the look the map takes its colours from.
    Colours,
    /// The palette of the look the map takes its symbols from: the colours look's palette does
    /// not paint the role (listed in the preview, 05-themes §1.6).
    Symbols,
}

/// The palette that paints `role` (05-themes §1.6): the colours look's palette when it paints the
/// role, otherwise the symbols look's. `None` when neither does: the part draws nothing (R4 E5),
/// never in a guessed colour.
pub fn palette_for<'a>(role: Role, colours: Option<&'a Palette>, symbols: Option<&'a Palette>) -> Option<(&'a Palette, PaintSource)> {
    let paints = |p: &&Palette| p.roles.contains_key(&role);
    colours.filter(paints).map(|p| (p, PaintSource::Colours)).or_else(|| symbols.filter(paints).map(|p| (p, PaintSource::Symbols)))
}
