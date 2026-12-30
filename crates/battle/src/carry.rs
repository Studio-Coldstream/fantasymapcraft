//! Rooms carried whole: moved, stretched or copied with their walls and openings (D334).
//!
//! What becomes of a wall two rooms share follows one rule: **each room keeps what it had**. A room carried away from another leaves
//! that room its wall, with its id and openings, and takes a wall and openings like them along, under new ids: one door becomes two.
//! Carried against a room, the walls that then run together are one, the other room's, which keeps its id; the openings of both stay,
//! but where two would stand in one place the one that was there does, said. Carried away and back, a room is as it was. Ground another
//! room has is refused ([`BattleError::Overlap`]), as it is to a room being drawn.
//!
//! [`put`] does the same with the rooms of a plan kept from another time or another map.
//!
//! A wall none of whose corners move is not touched, so a room stretched on one side stays one with its neighbours on the others.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, GridRect, MultiPolygon, Polygon, Ring};

use crate::BattleError;
use crate::grid::{checked, length, point_in, ring_segments, strictly_on, twice_area};
use crate::ops::{finish, outline};
use crate::plan::{Editor, Gone, MAX_OPENINGS, Opening, OpeningId, Piece, Plan, Report, RoomId, Said, Wall, WallId, Work, region, take};

/// Where rooms are carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// As far as this, in sub-cells.
    By(GridPoint),
    /// Into this box, in sub-cells, from the one round them (the lines of their walls). Of a room whose walls all run along the grid
    /// the walls on a side that moves go with it and the others stay; any other room is drawn larger or smaller as a whole.
    Box(GridRect),
}

/// What is carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct How {
    /// Whether the rooms stay and others like them are made.
    pub copy: bool,
    /// Whether the freestanding walls and the rooms inside them go along.
    pub inside: bool,
}

/// The plan with rooms carried, what changed, and each room carried with what it is now: itself, or its copy.
pub type Carried = (Plan, Report, Vec<(RoomId, RoomId)>);

/// How a corner goes.
struct Way {
    to: To,
    from: GridRect,
    /// Whether every wall carried runs along the grid.
    square: bool,
}

impl Way {
    fn at(&self, p: GridPoint) -> Result<GridPoint, BattleError> {
        let out = match self.to {
            To::By(by) => GridPoint::new(p.x.saturating_add(by.x), p.y.saturating_add(by.y)),
            To::Box(to) => {
                let axis = |v: i64, (from_lo, from_hi): (i64, i64), (lo, hi): (i64, i64)| {
                    if v == from_lo {
                        lo
                    } else if v == from_hi {
                        hi
                    } else if self.square {
                        v
                    } else {
                        // As far along the box as it was, to the nearest, halves up.
                        let (n, d) = ((i128::from(v) - i128::from(from_lo)) * (i128::from(hi) - i128::from(lo)), i128::from(from_hi) - i128::from(from_lo));
                        lo.saturating_add(i64::try_from((2 * n + d).div_euclid(2 * d.max(1))).unwrap_or(i64::MAX))
                    }
                };
                GridPoint::new(
                    axis(p.x, (self.from.min().x, self.from.max().x), (to.min().x, to.max().x)),
                    axis(p.y, (self.from.min().y, self.from.max().y), (to.min().y, to.max().y)),
                )
            }
        };
        checked(out)
    }

    /// Where an opening on `w`, now from `a` to `b`, begins: as far from the corner that stays; with both or neither moving, at the same
    /// share of the way along.
    fn along(w: &Wall, (a, b): (GridPoint, GridPoint), o: &Opening) -> i64 {
        let (old, new) = (length(w.a, w.b), length(a, b));
        if old == new || w.a == a {
            return o.at;
        }
        if w.b == b {
            return new - (old - o.at);
        }
        let middle = i128::from(2 * o.at + o.width) * i128::from(new);
        i64::try_from((middle - i128::from(o.width) * i128::from(old)).div_euclid(2 * i128::from(old.max(1)))).unwrap_or(o.at)
    }
}

/// `rooms` and, `with` those, every room that lies inside the outline of one of them.
fn chosen(plan: &Plan, rooms: &[RoomId], ground: &BTreeMap<RoomId, MultiPolygon>, with: bool, work: &mut Work) -> Result<BTreeSet<RoomId>, BattleError> {
    let mut set = BTreeSet::new();
    for &r in rooms {
        if !plan.rooms.contains_key(&r) {
            return Err(BattleError::Missing { what: "room", id: r.0 });
        }
        set.insert(r);
    }
    if !with {
        return Ok(set);
    }
    let outlines: Vec<Vec<GridPoint>> =
        set.iter().filter_map(|r| ground.get(r)).flat_map(|g| g.polygons()).filter(|p| !p.holes().is_empty()).map(|p| p.outer().points().to_vec()).collect();
    for (&r, g) in ground.iter().filter(|(r, _)| !rooms.contains(r)) {
        for ring in &outlines {
            let corners: Vec<GridPoint> = g.polygons().iter().flat_map(|p| p.outer().points().iter().copied()).collect();
            work.charge(corners.len().saturating_mul(ring.len()))?;
            if corners.iter().all(|&p| strictly_in(ring, p)) {
                set.insert(r);
                break;
            }
        }
    }
    Ok(set)
}

