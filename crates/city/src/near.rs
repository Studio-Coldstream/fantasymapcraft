//! Laying out again only near an edit: [`rederive_near`] and [`fill_near`] give what [`crate::rederive`] and
//! [`crate::fill`] give, bit for bit, working only on the part of the town about the ground the edit changed.
//!
//! **Why that is the same.** By the guarantees (the crate's and [`crate::Filled`]'s module), a house, back building or
//! tree farther than the reach from changed ground keeps everything it has: the plan keeps it. Everything within
//! the reach, `D` below, is worked out on the part of the town within the reach of that (`W`): every stretch of street
//! that comes into `W`, every obstacle that does, whole, every quarter, the blocks of the whole town that meet `W`,
//! everything standing there and everything changed by hand anywhere. What a lot gets reads only its own stretch,
//! the streets about its ends and the lots, streets, obstacles and buildings kept by hand about it; a back building
//! and a tree read no farther; so what was cut away changes nothing within `D`. The plan of that part is taken for
//! what stands in `D`, and what it makes there; what stands outside `D` is kept, whatever the part's plan says of it.
//!
//! **Blocks are the whole town's.** Whether ground is enclosed is not local: a street that closes a block, or opens
//! one, changes it all round the block. So the blocks are worked out on the whole town, and the changed ground
//! grows by every block that meets it (a block it closed) and every building of a quarter that stands on ground no
//! block encloses now (a block it opened: houses of a quarter stand only in blocks).

use std::collections::BTreeSet;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_doc::PlacementOverrides;
use fantasymapcraft_geom::{GridRect, MultiPolygon, Polygon, Ring};

use crate::blocks::enclosed;
use crate::fit::Site;
use crate::ground::{Cells, Obstacles, grown};
use crate::lots::Plan;
use crate::plane::Quad;
use crate::quarter::{BackKey, Filled, Quarter, fill_with, middle, reach_of};
use crate::rederive::{Rederived, Standing, changed, matched, stands};
use crate::trees::TreeKey;
use crate::{CityBudget, CityError, MAX_LOTS, Meter, Town, at_most};
use crate::{Side, StepKey, Way};

/// [`crate::rederive`] after an edit that changed the ground within `changed` and nothing else: the same plan, worked out about
/// that ground only, with the ids of the houses that stand and were laid out again. Of the others, which it keeps, it does not
/// say again which stand in the way or are held: that the plan of the whole town says of everything kept by hand each time.
pub fn rederive_near(
    town: &Town,
    standing: &[Standing],
    limits: &Limits,
    budget: &CityBudget,
    changed: GridRect,
) -> Result<(Rederived, BTreeSet<ObjectId>), CityError> {
    at_most("houses", standing.len() as u64, budget.max_lots, MAX_LOTS)?;
    let plan = Plan::new(town, limits, budget)?;
    let quads = quads(standing, limits)?;
    let near = Window::new(changed, plan.reach);
    let mut site = Site::of(plan.within(near.w), &near.obstacles(town), limits, budget)?;
    let plan = matched(&mut site, &near.passed(standing, &quads), limits)?;
    Ok(near.merged(plan, standing, &quads))
}

/// [`crate::fill`] after an edit that changed the ground within `changed` and nothing else: the same plan, worked out about that
/// ground (grown by the blocks the edit may have closed or opened) only. Its [`Filled::laid_out`] names what was laid out again,
/// and its [`Filled::sizes`] only the quarters that lie wholly where that was; its `in_the_way` and `held` name only what was laid out
/// again, as [`rederive_near`]'s.
pub fn fill_near(
    town: &Town,
    quarters: &[Quarter],
    (standing, backs, trees): (&[Standing], &[Standing<BackKey>], &[Standing<TreeKey>]),
    limits: &Limits,
    budget: &CityBudget,
    changed: GridRect,
) -> Result<Filled, CityError> {
    at_most("houses", (standing.len() + backs.len() + trees.len()) as u64, budget.max_lots, MAX_LOTS)?;
    let plan = Plan::new(town, limits, budget)?;
    let holes = enclosed(&plan.segments, &town.obstacles, limits, budget)?;
    let reach = reach_of(&plan, quarters)?;
    let (qh, qb, qt) = (quads(standing, limits)?, quads(backs, limits)?, quads(trees, limits)?);
    // A house of a street's own row stands whether or not a block encloses it.
    let own: BTreeSet<(StepKey, Way, Side)> = plan
        .stretches
        .iter()
        .flat_map(|s| {
            [Side::Left, Side::Right]
                .into_iter()
                .filter(|&side| s.rows[side as usize].is_some())
                .flat_map(move |side| [(s.a, Way::Ahead, side), (s.b, Way::Back, side)])
        })
        .collect();
    let blocked = standing.iter().map(|s| (!own.contains(&(s.key.step, s.key.way, s.key.side)), &s.by_hand));
    let hands = blocked.chain(backs.iter().map(|s| (true, &s.by_hand))).chain(trees.iter().map(|s| (true, &s.by_hand)));
    let built = hands.zip(qh.iter().chain(&qb).chain(&qt)).filter_map(|((blocked, hand), q)| blocked.then_some((hand, q)));
    let changed = enclosure(changed, &holes, quarters, built, plan.side(), budget)?;
    let near = Window::new(changed, reach);
    let holes: Vec<Ring> = holes.into_iter().filter(|h| h.bounds().intersects(&near.w)).collect();
    let (ph, pb, pt) = (near.passed(standing, &qh), near.passed(backs, &qb), near.passed(trees, &qt));
    let filled = fill_with(plan.within(near.w), &near.obstacles(town), quarters, (&ph, &pb, &pt), holes, limits, budget)?;
    let (houses, mut laid_out) = near.merged(filled.houses, standing, &qh);
    let (backs, more) = near.merged(filled.backs, backs, &qb);
    laid_out.extend(more);
    let (trees, more) = near.merged(filled.trees, trees, &qt);
    laid_out.extend(more);
    let whole = |id: &ObjectId| {
        quarters.iter().find(|q| q.id == *id).and_then(|q| q.area.bounds()).is_some_and(|b| near.d.contains(b.min()) && near.d.contains(b.max()))
    };
    let sizes = filled.sizes.into_iter().filter(|(id, _)| whole(id)).collect();
    Ok(Filled { houses, backs, trees, sizes, laid_out: Some(laid_out), ..filled })
}

