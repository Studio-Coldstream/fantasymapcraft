//! Trees in what houses and back buildings leave of a quarter's blocks.
//!
//! A quarter's ground is laid out in square cells a little wider than its widest tree, counted from the map's
//! origin. Each cell has one place, at a point of its own and with a kind and a size of its own, and a place holds a tree if the cell's
//! number lies below the quarter's share, the point lies in the quarter and in a block ([`crate::blocks`]), and the tree
//! stands clear of every obstacle, every house and back building, and by the set-back of every street. So a tree
//! depends on what touches it and on nothing else: raising the share only adds, and one stays where it is while
//! the town changes elsewhere. Trees may grow into each other. Only the cells of blocks are looked at, so the work is the
//! town's however large a quarter is drawn.
//!
//! The key ([`TreeKey`]) is the quarter's id and the cell. Trees come last and nothing makes way for them, but for one that was kept
//! in its place by hand.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{ObjectId, Seed};
use fantasymapcraft_doc::SlotKey;
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_geom::{GridPoint, GridRect};

use crate::error::within;
use crate::fit::{Placed, Site};
use crate::hash::{Stream, below, unit};
use crate::lots::Kind;
use crate::plane::{Quad, of};
use crate::quarter::Filling;
use crate::rederive::{Rederived, Standing, changed, settle, stands};
use crate::{CityError, HouseKind, MAX_KINDS, MAX_LOTS, SIZE_VARY, at_most};

/// The trees of a quarter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeStyle {
    /// Their footprints are their crowns'; they are not turned. With none there are no trees.
    pub kinds: Vec<HouseKind>,
    /// The share of places that hold one, 0 to 1. Raising it only adds trees.
    pub share: f64,
}

/// Which tree is which: the quarter it stands in, and its cell there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeKey {
    pub quarter: ObjectId,
    pub cell: [i32; 2],
}

/// The ordinal of every tree's slot: more than any lot's.
const TREE: u32 = crate::LOTS;

impl TreeKey {
    /// The key as the slot of an instance (`doc`) that names the quarter; no [`crate::HouseKey`] or [`crate::BackKey`] of a row's or a
    /// quarter's building has the same one.
    pub fn slot(self) -> SlotKey {
        SlotKey { cell: self.cell, ordinal: TREE }
    }

    /// The key a slot of `quarter` stores; `None` for a slot no tree has.
    pub fn from_slot(quarter: ObjectId, slot: SlotKey) -> Option<Self> {
        (slot.ordinal == TREE).then_some(Self { quarter, cell: slot.cell })
    }
}

impl From<TreeKey> for SlotKey {
    fn from(key: TreeKey) -> Self {
        key.slot()
    }
}

/// How much wider a cell is than the widest tree.
const ROOM: f64 = 1.1;
/// How much of its cell a tree's point may lie in, each way.
const LOOSE: f64 = 0.8;

/// A style checked.
pub(crate) struct Grove {
    kinds: Vec<Kind>,
    share: f64,
    /// The cells' side, in quanta.
    side: i64,
}

impl Grove {
    pub(crate) fn new(s: &TreeStyle) -> Result<Self, CityError> {
        if s.kinds.len() > MAX_KINDS {
            return Err(CityError::Kinds { got: s.kinds.len(), max: MAX_KINDS });
        }
        let kinds = s.kinds.iter().map(Kind::new).collect::<Result<Vec<_>, _>>()?;
        let widest = kinds.iter().fold(0.0, |m: f64, k| m.max(k.width).max(k.depth));
        Ok(Self { share: within("share of trees", s.share, 0.0, 1.0)?, side: ((widest * ROOM).ceil() as i64).max(1), kinds })
    }

    pub(crate) fn any(&self) -> bool {
        self.share > 0.0 && !self.kinds.is_empty()
    }

    /// The point of `key`'s cell; `None` past the end of the grid.
    fn point(&self, seed: Seed, key: TreeKey) -> Option<GridPoint> {
        let at = |c: i32, s: Stream| {
            let off = 0.5 + LOOSE * (unit(seed, s, key) - 0.5);
            to_grid((i64::from(c) * self.side) as f64 + self.side as f64 * off)
        };
        Some(GridPoint::new(at(key.cell[0], Stream::TreeAcross)?, at(key.cell[1], Stream::TreeDown)?))
    }

    /// `kind`, or the one the cell draws, at `p`; `None` past the end of the map.
    fn tree(&self, seed: Seed, key: TreeKey, p: GridPoint, kind: Option<Kind>, site: &Site<'_>) -> Option<Placed<TreeKey>> {
        let mut at = below(seed, Stream::TreeKind, key, self.kinds.iter().map(|k| k.weight).sum());
        let kind = kind.or_else(|| {
            let drawn = self.kinds.iter().find(|k| {
                let here = at < k.weight;
                at = at.saturating_sub(k.weight);
                here
            });
            drawn.copied()
        })?;
        let scale = (1.0 + SIZE_VARY * (2.0 * unit(seed, Stream::TreeSize, key) - 1.0)) * f64::from(SCALE_ONE);
        let xform = kind.about(of(p), 0, scale as u32).ok()?;
        Some(Placed { key, kind: kind.id, base: kind.base, xform, quad: Quad::placed(kind.base, &xform, site.limits).ok()? })
    }
}