/// Whether `p` lies inside `ring` and not on it.
fn strictly_in(ring: &[GridPoint], p: GridPoint) -> bool {
    !ring_segments(ring).iter().any(|&(a, b)| p == a || strictly_on(a, b, p)) && point_in(&[ring], p)
}

/// The ground of every room of `plan`.
fn grounds(plan: &Plan, work: &mut Work) -> Result<BTreeMap<RoomId, MultiPolygon>, BattleError> {
    let cycles = plan.cycles_within(work)?;
    work.charge(plan.rooms.len().saturating_mul(cycles.len()).saturating_mul(2))?;
    plan.rooms.keys().map(|&r| Ok((r, region(&cycles, r)?))).collect()
}

/// Carries `rooms` (see the [module](self) docs). Refused with [`BattleError::Unchanged`] where nothing would move.
pub fn carry(plan: &Plan, rooms: &[RoomId], to: To, how: How) -> Result<Carried, BattleError> {
    carry_from(plan, None, rooms, to, how)
}

/// Puts every room of `from`, a plan of its own, into `plan`, `by` from where they are there, with what freestanding walls are in them.
pub fn put(plan: &Plan, from: &Plan, by: GridPoint) -> Result<Carried, BattleError> {
    let rooms: Vec<RoomId> = from.rooms.keys().copied().collect();
    carry_from(plan, Some(from), &rooms, To::By(by), How { copy: true, inside: true })
}

/// `rooms` of `plan` on a plan of their own, where they are, with what [`How::inside`] says goes along when `inside`; each with what it is
/// there.
pub fn alone(plan: &Plan, rooms: &[RoomId], inside: bool) -> Result<Carried, BattleError> {
    carry_from(&Plan::new(), Some(plan), rooms, To::By(GridPoint::new(0, 0)), How { copy: true, inside })
}

