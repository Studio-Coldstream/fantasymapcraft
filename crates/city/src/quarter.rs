//! Quarters: ground the user draws, filled with houses along the streets of its blocks and with back buildings in the
//! yards behind them, and with trees in what is left ([`crate::trees`]).
//!
//! **What is filled, and why each part is local.**
//! 1. *Rows.* A side of a stretch that has no row of its own and looks onto a quarter's ground gets a row in that
//!    quarter's style. It looks onto a quarter where the middles of houses in that quarter's style could stand on it, at the depths
//!    the style gives them, so the quarter's edge need not touch the street; of several, the one with the greatest share of that ground gives
//!    the style. Of its houses those stand whose middle lies in a quarter and in a block ([`crate::blocks`]), so a quarter may end anywhere along a street or across a block, and none
//!    look out onto open country. Lots of the town's own rows have the better claim to their ground and their yards, whatever the widths of
//!    the streets: they are laid as if there were no quarter.
//! 2. *Back buildings.* Behind every lot, straight back from it and no wider, lie up to [`BACK_RANKS`] places, one behind
//!    the other, each with a yard before it and one behind. Their size, side and yards come from the lot's own numbers. A
//!    back building is built if it and both its yards are free of streets, obstacles, other lots and what was kept by
//!    hand, no building of a better place lies in its yards, and it lies in no yard of one. Better is nearer its house, then
//!    the better lot. A place counts whether or not anything is built on it, so each depends on those that
//!    touch it and no chain runs on. The last yards leave the middle of a block open.
//! 3. *How full* keeps a place's building when the place's own number lies below it: raising it only adds.
//!
//! **The key** ([`BackKey`]) is the lot's and the number behind it: blocks and quarters are not in it, so a block that is
//! split or joined to another keeps what stands along the streets it still has.
//!
//! **The guarantee.** *Changed ground* is what the crate's documentation says, and also the ground that has come to another quarter or
//! to none, or whose quarter's style changed, and every stretch of street that looks onto it; and every house and back building of
//! a kind chosen by hand that the edit moves, or leaves where it is without a place. *A house or back building whose own
//! stretch did not change, which lies farther than [`Filled::reach`] from all changed ground, and whose ground is as enclosed as it
//! was, keeps its key, kind and place bit for bit.* Only an edit that opens a block or closes one changes whether its ground is
//! enclosed, so every edit of a street leaves all blocks it does not bound as they were.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_doc::{PlacementOverrides, SlotKey};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use crate::blocks::enclosed;
use crate::error::within;
use crate::fit::{Placed, Site};
use crate::ground::{Cells, Near, Obstacles};
use crate::hash::{Stream, below, unit};
use crate::lots::{CLAIM_MARGIN, Kind, Plan, scaled};
use crate::plane::{P, Q, Quad, add, along, close, dot, length, outward, sub};
use crate::rederive::{Place, Places, Rederived, SAME_WAY, Standing, across, changed, front, matched, stands};
use crate::trees::{Grove, TreeKey, TreeStyle, grow};
use crate::{CityBudget, CityError, HouseKey, HouseKind, MAX_KINDS, MAX_LENGTH_MU, MAX_LOTS, Meter, SIZE_VARY, Side, StepKey, Town, Way, at_most};

/// The most back buildings behind one lot.
pub const BACK_RANKS: u32 = 2;

/// A part of the town that fills itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Quarter {
    /// Where two quarters lie over each other, the one with the lower id has the ground.
    pub id: ObjectId,
    pub area: MultiPolygon,
    /// Its rows': an index into [`Town::styles`].
    pub style: usize,
    pub backs: BackStyle,
    pub trees: TreeStyle,
}

/// What stands in the yards behind a quarter's houses: workshops, barns, sheds.
#[derive(Clone, Debug, PartialEq)]
pub struct BackStyle {
    /// As a row's, the front towards the street; on each lot one no wider than it. With none there are no back buildings. Nothing is looked
    /// up by a kind's id here: that an id of these and of a row's means the same drawing, or never is the same, is the caller's to see to.
    pub kinds: Vec<HouseKind>,
    /// How deep the yard before a back building is, at the least and at the most; most are near the least (the square of an even
    /// draw), so that many stand close behind their house. The one behind it is the most, unless the lot's second building comes
    /// first.
    pub yard: [Mu; 2],
    /// How full the inside of the blocks is, 0 to 1. Raising it only adds buildings, and past a half a second one behind
    /// some.
    pub full: f64,
}

