//! Lines: rivers, roads, trails and sea routes (architecture §2.3; HP-06; D56), stored as the
//! intent `lines` (layer 4) draws from.
//!
//! A [`Line`] keeps what `lines::river` and `lines::route` take: its steps (the polyline the user
//! clicked), its preset or style, its seed, and what each end meets ([`LineEnd`]); a river also
//! keeps the version of the recipe that draws it (D100), so a later recipe never reshapes it.
//! Banks, casings and dashes are derived (LI3), never stored. `doc` and `lines` do not know each
//! other (`lines` is layer 4 and does not depend on `doc`); the bounds here are `lines`' own, so a
//! line `doc` accepts is one `lines` takes (but for a recipe version newer than `lines` knows,
//! which `lines` refuses by name, as `paper` and `scatter` do theirs), and `tools` (LI2) converts
//! between them in one place.
//!
//! **Added after format 0's first lines (R5 LI1b).** A river's `recipe_version` and its preset's
//! `irregularity` are read as 1 and 0 when absent, so files and journal patches written before
//! them load as the rivers they were.
//!
//! **Added after format 0's first lines (R5 LI5a).** A route's [`Line::junctions`], the steps that
//! meet a road junction ([`crate::junction`]), is left out when empty and read as empty when
//! absent, so maps and patches written before it keep their bytes and their semantic hash.
//!
//! **Added after format 0's first lines (R6 C4).** A street's [`Line::houses`], the rows of houses
//! along it ([`crate::houses`]), is the same: left out, and read as none, when absent.
//!
//! **Added after format 0's first lines (run 8).** The width of a river's banks ([`RiverPreset::bank_mu`]) and what a road's
//! own bridges are ([`Line::bridges`]) are the same: absent, the look's banks and bridges as they are made.

use fantasymapcraft_base::{Limits, ObjectId, Seed};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DocError;
use crate::check::{bounded_list, bounded_point_list, count, range, serialize_points, stored_struct};
use crate::houses::StreetHouses;
use crate::junction::StepJunction;

/// The most steps a line keeps (`lines::MAX_STEPS`).
pub const MAX_LINE_STEPS: u64 = 4096;
/// The largest meander amplitude, in map units (`lines::river::MAX_AMPLITUDE_MU`).
pub const MAX_AMPLITUDE_MU: f64 = 10_000.0;
/// The shortest meander wavelength, in map units.
pub const MIN_WAVELENGTH_MU: f64 = 1.0;
/// The longest meander wavelength, in map units.
pub const MAX_WAVELENGTH_MU: f64 = 100_000.0;
/// The narrowest river mouth, in map units.
pub const MIN_MOUTH_WIDTH_MU: f64 = 0.01;
/// The widest river mouth, in map units.
pub const MAX_MOUTH_WIDTH_MU: f64 = 5_000.0;
/// The river recipe of rivers stored before recipes were versioned (`lines`' first recipe).
pub const FIRST_RIVER_RECIPE: u32 = 1;
/// The narrowest casing, fill or dash a route draws; a band is 0 (left out) or at least this.
pub const MIN_ROUTE_WIDTH_MU: f64 = 0.01;
/// The widest casing, fill or dash, in map units.
pub const MAX_ROUTE_WIDTH_MU: f64 = 1_000.0;
/// The shortest dash or gap, in map units.
pub const MIN_DASH_MU: f64 = 0.05;
/// The longest dash or gap, in map units.
pub const MAX_DASH_MU: f64 = 100_000.0;

bounded_point_list!(line_steps, "line steps", MAX_LINE_STEPS);
bounded_list!(line_junctions, "line junctions", MAX_LINE_STEPS);

