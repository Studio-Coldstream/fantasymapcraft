//! Looks: a mode's styles, keyed by core layer, the palette that paints its colour roles, and the
//! paper preset its maps start with (architecture §6.5). A look file is `looks/<id>.toml`.

use std::collections::BTreeMap;
use std::fmt;

use fantasymapcraft_base::Mu;
use fantasymapcraft_brush_model::coast::{CoastHatching, CoastParams, CoastPen, CoastRipples, CoastShallows};
pub use fantasymapcraft_brush_model::coast::{
    LINE_TOLERANCE_MU, MAX_BANDS, MAX_BREAKS, MAX_GROWTH, MAX_PEN_WIDTH_MU, MAX_RIPPLES, MAX_SMOOTHING_MU, MAX_WATER_DISTANCE_MU, MAX_WATER_WIDTH_MU,
    MAX_WOBBLE_MU, MIN_PEN_WIDTH_MU,
};
use fantasymapcraft_brush_model::{BrushId, BrushModelError};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::check::{bounded_map, bounded_str, bounded_text, len64, name, range, stored_struct};
use crate::{ItemId, Mode, PackError};

/// The most styles a look may have.
pub const MAX_STYLES: u64 = 64;

/// The longest style key, in bytes.
pub const MAX_STYLE_KEY: u64 = 48;

/// An sRGB colour with straight alpha, 8 bits a channel; written `#rrggbb` (opaque) or
/// `#rrggbbaa`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Colour(pub [u8; 4]);

impl Colour {
    pub fn parse(s: &str) -> Result<Self, PackError> {
        let hex = s.strip_prefix('#').ok_or(PackError::BadColour)?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(PackError::BadColour);
        }
        let mut out = [255u8; 4];
        for (slot, i) in out.iter_mut().zip((0..hex.len()).step_by(2)) {
            let pair = hex.get(i..i + 2).ok_or(PackError::BadColour)?;
            *slot = u8::from_str_radix(pair, 16).map_err(|_| PackError::BadColour)?;
        }
        Ok(Colour(out))
    }
}

impl fmt::Display for Colour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b, a] = self.0;
        if a == 255 { write!(f, "#{r:02x}{g:02x}{b:02x}") } else { write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}") }
    }
}

impl Serialize for Colour {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Colour {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Colour::parse(&bounded_text(d, "colour", 9)?).map_err(serde::de::Error::custom)
    }
}

/// The id of a core layer a style is for, as the document writes it (`world.land`): a mode's
/// prefix, a dot, and 1 to 40 of `a-z` and `_`. Whether the layer exists is the document's to
/// say (`pack` does not depend on `doc`); the look checks that the mode is its own.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct StyleKey(String);

impl StyleKey {
    pub fn new(key: impl Into<String>) -> Result<Self, PackError> {
        let key = key.into();
        let ok = len64(key.len()) <= MAX_STYLE_KEY
            && key.split_once('.').is_some_and(|(mode, layer)| {
                [Mode::World, Mode::City, Mode::Battle].iter().any(|m| m.id() == mode)
                    && !layer.is_empty()
                    && layer.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            });
        if ok { Ok(Self(key)) } else { Err(PackError::BadStyleKey) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this key is a layer of `mode`.
    pub fn is_of(&self, mode: Mode) -> bool {
        self.0.split_once('.').is_some_and(|(m, _)| m == mode.id())
    }
}

impl<'de> Deserialize<'de> for StyleKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        StyleKey::new(bounded_text(d, "styles", MAX_STYLE_KEY)?).map_err(serde::de::Error::custom)
    }
}

/// The styles a `coast` table may be on: each mode's land layer, whose regions' coasts it follows.
pub const LAND_STYLES: [&str; 2] = ["city.ground", "world.land"];

/// A coast parameter's refusal as the pack names it: the treatment as a whole is the `coast` table.
fn coast_err(e: BrushModelError) -> PackError {
    match e {
        BrushModelError::OutOfRange { field: "treatment" } => PackError::OutOfRange { field: "coast" },
        BrushModelError::OutOfRange { field: "treatment.smoothing" } => PackError::OutOfRange { field: "coast.smoothing" },
        BrushModelError::OutOfRange { field } => PackError::OutOfRange { field },
        other => PackError::Brush(other),
    }
}

stored_struct! {
    /// A line drawn in the water around a layer's regions, `distance` map units outside their
    /// coast and `width` map units wide, in the ink of the mode's water layer (HP-02's minimal
    /// treatment, P1 plan §2.2). A consequence of the regions' outlines, never stored with them. On `world.water` it is drawn
    /// round lakes, and its `width` is also that of the rivers' banks.
    #[doc = "Unstable: provisional schema (P1), may change without migration until format 1."]
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct WaterLineStyle via RawWaterLineStyle = "RawWaterLineStyle", checked |w| w.validate();
    {
        /// More than 0, at most [`MAX_WATER_DISTANCE_MU`].
        pub distance: f64,
        /// More than 0, at most [`MAX_WATER_WIDTH_MU`].
        pub width: f64,
    }
}