/// Which back building is which: the lot it stands behind, and its number from there, starting at 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BackKey {
    pub lot: HouseKey,
    pub rank: u32,
}

impl BackKey {
    /// The key as the slot of an instance (`doc`); no [`HouseKey`] has the same one.
    pub fn slot(self) -> SlotKey {
        let SlotKey { cell: [step, run], ordinal } = self.lot.slot();
        SlotKey { cell: [step, run + 4 * (self.rank.min(BACK_RANKS).cast_signed() + 1)], ordinal }
    }

    /// The key a slot stores; `None` for a slot no back building has.
    pub fn from_slot(slot: SlotKey) -> Option<Self> {
        let [step, run] = slot.cell;
        let rank = u32::try_from(run.div_euclid(4)).ok()?.checked_sub(1).filter(|&r| r < BACK_RANKS)?;
        Some(Self { lot: HouseKey::from_slot(SlotKey { cell: [step, run.rem_euclid(4)], ..slot })?, rank })
    }
}

impl From<BackKey> for SlotKey {
    fn from(key: BackKey) -> Self {
        key.slot()
    }
}

/// What [`fill`] gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Filled {
    /// The plan for all houses, of the town's own rows and the quarters'.
    pub houses: Rederived,
    /// The plan for the back buildings. Its `yards` are empty.
    pub backs: Rederived<BackKey>,
    /// The plan for the trees. Its `yards` are empty, and nothing is ever `adopted`.
    pub trees: Rederived<TreeKey>,
    /// Which quarter gave a row to a side of a stretch that has none of its own, by the steps its houses are counted from.
    pub given: BTreeMap<(StepKey, Way, Side), ObjectId>,
    /// Whose ground the places behind a lot are on.
    pub behind: BTreeMap<HouseKey, ObjectId>,
    /// How many houses stand on each quarter's ground once the plan is carried out, on rows of the town's own too, by the quarter's id.
    pub sizes: Vec<(ObjectId, usize)>,
    /// How far an edit carries from changed ground (the module's guarantee).
    pub reach: Mu,
    /// The houses, back buildings and trees that stand and were laid out again, by id: `None` for all of them.
    /// [`crate::fill_near`] leaves the others as they are (in the plans' `keep`), whoever their row's quarter is.
    pub laid_out: Option<BTreeSet<ObjectId>>,
}

/// [`crate::rederive`] for a town with quarters: the plan that brings the houses `standing`, the back buildings `backs` and the trees to it. With
/// none standing it creates them all; applied, it leaves nothing more to do. Houses keep off back buildings
/// and trees kept in their place by hand, back buildings off all houses, and trees off both; orphans are the caller's, as `rederive`'s.
pub fn fill(
    town: &Town,
    quarters: &[Quarter],
    standing: &[Standing],
    backs: &[Standing<BackKey>],
    trees: &[Standing<TreeKey>],
    limits: &Limits,
    budget: &CityBudget,
) -> Result<Filled, CityError> {
    at_most("houses", (standing.len() + backs.len() + trees.len()) as u64, budget.max_lots, MAX_LOTS)?;
    let plan = Plan::new(town, limits, budget)?;
    let holes = enclosed(&plan.segments, &town.obstacles, limits, budget)?;
    fill_with(plan, &town.obstacles, quarters, (standing, backs, trees), holes, limits, budget)
}