stored_struct! {
    /// The settings that shape a river along its steps (D56's saved preset, as the river keeps
    /// it): `lines::RiverPreset` without its seed, which is the line's.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct RiverPreset via RawRiverPreset = "RawRiverPreset", checked |p| p.validate();
    {
        /// How far the river may wander from its steps, 0 to [`MAX_AMPLITUDE_MU`] map units.
        #[schemars(range(min = 0.0, max = MAX_AMPLITUDE_MU))]
        pub amplitude_mu: f64,
        /// One meander's length along the line, [`MIN_WAVELENGTH_MU`] to [`MAX_WAVELENGTH_MU`].
        #[schemars(range(min = MIN_WAVELENGTH_MU, max = MAX_WAVELENGTH_MU))]
        pub wavelength_mu: f64,
        /// The width at the mouth, [`MIN_MOUTH_WIDTH_MU`] to [`MAX_MOUTH_WIDTH_MU`].
        #[schemars(range(min = MIN_MOUTH_WIDTH_MU, max = MAX_MOUTH_WIDTH_MU))]
        pub mouth_width_mu: f64,
        /// How long the inland point is, 0 to 1; below 0, how much of its mouth's width the river starts with (−1: all).
        #[schemars(range(min = -1.0, max = 1.0))]
        pub taper: f64,
        /// How rough the banks are, 0 to 1.
        #[schemars(range(min = 0.0, max = 1.0))]
        pub jaggedness: f64,
        /// How often and how far the meander breaks its even rhythm, 0 to 1 (recipe 2 on; 0 when
        /// absent, as in rivers stored before it).
        #[serde(default)]
        #[schemars(range(min = 0.0, max = 1.0))]
        pub irregularity: f64,
        /// How wide its banks are drawn, in map units: 0 (none), or 0.01 to 1,000. Left out
        /// when they are as the look has them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(extend("anyOf" = [{ "minimum": 0.0, "maximum": 0.0 }, { "minimum": MIN_ROUTE_WIDTH_MU, "maximum": MAX_ROUTE_WIDTH_MU }]))]
        pub bank_mu: Option<f64>,
    }
}

impl RiverPreset {
    pub fn validate(&self) -> Result<(), DocError> {
        range("river amplitude", self.amplitude_mu, 0.0, MAX_AMPLITUDE_MU)?;
        range("river wavelength", self.wavelength_mu, MIN_WAVELENGTH_MU, MAX_WAVELENGTH_MU)?;
        range("river mouth width", self.mouth_width_mu, MIN_MOUTH_WIDTH_MU, MAX_MOUTH_WIDTH_MU)?;
        range("river taper", self.taper, -1.0, 1.0)?;
        range("river jaggedness", self.jaggedness, 0.0, 1.0)?;
        range("river irregularity", self.irregularity, 0.0, 1.0)?;
        self.bank_mu.filter(|w| *w != 0.0).map_or(Ok(()), |w| range("river banks", w, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU))
    }
}

stored_struct! {
    /// Dashes `on` long, `width` wide, `off` apart, in map units.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct DashPattern via RawDashPattern = "RawDashPattern", checked |d| d.validate();
    {
        /// [`MIN_ROUTE_WIDTH_MU`] to [`MAX_ROUTE_WIDTH_MU`].
        #[schemars(range(min = MIN_ROUTE_WIDTH_MU, max = MAX_ROUTE_WIDTH_MU))]
        pub width_mu: f64,
        /// [`MIN_DASH_MU`] to [`MAX_DASH_MU`], as is `off_mu`.
        #[schemars(range(min = MIN_DASH_MU, max = MAX_DASH_MU))]
        pub on_mu: f64,
        #[schemars(range(min = MIN_DASH_MU, max = MAX_DASH_MU))]
        pub off_mu: f64,
    }
}

impl DashPattern {
    pub fn validate(&self) -> Result<(), DocError> {
        range("dash width", self.width_mu, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU)?;
        range("dash length", self.on_mu, MIN_DASH_MU, MAX_DASH_MU)?;
        range("dash gap", self.off_mu, MIN_DASH_MU, MAX_DASH_MU)
    }
}

stored_struct! {
    /// How a route is drawn (`lines::RouteStyle`): a casing, a fill inside it and dashes on top.
    /// A casing or fill of 0 is left out.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct RouteStyle via RawRouteStyle = "RawRouteStyle", checked |r| r.validate();
    {
        /// 0, or [`MIN_ROUTE_WIDTH_MU`] to [`MAX_ROUTE_WIDTH_MU`], as is `fill_mu`.
        #[schemars(extend("anyOf" = [{ "minimum": 0.0, "maximum": 0.0 }, { "minimum": MIN_ROUTE_WIDTH_MU, "maximum": MAX_ROUTE_WIDTH_MU }]))]
        pub casing_mu: f64,
        #[schemars(extend("anyOf" = [{ "minimum": 0.0, "maximum": 0.0 }, { "minimum": MIN_ROUTE_WIDTH_MU, "maximum": MAX_ROUTE_WIDTH_MU }]))]
        pub fill_mu: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub dash: Option<DashPattern>,
    }
}

impl RouteStyle {
    pub fn validate(&self) -> Result<(), DocError> {
        for (field, w) in [("route casing", self.casing_mu), ("route fill", self.fill_mu)] {
            if w != 0.0 {
                range(field, w, MIN_ROUTE_WIDTH_MU, MAX_ROUTE_WIDTH_MU)?;
            }
        }
        self.dash.as_ref().map_or(Ok(()), DashPattern::validate)
    }
}

