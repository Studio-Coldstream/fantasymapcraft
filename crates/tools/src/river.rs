//! `river.draw`, `river.edit` and `river.reseed`: the river line tool's rivers (D56, N-W-06), kept
//! as their steps, preset and seed and drawn from them (LI3). `river.brush`, the river brush's
//! freehand crack that cuts the coast from the sea, is [`brush`]'s (D55, R5 LI4).
//!
//! **The mouth** (D55, D56; HP-06's solution note): the end at water, else the first step (see
//! [`crate::line`] for what is water). `river.draw` decides it and what each end meets from the
//! map. `river.edit` keeps them unless it moves an end step: then an end that joins a line or
//! region it still meets (inside the region, or the line as `lines` draws it) keeps it, else what
//! it meets is found again; and where an end is in other water than before, the mouth is chosen as for a river
//! drawn so, else it is the one it was. A caller may also set either by hand.
//! Of two ends at water the mouth is the one at the sea, else the one in a river, else the first; a lake cut out of the land is no sea, so
//! a river drawn from one down to the coast flows there, whichever end was drawn first ([`crate::joins::mouth`]).
//!
//! **What stays.** An edit keeps the river's id, preset and seed unless it changes them; a reseed
//! changes only the seed. Both keep the river's recipe version (D100): `river.draw` gives a new
//! river the newest (`lines::RECIPE_VERSION`), and an older river keeps its shape until a later
//! command upgrades it (not here). Recipe 1 has no irregularity, so setting one on such a river is
//! refused by name. Every river is built by `lines` before it is staged, so a preset, seed or
//! steps it refuses are refused, by name, with nothing changed. Each command is one transaction,
//! so one undo step; locked rivers and layers refuse (D54).
//!
//! **Status** (moved from the card). Saved river presets are not pack items yet: the caller gives
//! the settings, or `DEFAULT_PRESET` applies (R5 LI1b: natural irregularity 0.6, also when a
//! preset leaves it out; no command upgrades an old river's recipe yet). Line ends are found when
//! drawn or moved, not after land edits.
//!
//! **Ends in other water** ([`crate::joins`]): an end drawn or moved into another river joins it, and one drawn short of it when it is given a `snap`; one that joins a river or a lake,
//! found or asked for, is let into it, and the outcome says where it lies then (`let_in`).

use fantasymapcraft_base::{Message, ObjectId, Seed};
use fantasymapcraft_doc::line::FIRST_RIVER_RECIPE;
use fantasymapcraft_doc::{Line, LineEnd, LineShape, LineSide, Map, ObjectContent, Payload, RiverPreset, StyleOverrides};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, Key, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_lines::RECIPE_VERSION;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::line::{
    End, Ends, Kind, Point, Side, StepEdit, check_edits, check_ends, check_name, check_steps, checked, detect, detect_reads, edited, end_json, grid, joined_by,
    line_keys, line_of, line_scale, side_json, still_meets, stored_end, target_core, target_layer,
};
use crate::object::ids;
use crate::symbol::{LineColours, seed_for};

pub mod brush;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "river.draw",
        title: "Draw river",
        summary: "Draw a seeded river through 2 to 4096 points in map units. Endpoint contacts determine its mouth: prefer sea, then another river, then the larger lake (unless both ends are explicit). Otherwise prefer a direct water contact over a snapped one, then the first endpoint. With no water contact, the first endpoint is the mouth. Contacts may move endpoints into the joined water. Omitted preset settings produce a natural river scaled to this map.",
        beginner: "Click a few points and get a winding river, wide at the sea and pointed inland.",
        area: Area::River,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<DrawRiver>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: draw_deps,
        run: draw,
    },
    ToolSpec {
        id: "river.edit",
        title: "Edit river",
        summary: "Inserts, moves or deletes a river's steps, changes its preset, mouth or ends, or renames it, keeping its id and seed.",
        beginner: "Change a river's points or settings.",
        area: Area::River,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<EditRiver>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: edit_deps,
        run: edit,
    },
    ToolSpec {
        id: "river.reseed",
        title: "Reseed river",
        summary: "Gives rivers new meanders and banks from a new seed, keeping their steps, preset and ends.",
        beginner: "Let a river wind a different way.",
        area: Area::River,
        modes: ModeSet::WORLD.union(ModeSet::CITY),
        effects: Effects::EDITS,
        params: Params::of::<ReseedRiver>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: reseed_deps,
        run: reseed,
    },
    brush::SPEC,
];

