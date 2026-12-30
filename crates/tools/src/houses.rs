//! `houses.row` and `houses.clear` (R6 C4, HP-09): rows of houses along a town's streets; `houses.quarter`
//! (C7, [`quarter`]): a part of a town that fills itself.
//!
//! A row belongs to its street (`doc::StreetHouses`): one side of it, whole or between two of its
//! steps, and the style its houses are laid in. The commands change only that. The houses follow as
//! the edit commits, in its own undo step, as they do after every other edit of what they stand by
//! ([`adapt`]): a street drawn, moved or deleted, water or a square, a landmark placed by hand.
//! Only the houses beside such an edit change, and what was done to a house by hand stays.
//!
//! - [`keys`]: each step's key, from which its houses take their identity, kept through edits;
//! - [`town`]: the map read as `city` takes it, and what `city` gives as patches;
//! - [`adapt`]: when that runs.
//!
//! A house is a symbol of the Buildings layer that names its street, or its quarter, and its slot there, so
//! selecting, moving, swapping, recolouring, locking and deleting it work as for a fill's symbols.

pub mod adapt;
pub(crate) mod keys;
pub mod landmarks;
pub mod quarter;
pub(crate) mod town;
mod walled;

use fantasymapcraft_base::{Message, Seed};
use fantasymapcraft_city::{MAX_KINDS, Yards};
use fantasymapcraft_doc::{
    CoreKind, HouseRow, HouseStyle, Line, LineShape, Map, MixItem, ObjectContent, Payload, RefId, StreetHouses, StreetSide, SymbolChoice,
};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::{Authority, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::facing::{foot_on, length};
use crate::line::{Kind, Point, check_point, failed, grid, line_keys, line_of, lit};
use crate::object::id;
use crate::route::MU_PER_M;
use crate::scatter::{MixParam, mix_of};

/// The most kinds of house one row mixes: each brings up to four drawings.
pub const MAX_ROW_MIX: usize = MAX_KINDS / 4;
/// The greatest length a setting takes, in map units: 500 m on a new City map.
pub const MAX_SETTING_MU: f64 = 1024.0;

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: "houses.clear",
        title: "Clear houses from a street",
        summary: "Takes the rows of houses off a street, or off one side or part of it. Houses changed by hand or locked stay as ordinary buildings.",
        beginner: "Take the houses off a street.",
        area: Area::Houses,
        modes: ModeSet::CITY,
        effects: Effects::EDITS,
        params: Params::of::<ClearRow>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: street_deps,
        run: clear,
    },
    landmarks::SPECS[0],
    landmarks::SPECS[1],
    quarter::SPEC,
    ToolSpec {
        id: "houses.row",
        title: "Build houses along a street",
        summary: "Create or update houses along a City street. Choose the street by its object ID. `side` is left or right walking from its first point to its last, or both by default. Omitted house settings keep an existing row's values; defaults apply only to new rows. Houses keep off other streets, water, squares and buildings placed by hand, and follow the street when it changes; houses changed by hand keep their changes.",
        beginner: "Line a street with houses.",
        area: Area::Houses,
        modes: ModeSet::CITY,
        effects: Effects::EDITS,
        params: Params::of::<BuildRow>(),
        limits: ParamLimits::SMALL,
        status: Status::Ready,
        deps: street_deps,
        run: build,
    },
];

/// The sides of a street, walking along its steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sides {
    #[default]
    Both,
    Left,
    Right,
}

impl Sides {
    fn stored(self) -> &'static [StreetSide] {
        match self {
            Sides::Both => &[StreetSide::Left, StreetSide::Right],
            Sides::Left => &[StreetSide::Left],
            Sides::Right => &[StreetSide::Right],
        }
    }
}

/// `houses.clear`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearRow {
    /// The street.
    pub street: u64,
    /// Which side of the street, walking along its steps from its first: `left`, `right` or `both`; both
    /// when left out.
    #[serde(default)]
    pub side: Sides,
    /// Two points in map units: only the part of the street between the steps nearest to them; the
    /// whole street when left out.
    #[serde(default)]
    pub between: Option<[Point; 2]>,
    /// Whether the part ends at those two points themselves, wherever the steps are: the houses between them go and no other house of the
    /// street changes. Off when left out.
    #[serde(default)]
    pub exact: bool,
}

