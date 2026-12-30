//! Labels (R5-TE2; HP-07; N-W-13, N-S-11): each stored [`Label`] laid out by `text` with the faces
//! the caller passes in ([`Fonts`]) and drawn as one [`Item::Glyphs`] run in its object's group,
//! its halo beneath every label's glyphs of the layer.
//!
//! **Style.** A label names its text style by id. It resolves in the look's theme (in the loaded
//! pack that holds the look, its aliases followed), else in the packs the map names to fill it
//! ([`super::pack_order`]), each one's themes of the map's mode in id order: the first that has it. Its text and halo roles are painted from the look's
//! palette, else from the palette of the style's own pack for the mode (the first by id); a role
//! painted with a pattern in its print grey until patterns are drawn (`crate::pattern_grey`),
//! reported ([`Notice::PatternGrey`]). A style no one has, or whose text colour no palette gives,
//! draws nothing and is reported ([`Notice::Undrawable`]).
//!
//! **Fonts are an input** ([`Fonts`], on the [`super::View`]): faces registered with their family
//! and version, keyed by the SHA-256 of their bytes, so a style's `{family, version, sha256}` names
//! exactly one face. Every face of a style's fallback chain must be there: a label whose style
//! names faces that were not given draws nothing and is reported, every missing face named in the
//! one notice ([`Notice::MissingFont`]), never drawn in another face. The host supplies the session's fonts; with no faces at all the notice says the host has none yet
//! ([`Notice::NoFonts`]).
//!
//! **Layout** (`text`, on the grid before it enters the list, E5.4). Size: the style's (map
//! units) times the label's scale; tracking: the label's letter spacing, else the style's spacing
//! over the size; the style's case applied first. A point label is placed by its alignment and
//! raised by its offset; a curve label follows its curve, smoothed here (a quadratic B-spline
//! through the midpoints of the stored points, flattened canonically by `geom` within
//! [`SMOOTHING_EM`] of the size, at most [`MAX_CURVE_SAMPLES`] points), set off it by its offset.
//! `text` flips a curve drawn right to left so the label reads upright, and a positive offset then
//! raises it above the line as it reads. The document stores wider ranges than `text` takes: a
//! size, letter spacing or curve offset past `text`'s is held to it, and the label is drawn plainer
//! and reported ([`Notice::LabelsPlainer`]), never left out. What `text` still refuses (a curve too
//! long to sample, too much text) is reported by name ([`Notice::Undrawable`]); a label of spaces
//! only draws nothing and is reported ([`Notice::BlankLabels`]). What `text` warns of (missing glyphs, a curve too tight, overflow) is
//! reported as [`Notice::LabelWarnings`]; the upright flip is the label reading as it should and is
//! not. A label that asks to read the other way along its curve (`flip`) reads so, upside down.
//!
//! **Halos.** How wide one is: the label's own in ems, else the map's for its text style, else the style's, whose width (map
//! units) is meant for letters of the style's own size: smaller ones have it in proportion, larger ones as wide as that and no
//! wider ([`halo_ems`]); at most `text`'s [`MAX_HALO`] (a wider one is narrowed, reported). Its colour likewise: the label's own,
//! the map's for its style, or the style's; one that would be the look's sea colour round a name that stands on land is
//! the colour of the ground there, a biome's among them ([`on_land`]; N212): the letters are clear of lines and symbols, and nothing else shows.
//! Each label's halo is a filled path in that colour, in a group of its own (the label's object) placed with every other halo of the
//! layer where the layer's first label is: every halo beneath every label's glyphs, so a halo never
//! covers a neighbour's letters. A halo whose colour no palette gives is left out, reported. A
//! style whose text on its halo is below [`MIN_CONTRAST`] (WCAG 2, R4's E7 and AGENTS.md rule 21; a
//! translucent halo over the worse of a white and a black ground) is reported
//! ([`Notice::LowContrast`]) when a label of it is drawn with its halo; it is drawn as styled. A name on bare ground is not judged, nor
//! one whose halo is the ground's colour there.
//!
//! **Bounds.** Every label is laid out with [`budget`]: `text` checks its bytes, lines, clusters,
//! curve points and glyph vertices before the work; a curve's smoothing is bounded by
//! [`MAX_CURVE_SAMPLES`] before each piece is sampled (`geom` counts its steps first). A step per
//! byte and anchor point is charged before a label is laid out, one per smoothed point before its
//! layout, and its vertices before they are drawn.
//!
//! **Culling.** A label is kept when its bounds (its footprint and its halo: `text::Layout::bounds`)
//! meet the region, so a label whose halo alone reaches in is drawn. Labels are laid out before they
//! are culled, as painted objects are evaluated (per-object caching is #159's); what is drawn
//! plainer or with a warning is reported only by a build whose region the label meets, so a canvas
//! tile reports the labels it shows. A label that cannot be laid out at all is reported by every
//! build.
//!
//! **Status** (moved from the card). Not drawn: a label asking to read the other way along its
//! curve (drawn upright, reported), patterns (patterned text is drawn in its print grey, reported,
//! #216), collision avoidance, labels bound to objects; every build lays out every label (#159).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::{Explain, Mu, ObjectId, QUANTA_PER_MU, blake3};
use fantasymapcraft_doc::{CoreKind, Label, LabelAnchor, PayloadKind};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding, disc, flatten_quadratic};
use fantasymapcraft_pack::{Colour, FontRef, ItemId, LabelClass, Pack, Paint as PackPaint, Palette, Role as PaintRole, Sha256, TextCase, Theme, palette_for};
use fantasymapcraft_text::{
    Align, Anchor, Face, FontSet, LayoutWarning, MAX_HALO, MAX_OFFSET, MAX_SIZE_MU, MAX_TRACKING, MAX_WEIGHT, MIN_SIZE_MU, MIN_TRACKING, TextBudget, TextStyle,
    layout,
};

use super::plumbing::{Cx, Layer, Notes, group, mode_of, steps, vertices};
use super::{MAX_NAMED, NamedLabel, Notice};
use crate::list::{GlyphRun, Item, Paint, PathStyle};
use crate::{DeriveError, Work};

