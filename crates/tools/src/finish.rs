//! What finishes a map (R5 EX3; N-W-14): its one scale bar, its one frame, its one title box
//! (N-W-22) and, on a City map, its one key of places (R6 C8, N-C-12), on its Finish layer. Each command makes it, then changes the
//! one there; `object.delete` takes it away.
//!
//! `finish.place_key` puts the key's panel on the map: its places' numbers are `doc`'s
//! ([`fantasymapcraft_doc::finish::numbered`]), worked out from the map each time, so a landmark
//! placed or a square drawn is numbered at once. The command stores only where the panel stands, its
//! style, heading and the user's order, and says the numbers it gives now.
//!
//! `finish.title` puts the map's title on a panel, with a line under it if one is given. A new box
//! takes the map's own title once; it keeps its text when the map is renamed. A map not named yet
//! has none to give.
//!
//! `finish.frame` puts a [`FrameStyle`] round the page. `finish.scale_bar`'s bar is stored as a length in map units; its figures are worked out when it is drawn,
//! from what one map unit measures (`map.set_distance`), so this command needs that set first. The
//! compass is a placed symbol (`symbol.place`).

use std::sync::Arc;

use fantasymapcraft_base::{Arg, Message, Mu, ObjectId, QUANTA_PER_MU, Seed};
use fantasymapcraft_doc::finish::{
    CORNER_SLOT, FrameCorners, MAX_CORNER_SIZE, MAX_DIVISIONS, MAX_FRAME_INSET_MU, MAX_FRAME_THICKNESS, MAX_SCALE_BAR_MU, MAX_TITLE_SIZE, MAX_TITLE_TEXT,
    MIN_CORNER_SIZE, MIN_FRAME_THICKNESS, MIN_TITLE_SIZE,
};
use fantasymapcraft_doc::{
    CoreKind, Decoration, Frame, FrameOutside, FrameStyle, Map, MapKind, ObjectContent, Payload, PlaceKey, ScaleBar, TitleBorder, TitleBox, TitleOutline,
};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, Keys, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_pack::{Colour, Look, Pack, SlotId};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::label::{Halo, NamedHalo};

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "finish.frame",
        title: "Frame",
        summary: "Puts a frame round the map's page on its Finish layer, or changes the one there, in one undo step: plain (one line), double (a broad and a fine line) or checked (dark and light boxes, as a scale bar's). Its corners can have the ornament of the map's look, turned for each and as large as the frame asks; its lines then stop short of it. A new frame ends the map: outside it only the paper is seen (`outside`), and the answer says which names it cuts. What is left out stays as the frame has it; a new one is double, a fiftieth of the page's shorter side inside its edge or, on torn paper, clear of the tear, as thick as its style is made, its corners plain. A title box or a scale bar that stood inside the frame, or on a page without one, is moved inside its new lines, and `moved_in` names it; a locked one stays. Delete the object to take it away.",
        beginner: "Put a border round the map.",
        area: Area::Finish,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS,
        params: Params::of::<SetFrame>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: frame_deps,
        run: run_frame,
    },
    ToolSpec {
        id: "finish.scale_bar",
        title: "Scale bar",
        summary: "Puts the map's scale bar on its Finish layer, or moves and changes the one there, in one undo step. Its length is given as a distance in the map's unit; say what the map measures first (map.set_distance). What is left out stays as the bar has it; a new bar takes a round distance of at most a quarter of the map's width, in the lower left corner, inside the frame and the paper's torn edge.",
        beginner: "Add a scale bar that shows distances on the map.",
        area: Area::Finish,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS,
        params: Params::of::<SetScaleBar>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps,
        run,
    },
    ToolSpec {
        id: "finish.title",
        title: "Title box",
        summary: "Adds or changes the map's one title box on its Finish layer in one undo step. Its panel fits its text and optional subtitle. Built-in `border` choices are plain, double, notched and banner. A package border is `drawn_as: {pack, id}`, discovered by finish.borders, with a plain fallback; ordinary edits retain it and a built-in border removes it. Omitted fields keep their values. A new box uses the map's title, ordinary text style and a double border, sized for the page near its top middle. Give text if the map is unnamed. `weight`, `colour`, `outline` and `panel` override its lettering and panel; the result gives its drawn width and height. Changing text or size keeps it on the page. Renaming the map leaves the box's own text. Drag or delete it like any object.",
        beginner: "Put the map's title on it, in a box or on a banner.",
        area: Area::Finish,
        modes: ModeSet::WITH_PAPER,
        effects: Effects::EDITS,
        params: Params::of::<SetTitle>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: title_deps,
        run: run_title,
    },
    ToolSpec {
        id: "finish.place_key",
        title: "Key of places",
        summary: "Numbers a town's places (buildings standing on their own, such as its landmarks, and its squares) on the map and lists them by number on a light panel on its Finish layer, or moves and changes the one there, in one undo step. The numbers are in reading order, or the order given; places added later are numbered at once. It numbers at most 999 and its panel lists 96, then how many more there are; the result gives the places numbered and the total. A map has one key: drag it or nudge it like any object. What is left out stays as the key has it; a new one stands in the upper left corner, headed Key. Delete the object to take it away.",
        beginner: "Number the town's places and list them in a key.",
        area: Area::Finish,
        modes: ModeSet::CITY,
        effects: Effects::EDITS,
        params: Params::of::<SetPlaceKey>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: key_deps,
        run: run_key,
    },
];

/// What a title box looks like round its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Border {
    /// One line.
    Plain,
    /// A broad line with a fine one inside it.
    Double,
    /// As double, its corners cut in.
    Notched,
    /// A ribbon with its ends folded behind it.
    Banner,
}

/// A border of a package, as finish.borders lists it.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackageBorder {
    /// The package's id, such as `anna.desert`.
    #[schemars(length(min = 1, max = fantasymapcraft_doc::ids::MAX_REF_ID))]
    pub pack: String,
    /// The border's id in it, such as `woven`.
    #[schemars(length(min = 1, max = fantasymapcraft_doc::ids::MAX_REF_ID))]
    pub id: String,
}

impl PackageBorder {
    fn stored(&self) -> Result<fantasymapcraft_doc::PackItemRef, ToolError> {
        let pack = fantasymapcraft_doc::RefId::new(&self.pack).map_err(|_| fantasymapcraft_engine::invalid!("drawn_as.pack", "is not a package id"))?;
        let id = fantasymapcraft_doc::RefId::new(&self.id).map_err(|_| fantasymapcraft_engine::invalid!("drawn_as.id", "is not a border id"))?;
        Ok(fantasymapcraft_doc::PackItemRef { pack, id })
    }
}

/// `finish.title`'s parameters. Each left out stays as the map's title box has it, or is chosen for
/// a new one.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTitle {
    /// The title, at most 256 bytes. A new box takes the map's own title when it is left out, and must be given one when the
    /// map is not named yet.
    #[serde(default)]
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub text: Option<String>,
    /// The smaller line under it, at most 256 bytes; an empty one takes the line away.
    #[serde(default)]
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub subtitle: Option<String>,
    /// Where the middle of the box is, in map units. Given together with `y`.
    #[serde(default)]
    pub x: Option<f64>,
    /// The box's top edge, in map units (down). Given together with `x`.
    #[serde(default)]
    pub y: Option<f64>,
    /// What it looks like round its text.
    #[serde(default)]
    pub border: Option<Border>,
    /// The border of a package instead, by `pack` and `id` from finish.borders. The box keeps it until a `border` of the program's own is
    /// given, also where the package is not loaded: the plain border is drawn then.
    #[serde(default)]
    pub drawn_as: Option<PackageBorder>,
    /// How large it is, its text, lines and spaces alike, 0.25 to 8: 1 as its text style is made, which on a small page can be
    /// wider than the page. A new box fits the page when this is left out; the answer gives the box's `width` and `height` in
    /// map units, and what they come to `at_size_1`.
    #[serde(default)]
    pub size: Option<f64>,
    /// Its text style, in the look or the loaded packs, for the panel as well: letters and border take the style's ink, and the
    /// panel the colour the style clears round its letters, so one for water (`names.water`) makes a panel of the sea's colour.
    #[serde(default)]
    pub style: Option<String>,
    /// How thick the letters' strokes are, as label.restyle's: "bold", "heavy", "style" for the text style's, or how much thicker
    /// than their font draws them, in ems, 0 to 0.2.
    #[serde(default)]
    pub weight: Option<crate::label::Weight>,
    /// The letters' colour, `#rrggbb`; "style" for the text style's ink.
    #[serde(default)]
    pub colour: Option<String>,
    /// A line round the letters: "thin" (0.03), "wide" (0.08), "none", or how wide in ems, 0.005 to 0.5. Light letters with a dark one stand out on
    /// anything. A new title has none.
    #[serde(default)]
    pub outline: Option<Halo>,
    /// The line's colour, `#rrggbb`. Without an `outline` there it is given one 0.05 ems wide. Left out for a new line, the style's ink or
    /// the panel's colour, whichever stands out more against the letters.
    #[serde(default)]
    pub outline_colour: Option<String>,
    /// The panel's colour, `#rrggbb`; "style" for the light the text style is read on.
    #[serde(default)]
    pub panel: Option<String>,
}

