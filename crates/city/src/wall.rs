//! A town wall: towers at its steps and between them, a gate wherever a street crosses it, and the
//! wall itself cut at the gates and at the water.
//!
//! **Where things stand, and why each part is local.**
//! 1. *Gates.* A street that passes from one side of the wall's line to the other gets a gate there, square to
//!    the wall, as wide as the street takes to get through the wall's thickness. Gates that would overlap
//!    become one, if that is no wider than the widest the wider street could get; else the one with the better claim (wider
//!    street, then the key) stands and the other is reported.
//! 2. *Towers* at the wall's steps, at both banks where it meets water, and spaced evenly between two steps:
//!    places worked out from each stretch alone. A place that overlaps a gate's, or one with a
//!    better claim (free ends, then the other steps, then banks, then those between), stays empty.
//! 3. *The wall* runs from step to step and stops at the water and at every gate that stands. Near a step it
//!    also makes way on the stretches beside the gate's own. A street that crosses in the water gets no gate, and the
//!    wall and its towers keep out of its way there. Any other street the wall or a tower stands in, such as one that runs
//!    on beside the wall past its gate, is reported ([`Rewalled::over`]).
//!
//! A gate's place is taken even when the gate is deleted by hand, so deleting one brings no tower.
//!
//! **What an edit changes.** *Changed ground* is every stretch of wall, as it was and as it is now, that changed; the
//! crossings, before and after, of every street that changed; water that changed; and every tower or
//! gate changed by hand. *A tower or gate farther from all of it than the largest gate and the largest tower
//! together keeps its id, kind and place bit for bit.* With three exceptions:
//! - gates that overlap one another become one or shut one another, so a change runs on through a chain of them, as it
//!   does through towers whose places overlap;
//! - a gate's number changes with the crossings before it on its street, which renames the gate but neither moves
//!   it nor makes it anew;
//! - towers at the water are numbered along their stretch, so water that comes to lie across it before such a tower hands the
//!   tower's id, and what was done to it by hand, to another bank of the same stretch.
//!
//! A wall whose towers or gates would stand past the map's limits is refused.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_doc::object::{MAX_SCALE, MIN_SCALE, SCALE_ONE};
use fantasymapcraft_doc::{SlotKey, Xform};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use crate::error::within;
use crate::fit::Placed;
use crate::ground::{Cells, Near, Obstacles};
use crate::hash::{Stream, below};
use crate::lots::{Kind, points, scaled};
use crate::plane::{P, Q, Quad, add, crossing, dot, length, of, on_segment, outward, rotation_of, sub, unit};
use crate::rederive::{Place, Places, Rederived, Standing, changed, matched, stands};
use crate::{CityBudget, CityError, HouseKey, HouseKind, MAX_LENGTH_MU, MAX_LOTS, MIN_HOUSE_MU, Meter, Side, Step, StepKey, Street, Way, at_most};

/// A wall: straight from step to step. Its step keys are its own, apart from the streets'.
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    pub steps: Vec<Step>,
    /// Whether it runs on from its last step to its first.
    pub closed: bool,
    /// Its thickness.
    pub width: Mu,
    pub towers: TowerStyle,
    pub gates: GateStyle,
}

/// The towers of a wall. Their fronts look to the right of the wall's line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TowerStyle {
    /// The caller's number for the drawing.
    pub kind: u32,
    /// As [`HouseKind::footprint`]; the tower's middle stands on the wall's line.
    pub footprint: GridRect,
    /// The largest distance between the middles of two neighbouring towers; at least twice a
    /// tower's longer side.
    pub spacing: Mu,
}

/// The gates of a wall, each the one drawing at the size its street needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateStyle {
    pub kind: u32,
    /// As [`HouseKind::footprint`]: the width along the wall. Its middle is laid where the street crosses, so a drawing whose
    /// way is not in its middle is given with more ground on the shorter side.
    pub footprint: GridRect,
    /// The way through it at scale 1, in the middle of its width.
    pub opening: Mu,
}

/// Which tower or gate of a wall is which. A *stretch* is the wall from one step to the next, and goes by
/// the step it starts at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartKey {
    /// A street's gate, by the number of the crossing along the street, starting at 0. Every crossing
    /// counts, also one that gets no gate.
    Gate { street: ObjectId, ordinal: u32 },
    /// The tower at a step.
    Corner(StepKey),
    /// A tower where a stretch goes into water or comes out of it, by number along the stretch.
    Bank { step: StepKey, ordinal: u32 },
    /// A tower between a stretch's ends, by number along it.
    Between { step: StepKey, ordinal: u32 },
}

/// Marks the ordinals of gates' slots, whose cell holds the street's id.
const GATE: u32 = 1 << 31;

impl PartKey {
    /// The key as the slot of an instance (`doc`), under the wall's own object.
    pub fn slot(self) -> SlotKey {
        let of = |step: StepKey, tag, ordinal| SlotKey { cell: [step.0.cast_signed(), tag], ordinal };
        match self {
            PartKey::Gate { street, ordinal } => {
                let id = street.raw();
                SlotKey { cell: [(id as u32).cast_signed(), ((id >> 32) as u32).cast_signed()], ordinal: ordinal | GATE }
            }
            PartKey::Corner(step) => of(step, 0, 0),
            PartKey::Bank { step, ordinal } => of(step, 1, ordinal),
            PartKey::Between { step, ordinal } => of(step, 2, ordinal),
        }
    }

    /// The key a slot stores; `None` for a slot no wall made.
    pub fn from_slot(slot: SlotKey) -> Option<Self> {
        let ([a, b], ordinal) = (slot.cell.map(i32::cast_unsigned), slot.ordinal);
        if ordinal & GATE != 0 {
            let street = ObjectId::from_raw(u64::from(b) << 32 | u64::from(a))?;
            return Some(PartKey::Gate { street, ordinal: ordinal & !GATE });
        }
        match (b, ordinal) {
            (0, 0) => Some(PartKey::Corner(StepKey(a))),
            (1, _) => Some(PartKey::Bank { step: StepKey(a), ordinal }),
            (2, _) => Some(PartKey::Between { step: StepKey(a), ordinal }),
            _ => None,
        }
    }

    /// A tower's step, or the one its stretch starts at.
    fn step(self) -> Option<StepKey> {
        match self {
            PartKey::Gate { .. } => None,
            PartKey::Corner(step) | PartKey::Bank { step, .. } | PartKey::Between { step, .. } => Some(step),
        }
    }