/// The most faces a [`Fonts`] holds.
pub const MAX_FONTS: usize = 256;
/// The most points a curve label's smoothed curve may have.
pub const MAX_CURVE_SAMPLES: usize = 4096;
/// How closely a curve label's smoothed curve is flattened, in ems of its size.
pub const SMOOTHING_EM: f64 = 0.02;
/// The least contrast a style's text and halo colours keep (WCAG 2, AGENTS.md rule 21).
pub const MIN_CONTRAST: f64 = 4.5;

/// The faces labels may be drawn in, each by its family, version and the SHA-256 of its bytes (the
/// identity a text style names, `pack::FontRef`). The caller supplies them (tests and hosts from
/// craft-fonts until R4-FN1; rule 25: no font files here); nothing is looked up.
#[derive(Debug, Default)]
pub struct Fonts {
    faces: BTreeMap<(String, ItemId, [u8; 32]), Arc<Face>>,
}

static NO_FONTS: Fonts = Fonts { faces: BTreeMap::new() };

impl Fonts {
    pub fn new() -> Self {
        Self::default()
    }

    /// No faces: every label is reported for its missing face.
    pub fn none() -> &'static Fonts {
        &NO_FONTS
    }

    /// Adds the face in `bytes` (the first of a collection) as `family` at `version`, and returns
    /// the reference a style names it by. Refused when the bytes are not a font `text` reads, the
    /// family name is empty or over 256 bytes, or past [`MAX_FONTS`] faces.
    pub fn add(&mut self, family: &str, version: ItemId, bytes: Vec<u8>) -> Result<FontRef, DeriveError> {
        let sha256 = Sha256::of(&bytes).0;
        self.insert(family, version, sha256, Face::new(bytes, 0)?)
    }

    /// As [`Fonts::add`], for bytes that live as long as the program (compiled-in faces).
    pub fn add_static(&mut self, family: &str, version: ItemId, bytes: &'static [u8]) -> Result<FontRef, DeriveError> {
        let sha256 = Sha256::of(bytes).0;
        self.insert(family, version, sha256, Face::from_static(bytes, 0)?)
    }

    fn insert(&mut self, family: &str, version: ItemId, sha256: [u8; 32], face: Face) -> Result<FontRef, DeriveError> {
        let font = FontRef { family: family.to_owned(), version, sha256 };
        font.validate()?;
        if self.faces.len() >= MAX_FONTS {
            return Err(DeriveError::TooMany { field: "fonts", max: steps(MAX_FONTS) });
        }
        self.faces.insert((font.family.clone(), font.version.clone(), sha256), Arc::new(face));
        Ok(font)
    }

    /// The face `font` names, if it was given.
    pub(crate) fn get(&self, font: &FontRef) -> Option<&Arc<Face>> {
        self.faces.get(&(font.family.clone(), font.version.clone(), font.sha256))
    }

    /// Whether no faces were supplied (including an empty host input).
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// A digest of every face's identity, in order: the display list's cache key names the fonts.
    pub fn digest(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new_derive_key(b"fantasymapcraft derive fonts v1");
        h.update(&steps(self.faces.len()).to_le_bytes());
        for (family, version, sha) in self.faces.keys() {
            h.update(&steps(family.len()).to_le_bytes()).update(family.as_bytes());
            h.update(&steps(version.as_str().len()).to_le_bytes()).update(version.as_str().as_bytes()).update(sha);
        }
        h.finalize()
    }
}

/// The budget every label is laid out with: room for a stored label's text in any case, its
/// lines and clusters, and a smoothed curve.
pub(crate) fn budget() -> TextBudget {
    TextBudget {
        max_text_bytes: 4 * fantasymapcraft_doc::label::MAX_LABEL_TEXT as usize,
        max_lines: 64,
        max_clusters: 2048,
        max_curve_points: MAX_CURVE_SAMPLES,
        ..TextBudget::default()
    }
}

/// A style as one build draws it.
#[derive(Debug)]
struct Style {
    text: fantasymapcraft_pack::TextStyle,
    /// Whether it is the look's style for room numbers: text at a point in it stands on a disc.
    number: bool,
    /// The faces, or every one not given (`family version`, comma separated).
    fonts: Result<FontSet, String>,
    /// The text colour, or why there is none.
    fill: Result<Colour, String>,
    /// The halo colour (or why there is none), when the style has a halo.
    halo: Option<Result<Colour, String>>,
    /// The text and halo roles drawn in their print grey for want of a pattern, when they are:
    /// reported only by a label that draws its glyphs, or its halo.
    fill_grey: Option<PaintRole>,
    halo_grey: Option<PaintRole>,
    /// The text's contrast with its halo in hundredths, when below [`MIN_CONTRAST`].
    low_contrast: Option<u32>,
}

/// Labels something is told of: how many, the first's reason, and the first few of them.
#[derive(Clone, Debug, Default)]
struct Told {
    count: u64,
    reason: String,
    labels: Vec<NamedLabel>,
}

impl Told {
    fn add(&mut self, id: ObjectId, label: &Label, why: String, trouble: super::Trouble) {
        if self.count == 0 {
            self.reason = why;
        }
        self.count = self.count.saturating_add(1);
        // A title box's two lines are one object.
        if self.labels.len() < MAX_NAMED && self.labels.iter().all(|l| l.id != id) {
            self.labels.push(NamedLabel::of(id, &label.text, trouble));
        }
    }
}