/// A river preset (D56): the settings that shape a river along its steps, in map units ([`PresetChange`] says what each
/// does).
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub amplitude: f64,
    pub wavelength: f64,
    pub mouth_width: f64,
    pub taper: f64,
    pub jaggedness: f64,
    pub irregularity: f64,
}

/// The irregularity of a natural river (D100), and of a preset that leaves it out.
pub const NATURAL_IRREGULARITY: f64 = 0.6;

/// The preset a river is drawn with when none is given, as it is on a map 512 map units across:
/// its lengths follow the map's extent ([`default_preset`]).
pub const DEFAULT_PRESET: Preset =
    Preset { amplitude: 4.0, wavelength: 24.0, mouth_width: 4.0, taper: 0.6, jaggedness: 0.3, irregularity: NATURAL_IRREGULARITY };

/// The taper of a river as wide all along as at its mouth.
pub const EVEN: f64 = -1.0;

/// The taper of a new river that comes out of a lake: it starts with this share of its mouth's width, not as a point.
const OUT_OF_A_LAKE: f64 = -0.4;

/// [`DEFAULT_PRESET`] on this map.
fn default_preset(map: &Map) -> Preset {
    let (d, k) = (DEFAULT_PRESET, line_scale(map));
    Preset { amplitude: d.amplitude * k, wavelength: d.wavelength * k, mouth_width: d.mouth_width * k, ..d }
}

/// How wide a new river's mouth is on `map`, unless it is given a width.
pub fn usual_width(map: &Map) -> f64 {
    default_preset(map).mouth_width
}

/// The width of banks that are seen but thin, as a share of a usual river's width.
pub const THIN_BANK: f64 = 0.06;

/// How wide a new river's banks are on the map of `tx`, unless it is told: thin on a World map whose look draws them as a hairline
/// ([`fantasymapcraft_derive::build::BANK_MU`]), where a river in a pale water colour could hardly be seen; else as the look has
/// them. A river already there keeps what it has.
pub(crate) fn new_bank(tx: &Tx<'_>) -> Option<f64> {
    let (map, look) = (tx.map().ok()?, tx.look().ok()?);
    let hairline = fantasymapcraft_derive::build::BANK_MU;
    // Rounded as the editor's choice of it is.
    let thin = (THIN_BANK * usual_width(map) * 100.0).round() / 100.0;
    let faint = map.kind() == fantasymapcraft_doc::MapKind::World && fantasymapcraft_derive::build::river_bank_mu(look) <= hairline;
    (faint && thin > hairline).then_some(thin)
}

impl Preset {
    fn stored(self) -> RiverPreset {
        RiverPreset {
            amplitude_mu: self.amplitude,
            wavelength_mu: self.wavelength,
            mouth_width_mu: self.mouth_width,
            taper: self.taper,
            jaggedness: self.jaggedness,
            irregularity: self.irregularity,
            bank_mu: None,
        }
    }
}

/// Refuses a preset `lines` refuses, naming the setting (as the newest recipe takes it).
fn check_preset(p: &RiverPreset) -> Result<(), ToolError> {
    crate::line::river_preset(p, Seed(0), RECIPE_VERSION).check().map_err(|e| ToolError::BadParams { detail: fantasymapcraft_base::Explain::message(&e) })
}

/// A river's settings, in map units. One left out is, for a new river, a natural river's as it suits the map's size, and
/// for one that is changed as it was.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PresetChange {
    /// How far it may wander from its steps, 0 to 10000; at 0 it runs through them in one smooth curve (a river drawn by an
    /// earlier version of the app: straight from step to step).
    #[serde(default)]
    pub amplitude: Option<f64>,
    /// One meander's length along the line, 1 to 100000.
    #[serde(default)]
    pub wavelength: Option<f64>,
    /// Its width at the mouth, 0.01 to 5000.
    #[serde(default)]
    pub mouth_width: Option<f64>,
    /// The same as `mouth_width`, as a road's is named.
    #[serde(default)]
    pub width: Option<f64>,
    /// How long the inland point is, 0 to 1. Below 0 the river does not come to a point: it starts with that share of its
    /// mouth's width, and at -1 it is as wide all along, as a line drawn with one pen. Left out, a new river that comes out of a
    /// lake starts with 0.4 of it.
    #[serde(default)]
    pub taper: Option<f64>,
    /// How rough the banks are, 0 to 1.
    #[serde(default)]
    pub jaggedness: Option<f64>,
    /// How often and how far the meander breaks its even rhythm (kinks, straighter stretches,
    /// bends that grow and shrink, a rough inlet), 0 to 1.
    #[serde(default)]
    pub irregularity: Option<f64>,
    /// How wide its banks are drawn, in map units: 0.01 to 1000, 0 for none, or `look`, as the look draws them. Left out, an edit
    /// keeps them, and a new river has the look's, but thin ones that are seen where those are a hairline.
    #[serde(default)]
    pub bank: Option<Bank>,
}