    fn street(self) -> Option<ObjectId> {
        if let PartKey::Gate { street, .. } = self { Some(street) } else { None }
    }
}

/// What [`rewall`] gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewalled {
    /// The towers and gates, as [`crate::rederive`] gives houses, with these differences. `orphaned`: its step, stretch or
    /// crossing is gone, or it is a gate kept by hand whose crossing has moved away from it (the
    /// crossing then gets a new one); the wall and its towers do not keep off it. `held`: a kind chosen by hand that does not fit its place.
    /// `in_the_way`: kept by hand, and now over another gate, in the water, a tower off the wall, or a gate
    /// that its street does not fit through.
    pub parts: Rederived<PartKey>,
    /// The wall's ground with the plan carried out, in pieces by the stretch they belong to.
    pub body: Vec<(StepKey, Ring)>,
    /// Everything houses must keep off, for [`crate::Town::obstacles`]: the body, and every tower and gate that
    /// stands. (Orphans are the caller's, as a town's are.)
    pub ground: Vec<MultiPolygon>,
    /// Gates whose street meets the wall at less than 30°, or runs along inside it: too narrow for it.
    pub narrow: Vec<PartKey>,
    /// Crossings without a gate, because another with the better claim stands there and one gate for both
    /// would be too wide, or they cross different stretches.
    pub shut: Vec<PartKey>,
    /// Streets that the wall or a tower stands in, however that came about (a gate deleted, shut, too narrow or moved by hand, or a
    /// street that runs on close along the wall past its gate), and the step from which that stretch of wall is counted.
    pub over: Vec<(ObjectId, StepKey)>,
}

/// The plan that brings the towers and gates `standing` to `wall`, given the streets and the water; with
/// none standing it creates them all. Applied, it leaves nothing more to do.
pub fn rewall(
    wall: &Wall,
    streets: &[Street],
    water: &[MultiPolygon],
    standing: &[Standing<PartKey>],
    limits: &Limits,
    budget: &CityBudget,
) -> Result<Rewalled, CityError> {
    at_most("towers and gates", standing.len() as u64, budget.max_lots, MAX_LOTS)?;
    let mut site = Works::new(wall, streets, water, standing, limits, budget)?;
    let parts = matched(&mut site, standing, limits)?;

    // Everything that stands with the plan carried out.
    let mut grounds: Vec<(PartKey, Quad)> = Vec::new();
    let by_id: BTreeMap<ObjectId, &Standing<PartKey>> = standing.iter().map(|s| (s.id, s)).collect();
    let own = |key: PartKey| if key.street().is_some() { wall.gates.footprint } else { wall.towers.footprint };
    for s in parts.keep.iter().filter_map(|i| by_id.get(i)).filter(|s| !s.by_hand.tombstone) {
        grounds.push((s.key, Quad::placed(s.footprint, &s.xform, limits)?));
    }
    for (id, h) in &parts.update {
        match by_id.get(id) {
            Some(s) if s.by_hand.tombstone => {}
            Some(s) if changed(&s.by_hand) => grounds.push((h.key, Quad::placed(s.footprint, &h.xform, limits)?)),
            _ => grounds.push((h.key, Quad::placed(own(h.key), &h.xform, limits)?)),
        }
    }
    for h in &parts.create {
        grounds.push((h.key, Quad::placed(own(h.key), &h.xform, limits)?));
    }
    grounds.sort_by_key(|g| g.0);

    let body = site.body(&grounds)?;
    let towers = grounds.iter().filter_map(|(k, q)| Some((k.step()?, *q)));
    let over = site.over(streets, &body.iter().copied().chain(towers).collect::<Vec<_>>())?;
    let body = body.into_iter().map(|(k, q)| Ok((k, q.ring(limits)?))).collect::<Result<Vec<_>, CityError>>()?;
    let region = |r: Ring| MultiPolygon::new([Polygon::new(r, [])]);
    let mut ground: Vec<MultiPolygon> = body.iter().map(|(_, r)| region(r.clone())).collect();
    for (_, q) in &grounds {
        ground.push(region(q.ring(limits)?));
    }
    let list = |of: fn(&Part) -> bool| site.parts.iter().filter(|p| of(p)).map(|p| p.key).collect::<Vec<_>>();
    Ok(Rewalled { narrow: list(|p| p.live && p.narrow), shut: list(|p| p.shut), parts, body, ground, over })
}

/// The wall from one step to the next one that lies elsewhere.
struct Stretch {
    key: StepKey,
    a: GridPoint,
    b: GridPoint,
    u: P,
    len: f64,
    /// Where it is on land, from its start, in order.
    dry: Vec<[f64; 2]>,
}

impl Stretch {
    fn at(&self, x: f64) -> P {
        add(of(self.a), self.u, x)
    }

    /// `p` along the stretch, and to the right of it.
    fn local(&self, p: P) -> P {
        let d = sub(p, of(self.a));
        [dot(d, self.u), -dot(d, outward(self.u))]
    }

    /// What `q` covers of the wall here, `half` to each side of the line.
    fn under(&self, q: &[P; 4], half: f64) -> Option<[f64; 2]> {
        let q = q.map(|p| self.local(p));
        let mut out: Option<[f64; 2]> = None;
        for i in 0..4 {
            let (a, d) = (q[i], sub(q[(i + 1) % 4], q[i]));
            // The shares of this edge where it enters the wall's thickness and leaves it.
            let at = |y: f64| if d[1] == 0.0 { None } else { Some((y - a[1]) / d[1]) };
            let (from, to) = match (at(-half), at(half)) {
                (Some(s), Some(t)) => (s.min(t).max(0.0), s.max(t).min(1.0)),
                _ => (0.0, if a[1].abs() <= half { 1.0 } else { -1.0 }),
            };
            for x in [from, to].into_iter().filter(|_| from <= to).map(|t| a[0] + d[0] * t) {
                out = Some(out.map_or([x, x], |[lo, hi]| [lo.min(x), hi.max(x)]));
            }
        }
        // The end of the wall may run on past the step by as much as its half thickness.
        out.filter(|o| o[1] > -half && o[0] < self.len + half)
    }

    fn dry_at(&self, x: f64) -> bool {
        self.dry.get(self.dry.partition_point(|d| d[1] < x)).is_some_and(|d| d[0] <= x)
    }
}