impl ParamType for SetTitle {
    fn check(&self) -> Result<(), ToolError> {
        if self.drawn_as.is_some() && self.border.is_some() {
            return Err(fantasymapcraft_engine::invalid!("drawn_as", "and `border` are alternative choices"));
        }
        if self.x.is_some() != self.y.is_some() {
            return Err(fantasymapcraft_engine::invalid!("x", "and `y` must be given together"));
        }
        for (field, text) in [("text", &self.text), ("subtitle", &self.subtitle)] {
            if let Some(t) = text {
                check_words(field, t, MAX_TITLE_TEXT)?;
            }
        }
        if self.text.as_ref().is_some_and(|t| t.trim().is_empty()) {
            return Err(fantasymapcraft_engine::invalid!("text", "must not be blank"));
        }
        if self.size.is_some_and(|s| !(MIN_TITLE_SIZE..=MAX_TITLE_SIZE).contains(&s)) {
            return Err(fantasymapcraft_engine::invalid!("size", "must be from 0.25 to 8"));
        }
        for (field, colour) in [("colour", &self.colour), ("outline_colour", &self.outline_colour), ("panel", &self.panel)] {
            crate::label::own_colour(field, colour.as_deref())?;
        }
        if self.outline_colour.as_deref() == Some("style") {
            return Err(fantasymapcraft_engine::invalid!("outline_colour", "must be #rrggbb"));
        }
        if let Some(outline) = self.outline {
            outline.check()?;
            if title_width(outline).is_none() && self.outline_colour.is_some() {
                return Err(fantasymapcraft_engine::invalid!("outline_colour", "needs an outline"));
            }
        }
        Ok(())
    }
}

/// How wide the line round a title's letters is, in ems: as "thin" and as "wide", and when only its colour is given. A title is read
/// from further off than a name, so its lines are heavier.
pub const TITLE_THIN: f64 = 0.03;
pub const TITLE_WIDE: f64 = 0.08;
const TITLE_OUTLINE: f64 = 0.05;

/// How wide a title's outline `h` is.
fn title_width(h: Halo) -> Option<f64> {
    match h {
        Halo::Named(NamedHalo::Thin) => Some(TITLE_THIN),
        Halo::Named(NamedHalo::Wide) => Some(TITLE_WIDE),
        h => h.width(),
    }
}

/// The line round the letters that `p` asks for: `had`'s where it says nothing, in the style's ink or the panel's colour, whichever
/// stands out more against `letters`, where it is new and has no colour.
fn title_outline(p: &SetTitle, had: Option<TitleOutline>, letters: Colour, [ink, panel]: [Colour; 2]) -> Result<Option<TitleOutline>, ToolError> {
    let colour = crate::label::own_colour("outline_colour", p.outline_colour.as_deref())?.flatten();
    let width = match p.outline {
        Some(outline) => title_width(outline),
        None => had.map(|o| o.width).or(colour.map(|_| TITLE_OUTLINE)),
    };
    let apart = |c: Colour| fantasymapcraft_derive::build::contrast(letters, c);
    let new = if apart(ink) >= apart(panel) { ink } else { panel };
    Ok(width.map(|width| TitleOutline { width, colour: colour.or(had.map(|o| o.colour)).unwrap_or(new.0) }))
}

/// The ink of the text style `style` on this map and the light it is read on, black and white where the look gives none.
fn style_colours(tx: &Tx<'_>, style: &fantasymapcraft_doc::RefId) -> Result<[Colour; 2], ToolError> {
    let [ink, light] = crate::label::style_colours(tx.map()?, tx.look()?, tx.packs(), style);
    Ok([ink.unwrap_or(Colour([0, 0, 0, 255])), light.unwrap_or(Colour([255, 255, 255, 255]))])
}

/// The map's title box: the lowest, when a map was made with more.
pub fn title(map: &Map) -> Option<(ObjectId, &TitleBox)> {
    decoration(map, |d| if let Decoration::Title(title) = d { Some(title) } else { None })
}

/// The map's own title as a new box takes it: `None` for a map not named yet, or a title longer
/// than a box holds.
pub fn own_title(map: &Map) -> Option<&str> {
    let own = map.meta().title.trim();
    let named = !own.is_empty() && own != fantasymapcraft_engine::tools::map::UNTITLED;
    (named && own.len() as u64 <= MAX_TITLE_TEXT && !own.chars().any(fantasymapcraft_doc::unwritable)).then_some(own)
}

/// Reads the map's title; writes the Finish layer, with the box there.
fn title_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut set = writes(map, map.and_then(title).map(|(id, _)| id));
    set.reads.insert(Key::Title);
    if params.get("drawn_as").is_some() {
        return ReadWriteSet::edits(Keys::whole_map(), 1);
    }
    // A new box is sized for the page at the size names are drawn.
    set.reads.insert(Key::Settings);
    set
}

/// The most of the page's width a new box takes, about, and the largest it is made for it.
const TITLE_WIDTH: f64 = 0.24;
const NEW_TITLE_SIZE: f64 = 1.25;
/// How many times larger that is on a World map whose names have a size of their own ([`Map::is_fitted`]).
const TITLE_BESIDE_NAMES: f64 = 2.5;
/// The most of the page's width it may take, its panel's room beside it.
const TITLE_MOST: f64 = 0.8;

/// The size a new box of `text` in `style` is made: about [`TITLE_WIDTH`] of the page wide, by how
/// many letters it has (the fonts are the drawing's), in hundredths; and whether its text fits the
/// page so, as it may not at the smallest a box is made.
fn new_title_size(tx: &Tx<'_>, core: CoreKind, text: &str, subtitle: Option<&str>, style: &fantasymapcraft_doc::RefId) -> Result<(f64, bool), ToolError> {
    let map = tx.map()?;
    let page = map.meta().extent;
    let wide = page.max().x.saturating_sub(page.min().x) as f64 / QUANTA_PER_MU as f64;
    let Some(style) = crate::label::text_style(tx, style) else { return Ok((1.0, true)) };
    let scale = map.effective_scale(crate::line::target_layer(map, core, None)?, true);
    // About how wide a letter is, capitals wider, with the space beside it.
    let letter = if style.case == fantasymapcraft_pack::TextCase::Upper { 0.7 } else { 0.5 };
    let count = |t: &str| t.chars().count() as f64;
    let letters = count(text).max(subtitle.map_or(0.0, count) * fantasymapcraft_derive::SUBTITLE).max(1.0);
    // Its panel has three quarters of a letter's size beside the text at either end.
    let natural = (letters * (letter * style.size + style.spacing) + 1.5 * style.size) * scale;
    // Where names are drawn small, for one place among many, a title is not.
    let most = if map.is_fitted() { NEW_TITLE_SIZE * TITLE_BESIDE_NAMES } else { NEW_TITLE_SIZE };
    let size = ((wide * TITLE_WIDTH / natural * 100.0).round() / 100.0).clamp(MIN_TITLE_SIZE, most.min(MAX_TITLE_SIZE));
    Ok((size, natural * size < wide * TITLE_MOST))
}

