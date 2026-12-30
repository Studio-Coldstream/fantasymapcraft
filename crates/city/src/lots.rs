//! The town checked and cut into stretches, and the lots along each of their sides: a pure function
//! of the stretch, its style and the corners at its two ends (see the crate documentation).

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{SlotKey, Xform};
use fantasymapcraft_geom::{GeomError, GridPoint, GridRect};

use crate::error::within;
use crate::ground::{Roads, Segment};
use crate::hash::{Stream, below, unit};
use crate::plane::{P, Path, Q, Quad, add, along, dot, of, outward, rotation_of, to_segment};
use crate::{
    CityBudget, CityError, HouseKey, HouseKind, Line, MAX_KINDS, MAX_LENGTH_MU, MAX_LOTS, MAX_POINTS, MAX_WEIGHT, MIN_HOUSE_MU, Meter, RowStyle, SIZE_VARY,
    Side, Step, StepKey, Street, Town, Way, at_most,
};

/// Fronts, and the sides of corner houses, stand this many quanta farther from the street than asked,
/// so corners rounded to the grid stay off it.
const FRONT_MARGIN: f64 = 2.0;
/// What a lot claims around itself, in quanta: more than rounding moves a house inside it.
pub(crate) const CLAIM_MARGIN: f64 = 3.0;
/// The least gap between lots of a run, in quanta: wider than the claim and both houses' rounding.
pub(crate) const MIN_GAP: f64 = 6.0;

/// A kind of house, with its size at scale 1 in quanta.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kind {
    pub(crate) id: u32,
    pub(crate) base: GridRect,
    pub(crate) weight: u64,
    pub(crate) width: f64,
    pub(crate) depth: f64,
}

/// A style checked, its lengths in quanta.
pub(crate) struct Style {
    pub(crate) kinds: Vec<Kind>,
    weights: u64,
    pub(crate) set_back: f64,
    stagger: f64,
    yard_share: f64,
    pub(crate) yard: [f64; 2],
    gap: [f64; 2],
    pub(crate) density: f64,
    variety: f64,
    pub(crate) seed: Seed,
    /// The kinds, widest first.
    by_width: Vec<usize>,
}

pub(crate) fn scaled(scale: u32) -> f64 {
    f64::from(scale) / f64::from(SCALE_ONE)
}

impl Kind {
    pub(crate) fn new(k: &HouseKind) -> Result<Kind, CityError> {
        let (lo, hi) = (k.footprint.min(), k.footprint.max());
        // The anchor lies on or near the drawing, so a house stays near its lot.
        for (name, v) in [("footprint", lo.x), ("footprint", lo.y), ("footprint", hi.x), ("footprint", hi.y)] {
            within(name, v as f64 / Q, -MAX_LENGTH_MU, MAX_LENGTH_MU)?;
        }
        let size = |a: i64, b: i64| within("house size", (b - a) as f64 / Q, MIN_HOUSE_MU, MAX_LENGTH_MU);
        let (width, depth) = (size(lo.x, hi.x)?, size(lo.y, hi.y)?);
        within("weight", f64::from(k.weight), 1.0, f64::from(MAX_WEIGHT))?;
        Ok(Kind { id: k.id, base: k.footprint, weight: u64::from(k.weight), width: width * Q, depth: depth * Q })
    }

    /// The transform that stands this kind with the middle of its front at `front`.
    pub(crate) fn at(&self, front: P, rotation: u16, scale: u32) -> Result<Xform, GeomError> {
        self.set(self.base.max().y as f64, front, rotation, scale)
    }

    /// The transform that stands the middle of this kind at `at`.
    pub(crate) fn about(&self, at: P, rotation: u16, scale: u32) -> Result<Xform, GeomError> {
        self.set((self.base.min().y + self.base.max().y) as f64 / 2.0, at, rotation, scale)
    }

