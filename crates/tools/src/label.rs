//! Label intent commands (TE3, D166). Anchors use map units; layouts remain derived.
//!
//! Text styles follow the same lookup as derive: the look's theme first, then themes
//! of the map's mode in loaded-pack order. No missing style is silently substituted.
//! Each command stages one transaction. An edit's overrides replace typography, preserving the
//! point turn; an empty record restores the preset's typography. A move replaces either kind of anchor.
//! A label may name an object (`leader`, R6 C8): a pointer line runs from it to that object where it
//! stands away from it, worked out when it is drawn, so moving either moves the line.
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_derive::Notice;
use fantasymapcraft_doc::{Align, CoreKind, Label, LabelAnchor, LabelOverrides, Map, MapKind, ObjectContent, Payload, RefId};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_pack::{ItemId, Theme};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{Point, check_point, failed, grid, line_keys, target_layer};

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
/// A map-unit point, a curve with 2 to 4096 points, or a street or other route to follow.
#[schemars(transform = crate::describe_variant_fields)]
pub enum Anchor {
    /// One point [x, y] in map units.
    Point(Point),
    /// A curve of 2 to 4096 points in map units.
    Curve(Vec<Point>),
    /// Along a street, a road, a trail or a sea route, as it runs now: the name stays if the route
    /// is moved later. It lies in a street and above a narrower route; its
    /// `offset_mu` says how far, unless another is given.
    Along(Along),
}
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
/// A route to follow.
pub struct Along {
    /// The route's id.
    pub id: u64,
    /// The middle of the name comes as near to this as the route allows; the route's middle when
    /// left out.
    #[serde(default)]
    pub near: Option<Point>,
}
impl Anchor {
    fn check(&self) -> Result<(), ToolError> {
        let points = match self {
            Self::Point(p) => std::slice::from_ref(p),
            Self::Curve(p) => {
                if !(2..=fantasymapcraft_doc::label::MAX_CURVE_POINTS as usize).contains(&p.len()) {
                    return Err(fantasymapcraft_engine::invalid!("anchor", "a curve needs 2 to 4096 points"));
                }
                p.as_slice()
            }
            Self::Along(a) => {
                crate::object::id(a.id)?;
                a.near.as_slice()
            }
        };
        points.iter().try_for_each(|&p| check_point("anchor", p))
    }
    /// Puts `label`, drawn `scale` times its style's size, where this says. Along a route, its
    /// offset is the one that suits the route.
    fn put(&self, tx: &Tx<'_>, label: &mut Label, scale: f64) -> Result<(), ToolError> {
        let map = tx.map()?;
        // Off a street, the name leaves the offset the street gave it.
        let from_street = || -> Result<bool, ToolError> {
            let curve = matches!(label.anchor, LabelAnchor::Curve(_));
            Ok(curve && label.overrides.offset_mu == crate::label_along::in_street(effective_size(tx, label, scale)?))
        };
        if !matches!(self, Self::Along(_)) && from_street()? {
            label.overrides.offset_mu = 0.0;
        }
        label.anchor = match self {
            Self::Point(p) => LabelAnchor::Point(grid(map, *p)?),
            Self::Curve(p) => LabelAnchor::Curve(p.iter().map(|&p| grid(map, p)).collect::<Result<_, _>>()?),
            Self::Along(a) => {
                let near = a.near.map(|p| grid(map, p)).transpose()?;
                let size = effective_size(tx, label, scale)?;
                let (curve, offset) = crate::label_along::along(map, crate::object::id(a.id)?, near, &label.text, size)?;
                label.overrides.offset_mu = offset;
                LabelAnchor::Curve(curve)
            }
        };
        Ok(())
    }
    /// The route it reads, if any.
    fn reads(&self) -> Keys {
        if let Self::Along(Along { id, .. }) = self {
            crate::object::id(*id).map_or(Keys::NONE, |id| Keys::of([Key::Object(id), Key::Settings]))
        } else {
            Keys::NONE
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
/// Where text sits relative to its anchor.
pub enum Alignment {
    Start,
    #[default]
    Centre,
    End,
}
impl Alignment {
    fn stored(self) -> Align {
        match self {
            Self::Start => Align::Start,
            Self::Centre => Align::Centre,
            Self::End => Align::End,
        }
    }
}
/// Replaces typography overrides, preserving the point turn; an empty object restores the style.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Overrides {
    /// How large, times its style's own size on this map (the answer's `size` says how large that is); 1 when left out.
    #[serde(default)]
    pub size_scale: Option<f64>,
    /// Space added between letters, in ems; the style's when left out.
    #[serde(default)]
    pub letter_spacing: Option<f64>,
    /// How thick the letters' strokes are: "bold", "heavy", or how much thicker than their font draws them, in ems: 0 to 0.2,
    /// 0.04 for bold.
    #[serde(default)]
    pub weight: Option<Weight>,
    /// Drawn without the halo of ground colour the style clears round its letters, straight on what lies beneath.
    #[serde(default)]
    pub bare: bool,
    /// How wide the halo of ground colour round its letters, their outline, is: "thin", "wide", "style" for the style's, "none" as `bare`, or in ems,
    /// 0.005 to 0.5.
    #[serde(default)]
    pub halo: Option<Halo>,
    /// The colour of its outline, `#rrggbb`; "style" for the style's.
    #[serde(default)]
    pub halo_colour: Option<String>,
    /// How far above its anchor the text goes, in map units: 0 unless given, and on a route what suits it.
    #[serde(default)]
    pub offset_mu: Option<f64>,
    /// Reverse the text along its curve; false when omitted.
    #[serde(default)]
    pub flip: bool,
}
impl Overrides {
    fn stored(&self) -> Result<LabelOverrides, ToolError> {
        let bare = self.bare || self.halo.is_some_and(Halo::none);
        let halo_colour = own_colour("halo_colour", self.halo_colour.as_deref())?.flatten();
        if bare && halo_colour.is_some() {
            return Err(fantasymapcraft_engine::invalid!("halo_colour", "needs a halo"));
        }
        Ok(LabelOverrides {
            size_scale: self.size_scale,
            letter_spacing: self.letter_spacing,
            weight: self.weight.and_then(Weight::stored),
            bare,
            halo: self.halo.and_then(Halo::width),
            halo_colour,
            offset_mu: self.offset_mu.unwrap_or(0.0),
            flip: self.flip,
            rotation: 0,
        })
    }
}
/// The colour a caller gives in `field`: `None` when it is left out, `Some(None)` for "style", which takes the style's again.
pub(crate) fn own_colour(field: &'static str, given: Option<&str>) -> Result<Option<Option<[u8; 4]>>, ToolError> {
    let Some(given) = given else { return Ok(None) };
    if given == "style" {
        return Ok(Some(None));
    }
    let colour = fantasymapcraft_pack::Colour::parse(given).ok().filter(|c| c.0[3] == u8::MAX);
    colour.map(|c| Some(Some(c.0))).ok_or_else(|| fantasymapcraft_engine::invalid!(field, "must be #rrggbb, or \"style\" for the text style's"))
}
pub(crate) fn text(s: &str) -> Result<(), ToolError> {
    if s.trim().is_empty() || s.len() as u64 > fantasymapcraft_doc::label::MAX_LABEL_TEXT || s.chars().any(|c| c.is_control() && c != '\n') {
        return Err(fantasymapcraft_engine::invalid!(
            "text",
            "must hold 1 to 1024 bytes, include non-whitespace text, and have no controls except line breaks"
        ));
    }
    Ok(())
}
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
/// Place text in the map mode's Names layer.
pub struct Add {
    /// Label text: 1 to 1024 bytes including non-whitespace; line breaks are allowed, other controls refused.
    pub text: String,
    /// An existing text preset id in the look or loaded packs (look.text_styles lists them); the look's ordinary one for places
    /// when left out, which the answer names.
    #[serde(default)]
    pub style: Option<String>,
    /// Where it stands, in map units: `{"point": [x, y]}`, `{"curve": [[x, y], [x, y]]}`, or `{"along": {"id": 7}}` for a street or other route.
    pub anchor: Anchor,
    /// Text alignment: start, centre or end; centre when omitted.
    #[serde(default)]
    pub align: Alignment,
    /// Typography overrides; omitted, use the chosen style.
    #[serde(default)]
    pub overrides: Overrides,
    #[serde(default)]
    /// A Names user layer; its current insertion layer when omitted.
    pub layer: Option<u64>,
    /// The object it names: a pointer line runs from the label to it, drawn where the label stands
    /// away from it. A building, a symbol or an area such as a square.
    #[serde(default)]
    pub leader: Option<u64>,
    /// How large the letters are, in map units: their em, of which a capital's height is about 0.7. Instead of
    /// `overrides.size_scale`, when the size on the map is what matters.
    #[serde(default)]
    pub size: Option<f64>,
    /// Along a `curve`: the name is centred on it however long it is, a curve too short for it carried on past both
    /// ends in its own bend.
    #[serde(default)]
    pub centred: bool,
}
impl ParamType for Add {
    fn check(&self) -> Result<(), ToolError> {
        text(&self.text)?;
        self.anchor.check()?;
        check_centred(self.centred, &self.anchor)?;
        if self.centred && !matches!(self.align, Alignment::Centre) {
            return Err(fantasymapcraft_engine::invalid!("centred", "and an `align` other than centre cannot both be given"));
        }
        self.overrides.stored()?.validate().map_err(|e| failed(&e))?;
        if let Some(style) = &self.style {
            ItemId::new(style).map_err(|e| failed(&e))?;
        }
        check_size(self.size, Some(&self.overrides))?;
        if let Some(raw) = self.layer {
            crate::object::id(raw)?;
        }
        if let Some(raw) = self.leader {
            crate::object::id(raw)?;
        }
        Ok(())
    }
}
/// Only a curve given by its points can be carried on.
fn check_centred(centred: bool, anchor: &Anchor) -> Result<(), ToolError> {
    if centred && !matches!(anchor, Anchor::Curve(_)) {
        return Err(fantasymapcraft_engine::invalid!("centred", "is for a name along a `curve`"));
    }
    Ok(())
}
/// A `size` in map units is given alone: `size_scale` says the same another way.
fn check_size(size: Option<f64>, overrides: Option<&Overrides>) -> Result<(), ToolError> {
    let Some(size) = size else { return Ok(()) };
    if overrides.is_some_and(|o| o.size_scale.is_some()) {
        return Err(fantasymapcraft_engine::invalid!("size", "and `overrides.size_scale` cannot both be given"));
    }
    if !(fantasymapcraft_derive::text::MIN_SIZE_MU..=fantasymapcraft_derive::text::MAX_SIZE_MU).contains(&size) {
        return Err(fantasymapcraft_engine::invalid!("size", "must be 0.01 to 10000 map units"));
    }
    Ok(())
}
/// Makes `label`'s letters `size` map units large where names are drawn at `scale`.
fn resize(tx: &Tx<'_>, label: &mut Label, size: f64, scale: f64) -> Result<(), ToolError> {
    label.overrides.size_scale = None;
    label.overrides.size_scale = Some(size / effective_size(tx, label, scale)?);
    Ok(())
}
/// The size `label`'s letters are drawn at, in map units, where names are drawn at `scale`: what `size` takes. Not known without a look.
pub(crate) fn drawn_size(tx: &Tx<'_>, label: &Label, scale: f64) -> Option<f64> {
    use fantasymapcraft_derive::text::{MAX_SIZE_MU, MIN_SIZE_MU};
    // Without the last digits of a product, which nobody gave.
    let told = |s: f64| (s.clamp(MIN_SIZE_MU, MAX_SIZE_MU) * 1e6).round() / 1e6;
    effective_size(tx, label, scale).ok().map(told)
}
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
/// Change text, alignment, typography or pointer line, keeping the point turn.
pub struct Edit {
    /// Label object ID from object-list or object-at.
    pub id: u64,
    /// New text, as label.add takes it; kept when left out.
    #[serde(default)]
    pub text: Option<String>,
    /// In place of all it has: what is left out here goes back to its style's, the size too unless `size` is given.
    #[serde(default)]
    pub overrides: Option<Overrides>,
    /// New alignment: start, centre or end; kept when left out.
    #[serde(default)]
    pub align: Option<Alignment>,
    /// How large the letters are, in map units, as `label.add` takes it and `object.describe` tells it; the other settings
    /// stay. Instead of `overrides.size_scale`, which is times the style's size, not the label's.
    #[serde(default)]
    pub size: Option<f64>,
    /// How wide the halo of ground colour round its letters, their outline, is, as `overrides.halo`; the other settings stay.
    #[serde(default)]
    pub halo: Option<Halo>,
    /// The colour of its outline, `#rrggbb`; "style" for the style's; the other settings stay.
    #[serde(default)]
    pub halo_colour: Option<String>,
    /// The object a pointer line runs to from the label, drawn where the label stands away from
    /// it; 0 takes the line away.
    #[serde(default)]
    pub leader: Option<u64>,
}
impl ParamType for Edit {
    fn check(&self) -> Result<(), ToolError> {
        crate::object::id(self.id)?;
        if let Some(s) = &self.text {
            text(s)?;
        }
        if let Some(o) = &self.overrides {
            o.stored()?.validate().map_err(|e| failed(&e))?;
        }
        if let Some(raw) = self.leader.filter(|&r| r != 0) {
            crate::object::id(raw)?;
        }
        check_size(self.size, self.overrides.as_ref())?;
        own_colour("halo_colour", self.halo_colour.as_deref())?;
        if self.halo_colour.is_some() && self.overrides.as_ref().is_some_and(|o| o.halo_colour.is_some()) {
            return Err(fantasymapcraft_engine::invalid!("halo_colour", "and `overrides.halo_colour` cannot both be given"));
        }
        if let Some(halo) = self.halo {
            if self.overrides.as_ref().is_some_and(|o| o.halo.is_some() || o.bare) {
                return Err(fantasymapcraft_engine::invalid!("halo", "and `overrides.halo` cannot both be given"));
            }
            halo.check()?;
        }
        let outline = self.halo.is_some() || self.halo_colour.is_some();
        if self.text.is_none() && self.overrides.is_none() && self.align.is_none() && self.leader.is_none() && self.size.is_none() && !outline {
            return Err(fantasymapcraft_engine::invalid!("text", "or size, halo, halo_colour, overrides, align or leader must be given"));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
/// Choose another text preset or letter weight for one label or several, keeping their other overrides.
pub struct Restyle {
    /// The label; or several in `ids`.
    #[serde(default)]
    pub id: Option<u64>,
    /// Several labels, in one undo step, instead of `id`.
    #[serde(default)]
    pub ids: Option<Vec<u64>>,
    /// An existing text preset id in the look or loaded packs; the one each has when left out.
    #[serde(default)]
    pub style: Option<String>,
    /// How thick the letters' strokes are: "bold", "heavy", "style" for what the text style gives, or how much thicker than
    /// their font draws them, in ems, 0 to 0.2.
    #[serde(default)]
    pub weight: Option<Weight>,
    /// Whether the letters are drawn without the halo of ground colour the style clears round them, straight on what lies
    /// beneath: for names on ground of another colour.
    #[serde(default)]
    pub bare: Option<bool>,
    /// How wide the halo of ground colour round the letters, their outline, is: "thin", "wide", "style" for the style's, "none" as `bare`, or in ems,
    /// 0.005 to 0.5.
    #[serde(default)]
    pub halo: Option<Halo>,
    /// The colour of its outline, `#rrggbb`; "style" for the style's.
    #[serde(default)]
    pub halo_colour: Option<String>,
    /// `true` is `weight: "bold"`, `false` the text style's weight.
    #[serde(default)]
    pub bold: Option<bool>,
    /// `true` is `weight: "heavy"`, `false` the text style's weight.
    #[serde(default)]
    pub heavy: Option<bool>,
}
/// A halo's width: by name, in ems, or whether there is one.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Halo {
    Cleared(bool),
    Ems(f64),
    Named(NamedHalo),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NamedHalo {
    /// As the look has it, or the map for the name's text style.
    Style,
    Thin,
    Wide,
    None,
}
/// The named widths, in ems: the thin one is no wider than a look gives any name.
pub const THIN_HALO: f64 = 0.02;
pub const WIDE_HALO: f64 = 0.16;
impl Halo {
    /// The label's own width; `None` leaves it to its style, or to none.
    pub(crate) fn width(self) -> Option<f64> {
        match self {
            Halo::Ems(w) => Some(w),
            Halo::Named(NamedHalo::Thin) => Some(THIN_HALO),
            Halo::Named(NamedHalo::Wide) => Some(WIDE_HALO),
            Halo::Cleared(_) | Halo::Named(NamedHalo::Style | NamedHalo::None) => None,
        }
    }
    /// Whether it is none at all.
    fn none(self) -> bool {
        matches!(self, Halo::Cleared(false) | Halo::Named(NamedHalo::None))
    }
    /// As a map stores it for a text style, in thousandths of an em; `None` leaves it to the look.
    pub(crate) fn thousandths(self) -> Option<u16> {
        if self.none() { Some(0) } else { self.width().map(|w| (w * 1000.0).round() as u16) }
    }
    /// Refused, naming the field `halo`, when it is no width.
    pub(crate) fn check(self) -> Result<(), ToolError> {
        let mut asked = LabelOverrides::default();
        self.put(&mut asked);
        asked.validate().map_err(|e| failed(&e))
    }
    /// Lays it over `overrides`, whose halo it replaces.
    fn put(self, overrides: &mut LabelOverrides) {
        overrides.bare = self.none();
        overrides.halo = self.width();
        if overrides.bare {
            overrides.halo_colour = None;
        }
    }
}
/// Whether a label has an outline of its own: another width or colour than its style's, or none.
pub(crate) fn has_own_outline(o: &LabelOverrides) -> bool {
    o.bare || o.halo.is_some() || o.halo_colour.is_some()
}
/// Gives `overrides` an outline `halo` wide in `colour`, each as it is where not given; one with a colour is drawn.
fn outlined(overrides: &mut LabelOverrides, halo: Option<Halo>, colour: Option<Option<[u8; 4]>>) -> Result<(), ToolError> {
    if let Some(halo) = halo {
        halo.put(overrides);
    }
    if let Some(colour) = colour {
        if halo.is_some_and(Halo::none) && colour.is_some() {
            return Err(fantasymapcraft_engine::invalid!("halo_colour", "needs a halo"));
        }
        overrides.bare &= colour.is_none();
        overrides.halo_colour = colour;
    }
    Ok(())
}
/// A letter weight: one by name, or in ems.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Weight {
    Ems(f64),
    Named(NamedWeight),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NamedWeight {
    Style,
    Bold,
    Heavy,
}
/// The named weights, in ems.
pub const BOLD: f64 = 0.04;
pub const HEAVY: f64 = 0.08;
impl Weight {
    /// The label's own weight; `None` leaves it to its style.
    pub(crate) fn stored(self) -> Option<f64> {
        match self {
            Weight::Ems(w) => Some(w),
            Weight::Named(NamedWeight::Style) => None,
            Weight::Named(NamedWeight::Bold) => Some(BOLD),
            Weight::Named(NamedWeight::Heavy) => Some(HEAVY),
        }
    }
}
impl Restyle {
    /// The weight asked for, by whichever of its names; refused when two are given.
    fn weight(&self) -> Result<Option<Weight>, ToolError> {
        let of = |on: Option<bool>, name| on.map(|on| Weight::Named(if on { name } else { NamedWeight::Style }));
        let mut given = [self.weight, of(self.bold, NamedWeight::Bold), of(self.heavy, NamedWeight::Heavy)].into_iter().flatten();
        let weight = given.next();
        if given.next().is_some() {
            return Err(fantasymapcraft_engine::invalid!("weight", "`bold` and `heavy` say the same: give one of them"));
        }
        Ok(weight)
    }
    fn labels(&self) -> Vec<u64> {
        self.id.into_iter().chain(self.ids.iter().flatten().copied()).collect()
    }
}
impl ParamType for Restyle {
    fn check(&self) -> Result<(), ToolError> {
        let labels = self.labels();
        if self.id.is_some() == self.ids.is_some() || labels.is_empty() {
            return Err(fantasymapcraft_engine::invalid!("id", "or `ids` must be given, not both"));
        }
        crate::object::ids(&labels, false)?;
        if let Some(style) = &self.style {
            ItemId::new(style).map_err(|e| failed(&e))?;
        }
        let weight = self.weight()?;
        if self.bare.is_some() && self.halo.is_some() || self.bare == Some(true) && self.halo_colour.is_some() {
            return Err(fantasymapcraft_engine::invalid!("bare", "and `halo` or `halo_colour` cannot both be given"));
        }
        let mut asked = LabelOverrides { weight: weight.and_then(Weight::stored), ..LabelOverrides::default() };
        outlined(&mut asked, self.halo, own_colour("halo_colour", self.halo_colour.as_deref())?)?;
        asked.validate().map_err(|e| failed(&e))?;
        if self.style.is_none() && weight.is_none() && self.bare.is_none() && self.halo.is_none() && self.halo_colour.is_none() {
            return Err(fantasymapcraft_engine::invalid!("style", "`weight`, `halo`, `halo_colour` or `bare` must be given"));
        }
        Ok(())
    }
}
/// Replaces the point or the whole curve anchor, keeping text, style and overrides.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Move {
    /// Label object ID from object-list or object-at.
    pub id: u64,
    /// Where it stands, in map units: `{"point": [x, y]}`, `{"curve": [[x, y], [x, y]]}`, or `{"along": {"id": 7}}` for a street or other route.
    pub anchor: Anchor,
    /// As label.add's: centred on the `curve` however long the name is.
    #[serde(default)]
    pub centred: bool,
}
impl ParamType for Move {
    fn check(&self) -> Result<(), ToolError> {
        crate::object::id(self.id)?;
        check_centred(self.centred, &self.anchor)?;
        self.anchor.check()
    }
}
fn core(map: &Map) -> Result<CoreKind, ToolError> {
    match map.kind() {
        MapKind::World => Ok(CoreKind::WorldNames),
        MapKind::City => Ok(CoreKind::CityNames),
        MapKind::Battle => Ok(CoreKind::BattleNotes),
    }
}
pub(crate) fn style(tx: &Tx<'_>, name: &str) -> Result<RefId, ToolError> {
    let id = ItemId::new(name).map_err(|e| failed(&e))?;
    let look = tx.look()?;
    let lookup = |theme: &Theme| Theme::resolve_id(&[theme], &id).is_some_and(|id| theme.texts.contains_key(id));
    let packs = fantasymapcraft_derive::map_text_packs(tx.map()?, tx.packs(), Some(look));
    let own = packs.iter().find_map(|p| p.look(&look.id).filter(|l| *l == look).and_then(|l| l.theme.as_ref()).and_then(|id| p.theme(id)));
    if !own.is_some_and(lookup) && !packs.iter().any(|p| p.themes().filter(|t| t.modes.contains(&look.mode)).any(lookup)) {
        // Named, so that a caller who guessed can choose one.
        let known = styles(look, &packs).join(", ");
        let detail = fantasymapcraft_base::Message::new(
            "The parameters do not fit this command: `{field}` is not a text style in the look or loaded packages; it may be one of: {styles} (look.text_styles lists them)",
        )
        .with("field", fantasymapcraft_base::Arg::Literal("style".to_owned()))
        .with("styles", fantasymapcraft_base::Arg::Literal(known));
        return Err(ToolError::BadParams { detail });
    }
    RefId::new(name).map_err(|e| failed(&e))
}
/// The text style `id` as [`style`] finds it: the look's own theme's, else the first loaded pack's.
pub(crate) fn text_style(tx: &Tx<'_>, id: &RefId) -> Option<fantasymapcraft_pack::TextStyle> {
    let id = ItemId::new(id.as_str()).ok()?;
    let look = tx.look().ok()?;
    let packs = fantasymapcraft_derive::map_text_packs(tx.map().ok()?, tx.packs(), Some(look));
    text_style_of(look, &packs, &id)
}
/// [`text_style`] of `look` with `packs`.
pub(crate) fn text_style_of(
    look: &fantasymapcraft_pack::Look,
    packs: &[std::sync::Arc<fantasymapcraft_pack::Pack>],
    id: &ItemId,
) -> Option<fantasymapcraft_pack::TextStyle> {
    let own = packs.iter().find_map(|p| p.look(&look.id).filter(|l| *l == look).and_then(|l| l.theme.as_ref()).and_then(|id| p.theme(id)));
    own.into_iter()
        .chain(packs.iter().flat_map(|p| p.themes().filter(|t| t.modes.contains(&look.mode))))
        .find_map(|theme| theme.texts.get(Theme::resolve_id(&[theme], id)?).cloned())
}
/// The colours the look gives the text style `style` on `map`, drawn in `look` with `packs`: its letters', and the light round them.
pub fn style_colours(
    map: &Map,
    look: &fantasymapcraft_pack::Look,
    packs: &[std::sync::Arc<fantasymapcraft_pack::Pack>],
    style: &RefId,
) -> [Option<fantasymapcraft_pack::Colour>; 2] {
    let text = ItemId::new(style.as_str()).ok().and_then(|id| text_style_of(look, &fantasymapcraft_derive::map_text_packs(map, packs, Some(look)), &id));
    let known = fantasymapcraft_derive::map_colours(packs, look, &map.look().overrides);
    let of = |role| known.iter().find(|c| c.role == role).and_then(|c| c.shown());
    [text.as_ref().and_then(|t| of(t.fill)), text.and_then(|t| t.halo).and_then(of)]
}
/// The text styles a label may name under `look` with `packs` (the map's, [`fantasymapcraft_derive::map_packs`]), in the order `label.add` looks them
/// up: the look's own theme's, then each loaded pack's themes of the look's mode, each id once.
/// The editor's Label tool places labels in the first.
pub fn styles(look: &fantasymapcraft_pack::Look, packs: &[std::sync::Arc<fantasymapcraft_pack::Pack>]) -> Vec<String> {
    let own = packs.iter().find_map(|p| p.look(&look.id).filter(|l| *l == look).and_then(|l| l.theme.as_ref()).and_then(|id| p.theme(id)));
    let mut out: Vec<String> = Vec::new();
    for theme in own.into_iter().chain(packs.iter().flat_map(|p| p.themes().filter(|t| t.modes.contains(&look.mode)))) {
        for id in theme.texts.keys() {
            if !out.iter().any(|s| s == id.as_str()) {
                out.push(id.as_str().to_owned());
            }
        }
    }
    out
}
/// The English name of the text style `id`, as a user reads it: the styles our packs give by
/// name, any other by its id's last part (`names.sea-lane` as "Sea lane").
pub fn style_name(id: &str) -> String {
    let known = match id {
        "names.default" => Some("Place"),
        "names.region" => Some("Region"),
        "names.small" => Some("Small place"),
        "names.water" => Some("Water"),
        "rooms.number" => Some("Room number"),
        "rooms.note" => Some("Note"),
        _ => None,
    };
    if let Some(known) = known {
        return known.to_owned();
    }
    let words = id.rsplit_once('.').map_or(id, |(_, last)| last).replace(['_', '-'], " ");
    let mut chars = words.chars();
    chars.next().map(|first| format!("{}{}", first.to_uppercase(), chars.as_str())).unwrap_or_default()
}
fn add_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut set = ReadWriteSet::edits(Keys::of(map.and_then(|m| core(m).ok()).map(Key::Core)), 1);
    set.reads.extend(&parse_params::<Add>(p).map_or(Keys::NONE, |p| p.anchor.reads()));
    set
}
fn move_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut set = edit_deps(p, map);
    set.reads.extend(&parse_params::<Move>(p).map_or(Keys::NONE, |p| p.anchor.reads()));
    set
}
fn edit_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let several = p.get("ids").and_then(Value::as_array).into_iter().flatten();
    ReadWriteSet::edits(line_keys(&p.get("id").into_iter().chain(several).filter_map(Value::as_u64).collect::<Vec<_>>(), map), 0)
}
fn add(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Add>(p)?;
    let map = tx.map()?;
    let core = core(map)?;
    let layer = target_layer(map, core, p.layer)?;
    let origin = LabelAnchor::Point(fantasymapcraft_geom::GridPoint::new(0, 0));
    let named = match &p.style {
        Some(name) => name.clone(),
        None => ordinary_style(tx)?,
    };
    let mut label = Label { text: p.text, style: style(tx, &named)?, anchor: origin, align: p.align.stored(), overrides: p.overrides.stored()?, leader: None };
    let scale = map.effective_scale(layer, true);
    if let Some(size) = p.size {
        resize(tx, &mut label, size, scale)?;
    }
    p.anchor.put(tx, &mut label, scale)?;
    if let Some(offset) = p.overrides.offset_mu {
        label.overrides.offset_mu = offset;
    }
    label.leader = p.leader.map(|raw| pointed(map, raw, None)).transpose()?;
    label.validate().map_err(|e| failed(&e))?;
    let object = tx.allocate()?;
    tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id: object, content: ObjectContent::new("Label", Payload::Label(label)) })?;
    tx.report_id("object", object)?;
    if p.centred {
        carry_on(tx, object)?;
    }
    let mut out = report(tx, object)?;
    out.value["style"] = json!(named);
    Ok(out)
}
/// The text style of a name nobody gave one: `names.default` when the look or its packs have it, else the first there is.
pub(crate) fn ordinary_style(tx: &Tx<'_>) -> Result<String, ToolError> {
    let look = tx.look()?;
    let all = styles(look, &fantasymapcraft_derive::map_text_packs(tx.map()?, tx.packs(), Some(look)));
    let first = all.iter().find(|n| *n == ORDINARY).or_else(|| all.first()).cloned();
    first.ok_or_else(|| ToolError::Failed(fantasymapcraft_base::Message::new("The look and the loaded packages have no text style for a name.")))
}
/// The look's ordinary text style.
const ORDINARY: &str = "names.default";
/// Centres the label `id` on its curve, carried on past both ends where the name is longer.
fn carry_on(tx: &mut Tx<'_>, id: ObjectId) -> Result<(), ToolError> {
    let map = tx.map()?;
    let limits = map.meta().limits;
    let Some(Payload::Label(label)) = map.object(id).map(|o| o.payload()) else { return Ok(()) };
    let LabelAnchor::Curve(points) = &label.anchor else { return Ok(()) };
    let size = effective_size(tx, label, map.effective_scale(crate::object::locate(map, id)?.1.id, true))?;
    // A name off its curve takes more of it than it is long, and never touches its ends.
    let long = name_length(tx, id).unwrap_or_else(|| crate::label_along::width(&label.text, size)) + size + label.overrides.offset_mu.abs();
    let longer = fantasymapcraft_derive::build::label_curve(points, size, &limits).and_then(|c| crate::label_along::carried_on(&c, long, size));
    replace(tx, id.raw(), |_, l| {
        l.align = Align::Centre;
        if let Some(longer) = longer {
            l.anchor = LabelAnchor::Curve(longer);
        }
        Ok(())
    })
    .map(|_| ())
}
/// How long the name of the label `id` is as it is drawn, in map units, written straight; `None` where it draws no letters.
fn name_length(tx: &Tx<'_>, id: ObjectId) -> Option<f64> {
    let mut content = tx.map().ok()?.object(id)?.content().clone();
    let Payload::Label(label) = &mut content.payload else { return None };
    label.anchor = LabelAnchor::Point(*label.anchor.points().first()?);
    (label.overrides.rotation, label.overrides.offset_mu) = (0, 0.0);
    let (_, ink, _) = drawn_alone(tx, id, content).ok()?;
    let ink = ink?;
    Some((ink.max().x - ink.min().x) as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64)
}
fn change(tx: &mut Tx<'_>, raw: u64, f: impl FnOnce(&Tx<'_>, &mut Label) -> Result<(), ToolError>) -> Result<Outcome, ToolError> {
    let id = replace(tx, raw, f)?;
    report(tx, id)
}
fn replace(tx: &mut Tx<'_>, raw: u64, f: impl FnOnce(&Tx<'_>, &mut Label) -> Result<(), ToolError>) -> Result<ObjectId, ToolError> {
    let id = crate::object::id(raw)?;
    let map = tx.map()?;
    crate::symbol::check_unlocked(map, id)?;
    let mut content = map.object(id).ok_or(fantasymapcraft_engine::invalid!("id", "does not exist"))?.content().clone();
    let label = match &mut content.payload {
        Payload::Label(label) => label,
        Payload::Decoration(fantasymapcraft_doc::Decoration::Title(_)) => {
            return Err(fantasymapcraft_engine::invalid!("id", "is the title box: finish.title gives it a weight, a colour and an outline"));
        }
        _ => return Err(fantasymapcraft_engine::invalid!("id", "is not a label")),
    };
    f(tx, label)?;
    label.validate().map_err(|e| failed(&e))?;
    tx.apply(Patch::ObjectReplace { id, content })?;
    Ok(id)
}
/// The object `raw` a label's pointer line runs to: one with a point to reach (a building, a symbol,
/// an area), not the label `own` itself.
fn pointed(map: &Map, raw: u64, own: Option<ObjectId>) -> Result<ObjectId, ToolError> {
    let to = crate::object::id(raw)?;
    if map.object(to).is_none() {
        return Err(fantasymapcraft_engine::invalid!("leader", "names an object the map does not have"));
    }
    if Some(to) == own || fantasymapcraft_doc::finish::place_point(map, to).is_none() {
        return Err(fantasymapcraft_engine::invalid!("leader", "must be a building, a symbol or an area such as a square, for the line to point to"));
    }
    Ok(to)
}
fn edit(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Edit>(p)?;
    let id = crate::object::id(p.id)?;
    let leader = match p.leader {
        Some(0) => Some(None),
        Some(raw) => Some(Some(pointed(tx.map()?, raw, Some(id))?)),
        None => None,
    };
    let colour = own_colour("halo_colour", p.halo_colour.as_deref())?;
    change(tx, p.id, |tx, l| {
        if let Some(leader) = leader {
            l.leader = leader;
        }
        if let Some(text) = p.text {
            l.text = text;
        }
        if let Some(o) = &p.overrides {
            l.overrides = LabelOverrides { rotation: l.overrides.rotation, ..o.stored()? };
        }
        outlined(&mut l.overrides, p.halo, colour)?;
        if let Some(size) = p.size {
            let map = tx.map()?;
            let scale = map.effective_scale(crate::object::locate(map, id)?.1.id, true);
            // A name in the middle of its street stays there.
            let in_street = matches!(l.anchor, LabelAnchor::Curve(_)) && l.overrides.offset_mu == crate::label_along::in_street(effective_size(tx, l, scale)?);
            resize(tx, l, size, scale)?;
            if in_street {
                l.overrides.offset_mu = crate::label_along::in_street(effective_size(tx, l, scale)?);
            }
        }
        if let Some(a) = p.align {
            l.align = a.stored();
        }
        Ok(())
    })
}
/// Takes label `raw`'s own outline away, so it has its style's.
pub(crate) fn follow_style(tx: &mut Tx<'_>, raw: u64) -> Result<(), ToolError> {
    replace(tx, raw, |_, l| outlined(&mut l.overrides, Some(Halo::Named(NamedHalo::Style)), Some(None))).map(|_| ())
}
fn restyle(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Restyle>(p)?;
    let style = p.style.as_deref().map(|name| style(tx, name)).transpose()?;
    let weight = p.weight()?;
    let halo = p.halo.or(p.bare.map(|bare| Halo::Cleared(!bare)));
    let colour = own_colour("halo_colour", p.halo_colour.as_deref())?;
    let mut changed = Vec::new();
    for raw in p.labels() {
        changed.push(replace(tx, raw, |_, l| {
            if let Some(style) = &style {
                l.style = style.clone();
            }
            if let Some(weight) = weight {
                l.overrides.weight = weight.stored();
            }
            outlined(&mut l.overrides, halo, colour)
        })?);
    }
    report_all(tx, &changed)
}
fn move_label(tx: &mut Tx<'_>, _: &Authority, p: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Move>(p)?;
    let id = replace(tx, p.id, |tx, l| {
        let map = tx.map()?;
        let (_, node, _) = crate::object::locate(map, crate::object::id(p.id)?)?;
        p.anchor.put(tx, l, map.effective_scale(node.id, true))?;
        if matches!(l.anchor, LabelAnchor::Curve(_)) {
            l.overrides.rotation = 0;
        }
        Ok(())
    })?;
    if p.centred {
        carry_on(tx, id)?;
    }
    report(tx, id)
}

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "label.add",
        title: "Add label",
        summary: "Places text at a point, along a curve or along a street or road in the Names layer (a Battle map's Notes), as one undo step; with a pointer line to the object it names, if asked. The style's halo clears the ground behind the letters, thinner for smaller letters; `overrides.halo` makes it thin or wide or leaves it out, `overrides.halo_colour` gives it a colour of its own. Without a `style` it is the look's ordinary one, which the answer names. Along a curve the answer says how long the name is (`length`) and how long the curve (`curve_length`), in map units; `centred` makes a short curve long enough.",
        beginner: "Write a name or a note on the map.",
        area: Area::Label,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Add>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: add_deps,
        run: add,
    },
    ToolSpec {
        id: "label.edit",
        title: "Edit label",
        summary: "Changes a label's text, letter size (`size`, in map units), alignment, overrides or pointer line. `overrides` replaces all of them, so an empty one restores its style; to change the size alone give `size`.",
        beginner: "Change what a name says, or how large it is.",
        area: Area::Label,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Edit>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: edit_deps,
        run: edit,
    },
    ToolSpec {
        id: "label.move",
        title: "Move label",
        summary: "Moves a label to another point or curve, or along a street or road, keeping its text and style, as one undo step.",
        beginner: "Put a name somewhere else.",
        area: Area::Label,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Move>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: move_deps,
        run: move_label,
    },
    ToolSpec {
        id: "label.restyle",
        title: "Restyle label",
        summary: "Chooses a look or pack text style, a letter weight (`weight`: bold, heavy) or how wide the halo round the letters is (`halo`, their outline: thin, wide, none, style) and in what colour (`halo_colour`) for one label or several, keeping their other overrides, as one undo step.",
        beginner: "Give names another style, weight or outline.",
        area: Area::Label,
        modes: ModeSet::ALL,
        effects: Effects::EDITS,
        params: Params::of::<Restyle>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: edit_deps,
        run: restyle,
    },
];