/// The place of a tower or gate.
#[derive(Clone)]
struct Part {
    key: PartKey,
    at: P,
    /// Along the stretch, and which stretch.
    x: f64,
    stretch: usize,
    rotation: u16,
    scale: u32,
    quad: Quad,
    /// Whether one is built here.
    live: bool,
    /// Who has the better claim to the ground, the least first ([`tower_claim`]; of gates the one with the
    /// wider street); then the key decides.
    claim: (u8, i64, u64),
    /// The way through a gate that its street needs, and half that street's width, in quanta.
    need: f64,
    half: f64,
    narrow: bool,
    /// Near a step, what its street takes of the stretches there.
    beside: Vec<(usize, [f64; 2])>,
    /// The gate that serves this crossing too.
    within: Option<PartKey>,
    shut: bool,
    /// A crossing in the water: no gate, but nothing else stands in the street's way either.
    wet: bool,
}

struct Works<'a> {
    stretches: Vec<Stretch>,
    closed: bool,
    half: f64,
    tower: Kind,
    spacing: f64,
    gate: Kind,
    /// The way through a gate as a share of its width.
    share: f64,
    /// Sorted by key.
    parts: Vec<Part>,
    near: Near,
    hands: Vec<(PartKey, Quad)>,
    hands_near: Near,
    /// The streets whose gates stand exactly at the crossings there are, by number.
    whole: BTreeSet<ObjectId>,
    side: i64,
    cells: Cells,
    meter: Meter,
    limits: &'a Limits,
}

/// The least sine of the angle at which a gate still lets its street through.
const SHALLOW: f64 = 0.5;

fn overlap(a: [f64; 2], b: [f64; 2]) -> bool {
    a[0] < b[1] && b[0] < a[1]
}

impl<'a> Works<'a> {
    fn new(
        wall: &Wall,
        streets: &[Street],
        water: &[MultiPolygon],
        standing: &[Standing<PartKey>],
        limits: &'a Limits,
        budget: &CityBudget,
    ) -> Result<Self, CityError> {
        points(streets, budget)?;
        at_most("wall steps", wall.steps.len() as u64, budget.max_points, crate::MAX_POINTS)?;
        let half = within("wall thickness", wall.width.0, MIN_HOUSE_MU, MAX_LENGTH_MU)? * Q / 2.0;
        let tower = Kind::new(&HouseKind { id: wall.towers.kind, footprint: wall.towers.footprint, weight: 1 })?;
        let gate = Kind::new(&HouseKind { id: wall.gates.kind, footprint: wall.gates.footprint, weight: 1 })?;
        let longer = tower.width.max(tower.depth) / Q;
        let spacing = within("tower spacing", wall.towers.spacing.0, 2.0 * longer, 2.0 * MAX_LENGTH_MU)? * Q;
        let share = within("gate opening", wall.gates.opening.0, MIN_HOUSE_MU / 4.0, gate.width / Q)? * Q / gate.width;

        let mut keys = BTreeSet::new();
        for s in &wall.steps {
            s.at.check(limits)?;
            if !keys.insert(s.key) {
                return Err(CityError::WallStepTwice { step: s.key });
            }
        }
        // Of steps on one spot in a row, the first counts.
        let mut steps = wall.steps.clone();
        steps.dedup_by_key(|s| s.at);
        while wall.closed && steps.len() > 1 && steps.first().map(|s| s.at) == steps.last().map(|s| s.at) {
            steps.pop();
        }
        if steps.len() < 2 {
            return Err(CityError::WallSteps);
        }
        let ends = steps.iter().zip(steps.iter().cycle().skip(1)).take(if wall.closed { steps.len() } else { steps.len() - 1 });
        let mut stretches: Vec<Stretch> = ends
            .filter_map(|(a, b)| {
                let d = sub(of(b.at), of(a.at));
                Some(Stretch { key: a.key, a: a.at, b: b.at, u: unit(d)?, len: length(d), dry: Vec::new() })
            })
            .collect();
        let total: f64 = stretches.iter().map(|s| (s.len / spacing).ceil()).sum();
        at_most("towers", total as u64, budget.max_lots, MAX_LOTS)?;

        let (mut cells, mut meter) = (Cells::new(budget), Meter::new(budget));
        let longest = stretches.iter().map(|s| s.len).fold(0.0, f64::max);
        let side = (4.0 * longer * Q).max(longest / 16.0).max(Q) as i64;
        let water = Obstacles::new(water, side, budget, &mut cells)?;
        for s in &mut stretches {
            s.dry = dry(s, &water, &mut meter)?;
        }
        let banks: usize = stretches.iter().map(|s| s.dry.iter().map(|d| usize::from(d[0] > 0.0) + usize::from(d[1] < s.len)).sum::<usize>()).sum();
        at_most("towers", total as u64 + banks as u64, budget.max_lots, MAX_LOTS)?;

        let mut site = Self {
            stretches,
            closed: wall.closed,
            half,
            tower,
            spacing,
            gate,
            share,
            parts: Vec::new(),
            near: Near::new(side),
            hands: Vec::new(),
            hands_near: Near::new(side),
            whole: BTreeSet::new(),
            side,
            cells,
            meter,
            limits,
        };
        let mut parts = site.gates(streets, budget)?;
        parts.extend(site.towers(steps.last().copied().filter(|_| !wall.closed))?);
        site.claim(&mut parts)?;
        parts.sort_by_key(|p| p.key);
        let mut near = Near::new(side);
        for (i, p) in parts.iter().enumerate() {
            near.add_quad(i as u32, &p.quad, 0.0, &mut site.cells)?;
        }
        (site.parts, site.near) = (parts, near.sealed());
        site.whole = site.whole_streets(standing);
        Ok(site)
    }