fn run_title(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetTitle>(params)?;
    let map = tx.map()?;
    let core = core(map.kind())?;
    let there = title(map).map(|(id, t)| (id, t.clone()));
    if let Some((id, _)) = there {
        crate::symbol::check_unlocked(map, id)?;
    }
    let had = there.as_ref().map(|(_, t)| t);
    let text = match (&p.text, had) {
        (Some(t), _) => t.trim().to_owned(),
        (None, Some(b)) => b.text.clone(),
        (None, None) => {
            let own = own_title(map).ok_or_else(|| {
                ToolError::Failed(Message::new("The map has no title of its own yet, or one a title box cannot hold. Give the text the box is to have."))
            })?;
            own.to_owned()
        }
    };
    let subtitle = match (&p.subtitle, had) {
        (Some(t), _) => Some(t.trim().to_owned()).filter(|t| !t.is_empty()),
        (None, Some(b)) => b.subtitle.clone(),
        (None, None) => None,
    };
    let page = map.meta().extent;
    let at = match (p.x, p.y, had) {
        (Some(x), Some(y), _) => GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| ToolError::from_explain(&e))?,
        (_, _, Some(b)) => b.at,
        // The middle of the page, inside a new frame's edge.
        _ => {
            let (wide, side) = (page.max().x.saturating_sub(page.min().x), shorter_side(page));
            let top = page.min().y.saturating_add(side / 20).max(room(map).min().y.saturating_add(side / 50));
            GridPoint::new(page.min().x.saturating_add(wide / 2), top)
        }
    };
    at.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
    let border = match (p.border, had) {
        (Some(Border::Plain), _) => TitleBorder::Plain,
        (Some(Border::Double), _) => TitleBorder::Double,
        (Some(Border::Notched), _) => TitleBorder::Notched,
        (Some(Border::Banner), _) => TitleBorder::Banner,
        (None, Some(b)) => b.border,
        (None, None) => TitleBorder::Double,
    };
    let style = match (&p.style, had) {
        (Some(name), _) => crate::label::style(tx, name)?,
        (None, Some(b)) => b.style.clone(),
        (None, None) => {
            let ordinary = crate::label::ordinary_style(tx)?;
            crate::label::style(tx, &ordinary)?
        }
    };
    // As its style is made, it is stored so.
    let mut fits = true;
    let size = match (p.size, had) {
        (Some(s), _) => Some(s).filter(|s| *s != 1.0),
        (None, Some(b)) => b.size,
        (None, None) => {
            let (size, fit) = new_title_size(tx, core, &text, subtitle.as_deref(), &style)?;
            fits = fit;
            Some(size).filter(|s| *s != 1.0)
        }
    };
    let weight = p.weight.map_or_else(|| had.and_then(|t| t.weight), crate::label::Weight::stored);
    let colour = crate::label::own_colour("colour", p.colour.as_deref())?.unwrap_or_else(|| had.and_then(|t| t.colour));
    let own_panel = crate::label::own_colour("panel", p.panel.as_deref())?.unwrap_or_else(|| had.and_then(|t| t.panel));
    let [ink, light] = style_colours(tx, &style)?;
    let outline = title_outline(&p, had.and_then(|t| t.outline), colour.map_or(ink, Colour), [ink, own_panel.map_or(light, Colour)])?;
    let requested_border = p.drawn_as.as_ref().map(PackageBorder::stored).transpose()?;
    let drawn_as = requested_border.clone().or_else(|| if p.border.is_none() { had.and_then(|t| t.drawn_as.clone()) } else { None });
    let border = if p.drawn_as.is_some() { TitleBorder::Plain } else { border };
    let new = TitleBox { at, text, subtitle, style, border, drawn_as, size, weight, colour, outline, panel: own_panel };
    new.validate().map_err(|e| ToolError::from_explain(&e))?;
    let renamed = requested_border.as_ref().map(|item| crate::title_borders::pin(tx, item)).transpose()?.flatten();
    let size = new.size();
    // What the panel is painted in, told when a style was asked for whose names lie on something else than paper.
    let panel = p
        .style
        .as_ref()
        .filter(|_| new.panel.is_none())
        .and_then(|_| crate::label::text_style(tx, &new.style)?.halo)
        .filter(|role| *role != fantasymapcraft_pack::Role::Paper);
    let named = new.style.as_str().to_owned();
    // Of another size or text and told no place, it stays on the page: one at an edge comes in as far as it takes.
    let resized = p.x.is_none() && (p.size.is_some() || p.text.is_some() || p.subtitle.is_some());
    let was = there.as_ref().map(|(id, t)| (*id, t.at));
    let (object, made, mut changed) = put(tx, core, was.map(|(id, _)| id), "Title", Decoration::Title(new.clone()))?;
    tx.report_id("object", object)?;
    let bordered = new.drawn_as.is_some();
    let drawn_now = |tx: &Tx<'_>| -> Result<_, ToolError> {
        let map = tx.map()?;
        let object = map.object(object).ok_or(ToolError::Failed(Message::new("The title box was not kept.")))?;
        let boxes = crate::object_bounds::Boxes::of(tx, map, std::iter::once((core, object)))?;
        let borders = if bordered { boxes.of_borders() } else { &[] };
        Ok((boxes.bounds(map, object), [&boxes.notices()[..], borders].concat()))
    };
    let mut drawn = drawn_now(tx)?;
    let mut new = new;
    if let Some(b) = drawn.0.filter(|_| resized && was.is_some()) {
        let by = into_room(b, page);
        if by != (0, 0) {
            new.at = GridPoint::new(new.at.x + by.0, new.at.y + by.1);
            changed |= put(tx, core, Some(object), "Title", Decoration::Title(new.clone()))?.2;
            drawn = drawn_now(tx)?;
        }
    }
    let said = json!({
        "text": new.text,
        "subtitle": new.subtitle,
        "x": new.at.x as f64 / QUANTA_PER_MU as f64,
        "y": new.at.y as f64 / QUANTA_PER_MU as f64,
        "border": new.border,
        "drawn_as": new.drawn_as,
        "size": new.size(),
        "style": new.style.as_str(),
        "weight": new.weight,
        "colour": new.colour.map(Colour),
        "outline": new.outline.map(|o| json!({ "width": o.width, "colour": Colour(o.colour) })),
        "panel": new.panel.map(Colour),
    });
    let mut value = json!({ "made": made, "changed": changed });
    let (drawn, mut notices) = drawn;
    if let Some(b) = drawn {
        let mu = |q: i64| (q as f64 / QUANTA_PER_MU as f64 * 10.0).round() / 10.0;
        let (width, height) = (mu(b.max().x - b.min().x), mu(b.max().y - b.min().y));
        value["width"] = json!(width);
        value["height"] = json!(height);
        value["at_size_1"] = json!({ "width": (width / size).round(), "height": (height / size).round() });
        fits = page.contains(b.min()) && page.contains(b.max());
        if !fits {
            let text = "The title box is {width} by {height} map units, and parts of it reach past the page's edges: give it a smaller size, a shorter title or another place.";
            notices.push(Message::new(text).with("width", Arg::Literal(width.to_string())).with("height", Arg::Literal(height.to_string())));
        }
    } else if !fits {
        notices.push(Message::new("The title is long for this map's page, so its box may reach past the page's edges. A shorter title fits."));
    }
    if let Some(role) = panel {
        let text = "The text style {style} is made for names on the {role} colour, so the whole panel is painted in it.";
        notices.push(Message::new(text).with("style", Arg::Literal(named)).with("role", Arg::Literal(role.as_str().to_owned())));
    }
    if let (Value::Object(value), Value::Object(said)) = (&mut value, said) {
        value.extend(said);
    }
    notices.extend(renamed);
    Ok(Outcome { notices, ..Outcome::value(value) })
}