/// [`fill`] on a town already cut into stretches (`plan`), whose blocks are `holes`: those of the whole town, when
/// `plan` is a part of it ([`crate::fill_near`]).
pub(crate) fn fill_with(
    mut plan: Plan,
    obstacles: &[MultiPolygon],
    quarters: &[Quarter],
    (standing, backs, trees): (&[Standing], &[Standing<BackKey>], &[Standing<TreeKey>]),
    holes: Vec<Ring>,
    limits: &Limits,
    budget: &CityBudget,
) -> Result<Filled, CityError> {
    let filling = Rc::new(Filling::new(&mut plan, quarters, holes, budget)?);
    // (A back building may be narrower than any house.)
    let reach = plan.reach + plan.widest - plan.aside + filling.deepest() + filling.by_trees(&plan);
    let mut site = Site::of(plan, obstacles, limits, budget)?;
    site.filling = Some(Rc::clone(&filling));
    let mut firm = Vec::new();
    let kept = |p: &PlacementOverrides| stands(p) && !p.tombstone;
    for s in backs.iter().filter(|s| kept(&s.by_hand)) {
        Kind::new(&HouseKind { id: s.kind, footprint: s.footprint, weight: 1 })?;
        firm.push(Quad::placed(s.footprint, &s.xform, limits)?);
    }
    let trunks = trees.iter().filter(|s| kept(&s.by_hand)).map(|s| Quad::placed(s.footprint, &s.xform, limits)).collect::<Result<Vec<_>, _>>()?;
    let mut plan = once(site, &filling, [&firm, &trunks], standing, backs, limits)?;
    // One whose kind was chosen by hand stays where it is too once its place is gone or too small for it; which those are does not
    // depend on the houses, so they are placed once more, off it.
    let stays =
        |s: &&Standing<BackKey>| !s.by_hand.tombstone && !stands(&s.by_hand) && (plan.backs.orphaned.contains(&s.id) || plan.backs.held.contains(&s.id));
    let more = backs.iter().filter(stays).map(|s| Quad::placed(s.footprint, &s.xform, limits)).collect::<Result<Vec<_>, _>>()?;
    if !more.is_empty() {
        firm.extend(more);
        plan = once(plan.site, &filling, [&firm, &trunks], standing, backs, limits)?;
    }
    let [mut built, orphans] = after(&plan.houses, standing, limits)?;
    let sizes = sizes(&filling, &built, &mut plan.site.meter)?;
    built.extend(orphans);
    built.extend(after(&plan.backs, backs, limits)?.into_iter().flatten());
    let trees = grow(&mut plan.site, &filling, built, trees)?;
    let id = |q: usize| filling.quarters.get(q).map(|g| g.id);
    let given = filling.rows.iter().filter_map(|(run, &q)| Some((*run, id(q)?))).collect();
    let behind = plan.behind.into_iter().filter_map(|(lot, q)| Some((lot, id(q)?))).collect();
    Ok(Filled { houses: plan.houses, backs: plan.backs, trees, given, behind, sizes, reach: Mu(reach / Q), laid_out: None })
}

/// Both plans, and what they were worked out on.
struct Once<'a> {
    houses: Rederived,
    backs: Rederived<BackKey>,
    behind: BTreeMap<HouseKey, usize>,
    site: Site<'a>,
}

/// The houses, off the back buildings `firm` and the trees `trunks`, and then the back buildings, off the houses and the trees.
fn once<'a>(
    mut site: Site<'a>,
    filling: &Rc<Filling>,
    [firm, trunks]: [&[Quad]; 2],
    standing: &[Standing],
    backs: &[Standing<BackKey>],
    limits: &'a Limits,
) -> Result<Once<'a>, CityError> {
    site.others = [firm, trunks].concat();
    let houses = matched(&mut site, standing, limits)?;
    let mut yards = Yards::new(site, Rc::clone(filling), trunks)?;
    let backs = matched(&mut yards, backs, limits)?;
    let behind = yards.spots.iter().map(|s| (s.key.lot, s.quarter)).collect();
    Ok(Once { houses, backs, behind, site: yards.site })
}