    /// Every crossing of the wall by a street, with its gate's place.
    fn gates(&mut self, streets: &[Street], budget: &CityBudget) -> Result<Vec<Part>, CityError> {
        let mut seen = BTreeSet::new();
        let Some(first) = self.stretches.first() else { return Ok(Vec::new()) };
        let all = self.stretches.iter().fold(GridRect::new(first.a, first.b), |r, s| r.including(s.a).including(s.b));
        let mut out = Vec::new();
        for street in streets {
            street.stretches()?;
            if !seen.insert(street.id) {
                return Err(CityError::StreetTwice { street: street.id });
            }
            let mut line: Vec<GridPoint> = street.spans(self.limits)?.concat();
            line.dedup();
            let half = street.width.0 * Q / 2.0;
            // The crossings so far, each with the segment of the street's line it is on.
            let mut met: Vec<(usize, usize, f64)> = Vec::new();
            for (j, w) in line.windows(2).enumerate() {
                self.meter.charge(1)?;
                let (a, b) = (w[0], w[1]);
                if !crate::plane::close(GridRect::new(a, b), all, 1.0) {
                    continue;
                }
                self.meter.charge(self.stretches.len())?;
                let mut hits: Vec<(f64, usize, f64)> = Vec::new();
                for (i, s) in self.stretches.iter().enumerate() {
                    hits.extend(crossing([a, b], [s.a, s.b]).map(|(along, x)| (along, i, x * s.len)));
                }
                hits.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                for (_, i, x) in hits {
                    // Over the line and back with nothing but points on it in between is only a touch.
                    let mut touch = false;
                    if let Some(&(k, before, _)) = met.last() {
                        let between = line.get(k + 1..=j).unwrap_or_default();
                        touch = !between.is_empty() || self.step_on(before, i, [a, b]);
                        for &p in between {
                            if touch {
                                self.meter.charge(self.stretches.len())?;
                                touch = self.stretches.iter().any(|s| on_segment(p, s.a, s.b));
                            }
                        }
                    }
                    if touch {
                        met.pop();
                    } else {
                        met.push((j, i, x));
                    }
                }
            }
            at_most("gates", (out.len() + met.len()) as u64, budget.max_lots, MAX_LOTS)?;
            for ((j, i, x), ordinal) in met.into_iter().zip(0..) {
                let Some(s) = self.stretches.get(i) else { continue };
                let (lo, hi, narrow) = passage(s, &line, j, x, half, self.half, &mut self.meter)?;
                let key = PartKey::Gate { street: street.id, ordinal };
                let live = s.dry_at(x);
                let mut g = Part { narrow, live, wet: !live, ..self.gate_at(key, i, [lo, hi], half)? };
                if g.wet {
                    // Only the street itself, as deep as a tower.
                    let deep = self.tower.width.max(self.tower.depth);
                    g.quad = Quad::boxed([add(s.at(lo), outward(s.u), -deep / 2.0), s.u, outward(s.u)], [0.0, hi - lo], deep, self.limits)?;
                }
                let beside = self.by_a_step(&g, &line, j, x)?;
                out.push(Part { beside, ..g });
            }
        }
        self.merge(out)
    }

    /// Whether a step that two stretches share lies on `street`, a piece of one: it only touches them there.
    fn step_on(&self, i: usize, j: usize, street: [GridPoint; 2]) -> bool {
        let (Some(s), Some(t)) = (self.stretches.get(i), self.stretches.get(j)) else { return false };
        [s.a, s.b].iter().any(|&p| (p == t.a || p == t.b) && on_segment(p, street[0], street[1]))
    }

    /// The place of a gate on stretch `i` that lets through what lies between two places along it.
    fn gate_at(&self, key: PartKey, i: usize, [lo, hi]: [f64; 2], half: f64) -> Result<Part, CityError> {
        // Its middle stays on the stretch.
        let x = ((lo + hi) / 2.0).clamp(0.0, self.stretches.get(i).map_or(0.0, |s| s.len));
        let need = 2.0 * (hi - x).max(x - lo);
        let (scale, narrow) = self.gate_scale(need, &self.gate);
        let part = self.part(key, (0, -(half as i64), 0), (i, x), None, &self.gate, scale)?;
        Ok(Part { need, half, narrow, ..part })
    }