/// `finish.place_key`'s parameters. Each left out stays as the map's key has it, or is chosen for a
/// new one.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPlaceKey {
    /// The panel's left edge, in map units. Given together with `y`.
    #[serde(default)]
    pub x: Option<f64>,
    /// The panel's top edge, in map units (down). Given together with `x`.
    #[serde(default)]
    pub y: Option<f64>,
    /// The text style of its entries and of the numbers, in the look or the loaded packs.
    #[serde(default)]
    pub style: Option<String>,
    /// Its heading, at most 256 bytes; an empty one takes the heading away.
    #[serde(default)]
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    pub title: Option<String>,
    /// The places to number first, in this order (ids, each once, at most 999); the rest follow in
    /// reading order. An empty list numbers them all in reading order.
    #[serde(default)]
    pub order: Option<Vec<u64>>,
}

impl ParamType for SetPlaceKey {
    fn check(&self) -> Result<(), ToolError> {
        if self.x.is_some() != self.y.is_some() {
            return Err(fantasymapcraft_engine::invalid!("x", "and `y` must be given together"));
        }
        if let Some(t) = &self.title {
            check_words("title", t, fantasymapcraft_doc::finish::MAX_KEY_TITLE)?;
        }
        if let Some(order) = &self.order {
            if order.len() > fantasymapcraft_doc::finish::MAX_PLACES {
                return Err(fantasymapcraft_engine::invalid!("order", "must name at most 999 places"));
            }
            order.iter().try_for_each(|&raw| crate::object::id(raw).map(|_| ()))?;
        }
        Ok(())
    }
}

/// As [`fantasymapcraft_engine::tools::check_name`], but blank words are taken: they take away what is there.
fn check_words(field: &'static str, words: &str, max: u64) -> Result<(), ToolError> {
    if words.trim().is_empty() && !words.chars().any(fantasymapcraft_doc::unwritable) {
        return Ok(());
    }
    fantasymapcraft_engine::tools::check_name(field, words, true, max)
}

/// The map's key of places: the lowest, when a map was made with more.
pub fn place_key(map: &Map) -> Option<(ObjectId, &PlaceKey)> {
    fantasymapcraft_doc::finish::place_key(map)
}

/// Reads the layers places stand in; writes the Finish layer, with the key there.
fn key_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut set = writes(map, map.and_then(place_key).map(|(id, _)| id));
    set.reads.insert(Key::Core(CoreKind::CityBuildings));
    set.reads.insert(Key::Core(CoreKind::CityStreets));
    set.reads.insert(Key::Core(CoreKind::CityGround));
    set
}

/// The places `key` numbers on `map`, as the result says them: number, id and name.
pub fn numbered(map: &Map, key: &PlaceKey) -> (Vec<Value>, usize) {
    let numbered = fantasymapcraft_doc::finish::numbered(map, &key.order);
    let entry = |(i, &id): (usize, &ObjectId)| json!({ "number": i + 1, "id": id.raw(), "name": fantasymapcraft_doc::finish::place_name(map, id) });
    (numbered.places.iter().enumerate().map(entry).collect(), numbered.total)
}

fn run_key(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetPlaceKey>(params)?;
    let map = tx.map()?;
    let core = core(map.kind())?;
    let there = place_key(map).map(|(id, key)| (id, key.clone()));
    if let Some((id, _)) = there {
        crate::symbol::check_unlocked(map, id)?;
    }
    let had = there.as_ref().map(|(_, key)| key);
    let extent = map.meta().extent;
    let at = match (p.x, p.y, had) {
        (Some(x), Some(y), _) => GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| ToolError::from_explain(&e))?,
        (_, _, Some(key)) => key.at,
        // A margin of a sixteenth of the map's width from its upper left corner, or inside the frame's lines where those are farther in.
        _ => {
            let (margin, room, clear) = (extent.max().x.saturating_sub(extent.min().x) / 16, room(map).min(), shorter_side(extent) / 50);
            let from = |edge: i64, room: i64| edge.saturating_add(margin).max(room.saturating_add(clear));
            GridPoint::new(from(extent.min().x, room.x), from(extent.min().y, room.y))
        }
    };
    at.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
    let order = match (&p.order, had) {
        (Some(raw), _) => {
            let mut ids = Vec::with_capacity(raw.len());
            let places: std::collections::BTreeSet<ObjectId> = fantasymapcraft_doc::finish::places(map).into_iter().collect();
            for &r in raw {
                let id = crate::object::id(r)?;
                if !places.contains(&id) {
                    return Err(ToolError::Failed(
                        Message::new("Object {id} is not one of the town's places: a key numbers buildings standing on their own and squares.")
                            .with("id", Arg::Int(i64::try_from(r).unwrap_or(i64::MAX))),
                    ));
                }
                if ids.contains(&id) {
                    return Err(fantasymapcraft_engine::invalid!("order", "names a place more than once"));
                }
                ids.push(id);
            }
            ids
        }
        (None, Some(key)) => key.order.clone(),
        (None, None) => Vec::new(),
    };
    let title = match (&p.title, had) {
        (Some(t), _) => Some(t.trim().to_owned()).filter(|t| !t.is_empty()),
        (None, Some(key)) => key.title.clone(),
        (None, None) => Some("Key".to_owned()),
    };
    let style = match (&p.style, had) {
        (Some(name), _) => crate::label::style(tx, name)?,
        (None, Some(key)) => key.style.clone(),
        (None, None) => {
            let names = crate::label::styles(tx.look()?, &fantasymapcraft_derive::map_text_packs(tx.map()?, tx.packs(), tx.look().ok()));
            let first = names.first().ok_or_else(|| ToolError::Failed(Message::new("The look and the loaded packages have no text style for the key.")))?;
            crate::label::style(tx, first)?
        }
    };
    let key = PlaceKey { at, style, title, order };
    key.validate().map_err(|e| ToolError::from_explain(&e))?;
    let map = tx.map()?;
    let (places, total) = numbered(map, &key);
    let (x, y) = (key.at.x as f64 / QUANTA_PER_MU as f64, key.at.y as f64 / QUANTA_PER_MU as f64);
    let (object, made, changed) = put(tx, core, there.map(|(id, _)| id), "Key", Decoration::PlaceKey(key))?;
    tx.report_id("object", object)?;
    let none = places.is_empty();
    let listed = places.len();
    let mut out = Outcome::value(json!({ "made": made, "changed": changed, "x": x, "y": y, "places": places, "total": total }));
    if total > listed {
        out.notices.push(
            Message::new("The town has {total} places: the key numbers the first {listed}, and its panel lists as many as it has room for, then how many more there are.")
                .with("total", Arg::Int(i64::try_from(total).unwrap_or(i64::MAX)))
                .with("listed", Arg::Int(i64::try_from(listed).unwrap_or(i64::MAX))),
        );
    }
    if none {
        out.notices.push(Message::new(
            "The key lists no places yet: a building placed on its own, such as a landmark, or a square is numbered as soon as it is on the map.",
        ));
    }
    Ok(out)
}

/// A frame's look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// One line.
    Plain,
    /// A broad line with a fine one inside it.
    Double,
    /// Dark and light boxes between two lines.
    Checked,
}

/// What stands at a frame's corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Corners {
    /// Nothing: its lines meet there.
    None,
    /// The ornament of the map's look, or of a pack the look is filled from.
    Ornament,
}

/// A kind of ornament for a frame's corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CornerKind {
    /// Leaves and scrolls (`ornament.corner`): with any frame.
    Leaves,
    /// Straight lines in steps: those for one line with a plain frame (`ornament.corner.stepped`), those for two with a double or a
    /// checked one (`ornament.corner.stepped.double`).
    Stepped,
}

impl CornerKind {
    pub const ALL: [CornerKind; 2] = [CornerKind::Leaves, CornerKind::Stepped];

