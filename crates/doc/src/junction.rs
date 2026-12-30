//! Road networks (R5 LI5a; HP-06 D-j; D110, D112): junctions and the one network invariant every
//! committed map holds.
//!
//! A [`Junction`] is a small object at a point, in a road layer (`world.places`, `city.streets`:
//! [`crate::CoreKind::takes_routes`]). It is listed and locked like any object, and not drawn. A
//! route names a junction at a step ([`StepJunction`], [`crate::Line::junctions`]); the junction
//! keeps no list of its routes, so who meets at a junction is a scan of the map's routes.
//!
//! **The network invariant N** ([`Map::check_network`]):
//! 1. every junction a route names is a junction object in a road layer, and only routes in road
//!    layers name junctions;
//! 2. every step that names a junction lies exactly on its point;
//! 3. every junction is named by at least two steps (a loop road whose two ends meet counts);
//! 4. a route names a junction at most once (the loop's two ends excepted), at most [`MAX_ARMS`]
//!    arms meet at one junction (an end step is one arm, an interior step two), and an end step that
//!    names a junction meets nothing else ([`crate::LineEnd::Free`]).
//!
//! The edits of [`Map`] do not check N: a transaction's patches may break it for a moment (the
//! commands that join, detach and delete keep it, `tools`' settle). Reading a map
//! ([`crate::LoadedMap`]) checks it, so a file that breaks it is refused by name.
//!
//! **Ids.** A junction's id is its object's. A reference to it is not an owned id: it does not
//! count towards the map's uniqueness check, but it does count towards the ids the allocator must
//! be past ([`crate::Payload::reserved_ids`]), so a junction's id is never handed out again even
//! if a reference to it survived its object.

use std::collections::BTreeMap;

use fantasymapcraft_base::{Arg, Explain, Limits, Message, ObjectId};
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{DocError, LineEnd, LineShape, Map, Payload};

/// The most arms that meet at one junction: an end step is one, an interior step two.
pub const MAX_ARMS: u64 = 16;

/// A road junction: the point the steps that name it lie on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Junction {
    /// In quanta, inside the map's limits (checked by the payload).
    #[serde(with = "crate::check::point")]
    #[schemars(with = "fantasymapcraft_brush_model::outline::Position")]
    pub at: GridPoint,
}

impl Junction {
    /// Checks the point against the map's limits.
    pub fn check_limits(&self, limits: &Limits) -> Result<(), DocError> {
        Ok(self.at.check(limits)?)
    }
}

/// A step of a route that meets a junction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepJunction {
    /// The step's index in the route's steps.
    pub step: u32,
    /// The junction object.
    pub node: ObjectId,
}

/// The arms a step of a route of `steps` steps adds at its junction: one for an end, two for an
/// interior step.
pub fn arms(step: u32, steps: usize) -> u64 {
    let last = steps.saturating_sub(1);
    if step == 0 || usize::try_from(step).is_ok_and(|s| s == last) { 1 } else { 2 }
}

/// Which rule of the network invariant a map breaks (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NetworkBreak {
    /// Route `route` names `node`, which is not a junction in a road layer, or the route is not in
    /// one.
    NotAJunction { route: ObjectId, node: ObjectId },
    /// Step `step` of route `route` does not lie on junction `node`.
    OffJunction { route: ObjectId, step: u32, node: ObjectId },
    /// Junction `node` is named by fewer than two steps.
    Lonely { node: ObjectId },
    /// Route `route` names junction `node` more than once, other than at its two ends.
    Twice { route: ObjectId, node: ObjectId },
    /// More than [`MAX_ARMS`] arms meet at junction `node`.
    TooManyArms { node: ObjectId },
    /// An end of route `route` names a junction and also something it meets.
    EndMeetsTwice { route: ObjectId },
}

fn id(id: ObjectId) -> Arg {
    Arg::Literal(id.to_string())
}

