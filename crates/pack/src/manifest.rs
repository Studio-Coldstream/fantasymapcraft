//! A pack's identity and its manifest, `pack.toml` (architecture §6.5).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

use crate::PackError;
use crate::check::{bounded, bounded_map, bounded_str, bounded_text, int, len64, name, stored_struct};

/// The latest pack format this build reads (formats `1..=PACK_FORMAT` are read): our own packs are in those before
/// [`crate::OUTSIDE_FORMAT`], those made by others in that one. Until the first release no older reader exists, so a new field may come
/// without a new number (#992's ledger fields did); from then on every new field raises it, since a reader refuses a field it does not know.
pub const PACK_FORMAT: u32 = 3;

/// The longest id, in bytes.
pub const MAX_ID: u64 = 64;

/// The least and the greatest of [`Manifest::sizes`], in percent.
pub const MIN_SIZE_PERCENT: u32 = 10;
pub const MAX_SIZE_PERCENT: u32 = 1000;

/// The longest licence expression, in bytes.
pub const MAX_LICENCE: u64 = 256;

fn id_ok(id: &str) -> bool {
    (1..=MAX_ID).contains(&len64(id.len())) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

macro_rules! id_type {
    ($(#[$attr:meta])* $name:ident) => {
        $(#[$attr])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Result<Self, PackError> {
                let id = id.into();
                if id_ok(&id) { Ok(Self(id)) } else { Err(PackError::BadId) }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// The bytes this id owns on the heap, by capacity.
            pub fn heap_bytes(&self) -> u64 {
                u64::try_from(self.0.capacity()).unwrap_or(u64::MAX)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Self::new(bounded_text(d, "id", MAX_ID)?).map_err(serde::de::Error::custom)
            }
        }
    };
}

id_type! {
    /// A pack's stable id: 1 to 64 bytes of `a-z`, `0-9`, `.`, `_` and `-` (the rule of the
    /// document's `RefId`, which names packs by this id).
    PackId
}

id_type! {
    /// The id of something a pack defines (a look, a paper preset, a symbol), unique among its
    /// kind in the pack; the same rule as [`PackId`]. Its file is named after it.
    ItemId
}

id_type! {
    /// A symbol slot: the kind of thing a placed symbol is (`terrain.mountain`, `prop.barrel`),
    /// which a map object stores and a look resolves to its theme's symbol (05-themes §1.3). The
    /// same rule as [`PackId`].
    SlotId
}

/// The map kinds a pack or look is for (the document's `MapKind`, by name).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    World,
    City,
    Battle,
}

impl Mode {
    /// The prefix of this mode's core layer ids (`world` in `world.land`).
    pub fn id(self) -> &'static str {
        match self {
            Mode::World => "world",
            Mode::City => "city",
            Mode::Battle => "battle",
        }
    }

    /// Whether maps of this mode have paper (Battle maps do not).
    pub fn has_paper(self) -> bool {
        !matches!(self, Mode::Battle)
    }
}

/// Whether `s` is made of an SPDX licence expression's characters: identifiers (letters, digits,
/// `.`, `-`, `+`, `:`), parentheses and spaces. The expression's meaning and whether its licences
/// are allowed are the pack pipeline's check (`ATTRIBUTION.md`), not this one.
pub(crate) fn licence_ok(s: &str) -> bool {
    !s.trim().is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b" .-+:()".contains(&b))
}

bounded_str!(max_name, "name", 256);
bounded_str!(max_licence, "licence", MAX_LICENCE);

fn max_modes<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Mode>, D::Error> {
    bounded(d, "modes", 3)
}

fn max_kept<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<SlotId, SlotId>, D::Error> {
    bounded_map(d, "kept_slots", 1024)
}

fn max_sizes<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<SlotId, u32>, D::Error> {
    bounded_map(d, "sizes", 1024)
}