    /// Its id in the command.
    pub fn id(self) -> &'static str {
        match self {
            CornerKind::Leaves => "leaves",
            CornerKind::Stepped => "stepped",
        }
    }

    /// The slot of its drawings that go with the lines of a frame of `style`.
    pub fn slot(self, style: FrameStyle) -> &'static str {
        match (self, style) {
            (CornerKind::Leaves, _) => CORNER_SLOT,
            (CornerKind::Stepped, FrameStyle::Plain) => "ornament.corner.stepped",
            (CornerKind::Stepped, FrameStyle::Double | FrameStyle::Checked) => "ornament.corner.stepped.double",
        }
    }

    /// The kind whose drawings `slot` holds, for a frame of any style; `None` for a slot of none of them, which a map may name.
    pub fn of(slot: &str) -> Option<CornerKind> {
        Self::ALL.into_iter().find(|kind| FrameStyle::ALL.into_iter().any(|style| kind.slot(style) == slot))
    }
}

/// What is seen outside a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outside {
    /// The paper alone: the map is cut at the frame's outer line.
    Paper,
    /// The map, which goes on past the frame.
    Map,
}

/// `finish.frame`'s parameters. Each left out stays as the map's frame has it, or is chosen for a
/// new one.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetFrame {
    /// How it looks.
    #[serde(default)]
    pub style: Option<Style>,
    /// How far inside the page's edge it is, in map units: 0 to 10,000, at most a quarter of the
    /// page's shorter side.
    #[serde(default)]
    pub inset: Option<f64>,
    /// How thick it is, its lines, spaces and boxes alike: 1 as its style is made, 2 twice as
    /// thick; 0.25 to 8. It grows inwards from its outer edge.
    #[serde(default)]
    pub thickness: Option<f64>,
    /// What stands at its corners. Refused when no pack the map draws from has an ornament for its kind of map.
    #[serde(default)]
    pub corners: Option<Corners>,
    /// Which kind of ornament it is: "leaves" (a new one's) or "stepped", straight lines that go with the frame's own; another style
    /// of frame then has those that go with it. Only for a frame with ornaments. Refused when no pack the map draws from has them.
    #[serde(default)]
    pub corner_kind: Option<CornerKind>,
    /// Which of the kind's drawings is shown, as a placed symbol's seed (symbol.list names one for each drawing of
    /// `ornament.corner`, `ornament.corner.stepped` for a plain frame, `ornament.corner.stepped.double` for the others): 0 for a
    /// new one or another kind. Only for a frame with ornaments.
    #[serde(default)]
    pub corner_seed: Option<u64>,
    /// How large the ornament is: 1 as the frame's own size and thickness ask, 0.5 to 2. Only for a frame with ornaments.
    #[serde(default)]
    pub corner_size: Option<f64>,
    /// What is seen outside it: "paper", the map cut at the frame's outer line (a new frame's), or "map", which goes on there. A
    /// title, a compass or a scale bar on the Finish layer may lie across the frame and is never cut; the answer counts the names that are.
    #[serde(default)]
    pub outside: Option<Outside>,
}

impl ParamType for SetFrame {
    fn check(&self) -> Result<(), ToolError> {
        if self.inset.is_some_and(|i| !(0.0..=MAX_FRAME_INSET_MU).contains(&i)) {
            return Err(fantasymapcraft_engine::invalid!("inset", "must be from 0 to 10000"));
        }
        if self.thickness.is_some_and(|t| !(MIN_FRAME_THICKNESS..=MAX_FRAME_THICKNESS).contains(&t)) {
            return Err(fantasymapcraft_engine::invalid!("thickness", "must be from 0.25 to 8"));
        }
        if self.corner_size.is_some_and(|s| !(MIN_CORNER_SIZE..=MAX_CORNER_SIZE).contains(&s)) {
            return Err(fantasymapcraft_engine::invalid!("corner_size", "must be from 0.5 to 2"));
        }
        Ok(())
    }
}

/// `finish.scale_bar`'s parameters. Each left out stays as the map's bar has it, or is chosen for a
/// new one.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetScaleBar {
    /// Where the bar's left end is, in map units. Given together with `y`.
    #[serde(default)]
    pub x: Option<f64>,
    /// The height of the bar's middle, in map units (down). Given together with `x`.
    #[serde(default)]
    pub y: Option<f64>,
    /// How far the whole bar measures, in the map's unit (25 for 25 miles): at least a
    /// hundredth of the map's width, at most all of it.
    #[serde(default)]
    pub distance: Option<f64>,
    /// How many boxes the bar is divided in, 1 to 20.
    #[serde(default)]
    pub divisions: Option<u8>,
    /// The text style of its figures, in the look or the loaded packs.
    #[serde(default)]
    pub style: Option<String>,
}

impl ParamType for SetScaleBar {
    fn check(&self) -> Result<(), ToolError> {
        if self.x.is_some() != self.y.is_some() {
            return Err(fantasymapcraft_engine::invalid!("x", "and `y` must be given together"));
        }
        if self.distance.is_some_and(|d| !d.is_finite() || d <= 0.0) {
            return Err(fantasymapcraft_engine::invalid!("distance", "must be a finite number above 0"));
        }
        if self.divisions.is_some_and(|d| !(1..=MAX_DIVISIONS).contains(&d)) {
            return Err(fantasymapcraft_engine::invalid!("divisions", "must be from 1 to 20"));
        }
        Ok(())
    }
}

/// The shortest bar, in the map's width: any number of boxes of it can be drawn on the smallest map.
const LEAST: f64 = 0.01;

/// The map's Finish layer.
fn core(kind: MapKind) -> Result<CoreKind, ToolError> {
    match kind {
        MapKind::World => Ok(CoreKind::WorldFinish),
        MapKind::City => Ok(CoreKind::CityFinish),
        MapKind::Battle => Err(fantasymapcraft_engine::invalid!("map", "has no Finish layer: that needs a World or City map")),
    }
}

/// The map's scale bar: the lowest, when a map was made with more.
pub fn scale_bar(map: &Map) -> Option<(ObjectId, &ScaleBar)> {
    decoration(map, |d| if let Decoration::ScaleBar(bar) = d { Some(bar) } else { None })
}

/// The map's frame: the lowest, when a map was made with more.
pub fn frame(map: &Map) -> Option<(ObjectId, &Frame)> {
    decoration(map, |d| if let Decoration::Frame(frame) = d { Some(frame) } else { None })
}

/// The lowest decoration of the Finish layer that `kind` takes.
fn decoration<'m, T>(map: &'m Map, kind: impl Fn(&'m Decoration) -> Option<&'m T>) -> Option<(ObjectId, &'m T)> {
    let layer = map.layer(core(map.kind()).ok()?)?;
    layer.nodes.iter().flat_map(|n| n.objects()).find_map(|&id| match map.object(id)?.payload() {
        Payload::Decoration(d) => kind(d).map(|d| (id, d)),
        _ => None,
    })
}

/// Writes what stands inside the frame too, which moves with it.
fn frame_deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut set = writes(map, map.and_then(frame).map(|(id, _)| id));
    for id in map.into_iter().flat_map(standing) {
        set.reads.insert(Key::Object(id));
        set.writes.insert(Key::Object(id));
    }
    set.reads.insert(Key::Settings);
    set
}

/// What stands on a map's Finish layer inside its frame: its title box, its scale bar and the panel of its key of places. The key's
/// numbers stand on the places, whatever moves the panel.
fn standing(map: &Map) -> impl Iterator<Item = ObjectId> {
    [title(map).map(|(id, _)| id), scale_bar(map).map(|(id, _)| id), place_key(map).map(|(id, _)| id)].into_iter().flatten()
}

/// How far a new frame, title or scale bar stays from the edge it is kept inside, in the page's shorter side.
const CLEAR: f64 = 0.01;

/// The page's shorter side, in quanta.
fn shorter_side(page: GridRect) -> i64 {
    page.max().x.saturating_sub(page.min().x).min(page.max().y.saturating_sub(page.min().y))
}