// Use the drawing path for warnings too: settings held to layout limits and missing glyphs
// must be reported to command callers, just as previews and exports report them.
/// The warnings, naming `id`, and whether its letters lie past the page's edge.
fn checked_notices(tx: &Tx<'_>, id: fantasymapcraft_base::ObjectId) -> Result<(Vec<Notice>, bool), ToolError> {
    let content = tx.map()?.object(id).ok_or(fantasymapcraft_engine::invalid!("id", "does not exist"))?.content().clone();
    let (notices, ink, shown) = drawn_alone(tx, id, content)?;
    let page = tx.map()?.meta().extent;
    Ok((notices, shown && ink.is_some_and(|ink| !(page.contains(ink.min()) && page.contains(ink.max())))))
}
/// `content`, the label `id` as it is or might be, drawn alone where `id` lies in the layers: the warnings, the bounds of its letters, and
/// whether it shows at all there.
pub(crate) fn drawn_alone(tx: &Tx<'_>, id: ObjectId, content: ObjectContent) -> Result<(Vec<Notice>, Option<fantasymapcraft_geom::GridRect>, bool), ToolError> {
    use fantasymapcraft_derive::{Budget, InOrder, Lod, Partition, View, Work, build_display_list};
    let source = tx.map()?;
    let Payload::Label(label) = &content.payload else {
        return Err(fantasymapcraft_engine::invalid!("id", "is not a label"));
    };
    let (source_core, source_node, _) = crate::object::locate(source, id)?;
    let size = effective_size(tx, label, source.effective_scale(source_node.id, true))?;
    let pad = ((size * (label.text.len() as f64 + 2.0) * 4.0 + label.overrides.offset_mu.abs()) * fantasymapcraft_base::QUANTA_PER_MU as f64).ceil() as i64;
    let anchor =
        fantasymapcraft_geom::GridRect::bounding(label.anchor.points().iter().copied()).ok_or(fantasymapcraft_engine::invalid!("anchor", "is empty"))?;
    let lo = anchor.min();
    let hi = anchor.max();
    let reach = fantasymapcraft_geom::GridRect::new(
        fantasymapcraft_geom::GridPoint::new(lo.x.saturating_sub(pad), lo.y.saturating_sub(pad)),
        fantasymapcraft_geom::GridPoint::new(hi.x.saturating_add(pad), hi.y.saturating_add(pad)),
    );
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let mut map = Map::new(source.meta().clone(), &mut bk).and_then(|m| m.with_settings(source.settings().clone())).map_err(|e| failed(&e))?;
    // Keep the source's bounded size chain in this isolated warning preview too.
    let mut ancestors = Vec::new();
    // Whether the label shows at all where it is: its core layer, its own layer and every group above it.
    let mut shown = source_core.visible && source_node.visible && source_node.opacity > 0;
    let mut at = source_node.parent.and_then(|id| source_core.node(id));
    for _ in 0..fantasymapcraft_doc::layer::MAX_GROUP_DEPTH {
        let Some(node) = at else { break };
        shown &= node.visible && node.opacity > 0;
        ancestors.push(node);
        at = node.parent.and_then(|id| source_core.node(id));
    }
    let mut parent = None;
    for node in ancestors.into_iter().rev() {
        let (next, group) = map.with_new_node(source_core.kind, parent, &node.name, true, &mut bk).map_err(|e| failed(&e))?;
        map = next.with_node_size_multiplier(group, node.size_multiplier).map_err(|e| failed(&e))?;
        parent = Some(group);
    }
    let (map, layer) = map.with_new_node(source_core.kind, parent, &source_node.name, false, &mut bk).map_err(|e| failed(&e))?;
    let map = map.with_node_size_multiplier(layer, source_node.size_multiplier).map_err(|e| failed(&e))?;
    let (map, _) = map.with_new_object(source_core.kind, Some(layer), content, &mut bk).map_err(|e| failed(&e))?;
    let mut work = Work::new(Budget::default(), tx.cancel(), tx.progress());
    let built = build_display_list(
        View { id: tx.view(), map: &map, packs: tx.packs(), fonts: tx.fonts().map_err(|e| failed(&e))?, workers: &InOrder },
        tx.look()?,
        Lod::FULL,
        reach,
        &Partition::none(),
        &mut work,
    )
    .map_err(|e| failed(&e))?;
    let mut notices: Vec<Notice> = built
        .notices
        .into_iter()
        .filter(|n| {
            matches!(
                n,
                Notice::NoFonts { .. }
                    | Notice::MissingFont { .. }
                    | Notice::BlankLabels { .. }
                    | Notice::LabelsPlainer { .. }
                    | Notice::LabelWarnings { .. }
                    | Notice::LowContrast { .. }
                    | Notice::Undrawable { what: fantasymapcraft_doc::PayloadKind::Label, .. }
            )
        })
        .collect();
    // The label has another id on the map made for this.
    for n in &mut notices {
        if let Notice::LabelsPlainer { labels, .. } | Notice::LabelWarnings { labels, .. } = n {
            labels.iter_mut().for_each(|l| l.id = id);
        }
    }
    Ok((notices, glyph_bounds(built.list.items()), shown))
}