/// The ground of everything that stands once a plan is carried out, and of its orphans, which stay as ordinary buildings.
fn after<K: Copy>(plan: &Rederived<K>, standing: &[Standing<K>], limits: &Limits) -> Result<[Vec<Quad>; 2], CityError> {
    // A deleted one stands nowhere, though its key moved with its lot.
    let deleted: BTreeSet<ObjectId> = standing.iter().filter(|s| s.by_hand.tombstone).map(|s| s.id).collect();
    let placed = plan.create.iter().chain(plan.update.iter().filter(|u| !deleted.contains(&u.0)).map(|u| &u.1));
    let mut stand: Vec<Quad> = placed.filter_map(|h| h.footprint.points().try_into().ok().map(Quad)).collect();
    let gone: BTreeSet<ObjectId> = plan.remove.iter().copied().chain(plan.update.iter().map(|u| u.0)).collect();
    let mut orphans = Vec::new();
    for s in standing.iter().filter(|s| !s.by_hand.tombstone && !gone.contains(&s.id)) {
        let list = if plan.orphaned.binary_search(&s.id).is_ok() { &mut orphans } else { &mut stand };
        list.push(Quad::placed(s.footprint, &s.xform, limits)?);
    }
    Ok([stand, orphans])
}

fn sizes(filling: &Filling, houses: &[Quad], meter: &mut Meter) -> Result<Vec<(ObjectId, usize)>, CityError> {
    let mut out: Vec<(ObjectId, usize)> = filling.quarters.iter().map(|q| (q.id, 0)).collect();
    for q in houses {
        if let Some((_, n)) = filling.areas.which(middle(q), meter)?.and_then(|q| out.get_mut(q as usize)) {
            *n += 1;
        }
    }
    Ok(out)
}

/// A quarter checked, its lengths in quanta.
pub(crate) struct Ground {
    pub(crate) id: ObjectId,
    pub(crate) style: usize,
    kinds: Vec<Kind>,
    yard: [f64; 2],
    full: f64,
    pub(crate) trees: Grove,
}

impl Ground {
    fn new(q: &Quarter, styles: usize) -> Result<Self, CityError> {
        if q.style >= styles {
            return Err(CityError::Quarter { quarter: q.id });
        }
        if q.backs.kinds.len() > MAX_KINDS {
            return Err(CityError::Kinds { got: q.backs.kinds.len(), max: MAX_KINDS });
        }
        let least = within("least back yard", q.backs.yard[0].0, 0.0, MAX_LENGTH_MU)?;
        Ok(Self {
            id: q.id,
            style: q.style,
            kinds: q.backs.kinds.iter().map(Kind::new).collect::<Result<_, _>>()?,
            yard: [least * Q, within("greatest back yard", q.backs.yard[1].0, least, MAX_LENGTH_MU)? * Q],
            full: within("fullness", q.backs.full, 0.0, 1.0)?,
            trees: Grove::new(&q.trees)?,
        })
    }

    /// How much farther than to a house an edit carries to a back building: the farthest that the last yard behind a lot reaches
    /// from it, and a yard more to a building whose own yard that one touches. (A better place counts whether or not it
    /// is built on, so it carries no farther.)
    fn deepest(&self) -> f64 {
        let deep = self.kinds.iter().fold(0.0, |m: f64, k| m.max(k.depth)) * (1.0 + SIZE_VARY);
        f64::from(BACK_RANKS) * (self.yard[1] + deep) + 2.0 * self.yard[1]
    }
}

/// The quarters over a town's blocks: which ground is whose, and which rows are theirs.
pub(crate) struct Filling {
    /// In the order of their ids, as the regions of `areas` are.
    pub(crate) quarters: Vec<Ground>,
    pub(crate) bounds: Vec<Option<GridRect>>,
    pub(crate) areas: Obstacles,
    pub(crate) blocks: Obstacles,
    /// The blocks' bounds: trees are looked for only in those.
    pub(crate) block_bounds: Vec<GridRect>,
    /// The runs of lots that the quarters gave a row, and which did.
    rows: BTreeMap<(StepKey, Way, Side), usize>,
}

/// How many depths behind a street's edge are looked at, from the least to the most that a house's middle may lie at.
const DEPTHS: usize = 8;