/// The width of a river's banks: in map units, or the look's.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Bank {
    Width(f64),
    Named(NamedBank),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NamedBank {
    /// As the look has them.
    Look,
}

/// Refuses a width no bank may have.
pub(crate) fn check_bank(bank: Option<Bank>) -> Result<(), ToolError> {
    if let Some(Bank::Width(w)) = bank
        && w != 0.0
        && !(fantasymapcraft_doc::line::MIN_ROUTE_WIDTH_MU..=fantasymapcraft_doc::line::MAX_ROUTE_WIDTH_MU).contains(&w)
    {
        return Err(fantasymapcraft_engine::invalid!("bank", "must be 0, 0.01 to 1000 map units, or `look`"));
    }
    Ok(())
}

impl PresetChange {
    fn settings(&self) -> [Option<f64>; 6] {
        [self.amplitude, self.wavelength, self.mouth_width.or(self.width), self.taper, self.jaggedness, self.irregularity]
    }

    /// Refuses its one width given by both its names.
    fn check(&self) -> Result<(), ToolError> {
        if self.mouth_width.is_some() && self.width.is_some() {
            return Err(fantasymapcraft_engine::invalid!("mouth_width", "and `width` are the same: give one of them"));
        }
        check_bank(self.bank)
    }

    fn is_empty(&self) -> bool {
        self.settings().iter().all(Option::is_none) && self.bank.is_none()
    }

    fn applied(&self, p: RiverPreset) -> RiverPreset {
        RiverPreset {
            amplitude_mu: self.amplitude.unwrap_or(p.amplitude_mu),
            wavelength_mu: self.wavelength.unwrap_or(p.wavelength_mu),
            mouth_width_mu: self.mouth_width.or(self.width).unwrap_or(p.mouth_width_mu),
            taper: self.taper.unwrap_or(p.taper),
            jaggedness: self.jaggedness.unwrap_or(p.jaggedness),
            irregularity: self.irregularity.unwrap_or(p.irregularity),
            bank_mu: match self.bank {
                Some(Bank::Width(w)) => Some(w),
                Some(Bank::Named(NamedBank::Look)) => None,
                None => p.bank_mu,
            },
        }
    }
}

/// `river.draw`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawRiver {
    /// 2 to 4096 steps in map units, at least two of them apart.
    pub steps: Vec<Point>,
    /// Its settings; when left out, a natural river as wide as suits the map's size (a mouth of 16 map
    /// units on a map 2048 across).
    #[serde(default)]
    pub preset: Option<PresetChange>,
    /// The seed of its meanders and banks; derived from the transaction when left out.
    #[serde(default)]
    pub seed: Option<u64>,
    /// What the ends meet: found when left out (a lake or another river it ends in, or the sea). An end that joins a river or a
    /// lake is let into it: its step moves to the middle of the river, or into the lake. With `snap`, one that ends short of any
    /// water joins the river or lake nearest to it within the reach. The mouth is the end at the sea, else in a river, else in a lake, whichever was drawn first;
    /// water that land lies all round is a lake.
    #[serde(default)]
    pub ends: Option<Ends>,
    /// Colours of its own by role, `#rrggbb`: `{"sea": "#7f9aa8"}` for its water (`water` on a City map), `water_ink` for its
    /// banks (`ink` there). The look's when left out.
    #[serde(default)]
    pub colours: LineColours,
    /// At most 256 bytes; "River" when left out.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
    /// The core layer (`world.water`); the map's water layer when left out.
    #[serde(default)]
    pub core: Option<String>,
    /// The user layer to draw into; the core layer's current one when left out.
    #[serde(default)]
    pub layer: Option<u64>,
}