/// The bounds of the letters among `items`, groups looked into.
fn glyph_bounds(items: &[fantasymapcraft_derive::Item]) -> Option<fantasymapcraft_geom::GridRect> {
    use fantasymapcraft_derive::Item;
    items.iter().fold(None, |acc, item| {
        let next = match item {
            Item::Glyphs { run } => run.ink().bounds(),
            Item::Group { items, .. } => glyph_bounds(items),
            Item::Path { .. } | Item::Instance { .. } => None,
        };
        match (acc, next) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        }
    })
}
pub(crate) fn report(tx: &Tx<'_>, id: fantasymapcraft_base::ObjectId) -> Result<Outcome, ToolError> {
    let mut outcome = report_all(tx, &[id])?;
    let map = tx.map()?;
    if let Some(Payload::Label(label)) = map.object(id).map(|o| o.payload())
        && let Some(size) = drawn_size(tx, label, map.effective_scale(crate::object::locate(map, id)?.1.id, true))
    {
        outcome.value["size"] = json!(size);
        if let LabelAnchor::Curve(points) = &label.anchor
            && let Some(curve) = fantasymapcraft_derive::build::label_curve(points, size, &map.meta().limits)
            && let Some(length) = name_length(tx, id)
        {
            outcome.value["length"] = json!(length);
            outcome.value["curve_length"] = json!(crate::label_along::course_length(&curve));
        }
    }
    Ok(outcome)
}
/// What drawing the labels `ids` would warn of, each warning once, naming those it is about as a drawing of the map does.
fn report_all(tx: &Tx<'_>, ids: &[ObjectId]) -> Result<Outcome, ToolError> {
    use fantasymapcraft_base::{Explain, Message};
    let (mut found, mut cut, mut unchecked) = (Vec::<Notice>::new(), false, false);
    for &id in ids {
        let Ok((of, past)) = checked_notices(tx, id) else {
            unchecked = true;
            continue;
        };
        cut |= past;
        for notice in of {
            if found.contains(&notice) {
                continue;
            }
            let same = found.iter_mut().find_map(|f| match (f, &notice) {
                (Notice::LabelsPlainer { layer, count, labels, .. }, Notice::LabelsPlainer { layer: l, labels: more, .. })
                | (Notice::LabelWarnings { layer, count, labels, .. }, Notice::LabelWarnings { layer: l, labels: more, .. })
                    if layer == l =>
                {
                    Some((count, labels, more))
                }
                _ => None,
            });
            match same {
                Some((count, labels, more)) => {
                    *count = count.saturating_add(1);
                    labels.extend(more.iter().cloned());
                    labels.truncate(fantasymapcraft_derive::MAX_NAMED);
                }
                None => found.push(notice),
            }
        }
    }
    let mut notices: Vec<Message> = found.iter().map(Explain::message).collect();
    if cut {
        notices.push(Message::new("The name reaches past the edge of the page, where it is cut off."));
    }
    if unchecked {
        notices.push(Message::new("The label was edited, but its drawing warnings could not be checked."));
    }
    let mut out = Outcome::value(json!({ "notices": notices.iter().map(|n| n.english()).collect::<Vec<_>>() }));
    out.notices = notices;
    Ok(out)
}