impl Filling {
    /// Gives the plan the quarters' rows.
    fn new(plan: &mut Plan, quarters: &[Quarter], holes: Vec<Ring>, budget: &CityBudget) -> Result<Self, CityError> {
        let mut order: Vec<&Quarter> = quarters.iter().collect();
        order.sort_by_key(|q| q.id);
        if let Some(w) = order.windows(2).find(|w| w[0].id == w[1].id) {
            return Err(CityError::Quarter { quarter: w[0].id });
        }
        let grounds = order.iter().map(|q| Ground::new(q, plan.styles.len())).collect::<Result<Vec<_>, _>>()?;
        let (side, mut cells, mut meter) = (plan.side(), Cells::new(budget), Meter::new(budget));
        let blocks: Vec<MultiPolygon> = holes.into_iter().map(|r| MultiPolygon::new([Polygon::new(r, [])])).collect();
        let block_bounds = blocks.iter().filter_map(MultiPolygon::bounds).collect();
        let areas: Vec<MultiPolygon> = order.iter().map(|q| q.area.clone()).collect();
        let mut out = Self {
            areas: Obstacles::new(&areas, side, budget, &mut cells)?,
            blocks: Obstacles::new(&blocks, side, &CityBudget { max_vertices: u64::MAX, ..*budget }, &mut cells)?,
            block_bounds,
            quarters: grounds,
            rows: BTreeMap::new(),
            bounds: areas.iter().map(MultiPolygon::bounds).collect(),
        };
        out.rows(plan, &mut meter)?;
        Ok(out)
    }

    /// A side goes to the quarter that has the greatest share of the ground where the middles of its own houses could stand, whatever
    /// other quarters there are. (A quarter narrower there than its houses may have none.)
    fn rows(&mut self, plan: &mut Plan, meter: &mut Meter) -> Result<(), CityError> {
        let mut bounds: Vec<Option<GridRect>> = vec![None; plan.stretches.len()];
        for s in &plan.segments {
            if let Some(b) = bounds.get_mut(s.stretch as usize) {
                *b = Some(b.unwrap_or(GridRect::new(s.a, s.a)).including(s.a).including(s.b));
            }
        }
        for (s, line) in plan.stretches.iter_mut().zip(bounds) {
            let (Some(path), Some(line)) = (&s.path, line) else { continue };
            meter.charge(self.quarters.len())?;
            for side in [Side::Left, Side::Right] {
                if s.rows[side as usize].is_some() {
                    continue;
                }
                // The best so far: which quarter, its style, and its share as a fraction.
                let mut best: Option<(usize, usize, [u64; 2])> = None;
                for (q, (ground, area)) in self.quarters.iter().zip(&self.bounds).enumerate() {
                    let (Some(style), Some(area)) = (plan.styles.get(ground.style), area) else { continue };
                    let [least, most] = style.middles();
                    if !close(line, *area, s.half + most) {
                        continue;
                    }
                    let pieces = (path.len() / style.narrowest()).ceil().max(1.0) as usize;
                    meter.charge(pieces.saturating_mul(DEPTHS))?;
                    let mut seen = 0;
                    for i in 0..pieces {
                        let (from, to) = (path.len() * (i as f64 / pieces as f64), path.len() * ((i + 1) as f64 / pieces as f64));
                        let (mid, u) = (path.at((from + to) / 2.0), path.chord(from, to));
                        let out = if side == Side::Left { outward(u) } else { outward([-u[0], -u[1]]) };
                        for k in 0..DEPTHS {
                            let p = add(mid, out, s.half + least + (most - least) * (k as f64 / (DEPTHS - 1) as f64));
                            let p = GridPoint::new(p[0] as i64, p[1] as i64);
                            if area.including(p) == *area && self.areas.which(p, meter)? == Some(q as u32) {
                                seen += 1;
                            }
                        }
                    }
                    let share = [seen, pieces.saturating_mul(DEPTHS) as u64];
                    let more = |[n, of]: [u64; 2]| u128::from(share[0]) * u128::from(of) > u128::from(n) * u128::from(share[1]);
                    if seen > 0 && best.is_none_or(|b| more(b.2)) {
                        best = Some((q, ground.style, share));
                    }
                }
                if let Some((q, style, _)) = best {
                    s.rows[side as usize] = Some(style);
                    s.given[side as usize] = true;
                    self.rows.extend([((s.a, Way::Ahead, side), q), ((s.b, Way::Back, side), q)]);
                }
            }
        }
        Ok(())
    }