impl WaterLineStyle {
    pub fn validate(&self) -> Result<(), PackError> {
        range("water_line.distance", self.distance, f64::MIN_POSITIVE, MAX_WATER_DISTANCE_MU)?;
        range("water_line.width", self.width, f64::MIN_POSITIVE, MAX_WATER_WIDTH_MU)
    }
}

// Validated values are finite, so equality is reflexive.
impl Eq for WaterLineStyle {}

stored_struct! {
    /// The pen a coast treatment's ripples or hatching are drawn with (HP-02; R5 CO1b, D187).
    /// Distances in map units.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct CoastPenStyle via RawCoastPenStyle = "RawCoastPenStyle", checked |p| p.validate();
    {
        /// [`MIN_PEN_WIDTH_MU`] to [`MAX_PEN_WIDTH_MU`].
        pub width: f64,
        /// 0 to 1.
        pub swell: f64,
        /// 0 to [`MAX_WOBBLE_MU`].
        pub wobble: f64,
        /// 0 to [`MAX_BREAKS`].
        pub breaks: f64,
    }
}

impl CoastPenStyle {
    pub fn checked(&self) -> Result<CoastPen, PackError> {
        CoastPen::new(Mu(self.width), self.swell, Mu(self.wobble), self.breaks).map_err(coast_err)
    }

    pub fn validate(&self) -> Result<(), PackError> {
        self.checked().map(drop)
    }
}

// Validated values are finite, so equality is reflexive (here and for the coast types below).
impl Eq for CoastPenStyle {}

stored_struct! {
    /// Ripples stepping out to sea around a layer's regions (HP-02; R5 CO1b, D187). Distances in
    /// map units.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct RipplesStyle via RawRipplesStyle = "RawRipplesStyle", checked |r| r.validate();
    {
        /// 1 to [`MAX_RIPPLES`].
        pub count: u8,
        /// Distance of the first ripple from the coast, more than 0, at most [`MAX_WATER_DISTANCE_MU`].
        pub first: f64,
        /// Spacing between the first two ripples, past twice the pen's reach and [`LINE_TOLERANCE_MU`].
        pub spacing: f64,
        /// Spacing growth factor from one ripple to the next, 1 to [`MAX_GROWTH`].
        pub growth: f64,
        /// Fade from the first ripple to the last, 0 to 1.
        pub fade: f64,
        pub pen: CoastPenStyle,
    }
}

impl RipplesStyle {
    pub fn checked(&self) -> Result<CoastRipples, PackError> {
        let pen = self.pen.checked()?;
        CoastRipples::new(self.count, Mu(self.first), Mu(self.spacing), self.growth, self.fade, pen).map_err(coast_err)
    }

    pub fn validate(&self) -> Result<(), PackError> {
        self.checked().map(drop)
    }
}

impl Eq for RipplesStyle {}

stored_struct! {
    /// Banded shallows tinted around a layer's regions (HP-02; R5 CO1b, D187). `distance` in map
    /// units.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct ShallowsStyle via RawShallowsStyle = "RawShallowsStyle", checked |s| s.validate();
    {
        /// Outer distance from the coast, more than 0, at most [`MAX_WATER_DISTANCE_MU`].
        pub distance: f64,
        /// 1 to [`MAX_BANDS`].
        pub bands: u8,
        /// Opacity at the coast, above 0, at most 1.
        pub opacity: f64,
        pub colour: Colour,
    }
}

impl ShallowsStyle {
    pub fn checked(&self) -> Result<CoastShallows, PackError> {
        CoastShallows::new(Mu(self.distance), self.bands, self.opacity).map_err(coast_err)
    }

    pub fn validate(&self) -> Result<(), PackError> {
        self.checked().map(drop)
    }
}

impl Eq for ShallowsStyle {}

stored_struct! {
    /// A hatched shore around a layer's regions (HP-02; R5 CO1b, D187). Distances in map units.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct HatchingStyle via RawHatchingStyle = "RawHatchingStyle", checked |h| h.validate();
    {
        /// Inner distance from the coast, more than 0, at most [`MAX_WATER_DISTANCE_MU`].
        pub near: f64,
        /// Outer distance from the coast, beyond `near` by three pen widths, at most [`MAX_WATER_DISTANCE_MU`].
        pub far: f64,
        /// Spacing between stations, past twice the pen's reach, at most [`MAX_WATER_DISTANCE_MU`].
        pub spacing: f64,
        /// Length shortening share, 0 to 1.
        pub jitter: f64,
        pub pen: CoastPenStyle,
    }
}