    /// Stands the point halfway along the drawing and at its height `y` at `front`.
    fn set(&self, y: f64, front: P, rotation: u16, scale: u32) -> Result<Xform, GeomError> {
        let (u, k) = (along(rotation), scaled(scale));
        let (cx, cy) = ((self.base.min().x + self.base.max().x) as f64 / 2.0 * k, y * k);
        let p = [front[0] - (u[0] * cx - u[1] * cy), front[1] - (u[1] * cx + u[0] * cy)];
        match (to_grid(p[0]), to_grid(p[1])) {
            (Some(x), Some(y)) => Ok(Xform { x, y, rotation, scale, flip: false }),
            _ => Err(GeomError::NotOnGrid),
        }
    }
}

impl Style {
    fn new(s: &RowStyle) -> Result<Style, CityError> {
        if s.kinds.is_empty() || s.kinds.len() > MAX_KINDS {
            return Err(CityError::Kinds { got: s.kinds.len(), max: MAX_KINDS });
        }
        let length = |name, v: Mu, least: f64| within(name, v.0, least, MAX_LENGTH_MU);
        let kinds = s.kinds.iter().map(Kind::new).collect::<Result<Vec<_>, _>>()?;
        let mut by_width: Vec<usize> = (0..kinds.len()).collect();
        by_width.sort_by(|&a, &b| kinds[b].width.total_cmp(&kinds[a].width).then(a.cmp(&b)));
        let least = length("least gap", s.gap[0], 0.0)?;
        let shallow = length("least yard", s.yards.depth[0], 0.0)?;
        Ok(Style {
            weights: kinds.iter().map(|k| k.weight).sum(),
            set_back: length("set-back", s.set_back, 0.0)? * Q,
            stagger: length("stagger", s.stagger, 0.0)? * Q,
            yard_share: within("share of yards", s.yards.share, 0.0, 1.0)?,
            yard: [shallow * Q, length("deepest yard", s.yards.depth[1], shallow)? * Q],
            gap: [least * Q, length("greatest gap", s.gap[1], least)? * Q],
            density: within("density", s.density, 0.0, 1.0)?,
            variety: within("variety", s.variety, 0.0, 1.0)?,
            seed: s.seed,
            kinds,
            by_width,
        })
    }

    fn drawn(&self, stream: Stream, key: HouseKey) -> usize {
        let mut at = below(self.seed, stream, key, self.weights);
        for (i, k) in self.kinds.iter().enumerate() {
            if at < k.weight {
                return i;
            }
            at -= k.weight;
        }
        0
    }

    fn kind(&self, key: HouseKey) -> usize {
        if unit(self.seed, Stream::Own, key) < self.variety {
            self.drawn(Stream::Kind, key)
        } else {
            self.drawn(Stream::RunKind, HouseKey { way: Way::Ahead, ordinal: 0, ..key })
        }
    }

    pub(crate) fn scale(&self, key: impl Into<SlotKey>) -> u32 {
        let k = 1.0 + self.variety * SIZE_VARY * (2.0 * unit(self.seed, Stream::Scale, key) - 1.0);
        (k * f64::from(SCALE_ONE)) as u32
    }

    /// The smallest size this style draws.
    pub(crate) fn least(&self) -> u32 {
        ((1.0 - self.variety * SIZE_VARY) * f64::from(SCALE_ONE)) as u32
    }

    /// The narrowest house it draws.
    pub(crate) fn narrowest(&self) -> f64 {
        self.by_width.last().and_then(|&k| self.kinds.get(k)).map_or(0.0, |k| k.width) * scaled(self.least())
    }

    fn gap(&self, key: HouseKey) -> f64 {
        let u = unit(self.seed, Stream::Gap, key);
        (self.gap[0] + (self.gap[1] - self.gap[0]) * (u * u * u)).max(MIN_GAP)
    }

    /// How deep a yard the house of `key` wants; 0 for most.
    fn yard(&self, key: HouseKey) -> f64 {
        let deep = self.yard[0] + (self.yard[1] - self.yard[0]) * unit(self.seed, Stream::YardDepth, key);
        if unit(self.seed, Stream::Yard, key) < self.yard_share { deep } else { 0.0 }
    }