    /// Whether the house `p` may stand: always on a row of the town's own.
    pub(crate) fn fills(&self, p: &Placed, meter: &mut Meter) -> Result<bool, CityError> {
        if !self.rows.contains_key(&(p.key.step, p.key.way, p.key.side)) {
            return Ok(true);
        }
        let c = middle(&p.quad);
        Ok(self.areas.holds(c, meter)? && self.blocks.holds(c, meter)?)
    }

    fn deepest(&self) -> f64 {
        deepest(&self.quarters)
    }

    /// How much farther an edit carries to a tree than to a building: across the building that it stands against.
    fn by_trees(&self, plan: &Plan) -> f64 {
        by_trees(&self.quarters, plan)
    }
}

fn deepest(grounds: &[Ground]) -> f64 {
    grounds.iter().map(Ground::deepest).fold(0.0, f64::max)
}

fn by_trees(grounds: &[Ground], plan: &Plan) -> f64 {
    if !grounds.iter().any(|g| g.trees.any()) {
        return 0.0;
    }
    let kinds = plan.styles.iter().flat_map(|s| &s.kinds).chain(grounds.iter().flat_map(|g| &g.kinds));
    kinds.fold(0.0, |m: f64, k| m.max(k.width + k.depth)) * (1.0 + SIZE_VARY)
}

/// [`Filled::reach`] of `plan` with `quarters`, in quanta, without its blocks.
pub(crate) fn reach_of(plan: &Plan, quarters: &[Quarter]) -> Result<f64, CityError> {
    let grounds = quarters.iter().map(|q| Ground::new(q, plan.styles.len())).collect::<Result<Vec<_>, _>>()?;
    Ok(plan.reach + plan.widest - plan.aside + deepest(&grounds) + by_trees(&grounds, plan))
}

/// Where a building lies, for all that is asked about quarters and blocks: the middle of its corners.
pub(crate) fn middle(q: &Quad) -> GridPoint {
    let [x, y] = q.0.iter().fold([0, 0], |s, p| [s[0] + p.x, s[1] + p.y]);
    GridPoint::new(x.div_euclid(4), y.div_euclid(4))
}

/// The place of a back building.
struct Spot {
    key: BackKey,
    /// Into the site's lots.
    lot: usize,
    quarter: usize,
    kind: Kind,
    scale: u32,
    front: P,
    quad: Quad,
    /// The lot's width, from the beginning of the yard before the building to the end of the one behind it.
    yards: Quad,
}

/// The places behind a town's lots, with the houses and what else stands in their way.
struct Yards<'a> {
    site: Site<'a>,
    filling: Rc<Filling>,
    /// The houses kept by hand.
    houses: Vec<Quad>,
    /// Those with the better claim first.
    spots: Vec<Spot>,
    near: Near,
}

impl<'a> Yards<'a> {
    fn new(mut site: Site<'a>, filling: Rc<Filling>, trunks: &[Quad]) -> Result<Self, CityError> {
        let mut houses = std::mem::take(&mut site.hands);
        houses.truncate(houses.len() - std::mem::replace(&mut site.others, trunks.to_vec()).len());
        let mut spots = Vec::new();
        for i in 0..site.lots.len() {
            behind(&mut site, &filling, i, &mut spots)?;
        }
        spots.sort_by_key(|s| (s.key.rank, s.lot));
        let mut near = Near::new(site.plan.side());
        for (i, s) in spots.iter().enumerate() {
            near.add_quad(i as u32, &s.yards, CLAIM_MARGIN, &mut site.cells)?;
        }
        Ok(Self { site, filling, houses, spots, near: near.sealed() })
    }

