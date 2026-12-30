//! Which lots get a house, and which: a lot free of everything before it gets the house drawn for
//! it, a lot that is cut gets the largest that still fits inside it, or none.

use std::collections::BTreeMap;
use std::rc::Rc;

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_doc::Xform;
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Ring};

use crate::ground::{Cells, Near, Obstacles, Roads, Segment};
use crate::lots::{CLAIM_MARGIN, Kind, Lot, Plan, Style, scaled};
use crate::plane::{Q, Quad, add, along, close, dot, of, outward, sub};
use crate::quarter::Filling;
use crate::{CityBudget, CityError, House, HouseKey, Meter, Side, StepKey, Town, Way};

/// The houses of every row ([`rows`]), in the order of their keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub houses: Vec<House>,
    /// How many lots the rows have; those without a house are `thinned` or `blocked`.
    pub lots: usize,
    /// Left empty by the density.
    pub thinned: usize,
    /// Left empty because nothing fits beside a street, an obstacle or another lot.
    pub blocked: usize,
    /// The front yards, by their houses' keys: the ground from the street's edge to the house's front, as wide as the
    /// house. No street, obstacle or other house lies in it.
    pub yards: Vec<(HouseKey, Ring)>,
}

/// How far an edit carries from changed ground (the crate's guarantee): the widest street, twice the
/// deepest lot (set-back, stagger, yard and house), the greatest set-back and gap, the widest house and the widest of the narrowest
/// houses that each style has, and how far a house may stand from an end of its lot (the widest less the narrowest, or half the
/// widest, for one whose kind was chosen by hand).
pub fn reach(town: &Town, limits: &Limits, budget: &CityBudget) -> Result<Mu, CityError> {
    Ok(Mu(Plan::new(town, limits, budget)?.reach / Q))
}

/// The style of each run of lots of the town's own rows, by what a [`HouseKey`] of its lots says but the ordinal: the step it is
/// counted from, the way and the side. An index into [`Town::styles`]; a run a quarter fills is not in it.
pub fn row_styles(town: &Town, limits: &Limits, budget: &CityBudget) -> Result<BTreeMap<(StepKey, Way, Side), usize>, CityError> {
    let plan = Plan::new(town, limits, budget)?;
    let mut out = BTreeMap::new();
    for s in &plan.stretches {
        for side in [Side::Left, Side::Right] {
            if let Some(style) = s.rows[side as usize] {
                out.insert((s.a, Way::Ahead, side), style);
                out.insert((s.b, Way::Back, side), style);
            }
        }
    }
    Ok(out)
}

/// The houses of the rows `town` asks for, with nothing yet standing.
pub fn rows(town: &Town, limits: &Limits, budget: &CityBudget) -> Result<Rows, CityError> {
    let mut site = Site::new(town, limits, budget)?;
    let mut out = Rows { lots: site.lots.len(), ..Rows::default() };
    let mut stand = Vec::new();
    for i in 0..site.lots.len() {
        match site.house(i)? {
            Fit::House(h) => {
                stand.push((i, h.quad));
                out.houses.push(h.house(limits)?);
            }
            Fit::Thinned => out.thinned += 1,
            Fit::Blocked => out.blocked += 1,
        }
    }
    out.houses.sort_by_key(|h| h.key);
    out.yards = site.yards(&stand)?;
    Ok(out)
}

/// A house placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed<K = HouseKey> {
    pub(crate) key: K,
    pub(crate) kind: u32,
    pub(crate) base: GridRect,
    pub(crate) xform: Xform,
    pub(crate) quad: Quad,
}

impl<K: Copy> Placed<K> {
    pub(crate) fn house(&self, limits: &Limits) -> Result<House<K>, CityError> {
        Ok(House { key: self.key, kind: self.kind, xform: self.xform, footprint: self.quad.ring(limits)? })
    }
}

pub(crate) enum Fit {
    House(Placed),
    Thinned,
    Blocked,
}