    /// What the street through gate `g` takes of its own stretch, and of those before and after it that lie no farther than the
    /// gate reaches from corner to corner from where it crosses, at `x` on segment `j` of its line.
    fn by_a_step(&mut self, g: &Part, line: &[GridPoint], j: usize, x: f64) -> Result<Vec<(usize, [f64; 2])>, CityError> {
        // From corner to corner of the gate.
        let (n, close) = (self.stretches.len(), length(sub(of(g.quad.0[2]), of(g.quad.0[0]))));
        let Some((at, len)) = self.stretches.get(g.stretch).map(|s| (s.at(x), s.len)) else { return Ok(Vec::new()) };
        // Those before it, and those after it, each while the wall is not as long.
        let mut by: BTreeSet<usize> = BTreeSet::new();
        for (mut far, onward) in [(x, false), (len - x, true)] {
            let mut i = g.stretch;
            while far < close {
                let next = if onward { Some(i + 1).filter(|&i| i < n) } else { i.checked_sub(1) };
                let Some(next) = next.or(self.closed.then_some(if onward { 0 } else { n - 1 })).filter(|&i| i != g.stretch) else { break };
                self.meter.charge(1)?;
                by.insert(next);
                far += self.stretches.get(next).map_or(close, |s| s.len);
                i = next;
            }
        }
        if by.is_empty() {
            return Ok(Vec::new());
        }
        // The street's ground, both ways from the crossing: all that may take wall as far off as that.
        by.insert(g.stretch);
        let close = close + g.half;
        let mut out = Vec::new();
        let (back, ahead) = line.split_at_checked(j + 1).unwrap_or_default();
        let ways: [&mut dyn Iterator<Item = &GridPoint>; 2] = [&mut back.iter().rev(), &mut ahead.iter()];
        for way in ways {
            let (mut from, mut ground) = (at, Vec::new());
            for &p in way {
                self.meter.charge(1)?;
                let d = sub(of(p), from);
                let Some(u) = unit(d) else { continue };
                let (side, to) = (outward(u), add(from, u, length(d).min(close)));
                ground.push([add(from, side, g.half), add(to, side, g.half), add(to, side, -g.half), add(from, side, -g.half)]);
                from = of(p);
                if length(sub(from, at)) > close {
                    break;
                }
            }
            for &i in &by {
                let Some(s) = self.stretches.get(i) else { continue };
                self.meter.charge(ground.len())?;
                // One piece, so that nothing is left outside a bend of the street.
                let took = ground.iter().filter_map(|q| s.under(q, self.half)).reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]);
                out.extend(took.map(|t| (i, t)));
            }
        }
        Ok(out)
    }

    /// The size at which a gate's drawing leaves `need` open and covers the wall's thickness, and whether it
    /// cannot be that large. Every drawing is taken to be open over the same share of its width.
    fn gate_scale(&self, need: f64, kind: &Kind) -> (u32, bool) {
        let k = (need / (self.share * kind.width)).max(2.0 * self.half / kind.depth) * f64::from(SCALE_ONE);
        ((k.ceil() as u32).clamp(MIN_SCALE, MAX_SCALE), k > f64::from(MAX_SCALE))
    }

    /// Something centred on stretch `i` at `x` along it, turned as the stretch or along `u`.
    fn part(&self, key: PartKey, claim: (u8, i64, u64), (i, x): (usize, f64), u: Option<P>, kind: &Kind, scale: u32) -> Result<Part, CityError> {
        let (at, u) = self.stretches.get(i).map_or(([0.0; 2], [1.0, 0.0]), |s| (s.at(x), u.unwrap_or(s.u)));
        let rotation = rotation_of(u);
        let quad = Quad::placed(kind.base, &kind.about(at, rotation, scale)?, self.limits)?;
        Ok(Part {
            key,
            at,
            x,
            stretch: i,
            rotation,
            scale,
            quad,
            live: true,
            claim,
            need: 0.0,
            half: 0.0,
            narrow: false,
            beside: Vec::new(),
            within: None,
            shut: false,
            wet: false,
        })
    }

    /// Makes one gate of those on a stretch that would overlap, under the key with the better claim, or
    /// shuts the other where one would be much too wide.
    fn merge(&self, mut gates: Vec<Part>) -> Result<Vec<Part>, CityError> {
        gates.sort_by(|a, b| a.stretch.cmp(&b.stretch).then(a.x.total_cmp(&b.x)).then(a.key.cmp(&b.key)));
        let mut done: Vec<Part> = Vec::with_capacity(gates.len());
        let mut open: Vec<usize> = Vec::new();
        for mut g in gates {
            while g.live {
                let Some(&top) = open.last() else { break };
                let Some(p) = done.get_mut(top) else { break };
                let span = |g: &Part, w: f64| [g.x - w / 2.0, g.x + w / 2.0];
                let ground = |g: &Part| span(g, self.gate.width * scaled(g.scale));
                if p.stretch != g.stretch || !overlap(ground(p), ground(&g)) {
                    break;
                }
                let (a, b) = (span(p, p.need), span(&g, g.need));
                let both = [a[0].min(b[0]), a[1].max(b[1])];
                let better = if (p.claim, p.key) < (g.claim, g.key) { &*p } else { &g };
                let one = both[1] - both[0] <= most(better.half, self.half);
                let (key, half, narrow) = (better.key, better.half, p.narrow || g.narrow);
                if one {
                    let m = self.gate_at(key, g.stretch, both, half)?;
                    let m = Part { narrow: narrow || m.narrow, beside: [p.beside.as_slice(), &g.beside].concat(), ..m };
                    if key == g.key {
                        (p.live, p.within, g) = (false, Some(key), m);
                        open.pop();
                    } else {
                        // `g` is in it, and the wider one may now reach the one before.
                        (g.live, g.within) = (false, Some(key));
                        done.push(g);
                        g = m;
                        open.pop();
                        done.remove(top);
                    }
                } else if key == g.key {
                    (p.live, p.shut) = (false, true);
                    open.pop();
                } else {
                    (g.live, g.shut) = (false, true);
                }
            }
            if g.live {
                open.push(done.len());
            }
            done.push(g);
        }
        Ok(done)
    }

    /// Every tower's place; `last` is the last step of an open wall.
    fn towers(&self, last: Option<Step>) -> Result<Vec<Part>, CityError> {
        let mut out = Vec::new();
        let n = self.stretches.len();
        let tower = |key, class, i, x, u| self.part(key, tower_claim(key, class), (i, x), u, &self.tower, SCALE_ONE);
        for (i, s) in self.stretches.iter().enumerate() {
            let before = self.before(i);
            // At a step it stands evenly to both sides.
            let u = before.and_then(|b| unit(add(b.u, s.u, 1.0)));
            let wet = !s.dry_at(0.0) && before.is_none_or(|b| !b.dry_at(b.len));
            out.push(Part { live: !wet, ..tower(PartKey::Corner(s.key), if before.is_none() { 1 } else { 2 }, i, 0.0, u)? });
            let mut ordinal = 0;
            for d in &s.dry {
                // On the land, with its side at the water.
                let inland = (self.tower.width / 2.0).min((d[1] - d[0]) / 2.0);
                for x in [(d[0] > 0.0).then_some(d[0] + inland), (d[1] < s.len).then_some(d[1] - inland)].into_iter().flatten() {
                    out.push(tower(PartKey::Bank { step: s.key, ordinal }, 3, i, x, None)?);
                    ordinal += 1;
                }
            }
            let gaps = (s.len / self.spacing).ceil();
            for ordinal in 0..(gaps as u32).saturating_sub(1) {
                let x = s.len * f64::from(ordinal + 1) / gaps;
                out.push(Part { live: s.dry_at(x), ..tower(PartKey::Between { step: s.key, ordinal }, 4, i, x, None)? });
            }
            if let Some(end) = last.filter(|_| i + 1 == n) {
                out.push(Part { live: s.dry_at(s.len), ..tower(PartKey::Corner(end.key), 1, i, s.len, None)? });
            }
        }
        Ok(out)
    }

    /// The stretch that ends where stretch `i` starts.
    fn before(&self, i: usize) -> Option<&Stretch> {
        i.checked_sub(1).or_else(|| self.closed.then(|| self.stretches.len().saturating_sub(1))).and_then(|j| self.stretches.get(j))
    }

    /// Leaves empty every place that overlaps one with a better claim where something stands.
    fn claim(&mut self, parts: &mut [Part]) -> Result<(), CityError> {
        parts.sort_by_key(|p| (p.claim, p.key));
        let mut near = Near::new(self.side);
        for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.live || p.wet) {
            near.add_quad(i as u32, &p.quad, 0.0, &mut self.cells)?;
        }
        let near = near.sealed();
        for i in 0..parts.len() {
            let Some((quad, gate)) = parts.get(i).filter(|p| p.live).map(|p| (p.quad, p.key.street().is_some())) else { continue };
            let by = near.near(quad.bounds(), 0.0, &mut self.meter)?;
            self.meter.charge(by.len())?;
            let taken =
                by.iter().map(|&j| j as usize).filter(|&j| j < i).filter_map(|j| parts.get(j)).any(|p| (p.live || p.wet && !gate) && p.quad.overlaps(&quad));
            if let Some(p) = parts.get_mut(i).filter(|_| taken) {
                (p.live, p.shut) = (false, gate);
            }
        }
        // With a gate that serves several crossings, all of them are shut. It has the better claim, so it comes first.
        let mut shut = BTreeSet::new();
        for p in parts.iter_mut() {
            p.shut |= p.within.is_some_and(|k| shut.contains(&k));
            shut.extend(p.shut.then_some(p.key));
        }
        Ok(())
    }

    /// The streets with a gate standing at every crossing that has one, and no other.
    fn whole_streets(&self, standing: &[Standing<PartKey>]) -> BTreeSet<ObjectId> {
        let mut by: BTreeMap<ObjectId, (Vec<PartKey>, Vec<PartKey>)> = BTreeMap::new();
        for p in self.parts.iter().filter(|p| p.live) {
            by.extend(p.key.street().filter(|s| !by.contains_key(s)).map(|s| (s, Default::default())));
            if let Some(of) = p.key.street().and_then(|s| by.get_mut(&s)) {
                of.0.push(p.key);
            }
        }
        for s in standing {
            if let Some(of) = s.key.street().and_then(|k| by.get_mut(&k)) {
                of.1.push(s.key);
            }
        }
        by.values_mut().for_each(|(_, b)| b.sort());
        by.into_iter().filter(|(_, (a, b))| a == b).map(|(s, _)| s).collect()
    }

    /// The wall's ground: every stretch but for the water and the gates that stand.
    fn body(&mut self, grounds: &[(PartKey, Quad)]) -> Result<Vec<(StepKey, Quad)>, CityError> {
        let gates: Vec<&(PartKey, Quad)> = grounds.iter().filter(|g| g.0.street().is_some()).collect();
        let stands: BTreeSet<PartKey> = gates.iter().map(|g| g.0).collect();
        let beside: Vec<(usize, [f64; 2])> = self
            .parts
            .iter()
            .filter(|p| p.wet || p.live && stands.contains(&p.key))
            .flat_map(|p| p.beside.iter().copied().chain(p.wet.then_some((p.stretch, [p.x - p.need / 2.0, p.x + p.need / 2.0]))))
            .collect();
        let mut out = Vec::new();
        let n = self.stretches.len();
        for (i, s) in self.stretches.iter().enumerate() {
            self.meter.charge(gates.len() + beside.len() + 1)?;
            let mut open: Vec<[f64; 2]> =
                gates.iter().filter_map(|(_, q)| s.under(&self.way(q), self.half)).chain(beside.iter().filter(|b| b.0 == i).map(|b| b.1)).collect();
            open.sort_by(|a, b| a[0].total_cmp(&b[0]));
            // A turn of at most a right angle is mitred; past that both ends are square and run on.
            let after = self.stretches.get(if i + 1 < n { i + 1 } else { 0 }).filter(|_| i + 1 < n || self.closed);
            let mitre = |a: Option<&Stretch>, b: Option<&Stretch>| match (a, b) {
                (Some(a), Some(b)) if dot(a.u, b.u) >= 0.0 => (self.half * (a.u[0] * b.u[1] - a.u[1] * b.u[0]) / (1.0 + dot(a.u, b.u)), 0.0),
                (Some(_), Some(_)) => (0.0, self.half),
                _ => (0.0, 0.0),
            };
            let (mut from, mut to) = (mitre(self.before(i), Some(s)), mitre(Some(s), after));
            if from.0.abs() + to.0.abs() >= s.len {
                (from.0, to.0) = (0.0, 0.0);
            }
            // A way through at the very end takes the corner too.
            let uncut = [!open.iter().any(|o| o[0] <= 0.0), !open.iter().any(|o| o[1] >= s.len)];
            self.meter.charge(s.dry.len().saturating_mul(open.len() + 1))?;
            for &[a, b] in &s.dry {
                let mut x = a;
                for &[c, d] in open.iter().chain(&[[b, b]]) {
                    let end = c.min(b);
                    let (k0, e0) = if x <= 0.0 && uncut[0] { from } else { (0.0, 0.0) };
                    let (k1, e1) = if end >= s.len && uncut[1] { to } else { (0.0, 0.0) };
                    if end - x - k0.abs() - k1.abs() > THIN {
                        let right = outward(s.u).map(|v| -v);
                        // On the right a turn to the right cuts the corner.
                        let corner = |x: f64, y: f64| {
                            let p = add(s.at(x), right, y);
                            to_grid(p[0]).zip(to_grid(p[1])).map(|(x, y)| GridPoint::new(x, y))
                        };
                        let h = self.half;
                        let ring = [corner(x - e0 - k0, -h), corner(end + e1 + k1, -h), corner(end + e1 - k1, h), corner(x - e0 + k0, h)];
                        if let [Some(a), Some(b), Some(c), Some(d)] = ring {
                            out.push((s.key, Quad([a, b, c, d])));
                        }
                    }
                    x = x.max(d);
                }
            }
        }
        Ok(out)
    }

    /// The streets that `pieces` of the wall stand in.
    fn over(&mut self, streets: &[Street], pieces: &[(StepKey, Quad)]) -> Result<Vec<(ObjectId, StepKey)>, CityError> {
        let Some(all) = pieces.iter().map(|p| p.1.bounds()).reduce(|a, b| a.including(b.min()).including(b.max())) else { return Ok(Vec::new()) };
        let mut near = Near::new(self.side);
        for (i, (_, q)) in pieces.iter().enumerate() {
            near.add_quad(i as u32, q, 0.0, &mut self.cells)?;
        }
        let near = near.sealed();
        let mut out = BTreeSet::new();
        for street in streets {
            let half = street.width.0 * Q / 2.0;
            for line in street.spans(self.limits)? {
                self.meter.charge(line.len())?;
                for w in line.windows(2).filter(|w| crate::plane::close(GridRect::new(w[0], w[1]), all, half)) {
                    let by = near.near(GridRect::new(w[0], w[1]), half, &mut self.meter)?;
                    self.meter.charge(by.len())?;
                    let stands = by.iter().filter_map(|&i| pieces.get(i as usize)).filter(|(_, q)| q.off_segment(w[0], w[1]) < half - GRAZE);
                    out.extend(stands.map(|p| (street.id, p.0)));
                }
            }
        }
        Ok(out.into_iter().collect())
    }
}