    /// The yards to try where one of `wish` is wanted, the deepest first.
    pub(crate) fn yards(&self, wish: f64) -> [f64; 3] {
        if wish > 0.0 { [wish, (wish + self.yard[0]) / 2.0, self.yard[0]] } else { [0.0; 3] }
    }

    pub(crate) fn deepest_yard(&self) -> f64 {
        if self.yard_share > 0.0 { self.yard[1] } else { 0.0 }
    }

    pub(crate) fn built(&self, key: HouseKey) -> bool {
        unit(self.seed, Stream::Density, key) < self.density
    }

    /// How far behind the street's edge the middles of its houses may lie, the least and the most.
    pub(crate) fn middles(&self) -> [f64; 2] {
        let least = self.kinds.iter().fold(f64::INFINITY, |m, k| m.min(k.depth)) * scaled(self.least());
        let most = self.kinds.iter().fold(0.0, |m: f64, k| m.max(k.depth)) * (1.0 + SIZE_VARY);
        [self.set_back + least / 2.0, self.set_back + self.stagger + self.deepest_yard() + most / 2.0]
    }

    /// The farthest a lot of this style reaches from its street's edge.
    fn depth(&self) -> f64 {
        self.set_back + self.stagger + self.deepest_yard() + self.kinds.iter().fold(0.0, |m: f64, k| m.max(k.depth)) * (1.0 + SIZE_VARY)
    }

    pub(crate) fn width(&self) -> f64 {
        self.kinds.iter().fold(0.0, |m: f64, k| m.max(k.width)) * (1.0 + SIZE_VARY)
    }
}

/// The styles of a stretch's left and right rows.
pub(crate) type Sides = [Option<usize>; 2];

/// A street between two neighbouring steps.
pub(crate) struct Stretch {
    pub(crate) a: StepKey,
    pub(crate) b: StepKey,
    /// `None` where both steps stand on one point.
    pub(crate) path: Option<Path>,
    ends: [GridPoint; 2],
    pub(crate) half: f64,
    pub(crate) rows: Sides,
    /// Which of the rows are quarters'.
    pub(crate) given: [bool; 2],
}

/// Refuses more line points than the budget allows.
pub(crate) fn points(streets: &[Street], budget: &CityBudget) -> Result<(), CityError> {
    let of = |s: &Street| match &s.line {
        Line::Straight => s.steps.len() as u64,
        Line::Curved(spans) => spans.iter().map(|p| p.len() as u64).sum(),
    };
    at_most("street points", streets.iter().map(of).sum(), budget.max_points, MAX_POINTS)
}

impl Street {
    /// How many stretches it has, its steps and width checked.
    pub(crate) fn stretches(&self) -> Result<usize, CityError> {
        within("street width", self.width.0, 0.0, MAX_LENGTH_MU)?;
        self.steps.len().checked_sub(1).filter(|&n| n > 0).ok_or(CityError::TooFewSteps { street: self.id })
    }

    /// The line of each stretch, checked to run from its step to the next inside the map.
    pub(crate) fn spans(&self, limits: &Limits) -> Result<Vec<Vec<GridPoint>>, CityError> {
        let spans = match &self.line {
            Line::Straight => self.steps.windows(2).map(|w| vec![w[0].at, w[1].at]).collect(),
            Line::Curved(spans) => spans.clone(),
        };
        let ends = |(w, line): (&[Step], &Vec<GridPoint>)| line.first() == Some(&w[0].at) && line.last() == Some(&w[1].at);
        if spans.len() + 1 != self.steps.len() || !self.steps.windows(2).zip(&spans).all(ends) {
            return Err(CityError::Spans { street: self.id });
        }
        spans.iter().flatten().try_for_each(|p| p.check(limits))?;
        Ok(spans)
    }
}