/// How deep into the page the edge of `map`'s paper goes at its deepest, in quanta: any rectangle that far in lies whole on the paper. 0
/// without paper, or with paper that goes on past the page.
fn edge_depth(map: &Map) -> i64 {
    let page = map.meta().extent;
    let Some(paper) = map.paper().filter(|_| fantasymapcraft_derive::rolled::sheet_page(map) == page) else { return 0 };
    // A sheet that cannot be made is not drawn either, and the drawing says so.
    let Ok(sheet) = fantasymapcraft_paper::bare_sheet(paper, page, &map.meta().limits, &fantasymapcraft_derive::InOrder) else { return 0 };
    let points = sheet.outline.polygons().iter().flat_map(|p| p.outer().points());
    points.map(|p| (p.x - page.min().x).min(page.max().x - p.x).min(p.y - page.min().y).min(page.max().y - p.y)).max().unwrap_or(0).max(0)
}

/// Where a new title, key or scale bar of `map` may stand: within the frame's lines, or on the paper without one.
fn room(map: &Map) -> GridRect {
    let page = map.meta().extent;
    fantasymapcraft_derive::frame_inside(map).or_else(|| inset(page, edge_depth(map))).unwrap_or(page)
}

/// `r` with `by` quanta off each side; `None` when nothing is left.
fn inset(r: GridRect, by: i64) -> Option<GridRect> {
    let (lo, hi) = (GridPoint::new(r.min().x + by, r.min().y + by), GridPoint::new(r.max().x - by, r.max().y - by));
    (lo.x < hi.x && lo.y < hi.y).then(|| GridRect::new(lo, hi))
}

/// How far `b` moves to lie in `room`; not at all along a side it is too long for.
fn into_room(b: GridRect, room: GridRect) -> (i64, i64) {
    let along = |lo: i64, hi: i64, [least, most]: [i64; 2]| if hi - lo > most - least { 0 } else { (least - lo).max(0) - (hi - most).max(0) };
    (along(b.min().x, b.max().x, [room.min().x, room.max().x]), along(b.min().y, b.max().y, [room.min().y, room.max().y]))
}

/// Where the Finish layer's object `id` is drawn: of a key its panel, as the places are put aside with their layers ([`crate::object_bounds`]).
fn drawn_box(tx: &Tx<'_>, core: CoreKind, id: ObjectId) -> Result<Option<GridRect>, ToolError> {
    let map = tx.map()?;
    let Some(object) = map.object(id) else { return Ok(None) };
    Ok(crate::object_bounds::Boxes::of(tx, map, std::iter::once((core, object)))?.bounds(map, object))
}

/// Moves the title, scale bar or key `id` so that what is drawn of it lies in `room`, and a little off its edges where there is room for
/// that. Whether it moved.
fn bring_in(tx: &mut Tx<'_>, core: CoreKind, id: ObjectId, room: GridRect) -> Result<bool, ToolError> {
    let Some(b) = drawn_box(tx, core, id)? else { return Ok(false) };
    if room.contains(b.min()) && room.contains(b.max()) {
        return Ok(false);
    }
    let clear = (shorter_side(tx.map()?.meta().extent) as f64 * 2.0 * CLEAR) as i64;
    let by = into_room(b, inset(room, clear).unwrap_or(room));
    if by == (0, 0) {
        return Ok(false);
    }
    let map = tx.map()?;
    let mut content = map.object(id).ok_or(fantasymapcraft_engine::invalid!("map", "has no such object"))?.content().clone();
    let at = match &mut content.payload {
        Payload::Decoration(Decoration::Title(TitleBox { at, .. }) | Decoration::ScaleBar(ScaleBar { at, .. }) | Decoration::PlaceKey(PlaceKey { at, .. })) => {
            at
        }
        _ => return Ok(false),
    };
    *at = GridPoint::new(at.x + by.0, at.y + by.1);
    tx.apply(Patch::ObjectReplace { id, content })?;
    Ok(true)
}

/// Where a bar of `length_mu` from `at` ends.
pub(crate) fn right_end(at: GridPoint, length_mu: f64) -> GridPoint {
    GridPoint::new(at.x.saturating_add((length_mu * QUANTA_PER_MU as f64).ceil() as i64), at.y)
}

/// Reads what a map unit measures; writes the Finish layer, with the bar there.
fn deps(_: &Value, map: Option<&Map>) -> ReadWriteSet {
    let mut set = writes(map, map.and_then(scale_bar).map(|(id, _)| id));
    set.reads.insert(Key::Settings);
    set
}

/// Writes the Finish layer, with the decoration `there`.
fn writes(map: Option<&Map>, there: Option<ObjectId>) -> ReadWriteSet {
    let mut writes = Keys::NONE;
    let frame = map.and_then(frame).map(|(id, _)| id);
    if let Some(core) = map.and_then(|m| core(m.kind()).ok()) {
        writes.insert(Key::Core(core));
    }
    if let Some(id) = there {
        writes.insert(Key::Object(id));
    }
    let mut set = ReadWriteSet::edits(writes, 1);
    // What is new stays clear of the frame's lines and the paper's edge.
    set.reads.insert(Key::Paper);
    if let Some(id) = frame {
        set.reads.insert(Key::Object(id));
    }
    set
}

/// Stores `new` in place of the decoration `there`, or as a new object named `name`: its id, and
/// whether it was made and changed.
fn put(tx: &mut Tx<'_>, core: CoreKind, there: Option<ObjectId>, name: &str, new: Decoration) -> Result<(ObjectId, bool, bool), ToolError> {
    let map = tx.map()?;
    let Some(id) = there else {
        let layer = crate::line::target_layer(map, core, None)?;
        let id = tx.allocate()?;
        tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id, content: ObjectContent::new(name, Payload::Decoration(new)) })?;
        return Ok((id, true, true));
    };
    let mut content = map.object(id).ok_or(fantasymapcraft_engine::invalid!("map", "has no such object"))?.content().clone();
    let new = Payload::Decoration(new);
    let changed = content.payload != new;
    if changed {
        content.payload = new;
        tx.apply(Patch::ObjectReplace { id, content })?;
    }
    Ok((id, false, changed))
}