/// How far the wall may stand in a street without being reported, in quanta: more than rounding makes of it.
const GRAZE: f64 = 32.0;

/// Pieces of wall no longer than this are left out, in quanta.
const THIN: f64 = 8.0;

/// The widest way through a wall of half thickness `wall` that a street of half width `half` gets.
fn most(half: f64, wall: f64) -> f64 {
    2.0 * (half + wall * (1.0 - SHALLOW * SHALLOW).sqrt()) / SHALLOW
}

/// A tower's claim: free ends (1), other steps (2), banks (3), those between (4). Within a class chance
/// decides, so that a change among steps set close together does not run on from one to the next.
fn tower_claim(key: PartKey, class: u8) -> (u8, i64, u64) {
    let step = StepKey(key.slot().cell[0].cast_unsigned());
    (class, 0, below(Seed(0), Stream::Own, HouseKey { step, way: Way::Ahead, side: Side::Left, ordinal: 0 }, u64::MAX))
}

/// Where stretch `s` is on land.
fn dry(s: &Stretch, water: &Obstacles, meter: &mut Meter) -> Result<Vec<[f64; 2]>, CityError> {
    let edges = water.near(GridRect::new(s.a, s.b), meter)?;
    meter.charge(edges.len())?;
    let mut at: Vec<f64> = edges.iter().filter_map(|&e| crossing(e, [s.a, s.b])).map(|(_, x)| x * s.len).collect();
    at.extend([0.0, s.len]);
    at.sort_by(f64::total_cmp);
    let mut out: Vec<[f64; 2]> = Vec::new();
    for w in at.windows(2).filter(|w| w[1] - w[0] > THIN || at.len() == 2) {
        let [x, y] = s.at((w[0] + w[1]) / 2.0);
        if water.holds(GridPoint::new(x as i64, y as i64), meter)? {
            continue;
        }
        match out.last_mut() {
            Some(last) if w[0] - last[1] <= THIN => last[1] = w[1],
            _ => out.push([w[0], w[1]]),
        }
    }
    Ok(out)
}

