//! Re-deriving rows: the town after an edit against the houses that stand. Houses are matched by
//! key; a house whose key is gone, or now faces the other way, takes over the lot that lies where it
//! stands, if one does (a step put into a street, two streets joined end to end, a street turned round).
//!
//! What the user did by hand is kept ([`PlacementOverrides`], as `scatter` keeps it): a house
//! pinned, moved or resized stands exactly where it is; a deleted one's lot stays empty; a house
//! whose kind was chosen keeps that kind and follows its lot. Their ground is taken before any lot's,
//! so the rows make room for them. One whose lot is gone leaves its row as an orphan.
//!
//! The matching knows no streets: it works on [`Places`], which a town's lots are, and a wall's towers
//! and gates too ([`crate::rewall`]).

use std::collections::BTreeMap;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_doc::{PlacementOverrides, Xform};
use fantasymapcraft_geom::{GridRect, Ring};

use crate::fit::{Fit, Placed, Site};
use crate::lots::{Kind, Lot, Style};
use crate::plane::{P, Quad, add, along, dot, length, of, outward, sub};
use crate::{CityBudget, CityError, House, HouseKey, HouseKind, MAX_LOTS, Town, at_most};

/// A house a row already has, or a tower or gate of a wall ([`crate::PartKey`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing<K = HouseKey> {
    pub id: ObjectId,
    pub key: K,
    pub kind: u32,
    /// Its drawing's footprint, as [`HouseKind::footprint`]: the kind may be one its row does not build.
    pub footprint: GridRect,
    pub xform: Xform,
    pub by_hand: PlacementOverrides,
}

/// What re-deriving does. Every standing house is in exactly one of `keep`, `update`, `remove` and
/// `orphaned`, and one changed by hand never in `remove`; the lists after these name some of them
/// again, to report them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rederived<K = HouseKey> {
    /// Exactly as it was.
    pub keep: Vec<ObjectId>,
    /// The same house with another key, kind or place.
    pub update: Vec<(ObjectId, House<K>)>,
    pub create: Vec<House<K>>,
    pub remove: Vec<ObjectId>,
    /// Changed by hand, its lot gone and none where it stands: no house of a row any more. Its key is free,
    /// and may be one of `create`'s, so it must not be stored or passed as [`Standing`] again: the caller makes it
    /// an ordinary building where it stands (and one of [`Town::obstacles`]; the houses here keep off it
    /// already), or drops it if it was deleted by hand.
    pub orphaned: Vec<ObjectId>,
    /// Took over the lot where it stands, its own key being gone.
    pub adopted: Vec<ObjectId>,
    /// Its kind was chosen by hand and does not fit its lot any more: kept as it was.
    pub held: Vec<ObjectId>,
    /// Kept by hand, and now stands in a street or an obstacle.
    pub in_the_way: Vec<ObjectId>,
    /// The front yards of all the rows' houses after the plan, as [`crate::Rows::yards`]; those kept by hand have one too
    /// while they stand behind their row and face their street. A wall's parts have none.
    pub yards: Vec<(K, Ring)>,
}

impl<K> Default for Rederived<K> {
    fn default() -> Self {
        let none = Vec::new;
        Self {
            keep: none(),
            update: Vec::new(),
            create: Vec::new(),
            remove: none(),
            adopted: none(),
            orphaned: none(),
            held: none(),
            in_the_way: none(),
            yards: Vec::new(),
        }
    }
}