/// What a build has found of labels so far.
#[derive(Debug, Default)]
pub(super) struct State {
    /// Each style named, resolved once (`None`: no theme has it).
    styles: BTreeMap<String, Option<Arc<Style>>>,
    /// The packs (their indexes) asked for those styles: the ones that gave them, and those before them.
    packs: BTreeSet<usize>,
    /// Per layer and set of missing faces (`family version`, comma separated): how many labels it leaves
    /// undrawn.
    missing_fonts: BTreeMap<(CoreKind, String), u64>,
    /// Per layer: labels not drawn because the host gave no faces at all.
    no_fonts: BTreeMap<CoreKind, u64>,
    /// Per layer: labels whose text has nothing to draw (spaces only).
    blank: BTreeMap<CoreKind, u64>,
    /// Per layer: labels drawn plainer than their style asks, and the first reason.
    plainer: BTreeMap<CoreKind, Told>,
    /// Per layer: labels drawn with a warning from `text`, and the first.
    warned: BTreeMap<CoreKind, Told>,
    /// Per layer: styles whose text and halo colours are below [`MIN_CONTRAST`], with the ratio in hundredths.
    low_contrast: BTreeMap<(CoreKind, String), u32>,
    /// Text and halo roles painted with a pattern, drawn in their print grey.
    greyed: BTreeSet<PaintRole>,
}

impl State {
    /// The reports of the labels drawn, without the styles kept between them.
    pub(super) fn reports(&self) -> State {
        State {
            styles: BTreeMap::new(),
            packs: BTreeSet::new(),
            missing_fonts: self.missing_fonts.clone(),
            no_fonts: self.no_fonts.clone(),
            blank: self.blank.clone(),
            plainer: self.plainer.clone(),
            warned: self.warned.clone(),
            low_contrast: self.low_contrast.clone(),
            greyed: self.greyed.clone(),
        }
    }

    /// Back to the reports `before` ([`super::plumbing::Notes::back_to`]).
    pub(super) fn back_to(&mut self, before: State) {
        let (styles, packs) = (std::mem::take(&mut self.styles), std::mem::take(&mut self.packs));
        *self = State { styles, packs, ..before };
    }

    /// The packs (their indexes) asked for a text style.
    pub(super) fn style_packs(&self) -> &BTreeSet<usize> {
        &self.packs
    }

    /// What this build reports of labels.
    pub(super) fn notices(&self) -> impl Iterator<Item = Notice> + '_ {
        let none = self.no_fonts.iter().map(|(&layer, &count)| Notice::NoFonts { layer, count });
        let missing = self.missing_fonts.iter().map(|((layer, font), &count)| Notice::MissingFont { layer: *layer, font: font.clone(), count });
        let blank = self.blank.iter().map(|(&layer, &count)| Notice::BlankLabels { layer, count });
        let plainer =
            self.plainer.iter().map(|(&layer, t)| Notice::LabelsPlainer { layer, count: t.count, reason: t.reason.clone(), labels: t.labels.clone() });
        let warned = self.warned.iter().map(|(&layer, t)| Notice::LabelWarnings { layer, count: t.count, reason: t.reason.clone(), labels: t.labels.clone() });
        let contrast = self.low_contrast.iter().map(|((layer, style), &hundredths)| Notice::LowContrast { layer: *layer, style: style.clone(), hundredths });
        let greyed = self.greyed.iter().map(|&role| Notice::PatternGrey { role });
        none.chain(missing).chain(blank).chain(plainer).chain(warned).chain(contrast).chain(greyed)
    }
}

/// The theme that has the text style `id`, with its pack (see the [module](self) docs), and whether it is the style that
/// theme sets room numbers in.
fn find<'a>(cx: &Cx<'a, '_>, id: &ItemId) -> Option<(&'a fantasymapcraft_pack::TextStyle, bool, &'a Arc<Pack>)> {
    // Only a Battle map's numbers stand on discs: a theme may share its styles with other kinds of map.
    let battle = cx.map.kind() == fantasymapcraft_doc::MapKind::Battle;
    let lookup = |theme: &'a Theme| {
        let at = Theme::resolve_id(&[theme], id)?;
        let number = theme.label_classes.get(&LabelClass::RoomNumber).and_then(|n| Theme::resolve_id(&[theme], n));
        Some((theme.texts.get(at)?, battle && number == Some(at)))
    };
    if let Some((theme, pack)) = cx.look_theme
        && let Some((style, number)) = lookup(theme)
    {
        return Some((style, number, pack));
    }
    let mode = mode_of(cx.map.kind());
    cx.texts
        .order
        .iter()
        .filter_map(|&i| cx.packs.get(i))
        .find_map(|pack| pack.themes().filter(|t| t.modes.contains(&mode)).find_map(lookup).map(|(s, n)| (s, n, pack)))
}

/// Whether a name in the text style `id` is in plain letters, or none, for want of the pack that ends the asking.
pub(super) fn wants_a_pack(cx: &Cx<'_, '_>, id: &str) -> bool {
    cx.texts.gap.is_some() && ItemId::new(id).ok().is_none_or(|id| find(cx, &id).is_none())
}

/// The pack of the program's own plain letters, and their style in it: what a name is in where the pack its style is from is not here.
const PLAIN: (&str, &str) = ("basics", "names.default");

/// The program's own plain letters, for a map that wants a pack.
fn plain<'a>(cx: &Cx<'a, '_>) -> Option<(&'a fantasymapcraft_pack::TextStyle, bool, &'a Arc<Pack>)> {
    let (id, mode) = (ItemId::new(PLAIN.1).ok().filter(|_| cx.texts.gap.is_some())?, mode_of(cx.map.kind()));
    let pack = cx.packs.iter().find(|p| p.manifest().id.as_str() == PLAIN.0)?;
    let style = pack.themes().filter(|t| t.modes.contains(&mode)).find_map(|t| t.texts.get(Theme::resolve_id(&[t], &id)?))?;
    Some((style, false, pack))
}

/// The colour `role` is painted in: the look's palette, else `own`; a pattern's print grey, the
/// role then given back with it, to be reported where it is drawn.
fn colour(role: PaintRole, look: Option<&Palette>, own: Option<&Palette>) -> Result<(Colour, Option<PaintRole>), String> {
    let painted = palette_for(role, look, own).and_then(|(p, _)| p.paint(role).map(|paint| (p, paint)));
    match painted {
        Some((_, PackPaint::Colour(c))) => Ok((*c, None)),
        Some((p, PackPaint::Pattern(_))) => match crate::pattern_grey(p, role) {
            Some(grey) => Ok((grey, Some(role))),
            None => Err(format!("its colour {} is a pattern with no print grey", role.as_str())),
        },
        None => Err(format!("the look has no colour for {}", role.as_str())),
    }
}