/// The smallest and the largest a road's own bridge is drawn, times as it is made; 0 is none.
pub const BRIDGE_SIZES: [f64; 2] = [0.25, 8.0];
/// The most rivers a road names whose bridges have a size of their own.
pub const MAX_RIVER_BRIDGES: u64 = 1024;

bounded_list!(river_bridges, "river bridges", MAX_RIVER_BRIDGES);

/// The bridges a road has over one river.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RiverBridge {
    /// The river. A reference the map does not check: one that is gone, or that the road does not cross, says nothing.
    pub river: ObjectId,
    /// As [`RoadBridges::size`].
    #[schemars(extend("anyOf" = [{ "minimum": 0.0, "maximum": 0.0 }, { "minimum": BRIDGE_SIZES[0], "maximum": BRIDGE_SIZES[1] }]))]
    pub size: f64,
}

stored_struct! {
    /// The bridges a road or trail makes by itself where it crosses rivers, where they are not as they are made.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct RoadBridges via RawRoadBridges = "RawRoadBridges", checked |b| b.validate();
    {
        /// How large they are, times as they are made, from 0.25 to 8; 0: none, and no ford, the road runs on over
        /// the water. Left out when it is 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(extend("anyOf" = [{ "minimum": 0.0, "maximum": 0.0 }, { "minimum": BRIDGE_SIZES[0], "maximum": BRIDGE_SIZES[1] }]))]
        pub size: Option<f64>,
        /// Those over the rivers named here, in their stead: by river, strictly increasing. Left out when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "river_bridges")]
        #[schemars(length(max = MAX_RIVER_BRIDGES))]
        pub over: Vec<RiverBridge>,
    }
}

impl RoadBridges {
    pub fn validate(&self) -> Result<(), DocError> {
        let sizes = self.size.into_iter().chain(self.over.iter().map(|b| b.size));
        sizes.filter(|s| *s != 0.0).try_for_each(|s| range("bridge size", s, BRIDGE_SIZES[0], BRIDGE_SIZES[1]))?;
        count("river bridges", self.over.len(), 0, MAX_RIVER_BRIDGES)?;
        if self.size.is_none() && self.over.is_empty() || !self.over.windows(2).all(|w| matches!(w, [a, b] if a.river < b.river)) {
            return Err(DocError::OutOfRange { field: "river bridges" });
        }
        Ok(())
    }

    /// How large the bridges over `river` are; 0: none.
    pub fn over(&self, river: ObjectId) -> f64 {
        let own = self.over.binary_search_by_key(&river, |b| b.river).ok().and_then(|i| self.over.get(i)).map(|b| b.size);
        own.or(self.size).unwrap_or(1.0)
    }
}

/// One end of a line's steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LineSide {
    First,
    Last,
}

/// What a route is, for its look and the commands that edit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RouteClass {
    Road,
    Trail,
    SeaRoute,
    /// A town's streets (R6 C1), widest first.
    MainStreet,
    Street,
    Alley,
}

/// How a route passes through its stored points. Absence preserves legacy polylines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RouteCurve {
    #[default]
    Straight,
    Smooth,
}

/// What a line is and how it is shaped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LineShape {
    /// A river: its preset, which end is the mouth (at the sea or a lake; the other end is the
    /// source), and the version of the recipe that draws it, at least 1 ([`FIRST_RIVER_RECIPE`]
    /// when absent, as in rivers stored before it). Recipe 1 has no irregularity.
    River {
        preset: RiverPreset,
        mouth: LineSide,
        #[serde(default = "first_river_recipe")]
        #[schemars(range(min = 1))]
        recipe_version: u32,
    },
    /// A road, trail or sea route and its style.
    Route {
        class: RouteClass,
        style: RouteStyle,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<RouteCurve>,
    },
}

fn first_river_recipe() -> u32 {
    FIRST_RIVER_RECIPE
}

/// What one end of a line meets (HP-06's end target).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LineEnd {
    /// Nothing: the end lies where its step is.
    Free,
    /// The sea, at the coast of the map's land.
    Coast,
    /// Another object: the lake a river flows into, the river it is a tributary of, the road it
    /// branches from. A reference the map does not check (an object deleted leaves a free end);
    /// the commands that draw and edit lines do.
    Joins(ObjectId),
}