/// The plan for the trees `standing`, where everything on `built` stands already.
pub(crate) fn grow(site: &mut Site<'_>, filling: &Filling, built: Vec<Quad>, standing: &[Standing<TreeKey>]) -> Result<Rederived<TreeKey>, CityError> {
    let mut out = Rederived::default();
    let mut there: BTreeMap<TreeKey, (&Standing<TreeKey>, Kind)> = BTreeMap::new();
    let mut left: BTreeSet<ObjectId> = BTreeSet::new();
    let mut order: Vec<&Standing<TreeKey>> = standing.iter().collect();
    order.sort_by_key(|s| (s.key, s.id));
    for s in order {
        let kind = Kind::new(&HouseKind { id: s.kind, footprint: s.footprint, weight: 1 })?;
        there.entry(s.key).or_insert((s, kind));
        left.insert(s.id);
    }
    site.others = Vec::new();
    site.stand(built)?;
    let mut trees = 0;
    for (q, (ground, bounds)) in filling.quarters.iter().zip(&filling.bounds).enumerate() {
        let (grove, Some(style), Some(bounds)) = (&ground.trees, site.plan.styles.get(ground.style), bounds) else { continue };
        let (seed, set_back) = (style.seed, style.set_back);
        // Of one without trees now, only those that stand are looked at.
        let mine = there.range(TreeKey { quarter: ground.id, cell: [i32::MIN; 2] }..=TreeKey { quarter: ground.id, cell: [i32::MAX; 2] });
        let mut keys: BTreeSet<TreeKey> = mine.map(|t| *t.0).collect();
        // Only the cells of blocks the quarter overlaps: however large it is drawn, the work is the town's.
        for block in filling.block_bounds.iter().filter_map(|b| meet(*b, *bounds)).filter(|_| grove.any()) {
            let [xs, ys] = cells(block, grove.side);
            let [across, down] = [&xs, &ys].map(|c| c.end() - c.start() + 1);
            site.meter.charge(usize::try_from(across.saturating_mul(down)).unwrap_or(usize::MAX))?;
            for (x, y) in ys.flat_map(|y| xs.clone().map(move |x| (x, y))) {
                let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else { continue };
                let key = TreeKey { quarter: ground.id, cell: [x, y] };
                if unit(seed, Stream::Tree, key) < grove.share {
                    keys.insert(key);
                }
            }
        }
        for key in keys {
            let held = there.get(&key);
            let at = match grove.point(seed, key) {
                Some(p) if filling.areas.which(p, &mut site.meter)? == Some(q as u32) => p,
                _ => continue,
            };
            if let Some((s, kind)) = held.filter(|(s, _)| changed(&s.by_hand)) {
                left.remove(&s.id);
                let mut now = Placed { key, kind: s.kind, base: s.footprint, xform: s.xform, quad: Quad::placed(s.footprint, &s.xform, site.limits)? };
                if s.by_hand.tombstone {
                    out.keep.push(s.id);
                    continue;
                }
                // One whose kind alone was chosen follows its cell, while it has room there.
                if !stands(&s.by_hand) {
                    match grove.tree(seed, key, at, Some(*kind), site) {
                        Some(t) if clear(site, &t.quad, set_back)? => now = t,
                        _ => out.held.push(s.id),
                    }
                }
                if site.blocked(&now.quad)? {
                    out.in_the_way.push(s.id);
                }
                settle(&mut out, s, &now, site.limits)?;
                continue;
            }
            let fresh = match grove.tree(seed, key, at, None, site) {
                // (In a built-up town most places are taken, which is quicker to see than which ground is enclosed.)
                Some(t) if unit(seed, Stream::Tree, key) < grove.share && clear(site, &t.quad, set_back)? => {
                    filling.blocks.holds(at, &mut site.meter)?.then_some(t)
                }
                _ => None,
            };
            let Some(now) = fresh else { continue };
            trees += 1;
            at_most("trees", trees, MAX_LOTS, MAX_LOTS)?;
            match held {
                Some((s, _)) => {
                    left.remove(&s.id);
                    settle(&mut out, s, &now, site.limits)?;
                }
                None => out.create.push(now.house(site.limits)?),
            }
        }
    }
    for s in standing.iter().filter(|s| left.contains(&s.id)) {
        if changed(&s.by_hand) { &mut out.orphaned } else { &mut out.remove }.push(s.id);
    }
    out.update.sort_by_key(|u| u.0);
    for list in [&mut out.keep, &mut out.remove, &mut out.orphaned, &mut out.held, &mut out.in_the_way] {
        list.sort();
    }
    Ok(out)
}

fn clear(site: &mut Site<'_>, q: &Quad, set_back: f64) -> Result<bool, CityError> {
    let around = site.around(q, set_back, 0)?;
    site.clear(q, set_back, &around)
}

/// The ground `a` and `b` share, if any.
fn meet(a: GridRect, b: GridRect) -> Option<GridRect> {
    let lo = GridPoint::new(a.min().x.max(b.min().x), a.min().y.max(b.min().y));
    let hi = GridPoint::new(a.max().x.min(b.max().x), a.max().y.min(b.max().y));
    (lo.x <= hi.x && lo.y <= hi.y).then(|| GridRect::new(lo, hi))
}

/// The columns and the rows of cells that `r` touches.
fn cells(r: GridRect, side: i64) -> [std::ops::RangeInclusive<i64>; 2] {
    let (lo, hi) = (r.min(), r.max());
    [lo.x.div_euclid(side)..=hi.x.div_euclid(side), lo.y.div_euclid(side)..=hi.y.div_euclid(side)]
}