impl ParamType for DrawRiver {
    fn check(&self) -> Result<(), ToolError> {
        check_steps(&self.steps)?;
        self.preset.unwrap_or_default().check()?;
        check_preset(&self.preset.unwrap_or_default().applied(DEFAULT_PRESET.stored()))?;
        self.colours.check()?;
        check_ends(self.ends.as_ref())?;
        check_name(self.name.as_deref(), false)?;
        if let Some(layer) = self.layer {
            crate::object::id(layer)?;
        }
        Ok(())
    }
}

/// `river.edit`'s parameters: at least one change.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditRiver {
    /// The river.
    pub id: u64,
    /// Step edits, applied in order; at most 1024.
    #[serde(default)]
    pub steps: Vec<StepEdit>,
    /// New preset settings.
    #[serde(default)]
    pub preset: Option<PresetChange>,
    /// Which end is the mouth; when left out, the one it was, but for an end that comes into other water (`ends`).
    #[serde(default)]
    pub mouth: Option<Side>,
    /// What the ends meet. An end that joins a river or a lake is let into it: its step moves to the middle of the river, or into
    /// the lake. With `snap`, one that ends short of any water joins the river or lake nearest to it within the reach. Where an end is
    /// in other water than before, the mouth is chosen again as `river.draw` does, unless `mouth` says otherwise.
    #[serde(default)]
    pub ends: Option<Ends>,
    /// A new name, at most 256 bytes.
    #[schemars(transform = fantasymapcraft_engine::tools::describe_name)]
    #[serde(default)]
    pub name: Option<String>,
}

impl ParamType for EditRiver {
    fn check(&self) -> Result<(), ToolError> {
        crate::object::id(self.id)?;
        check_edits(&self.steps)?;
        check_ends(self.ends.as_ref())?;
        check_name(self.name.as_deref(), false)?;
        let preset = self.preset.unwrap_or_default();
        preset.check()?;
        if let Some(bad) = preset.settings().into_iter().flatten().find(|v| !v.is_finite()) {
            return Err(ToolError::BadParams {
                detail: fantasymapcraft_base::Message::new("The parameters do not fit this command: `{field}` settings must be finite numbers, not {bad}")
                    .with("field", fantasymapcraft_base::Arg::Literal("preset".to_owned()))
                    .with("bad", fantasymapcraft_base::Arg::Literal(bad.to_string())),
            });
        }
        // The changed settings, each in its range (a full preset with the defaults elsewhere).
        check_preset(&preset.applied(DEFAULT_PRESET.stored()))?;
        let ends = self.ends.unwrap_or_default();
        if self.steps.is_empty() && preset.is_empty() && self.mouth.is_none() && ends.first.is_none() && ends.last.is_none() && self.name.is_none() {
            return Err(fantasymapcraft_engine::invalid!("steps", "or another change must be given"));
        }
        Ok(())
    }
}

/// `river.reseed`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReseedRiver {
    /// 1 to 1024 rivers.
    pub ids: Vec<u64>,
    /// The new seed; one per river, derived from the transaction, when left out.
    #[serde(default)]
    pub seed: Option<u64>,
}

impl ParamType for ReseedRiver {
    fn check(&self) -> Result<(), ToolError> {
        ids(&self.ids, false)
    }
}

/// What a draw or edit reports: the mouth, what each end meets, and where the ends let into water lie now.
fn report(line: &Line, let_in: [bool; 2]) -> Value {
    let mouth = match &line.shape {
        LineShape::River { mouth, .. } => side_json(*mouth),
        LineShape::Route { .. } => Value::Null,
    };
    let mut v = json!({ "mouth": mouth, "ends": [end_json(line.ends[0]), end_json(line.ends[1])], "steps": line.steps.len() });
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    for (name, step, moved) in [("first", line.steps.first(), let_in[0]), ("last", line.steps.last(), let_in[1])] {
        if let (Some(p), true) = (step, moved) {
            v["let_in"][name] = json!([p.x as f64 / q, p.y as f64 / q]);
        }
    }
    v
}