/// Effective em through the same style lookup used by label commands and drawing.
pub(crate) fn effective_size(tx: &Tx<'_>, label: &Label, scale: f64) -> Result<f64, ToolError> {
    let look = tx.look()?;
    let packs = fantasymapcraft_derive::map_text_packs(tx.map()?, tx.packs(), Some(look));
    letters_size(look, &packs, label, scale)
}

/// [`effective_size`] in `look` with `packs`, the map's.
pub(crate) fn letters_size(
    look: &fantasymapcraft_pack::Look,
    packs: &[std::sync::Arc<fantasymapcraft_pack::Pack>],
    label: &Label,
    scale: f64,
) -> Result<f64, ToolError> {
    let style_id = ItemId::new(label.style.as_str()).map_err(|e| failed(&e))?;
    let lookup = |theme: &Theme| Theme::resolve_id(&[theme], &style_id).and_then(|id| theme.texts.get(id)).cloned();
    let own = packs.iter().find_map(|p| p.look(&look.id).filter(|l| *l == look).and_then(|l| l.theme.as_ref()).and_then(|id| p.theme(id)));
    let style = own.and_then(lookup).or_else(|| packs.iter().find_map(|p| p.themes().filter(|t| t.modes.contains(&look.mode)).find_map(lookup)));
    Ok(style.map_or(1.0, |s| s.size) * label.overrides.size_scale.unwrap_or(1.0) * scale)
}