/// The style `id` as this build draws it, resolved once.
fn style(cx: &Cx<'_, '_>, state: &mut State, id: &str) -> Option<Arc<Style>> {
    if let Some(s) = state.styles.get(id) {
        return s.clone();
    }
    let resolved = ItemId::new(id).ok().and_then(|item| find(cx, &item)).or_else(|| plain(cx)).map(|(text, number, pack)| {
        let mode = mode_of(cx.map.kind());
        let own = pack.palettes().find(|p| p.mode == mode);
        cx.texts.add_asked(&mut state.packs, cx.packs.iter().position(|p| Arc::ptr_eq(p, pack)));
        let mut faces = Vec::with_capacity(text.fonts.len());
        let mut missing = Vec::new();
        for f in &text.fonts {
            match cx.fonts.get(f) {
                Some(face) => faces.push(Arc::clone(face)),
                None => missing.push(format!("{} {}", f.family, f.version)),
            }
        }
        let fonts = if missing.is_empty() { FontSet::new(faces).map_err(|e| e.message().english()) } else { Err(missing.join(", ")) };
        let fill = colour(text.fill, cx.palette, own);
        let halo = text.halo.map(|role| colour(role, cx.palette, own));
        let fill_grey = fill.as_ref().ok().and_then(|&(_, g)| g);
        let halo_grey = halo.as_ref().and_then(|h| h.as_ref().ok()).and_then(|&(_, g)| g);
        let fill = fill.map(|(c, _)| c);
        let halo = halo.map(|h| h.map(|(c, _)| c));
        // Only a halo that is drawn is checked (one with no width is not).
        let low_contrast = match (&fill, &halo) {
            (Ok(f), Some(Ok(h))) if text.halo_width > 0.0 => low(*f, *h),
            _ => None,
        };
        Arc::new(Style { text: text.clone(), number, fonts, fill, halo, fill_grey, halo_grey, low_contrast })
    });
    state.styles.insert(id.to_owned(), resolved.clone());
    resolved
}

/// The size, in map units at the names' `scale`, and the colour of text in the style `id`, for
/// what is drawn to go with its text (a scale bar); why there is none.
pub(super) fn size_and_ink(cx: &Cx<'_, '_>, state: &mut State, id: &str, scale: f64) -> Result<(f64, Colour), String> {
    let style = style(cx, state, id).ok_or_else(|| format!("its text style {id} is not in the look or the loaded packs"))?;
    Ok(((style.text.size * scale).clamp(MIN_SIZE_MU, MAX_SIZE_MU), style.fill.clone()?))
}

/// The size of text in the style `id`, in map units, before any scale: a size of its own is a
/// label's in shares of this.
pub(super) fn own_size(cx: &Cx<'_, '_>, state: &mut State, id: &str) -> Option<f64> {
    style(cx, state, id).map(|s| s.text.size)
}

/// One character's outline in the style `id`'s faces, `size_mu` tall, laid out about (0, 0): what is
/// drawn many times over is laid out once. Why there is none.
pub(super) fn ink_of(cx: &Cx<'_, '_>, state: &mut State, id: &str, character: char, size_mu: f64) -> Result<MultiPolygon, String> {
    let style = style(cx, state, id).ok_or_else(|| format!("its text style {id} is not in the look or the loaded packs"))?;
    let fonts = match &style.fonts {
        Ok(fonts) => fonts,
        Err(_) if cx.fonts.is_empty() => return Err("no fonts are loaded".to_owned()),
        Err(missing) => return Err(format!("the font {missing} is not loaded")),
    };
    let set = TextStyle { size: Mu(size_mu.clamp(MIN_SIZE_MU, MAX_SIZE_MU)), align: Align::Centre, ..TextStyle::default() };
    // A digit in a cell needs no finer outline: there may be tens of thousands.
    let coarse = TextBudget { tolerance_em: 0.02, ..budget() };
    let laid = layout(character.encode_utf8(&mut [0; 4]), &set, fonts, &Anchor::Point(GridPoint::new(0, 0)), &cx.limits, &coarse);
    laid.map(|l| l.ink).map_err(|e| e.message().english())
}

/// The space the style `id` sets between its letters, in its own size: what keeps text drawn at
/// another size the same text smaller or larger.
pub(super) fn spacing(cx: &Cx<'_, '_>, state: &mut State, id: &str) -> Option<f64> {
    style(cx, state, id).map(|s| s.text.spacing / s.text.size)
}

/// The halo colour of text style `id`, when it has one: the light its text is set to be read on.
pub(super) fn halo_colour(cx: &Cx<'_, '_>, state: &mut State, id: &str) -> Option<Colour> {
    style(cx, state, id).and_then(|s| s.halo.clone()).and_then(Result::ok)
}

/// The look's colour for `role`, when it has one.
pub(super) fn role_colour(role: PaintRole, look: Option<&Palette>) -> Option<Colour> {
    colour(role, look, None).ok().map(|(c, _)| c)
}

/// Draws one label of the layer `lay` (see the [module](self) docs).
/// Draws `label` (object `id`) and its pointer line, if it has one; the bounds of its text as laid
/// out, whether or not this tile shows it (what a key sizes its panel by), `None` where it draws
/// nothing.
pub(super) fn draw(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    lay: &mut Layer,
    work: &mut Work<'_>,
    id: ObjectId,
    label: &Label,
) -> Result<Option<GridRect>, DeriveError> {
    draw_on(cx, notes, lay, work, id, label, Stand::Map)
}

/// The halo of `width` map units that a style of `size` gives its letters, in ems of letters drawn at `drawn`, where names are drawn
/// at `scale`: the same share of letters up to the style's own size, and no wider on the map for larger ones.
pub fn halo_ems(width: f64, size: f64, scale: f64, drawn: f64) -> f64 {
    width / size * (size * scale / drawn).min(1.0)
}