    /// Whether `q` is clear of streets, obstacles, what is kept by hand and all lots but `lot`.
    fn clear(&mut self, q: &Quad, lot: usize) -> Result<bool, CityError> {
        // The lots first: in a small block most places are another row's.
        for j in self.site.lots_near.near(q.bounds(), CLAIM_MARGIN, &mut self.site.meter)? {
            self.site.meter.charge(1)?;
            if self
                .site
                .lots
                .get(j as usize)
                .is_some_and(|l| j as usize != lot && close(l.deep.bounds(), q.bounds(), CLAIM_MARGIN) && l.deep.off_quad(q) < CLAIM_MARGIN)
            {
                return Ok(false);
            }
        }
        let around = self.site.around(q, 0.0, 0)?;
        self.site.clear(q, 0.0, &around)
    }

    /// Whether the building of place `i` and its yards have their ground to themselves.
    fn free(&mut self, i: usize) -> Result<bool, CityError> {
        let Some(s) = self.spots.get(i) else { return Ok(false) };
        let (lot, quad, yards) = (s.lot, s.quad, s.yards);
        if !self.clear(&yards, lot)? {
            return Ok(false);
        }
        let near = self.near.near(yards.bounds(), CLAIM_MARGIN, &mut self.site.meter)?;
        self.site.meter.charge(near.len())?;
        let better = near.into_iter().filter(|&j| (j as usize) < i).filter_map(|j| self.spots.get(j as usize)).filter(|o| o.lot != lot);
        Ok(better.into_iter().all(|o| o.quad.off_quad(&yards) >= CLAIM_MARGIN && o.yards.off_quad(&quad) >= CLAIM_MARGIN))
    }
}

/// The places behind lot `i`, if it is a quarter's.
fn behind(site: &mut Site<'_>, filling: &Filling, i: usize, out: &mut Vec<Spot>) -> Result<(), CityError> {
    let Some(lot) = site.lots.get(i) else { return Ok(()) };
    let Some(q) = filling.areas.which(middle(&lot.quad), &mut site.meter)? else { return Ok(()) };
    let Some((ground, style)) = filling.quarters.get(q as usize).and_then(|g| Some((g, site.plan.styles.get(g.style)?))) else { return Ok(()) };
    let (u, n) = (along(lot.rotation), outward(along(lot.rotation)));
    let left = add(lot.front, u, -lot.width / 2.0);
    let mut from = lot.depth + lot.yard + CLAIM_MARGIN;
    for rank in 0..BACK_RANKS {
        let key = BackKey { lot: lot.key, rank };
        let scale = style.scale(key);
        let fit: Vec<&Kind> = ground.kinds.iter().filter(|k| k.width * scaled(scale) <= lot.width).collect();
        let mut at = below(style.seed, Stream::Kind, key, fit.iter().map(|k| k.weight).sum());
        let drawn = fit.iter().find(|k| {
            let here = at < k.weight;
            at = at.saturating_sub(k.weight);
            here
        });
        let Some(&&kind) = drawn else { return Ok(()) };
        let (width, depth) = (kind.width * scaled(scale), kind.depth * scaled(scale));
        let share = unit(style.seed, Stream::Court, key);
        let court = ground.yard[0] + (ground.yard[1] - ground.yard[0]) * share * share;
        let x = if unit(style.seed, Stream::Beside, key) < 0.5 { width / 2.0 } else { lot.width - width / 2.0 };
        let front = add(add(left, u, x), n, from + court);
        let to = from + court + depth + ground.yard[1];
        // (None past the end of the map.)
        let placed = || Quad::placed(kind.base, &kind.at(front, lot.rotation, scale).ok()?, site.limits).ok();
        let strip = || Quad::boxed([add(left, n, from), u, n], [0.0, lot.width], to - from, site.limits).ok();
        let (Some(quad), Some(yards)) = (placed(), strip()) else { return Ok(()) };
        from += court + depth;
        if filling.areas.which(middle(&quad), &mut site.meter)? == Some(q) {
            out.push(Spot { key, lot: i, quarter: q as usize, kind, scale, front, quad, yards });
        }
    }
    Ok(())
}