/// `houses.row`'s parameters. A setting left out stays as it is in the row that is there, if one is.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildRow {
    /// The street.
    pub street: u64,
    /// Which side of the street, walking along its steps from its first: `left`, `right` or `both`; both
    /// when left out.
    #[serde(default)]
    pub side: Sides,
    /// Two points in map units: only the part of the street between the steps nearest to them; the
    /// whole street when left out.
    #[serde(default)]
    pub between: Option<[Point; 2]>,
    /// Whether the part ends at those two points themselves, where no step is within 3 m of one: the street gets a step there. No house
    /// elsewhere on the street changes for it, so where houses stand on the stretch already the new ones end at a step instead,
    /// which is said. Off when left out.
    #[serde(default)]
    pub exact: bool,
    /// Whether houses of the row that were deleted there, or cleared from an `exact` part, stand again. Off when left out.
    #[serde(default)]
    pub rebuild: bool,
    /// The kinds of house, at most 16: for a new row, the map's small, medium and large houses; omit to keep an existing row's mix.
    #[serde(default)]
    pub mix: Option<Vec<MixParam>>,
    /// The share of places that hold a house, 0 to 1; 0.9 for a new row; omitted, kept for an existing row. Raising it only adds houses.
    #[serde(default)]
    pub density: Option<f64>,
    /// How much neighbours differ in kind and size, 0 to 1; 0.8 for a new row; omitted, kept for an existing row.
    #[serde(default)]
    pub variety: Option<f64>,
    /// The share of houses that stand back behind a front yard, 0 to 1; 0.15 for a new row; omitted, kept for an existing row.
    #[serde(default)]
    pub yards: Option<f64>,
    /// How deep a front yard is, at the least and at the most, in map units, 0 to 1024; the equivalent of 3 to 8 metres for a new row; omitted, kept for an existing row.
    #[serde(default)]
    pub yard_depth: Option<[f64; 2]>,
    /// The least and the greatest gap between neighbours, in map units, 0 to 1024; most are near the least.
    #[serde(default)]
    pub gap: Option<[f64; 2]>,
    /// From the street's edge to the fronts, in map units, 0 to 1024.
    #[serde(default)]
    pub set_back: Option<f64>,
    /// How much farther back than that a front may stand, in map units, 0 to 1024.
    #[serde(default)]
    pub stagger: Option<f64>,
    /// Whether the houses stand wall to wall, as a terrace: each on ground as wide as its walls, its shadow falling on its
    /// neighbour, and the fronts on one line (stagger does not apply). With a gap of 0 the walls touch. Off for a new row; omitted, kept for an existing row.
    #[serde(default)]
    pub terraced: Option<bool>,
    /// What every draw comes from: another seed gives other houses. A new one when left out of a new row.
    #[serde(default)]
    pub seed: Option<u64>,
}

fn check_street(street: u64, between: Option<[Point; 2]>) -> Result<(), ToolError> {
    id(street)?;
    between.iter().flatten().try_for_each(|&p| check_point("between", p))
}

impl ParamType for ClearRow {
    fn check(&self) -> Result<(), ToolError> {
        check_street(self.street, self.between)
    }
}

impl ParamType for BuildRow {
    fn check(&self) -> Result<(), ToolError> {
        check_street(self.street, self.between)?;
        self.settings().check()
    }
}

/// A share from 0 to 1, or none given.
fn share(v: Option<f64>) -> bool {
    v.is_none_or(|v| (0.0..=1.0).contains(&v))
}

/// Two lengths, the least first, or none given.
fn range(v: Option<[f64; 2]>) -> bool {
    let length = |v: f64| (0.0..=MAX_SETTING_MU).contains(&v);
    v.is_none_or(|[a, b]| length(a) && length(b) && a <= b)
}

/// Refuses a mix with weights that cannot be stored or more kinds than a style takes.
fn check_kinds(name: &'static str, mix: Option<&Vec<MixParam>>) -> Result<(), ToolError> {
    if mix.is_some_and(|m| m.is_empty() || m.len() > MAX_ROW_MIX) {
        return Err(fantasymapcraft_engine::invalid!(name, "must have 1 to 16 kinds of house"));
    }
    if mix.into_iter().flatten().any(|m| !m.colours.is_empty() || m.colour.is_some()) {
        return Err(fantasymapcraft_engine::invalid!(name, "takes no colours: a house's are the look's, a quarter's roof or `object.restyle`'s"));
    }
    if mix.into_iter().flatten().any(|m| m.weight.is_some_and(|w| !(1..=fantasymapcraft_doc::object::MAX_WEIGHT).contains(&w))) {
        return Err(fantasymapcraft_engine::invalid!(name, "weights must be 1 to 1048576"));
    }
    Ok(())
}

/// What a row and a quarter's rows are asked to be: a setting left out stays as it is.
#[derive(Clone, Copy, Debug)]
struct Settings<'a> {
    mix: Option<&'a Vec<MixParam>>,
    density: Option<f64>,
    variety: Option<f64>,
    yards: Option<f64>,
    yard_depth: Option<[f64; 2]>,
    gap: Option<[f64; 2]>,
    set_back: Option<f64>,
    stagger: Option<f64>,
    terraced: Option<bool>,
}

impl Settings<'_> {
    fn check(&self) -> Result<(), ToolError> {
        check_kinds("mix", self.mix)?;
        let length = |v: f64| (0.0..=MAX_SETTING_MU).contains(&v);
        if !share(self.density) {
            return Err(fantasymapcraft_engine::invalid!("density", "must be 0 to 1"));
        }
        if !share(self.variety) {
            return Err(fantasymapcraft_engine::invalid!("variety", "must be 0 to 1"));
        }
        if !share(self.yards) {
            return Err(fantasymapcraft_engine::invalid!("yards", "must be 0 to 1"));
        }
        if !range(self.yard_depth) {
            return Err(fantasymapcraft_engine::invalid!("yard_depth", "must be two lengths from 0 to 1024, the least first"));
        }
        if !range(self.gap) {
            return Err(fantasymapcraft_engine::invalid!("gap", "must be two lengths from 0 to 1024, the least first"));
        }
        if !self.set_back.is_none_or(length) {
            return Err(fantasymapcraft_engine::invalid!("set_back", "must be 0 to 1024"));
        }
        if !self.stagger.is_none_or(length) {
            return Err(fantasymapcraft_engine::invalid!("stagger", "must be 0 to 1024"));
        }
        Ok(())
    }
}