impl Explain for NetworkBreak {
    fn message(&self) -> Message {
        use NetworkBreak as B;
        match *self {
            B::NotAJunction { route, node } => {
                Message::new("Road {route} names {node} as a junction, but {node} is not a junction in a road layer, or the road is not in one.")
                    .with("route", id(route))
                    .with("node", id(node))
            }
            B::OffJunction { route, step, node } => Message::new("Step {step} of road {route} does not lie on junction {node}.")
                .with("step", Arg::Literal(step.to_string()))
                .with("route", id(route))
                .with("node", id(node)),
            B::Lonely { node } => Message::new("Junction {node} is met by fewer than two road steps.").with("node", id(node)),
            B::Twice { route, node } => Message::new("Road {route} meets junction {node} more than once.").with("route", id(route)).with("node", id(node)),
            B::TooManyArms { node } => {
                Message::new("More than {max} roads meet at junction {node}.").with("max", Arg::Literal(MAX_ARMS.to_string())).with("node", id(node))
            }
            B::EndMeetsTwice { route } => Message::new("An end of road {route} meets a junction and also names what it joins.").with("route", id(route)),
        }
    }
}

/// What the scan finds of one junction: its point and the arms and steps that meet it.
#[derive(Default)]
struct Met {
    at: Option<GridPoint>,
    arms: u64,
    steps: u64,
}

impl Map {
    /// Checks the network invariant N (see the [module](self) docs): one scan of every object, so
    /// linear in the map's objects and the junctions its routes name. Refused with the first rule
    /// broken, by name.
    pub fn check_network(&self) -> Result<(), DocError> {
        let fail = |b: NetworkBreak| Err(DocError::Network(b));
        let mut met: BTreeMap<ObjectId, Met> = BTreeMap::new();
        for core in self.layers.iter() {
            for node in &core.nodes {
                for &o in node.objects() {
                    if let Some(Payload::Junction(j)) = self.objects.get(o).map(|o| o.payload()) {
                        met.entry(o).or_default().at = Some(j.at);
                    }
                }
            }
        }
        for core in self.layers.iter() {
            for node in &core.nodes {
                for &route in node.objects() {
                    let Some(Payload::Line(line)) = self.objects.get(route).map(|o| o.payload()) else { continue };
                    let Some(first) = line.junctions.first() else { continue };
                    if !core.kind.takes_routes() || !matches!(line.shape, LineShape::Route { .. }) {
                        return fail(NetworkBreak::NotAJunction { route, node: first.node });
                    }
                    let last = u32::try_from(line.steps.len().saturating_sub(1)).unwrap_or(u32::MAX);
                    let mut named: BTreeMap<ObjectId, Vec<u32>> = BTreeMap::new();
                    for t in &line.junctions {
                        let Some(m) = met.get_mut(&t.node) else { return fail(NetworkBreak::NotAJunction { route, node: t.node }) };
                        let Some(at) = m.at else { return fail(NetworkBreak::NotAJunction { route, node: t.node }) };
                        let step = usize::try_from(t.step).ok().and_then(|s| line.steps.get(s));
                        if step != Some(&at) {
                            return fail(NetworkBreak::OffJunction { route, step: t.step, node: t.node });
                        }
                        m.arms = m.arms.saturating_add(arms(t.step, line.steps.len()));
                        m.steps = m.steps.saturating_add(1);
                        named.entry(t.node).or_default().push(t.step);
                        let end = match t.step {
                            0 => Some(0),
                            s if s == last => Some(1),
                            _ => None,
                        };
                        if end.and_then(|e| line.ends.get(e)).is_some_and(|e| *e != LineEnd::Free) {
                            return fail(NetworkBreak::EndMeetsTwice { route });
                        }
                    }
                    for (node, steps) in named {
                        let ok = match steps.as_slice() {
                            [_] => true,
                            [a, b] => *a == 0 && *b == last,
                            _ => false,
                        };
                        if !ok {
                            return fail(NetworkBreak::Twice { route, node });
                        }
                    }
                }
            }
        }
        for (node, m) in met {
            if m.steps < 2 {
                return fail(NetworkBreak::Lonely { node });
            }
            if m.arms > MAX_ARMS {
                return fail(NetworkBreak::TooManyArms { node });
            }
        }
        Ok(())
    }
}