impl Places for Yards<'_> {
    type Key = BackKey;
    const OFF_ORPHANS: bool = true;

    fn places(&self) -> Vec<Place<BackKey>> {
        self.spots.iter().map(|s| Place { key: s.key, quad: s.quad }).collect()
    }

    /// As for a house: not when its street was turned round, and the place is on the other side now.
    fn holds(&self, s: &Standing<BackKey>, q: &Quad, i: usize, place: &Place<BackKey>) -> bool {
        let Some(lot) = self.spots.get(i).and_then(|p| self.site.lots.get(p.lot)) else { return false };
        if s.by_hand.scaled { !across(lot, q) } else { dot(place.quad.front(), q.front()) > 0.0 }
    }

    fn takes(&mut self, s: &Standing<BackKey>, kind: &Kind, q: &Quad) -> Result<Vec<(f64, usize)>, CityError> {
        let mut out = Vec::new();
        let reach = if changed(&s.by_hand) { 1.0 } else { 0.5 };
        for i in self.near.near(q.bounds(), 2.0 * kind.width, &mut self.site.meter)? {
            let Some((spot, lot)) = self.spots.get(i as usize).and_then(|p| Some((p, self.site.lots.get(p.lot)?))) else { continue };
            let d = length(sub(front(q), front(&spot.quad)));
            let fits = if s.by_hand.scaled { !across(lot, q) } else { dot(q.front(), spot.quad.front()) >= SAME_WAY };
            if d <= (kind.width + lot.width) * reach && fits {
                out.push((d, i as usize));
            }
        }
        Ok(out)
    }

    fn in_the_way(&mut self, _: BackKey, q: &Quad) -> Result<bool, CityError> {
        self.site.blocked(q)
    }

    fn keep_off(&mut self, hands: &[(BackKey, Quad)]) -> Result<(), CityError> {
        self.site.stand(self.houses.iter().copied().chain(hands.iter().map(|h| h.1)).collect())
    }

    fn follows(q: &Quad, place: &Quad) -> bool {
        !q.overlaps(place)
    }

    fn put(&self, i: usize, kind: &Kind) -> Result<Option<Placed<BackKey>>, CityError> {
        let Some((s, lot)) = self.spots.get(i).and_then(|s| Some((s, self.site.lots.get(s.lot)?))) else { return Ok(None) };
        let xform = kind.at(s.front, lot.rotation, s.scale)?;
        Ok(Some(Placed { key: s.key, kind: kind.id, base: kind.base, xform, quad: Quad::placed(kind.base, &xform, self.site.limits)? }))
    }

    fn own_kind(&mut self, i: usize, kind: &Kind, others: &[(BackKey, Quad)]) -> Result<Option<Placed<BackKey>>, CityError> {
        let Some(placed) = self.put(i, kind)? else { return Ok(None) };
        let lot = self.spots.get(i).map_or(usize::MAX, |s| s.lot);
        self.site.meter.charge(others.len())?;
        // Not over its own house either.
        let house = self.site.lots.get(lot).is_some_and(|l| l.deep.overlaps(&placed.quad));
        Ok((!house && self.clear(&placed.quad, lot)? && !others.iter().any(|o| o.1.overlaps(&placed.quad))).then_some(placed))
    }

    fn fresh(&mut self, i: usize) -> Result<Option<Placed<BackKey>>, CityError> {
        let Some((s, lot)) = self.spots.get(i).and_then(|s| Some((s, self.site.lots.get(s.lot)?))) else { return Ok(None) };
        let Some((ground, style, of_lot)) =
            self.filling.quarters.get(s.quarter).and_then(|g| Some((g, self.site.plan.styles.get(g.style)?, self.site.plan.styles.get(lot.style)?)))
        else {
            return Ok(None);
        };
        // The first behind as many lots as it is full, the second only past a half.
        let share = ground.full * f64::from(s.key.rank + 1) - f64::from(s.key.rank);
        if !of_lot.built(lot.key) || unit(style.seed, Stream::Back, s.key) >= share {
            return Ok(None);
        }
        let (kind, middle) = (s.kind, middle(&s.quad));
        if !self.filling.blocks.holds(middle, &mut self.site.meter)? || !self.free(i)? {
            return Ok(None);
        }
        self.put(i, &kind)
    }
}