impl BuildRow {
    fn settings(&self) -> Settings<'_> {
        Settings {
            mix: self.mix.as_ref(),
            density: self.density,
            variety: self.variety,
            yards: self.yards,
            yard_depth: self.yard_depth,
            gap: self.gap,
            set_back: self.set_back,
            stagger: self.stagger,
            terraced: self.terraced,
        }
    }
}

impl Settings<'_> {
    /// `on`, a row that is there or the settings a new one starts from, with what is given.
    fn applied(&self, on: HouseStyle, mix: Option<&Vec<MixItem>>, seed: Seed) -> HouseStyle {
        HouseStyle {
            mix: mix.cloned().unwrap_or(on.mix),
            set_back_mu: self.set_back.unwrap_or(on.set_back_mu),
            stagger_mu: self.stagger.unwrap_or(on.stagger_mu),
            gap_mu: self.gap.unwrap_or(on.gap_mu),
            yards: self.yards.unwrap_or(on.yards),
            yard_mu: self.yard_depth.unwrap_or(on.yard_mu),
            density: self.density.unwrap_or(on.density),
            variety: self.variety.unwrap_or(on.variety),
            seed,
            terraced: self.terraced.unwrap_or(on.terraced),
        }
    }
}

/// The houses a new row mixes: most small or medium, a large one now and then.
fn usual_mix() -> Result<Vec<MixItem>, ToolError> {
    [("town.house.small", 5), ("town.house.medium", 4), ("town.house.large", 1)]
        .into_iter()
        .map(|(slot, weight)| {
            let slot = RefId::new(slot).map_err(|e| failed(&e))?;
            Ok(MixItem { symbol: SymbolChoice::Slot { slot, variant_seed: Seed(0) }, weight, style: Default::default() })
        })
        .collect()
}

/// What a new row starts from: houses close together along the street, an alley now and then, some
/// behind a front yard (D249).
fn usual(mix: Vec<MixItem>, seed: Seed) -> HouseStyle {
    HouseStyle {
        mix,
        set_back_mu: crate::facing::SET_BACK_MU,
        stagger_mu: 0.8 * MU_PER_M,
        gap_mu: [0.3 * MU_PER_M, 6.0 * MU_PER_M],
        yards: 0.15,
        yard_mu: Yards::METRES.map(|m| m * MU_PER_M),
        density: 0.9,
        variety: 0.8,
        seed,
        terraced: false,
    }
}

fn street_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let set = ReadWriteSet::edits(line_keys(&p.get("street").and_then(Value::as_u64).into_iter().collect::<Vec<_>>(), map), 0);
    crate::take::naming(set, map, packs_in(p.get("mix")))
}

/// The packs that the kinds of `mix`, as a command is given it, are asked of by name.
fn packs_in(mix: Option<&Value>) -> impl Iterator<Item = &str> {
    mix.and_then(Value::as_array).into_iter().flatten().filter_map(|m| m.get("pack")?.as_str())
}

/// The step of `line` nearest to `at` along the line.
fn step_at(line: &Line, at: fantasymapcraft_geom::GridPoint) -> usize {
    let p = |q: fantasymapcraft_geom::GridPoint| [q.x as f64, q.y as f64];
    let at = p(at);
    let mut best = (f64::INFINITY, 0);
    for (i, w) in line.steps.windows(2).enumerate() {
        if let &[a, b] = w {
            let (foot, away) = foot_on(p(a), p(b), at);
            if away < best.0 {
                let to = |q| length([foot[0] - p(q)[0], foot[1] - p(q)[1]]);
                best = (away, if to(a) <= to(b) { i } else { i + 1 });
            }
        }
    }
    best.1
}

/// The stretches of `line` between the steps nearest to `from` and `to`, at least one.
fn between_steps(line: &Line, from: fantasymapcraft_geom::GridPoint, to: fantasymapcraft_geom::GridPoint) -> std::ops::Range<usize> {
    let last = line.steps.len().saturating_sub(1);
    let (a, b) = (step_at(line, from), step_at(line, to));
    let (a, b) = (a.min(b), a.max(b));
    if a == b { a.saturating_sub(1)..(a + 1).min(last) } else { a..b }
}

/// How near a street's step an end of a part is for the part to end there, in map units.
const AT_STEP: f64 = 3.0 * MU_PER_M;

/// A place along a street's drawn line.
#[derive(Clone, Copy, Debug)]
struct Cut {
    /// The stretch it is on, by the index of its first step, and the piece of that stretch's drawn line: `(k, 0, 0.0)` for step `k`.
    along: (usize, usize, f64),
    at: fantasymapcraft_geom::GridPoint,
    /// Whether a step is there.
    is_step: bool,
}