/// What houses, or towers and gates, are matched against after an edit: places by key, and what
/// each of them would hold.
pub(crate) trait Places {
    type Key: Copy + Ord;
    /// Whether what is new keeps off orphans.
    const OFF_ORPHANS: bool;
    fn places(&self) -> Vec<Place<Self::Key>>;
    /// Whether `s`, standing on `q`, still has the place of its key, the `i`th.
    fn holds(&self, s: &Standing<Self::Key>, q: &Quad, i: usize, place: &Place<Self::Key>) -> bool;
    /// The places `s` may take over, its own being gone, and how far each is.
    fn takes(&mut self, s: &Standing<Self::Key>, kind: &Kind, q: &Quad) -> Result<Vec<(f64, usize)>, CityError>;
    /// Whether what is kept by hand at `q` stands where it should not.
    fn in_the_way(&mut self, key: Self::Key, q: &Quad) -> Result<bool, CityError>;
    /// Puts what is kept by hand in the way of everything placed after.
    fn keep_off(&mut self, hands: &[(Self::Key, Quad)]) -> Result<(), CityError>;
    /// Whether what was deleted at `q` should follow its place.
    fn follows(q: &Quad, place: &Quad) -> bool;
    /// A kind at place `i`, whatever stands there.
    fn put(&self, i: usize, kind: &Kind) -> Result<Option<Placed<Self::Key>>, CityError>;
    /// A kind chosen by hand at place `i`, off `others`; `None` when it does not fit there.
    fn own_kind(&mut self, i: usize, kind: &Kind, others: &[(Self::Key, Quad)]) -> Result<Option<Placed<Self::Key>>, CityError>;
    /// What place `i` gets with nothing done by hand.
    fn fresh(&mut self, i: usize) -> Result<Option<Placed<Self::Key>>, CityError>;
    /// The front yards of what stands after the plan, each by its place and its ground.
    fn yards_before(&mut self, _: &[(usize, Quad)]) -> Result<Vec<(Self::Key, Ring)>, CityError> {
        Ok(Vec::new())
    }
}

/// One of [`Places::places`]: its key and its ground.
#[derive(Clone, Copy)]
pub(crate) struct Place<K> {
    pub(crate) key: K,
    pub(crate) quad: Quad,
}

/// A house, unless turned or resized by hand, adopts a lot only if their fronts look the same way within 45° (its cosine).
pub(crate) const SAME_WAY: f64 = std::f64::consts::FRAC_1_SQRT_2;

pub(crate) fn changed(p: &PlacementOverrides) -> bool {
    p.tombstone || p.variant || stands(p)
}

/// Gives houses the places nobody has yet (`lots`, by house), by `pairs` of a house and a place, the likeliest first.
fn give(pairs: &[(usize, usize)], holder: &mut [Option<usize>], lots: &mut [Option<usize>]) {
    for &(h, l) in pairs {
        if let (Some(slot @ None), Some(lot @ None)) = (holder.get_mut(l), lots.get_mut(h)) {
            (*slot, *lot) = (Some(h), Some(l));
        }
    }
}

pub(crate) fn stands(p: &PlacementOverrides) -> bool {
    p.pinned || p.moved || p.scaled
}

pub(crate) fn front(q: &Quad) -> P {
    let [x, y] = add(of(q.0[0]), of(q.0[3]), 1.0);
    [x / 2.0, y / 2.0]
}

/// The plan that brings the houses `standing` to the rows of `town`. With none standing it creates
/// what [`crate::rows`] gives; applied, it leaves nothing more to do.
pub fn rederive(town: &Town, standing: &[Standing], limits: &Limits, budget: &CityBudget) -> Result<Rederived, CityError> {
    at_most("houses", standing.len() as u64, budget.max_lots, MAX_LOTS)?;
    matched(&mut Site::new(town, limits, budget)?, standing, limits)
}