/// What a street takes of stretch `s` to get through a wall of half thickness `wall`, about its crossing at `x` on
/// segment `j` of its line; and whether that is cut short.
fn passage(s: &Stretch, line: &[GridPoint], j: usize, x: f64, half: f64, wall: f64, meter: &mut Meter) -> Result<(f64, f64, bool), CityError> {
    let (mut lo, mut hi, mut narrow) = (x - half, x + half, false);
    let most = most(half, wall);
    let (back, ahead) = line.split_at_checked(j + 1).unwrap_or_default();
    let ways: [&mut dyn Iterator<Item = &GridPoint>; 2] = [&mut back.iter().rev(), &mut ahead.iter()];
    for way in ways {
        let mut from = [x, 0.0];
        for &p in way {
            meter.charge(1)?;
            let to = s.local(of(p));
            let d = sub(to, from);
            let len = length(d);
            if len == 0.0 {
                continue;
            }
            // Where this piece of the street leaves the wall's thickness.
            let edge = wall.copysign(if to[1] == 0.0 { from[1] } else { to[1] });
            let out = if from[1].abs() >= wall {
                0.0
            } else if to[1].abs() > wall {
                ((edge - from[1]) / d[1]).clamp(0.0, 1.0)
            } else {
                1.0
            };
            if out > 0.0 {
                narrow |= d[1].abs() / len < SHALLOW;
                let end = from[0] + d[0] * out;
                (lo, hi) = (lo.min(from[0].min(end) - half), hi.max(from[0].max(end) + half));
            }
            // Past it, the street's side still reaches into the wall while its middle is close by, the
            // farthest where the middle is off by the half width times the cosine.
            for t in [out, 1.0, (edge + (half * d[0].abs() / len).copysign(edge) - from[1]) / d[1]] {
                let p = add(from, d, if t.is_finite() { t.clamp(out, 1.0) } else { 1.0 });
                let off = (p[1].abs() - wall).max(0.0);
                if off < half {
                    let round = (half * half - off * off).sqrt();
                    (lo, hi) = (lo.min(p[0] - round), hi.max(p[0] + round));
                }
            }
            if hi - lo > most || to[1].abs() >= wall + half {
                break;
            }
            from = to;
        }
    }
    if hi - lo > most + 1.0 {
        return Ok((x - most / 2.0, x + most / 2.0, true));
    }
    Ok((lo, hi, narrow))
}

/// How far apart two things stand, by their middles.
fn apart(a: &Quad, b: &Quad) -> f64 {
    length(sub(a.centre(), b.centre()))
}

fn wide(q: &Quad) -> f64 {
    length(sub(of(q.0[3]), of(q.0[0])))
}

fn covers(q: &Quad, p: P) -> bool {
    let p = GridPoint::new(p[0] as i64, p[1] as i64);
    q.crossed_by(p, p)
}

impl Works<'_> {
    /// Whether a gate standing on `q` is near enough to a gate's place to be its gate still; one that will
    /// not move must stand on the crossing, or the street would run into the wall.
    fn beside(s: &Standing<PartKey>, q: &Quad, place: &Quad, reach: f64) -> bool {
        if stands(&s.by_hand) { covers(q, place.centre()) } else { apart(q, place) <= (wide(q) + wide(place)) * reach }
    }

    /// The way through a gate that stands on `q`.
    fn way(&self, q: &Quad) -> [P; 4] {
        let [a, b, c, d] = q.0.map(of);
        let k = (1.0 - self.share) / 2.0;
        let between = |p: P, q: P, k: f64| add(p, sub(q, p), k);
        [between(a, d, k), between(b, c, k), between(b, c, 1.0 - k), between(a, d, 1.0 - k)]
    }

    fn placed(&self, p: &Part, kind: &Kind) -> Result<Placed<PartKey>, CityError> {
        let scale = if p.key.street().is_some() { self.gate_scale(p.need, kind).0 } else { p.scale };
        let xform: Xform = kind.about(p.at, p.rotation, scale)?;
        Ok(Placed { key: p.key, kind: kind.id, base: kind.base, xform, quad: Quad::placed(kind.base, &xform, self.limits)? })
    }

    /// Whether `q` covers the place of a gate other than `key`'s.
    fn over_a_gate(&mut self, key: PartKey, q: &Quad) -> Result<bool, CityError> {
        let near = self.near.near(q.bounds(), 0.0, &mut self.meter)?;
        self.meter.charge(near.len())?;
        Ok(near.iter().filter_map(|&i| self.parts.get(i as usize)).any(|p| p.live && p.key != key && p.key.street().is_some() && p.quad.overlaps(q)))
    }
}