stored_struct! {
    /// `pack.toml`: what the pack is.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Manifest via RawManifest = "RawManifest", checked |m| m.validate();
    {
        /// 1 to [`PACK_FORMAT`].
        pub format: u32,
        pub id: PackId,
        /// The pack's own version, from 1; a document records it (with the content hash).
        pub version: u32,
        /// English name: the translation key. 1 to 64 characters.
        #[serde(deserialize_with = "max_name")]
        pub name: String,
        /// SPDX licence expression of the pack's content.
        #[serde(deserialize_with = "max_licence")]
        pub licence: String,
        /// The modes the pack serves: 1 to 3, each once, in the order World, City, Battle.
        #[serde(deserialize_with = "max_modes")]
        pub modes: Vec<Mode>,
        /// Slots suitable for filling an area, sorted and unique; absent means none.
        #[serde(default, deserialize_with = "max_area_slots", skip_serializing_if = "Vec::is_empty")]
        pub area_slots: Vec<SlotId>,
        /// Slots whose symbols the pack keeps for maps that have them, each with the slot to take instead: drawn as ever where a
        /// map names one, and offered for nothing new. Kept and taken are both slots of this pack, and none taken is kept.
        #[serde(default, deserialize_with = "max_kept", skip_serializing_if = "BTreeMap::is_empty")]
        pub kept_slots: BTreeMap<SlotId, SlotId>,
        /// How large the pack's symbols of a slot are placed, in percent of the size they were drawn
        /// for ([`MIN_SIZE_PERCENT`] to [`MAX_SIZE_PERCENT`]); 100 for a slot left out. It goes by the
        /// slot a drawing is filed under, not one a theme lends it to. The drawings' files stay as they were approved ([`crate::SymbolInfo::default_size`] is
        /// scaled as the pack is read).
        #[serde(default, deserialize_with = "max_sizes", skip_serializing_if = "BTreeMap::is_empty")]
        pub sizes: BTreeMap<SlotId, u32>,
        /// Exact external packs referenced by themes; at most 64, distinct ids, never self.
        #[serde(default, deserialize_with = "max_dependencies", skip_serializing_if = "Vec::is_empty")]
        pub dependencies: Vec<crate::PackKey>,
    }
}

impl Manifest {
    pub fn validate(&self) -> Result<(), PackError> {
        if !(1..=PACK_FORMAT).contains(&self.format) {
            return Err(PackError::UnknownFormat { found: self.format });
        }
        // A dot in its id says that a pack is made by others.
        if self.id.as_str().contains('.') != (self.format == crate::OUTSIDE_FORMAT) {
            return Err(PackError::FormatOfAnother { id: self.id.to_string(), found: self.format });
        }
        int("version", self.version.into(), 1, u32::MAX.into())?;
        crate::check::count("dependencies", self.dependencies.len(), 0, 64)?;
        let mut ids = std::collections::BTreeSet::new();
        for key in &self.dependencies {
            key.validate()?;
            if key.id == self.id || !ids.insert(&key.id) {
                return Err(PackError::Duplicate { field: "dependencies" });
            }
        }
        for (slot, &found) in &self.sizes {
            if !(MIN_SIZE_PERCENT..=MAX_SIZE_PERCENT).contains(&found) {
                return Err(PackError::BadSize { slot: slot.to_string(), found });
            }
        }
        crate::check::count("kept_slots", self.kept_slots.len(), 0, 1024)?;
        if let Some(slot) = self.kept_slots.values().chain(&self.area_slots).find(|slot| self.kept_slots.contains_key(*slot)) {
            return Err(PackError::KeptSlot { slot: slot.to_string() });
        }
        crate::check::count("area_slots", self.area_slots.len(), 0, 1024)?;
        for pair in self.area_slots.windows(2) {
            match pair {
                [a, b] if a == b => return Err(PackError::Duplicate { field: "area_slots" }),
                [a, b] if a > b => return Err(PackError::Unsorted { field: "area_slots" }),
                _ => {}
            }
        }
        name("name", &self.name)?;
        if len64(self.licence.len()) > MAX_LICENCE || !licence_ok(&self.licence) {
            return Err(PackError::BadLicence);
        }
        crate::check::count("modes", self.modes.len(), 1, 3)?;
        if !self.modes.windows(2).all(|w| matches!(w, [a, b] if a < b)) {
            return Err(PackError::Duplicate { field: "modes" });
        }
        Ok(())
    }
}

fn max_dependencies<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<crate::PackKey>, D::Error> {
    bounded(d, "dependencies", 64)
}

fn max_area_slots<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<SlotId>, D::Error> {
    bounded(d, "area_slots", 1024)
}