/// The place on `line`, drawn along `spans`, nearest to `to`: its step where one is near.
fn cut_at(line: &Line, spans: &[Vec<fantasymapcraft_geom::GridPoint>], to: fantasymapcraft_geom::GridPoint) -> Option<Cut> {
    let p = |q: fantasymapcraft_geom::GridPoint| [q.x as f64, q.y as f64];
    let mut best: Option<(f64, Cut)> = None;
    for (seg, span) in spans.iter().enumerate() {
        for (piece, w) in span.windows(2).enumerate() {
            let &[a, b] = w else { continue };
            let (foot, away) = foot_on(p(a), p(b), p(to));
            if best.as_ref().is_none_or(|(least, _)| away < *least) {
                let at = fantasymapcraft_geom::GridPoint::new(foot[0].round() as i64, foot[1].round() as i64);
                let on = length([foot[0] - p(a)[0], foot[1] - p(a)[1]]);
                best = Some((away, Cut { along: (seg, piece, on), at, is_step: false }));
            }
        }
    }
    let (_, cut) = best?;
    let away = |step: usize| line.steps.get(step).map(|&s| (length([p(s)[0] - p(cut.at)[0], p(s)[1] - p(cut.at)[1]]), step, s));
    let near = [away(cut.along.0), away(cut.along.0 + 1)].into_iter().flatten().min_by(|a, b| a.0.total_cmp(&b.0));
    let near = near.filter(|(far, ..)| *far <= AT_STEP * fantasymapcraft_base::QUANTA_PER_MU as f64);
    Some(near.map_or(cut, |(_, step, at)| Cut { along: (step, 0, 0.0), at, is_step: true }))
}

/// Where the part of `line` from `from` to `to` begins and ends exactly, in the street's order. `None` for one with no length, and for
/// a street with no room for its new steps: such a part goes from step to step.
fn cuts(
    line: &Line,
    spans: &[Vec<fantasymapcraft_geom::GridPoint>],
    from: fantasymapcraft_geom::GridPoint,
    to: fantasymapcraft_geom::GridPoint,
) -> Option<[Cut; 2]> {
    let mut ends = [cut_at(line, spans, from)?, cut_at(line, spans, to)?];
    ends.sort_by(|a, b| a.along.partial_cmp(&b.along).unwrap_or(std::cmp::Ordering::Equal));
    let [a, b] = ends;
    let long = length([(b.at.x - a.at.x) as f64, (b.at.y - a.at.y) as f64]) > AT_STEP * fantasymapcraft_base::QUANTA_PER_MU as f64;
    let room = line.steps.len() + 2 <= fantasymapcraft_doc::line::MAX_LINE_STEPS as usize;
    (room && (long || a.along.0 != b.along.0)).then_some(ends)
}

/// How `line` is drawn, a stretch at a time.
fn spans_of(map: &Map, line: &Line) -> Option<Vec<Vec<fantasymapcraft_geom::GridPoint>>> {
    let smooth = fantasymapcraft_derive::build::route_smooth(line);
    fantasymapcraft_lines::route_spans(&line.steps, smooth, &map.meta().limits, &crate::line::budget()).ok()
}

/// `line` with a step at each of `ends`, none of which is at one.
fn cut(map: &Map, line: &Line, ends: &[Cut]) -> Result<Line, ToolError> {
    let mut steps = crate::junction::tagged(line);
    // From the back, so that the places before hold.
    for end in ends.iter().rev() {
        steps.insert((end.along.0 + 1).min(steps.len()), (end.at, None));
    }
    let mut line = crate::junction::with_tagged(line, &steps);
    for (key, free) in line.houses.iter_mut().flat_map(|h| h.keys.iter_mut()).filter(|k| **k == 0).zip(keys::next(map)..) {
        if free >= keys::PASSING {
            return Err(keys::spent());
        }
        *key = free;
    }
    Ok(line)
}

/// The houses along the street `line`, its rows' and those that quarters stand there: each with whose it is, its stretch and its side.
/// Those deleted, whose places stay empty, are among them.
fn standing<'m>(map: &'m Map, line: &Line) -> impl Iterator<Item = (fantasymapcraft_base::ObjectId, fantasymapcraft_base::ObjectId, usize, StreetSide)> + 'm {
    use fantasymapcraft_city::{Side, StepKey, Way};
    let keys = line.houses.as_ref().map(|h| h.keys.as_slice()).unwrap_or_default();
    let at: std::collections::BTreeMap<StepKey, usize> = keys.iter().enumerate().map(|(i, k)| (StepKey(*k), i)).collect();
    let mine = move |(id, _, _)| {
        let (owner, town::Part::House(key)) = town::part(map, id)? else { return None };
        let step = *at.get(&key.step)?;
        let stretch = if key.way == Way::Ahead { step } else { step.checked_sub(1)? };
        Some((id, owner, stretch, if key.side == Side::Left { StreetSide::Left } else { StreetSide::Right }))
    };
    town::objects_of(map, &[CoreKind::CityBuildings]).filter_map(mine)
}

/// Part of one stretch of a street, from one place on it to another.
#[derive(Clone, Copy, Debug)]
struct Within {
    side: StreetSide,
    stretch: usize,
    from: (usize, usize, f64),
    to: (usize, usize, f64),
}

/// What a change makes of a street's rows, houses elsewhere on the street left as they are: a house's place comes from the steps at both
/// ends of its stretch, so a step is only put in where none stands.
struct Changed {
    /// The street, with the steps an exact part got.
    line: Line,
    spans: Vec<Vec<fantasymapcraft_geom::GridPoint>>,
    /// The styles of its stretches, left and right.
    styles: [Vec<Option<HouseStyle>>; 2],
    /// Where the row stays and its houses go, or those that went stand again.
    within: Vec<Within>,
    /// Where each side's part begins and ends.
    ends: Vec<(StreetSide, [Cut; 2])>,
    /// Whether a part ends at a step and not where it was asked to, for there are houses that would move.
    at_step: bool,
    /// Whether houses of another kind stand where these should.
    others: bool,
}