/// The town checked, cut into stretches in the order of their keys.
pub(crate) struct Plan {
    pub(crate) stretches: Vec<Stretch>,
    pub(crate) styles: Vec<Style>,
    pub(crate) segments: Vec<Segment>,
    /// In quanta; see [`crate::reach`].
    pub(crate) reach: f64,
    /// The widest lot.
    pub(crate) widest: f64,
    /// The farthest that a house may stand from an end of its lot: the narrowest at the other, or one chosen by hand in the middle.
    pub(crate) aside: f64,
}

impl Plan {
    pub(crate) fn new(town: &Town, limits: &Limits, budget: &CityBudget) -> Result<Plan, CityError> {
        points(&town.streets, budget)?;
        let styles = town.styles.iter().map(Style::new).collect::<Result<Vec<_>, _>>()?;

        // Each street's rows, by the index of the stretch along it.
        let mut streets: BTreeMap<ObjectId, (&Street, Vec<Sides>)> = BTreeMap::new();
        let mut places: BTreeMap<ObjectId, BTreeMap<StepKey, usize>> = BTreeMap::new();
        for s in &town.streets {
            let n = s.stretches()?;
            if streets.insert(s.id, (s, vec![[None; 2]; n])).is_some() {
                return Err(CityError::StreetTwice { street: s.id });
            }
        }
        for r in &town.rows {
            let bad = CityError::Row { street: r.street };
            let Some((s, rows)) = streets.get_mut(&r.street).filter(|_| r.style < styles.len()) else { return Err(bad) };
            let n = rows.len();
            let (from, count) = match r.between {
                None => (0, n),
                Some((a, b)) => {
                    let at = places.entry(s.id).or_insert_with(|| s.steps.iter().zip(0..).take(n).map(|(s, i)| (s.key, i)).collect());
                    let closed = s.closed();
                    let step = |k: StepKey| at.get(&k).copied().or_else(|| s.steps.last().filter(|l| !closed && l.key == k).map(|_| n));
                    match (step(a), step(b)) {
                        // Round a closed street: from the first ahead to the second.
                        (Some(a), Some(b)) if a != b && closed => (a, (b + n - a) % n),
                        (Some(a), Some(b)) if a != b => (a.min(b), a.abs_diff(b)),
                        _ => return Err(bad),
                    }
                }
            };
            for i in from..from + count {
                let Some(row) = rows.get_mut(i % n) else { return Err(bad) };
                if row[r.side as usize].replace(r.style).is_some() {
                    return Err(CityError::RowTwice { street: r.street });
                }
            }
        }

        let mut stretches: Vec<(Stretch, Vec<GridPoint>)> = Vec::new();
        for (s, rows) in streets.values() {
            for ((w, line), &rows) in s.steps.windows(2).zip(s.spans(limits)?).zip(rows) {
                let ends = [w[0].at, w[1].at];
                stretches.push((Stretch { a: w[0].key, b: w[1].key, path: Path::new(&line), ends, half: s.width.0 * Q / 2.0, rows, given: [false; 2] }, line));
            }
        }
        stretches.sort_by_key(|(s, _)| s.a);
        let mut back = BTreeSet::new();
        for (i, (s, _)) in stretches.iter().enumerate() {
            let twice = i.checked_sub(1).and_then(|j| stretches.get(j)).filter(|(p, _)| p.a == s.a).map(|_| s.a);
            if let Some(step) = twice.or((!back.insert(s.b)).then_some(s.b)) {
                return Err(CityError::StepTwice { step });
            }
        }

        let widest = |f: fn(&Style) -> f64| styles.iter().map(f).fold(0.0, f64::max);
        let width = widest(Style::width);
        let aside = (width - styles.iter().map(Style::narrowest).fold(width, f64::min)).max(width / 2.0);
        let half = stretches.iter().map(|(s, _)| s.half).fold(0.0, f64::max);
        let segments = stretches
            .iter()
            .enumerate()
            .flat_map(|(i, (s, line))| line.windows(2).map(move |w| Segment { a: w[0], b: w[1], half: s.half, stretch: i as u32 }))
            .collect();
        Ok(Plan {
            // A street that comes to cross another takes the lots beside it away, up to one that ends the narrowest house's width past
            // it, and the next moves. That one may want ground of a lot that only its far end touches, from which the house of that one
            // moves to the lot's other end.
            reach: 2.0 * half + 2.0 * widest(Style::depth) + widest(|s| s.set_back) + widest(|s| s.gap[1]) + widest(Style::narrowest) + width + aside,
            widest: width,
            aside,
            stretches: stretches.into_iter().map(|(s, _)| s).collect(),
            styles,
            segments,
        })
    }