/// What lies near one lot.
#[derive(Default)]
pub(crate) struct Around {
    segments: Vec<Segment>,
    edges: Vec<[GridPoint; 2]>,
    claims: Vec<Quad>,
    hands: Vec<Quad>,
}

/// More than rounding moves a house of a lot out of it, in quanta.
const SLACK: f64 = 4.0;
/// A yard lies before a house that faces its street within about 2.5° (its cosine).
const STRAIGHT: f64 = 0.999;

impl Around {
    fn len(&self) -> usize {
        self.segments.len() + self.edges.len() + self.claims.len() + self.hands.len()
    }

    /// Only what touches `q` itself: all that can be in the way of a house inside it.
    fn touching(mut self, q: &Quad, set_back: f64) -> Self {
        self.segments.retain(|s| q.off_segment(s.a, s.b) < s.half + set_back + SLACK);
        self.edges.retain(|&[a, b]| q.off_segment(a, b) < SLACK);
        self.claims.retain(|c| q.off_quad(c) < CLAIM_MARGIN + SLACK);
        self.hands.retain(|h| q.off_quad(h) < SLACK);
        self
    }
}

/// A town laid out in lots, with what stands in their way.
pub(crate) struct Site<'a> {
    pub(crate) plan: Plan,
    /// The lot with the better claim to its ground first.
    pub(crate) lots: Vec<Lot>,
    pub(crate) lots_near: Near,
    roads: Roads,
    obstacles: Obstacles,
    pub(crate) hands: Vec<Quad>,
    hands_near: Near,
    /// More that every lot keeps off, whatever houses are kept by hand: back buildings that are.
    pub(crate) others: Vec<Quad>,
    /// What the quarters fill, if there are any.
    pub(crate) filling: Option<Rc<Filling>>,
    pub(crate) cells: Cells,
    pub(crate) meter: Meter,
    pub(crate) limits: &'a Limits,
}

/// Pieces of a lot's front looked at to see where anything could stand.
const LOOKS: usize = 24;
/// Places tried for a smaller house along a lot's front: `0..=SLIDES` from its left to its right.
const SLIDES: usize = 12;

impl<'a> Site<'a> {
    pub(crate) fn new(town: &Town, limits: &'a Limits, budget: &CityBudget) -> Result<Self, CityError> {
        Self::of(Plan::new(town, limits, budget)?, &town.obstacles, limits, budget)
    }

    /// The site of a plan whose rows are all given.
    pub(crate) fn of(mut plan: Plan, obstacles: &[MultiPolygon], limits: &'a Limits, budget: &CityBudget) -> Result<Self, CityError> {
        let (side, mut cells, mut meter) = (plan.side(), Cells::new(budget), Meter::new(budget));
        let roads = Roads::new(std::mem::take(&mut plan.segments), side, &mut cells)?;
        let obstacles = Obstacles::new(obstacles, side, budget, &mut cells)?;
        let lots = plan.lots(&roads, limits, budget, &mut meter)?;
        let mut lots_near = Near::new(side);
        for (i, l) in lots.iter().enumerate() {
            lots_near.add_quad(i as u32, &l.deep, CLAIM_MARGIN, &mut cells)?;
        }
        let (lots_near, hands_near) = (lots_near.sealed(), Near::new(side));
        let (hands, others, filling) = (Vec::new(), Vec::new(), None);
        Ok(Self { plan, lots, lots_near, roads, obstacles, hands, hands_near, others, filling, cells, meter, limits })
    }

    /// Puts the houses kept by hand in the way of every lot.
    pub(crate) fn stand(&mut self, mut hands: Vec<Quad>) -> Result<(), CityError> {
        hands.extend(&self.others);
        let mut near = Near::new(self.plan.side());
        for (i, q) in hands.iter().enumerate() {
            near.add_quad(i as u32, q, 0.0, &mut self.cells)?;
        }
        (self.hands, self.hands_near) = (hands, near.sealed());
        Ok(())
    }

    /// The lots near `q`, by index.
    pub(crate) fn lots_by(&mut self, q: &Quad, by: f64) -> Result<Vec<u32>, CityError> {
        self.lots_near.near(q.bounds(), by, &mut self.meter)
    }