/// Where a label is drawn, and so what goes with its letters.
#[derive(Clone, Copy, Debug)]
pub(super) enum Stand {
    /// On the map: with its halo and its pointer line.
    Map,
    /// By itself, its letters only: no halo, and no pointer line, which is found by whether what it points to is shown, a walk of
    /// the whole map.
    Alone,
    /// On a panel of the colour `light`, in `ink` or its style's: with a halo only of its own, drawn over the panel.
    Panel { ink: Option<Colour>, light: Colour },
}

/// As [`draw`], standing as `stand` says.
pub(super) fn draw_on(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    lay: &mut Layer,
    work: &mut Work<'_>,
    id: ObjectId,
    label: &Label,
    stand: Stand,
) -> Result<Option<GridRect>, DeriveError> {
    work.spend(steps(label.text.len()).saturating_add(steps(label.anchor.points().len())))?;
    let layer = lay.kind;
    let undrawable = |notes: &mut Notes<'_>, why: String| notes.lines.undrawable(layer, PayloadKind::Label, || why);
    let Some(style) = style(cx, &mut notes.labels, label.style.as_str()) else {
        undrawable(notes, format!("its text style {} is not in the look or the loaded packs", label.style.as_str()));
        return Ok(None);
    };
    let fonts = match &style.fonts {
        Ok(f) => f,
        Err(_) if cx.fonts.is_empty() => {
            let n = notes.labels.no_fonts.entry(layer).or_default();
            *n = n.saturating_add(1);
            return Ok(None);
        }
        Err(font) => {
            let n = notes.labels.missing_fonts.entry((layer, font.clone())).or_default();
            *n = n.saturating_add(1);
            return Ok(None);
        }
    };
    let on_map = matches!(stand, Stand::Map);
    let fill = match (stand, &style.fill) {
        (Stand::Panel { ink: Some(own), .. }, _) => own,
        (_, Ok(c)) => *c,
        (_, Err(why)) => {
            undrawable(notes, why.clone());
            return Ok(None);
        }
    };
    // What is drawn plainer than asked, reported only for a label that is drawn. A stored value
    // `text` does not take (the document's ranges are wider) is held to `text`'s and drawn.
    let mut plainer: Vec<String> = Vec::new();
    let scale = lay.name_scale;
    let asked = style.text.size * label.overrides.size_scale.unwrap_or(1.0) * scale;
    let size = held(
        asked,
        MIN_SIZE_MU,
        MAX_SIZE_MU,
        || format!("a size of {asked} map units cannot be drawn, only {MIN_SIZE_MU} to {MAX_SIZE_MU}, so it is as near as that goes"),
        &mut plainer,
    );
    let spacing = label.overrides.letter_spacing.unwrap_or(style.text.spacing * scale / size);
    let tracking = held(
        spacing,
        MIN_TRACKING,
        MAX_TRACKING,
        || format!("letters {spacing} times their size apart cannot be drawn, only {MIN_TRACKING} to {MAX_TRACKING} times, so they are as near as that goes"),
        &mut plainer,
    );
    // Its own outline's width, the map's for its style, or the look's, which may be none: the others are taken all the same.
    let by_map = &cx.map.look().overrides;
    let own = label.overrides.halo.or_else(|| by_map.outline(&label.style));
    let em = own.unwrap_or_else(|| halo_ems(style.text.halo_width, style.text.size, scale, size));
    let coloured = label.overrides.halo_colour.or_else(|| by_map.outline_colour(&label.style)).map(Colour);
    let worn = match stand {
        Stand::Map => !label.overrides.bare,
        Stand::Alone => false,
        Stand::Panel { .. } => label.overrides.halo.is_some(),
    };
    let (halo, halo_em) = match coloured.map(Ok).or_else(|| style.halo.clone()) {
        _ if !worn => (None, 0.0),
        Some(Ok(c)) if em > 0.0 => {
            if em > MAX_HALO {
                plainer.push(format!("its halo is narrowed to {MAX_HALO} of its size"));
            }
            (Some(c), em.min(MAX_HALO))
        }
        Some(Err(why)) => {
            plainer.push(format!("its halo is left out: {why}"));
            (None, 0.0)
        }
        None if own.is_some_and(|em| em > 0.0) => {
            plainer.push("its halo is left out: its style gives a halo no colour".to_owned());
            (None, 0.0)
        }
        _ => (None, 0.0),
    };
    let weight = label.overrides.weight.unwrap_or(style.text.weight);
    let weight = held(
        weight,
        0.0,
        MAX_WEIGHT,
        || format!("strokes {weight} times the letters' size thicker cannot be drawn, only up to {MAX_WEIGHT} times"),
        &mut plainer,
    );
    let align = match label.align {
        fantasymapcraft_doc::Align::Start => Align::Start,
        fantasymapcraft_doc::Align::Centre => Align::Centre,
        fantasymapcraft_doc::Align::End => Align::End,
    };
    let text_style = TextStyle { size: Mu(size), tracking, align, weight, halo: halo_em, ..TextStyle::default() };
    let text = cased(&label.text, style.text.case);
    let offset = label.overrides.offset_mu;
    let curve;
    let anchor = match &label.anchor {
        LabelAnchor::Point(p) => {
            // Raised by the offset (y down).
            let y = fantasymapcraft_base::canon::to_grid(p.y as f64 - offset * QUANTA_PER_MU as f64);
            let Some(y) = y else {
                undrawable(notes, "its offset takes it off the map".to_owned());
                return Ok(None);
            };
            let point = GridPoint::new(p.x, y);
            if label.overrides.rotation == 0 {
                Anchor::Point(point)
            } else {
                Anchor::RotatedPoint { point, pivot: *p, turns: f64::from(label.overrides.rotation) / f64::from(fantasymapcraft_doc::object::ROTATION_STEPS) }
            }
        }
        LabelAnchor::Curve(points) => {
            curve = match smooth(points, size, &cx.limits) {
                Ok(c) => c,
                Err(why) => {
                    undrawable(notes, why);
                    return Ok(None);
                }
            };
            work.spend(steps(curve.len()))?;
            let em = offset / size;
            let em = held(
                em,
                -MAX_OFFSET,
                MAX_OFFSET,
                || format!("it cannot lie {offset} map units off its curve, only up to {MAX_OFFSET} times its size"),
                &mut plainer,
            );
            Anchor::Curve { points: &curve, offset: em, flip: label.overrides.flip }
        }
    };
    let laid = match layout(&text, &text_style, fonts, &anchor, &cx.limits, &budget()) {
        Ok(l) => l,
        Err(e) => {
            undrawable(notes, e.message().english());
            return Ok(None);
        }
    };
    let points_to_shown = match label.leader {
        Some(to) if laid.bounds.is_some() && on_map => notes.is_shown(cx.map, work, to)?,
        _ => false,
    };
    let leader = match (laid.bounds, label.leader) {
        (Some(b), Some(to)) if points_to_shown => match leader(cx, b, to, size) {
            Ok(line) => line,
            Err(e @ (DeriveError::Cancelled | DeriveError::OverBudget { .. })) => return Err(e),
            // One line that cannot be worked out costs the label its line, not the map its list.
            Err(e) => {
                let entry = notes.no_pointer.entry(layer).or_insert_with(|| (0, e.message().english()));
                entry.0 = entry.0.saturating_add(1);
                None
            }
        },
        _ => None,
    };
    let disc = if style.number && !label.overrides.bare && matches!(label.anchor, LabelAnchor::Point(_)) { number_disc(cx, &laid.ink, size) } else { None };
    let bounds = laid.bounds.map(|b| disc.as_ref().map_or(b, |d| b.union(d.bounds)));
    // Culled before anything is reported of it: a tile reports only the labels it shows.
    let shown = bounds.is_some_and(|b| b.intersects(&cx.region)) || leader.as_ref().is_some_and(|(b, _)| b.intersects(&cx.region));
    if !shown {
        return Ok(bounds);
    }
    if let Some((_, line)) = leader {
        work.spend(vertices(&line))?;
        notes.count_items(2, work)?;
        lay.items.push(group(layer, id, false, vec![Item::Path { geom: Arc::new(line), style: PathStyle::Fill, paint: Paint::Solid(fill) }]));
    }
    if !plainer.is_empty() {
        notes.labels.plainer.entry(layer).or_default().add(id, label, plainer.join("; "), super::Trouble::Beyond(plainer.join("; ")));
    }
    if let Some(w) = laid.warnings.iter().find(|w| !matches!(w, LayoutWarning::Flipped) && !hardly_bent(w, size)) {
        notes.labels.warned.entry(layer).or_default().add(id, label, w.message().english(), super::Trouble::of(w));
    }
    if laid.ink.is_empty() {
        // Spaces only: nothing to draw, said so.
        let n = notes.labels.blank.entry(layer).or_default();
        *n = n.saturating_add(1);
        return Ok(laid.bounds);
    }
    let mut halo = halo.zip(laid.halo).filter(|(_, h)| !h.is_empty());
    let mut low_contrast = style.low_contrast.filter(|_| halo.is_some());
    if let Some((c, _)) = &mut halo {
        if coloured.is_some() {
            // Of another colour than the style's: judged by itself.
            low_contrast = low(fill, *c);
        } else if let Some(ground) = on_land(cx, notes, work, (label, laid.bounds), &style)? {
            // No edge is seen round it: it is on the ground as a name without an outline is, which is not judged either.
            *c = ground;
            low_contrast = None;
        }
    }
    if let Stand::Panel { light, .. } = stand {
        low_contrast = low(fill, halo.as_ref().map_or(light, |(c, _)| *c));
    }
    if let Some(hundredths) = low_contrast {
        notes.labels.low_contrast.insert((layer, label.style.as_str().to_owned()), hundredths);
    }
    work.spend(vertices(&laid.ink).saturating_add(halo.as_ref().map_or(0, |(_, h)| vertices(h))))?;
    if let (Some(d), Some(Ok(light))) = (disc, &style.halo) {
        // A room's number: on a disc of its halo's colour, ringed in its ink, in place of the halo.
        notes.labels.greyed.extend(style.halo_grey);
        work.spend(vertices(&d.inner).saturating_add(vertices(&d.ring)))?;
        notes.count_items(3, work)?;
        lay.halos_at.get_or_insert(lay.items.len());
        let path = |geom: MultiPolygon, colour| Item::Path { geom: Arc::new(geom), style: PathStyle::Fill, paint: Paint::Solid(colour) };
        lay.halos.push(group(layer, id, false, vec![path(d.inner, *light), path(d.ring, fill)]));
    } else if let Some((colour, region)) = halo {
        if !on_map {
            // Over the panel, which lies over every halo of the layer.
            let line = Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) };
            notes.count_items(4, work)?;
            lay.items.push(group(layer, id, false, vec![line]));
            lay.items.push(group(layer, id, false, vec![Item::Glyphs { run: GlyphRun::new(Arc::new(laid.ink), fill)? }]));
            return Ok(bounds);
        }
        notes.labels.greyed.extend(style.halo_grey);
        notes.count_items(2, work)?;
        lay.halos_at.get_or_insert(lay.items.len());
        lay.halos.push(group(layer, id, false, vec![Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Paint::Solid(colour) }]));
    }
    notes.labels.greyed.extend(style.fill_grey);
    notes.count_items(2, work)?;
    lay.halos_at.get_or_insert(lay.items.len());
    lay.items.push(group(layer, id, false, vec![Item::Glyphs { run: GlyphRun::new(Arc::new(laid.ink), fill)? }]));
    Ok(bounds)
}