/// The plan that brings `standing` to the places of `site`.
pub(crate) fn matched<S: Places>(site: &mut S, standing: &[Standing<S::Key>], limits: &Limits) -> Result<Rederived<S::Key>, CityError> {
    let mut order: Vec<&Standing<S::Key>> = standing.iter().collect();
    order.sort_by_key(|s| (s.key, s.id));
    let mut houses = Vec::with_capacity(order.len());
    for s in order {
        // The kind's checks, so a hostile footprint is refused before anything is placed by it.
        let kind = Kind::new(&HouseKind { id: s.kind, footprint: s.footprint, weight: 1 })?;
        houses.push((s, kind, Quad::placed(s.footprint, &s.xform, limits)?));
    }
    let mut out = Rederived::default();

    let places = site.places();
    let by_key: BTreeMap<S::Key, usize> = places.iter().enumerate().map(|(i, l)| (l.key, i)).collect();
    let mut holder: Vec<Option<usize>> = vec![None; places.len()];
    let mut strays = Vec::new();
    for (h, (s, _, quad)) in houses.iter().enumerate() {
        let lot = by_key.get(&s.key).filter(|&&l| places.get(l).is_some_and(|p| site.holds(s, quad, l, p)));
        match lot.and_then(|&l| holder.get_mut(l)) {
            Some(slot @ None) => *slot = Some(h),
            _ => strays.push(h),
        }
    }

    // Those kept by hand look for a place first.
    let is = |h: usize, of: fn(&PlacementOverrides) -> bool| houses.get(h).is_some_and(|(s, ..)| of(&s.by_hand));
    let (kept, others): (Vec<usize>, Vec<usize>) = strays.into_iter().partition(|&h| is(h, |p| changed(p) && !p.tombstone));
    let mut lots = vec![None; houses.len()];
    let likely = nearest(site, &houses, &places, &kept, &holder, &|_, _| true)?;
    give(&likely, &mut holder, &mut lots);

    // What stands by hand takes its ground first.
    let mut hands: Vec<(S::Key, Quad)> = Vec::new();
    for &h in &kept {
        let (Some((s, _, quad)), Some(None)) = (houses.get(h), lots.get(h)) else { continue };
        out.orphaned.push(s.id);
        if S::OFF_ORPHANS {
            hands.push((s.key, *quad));
            if site.in_the_way(s.key, quad)? {
                out.in_the_way.push(s.id);
            }
        }
    }
    // What will stand, by its place.
    let mut stand: Vec<(usize, Quad)> = Vec::new();
    let mut chosen = Vec::new();
    for (l, h) in holder.iter().enumerate() {
        let (Some(lot), Some((s, kind, quad))) = (places.get(l), h.and_then(|h| houses.get(h))) else { continue };
        if !changed(&s.by_hand) || s.by_hand.tombstone {
            continue;
        }
        if !stands(&s.by_hand) {
            chosen.push((lot.key, l, *s, *kind, *quad));
            continue;
        }
        let same = Placed { key: lot.key, kind: s.kind, base: s.footprint, xform: s.xform, quad: *quad };
        settle(&mut out, s, &same, limits)?;
        stand.push((l, *quad));
        hands.push((lot.key, *quad));
        if site.in_the_way(lot.key, quad)? {
            out.in_the_way.push(s.id);
        }
    }
    site.keep_off(&hands)?;
    chosen.sort_by_key(|c| c.0);
    let first = hands.len();
    for (key, l, s, kind, quad) in chosen {
        let found = site.own_kind(l, &kind, hands.get(first..).unwrap_or_default())?;
        let now = found.unwrap_or(Placed { key, kind: s.kind, base: s.footprint, xform: s.xform, quad });
        if found.is_none() {
            out.held.push(s.id);
            if site.in_the_way(key, &quad)? {
                out.in_the_way.push(s.id);
            }
        }
        hands.push((key, now.quad));
        stand.push((l, now.quad));
        settle(&mut out, s, &now, limits)?;
    }
    site.keep_off(&hands)?;

    // Now it is known what each place gets with nothing done by hand, and the others look for one, whoever is
    // nearest, deleted or not; those that stand only where there will be something.
    let mut fresh = Vec::with_capacity(holder.len());
    for (l, h) in holder.iter().enumerate() {
        fresh.push(if h.is_some_and(|h| is(h, changed)) { None } else { site.fresh(l)? });
    }
    let likely = nearest(site, &houses, &places, &others, &holder, &|h, l| is(h, |p| p.tombstone) || matches!(fresh.get(l), Some(Some(_))))?;
    give(&likely, &mut holder, &mut lots);
    for (s, ..) in others.iter().filter(|&&h| lots.get(h) == Some(&None)).filter_map(|&h| houses.get(h)) {
        if s.by_hand.tombstone { &mut out.orphaned } else { &mut out.remove }.push(s.id);
    }
    out.adopted = houses.iter().zip(&lots).filter(|(_, l)| l.is_some()).map(|((s, ..), _)| s.id).collect();

    for ((l, h), fresh) in holder.iter().enumerate().zip(fresh) {
        match (h.and_then(|h| houses.get(h)), fresh) {
            (Some((s, kind, quad)), _) if s.by_hand.tombstone => {
                let Some(lot) = places.get(l) else { continue };
                let same = Placed { key: lot.key, kind: s.kind, base: s.footprint, xform: s.xform, quad: *quad };
                // What was deleted follows its place, so it is found there after the next edit.
                let gone = !stands(&s.by_hand) && S::follows(quad, &lot.quad);
                let now = if gone { site.put(l, kind)?.unwrap_or(same) } else { same };
                settle(&mut out, s, &now, limits)?;
            }
            (Some((s, ..)), _) if changed(&s.by_hand) => {}
            (held, Some(p)) => {
                stand.push((l, p.quad));
                match held {
                    Some((s, ..)) => settle(&mut out, s, &p, limits)?,
                    None => out.create.push(p.house(limits)?),
                }
            }
            (Some((s, ..)), None) => out.remove.push(s.id),
            (None, None) => {}
        }
    }
    out.yards = site.yards_before(&stand)?;
    out.update.sort_by_key(|u| u.0);
    out.create.sort_by_key(|h| h.key);
    for list in [&mut out.keep, &mut out.remove, &mut out.adopted, &mut out.orphaned, &mut out.held, &mut out.in_the_way] {
        list.sort();
    }
    Ok(out)
}