/// What the end of a river, `this` if it is on the map, meets at `p`: as [`detect`], and another river it lies in.
fn meets(map: &Map, this: Option<fantasymapcraft_base::ObjectId>, p: fantasymapcraft_geom::GridPoint) -> LineEnd {
    match detect(map, p) {
        LineEnd::Free => {
            // Not one that flows into this river already: the two would go round.
            let to = crate::joins::river_at(map, this, p).filter(|&to| this.is_none_or(|this| crate::joins::round(map, this, to).is_none()));
            to.map_or(LineEnd::Free, LineEnd::Joins)
        }
        end => end,
    }
}

/// `line` with each end that `given` a `snap` and meets nothing joined to the water nearest it, within that reach ([`crate::joins::near`]): half
/// the river's width at its mouth when the snap has none or less.
fn snapped(map: &Map, this: Option<fantasymapcraft_base::ObjectId>, mut line: Line, given: [Option<End>; 2]) -> Result<Line, ToolError> {
    let LineShape::River { preset, .. } = &line.shape else { return Ok(line) };
    let least = preset.mouth_width_mu / 2.0;
    let reach = given.map(|end| match end {
        Some(End::Snap(snap)) => Some(snap.reach.unwrap_or(0.0).max(least) * fantasymapcraft_base::QUANTA_PER_MU as f64),
        _ => None,
    });
    let found = crate::joins::near(map, this, &line, reach)?;
    for (end, found) in line.ends.iter_mut().zip(found) {
        if let Some(id) = found {
            *end = LineEnd::Joins(id);
        }
    }
    Ok(line)
}

/// `line`, a new river whose taper nobody gave (`given`), as wide where it leaves a lake as the water that runs out there; one from a
/// spring, out of another river or in from the sea is as it was. `line` has its mouth, and its ends lie in their water.
fn out_of_a_lake(map: &Map, mut line: Line, given: bool) -> Line {
    if !given
        && let taper = usual_taper(map, &line)
        && let LineShape::River { preset, .. } = &mut line.shape
        && taper == OUT_OF_A_LAKE
    {
        preset.taper = taper;
    }
    line
}

/// The taper of river `line` where nobody gives one: that of one out of a lake, or the default.
pub(crate) fn usual_taper(map: &Map, line: &Line) -> f64 {
    let LineShape::River { mouth, .. } = line.shape else { return DEFAULT_PRESET.taper };
    let (end, step) = if mouth == LineSide::First { (line.ends[1], line.steps.last()) } else { (line.ends[0], line.steps.first()) };
    let lake = match end {
        LineEnd::Free => false,
        LineEnd::Coast => step.is_some_and(|&p| crate::joins::enclosed(map, p).is_some()),
        LineEnd::Joins(id) => !matches!(map.object(id).map(|o| o.payload()), Some(Payload::Line(_))),
    };
    if lake { OUT_OF_A_LAKE } else { DEFAULT_PRESET.taper }
}

/// River `line` with its mouth at `side`.
fn flowing(mut line: Line, side: LineSide) -> Line {
    if let LineShape::River { mouth, .. } = &mut line.shape {
        *mouth = side;
    }
    line
}

/// Reads the rivers of `map` an end may lie in or join, beside what [`detect_reads`] does.
fn meets_reads(map: Option<&Map>) -> fantasymapcraft_engine::Keys {
    let mut keys = detect_reads(map);
    for (id, _) in map.into_iter().flat_map(crate::joins::rivers) {
        keys.insert(Key::Object(id));
    }
    keys
}

fn done(value: Value) -> Outcome {
    Outcome::value(value)
}

/// The river whose mouth `line` joins, where it has colours of its own: a stream that has none takes them, being the same water. Not of one it
/// joined before (`had`).
fn colours_of(map: &Map, line: &Line, had: [LineEnd; 2]) -> Option<(ObjectId, StyleOverrides)> {
    let LineShape::River { mouth, .. } = &line.shape else { return None };
    let end = usize::from(*mouth == LineSide::Last);
    let LineEnd::Joins(to) = line.ends[end] else { return None };
    let other = map.object(to).filter(|_| had[end] != line.ends[end])?;
    let river = matches!(other.payload(), Payload::Line(Line { shape: LineShape::River { .. }, .. }));
    (river && !other.content().style.is_empty()).then(|| (to, other.content().style.clone()))
}