/// What each stretch's houses become: the side, what is there, and all that the part has.
type Restyle<'a> = &'a mut dyn FnMut(StreetSide, Option<HouseStyle>, &[Option<HouseStyle>]) -> Option<HouseStyle>;

/// `line` with a step at those of `points` where that moves no house, and the part between them on it.
fn stepped(map: &Map, line: &Line, points: [fantasymapcraft_geom::GridPoint; 2]) -> Result<Option<(Line, [Cut; 2])>, ToolError> {
    let Some(spans) = spans_of(map, line) else { return Ok(None) };
    let Some(ends) = cuts(line, &spans, points[0], points[1]) else { return Ok(None) };
    let mut bears = vec![false; spans.len()];
    for side in [StreetSide::Left, StreetSide::Right] {
        for (b, style) in bears.iter_mut().zip(laid(line.houses.as_ref(), side, line.steps.len())) {
            *b |= style.is_some();
        }
    }
    for (_, _, stretch, _) in standing(map, line) {
        if let Some(b) = bears.get_mut(stretch) {
            *b = true;
        }
    }
    let free: Vec<Cut> = ends.into_iter().filter(|end| !end.is_step && bears.get(end.along.0) == Some(&false)).collect();
    // On a smooth street a new step bends the stretches beside it too: with houses there, none is put in.
    for these in [free.get(..), free.get(..1), free.get(1..)].into_iter().flatten().filter(|these| !these.is_empty()) {
        let new = cut(map, line, these)?;
        let Some(bent) = spans_of(map, &new) else { continue };
        let still = |(i, span): (usize, &Vec<_>)| {
            let now = i + these.iter().filter(|c| c.along.0 < i).count();
            bears.get(i) != Some(&true) || bent.get(now) == Some(span)
        };
        if spans.iter().enumerate().all(still)
            && let Some(ends) = cuts(&new, &bent, points[0], points[1])
        {
            return Ok(Some((new, ends)));
        }
    }
    Ok(Some((line.clone(), ends)))
}

/// What becomes of the rows of `line` between two points of `map`, or along all of it, on `sides`: with houses there as `restyle` gives
/// them, or, not `building`, without.
fn changed(
    map: &Map,
    line: &Line,
    (sides, between, exact): (Sides, Option<[fantasymapcraft_geom::GridPoint; 2]>, bool),
    building: bool,
    restyle: Restyle<'_>,
) -> Result<Changed, ToolError> {
    let step = |line: &Line, i: usize| line.steps.get(i).map(|&at| Cut { along: (i, 0, 0.0), at, is_step: true });
    let whole = |line: &Line, part: std::ops::Range<usize>| -> Result<[Cut; 2], ToolError> {
        step(line, part.start).zip(step(line, part.end)).map(|(a, b)| [a, b]).ok_or(fantasymapcraft_engine::invalid!("street", "has no steps"))
    };
    let part = match between.filter(|_| exact) {
        None => None,
        Some(points) if building => stepped(map, line, points)?,
        Some([from, to]) => spans_of(map, line).and_then(|spans| Some((line.clone(), cuts(line, &spans, from, to)?))),
    };
    let (line, ends) = match (part, between) {
        (Some(part), _) => part,
        (None, Some([from, to])) => (line.clone(), whole(line, between_steps(line, from, to))?),
        (None, None) => (line.clone(), whole(line, 0..line.steps.len().saturating_sub(1))?),
    };
    let spans = spans_of(map, &line).unwrap_or_default();
    let mut out = Changed { styles: [Vec::new(), Vec::new()], within: Vec::new(), ends: Vec::new(), at_step: false, others: false, line, spans };
    for side in [StreetSide::Left, StreetSide::Right] {
        let mut styles = laid(out.line.houses.as_ref(), side, out.line.steps.len());
        if sides.stored().contains(&side) {
            let [a, b] = ends;
            let mut shown = ends;
            let within = |stretch, from, to| Within { side, stretch, from, to };
            let start = |i: usize| (i, 0, 0.0);
            let full = a.along.0 + usize::from(!a.is_step)..b.along.0;
            let there = styles.get(a.along.0..b.along.0 + usize::from(!b.is_step)).unwrap_or_default().to_vec();
            for (i, style) in styles.iter_mut().enumerate().take(full.end).skip(full.start) {
                *style = restyle(side, style.take(), &there);
                if building {
                    out.within.push(within(i, start(i), start(i + 1)));
                }
            }
            // The stretches that a part covers some of.
            let some: Vec<Within> = match (a.is_step, b.is_step) {
                (true, true) => Vec::new(),
                _ if a.along.0 == b.along.0 => vec![within(a.along.0, a.along, b.along)],
                (a_step, b_step) => {
                    [(!a_step).then(|| within(a.along.0, a.along, start(a.along.0 + 1))), (!b_step).then(|| within(b.along.0, start(b.along.0), b.along))]
                        .into_iter()
                        .flatten()
                        .collect()
                }
            };
            for w in some {
                let Some(style) = styles.get_mut(w.stretch) else { continue };
                if !building {
                    if style.is_some() {
                        out.within.push(w);
                    }
                    continue;
                }
                let new = restyle(side, style.clone(), &there);
                if style.is_some() {
                    if *style == new {
                        out.within.push(w);
                    } else {
                        out.others = true;
                    }
                    continue;
                }
                // Houses on the other side, or a quarter's, or a bend: up to the nearer step, or the whole stretch if that is all there is.
                out.at_step = true;
                let takes = full.is_empty() || covers(&out.spans, &w) > 0.5;
                if takes {
                    *style = new;
                }
                let (first, last) = (step(&out.line, w.stretch), step(&out.line, w.stretch + 1));
                let [from, to] = &mut shown;
                if w.from != start(w.stretch) {
                    *from = if takes { first } else { last }.unwrap_or(*from);
                }
                if w.to != start(w.stretch + 1) {
                    *to = if takes { last } else { first }.unwrap_or(*to);
                }
            }
            out.ends.push((side, shown));
        }
        out.styles[side as usize] = styles;
    }
    Ok(out)
}