fn run_frame(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetFrame>(params)?;
    let map = tx.map()?;
    let core = core(map.kind())?;
    let there = frame(map).map(|(id, f)| (id, f.clone()));
    if let Some((id, _)) = there {
        crate::symbol::check_unlocked(map, id)?;
    }
    let page = map.meta().extent;
    let side = page.max().x.saturating_sub(page.min().x).min(page.max().y.saturating_sub(page.min().y)) as f64 / QUANTA_PER_MU as f64;
    let inset_mu = match (p.inset, &there) {
        (Some(i), _) => i,
        (None, Some((_, f))) => f.inset_mu,
        // Clear of the paper's torn edge, which it would run out over.
        (None, None) => (side / 50.0).max(edge_depth(map) as f64 / QUANTA_PER_MU as f64 + side * CLEAR).min(side / 4.0).min(MAX_FRAME_INSET_MU),
    };
    // What stands inside the frame, or on a page that had none, and where that is.
    let was = room(map);
    let mut inside = Vec::new();
    for id in standing(map).collect::<Vec<_>>() {
        if drawn_box(tx, core, id)?.is_some_and(|b| was.contains(b.min()) && was.contains(b.max())) {
            inside.push(id);
        }
    }
    let map = tx.map()?;
    // The stored one too, when it is kept: a change that would not be drawn is no success.
    if inset_mu > side / 4.0 {
        return Err(fantasymapcraft_engine::invalid!("inset", "must be at most a quarter of the page's shorter side"));
    }
    let style = match p.style {
        Some(Style::Plain) => Some(FrameStyle::Plain),
        Some(Style::Double) => Some(FrameStyle::Double),
        Some(Style::Checked) => Some(FrameStyle::Checked),
        None => None,
    };
    let stored = match (style, &there) {
        (None, Some((_, f))) if FrameStyle::of(&f.frame).is_none() => {
            return Err(ToolError::Failed(Message::new("This version does not know the map's frame, so it cannot change it. Give a style to replace it.")));
        }
        (None, Some((_, f))) => f.frame.clone(),
        (style, _) => style.unwrap_or(FrameStyle::Double).reference().map_err(|e| ToolError::from_explain(&e))?,
    };
    // As its style is made, it is stored as ever.
    let thickness = match (p.thickness, &there) {
        (Some(t), _) => Some(t).filter(|t| *t != 1.0),
        (None, Some((_, f))) => f.thickness,
        (None, None) => None,
    };
    let mut corners = match (p.corners, &there) {
        (Some(Corners::None), _) => None,
        (Some(Corners::Ornament), Some((_, Frame { corners: Some(had), .. }))) => Some(had.clone()),
        (Some(Corners::Ornament), _) => Some(FrameCorners { slot: slot_ref(CORNER_SLOT)?, variant_seed: Seed(0), size: None }),
        (None, Some((_, f))) => f.corners.clone(),
        (None, None) => None,
    };
    let new_corners = corners.is_some() && there.as_ref().is_none_or(|(_, f)| f.corners.is_none());
    let mut unpaired = false;
    match (p.corner_kind, &mut corners) {
        (Some(_), None) => return Err(fantasymapcraft_engine::invalid!("corner_kind", "is for a frame whose `corners` are an ornament")),
        // Straight lines go with the frame's own: asked for, or with another style. What the map has otherwise stays as it is.
        (kind, Some(c)) if kind.is_some() || p.style.is_some() || new_corners => {
            let was = CornerKind::of(c.slot.as_str());
            if let (Some(kind), Some(style)) = (kind.or(was), FrameStyle::of(&stored)) {
                let slot = slot_ref(kind.slot(style))?;
                let there_are = corner_pack(map, tx.packs(), tx.look().ok(), slot.as_str()).is_some();
                if !there_are && (p.corner_kind.is_some() || new_corners) {
                    let text = match kind {
                        CornerKind::Leaves if new_corners => {
                            "No package this map draws from has a corner ornament for {mode} maps, so the frame's corners stay plain."
                        }
                        CornerKind::Leaves => "No package this map draws from has leaves for a frame's corners on {mode} maps, so they stay as they are.",
                        CornerKind::Stepped => "No package this map draws from has stepped corners for {mode} maps, so the frame's corners stay as they are.",
                    };
                    let mode = crate::symbol::mode_of(map.kind()).id().to_owned();
                    return Err(ToolError::Failed(Message::new(text).with("mode", Arg::Literal(mode))));
                }
                // Where no pack has the others, those it has stay, and it is said.
                unpaired = !there_are && slot != c.slot;
                if !unpaired {
                    c.slot = slot;
                }
                if was != Some(kind) {
                    c.variant_seed = Seed(0);
                }
            }
        }
        _ => {}
    }
    match (p.corner_seed, &mut corners) {
        (Some(seed), Some(c)) => c.variant_seed = Seed(seed),
        (Some(_), None) => return Err(fantasymapcraft_engine::invalid!("corner_seed", "is for a frame whose `corners` are an ornament")),
        (None, _) => {}
    }
    match (p.corner_size, &mut corners) {
        // As the frame asks, it is stored as ever.
        (Some(size), Some(c)) => c.size = Some(size).filter(|s| *s != 1.0),
        (Some(_), None) => return Err(fantasymapcraft_engine::invalid!("corner_size", "is for a frame whose `corners` are an ornament")),
        (None, _) => {}
    }
    // Said when they are asked for, as look.apply says it of what is on the map.
    let borrowed = corners.as_ref().filter(|_| p.corners.is_some() || p.corner_kind.is_some()).and_then(|c| {
        let own = tx.look().ok()?;
        let pack = corner_pack(map, tx.packs(), Some(own), c.slot.as_str())?;
        (pack.look(&own.id) != Some(own)).then(|| (own.name.clone(), pack.manifest().name.clone()))
    });
    let outside = match (p.outside, &there) {
        (Some(Outside::Paper), _) | (None, None) => Some(FrameOutside::Paper),
        (Some(Outside::Map), _) => None,
        (None, Some((_, f))) => f.outside,
    };
    let new = Frame { frame: stored, inset_mu, thickness, corners, outside };
    new.validate().map_err(|e| ToolError::from_explain(&e))?;
    let (said_thickness, said) = (new.thickness(), new.frame.id.as_str().trim_start_matches("frame.").to_owned());
    let said_corners = new.corners.as_ref().map_or("none", |_| "ornament");
    let corner_size = new.corners.as_ref().map(FrameCorners::size);
    // A slot of no kind of ours by its own name.
    let corner_kind = new.corners.as_ref().map(|c| CornerKind::of(c.slot.as_str()).map_or_else(|| c.slot.as_str().to_owned(), |k| k.id().to_owned()));
    let (object, made, changed) = put(tx, core, there.map(|(id, _)| id), "Frame", Decoration::Frame(new))?;
    tx.report_id("object", object)?;
    let value = json!({ "made": made, "changed": changed, "style": said, "inset": inset_mu, "thickness": said_thickness, "corners": said_corners });
    let mut outcome = Outcome::value(value);
    // It stays inside, where the frame now has its lines elsewhere.
    let now = room(tx.map()?);
    if now != was {
        let mut moved = Vec::new();
        for id in inside {
            if crate::symbol::check_unlocked(tx.map()?, id).is_ok() && bring_in(tx, core, id, now)? {
                moved.push(id.raw());
            }
        }
        if !moved.is_empty() {
            outcome.notices.push(Message::plural(MOVED_IN.0, MOVED_IN.1, moved.len() as u64));
        }
        outcome.value["moved_in"] = json!(moved);
    }
    if let Some(size) = corner_size {
        outcome.value["corner_size"] = json!(size);
    }
    if let Some(kind) = corner_kind {
        outcome.value["corner_kind"] = json!(kind);
    }
    if unpaired {
        outcome.notices.push(Message::new("No package this map draws from has stepped corners that go with the frame's lines: they stay as they are."));
    }
    outcome.value["outside"] = json!(if outside.is_some() { "paper" } else { "map" });
    if outside.is_some() {
        let cut = names_cut(tx)?;
        outcome.value["names_cut"] = json!(cut.len());
        outcome.value["cut"] = cut.iter().take(fantasymapcraft_derive::MAX_NAMED).map(|(_, text)| text.as_str()).collect();
        if !cut.is_empty() {
            let shown =
                cut.iter().take(fantasymapcraft_derive::MAX_NAMED).map(|(id, text)| format!("\"{text}\" ({})", id.raw())).collect::<Vec<_>>().join(", ");
            let more = cut.len().saturating_sub(fantasymapcraft_derive::MAX_NAMED);
            let shown = if more > 0 { format!("{shown}, … (+{more})") } else { shown };
            outcome.notices.push(Message::plural(CUT_NAMES.0, CUT_NAMES.1, cut.len() as u64).with("names", Arg::Text(shown)));
        }
    }
    if let Some((look, pack)) = borrowed {
        let text = Message::new("{look} has no corner ornament of its own: the frame's is drawn from {pack}.");
        outcome.notices.push(text.with("look", Arg::Literal(look)).with("pack", Arg::Literal(pack)));
    }
    Ok(outcome)
}

/// What is said of a title, scale bar or key that a frame moved, for its lines would have crossed it.
const MOVED_IN: (&str, &str) = (
    "{n} thing that would have been under the frame's lines was moved inside it.",
    "{n} things that would have been under the frame's lines were moved inside it.",
);

/// What is said of the names a frame cuts, of one and of several. The answer has the first of them in `cut`, for a host that says it
/// in its own words.
pub const CUT_NAMES: (&str, &str) = ("{n} name is cut by the frame: {names}.", "{n} names are cut by the frame: {names}.");