/// Who of `which` may take which free place that `fit`s it, the likeliest first.
fn nearest<S: Places>(
    site: &mut S,
    houses: &[(&Standing<S::Key>, Kind, Quad)],
    places: &[Place<S::Key>],
    which: &[usize],
    holder: &[Option<usize>],
    fit: &dyn Fn(usize, usize) -> bool,
) -> Result<Vec<(usize, usize)>, CityError> {
    let mut pairs = Vec::new();
    for &h in which {
        let Some((s, kind, quad)) = houses.get(h) else { continue };
        for (d, l) in site.takes(s, kind, quad)? {
            if let (Some(place), Some(None), true) = (places.get(l), holder.get(l), fit(h, l)) {
                pairs.push((d, place.key, s.id, (h, l)));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    Ok(pairs.into_iter().map(|p| p.3).collect())
}

/// Whether `q` lies on the other side of the street that lot `l` is on.
pub(crate) fn across(l: &Lot, q: &Quad) -> bool {
    dot(sub(q.centre(), l.front), outward(along(l.rotation))) < -(l.off + l.half)
}

/// Whether lot `l`, which has the key of `s`, is now another place than where `s` stands on `q`: its street
/// was turned round, and the lot faces the other way. The facing of a house turned by hand says nothing
/// about that, so for one turned or resized ([`PlacementOverrides::scaled`] is both) the lot must also
/// lie across the street; if it still faces the same way there, it must lie elsewhere along the street too, as a lot
/// does that is counted the other way from its step.
fn turned(l: &Lot, s: &Standing, q: &Quad) -> bool {
    let away = dot(l.quad.front(), q.front()) <= 0.0;
    let elsewhere = !s.by_hand.moved && dot(sub(q.centre(), l.front), along(l.rotation)).abs() > l.width / 2.0;
    if s.by_hand.scaled { across(l, q) && (away || elsewhere) } else { away }
}

/// `s` as `now`: kept when nothing changed, else updated.
pub(crate) fn settle<K: Copy + Ord>(out: &mut Rederived<K>, s: &Standing<K>, now: &Placed<K>, limits: &Limits) -> Result<(), CityError> {
    if (s.key, s.kind, s.footprint, s.xform) == (now.key, now.kind, now.base, now.xform) {
        out.keep.push(s.id);
    } else {
        out.update.push((s.id, now.house(limits)?));
    }
    Ok(())
}

impl Places for Site<'_> {
    type Key = HouseKey;
    const OFF_ORPHANS: bool = true;

    fn places(&self) -> Vec<Place<HouseKey>> {
        self.lots.iter().map(|l| Place { key: l.key, quad: l.deep }).collect()
    }

    fn holds(&self, s: &Standing, q: &Quad, i: usize, _: &Place<HouseKey>) -> bool {
        self.lots.get(i).is_some_and(|l| !turned(l, s, q))
    }

    /// The lots beside it that look the same way.
    fn takes(&mut self, s: &Standing, kind: &Kind, q: &Quad) -> Result<Vec<(f64, usize)>, CityError> {
        // What the user changed may take the lot next to its place rather than lose its row.
        let mut out = Vec::new();
        let reach = if changed(&s.by_hand) { 1.0 } else { 0.5 };
        let deepest = self.plan.styles.iter().map(Style::deepest_yard).fold(0.0, f64::max);
        for l in self.lots_by(q, 2.0 * kind.width + deepest)? {
            let Some(lot) = self.lots.get(l as usize) else { continue };
            // From the nearest place a house of the lot may stand, with a yard or without.
            let (d, back) = (sub(front(q), front(&lot.quad)), outward(along(lot.rotation)));
            let yard = self.plan.styles.get(lot.style).map_or(0.0, Style::deepest_yard);
            let d = length(add(d, back, -dot(d, back).clamp(0.0, yard)));
            // One turned by hand may look any way: its side of the street tells.
            let fits = if s.by_hand.scaled { !across(lot, q) } else { dot(q.front(), lot.quad.front()) >= SAME_WAY };
            if d <= (kind.width + lot.width) * reach && fits {
                out.push((d, l as usize));
            }
        }
        Ok(out)
    }

    fn in_the_way(&mut self, _: HouseKey, q: &Quad) -> Result<bool, CityError> {
        self.blocked(q)
    }

    fn keep_off(&mut self, hands: &[(HouseKey, Quad)]) -> Result<(), CityError> {
        self.stand(hands.iter().map(|h| h.1).collect())
    }

    /// Its house may have been smaller than the lot: it stays as long as it stood on it, or behind its yard.
    fn follows(q: &Quad, place: &Quad) -> bool {
        !q.overlaps(place)
    }

    fn put(&self, i: usize, kind: &Kind) -> Result<Option<Placed>, CityError> {
        let Some(lot) = self.lots.get(i) else { return Ok(None) };
        let xform = kind.at(lot.front, lot.rotation, lot.scale)?;
        Ok(Some(Placed { key: lot.key, kind: kind.id, base: kind.base, xform, quad: Quad::placed(kind.base, &xform, self.limits)? }))
    }

    fn own_kind(&mut self, i: usize, kind: &Kind, others: &[(HouseKey, Quad)]) -> Result<Option<Placed>, CityError> {
        own_kind(self, i, kind, others)
    }

    fn fresh(&mut self, i: usize) -> Result<Option<Placed>, CityError> {
        Ok(match self.house(i)? {
            Fit::House(h) => Some(h),
            Fit::Thinned | Fit::Blocked => None,
        })
    }

    fn yards_before(&mut self, stand: &[(usize, Quad)]) -> Result<Vec<(HouseKey, Ring)>, CityError> {
        self.yards(stand)
    }
}

/// A house of a kind chosen by hand on lot `l`: behind the lot's yard if it has one, else at the middle of its front or at either side of it, or the
/// same a little farther back; off streets, obstacles and the other houses kept by hand. It may be
/// wider than its lot: the neighbours make room.
fn own_kind(site: &mut Site<'_>, l: usize, kind: &Kind, others: &[(HouseKey, Quad)]) -> Result<Option<Placed>, CityError> {
    let Some(lot) = site.lots.get(l) else { return Ok(None) };
    let set_back = site.plan.styles.get(lot.style).map_or(0.0, |s| s.set_back);
    let (key, at, rotation, scale, u) = (lot.key, lot.front, lot.rotation, lot.scale, along(lot.rotation));
    let side = (lot.width - kind.width * crate::lots::scaled(scale)) / 2.0;
    let yard = site.yard(l)?;
    for back in [yard, 0.0, kind.depth / 8.0, kind.depth / 4.0] {
        for x in [0.0, side, -side] {
            // (`None` past the end of the map.)
            let stand = |back: f64| {
                let xform = kind.at(add(add(at, u, x), outward(u), back), rotation, scale).ok()?;
                Some((xform, Quad::placed(kind.base, &xform, site.limits).ok()?))
            };
            let (Some((xform, quad)), Some((_, front))) = (stand(back), stand(0.0)) else { continue };
            let around = site.around(&quad, set_back, 0)?;
            site.meter.charge(others.len())?;
            // Its neighbours make room for a house, but nobody does for its yard.
            if back > 0.0 && back == yard && site.backs_onto(l, &quad, &front)? {
                continue;
            }
            if site.clear(&quad, set_back, &around)? && !others.iter().any(|o| o.1.overlaps(&quad)) {
                return Ok(Some(Placed { key, kind: kind.id, base: kind.base, xform, quad }));
            }
        }
    }
    Ok(None)
}