/// The share of its stretch that `w` covers, by length.
fn covers(spans: &[Vec<fantasymapcraft_geom::GridPoint>], w: &Within) -> f64 {
    let (mut all, mut some) = (0.0, 0.0);
    for (piece, pair) in spans.get(w.stretch).into_iter().flat_map(|s| s.windows(2)).enumerate() {
        let &[a, b] = pair else { continue };
        let long = length([(b.x - a.x) as f64, (b.y - a.y) as f64]);
        let up_to = |(stretch, at, on): (usize, usize, f64)| match (stretch, at).cmp(&(w.stretch, piece)) {
            std::cmp::Ordering::Less => 0.0,
            std::cmp::Ordering::Equal => on.min(long),
            std::cmp::Ordering::Greater => long,
        };
        all += long;
        some += up_to(w.to) - up_to(w.from);
    }
    if all > 0.0 { some / all } else { 0.0 }
}

/// Where `houses.row` and `houses.clear` would work, for a picture of it before it is done.
#[derive(Clone, Debug, PartialEq)]
pub struct Reach {
    pub street: fantasymapcraft_base::ObjectId,
    pub side: Sides,
    /// Whether it is all of the street.
    pub whole: bool,
    /// The street's edges where the houses stand, one line for each side, in map units.
    pub edges: Vec<Vec<[f64; 2]>>,
}

/// The street within `beside` map units of `at`: all of it, or the part that `between` gives for
/// `at` and `to`, `exact`, houses being built there or, not `building`, cleared; one side, the one `at` is on, or both. `None` where there
/// is no street.
pub fn reach(map: &Map, at: [f64; 2], to: Option<[f64; 2]>, one_side: bool, beside: f64, building: bool) -> Option<Reach> {
    let point = |[x, y]: [f64; 2]| fantasymapcraft_geom::GridPoint::from_mu(fantasymapcraft_base::Mu(x), fantasymapcraft_base::Mu(y)).ok();
    let here = point(at)?;
    let street = crate::facing::street_at(map, here, beside)?;
    let Some(Payload::Line(line)) = map.object(street).map(|o| o.payload()) else { return None };
    let LineShape::Route { style, .. } = &line.shape else { return None };
    let spans = spans_of(map, line)?;
    let to = to.map(point);
    if to == Some(None) {
        return None;
    }
    let between = to.flatten().map(|to| [here, to]);
    let flat = |p: &fantasymapcraft_geom::GridPoint| {
        let (x, y) = p.to_mu();
        [x.0, y.0]
    };
    // The side of the stretch nearest to `at`: left of it, walking along, where the cross product is negative.
    let mut nearest = (f64::INFINITY, 0.0);
    for pair in spans.iter().flat_map(|s| s.windows(2)) {
        if let [a, b] = pair {
            let (a, b) = (flat(a), flat(b));
            let (_, away) = foot_on(a, b, at);
            if away < nearest.0 {
                nearest = (away, (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]));
            }
        }
    }
    let side = match one_side {
        false => Sides::Both,
        true if nearest.1 < 0.0 => Sides::Left,
        true => Sides::Right,
    };
    // Houses that are there are taken to be as those wanted: where they are not, the command says so.
    let mut as_there = |_, there: Option<HouseStyle>, all: &[Option<HouseStyle>]| {
        building.then(|| there.or_else(|| all.iter().flatten().next().cloned()).unwrap_or_else(|| usual(Vec::new(), Seed(0))))
    };
    let Changed { spans, ends, .. } = changed(map, line, (side, between, true), building, &mut as_there).ok()?;
    let half = town::wide(style) / 2.0;
    let edge = |(side, [a, b]): &(StreetSide, [Cut; 2])| -> Vec<[f64; 2]> {
        let ((from, i, _), (to, j, _)) = (a.along, b.along);
        let points = spans.iter().enumerate().flat_map(|(s, span)| span.iter().enumerate().map(move |(k, p)| ((s, k), p)));
        let within = points.filter(|(at, _)| *at > (from, i) && *at <= (to, j)).map(|(_, p)| flat(p));
        let mut path: Vec<[f64; 2]> = std::iter::once(flat(&a.at)).chain(within).chain([flat(&b.at)]).collect();
        path.dedup();
        let by = if *side == StreetSide::Left { half } else { -half };
        let last = path.len().saturating_sub(1);
        let beside = |(i, p): (usize, &[f64; 2])| {
            let (a, b) = (path[i.saturating_sub(1)], path[(i + 1).min(last)]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let long = length(d).max(f64::MIN_POSITIVE);
            [p[0] + d[1] / long * by, p[1] - d[0] / long * by]
        };
        path.iter().enumerate().map(beside).collect()
    };
    Some(Reach { street, side, whole: to.is_none(), edges: ends.iter().map(edge).collect() })
}