fn carry_from(into: &Plan, kept: Option<&Plan>, rooms: &[RoomId], to: To, how: How) -> Result<Carried, BattleError> {
    let mut work = Work::new();
    // Where the rooms are taken from; the same plan, unless it is one put in.
    let plan = kept.unwrap_or(into);
    let ground = grounds(plan, &mut work)?;
    let set = chosen(plan, rooms, &ground, how.inside, &mut work)?;
    let mine: Vec<&Polygon> = set.iter().filter_map(|r| ground.get(r)).flat_map(|g| g.polygons()).collect();
    let Some(from) = mine.iter().map(|p| p.outer().bounds()).reduce(GridRect::union) else { return Err(BattleError::Unchanged) };
    let of = |r: Option<RoomId>| r.is_some_and(|r| set.contains(&r));
    work.charge(2 * plan.walls.len())?;
    let square = plan.walls.values().filter(|w| of(w.left) || of(w.right)).all(|w| w.a.x == w.b.x || w.a.y == w.b.y);
    let way = Way { to, from, square };

    // Where the ground goes: as simple an outline as it was, and nobody else's.
    let limits = Limits::default();
    let mut there = Vec::new();
    let mut moves = how.copy;
    for p in &mine {
        let mut rings = Vec::new();
        for ring in p.rings() {
            let points = ring.points().iter().map(|&q| way.at(q)).collect::<Result<Vec<_>, _>>()?;
            moves |= points != ring.points();
            if matches!(to, To::Box(_)) {
                outline(&points, &mut work)?;
                if twice_area(&points).signum() != twice_area(ring.points()).signum() {
                    return Err(BattleError::NotSimple);
                }
            }
            rings.push(Ring::new(points, &limits)?);
        }
        let mut rings = rings.into_iter();
        there.extend(rings.next().map(|outer| Polygon::new(outer, rings)));
    }
    if !moves {
        return Err(BattleError::Unchanged);
    }
    let others = match kept {
        None => MultiPolygon::new(ground.iter().filter(|(r, _)| how.copy || !set.contains(r)).flat_map(|(_, g)| g.polygons().to_vec())),
        Some(_) => MultiPolygon::new(grounds(into, &mut work)?.into_values().flat_map(|g| g.polygons().to_vec())),
    };
    let there = MultiPolygon::new(there);
    let corners = |m: &MultiPolygon| m.rings().map(|r| r.points().len()).sum::<usize>();
    work.charge(corners(&there).saturating_mul(1 + corners(&others)))?;
    let shared = |a: &MultiPolygon, b: &MultiPolygon| -> Result<bool, BattleError> {
        Ok(!a.is_empty() && !b.is_empty() && fantasymapcraft_geom::boolean(a, b, BoolOp::Intersection, &limits, &BooleanBudget::default())?.twice_area() > 0)
    };
    if shared(&there, &others)? {
        return Err(BattleError::Overlap);
    }

    let here: Vec<Vec<&[GridPoint]>> = mine.iter().map(|p| p.rings().map(Ring::points).collect()).collect();
    let mut ed = Editor::with_work(into, work)?;
    // The plan as the openings stood on it, the walls made here among it where those they are like stand.
    let mut base = into.clone();
    let mut now: BTreeMap<RoomId, RoomId> = set.iter().map(|&r| (r, r)).collect();
    if how.copy {
        for (&r, to) in &mut now {
            *to = RoomId(take(&mut ed.plan.next_room, "rooms")?);
            if let Some(&room) = plan.rooms.get(&r) {
                ed.plan.rooms.insert(*to, room);
                if let Some(item) = plan.room_drawings.get(&r).cloned() {
                    ed.plan.room_drawings.insert(*to, item);
                }
            }
            ed.rep.rooms_new.push(*to);
        }
    }
    let named = |r: Option<RoomId>| r.and_then(|r| now.get(&r)).copied();
    let mut hosted: BTreeMap<WallId, Vec<OpeningId>> = BTreeMap::new();
    for (&id, o) in &plan.openings {
        hosted.entry(o.host).or_default().push(id);
    }
    let mut pieces = Vec::new();
    let mut carried: BTreeSet<OpeningId> = BTreeSet::new();
    for (&id, w) in &plan.walls {
        let (left, right) = (of(w.left), of(w.right));
        if !left && !right {
            let middle = |r: &Vec<&[GridPoint]>| r.first().is_some_and(|outer| strictly_in(outer, w.a) && strictly_in(outer, w.b));
            ed.work.charge(here.iter().flatten().map(|r| 2 * r.len()).sum())?;
            if !how.inside || w.left.is_some() || w.right.is_some() || !here.iter().any(middle) {
                continue;
            }
        }
        let (a, b) = (way.at(w.a)?, way.at(w.b)?);
        if !how.copy && (a, b) == (w.a, w.b) {
            continue;
        }
        let stays = (!left && w.left.is_some()) || (!right && w.right.is_some());
        let made = how.copy || stays;
        let wall = if made {
            let new = WallId(take(&mut ed.plan.next_wall, "walls")?);
            base.walls.insert(new, *w);
            if let Some(item) = plan.wall_drawings.get(&id).cloned() {
                ed.plan.wall_drawings.insert(new, item.clone());
                base.wall_drawings.insert(new, item);
            }
            ed.rep.added.push(new);
            new
        } else {
            ed.lift(id);
            ed.rep.moved.push(id);
            id
        };
        if stays
            && !how.copy
            && let Some(kept) = ed.plan.walls.get_mut(&id)
        {
            (kept.left, kept.right) = (w.left.filter(|_| !left), w.right.filter(|_| !right));
        }
        let support = match to {
            To::By(_) => (way.at(w.support.0)?, way.at(w.support.1)?),
            To::Box(_) => (a, b),
        };
        ed.turned.insert(wall, (a, b));
        for &oid in hosted.get(&id).into_iter().flatten() {
            let Some(o) = plan.openings.get(&oid).copied() else { continue };
            let o = Opening { host: wall, at: Way::along(w, (a, b), &o), ..o };
            let oid = if made { OpeningId(take(&mut ed.plan.next_opening, "openings")?) } else { oid };
            ed.plan.openings.insert(oid, o);
            carried.insert(oid);
        }
        pieces.push(Piece {
            blocks: w.blocks,
            id: Some(wall),
            support,
            // The other room's wall is still the one that was drawn freestanding there.
            ..Piece::new(a, b, w.style, named(w.left), named(w.right), w.free && !(stays && !how.copy))
        });
    }
    ed.insert(pieces)?;
    let (mut plan, mut rep) = finish(ed, &base).map_err(|e| if e == BattleError::Folds { BattleError::Overlap } else { e })?;
    settle(&mut plan, &mut rep, &carried);
    if plan.openings.len() > MAX_OPENINGS {
        return Err(BattleError::TooBig { what: "openings", max: MAX_OPENINGS });
    }
    Ok((plan, rep, now.into_iter().collect()))
}

/// Of openings that came to stand in one place on one wall, a `carried` one goes: unsaid where the one there is just like it, so they are
/// one again, else said.
fn settle(plan: &mut Plan, rep: &mut Report, carried: &BTreeSet<OpeningId>) {
    let mut there: BTreeMap<WallId, Vec<Opening>> = BTreeMap::new();
    for (_, &o) in plan.openings.iter().filter(|(id, _)| !carried.contains(id)) {
        there.entry(o.host).or_default().push(o);
    }
    for &id in carried {
        let Some(o) = plan.openings.get(&id).copied() else { continue };
        let met = there.get(&o.host).into_iter().flatten().find(|t| o.at < t.at + t.width && t.at < o.at + o.width);
        if let Some(t) = met {
            plan.openings.remove(&id);
            rep.said.retain(|s| !matches!(s, Said::OpeningClamped { opening } if *opening == id));
            if (t.at, t.width, t.kind, t.state, t.faces) != (o.at, o.width, o.kind, o.state, o.faces) {
                rep.said.push(Said::OpeningGone { opening: id, why: Gone::InTheWay });
            }
        }
    }
}