/// A number's disc, its radius at least this much of the number's size; the room it leaves round wider text; its ring.
const DISC_LEAST: f64 = 0.75;
const DISC_ROOM: f64 = 0.2;
const DISC_RING: f64 = 0.06;
/// How far the disc's edge strays from round, in the number's size.
const DISC_FINE: f64 = 0.004;

/// The disc a room's number stands on.
struct Disc {
    inner: MultiPolygon,
    ring: MultiPolygon,
    bounds: GridRect,
}

/// Whether `w` tells of a bend that nobody sees in letters of `size`: one or two of them, a third of their size off their line at most. A name along
/// a river has such places nearly always, and asking for a gentler line there would be asking for nothing.
pub(super) fn hardly_bent(w: &LayoutWarning, size: f64) -> bool {
    matches!(w, LayoutWarning::TooTight { clusters, deviation, .. } if clusters.len() <= 2 && deviation.0 * 3.0 <= size)
}

/// The disc round `ink`, text `size` map units tall: about its middle, wide enough for all of it. `None` without ink, or
/// where a disc cannot be made (past what a map can hold): the text keeps its halo.
fn number_disc(cx: &Cx<'_, '_>, ink: &MultiPolygon, size: f64) -> Option<Disc> {
    use fantasymapcraft_geom::{Winding, disc};
    let b = ink.bounds()?;
    let (w, h) = ((b.max().x - b.min().x) as f64, (b.max().y - b.min().y) as f64);
    let at = GridPoint::new(b.min().x + (b.max().x - b.min().x) / 2, b.min().y + (b.max().y - b.min().y) / 2);
    let radius = ((w * w + h * h).sqrt() / 2.0 / QUANTA_PER_MU as f64 + size * DISC_ROOM).max(size * DISC_LEAST);
    let round = |r: f64| disc(at, Mu(r), Mu(size * DISC_FINE), 96, &cx.limits).ok();
    let (outer, inner) = (round(radius)?, round(radius - size * DISC_RING)?);
    let bounds = outer.bounds();
    let ring = Polygon::new(outer.with_winding(Winding::CounterClockwise), [inner.clone().with_winding(Winding::Clockwise)]);
    Some(Disc { inner: MultiPolygon::new([Polygon::new(inner, [])]), ring: MultiPolygon::new([ring]), bounds })
}