/// Where an edit changes what stands (`d`) and the part of the town that is worked out for it (`w`).
struct Window {
    d: GridRect,
    w: GridRect,
}

impl Window {
    fn new(changed: GridRect, reach: f64) -> Self {
        let d = grown(changed, reach);
        Self { d, w: grown(d, reach) }
    }

    /// The obstacles that come into `w`, whole: whether a point lies in one is told by all its edges.
    fn obstacles(&self, town: &Town) -> Vec<MultiPolygon> {
        town.obstacles.iter().filter(|o| o.bounds().is_some_and(|b| b.intersects(&self.w))).cloned().collect()
    }

    /// What of `standing` the part reads: what stands in `w`, and everything changed by hand, which may hold a lot far from
    /// where it stands.
    fn passed<K: Copy>(&self, standing: &[Standing<K>], quads: &[Quad]) -> Vec<Standing<K>> {
        standing.iter().zip(quads).filter(|(s, q)| changed(&s.by_hand) || q.bounds().intersects(&self.w)).map(|(s, _)| *s).collect()
    }

    /// The part's `plan` for what stands in `d` and what it makes there; everything else of `standing` kept. With the ids of
    /// those laid out again.
    fn merged<K: Copy + Ord>(&self, plan: Rederived<K>, standing: &[Standing<K>], quads: &[Quad]) -> (Rederived<K>, BTreeSet<ObjectId>) {
        let inside: BTreeSet<ObjectId> = standing.iter().zip(quads).filter(|(_, q)| q.bounds().intersects(&self.d)).map(|(s, _)| s.id).collect();
        let mine = |v: Vec<ObjectId>| -> Vec<ObjectId> { v.into_iter().filter(|id| inside.contains(id)).collect() };
        let mut keep = mine(plan.keep);
        keep.extend(standing.iter().map(|s| s.id).filter(|id| !inside.contains(id)));
        keep.sort_unstable();
        let out = Rederived {
            keep,
            update: plan.update.into_iter().filter(|u| inside.contains(&u.0)).collect(),
            create: plan.create.into_iter().filter(|h| h.footprint.bounds().intersects(&self.d)).collect(),
            remove: mine(plan.remove),
            orphaned: mine(plan.orphaned),
            adopted: mine(plan.adopted),
            held: mine(plan.held),
            in_the_way: mine(plan.in_the_way),
            yards: plan.yards.into_iter().filter(|(_, r)| r.bounds().intersects(&self.d)).collect(),
        };
        (out, inside)
    }
}

/// The ground each of `standing` covers, each checked as the plan checks it.
fn quads<K>(standing: &[Standing<K>], limits: &Limits) -> Result<Vec<Quad>, CityError> {
    standing.iter().map(|s| Ok(Quad::placed(s.footprint, &s.xform, limits)?)).collect()
}

/// `changed`, grown by the blocks of `holes` that meet it and by every building of `built` (not one kept in its place by hand) that
/// stands in a quarter on ground no block encloses: one of a block the edit opened, as a quarter's houses, back buildings and
/// trees stand only in blocks (`built` leaves out the houses of a street's own row, which stand anywhere).
fn enclosure<'a>(
    changed: GridRect,
    holes: &[Ring],
    quarters: &[Quarter],
    built: impl Iterator<Item = (&'a PlacementOverrides, &'a Quad)>,
    side: i64,
    budget: &CityBudget,
) -> Result<GridRect, CityError> {
    let join = |a: GridRect, b: GridRect| a.including(b.min()).including(b.max());
    let near = grown(changed, 2.0);
    let mut out = holes.iter().map(Ring::bounds).filter(|b| b.intersects(&near)).fold(changed, join);
    let (mut cells, mut meter) = (Cells::new(budget), Meter::new(budget));
    let blocks: Vec<MultiPolygon> = holes.iter().map(|r| MultiPolygon::new([Polygon::new(r.clone(), [])])).collect();
    // As `Filling::new` takes them: the blocks are the holes of streets and obstacles already held to the budget, so theirs is
    // not asked again; [`crate::MAX_POINTS`] still bounds them (`at_most`), and the cells they take are charged to `cells`.
    let blocks = Obstacles::new(&blocks, side, &CityBudget { max_vertices: u64::MAX, ..*budget }, &mut cells)?;
    let areas: Vec<MultiPolygon> = quarters.iter().map(|q| q.area.clone()).collect();
    let areas = Obstacles::new(&areas, side, budget, &mut cells)?;
    for (_, q) in built.filter(|(p, _)| !stands(p)) {
        let at = middle(q);
        if areas.holds(at, &mut meter)? && !blocks.holds(at, &mut meter)? {
            out = join(out, q.bounds());
        }
    }
    Ok(out)
}