    /// What may stand in the way of a house on `q`: streets, obstacles, houses kept by hand, and the
    /// lots before `lot`, those of the town's own rows with their yards if `lot` is a quarter's.
    pub(crate) fn around(&mut self, q: &Quad, set_back: f64, lot: usize) -> Result<Around, CityError> {
        let given = self.lots.get(lot).is_some_and(|l| l.given);
        let (r, m) = (q.bounds(), &mut self.meter);
        let quads = |near: Vec<u32>, of: &dyn Fn(usize) -> Option<Quad>, by: f64| -> Vec<Quad> {
            near.into_iter().filter_map(|i| of(i as usize)).filter(|q| close(q.bounds(), r, by)).collect()
        };
        Ok(Around {
            segments: self.roads.near(r, set_back, m)?.into_iter().filter(|s| close(GridRect::new(s.a, s.b), r, s.half + set_back)).collect(),
            edges: self.obstacles.near(r, m)?.into_iter().filter(|&[a, b]| close(GridRect::new(a, b), r, SLACK)).collect(),
            claims: quads(
                if lot == 0 { Vec::new() } else { self.lots_near.near(r, CLAIM_MARGIN, m)? },
                &|i| self.lots.get(i).filter(|_| i < lot).map(|l| if given && !l.given { l.deep } else { l.quad }),
                CLAIM_MARGIN + SLACK,
            ),
            hands: quads(self.hands_near.near(r, 0.0, m)?, &|i| self.hands.get(i).copied(), SLACK),
        })
    }

    /// Whether `q` stands clear of everything in `around`, `set_back` off the streets.
    pub(crate) fn clear(&mut self, q: &Quad, set_back: f64, around: &Around) -> Result<bool, CityError> {
        self.meter.charge(around.len())?;
        if around.segments.iter().any(|s| q.off_segment(s.a, s.b) < s.half + set_back)
            || around.edges.iter().any(|&[a, b]| q.crossed_by(a, b))
            || around.claims.iter().any(|c| q.off_quad(c) < CLAIM_MARGIN)
            || around.hands.iter().any(|h| q.overlaps(h))
        {
            return Ok(false);
        }
        // No edge passes through it, so it is all inside an obstacle or all outside.
        let [x, y] = q.centre();
        Ok(!self.obstacles.holds(GridPoint::new(x as i64, y as i64), &mut self.meter)?)
    }

    /// The house of lot `i`: none on a quarter's row where the ground is not the quarters' to fill.
    pub(crate) fn house(&mut self, i: usize) -> Result<Fit, CityError> {
        let fit = self.row_house(i)?;
        let Some(f) = &self.filling else { return Ok(fit) };
        match fit {
            Fit::House(p) if !f.fills(&p, &mut self.meter)? => Ok(Fit::Blocked),
            fit => Ok(fit),
        }
    }

    /// The house a row has on lot `i`.
    fn row_house(&mut self, i: usize) -> Result<Fit, CityError> {
        let Some(lot) = self.lots.get(i) else { return Ok(Fit::Blocked) };
        let Some(style) = self.plan.styles.get(lot.style) else { return Ok(Fit::Blocked) };
        if !style.built(lot.key) {
            return Ok(Fit::Thinned);
        }
        let Some(&kind) = style.kinds.get(lot.kind) else { return Ok(Fit::Blocked) };
        let (key, quad, set_back, front, rotation, scale) = (lot.key, lot.quad, style.set_back, lot.front, lot.rotation, lot.scale);
        let around = self.around(&quad, set_back, i)?;
        if !self.clear(&quad, set_back, &around)? {
            return self.smaller(i, &around.touching(&quad, set_back));
        }
        let xform = kind.at(add(front, outward(along(rotation)), self.yard(i)?), rotation, scale)?;
        Ok(Fit::House(Placed { key, kind: kind.id, base: kind.base, xform, quad: Quad::placed(kind.base, &xform, self.limits)? }))
    }