/// How wide a pointer line is, and the dot at its end, in the label's size.
const LEADER_WIDTH: f64 = 0.06;
const LEADER_DOT: f64 = 0.12;
/// The gap between a pointer line and its label's text, in the label's size; a label nearer its
/// object than [`LEADER_AWAY`] sizes gets no line.
const LEADER_GAP: f64 = 0.25;
const LEADER_AWAY: f64 = 0.75;

/// The pointer line of a label whose text lies in `text` to object `to`, `size` map units tall: from
/// the edge of its text (less a gap) to the object's point, with a dot there, and its bounds.
/// `None` where the object is gone or has no point, the label stands at it, or the line lies
/// outside the region built (culled before its shape is worked out).
fn leader(cx: &Cx<'_, '_>, text: GridRect, to: ObjectId, size: f64) -> Result<Option<(GridRect, MultiPolygon)>, DeriveError> {
    let Some(target) = fantasymapcraft_doc::finish::place_point(cx.map, to) else { return Ok(None) };
    let q = QUANTA_PER_MU as f64;
    let (gap, away) = (size * LEADER_GAP * q, size * LEADER_AWAY * q);
    let (lo, hi) = (text.min(), text.max());
    let t = [target.x as f64, target.y as f64];
    // The nearest point of the text's box, grown by the gap.
    let near = [t[0].clamp(lo.x as f64 - gap, hi.x as f64 + gap), t[1].clamp(lo.y as f64 - gap, hi.y as f64 + gap)];
    let d = [t[0] - near[0], t[1] - near[1]];
    let length = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if length < away {
        return Ok(None);
    }
    let half = (size * LEADER_WIDTH * q / 2.0).max(1.0);
    let n = [-d[1] / length * half, d[0] / length * half];
    let corner = |p: [f64; 2], s: f64| fantasymapcraft_base::canon::to_grid(p[0] + s * n[0]).zip(fantasymapcraft_base::canon::to_grid(p[1] + s * n[1]));
    let corners = [corner(near, 1.0), corner(t, 1.0), corner(t, -1.0), corner(near, -1.0)];
    let Some(corners) = corners.into_iter().map(|c| c.map(|(x, y)| GridPoint::new(x, y))).collect::<Option<Vec<_>>>() else { return Ok(None) };
    let reach = fantasymapcraft_base::canon::to_grid(size * LEADER_DOT * q).unwrap_or(0).max(1);
    let around = GridRect::new(
        GridPoint::new(target.x.saturating_sub(reach), target.y.saturating_sub(reach)),
        GridPoint::new(target.x.saturating_add(reach), target.y.saturating_add(reach)),
    );
    if !GridRect::bounding(corners.iter().copied()).is_some_and(|b| b.union(around).intersects(&cx.region)) {
        return Ok(None);
    }
    let limits = &cx.map.meta().limits;
    let Ok(bar) = Ring::new(corners, limits) else { return Ok(None) };
    let dot = disc(target, Mu(size * LEADER_DOT), Mu(size * LEADER_WIDTH / 4.0), 64, limits)?;
    let line = MultiPolygon::from_loops(
        &[bar.with_winding(Winding::CounterClockwise), dot.with_winding(Winding::CounterClockwise)],
        limits,
        &BooleanBudget::default(),
    )?;
    Ok(line.bounds().map(|b| (b, line)))
}

/// `value` held to `min..=max`; a value it changes is reported with `why`.
fn held(value: f64, min: f64, max: f64, why: impl FnOnce() -> String, plainer: &mut Vec<String>) -> f64 {
    if (min..=max).contains(&value) {
        return value;
    }
    plainer.push(why());
    value.clamp(min, max)
}

/// `text` in the style's case.
fn cased(text: &str, case: TextCase) -> Cow<'_, str> {
    match case {
        TextCase::Preserve => Cow::Borrowed(text),
        TextCase::Upper => Cow::Owned(text.to_uppercase()),
        TextCase::Lower => Cow::Owned(text.to_lowercase()),
        TextCase::Title => {
            let mut out = String::with_capacity(text.len());
            let mut start = true;
            for c in text.chars() {
                if start {
                    out.extend(c.to_uppercase());
                } else {
                    out.extend(c.to_lowercase());
                }
                start = c.is_whitespace();
            }
            Cow::Owned(out)
        }
    }
}