    /// The plan of the stretches that come into `w` (by their lines at their width), and their segments: what is laid there is
    /// what the whole plan lays, as a lot reads its own stretch and the streets about it ([`crate::fill_near`]).
    pub(crate) fn within(mut self, w: GridRect) -> Plan {
        let mut bounds: Vec<Option<GridRect>> = vec![None; self.stretches.len()];
        for s in &self.segments {
            if let Some(b) = bounds.get_mut(s.stretch as usize) {
                *b = Some(b.unwrap_or(GridRect::new(s.a, s.a)).including(s.a).including(s.b));
            }
        }
        let meets = |(s, b): (&Stretch, &Option<GridRect>)| b.is_some_and(|b| crate::ground::grown(b, s.half + 1.0).intersects(&w));
        let keep: Vec<bool> = self.stretches.iter().zip(&bounds).map(meets).collect();
        let mut to = Vec::with_capacity(keep.len());
        let mut n = 0u32;
        for &k in &keep {
            to.push(k.then_some(n));
            n += u32::from(k);
        }
        let mut i = 0;
        self.stretches.retain(|_| {
            i += 1;
            keep.get(i - 1).copied().unwrap_or(false)
        });
        self.segments = self.segments.into_iter().filter_map(|s| Some(Segment { stretch: to.get(s.stretch as usize).copied().flatten()?, ..s })).collect();
        self
    }

    /// The side of the index cells: a power of two, so a shape of the town's scale touches a few.
    pub(crate) fn side(&self) -> i64 {
        (self.reach / 2.0).max(Q) as i64
    }

    /// Lots to expect at most, but for tight bends.
    fn expected(&self) -> f64 {
        let mut expected = 0.0;
        for s in &self.stretches {
            let len = s.path.as_ref().map_or(0.0, Path::len);
            for style in s.rows.iter().flatten().filter_map(|&r| self.styles.get(r)) {
                let least = style.kinds.iter().fold(f64::INFINITY, |m, k| m.min(k.width)) * (1.0 - SIZE_VARY);
                expected += (len / least).ceil();
            }
        }
        expected
    }

    /// Every lot of every row, the one with the better claim to its ground first.
    pub(crate) fn lots(&self, roads: &Roads, limits: &Limits, budget: &CityBudget, meter: &mut Meter) -> Result<Vec<Lot>, CityError> {
        at_most("houses", self.expected() as u64, budget.max_lots, MAX_LOTS)?;
        let mut out = Vec::new();
        for (i, s) in self.stretches.iter().enumerate() {
            let Some(path) = &s.path else { continue };
            for side in [Side::Left, Side::Right] {
                let Some((index, style)) = s.rows[side as usize].and_then(|r| Some((r, self.styles.get(r)?))) else { continue };
                let run = Run { stretch: s, path, side, index, style, limits, most: budget.max_lots };
                let start = [run.corner(self, i, Way::Ahead, roads, meter)?, run.corner(self, i, Way::Back, roads, meter)?];
                run.lay(start, &mut out, meter)?;
            }
        }
        out.sort_by(|a: &Lot, b| a.given.cmp(&b.given).then(b.half.total_cmp(&a.half)).then(a.key.cmp(&b.key)));
        Ok(out)
    }
}