    /// How deep a yard the house of lot `i` gets: what it wants, or less, or 0, as there is room behind the lot. The ground
    /// it takes there is no other lot's, nor what a lot before this one wants for its own yard, whether or not it gets it.
    pub(crate) fn yard(&mut self, i: usize) -> Result<f64, CityError> {
        let Some((lot, style)) = self.lots.get(i).zip(self.styles_of(i)) else { return Ok(0.0) };
        let Some(&kind) = style.kinds.get(lot.kind).filter(|_| lot.yard > 0.0) else { return Ok(0.0) };
        let (front, rotation, scale, yards, own, deep, set_back, given) =
            (lot.front, lot.rotation, lot.scale, style.yards(lot.yard), lot.quad, lot.deep, style.set_back, lot.given);
        let mut around = self.around(&deep, set_back, 0)?;
        for j in self.lots_near.near(deep.bounds(), CLAIM_MARGIN, &mut self.meter)? {
            let Some(l) = self.lots.get(j as usize).filter(|l| j as usize != i && (given || !l.given)) else { continue };
            around.claims.push(if (j as usize) < i { l.deep } else { l.quad });
        }
        for yard in yards {
            let xform = kind.at(add(front, outward(along(rotation)), yard), rotation, scale)?;
            let behind = own.behind(&Quad::placed(kind.base, &xform, self.limits)?);
            if self.clear(&behind, set_back, &around)? {
                return Ok(yard);
            }
        }
        Ok(0.0)
    }

    /// Whether a house of lot `i` covers ground of another lot on `q`, behind a yard, that it would not on `front`.
    pub(crate) fn backs_onto(&mut self, i: usize, q: &Quad, front: &Quad) -> Result<bool, CityError> {
        let near = self.lots_by(q, CLAIM_MARGIN)?;
        let given = self.lots.get(i).is_some_and(|l| l.given);
        let others = near.into_iter().filter(|&j| j as usize != i).filter_map(|j| self.lots.get(j as usize)).filter(|l| given || !l.given);
        let on = |l: &Lot, q: &Quad| l.quad.off_quad(q) < CLAIM_MARGIN;
        Ok(others.into_iter().any(|l| on(l, q) && !on(l, front)))
    }

    /// The front yards of the houses that stand, each on `(lot, ground)`: the ground from the street's edge to the house's
    /// front, or from the row's line where something lies nearer the street. None for a house about as far forward as its
    /// row, or farther back than any yard of its style, or askew, or with something else before it.
    pub(crate) fn yards(&mut self, houses: &[(usize, Quad)]) -> Result<Vec<(HouseKey, Ring)>, CityError> {
        let mut near = Near::new(self.plan.side());
        for (n, (_, q)) in houses.iter().enumerate() {
            near.add_quad(n as u32, q, 0.0, &mut self.cells)?;
        }
        let (near, mut out) = (near.sealed(), Vec::new());
        for (n, (i, q)) in houses.iter().enumerate() {
            let Some((lot, style)) = self.lots.get(*i).zip(self.styles_of(*i)) else { continue };
            let (key, u, before) = (lot.key, along(lot.rotation), lot.off);
            let off = dot(sub(of(q.0[0]), lot.front), outward(u));
            let yards = (style.yard[0] / 2.0).max(SLACK)..=style.deepest_yard() + SLACK;
            if style.deepest_yard() <= 0.0 || !yards.contains(&off) || dot(q.front(), u) < STRAIGHT {
                continue;
            }
            for deep in [off + (before - SLACK).max(0.0), off] {
                let edge = |p: GridPoint| {
                    let p = add(of(p), outward(u), -deep);
                    Some(GridPoint::new(to_grid(p[0])?, to_grid(p[1])?))
                };
                let (Some(left), Some(right)) = (edge(q.0[0]), edge(q.0[3])) else { break };
                let strip = Quad([left, q.0[0], q.0[3], right]);
                let mut around = self.around(&strip, 0.0, 0)?;
                // The house itself may be one of those kept by hand.
                around.hands.retain(|h| h != q);
                let others = near.near(strip.bounds(), 0.0, &mut self.meter)?.into_iter().filter(|&m| m as usize != n);
                around.hands.extend(others.filter_map(|m| houses.get(m as usize)).map(|h| h.1));
                if self.clear(&strip, 0.0, &around)? {
                    out.push((key, strip.ring(self.limits)?));
                    break;
                }
            }
        }
        out.sort_by_key(|y| y.0);
        Ok(out)
    }