/// The curve a label `size` map units large follows through `points`; `None` where it draws nothing.
pub fn label_curve(points: &[GridPoint], size: f64, limits: &fantasymapcraft_base::Limits) -> Option<Vec<GridPoint>> {
    smooth(points, size, limits).ok()
}

/// The curve through `points` smoothed (see the [module](self) docs), or why it cannot be.
fn smooth(points: &[GridPoint], size: f64, limits: &fantasymapcraft_base::Limits) -> Result<Vec<GridPoint>, String> {
    let mut p: Vec<GridPoint> = points.to_vec();
    p.dedup();
    if p.len() <= 2 {
        return Ok(p);
    }
    let tolerance = Mu((SMOOTHING_EM * size).max(1.0 / QUANTA_PER_MU as f64));
    let mid = |a: GridPoint, b: GridPoint| {
        let m = |u: i64, v: i64| i64::try_from((i128::from(u) + i128::from(v)).div_euclid(2)).unwrap_or(u);
        GridPoint::new(m(a.x, b.x), m(a.y, b.y))
    };
    let last = p.len() - 1;
    let mut out: Vec<GridPoint> = Vec::with_capacity(p.len().saturating_mul(4).min(MAX_CURVE_SAMPLES));
    out.extend(p.first().copied());
    for i in 1..last {
        let (Some(&a), Some(&b), Some(&c)) = (p.get(i - 1), p.get(i), p.get(i + 1)) else { continue };
        let start = if i == 1 { a } else { mid(a, b) };
        let end = if i + 1 == last { c } else { mid(b, c) };
        let room = MAX_CURVE_SAMPLES.saturating_sub(out.len());
        let refused = || format!("its curve needs more than {MAX_CURVE_SAMPLES} points at its size");
        if room == 0 {
            return Err(refused());
        }
        let n = u32::try_from(room).unwrap_or(u32::MAX);
        let segment = flatten_quadratic([start, b, end], tolerance, n, limits).map_err(|e| match e {
            fantasymapcraft_geom::GeomError::CurveOverBudget { .. } => refused(),
            e => e.message().english(),
        })?;
        out.extend(segment.into_iter().skip(1));
    }
    out.dedup();
    if out.len() > MAX_CURVE_SAMPLES {
        return Err(format!("its curve needs more than {MAX_CURVE_SAMPLES} points at its size"));
    }
    Ok(out)
}

/// How far apart `text` and what is round it are in brightness, in hundredths, when that is below [`MIN_CONTRAST`].
fn low(text: Colour, round: Colour) -> Option<u32> {
    let ratio = contrast(text, round);
    (ratio < MIN_CONTRAST).then(|| (ratio * 100.0).floor() as u32)
}

/// What a World map's `label`, laid out in `bounds`, has round its letters where it stands on land and its style has the sea's colour for
/// it: the colour of the ground there. `None` for its style's.
fn on_land(
    cx: &Cx<'_, '_>,
    notes: &mut Notes<'_>,
    work: &mut Work<'_>,
    (label, bounds): (&Label, Option<GridRect>),
    style: &Style,
) -> Result<Option<Colour>, DeriveError> {
    if style.text.halo != Some(PaintRole::Sea) || cx.map.kind() != fantasymapcraft_doc::MapKind::World {
        return Ok(None);
    }
    // Where its middle stands: the middle of its curve, or of its letters.
    let middle = match &label.anchor {
        LabelAnchor::Curve(points) => {
            let (a, b) = (points.get((points.len().max(1) - 1) / 2), points.get(points.len() / 2));
            a.zip(b).map(|(a, b)| GridPoint::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2))
        }
        LabelAnchor::Point(_) => bounds.map(|b| GridPoint::new(b.min().x + (b.max().x - b.min().x) / 2, b.min().y + (b.max().y - b.min().y) / 2)),
    };
    let plain = role_colour(PaintRole::Ground, cx.palette).unwrap_or(super::FALLBACK_FILL);
    Ok(middle.map(|p| super::ground::on_land(cx, notes, work, p, plain)).transpose()?.flatten())
}

/// The WCAG 2 contrast ratio of `text` on `halo`, from 1 to 21. A translucent halo is laid over
/// the ground, which is not known here, so the worse of a white and a black ground counts; the
/// text is laid over the halo that gives (as back ends blend, in sRGB).
pub fn contrast(text: Colour, halo: Colour) -> f64 {
    [Colour([255, 255, 255, 255]), Colour([0, 0, 0, 255])]
        .into_iter()
        .map(|ground| {
            let under = over(halo, ground);
            let (x, y) = (luminance(over(text, under)), luminance(under));
            let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
            (hi + 0.05) / (lo + 0.05)
        })
        .fold(f64::INFINITY, f64::min)
}

/// `top` laid over the opaque `ground`, in sRGB.
fn over(top: Colour, ground: Colour) -> Colour {
    let a = f64::from(top.0[3]) / 255.0;
    let mix = |t: u8, g: u8| (f64::from(t) * a + f64::from(g) * (1.0 - a)).round() as u8;
    Colour([mix(top.0[0], ground.0[0]), mix(top.0[1], ground.0[1]), mix(top.0[2], ground.0[2]), 255])
}

/// WCAG 2 relative luminance, with `+ − × ÷` only (the crate's arithmetic bans).
fn luminance(c: Colour) -> f64 {
    let [r, g, b, _] = c.0;
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// An sRGB channel, linear: `((s + 0.055) / 1.055)^2.4` above the knee, as `x² · (x^⅕)²`.
fn linear(c: u8) -> f64 {
    let s = f64::from(c) / 255.0;
    if s <= 0.04045 {
        return s / 12.92;
    }
    let x = (s + 0.055) / 1.055;
    // x is in (0.09, 1], where Newton's step for the fifth root converges from 1 well within this.
    let mut y = 1.0;
    for _ in 0..48 {
        let y4 = y * y * y * y;
        y = (4.0 * y + x / y4) / 5.0;
    }
    x * x * y * y
}