/// The names of the map that its frame cuts, whole or in part, each with its text.
fn names_cut(tx: &Tx<'_>) -> Result<Vec<(ObjectId, String)>, ToolError> {
    let map = tx.map()?;
    let Some(inside) = fantasymapcraft_derive::map_end(map) else { return Ok(Vec::new()) };
    let core = match map.kind() {
        MapKind::World => CoreKind::WorldNames,
        MapKind::City => CoreKind::CityNames,
        MapKind::Battle => return Ok(Vec::new()),
    };
    let ids = map.layer(core).into_iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects());
    let names: Vec<_> = ids.filter_map(|&id| map.object(id)).filter(|o| matches!(o.payload(), Payload::Label(_))).collect();
    let boxes = crate::object_bounds::Boxes::of(tx, map, names.iter().map(|o| (core, *o)))?;
    let past = |b: fantasymapcraft_geom::GridRect| !(inside.contains(b.min()) && inside.contains(b.max()));
    Ok(names.into_iter().filter(|o| boxes.bounds(map, o).is_some_and(past)).map(|o| (o.id(), crate::object::resolved_name(o).into_owned())).collect())
}

/// `slot` as a frame stores it.
fn slot_ref(slot: &str) -> Result<fantasymapcraft_doc::RefId, ToolError> {
    crate::symbol::slot_ref(&SlotId::new(slot).map_err(|e| ToolError::from_explain(&e))?)
}

/// The pack of `packs` whose drawing of `slot` a frame's corners on `map` in `look` are given, if there is one for its kind of map.
pub fn corner_pack(map: &Map, packs: &[Arc<Pack>], look: Option<&Look>, slot: &str) -> Option<Arc<Pack>> {
    let mode = crate::symbol::mode_of(map.kind());
    let slot = SlotId::new(slot).ok()?;
    fantasymapcraft_derive::map_packs(map, packs, look).into_iter().find(|p| {
        let theme = look.and_then(|l| p.look_theme(l));
        !p.fills(&slot, mode, theme).is_empty()
    })
}

/// The largest of 1, 2 and 5 times a power of ten that is at most `most`, with the boxes it divides
/// into evenly.
fn round_distance(most: f64) -> (f64, u8) {
    let text = format!("{most:e}");
    let (digits, power) = text.split_once('e').unwrap_or(("1", "0"));
    let first = match digits.parse::<f64>().unwrap_or(1.0) {
        d if d >= 5.0 => 5,
        d if d >= 2.0 => 2,
        _ => 1,
    };
    (format!("{first}e{power}").parse().unwrap_or(most), if first == 5 { 5 } else { 4 })
}

/// The least of 1, 2 and 5 times a power of ten that is at least `least`.
pub(crate) fn round_up(least: f64) -> f64 {
    let (below, _) = round_distance(least);
    if below >= least {
        return below;
    }
    // The next one up is 2 or 2.5 times it.
    let first = format!("{below:e}");
    if first.starts_with('2') { below / 2.0 * 5.0 } else { below * 2.0 }
}

/// The boxes a distance the user chose divides into: 5 for 5 and 25, 3 for 3 and 60, else 4.
fn boxes(distance: f64) -> u8 {
    let digits = format!("{distance:e}");
    let digits: u64 = digits.split('e').next().unwrap_or("1").replace('.', "").parse().unwrap_or(1);
    match digits {
        d if d.is_multiple_of(5) => 5,
        d if d.is_multiple_of(3) => 3,
        _ => 4,
    }
}

fn run(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<SetScaleBar>(params)?;
    let map = tx.map()?;
    let core = core(map.kind())?;
    let Some(distance) = map.settings().distance.clone() else {
        return Err(ToolError::Failed(Message::new("The map does not say what it measures yet. Set that first (map.set_distance), such as 500 miles across.")));
    };
    let extent = map.meta().extent;
    let (left, width) = (extent.min().x, extent.max().x.saturating_sub(extent.min().x));
    let width_mu = width as f64 / QUANTA_PER_MU as f64;
    let there = scale_bar(map).map(|(id, bar)| (id, bar.clone()));
    if let Some((id, _)) = there {
        crate::symbol::check_unlocked(map, id)?;
    }
    let had = there.as_ref().map(|(_, bar)| bar);
    let (length_mu, divisions) = match (p.distance, had) {
        (Some(d), _) => {
            let length = d / distance.per_mu;
            let refused = if !length.is_finite() || length > width_mu.min(MAX_SCALE_BAR_MU) {
                Some(Message::new("A bar of {distance} {unit} is longer than the map is wide."))
            } else if length < width_mu * LEAST {
                Some(Message::new("A bar of {distance} {unit} is too short to read: it is less than a hundredth of the map's width."))
            } else {
                None
            };
            if let Some(message) = refused {
                return Err(ToolError::Failed(message.with("distance", Arg::Literal(d.to_string())).with("unit", Arg::Literal(distance.unit.clone()))));
            }
            (length, boxes(d))
        }
        (None, Some(bar)) => (bar.length_mu, bar.divisions),
        (None, None) => {
            let (d, boxes) = round_distance(width_mu * distance.per_mu / 4.0);
            (d / distance.per_mu, boxes)
        }
    };
    let at = match (p.x, p.y, had) {
        (Some(x), Some(y), _) => GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| ToolError::from_explain(&e))?,
        (_, _, Some(bar)) => bar.at,
        // A margin of a sixteenth of the map's width from its left and lower edges.
        _ => GridPoint::new(left.saturating_add(width / 16), extent.max().y.saturating_sub(width / 16)),
    };
    for end in [at, right_end(at, length_mu)] {
        end.check(&map.meta().limits).map_err(|e| ToolError::from_explain(&e))?;
    }
    let style = match (&p.style, had) {
        (Some(name), _) => crate::label::style(tx, name)?,
        (None, Some(bar)) => bar.style.clone(),
        (None, None) => {
            let names = crate::label::styles(tx.look()?, &fantasymapcraft_derive::map_text_packs(tx.map()?, tx.packs(), tx.look().ok()));
            let first = names.first().ok_or_else(|| ToolError::Failed(Message::new("The look and the loaded packages have no text style for the figures.")))?;
            crate::label::style(tx, first)?
        }
    };
    let bar = ScaleBar { at, length_mu, divisions: p.divisions.unwrap_or(divisions), style };
    bar.validate().map_err(|e| ToolError::from_explain(&e))?;
    let mut drawn = bar.clone();
    let measures = bar.length_mu * distance.per_mu;
    let inside = room(tx.map()?);
    let (object, made, mut changed) = put(tx, core, there.map(|(id, _)| id), "Scale bar", Decoration::ScaleBar(bar))?;
    tx.report_id("object", object)?;
    // Told no place, a new one and one of another length lie whole inside the frame, or on the paper.
    if p.x.is_none() && (made || p.distance.is_some()) {
        changed |= bring_in(tx, core, object, inside)?;
        if let Some((_, now)) = scale_bar(tx.map()?) {
            drawn = now.clone();
        }
    }
    Ok(Outcome::value(json!({
        "made": made,
        "changed": changed,
        "distance": measures,
        "unit": distance.unit,
        "length_mu": drawn.length_mu,
        "divisions": drawn.divisions,
        "x": drawn.at.x as f64 / QUANTA_PER_MU as f64,
        "y": drawn.at.y as f64 / QUANTA_PER_MU as f64,
    })))
}

#[cfg(test)]
mod tests {
    use super::{boxes, round_distance};

    /// The bar a map gets measures a round number of at most what was asked, and not less than two
    /// fifths of it, from the smallest to the largest map.
    #[test]
    fn a_new_bar_is_round_and_fills_its_part_of_the_map() {
        for most in [1.3e-6, 0.07, 0.99, 1.0, 24.0, 49.9, 128.0, 5e3, 7.7e11] {
            let (d, n) = round_distance(most);
            assert!(d <= most && d >= most * 0.4, "{d} of {most}");
            assert!([1, 2, 5].iter().any(|f| format!("{d:e}").starts_with(&f.to_string())), "{d}");
            assert!(format!("{:e}", d / f64::from(n)).len() <= 7, "{d} in {n}");
        }
        assert_eq!([25.0, 60.0, 80.0, 1.5].map(boxes), [5, 3, 4, 5]);
    }
}