/// A side as `houses.row` takes it.
pub(crate) fn side_name(side: StreetSide) -> &'static str {
    match side {
        StreetSide::Left => "left",
        StreetSide::Right => "right",
    }
}

/// The style of every stretch of one side of a street with `steps` steps.
fn laid(houses: Option<&StreetHouses>, side: StreetSide, steps: usize) -> Vec<Option<HouseStyle>> {
    let n = steps.saturating_sub(1);
    let mut out = vec![None; n];
    let Some(h) = houses else { return out };
    for row in h.rows.iter().filter(|r| r.side == side) {
        let at = |k: u32| h.keys.iter().position(|x| *x == k);
        let part = match row.between.map(|[a, b]| (at(a), at(b))) {
            Some((Some(a), Some(b))) if a < b => a..b.min(n),
            Some(_) => continue,
            None => 0..n,
        };
        out[part].fill(Some(row.style.clone()));
    }
    out
}

/// The rows that give one side's stretches their styles: one for each run of the same.
fn runs(keys: &[u32], side: StreetSide, styles: &[Option<HouseStyle>]) -> Vec<HouseRow> {
    let mut out = Vec::new();
    let mut from = 0;
    for run in styles.chunk_by(|a, b| a == b) {
        let to = from + run.len();
        if let Some(Some(style)) = run.first() {
            let ends = match (keys.get(from), keys.get(to)) {
                (Some(&a), Some(&b)) if run.len() < styles.len() => Some([a, b]),
                _ => None,
            };
            out.push(HouseRow { side, between: ends, style: style.clone() });
        }
        from = to;
    }
    out
}

/// The street `raw` names, unlocked.
fn street_of(map: &Map, raw: u64) -> Result<(fantasymapcraft_base::ObjectId, ObjectContent, Line), ToolError> {
    let (id, content, line) = line_of(map, raw, Kind::Route)?;
    if !matches!(&line.shape, LineShape::Route { style, .. } if town::wide(style) > 0.0) {
        return Err(ToolError::Failed(
            Message::new("Object {id} is too thin to be a street: houses stand along streets and alleys.").with("id", lit(raw.to_string())),
        ));
    }
    Ok((id, content, line))
}

/// The layer houses go into; refused when it is locked: what they come from would change and they would not, which
/// is said, not done by half.
fn unlocked_home(map: &Map) -> Result<fantasymapcraft_doc::LayerId, ToolError> {
    let (layer, core) =
        town::home(map).zip(map.layer(CoreKind::CityBuildings)).ok_or_else(|| ToolError::Failed(Message::new("This map has no buildings layer.")))?;
    if core.is_locked(layer) {
        return Err(ToolError::Failed(Message::new("The Buildings layer is locked, so its houses cannot change. Unlock it first.")));
    }
    Ok(layer)
}

/// What a command does to a street's rows.
#[derive(Clone, Copy)]
struct Asked {
    street: u64,
    sides: Sides,
    between: Option<[Point; 2]>,
    exact: bool,
    building: bool,
    /// Whether houses deleted there stand again.
    rebuild: bool,
}

/// What came of it.
struct Came {
    changed: bool,
    at_step: bool,
    others: bool,
}

/// Changes the rows of a street by `restyle` ([`changed`]), and stores them, with the houses that go or stand again one by one.
fn change(tx: &mut Tx<'_>, asked: Asked, restyle: Restyle<'_>) -> Result<Came, ToolError> {
    let map = tx.map()?;
    let (id, content, line) = street_of(map, asked.street)?;
    unlocked_home(map)?;
    let between = asked.between.map(|[from, to]| Ok::<_, ToolError>([grid(map, from)?, grid(map, to)?])).transpose()?;
    let Changed { line: mut new, spans, mut styles, within, at_step, others, .. } =
        changed(map, &line, (asked.sides, between, asked.exact), asked.building, restyle)?;
    let mut houses = Vec::new();
    if !asked.building || asked.rebuild {
        let mine: Vec<_> = standing(map, &new).filter(|(_, owner, _, _)| *owner == id).collect();
        let locked = crate::scatter::locked_among(map, &mine.iter().map(|m| m.0).collect());
        for w in &within {
            let (mut go, mut left) = (Vec::new(), false);
            for &(house, _, _, _) in mine.iter().filter(|(_, _, stretch, side)| (*stretch, *side) == (w.stretch, w.side)) {
                let Some(o) = map.object(house) else { continue };
                let Payload::Instance { xform, placement, .. } = o.payload() else { continue };
                let by_hand = town::by_hand(placement) || !o.content().style.is_empty() || locked.contains(&house);
                let there = place_on(&spans, w.stretch, xform.point()).is_some_and(|at| w.from <= at && at <= w.to);
                let goes = there && if asked.building { placement.tombstone && !locked.contains(&house) } else { !by_hand };
                left |= !goes && !placement.tombstone;
                if goes {
                    go.push(house);
                }
            }
            // A row of which no house is left goes with the last. One whose houses have not come (a package is missing) stays.
            if !asked.building && !left && !go.is_empty() {
                if let Some(style) = styles.get_mut(w.side as usize).and_then(|s| s.get_mut(w.stretch)) {
                    *style = None;
                }
                continue;
            }
            houses.extend(go);
        }
    }
    let keys = match &new.houses {
        Some(h) => h.keys.clone(),
        None => {
            let next = keys::next(map);
            (0..new.steps.len()).map(|i| u32::try_from(i).ok().and_then(|i| next.checked_add(i))).collect::<Option<Vec<_>>>().ok_or_else(keys::spent)?
        }
    };
    let sides = [StreetSide::Left, StreetSide::Right].into_iter().zip(&styles);
    let rows: Vec<HouseRow> = sides.flat_map(|(side, styles)| runs(&keys, side, styles)).collect();
    // Where quarters are, the houses of one may be counted from the street too.
    new.houses = (!rows.is_empty() || (new.houses.is_some() && town::quarters(map).next().is_some())).then_some(StreetHouses { keys, rows });
    let mut patches = Vec::new();
    for id in houses {
        let Some(mut content) = map.object(id).map(|o| o.content().clone()) else { continue };
        if let Payload::Instance { placement, .. } = &mut content.payload {
            placement.tombstone = !asked.building;
            patches.push(Patch::ObjectReplace { id, content });
        }
    }
    if new.houses != line.houses {
        new.validate().map_err(|e| failed(&e))?;
        patches.push(Patch::ObjectReplace { id, content: ObjectContent { payload: Payload::Line(new), ..content } });
    }
    let changed = !patches.is_empty();
    patches.into_iter().try_for_each(|p| tx.apply(p))?;
    Ok(Came { changed, at_step, others })
}

