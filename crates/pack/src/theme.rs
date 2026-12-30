//! Theme schemas from design 05 §1 and R4 §3.6. These describe presets; no font loading or
//! treatment rendering is performed here. External inheritance always resolves an exact key.
use crate::check::{bounded, bounded_map, bounded_str, count, name, range, stored_struct};
use crate::{ItemId, Mode, Pack, PackError, PackKey, Role, SlotId};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<PackKey>,
    pub theme: ItemId,
}

macro_rules! classes {
    ($ty:ident { $($v:ident => [$($m:ident),+]),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $ty { $($v),+ }
        impl $ty { pub fn is_of(self, mode: Mode) -> bool { match self { $(Self::$v => matches!(mode, $(Mode::$m)|+)),+ } } }
    }
}
classes!(LineClass { River => [World], Road => [World], Trail => [World], SeaRoute => [World], Border => [World], Street => [City], Alley => [City], Wall => [City, Battle], Grid => [Battle] });
classes!(LabelClass { Sea => [World], Realm => [World], Region => [World], Range => [World], River => [World], Settlement => [World], District => [City], Street => [City], Landmark => [World, City], RoomNumber => [Battle], Note => [World, City, Battle] });
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrnamentClass {
    CompassRose,
    ScaleBar,
    TitleBox,
    CartoucheCorners,
    Frame,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextCase {
    Preserve,
    Upper,
    Lower,
    Title,
}

bounded_str!(font_name, "font family", 256);
stored_struct! {
    /// Exact font identity, a reference only; no font bytes are loaded.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct FontRef via RawFontRef = "RawFontRef", checked |f| f.validate(); {
        #[serde(deserialize_with = "font_name")]
        pub family: String,
        pub version: ItemId,
        pub sha256: [u8; 32],
    }
}
impl FontRef {
    pub fn validate(&self) -> Result<(), PackError> {
        name("font family", &self.family)
    }
}
fn fonts<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<FontRef>, D::Error> {
    bounded(d, "fonts", 16)
}
fn dash<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
    bounded(d, "dash", 32)
}
stored_struct! {
    /// Shared text preset: map-unit size/spacing, role paints and an ordered font fallback chain.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct TextStyle via RawTextStyle = "RawTextStyle", checked |s| s.validate(); {
        #[serde(deserialize_with = "fonts")]
        pub fonts: Vec<FontRef>,
        pub size: f64,
        pub case: TextCase,
        pub spacing: f64,
        /// How much thicker than the face's the letters' strokes are, in ems; 0 when left out.
        #[serde(default)]
        pub weight: f64,
        pub fill: Role,
        #[serde(default)]
        pub halo: Option<Role>,
        pub halo_width: f64,
    }
}
impl TextStyle {
    pub fn validate(&self) -> Result<(), PackError> {
        count("fonts", self.fonts.len(), 1, 16)?;
        for f in &self.fonts {
            f.validate()?;
        }
        range("text size", self.size, f64::MIN_POSITIVE, 4096.)?;
        range("text spacing", self.spacing, -1024., 1024.)?;
        range("text weight", self.weight, 0., 0.2)?;
        range("halo width", self.halo_width, 0., 256.)?;
        if self.halo.is_none() && self.halo_width != 0. {
            return Err(PackError::OutOfRange { field: "halo width" });
        }
        Ok(())
    }
}
stored_struct! {
    /// Line preset: brush recipe, positive dash lengths and optional emitted symbol stamp.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct LineStyle via RawLineStyle = "RawLineStyle", checked |s| s.validate(); {
        pub brush: ItemId,
        pub width: f64,
        pub role: Role,
        #[serde(default, deserialize_with = "dash")]
        pub dash: Vec<f64>,
        #[serde(default)]
        pub stamp: Option<ItemId>,
    }
}
impl LineStyle {
    pub fn validate(&self) -> Result<(), PackError> {
        range("line width", self.width, f64::MIN_POSITIVE, 4096.)?;
        count("dash", self.dash.len(), 0, 32)?;
        if !self.dash.len().is_multiple_of(2) {
            return Err(PackError::OutOfRange { field: "dash" });
        }
        for &v in &self.dash {
            range("dash", v, f64::MIN_POSITIVE, 4096.)?;
        }
        Ok(())
    }
}
/// References to future treatment/fill/frame machinery: names only, never claimed as rendered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<PackKey>,
    pub id: ItemId,
}
stored_struct! {
    /// Parametric ornament selection, with a bounded scale and inset in map units.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct OrnamentStyle via RawOrnamentStyle = "RawOrnamentStyle", checked |s| s.validate(); {
        pub preset: PresetRef,
        pub scale: f64,
        pub inset: f64,
    }
}
impl OrnamentStyle {
    pub fn validate(&self) -> Result<(), PackError> {
        if let Some(key) = &self.preset.pack {
            key.validate()?;
        }
        range("ornament scale", self.scale, f64::MIN_POSITIVE, 4096.)?;
        range("ornament inset", self.inset, 0., 4096.)
    }
}
macro_rules! table {
    ($f:ident, $k:ty, $v:ty) => {
        fn $f<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<$k, $v>, D::Error> {
            bounded_map(d, stringify!($f), 256)
        }
    };
}
fn variants<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ItemId>, D::Error> {
    bounded(d, "variants", 256)
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolSet {
    /// The pack's symbols for the slot, filed under it or under another: a theme may name a
    /// pack's `place.town` pieces for `settlement.town`.
    #[serde(deserialize_with = "variants")]
    pub variants: Vec<ItemId>,
}
table!(slots, SlotId, SymbolSet);
table!(aliases, ItemId, ItemId);
table!(lines, ItemId, LineStyle);
table!(texts, ItemId, TextStyle);
table!(line_classes, LineClass, ItemId);
table!(label_classes, LabelClass, ItemId);
table!(ornaments, OrnamentClass, OrnamentStyle);
table!(presets, ItemId, PresetRef);
fn modes<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Mode>, D::Error> {
    bounded(d, "modes", 3)
}
bounded_str!(theme_name, "theme name", 256);
stored_struct! {
    /// Theme file. Aliases share a namespace across theme-owned line/text presets and references.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Theme via RawTheme = "RawTheme", checked |t| t.validate(); {
        pub id: ItemId,
        #[serde(deserialize_with = "theme_name")]
        pub name: String,
        #[serde(deserialize_with = "modes")]
        pub modes: Vec<Mode>,
        #[serde(default)]
        pub extends: Option<ThemeRef>,
        #[serde(default, deserialize_with = "slots")]
        pub slots: BTreeMap<SlotId, SymbolSet>,
        #[serde(default, deserialize_with = "aliases")]
        pub aliases: BTreeMap<ItemId, ItemId>,
        #[serde(default, deserialize_with = "lines")]
        pub lines: BTreeMap<ItemId, LineStyle>,
        #[serde(default, deserialize_with = "texts")]
        pub texts: BTreeMap<ItemId, TextStyle>,
        #[serde(default, deserialize_with = "line_classes")]
        pub line_classes: BTreeMap<LineClass, ItemId>,
        #[serde(default, deserialize_with = "label_classes")]
        pub label_classes: BTreeMap<LabelClass, ItemId>,
        #[serde(default, deserialize_with = "ornaments")]
        pub ornaments: BTreeMap<OrnamentClass, OrnamentStyle>,
        #[serde(default, deserialize_with = "presets")]
        pub treatments: BTreeMap<ItemId, PresetRef>,
        #[serde(default, deserialize_with = "presets")]
        pub fills: BTreeMap<ItemId, PresetRef>,
    }
}
fn invalid(field: &'static str) -> PackError {
    PackError::BadTheme { field }
}
impl Theme {
    fn owned_ids(&self) -> BTreeSet<&ItemId> {
        self.slots
            .values()
            .flat_map(|set| &set.variants)
            .chain(self.lines.keys())
            .chain(self.texts.keys())
            .chain(self.treatments.keys())
            .chain(self.fills.keys())
            .collect()
    }
    fn owns_id(&self, id: &ItemId) -> bool {
        self.lines.contains_key(id)
            || self.texts.contains_key(id)
            || self.treatments.contains_key(id)
            || self.fills.contains_key(id)
            || self.slots.values().any(|set| set.variants.contains(id))
    }
    fn resolve_local<'a>(&'a self, id: &'a ItemId, owned: &BTreeSet<&ItemId>) -> Option<&'a ItemId> {
        let mut id = id;
        for _ in 0..=self.aliases.len() {
            match self.aliases.get(id) {
                Some(next) => id = next,
                None => return owned.contains(id).then_some(id),
            }
        }
        None
    }
    /// Resolves an id through a child-first inheritance chain. The first definition wins.
    pub fn resolve_id<'a>(chain: &[&'a Theme], id: &'a ItemId) -> Option<&'a ItemId> {
        let mut id = id;
        let mut seen = BTreeSet::new();
        while seen.insert(id) {
            let theme = chain.iter().find(|t| t.aliases.contains_key(id) || t.owns_id(id))?;
            match theme.aliases.get(id) {
                Some(next) => id = next,
                None => return Some(id),
            }
        }
        None
    }
    pub fn validate(&self) -> Result<(), PackError> {
        name("theme name", &self.name)?;
        count("slots", self.slots.len(), 0, 256)?;
        for set in self.slots.values() {
            count("variants", set.variants.len(), 1, 256)?;
            let unique: BTreeSet<_> = set.variants.iter().collect();
            if unique.len() != set.variants.len() {
                return Err(invalid("variants"));
            }
        }
        count("modes", self.modes.len(), 1, 3)?;
        if !self.modes.windows(2).all(|w| w[0] < w[1]) {
            return Err(invalid("modes"));
        }
        if let Some(r) = &self.extends
            && let Some(key) = &r.pack
        {
            key.validate()?;
        }
        for (field, len) in [
            ("aliases", self.aliases.len()),
            ("lines", self.lines.len()),
            ("texts", self.texts.len()),
            ("line classes", self.line_classes.len()),
            ("label classes", self.label_classes.len()),
            ("ornaments", self.ornaments.len()),
            ("treatments", self.treatments.len()),
            ("fills", self.fills.len()),
        ] {
            count(field, len, 0, 256)?;
        }
        let mut ids = BTreeSet::new();
        for id in self.lines.keys().chain(self.texts.keys()).chain(self.treatments.keys()).chain(self.fills.keys()) {
            if !ids.insert(id) {
                return Err(invalid("preset namespace"));
            }
        }
        let owned = self.owned_ids();
        for id in self.aliases.keys() {
            if owned.contains(id) || self.resolve_local(id, &owned).is_none() {
                return Err(invalid("alias cycle or dangling target"));
            }
        }
        for (class, id) in &self.line_classes {
            if !self.modes.iter().any(|&m| class.is_of(m)) || !self.resolve_local(id, &owned).is_some_and(|id| self.lines.contains_key(id)) {
                return Err(invalid("line class"));
            }
        }
        for (class, id) in &self.label_classes {
            if !self.modes.iter().any(|&m| class.is_of(m)) || !self.resolve_local(id, &owned).is_some_and(|id| self.texts.contains_key(id)) {
                return Err(invalid("label class"));
            }
        }
        for s in self.lines.values() {
            s.validate()?;
            if !self.modes.iter().all(|&m| s.role.is_of(m)) {
                return Err(invalid("line role"));
            }
        }
        for s in self.texts.values() {
            s.validate()?;
            if !self.modes.iter().all(|&m| s.fill.is_of(m) && s.halo.is_none_or(|r| r.is_of(m))) {
                return Err(invalid("text role"));
            }
        }
        for s in self.ornaments.values() {
            s.validate()?;
        }
        for r in self.treatments.values().chain(self.fills.values()) {
            if let Some(key) = &r.pack {
                key.validate()?;
            }
        }
        Ok(())
    }
    pub(crate) fn check_pack(&self, pack: &Pack) -> Result<(), PackError> {
        if !self.modes.iter().all(|m| pack.manifest().modes.contains(m)) {
            return Err(invalid("theme modes"));
        }
        let dependency = |key: &PackKey| if pack.manifest().dependencies.contains(key) { Ok(()) } else { Err(invalid("theme dependency")) };
        if let Some(r) = &self.extends {
            if let Some(key) = &r.pack {
                dependency(key)?;
            } else {
                let mut current = self;
                let mut seen = BTreeSet::new();
                let mut depth = 1;
                while let Some(reference) = &current.extends {
                    if reference.pack.is_some() {
                        break;
                    }
                    if depth >= 64 || !seen.insert(&current.id) {
                        return Err(invalid("local inheritance cycle or depth"));
                    }
                    current = current.resolve_parent(pack, [])?.ok_or_else(|| invalid("extended theme"))?;
                    depth += 1;
                }
            }
        }
        for (references, local_error) in [
            (self.treatments.values().collect::<Vec<_>>(), "local treatment presets are not defined until TR1"),
            (self.fills.values().collect(), "local fill presets are not defined until FL1"),
            (self.ornaments.values().map(|s| &s.preset).collect(), "local ornament presets are not defined until ornament definitions are added"),
        ] {
            for r in references {
                if let Some(key) = &r.pack {
                    dependency(key)?;
                } else {
                    return Err(invalid(local_error));
                }
            }
        }
        if self.aliases.keys().any(|id| pack.symbol(id).is_some()) {
            return Err(invalid("alias shadows symbol"));
        }
        for id in self.slots.values().flat_map(|set| &set.variants) {
            let symbol = pack.symbol(id).ok_or_else(|| invalid("slot symbol"))?;
            if !self.modes.contains(&symbol.mode()) {
                return Err(invalid("slot symbol mode"));
            }
        }
        for s in self.lines.values() {
            if pack.brush(s.brush.as_str()).is_none() || s.stamp.as_ref().is_some_and(|id| pack.symbol(id).is_none()) {
                return Err(invalid("line reference"));
            }
        }
        Ok(())
    }
    /// The recorded inheritance chain, child first. Missing exact parents and cycles are errors;
    /// Pass the pack owning this theme as `owner`; it need not be in `available`.
    /// The caller may search this chain for absent parts without changing geometry or references.
    pub fn chain<'a>(&'a self, owner: &'a Pack, available: &[&'a Pack]) -> Result<Vec<&'a Theme>, PackError> {
        let mut chain = vec![self];
        let mut seen = BTreeSet::new();
        let mut current = self;
        let mut owner = owner;
        while current.extends.is_some() {
            if chain.len() >= 64 || !seen.insert(std::ptr::from_ref(current)) {
                return Err(invalid("theme inheritance cycle or depth"));
            }
            if let Some(key) = current.extends.as_ref().and_then(|r| r.pack.as_ref()) {
                owner = crate::resolve(key, available.iter().copied())?;
            }
            current = current.resolve_parent(owner, available.iter().copied())?.ok_or_else(|| invalid("extended theme"))?;
            chain.push(current);
        }
        Ok(chain)
    }
    /// Resolves the immediate parent exactly. `owner` owns this theme and need not be in `available`. Missing exact packs return an error, never substitute.
    pub fn resolve_parent<'a>(&self, owner: &'a Pack, available: impl IntoIterator<Item = &'a Pack>) -> Result<Option<&'a Theme>, PackError> {
        let Some(r) = &self.extends else {
            return Ok(None);
        };
        let pack = if let Some(key) = &r.pack { crate::resolve(key, available)? } else { owner };
        let theme = pack.theme(&r.theme).ok_or_else(|| invalid("extended theme"))?;
        if !self.modes.iter().all(|m| theme.modes.contains(m)) {
            return Err(invalid("extended theme modes"));
        }
        Ok(Some(theme))
    }
}