impl HatchingStyle {
    pub fn checked(&self) -> Result<CoastHatching, PackError> {
        let pen = self.pen.checked()?;
        CoastHatching::new(Mu(self.near), Mu(self.far), Mu(self.spacing), self.jitter, pen).map_err(coast_err)
    }

    pub fn validate(&self) -> Result<(), PackError> {
        self.checked().map(drop)
    }
}

impl Eq for HatchingStyle {}

stored_struct! {
    /// Coast treatments drawn in the water around a layer's regions (HP-02; R5 CO1b, D187):
    /// ripples, banded shallows and a hatched shore, following a copy of the coast smoothed
    /// within `smoothing` map units. Requires pack format 2 (`Pack::load`).
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct CoastStyle via RawCoastStyle = "RawCoastStyle", checked |c| c.validate();
    {
        /// 0 to [`MAX_SMOOTHING_MU`].
        pub smoothing: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ripples: Option<RipplesStyle>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub shallows: Option<ShallowsStyle>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hatching: Option<HatchingStyle>,
    }
}

impl CoastStyle {
    pub fn checked(&self) -> Result<CoastParams, PackError> {
        let ripples = self.ripples.as_ref().map(RipplesStyle::checked).transpose()?;
        let shallows = self.shallows.as_ref().map(ShallowsStyle::checked).transpose()?;
        let hatching = self.hatching.as_ref().map(HatchingStyle::checked).transpose()?;
        CoastParams::new(Mu(self.smoothing), ripples, shallows, hatching).map_err(coast_err)
    }

    pub fn validate(&self) -> Result<(), PackError> {
        self.checked().map(drop)
    }
}

impl Eq for CoastStyle {}

stored_struct! {
    /// How a core layer's content looks: its fill, its ink, the brush that paints it, the water
    /// line and the coast treatments around its regions. At least one of them.
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Style via RawStyle = "RawStyle", checked |s| s.validate();
    {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub fill: Option<Colour>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ink: Option<Colour>,
        /// A brush recipe of this pack (checked by the pack).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub brush: Option<BrushId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub water_line: Option<WaterLineStyle>,
        /// Coast treatments (ripples, shallows, hatching); requires pack format 2 (`Pack::load`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub coast: Option<CoastStyle>,
    }
}

impl Style {
    pub fn validate(&self) -> Result<(), PackError> {
        if let Some(w) = &self.water_line {
            w.validate()?;
        }
        if let Some(c) = &self.coast {
            c.validate()?;
        }
        if self.fill.is_none() && self.ink.is_none() && self.brush.is_none() && self.water_line.is_none() && self.coast.is_none() {
            Err(PackError::OutOfRange { field: "style" })
        } else {
            Ok(())
        }
    }
}

bounded_str!(max_name, "name", 256);

fn max_styles<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<StyleKey, Style>, D::Error> {
    bounded_map(d, "styles", MAX_STYLES)
}

stored_struct! {
    /// A look (`looks/<id>.toml`).
    #[doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Look via RawLook = "RawLook", checked |l| l.validate();
    {
        pub id: ItemId,
        /// English name: the translation key. 1 to 64 characters.
        #[serde(deserialize_with = "max_name")]
        pub name: String,
        pub mode: Mode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub theme: Option<ItemId>,
        /// The paper preset of this pack that new maps in this look start with; none for Battle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub paper: Option<ItemId>,
        /// The palette of this pack that paints the look's colour roles, of the look's mode (checked
        /// by the pack). None for a look that paints only by its styles.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub palette: Option<ItemId>,
        /// At most [`MAX_STYLES`], each keyed by a core layer of the look's mode.
        #[serde(default, deserialize_with = "max_styles")]
        pub styles: BTreeMap<StyleKey, Style>,
    }
}

impl Look {
    /// Checks the look on its own; the references to the pack's papers and brushes are the pack's
    /// check.
    pub fn validate(&self) -> Result<(), PackError> {
        name("name", &self.name)?;
        if self.paper.is_some() && !self.mode.has_paper() {
            return Err(PackError::NoPaperHere);
        }
        crate::check::count("styles", self.styles.len(), 0, MAX_STYLES)?;
        for (key, style) in &self.styles {
            if !key.is_of(self.mode) {
                return Err(PackError::BadStyleKey);
            }
            style.validate()?;
            if style.coast.is_some() && !LAND_STYLES.contains(&key.as_str()) {
                return Err(PackError::CoastOffLand { key: key.as_str().to_owned() });
            }
        }
        Ok(())
    }
}