/// What is told of that, in `out`.
fn told_colours(out: &mut Outcome, of: Option<ObjectId>) {
    if let Some(of) = of {
        out.value["colours_of"] = json!(of.raw());
        out.notices.push(Message::new("It has the colours of river {id}, which it joins.").with("id", crate::line::lit(of.raw().to_string())));
    }
}

// ---- river.draw --------------------------------------------------------------------------------

/// Writes the layer it draws into; reads the land and water it finds the mouth by.
fn draw_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let p = parse_params::<DrawRiver>(p).ok();
    let mut set = ReadWriteSet::edits(fantasymapcraft_engine::Keys::NONE, 1);
    if let (Some(p), Some(m)) = (&p, map)
        && let Ok(core) = target_core(m.kind(), Kind::River, p.core.as_deref())
    {
        set.reads.insert(Key::Core(core));
        set.writes.insert(Key::Core(core));
    }
    set.reads.extend(&meets_reads(map));
    set
}

fn draw(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DrawRiver>(params)?;
    let map = tx.map()?;
    let core = target_core(map.kind(), Kind::River, p.core.as_deref())?;
    let layer = target_layer(map, core, p.layer)?;
    let steps = p.steps.iter().map(|&s| grid(map, s)).collect::<Result<Vec<_>, _>>()?;
    let (first, last) = (steps.first().copied().unwrap_or_default(), steps.last().copied().unwrap_or_default());
    let mut ends = [meets(map, None, first), meets(map, None, last)];
    let given = p.ends.unwrap_or_default();
    for (end, give) in ends.iter_mut().zip([given.first, given.last]) {
        if let Some(give) = give.filter(|g| !matches!(g, End::Snap(_))) {
            *end = stored_end(map, None, give)?;
        }
    }
    let seed = match p.seed {
        Some(s) => Seed(s),
        None => tx.transaction_seed()?,
    };
    let preset = p.preset.unwrap_or_default().applied(RiverPreset { bank_mu: new_bank(tx), ..default_preset(map).stored() });
    let shape = LineShape::River { preset, mouth: LineSide::First, recipe_version: RECIPE_VERSION };
    let line = Line { shape, steps, seed, ends, junctions: Vec::new(), houses: None, bridges: None };
    let line = snapped(map, None, line, [given.first, given.last])?;
    let told = [given.first, given.last].map(|end| end.is_some_and(|e| !matches!(e, End::Snap(_))));
    let mouth = crate::joins::mouth(map, &line.steps, ends, line.ends, told);
    let (line, let_in) = crate::joins::both_in(map, flowing(line, mouth), [true; 2])?;
    let line = checked(map, out_of_a_lake(map, line, p.preset.is_some_and(|c| c.taper.is_some())))?;
    let value = report(&line, let_in);
    let colours = colours_of(map, &line, [LineEnd::Free; 2]).filter(|_| p.colours.is_empty());
    let mut content = ObjectContent::new(p.name.unwrap_or_else(|| "River".to_owned()), Payload::Line(line));
    let of = colours.map(|(of, style)| {
        content.style = style;
        of
    });
    let object = tx.allocate()?;
    tx.apply(Patch::ObjectInsert { core, layer: Some(layer), id: object, content })?;
    p.colours.give(tx, object)?;
    tx.report_id("object", object)?;
    tx.report_seed(seed)?;
    let mut out = done(value);
    told_colours(&mut out, of);
    Ok(out)
}

// ---- river.edit --------------------------------------------------------------------------------

pub(crate) fn edit_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<EditRiver>(p) else { return ReadWriteSet::default() };
    let mut set = ReadWriteSet::edits(line_keys(&[p.id], map), 0);
    // An end it joins is read to check it; moved ends read the land and water.
    for end in p.ends.iter().flat_map(|e| [e.first, e.last]).flatten() {
        // And every river, to see that they do not go round, or which is nearest.
        if let End::Joins(raw) = end {
            set.reads.extend(&meets_reads(map));
            set.reads.extend(&line_keys(&[raw], map));
        } else if let End::Snap(_) = end {
            set.reads.extend(&meets_reads(map));
        }
    }
    if !p.steps.is_empty() {
        set.reads.extend(&meets_reads(map));
        set.reads.extend(&joined_by(p.id, map));
    }
    set
}