/// A lot: the ground one house may use.
pub(crate) struct Lot {
    pub(crate) key: HouseKey,
    /// Into [`Plan::styles`].
    pub(crate) style: usize,
    pub(crate) kind: usize,
    pub(crate) scale: u32,
    /// The middle of the front, in quanta.
    pub(crate) front: P,
    pub(crate) rotation: u16,
    pub(crate) width: f64,
    pub(crate) depth: f64,
    pub(crate) quad: Quad,
    /// The yard its house wants, and the ground with it: `quad` and what lies behind it.
    pub(crate) yard: f64,
    pub(crate) deep: Quad,
    /// From the street's edge to the front.
    pub(crate) off: f64,
    pub(crate) half: f64,
    /// Whether its row is a quarter's: such a lot comes after all of the town's own rows, which know nothing of it.
    pub(crate) given: bool,
}

/// One side of a stretch.
struct Run<'a> {
    stretch: &'a Stretch,
    path: &'a Path,
    side: Side,
    index: usize,
    style: &'a Style,
    limits: &'a Limits,
    /// The most lots the call may lay.
    most: u64,
}

/// How far along the curve a lot may be sought past the one before it, in steps.
const ROUNDS: u32 = 12;

impl Run<'_> {
    /// From the street's line to the fronts.
    fn front(&self) -> f64 {
        self.stretch.half + self.style.set_back
    }

    /// The direction along a front on the side of the street that runs along `u`.
    fn facing(&self, u: P) -> P {
        if self.side == Side::Left { u } else { [-u[0], -u[1]] }
    }

    /// Where the ground of the `way` run begins, from its step: past the street that crosses there (or
    /// past this street's own turn, where it is sharp), else at the step. It takes only the widths of
    /// those streets, not their directions, so a street that turns about the step moves nothing.
    fn corner(&self, plan: &Plan, me: usize, way: Way, roads: &Roads, meter: &mut Meter) -> Result<f64, CityError> {
        let len = self.path.len();
        let (end, key, u) = match way {
            Way::Ahead => (self.stretch.ends[0], self.stretch.a, self.path.chord(0.0, len.min(self.front()))),
            Way::Back => (self.stretch.ends[1], self.stretch.b, self.path.chord((len - self.front()).max(0.0), len)),
        };
        let p = add(of(end), outward(self.facing(u)), self.front());
        let (Some(x), Some(y)) = (to_grid(p[0]), to_grid(p[1])) else { return Ok(0.0) };
        let mut start = 0.0f64;
        for (s, d) in roads.around(GridPoint::new(x, y), self.style.set_back, meter)? {
            let Some(other) = plan.stretches.get(s.stretch as usize).filter(|_| s.stretch as usize != me) else { continue };
            let theirs = s.half + self.style.set_back;
            let near = if other.a == key || other.b == key { 0.6 } else { 0.9 } * theirs.min(self.front());
            if d < near {
                start = start.max(theirs + FRONT_MARGIN);
            }
        }
        Ok(start)
    }

    /// Both runs, laid as if no street crossed at either end, then cut there: what crosses a street, and
    /// how wide it is, changes the lots at the corner and no others.
    fn lay(&self, start: [f64; 2], out: &mut Vec<Lot>, meter: &mut Meter) -> Result<(), CityError> {
        let len = self.path.len();
        // Ahead as far as the middle; back until the two runs meet.
        let ahead = self.run(Way::Ahead, len / 2.0, None, out.len(), meter)?;
        let (end, last) = ahead.last().map_or((0.0, None), |(mid, l)| (mid + l.width / 2.0, Some(l.quad)));
        let back = self.run(Way::Back, len - end, last, out.len() + ahead.len(), meter)?;
        let met = back.last().map(|(_, l)| l.quad);
        self.cut(Way::Ahead, start[0], ahead, met, out, meter)?;
        self.cut(Way::Back, start[1], back, last, out, meter)
    }

    /// Takes away the lots that begin before `start`, and gives the ground from there to the end of the
    /// first one left to the widest kind that fits it. `met` is the last lot of the other run.
    fn cut(&self, way: Way, start: f64, mut run: Vec<(f64, Lot)>, met: Option<Quad>, out: &mut Vec<Lot>, meter: &mut Meter) -> Result<(), CityError> {
        let end = |(mid, l): &(f64, Lot)| mid + l.width / 2.0;
        if start > 0.0 {
            let gone = run.iter().take_while(|l| end(l) < start + self.style.narrowest()).count();
            run.drain(..gone);
            if let Some(to) = run.first().map(end) {
                let next = run.get(1).map(|l| l.1.quad).or(met);
                let mut corner = None;
                'kinds: for &k in &self.style.by_width {
                    let key = HouseKey { ordinal: gone as u32, ..self.first(way) };
                    for scale in [self.style.scale(key), self.style.least()] {
                        let width = self.style.kinds.get(k).map_or(0.0, |k| k.width) * scaled(scale);
                        if start + width > to {
                            continue;
                        }
                        corner = self.lot(key, k, scale, start, None, meter)?.filter(|(_, l)| next.is_none_or(|q| q.off_quad(&l.quad) >= MIN_GAP));
                        if corner.is_some() {
                            break 'kinds;
                        }
                    }
                }
                run.splice(..1, corner);
            }
        }
        out.extend(run.into_iter().map(|l| l.1));
        Ok(())
    }

    fn first(&self, way: Way) -> HouseKey {
        HouseKey { step: if way == Way::Ahead { self.stretch.a } else { self.stretch.b }, way, side: self.side, ordinal: 0 }
    }

    /// Lots from the step until `stop` (an arc length from it) or the lot `met`, each with its middle's
    /// arc length; where the last one drawn is too wide, a narrower kind closes the row. `before` lots
    /// are laid already.
    fn run(&self, way: Way, stop: f64, met: Option<Quad>, before: usize, meter: &mut Meter) -> Result<Vec<(f64, Lot)>, CityError> {
        let mut out: Vec<(f64, Lot)> = Vec::new();
        for ordinal in 0.. {
            let key = HouseKey { ordinal, ..self.first(way) };
            let last = out.last().map(|(mid, l)| (*mid, l.width, l.quad));
            let (drawn, scale) = (self.style.kind(key), self.style.scale(key));
            let fits = |(mid, l): &(f64, Lot)| mid + l.width / 2.0 <= stop && met.is_none_or(|m| m.off_quad(&l.quad) >= MIN_GAP);
            let mut lot = self.lot(key, drawn, scale, 0.0, last, meter)?.filter(fits);
            let closing = lot.is_none();
            if closing {
                // The run ahead leaves the rest of the stretch to the run that comes to meet it.
                if way == Way::Ahead {
                    break;
                }
                let width = self.style.kinds.get(drawn).map_or(0.0, |k| k.width);
                for &k in self.style.by_width.iter().filter(|&&k| self.style.kinds.get(k).is_some_and(|k| k.width < width)) {
                    lot = self.lot(key, k, scale, 0.0, last, meter)?.filter(fits);
                    if lot.is_some() {
                        break;
                    }
                }
            }
            let Some(lot) = lot else { break };
            out.push(lot);
            at_most("houses", (before + out.len()) as u64, self.most, MAX_LOTS)?;
            if closing {
                break;
            }
        }
        Ok(out)
    }

    /// The lot `key` with this kind and size, next after `last` (its middle's arc length from the step,
    /// its width, its ground) or else from `start`, and its own middle. `None` where the curve has no room for it.
    fn lot(
        &self,
        key: HouseKey,
        kind: usize,
        scale: u32,
        start: f64,
        last: Option<(f64, f64, Quad)>,
        meter: &mut Meter,
    ) -> Result<Option<(f64, Lot)>, CityError> {
        let Some(k) = self.style.kinds.get(kind) else { return Ok(None) };
        let (width, depth) = (k.width * scaled(scale), k.depth * scaled(scale));
        let back = unit(self.style.seed, Stream::Stagger, key) * self.style.stagger;
        let make = |mid: f64, meter: &mut Meter| -> Result<Lot, CityError> {
            let s = if key.way == Way::Ahead { mid } else { self.path.len() - mid };
            let (rotation, front) = self.stand(s, width, back, meter)?;
            let quad = Quad::placed(k.base, &k.at(front, rotation, scale)?, self.limits)?;
            // As much of the yard it wants as there is map for.
            let wish = self.style.yard(key);
            let behind = |yard: f64| {
                let x = k.at(add(front, outward(along(rotation)), yard), rotation, scale).ok()?;
                Some((yard, quad.deepened(&Quad::placed(k.base, &x, self.limits).ok()?)))
            };
            let (yard, deep) = self.style.yards(wish).into_iter().find_map(behind).unwrap_or((0.0, quad));
            let off = self.style.set_back + back;
            Ok(Lot {
                key,
                style: self.index,
                kind,
                scale,
                front,
                rotation,
                width,
                depth,
                quad,
                yard,
                deep,
                off,
                half: self.stretch.half,
                given: self.stretch.given[self.side as usize],
            })
        };
        let Some((m0, w0, q0)) = last else {
            let mid = start + width / 2.0;
            return Ok(Some((mid, make(mid, meter)?)));
        };
        let gap = self.style.gap(key);
        let mut mid = m0 + (w0 + width) / 2.0 + gap;
        if self.path.straight() {
            return Ok(Some((mid, make(mid, meter)?)));
        }
        // On a curve the fronts fan out or the backs close in: seek the place whose ground is the gap
        // away, between the farthest too near and the nearest far enough.
        let (mut near, mut far): (f64, Option<(f64, Lot)>) = (m0, None);
        for _ in 0..ROUNDS {
            let lot = make(mid, meter)?;
            let d = q0.off_quad(&lot.quad);
            let off = gap - d;
            if d >= gap - 2.0 {
                far = Some((mid, lot));
                if -off < 4.0 {
                    break;
                }
            } else {
                near = mid;
            }
            let next = if d > 0.0 { mid + off } else { mid + width / 4.0 };
            mid = match &far {
                Some((f, _)) if next <= near || next >= *f => (near + f) / 2.0,
                None if next <= near => near + width / 8.0,
                _ => next,
            };
        }
        Ok(far)
    }

    /// The turn and the middle of the front of a house `width` wide at arc length `s`: parallel to the
    /// street's line from one of its sides to the other, and the set-back from it at the nearest.
    fn stand(&self, s: f64, width: f64, back: f64, meter: &mut Meter) -> Result<(u16, P), CityError> {
        let r = self.front();
        let (lo, hi) = (s - width / 2.0, s + width / 2.0);
        let rotation = rotation_of(self.facing(self.path.chord(lo, hi)));
        let u = along(rotation);
        let n = outward(u);
        let c = self.path.at(s);
        let mut h = r;
        if !self.path.straight() {
            let line = self.path.between(lo - r, hi + r);
            meter.charge(line.len())?;
            for &q in line.iter().chain(&[self.path.at(lo), self.path.at(hi)]) {
                let d = [q[0] - c[0], q[1] - c[1]];
                let beyond = dot(d, u).abs() - width / 2.0;
                if beyond <= 0.0 {
                    h = h.max(dot(d, n) + r);
                } else if beyond < r {
                    h = h.max(dot(d, n) + (r * r - beyond * beyond).sqrt());
                }
            }
            // Between the line's points a round corner can still come a little nearer.
            let end = |x: f64, h: f64| add(add(c, u, x), n, h);
            for _ in 0..2 {
                let (a, b) = (end(-width / 2.0, h), end(width / 2.0, h));
                let d = line.windows(2).fold(f64::INFINITY, |d, w| d.min(to_segment(a, w[0], w[1])).min(to_segment(b, w[0], w[1])));
                h += (r - d).max(0.0).min(r);
            }
        }
        Ok((rotation, add(c, n, h + FRONT_MARGIN + back)))
    }
}