/// Where on stretch `stretch` of a street `at` is.
fn place_on(spans: &[Vec<fantasymapcraft_geom::GridPoint>], stretch: usize, at: fantasymapcraft_geom::GridPoint) -> Option<(usize, usize, f64)> {
    let p = |q: fantasymapcraft_geom::GridPoint| [q.x as f64, q.y as f64];
    let feet = spans.get(stretch)?.windows(2).enumerate().filter_map(|(piece, w)| {
        let &[a, b] = w else { return None };
        let (foot, away) = foot_on(p(a), p(b), p(at));
        Some((away, (stretch, piece, length([foot[0] - p(a)[0], foot[1] - p(a)[1]]))))
    });
    feet.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at)| at)
}

fn build(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<BuildRow>(params)?;
    let map = tx.map()?;
    street_of(map, p.street)?;
    let drawn = p.seed.map_or_else(|| tx.transaction_seed(), |s| Ok(Seed(s)))?;
    // The street's own rows may go on with what they have.
    let rows = map.object(id(p.street)?).map(|o| o.payload());
    let held: Vec<MixItem> = match rows {
        Some(Payload::Line(l)) => l.houses.iter().flat_map(|h| &h.rows).flat_map(|r| r.style.mix.iter().cloned()).collect(),
        _ => Vec::new(),
    };
    let given = p.mix.as_ref().map(|m| mix_of(map, tx.loaded(), m, Seed(0), &held)).transpose()?;
    let mix = match &given {
        Some(m) => m.clone(),
        None => usual_mix()?,
    };
    // Refused here by name, so a row is never stored that no pack can build.
    town::check_mix(map, tx.packs(), &mix)?;
    // What the houses are drawn from now: a row that goes on keeps its own seed.
    let mut seeds: Vec<(StreetSide, Seed)> = Vec::new();
    let asked = Asked { street: p.street, sides: p.side, between: p.between, exact: p.exact, building: true, rebuild: p.rebuild };
    let came = change(tx, asked, &mut |side, there, all| {
        // A part without houses takes after the row it continues.
        let like = there.or_else(|| all.iter().flatten().next().cloned());
        let seed = match (&like, p.seed) {
            (Some(s), None) => s.seed,
            _ => drawn,
        };
        if !seeds.contains(&(side, seed)) {
            seeds.push((side, seed));
        }
        Some(p.settings().applied(like.unwrap_or_else(|| usual(mix.clone(), seed)), given.as_ref(), seed))
    })?;
    if came.others && !came.changed {
        return Err(ToolError::Failed(Message::new(
            "Nothing was built: other houses stand along this stretch of the street, and would move if these came between them. Line the whole street with these, or take its houses away first.",
        )));
    }
    if let Some(mix) = &p.mix {
        crate::take::list_packs(tx, crate::scatter::packs_named(mix))?;
    }
    let mut value = json!({ "street": p.street, "changed": came.changed });
    match seeds.first() {
        Some(&(_, seed)) if seeds.iter().all(|s| s.1 == seed) => tx.report_seed(seed)?,
        _ => value["seeds"] = seeds.iter().map(|(side, seed)| json!({ "side": side_name(*side), "seed": seed.0 })).collect(),
    }
    let mut outcome = Outcome::value(value);
    if came.changed && (came.at_step || came.others) {
        outcome.notices.push(Message::new(
            "These houses end at a step of the street, not just where you asked: there, houses elsewhere on the street would have to move.",
        ));
    }
    Ok(outcome)
}

fn clear(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ClearRow>(params)?;
    let asked = Asked { street: p.street, sides: p.side, between: p.between, exact: p.exact, building: false, rebuild: false };
    if !change(tx, asked, &mut |_, _, _| None)?.changed {
        return Err(ToolError::Failed(Message::new("There are no rows of houses along this part of the street.")));
    }
    Ok(Outcome::value(json!({ "street": p.street })))
}