impl LineEnd {
    /// The object this end names, if any.
    pub fn object(&self) -> Option<ObjectId> {
        match self {
            LineEnd::Joins(id) => Some(*id),
            LineEnd::Free | LineEnd::Coast => None,
        }
    }

    /// This end with the object it names passed through `map`.
    pub fn remap(&self, map: &dyn Fn(ObjectId) -> ObjectId) -> LineEnd {
        match self {
            LineEnd::Joins(id) => LineEnd::Joins(map(*id)),
            other => *other,
        }
    }
}

stored_struct! {
    /// A river, road, trail or sea route (see the [module](self) docs).
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Line via RawLine = "RawLine", checked |l| l.validate();
    {
        pub shape: LineShape,
        /// 2 to [`MAX_LINE_STEPS`] points, at least two of them distinct, inside the map's limits;
        /// read against that cap, so a longer list is refused before it is built.
        #[serde(serialize_with = "serialize_points", deserialize_with = "line_steps")]
        #[schemars(with = "Vec<fantasymapcraft_brush_model::outline::Position>", length(min = 2, max = MAX_LINE_STEPS))]
        pub steps: Vec<GridPoint>,
        /// The seed of a river's meanders and banks; kept for a route's.
        pub seed: Seed,
        /// What the first and the last step meet.
        pub ends: [LineEnd; 2],
        /// The steps that meet a road junction, by step, strictly increasing (a route's only; at
        /// most one per step, so read against [`MAX_LINE_STEPS`]). Left out when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "line_junctions")]
        #[schemars(length(max = MAX_LINE_STEPS))]
        pub junctions: Vec<StepJunction>,
        /// The rows of houses along a street, with a key for each step (a route's only). Left out
        /// when it has none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub houses: Option<StreetHouses>,
        /// What the bridges a road makes by itself are, where not as they are made (a road's or a trail's only). Left out
        /// when they all are.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bridges: Option<RoadBridges>,
    }
}

impl Line {
    /// Checks the shape and the steps' count; the steps' coordinates are checked against the
    /// map's limits by the payload ([`Line::check_limits`]).
    pub fn validate(&self) -> Result<(), DocError> {
        match &self.shape {
            LineShape::River { preset, recipe_version, .. } => {
                preset.validate()?;
                if *recipe_version < FIRST_RIVER_RECIPE {
                    return Err(DocError::OutOfRange { field: "river recipe version" });
                }
                if *recipe_version == FIRST_RIVER_RECIPE && preset.irregularity != 0.0 {
                    return Err(DocError::OutOfRange { field: "river irregularity" });
                }
            }
            LineShape::Route { style, .. } => style.validate()?,
        }
        count("line steps", self.steps.len(), 2, MAX_LINE_STEPS)?;
        let first = self.steps.first().copied();
        if !self.steps.iter().any(|p| Some(*p) != first) {
            return Err(DocError::OutOfRange { field: "line steps" });
        }
        if matches!(self.shape, LineShape::River { .. }) && !self.junctions.is_empty() {
            return Err(DocError::OutOfRange { field: "river junctions" });
        }
        if matches!(self.shape, LineShape::River { .. }) && self.houses.is_some() {
            return Err(DocError::OutOfRange { field: "river houses" });
        }
        self.houses.as_ref().map_or(Ok(()), |h| h.validate(self.steps.len()))?;
        if let Some(bridges) = &self.bridges {
            if !matches!(self.shape, LineShape::Route { class: RouteClass::Road | RouteClass::Trail, .. }) {
                return Err(DocError::OutOfRange { field: "bridges of a line that is no road" });
            }
            bridges.validate()?;
        }
        count("line junctions", self.junctions.len(), 0, MAX_LINE_STEPS)?;
        let in_range = |j: &StepJunction| usize::try_from(j.step).is_ok_and(|s| s < self.steps.len());
        if !self.junctions.iter().all(in_range) || !self.junctions.windows(2).all(|w| matches!(w, [a, b] if a.step < b.step)) {
            return Err(DocError::OutOfRange { field: "line junctions" });
        }
        Ok(())
    }

    /// Checks every step against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        self.steps.iter().try_for_each(|p| p.check(limits))?;
        Ok(())
    }

    /// The objects its ends name.
    pub fn joined(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.ends.iter().filter_map(LineEnd::object)
    }

    /// The junction step `step` meets, if any.
    pub fn junction_at(&self, step: u32) -> Option<ObjectId> {
        self.junctions.binary_search_by_key(&step, |j| j.step).ok().and_then(|i| self.junctions.get(i)).map(|j| j.node)
    }
}