pub(crate) fn edit(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<EditRiver>(params)?;
    let map = tx.map()?;
    let (id, mut content, line) = line_of(map, p.id, Kind::River)?;
    let LineShape::River { preset, mouth: was, recipe_version } = line.shape else {
        return Err(fantasymapcraft_engine::invalid!("id", "is not a river"));
    };
    if recipe_version == FIRST_RIVER_RECIPE && p.preset.and_then(|c| c.irregularity).is_some_and(|v| v != 0.0) {
        return Err(ToolError::BadParams {
            detail: fantasymapcraft_base::Message::new(
                "The parameters do not fit this command: `{field}`: this river is drawn by recipe version 1, which has no irregularity",
            )
            .with("field", fantasymapcraft_base::Arg::Literal("preset.irregularity".to_owned())),
        });
    }
    let steps = edited(map, line.steps.clone(), &p.steps)?;
    let before = line.ends;
    let mut ends = before;
    let mut mouth_side = was;
    // An end step that moved: an end it joins stays while the step still meets it, else what the
    // step meets is found again.
    let moved = [steps.first() != line.steps.first(), steps.last() != line.steps.last()];
    if moved.contains(&true) && steps.len() >= 2 {
        for ((end, step), moved) in ends.iter_mut().zip([steps.first(), steps.last()]).zip(moved) {
            if let (true, Some(&step)) = (moved, step)
                && !still_meets(map, *end, step)
            {
                *end = meets(map, Some(id), step);
            }
        }
    }
    let given = p.ends.unwrap_or_default();
    let given = [given.first, given.last];
    let told = |end: &Option<End>| end.is_some_and(|end| !matches!(end, End::Snap(_)));
    for (end, give) in ends.iter_mut().zip(given) {
        if let Some(give) = give.filter(|_| told(&give)) {
            *end = stored_end(map, Some(id), give)?;
            if let LineEnd::Joins(to) = *end {
                crate::joins::no_round(map, id, to)?;
            }
        }
    }
    let preset = p.preset.unwrap_or_default().applied(preset);
    let shape = LineShape::River { preset, mouth: mouth_side, recipe_version };
    let line = Line { shape, steps, seed: line.seed, ends, junctions: Vec::new(), houses: None, bridges: None };
    let line = snapped(map, Some(id), line, given)?;
    // Other water at an end: the mouth is chosen as for a river drawn so. The same: it stays.
    if line.ends != before && line.ends != [LineEnd::Free; 2] {
        mouth_side = crate::joins::mouth(map, &line.steps, ends, line.ends, [told(&given[0]), told(&given[1])]);
    }
    if let Some(side) = p.mouth {
        mouth_side = side.stored();
    }
    let (line, let_in) = crate::joins::both_in(map, flowing(line, mouth_side), [moved[0] || given[0].is_some(), moved[1] || given[1].is_some()])?;
    let line = checked(map, line)?;
    let value = report(&line, let_in);
    let of = colours_of(map, &line, before).filter(|_| content.style.is_empty()).map(|(of, style)| {
        content.style = style;
        of
    });
    content.payload = Payload::Line(line);
    if let Some(name) = p.name {
        content.name = name;
    }
    tx.apply(Patch::ObjectReplace { id, content })?;
    let mut out = done(value);
    told_colours(&mut out, of);
    Ok(out)
}

// ---- river.reseed ------------------------------------------------------------------------------

fn reseed_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    parse_params::<ReseedRiver>(p).map_or_else(|_| ReadWriteSet::default(), |p| ReadWriteSet::edits(line_keys(&p.ids, map), 0))
}

fn reseed(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ReseedRiver>(params)?;
    let map = tx.map()?;
    let base = match p.seed {
        Some(s) => Seed(s),
        None => tx.transaction_seed()?,
    };
    // Every river is checked and built with its new seed before anything is staged.
    let mut staged = Vec::with_capacity(p.ids.len());
    for (index, &raw) in p.ids.iter().enumerate() {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let (id, mut content, line) = line_of(map, raw, Kind::River)?;
        let line = checked(map, Line { seed: seed_for(base, index), ..line })?;
        content.payload = Payload::Line(line);
        staged.push((id, content));
    }
    for (id, content) in staged {
        tx.apply(Patch::ObjectReplace { id, content })?;
    }
    tx.report_seed(base)?;
    Ok(done(json!({ "reseeded": p.ids })))
}