    fn styles_of(&self, lot: usize) -> Option<&Style> {
        self.plan.styles.get(self.lots.get(lot)?.style)
    }

    /// The largest house that fits inside lot `i`, its front on the lot's and against what is in the way.
    fn smaller(&mut self, i: usize, around: &Around) -> Result<Fit, CityError> {
        let (Some(lot), Some(style)) = (self.lots.get(i), self.styles_of(i)) else { return Ok(Fit::Blocked) };
        let (key, front, rotation, width, set_back, u) = (lot.key, lot.front, lot.rotation, lot.width, style.set_back, along(lot.rotation));
        let frame = [add(front, u, -width / 2.0), u, outward(u)];
        let mut sizes = Vec::with_capacity(style.kinds.len() * 2);
        for &k in &style.kinds {
            for scale in [lot.scale, style.least()] {
                let (w, d) = (k.width * scaled(scale), k.depth * scaled(scale));
                if w <= width && d <= lot.depth {
                    sizes.push((w * d, w, scale, k));
                }
            }
        }
        sizes.sort_by(|a, b| b.0.total_cmp(&a.0));
        // First a box as narrow and as shallow as any of them, along the whole front: a house is
        // blocked where a box inside it is, which spares most of the trying.
        let least = |of: fn(&Kind) -> f64| sizes.iter().map(|s| of(&s.3) * scaled(s.2)).fold(f64::INFINITY, f64::min);
        let (w0, d0) = (least(|k| k.width), least(|k| k.depth));
        let look = |k: usize| (width - w0) * (k as f64 / LOOKS as f64);
        let mut open = [false; LOOKS + 1];
        for (k, open) in open.iter_mut().enumerate().filter(|_| !sizes.is_empty()) {
            let boxed = Quad::boxed(frame, [look(k), look(k) + w0], d0, self.limits)?;
            *open = self.clear(&boxed, set_back, around)?;
        }
        for (_, w, scale, kind) in sizes {
            if !open.contains(&true) {
                break;
            }
            let mut free = [None; SLIDES + 1];
            for (j, slot) in free.iter_mut().enumerate() {
                let left = (width - w) * (j as f64 / SLIDES as f64);
                if (0..=LOOKS).any(|k| !open[k] && look(k) >= left + SLACK && look(k) + w0 <= left + w - SLACK) {
                    continue;
                }
                let xform = kind.at(add(front, u, left + (w - width) / 2.0), rotation, scale)?;
                let quad = Quad::placed(kind.base, &xform, self.limits)?;
                if self.clear(&quad, set_back, around)? {
                    *slot = Some(Placed { key, kind: kind.id, base: kind.base, xform, quad });
                }
            }
            // Against what cut the lot, so a row runs up to its corner; in the middle when only the
            // lot's back was cut.
            let taken = |j: Option<usize>| j.is_some_and(|j| matches!(free.get(j), Some(None)));
            let against = (0..=SLIDES).find(|&j| free[j].is_some() && (taken(j.checked_sub(1)) || taken(Some(j + 1))));
            if let Some(h) = free[against.unwrap_or(SLIDES / 2)] {
                return Ok(Fit::House(h));
            }
        }
        Ok(Fit::Blocked)
    }

    /// Whether a house stands in a street or an obstacle.
    pub(crate) fn blocked(&mut self, q: &Quad) -> Result<bool, CityError> {
        let around = Around { claims: Vec::new(), hands: Vec::new(), ..self.around(q, 0.0, 0)? };
        Ok(!self.clear(q, 0.0, &around)?)
    }
}