impl Places for Works<'_> {
    type Key = PartKey;
    // A wall runs on where an orphan stands: it is not told of other buildings either.
    const OFF_ORPHANS: bool = false;

    fn places(&self) -> Vec<Place<PartKey>> {
        self.parts.iter().map(|p| Place { key: p.key, quad: p.quad }).collect()
    }

    /// A tower has the place of its key unless the wall was turned round. A gate does while its street
    /// crosses the wall as often as before, or where it still stands at that crossing; one that
    /// will not move, only the latter.
    fn holds(&self, s: &Standing<PartKey>, q: &Quad, _: usize, place: &Place<PartKey>) -> bool {
        match s.key.street() {
            Some(street) => Self::beside(s, q, &place.quad, 0.5) || !stands(&s.by_hand) && self.whole.contains(&street),
            None => s.by_hand.scaled || dot(place.quad.front(), q.front()) > 0.0,
        }
    }

    /// For a gate, its street's crossings however far (one changed by hand: only close by), or any at its place. For a tower, places
    /// up to half the spacing away.
    fn takes(&mut self, s: &Standing<PartKey>, _: &Kind, q: &Quad) -> Result<Vec<(f64, usize)>, CityError> {
        let near = self.near.near(q.bounds(), self.spacing, &mut self.meter)?;
        let mut out = Vec::new();
        if let Some(street) = s.key.street() {
            let from = self.parts.partition_point(|p| p.key < PartKey::Gate { street, ordinal: 0 });
            let own = self.parts.iter().skip(from).take_while(|p| p.key.street() == Some(street)).count();
            self.meter.charge(own)?;
            for i in (from..from + own).chain(near.into_iter().map(|i| i as usize)) {
                let Some(p) = self.parts.get(i).filter(|p| p.live && p.key.street().is_some()) else { continue };
                let reach = match (changed(&s.by_hand), p.key.street() == Some(street)) {
                    (false, true) => f64::INFINITY,
                    (true, true) => 1.0,
                    _ => 0.5,
                };
                if Self::beside(s, q, &p.quad, reach) {
                    out.push((apart(q, &p.quad), i));
                }
            }
            return Ok(out);
        }
        for i in near {
            let Some(p) = self.parts.get(i as usize).filter(|p| p.live && p.key.street().is_none()) else { continue };
            let d = apart(q, &p.quad);
            if d <= self.spacing / 2.0 {
                out.push((d, i as usize));
            }
        }
        Ok(out)
    }

    fn in_the_way(&mut self, key: PartKey, q: &Quad) -> Result<bool, CityError> {
        if self.over_a_gate(key, q)? {
            return Ok(true);
        }
        self.meter.charge(self.stretches.len())?;
        let on = |s: &Stretch| {
            let [x, y] = s.local(q.centre());
            y.abs() <= self.half && (-self.half..=s.len + self.half).contains(&x)
        };
        if key.street().is_none() {
            let dry = |s: &&Stretch| s.dry_at(s.local(q.centre())[0].clamp(0.0, s.len));
            return Ok(!self.stretches.iter().filter(|s| on(s)).any(|s| dry(&s)));
        }
        // A gate still stands at its crossing, or it would be an orphan; but is it on land, and wide enough?
        let place = self.parts.binary_search_by_key(&key, |p| p.key).ok().and_then(|i| self.parts.get(i)).filter(|p| p.live || p.wet);
        let way = self.way(q);
        Ok(place.is_some_and(|p| {
            if p.wet {
                return true;
            }
            let under = self.stretches.get(p.stretch).and_then(|s| s.under(&way, self.half));
            under.is_none_or(|[lo, hi]| lo > p.x - p.need / 2.0 + THIN || hi < p.x + p.need / 2.0 - THIN)
        }))
    }

    fn keep_off(&mut self, hands: &[(PartKey, Quad)]) -> Result<(), CityError> {
        let mut near = Near::new(self.side);
        for (i, (_, q)) in hands.iter().enumerate() {
            near.add_quad(i as u32, q, 0.0, &mut self.cells)?;
        }
        (self.hands, self.hands_near) = (hands.to_vec(), near.sealed());
        Ok(())
    }

    fn follows(_: &Quad, _: &Quad) -> bool {
        true
    }

    fn put(&self, i: usize, kind: &Kind) -> Result<Option<Placed<PartKey>>, CityError> {
        self.parts.get(i).map(|p| self.placed(p, kind)).transpose()
    }

    fn own_kind(&mut self, i: usize, kind: &Kind, others: &[(PartKey, Quad)]) -> Result<Option<Placed<PartKey>>, CityError> {
        let Some(p) = self.parts.get(i).filter(|p| p.live).cloned() else { return Ok(None) };
        let now = self.placed(&p, kind)?;
        if p.key.street().is_some() {
            return Ok(Some(now));
        }
        self.meter.charge(others.len() + self.hands.len())?;
        let taken = others.iter().chain(&self.hands).any(|(_, o)| o.overlaps(&now.quad));
        Ok(if taken || self.over_a_gate(p.key, &now.quad)? { None } else { Some(now) })
    }

    /// A gate always; a tower unless something kept by hand stands there.
    fn fresh(&mut self, i: usize) -> Result<Option<Placed<PartKey>>, CityError> {
        let Some(p) = self.parts.get(i).filter(|p| p.live).cloned() else { return Ok(None) };
        let (gate, quad) = (p.key.street().is_some(), p.quad);
        if !gate {
            let near = self.hands_near.near(quad.bounds(), 0.0, &mut self.meter)?;
            self.meter.charge(near.len())?;
            if near.iter().filter_map(|&j| self.hands.get(j as usize)).any(|(_, h)| h.overlaps(&quad)) {
                return Ok(None);
            }
        }
        self.placed(&p, if gate { &self.gate } else { &self.tower }).map(Some)
    }
}
