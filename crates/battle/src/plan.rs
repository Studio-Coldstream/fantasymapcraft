//! The wall plan (model A, HP-10 decision D-m): a planar arrangement of straight walls on the grid. Walls are
//! its edges, each with a stable id; rooms are its faces, named by the walls round them (a room's id on the
//! side of each wall it lies on). Walls meet only at their ends: no two cross, overlap or touch one another
//! inside, which [`Plan::check`] states and every operation keeps.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};

use crate::BattleError;
use crate::grid::{Meet, cross, dot, length, meet, point_in, strictly_on, twice_area};
use crate::snap::{Course, hot_pixels, route};

/// A wall's id. Kept through every edit that leaves the wall (the id rules are in the crate documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WallId(pub u64);

/// A room's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoomId(pub u64);

/// An opening's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpeningId(pub u64);

/// A wall's style, the caller's number for it. It follows the wall's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Style(pub u32);

/// One straight wall from `a` to `b`, in sub-cells. `left` is the room on the side where
/// `cross(a, b, p) > 0`, `right` the one on the other. The wall is drawn centred on this line (decision D-t).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Wall {
    pub a: GridPoint,
    pub b: GridPoint,
    pub style: Style,
    pub left: Option<RoomId>,
    pub right: Option<RoomId>,
    /// Drawn on its own, as a freestanding wall: it stays when no room is beside it. A freestanding wall
    /// splits no room (decision D-f).
    pub free: bool,
    /// Whether it blocks sight, light and movement (HP-10's blocker flag; every wall a room is drawn with does). It
    /// follows the wall's id, as its style does.
    pub blocks: bool,
    /// The line it was drawn along, kept by every part it is split into and changed only when a corner of it is
    /// moved by hand: its corners are snapped to stay within half a sub-cell of it on each axis
    /// ([`crate::snap`]).
    pub support: (GridPoint, GridPoint),
}

/// A room: the faces of the plan whose walls name it, with its floor (the caller's number for a fill).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Room {
    pub floor: u32,
}

/// What an opening is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpeningKind {
    Door,
    DoubleDoor,
    SecretDoor,
    Window,
    Arch,
    Portcullis,
}

/// Whether an opening stands open, shut or locked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OpeningState {
    #[default]
    Closed,
    Open,
    Locked,
}

/// A side of a wall, looking from its start to its end; `Left` is [`Wall::left`]'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

/// An opening on a wall: `at` sub-cells from the wall's start (`a`), `width` wide, along it (decision D-a).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Opening {
    pub host: WallId,
    pub at: i64,
    pub width: i64,
    pub kind: OpeningKind,
    pub state: OpeningState,
    /// The side of its wall it faces, when that was chosen ([`Opening::facing`]).
    pub faces: Option<Side>,
}

impl Opening {
    /// The side of `host`, its wall, it faces: the one chosen, else the room on the left, else the right.
    pub fn facing(&self, host: &Wall) -> Side {
        self.faces.unwrap_or(if host.left.is_some() { Side::Left } else { Side::Right })
    }
}

/// Why an opening went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// Its wall was taken away (decision D-h, proposal: it goes, the result says so, undo brings it back).
    HostRemoved,
    /// Its wall became shorter than it is wide.
    TooShort,
    /// Another stood where it would have come to stand ([`crate::carry`]).
    InTheWay,
}

/// What the result of an operation tells the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    OpeningGone {
        opening: OpeningId,
        why: Gone,
    },
    /// The opening was moved along its wall to stay on it.
    OpeningClamped {
        opening: OpeningId,
    },
}

/// What an operation did to ids, so a caller (and the tests) can follow every wall.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// New walls, from nothing.
    pub added: Vec<WallId>,
    /// `(parent, child)`: the child was cut off the parent's far part; the parent kept the part at its start.
    pub split: Vec<(WallId, WallId)>,
    /// `(kept, gone)`: two walls in line became one, which kept the lower id.
    pub joined: Vec<(WallId, WallId)>,
    /// `(wall, from)`: a stretch of `from` (moved, or bent by a snapped crossing) came to lie along `wall`,
    /// which took it. `from` is gone if the plan no longer has it.
    pub absorbed: Vec<(WallId, WallId)>,
    /// Walls taken away.
    pub removed: Vec<WallId>,
    /// Walls with an end moved.
    pub moved: Vec<WallId>,
    pub restyled: Vec<WallId>,
    pub rooms_new: Vec<RoomId>,
    pub rooms_gone: Vec<RoomId>,
    /// The opening placed.
    pub placed: Option<OpeningId>,
    /// The room whose floor a joined room took; none when the caller chose the floor.
    pub floor_from: Option<RoomId>,
    pub said: Vec<Said>,
    /// Crossings that snap rounding should have left none of, snapped on their own (each may bend a wall out of
    /// the band of its support). Zero unless the rounding has a fault.
    pub stray_crossings: u32,
}

/// A wall plan: walls, rooms and openings, with the next free ids. A value: every operation returns a new
/// plan, so undo is the plan before, bit for bit.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Plan {
    pub(crate) walls: BTreeMap<WallId, Wall>,
    pub(crate) rooms: BTreeMap<RoomId, Room>,
    pub(crate) openings: BTreeMap<OpeningId, Opening>,
    pub(crate) wall_drawings: BTreeMap<WallId, fantasymapcraft_doc::PackItemRef>,
    pub(crate) room_drawings: BTreeMap<RoomId, fantasymapcraft_doc::PackItemRef>,
    pub(crate) next_wall: u64,
    pub(crate) next_room: u64,
    pub(crate) next_opening: u64,
}

/// The most work one operation may do, in steps: one step is one comparison of two walls, one wall walked round
/// a face or one corner tested against a ring. Every loop of an operation that grows with the plan charges it,
/// so an operation ends, refused, after a bounded time (about a quarter of a second on the desktop).
pub const WORK_MAX: u64 = 40_000_000;

/// The most walls a plan may have, and the most openings: an operation that would leave more is refused.
pub const MAX_WALLS: usize = 4096;
pub const MAX_OPENINGS: usize = 1024;

/// The work done so far by one operation, against [`WORK_MAX`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Work {
    spent: u64,
}

impl Work {
    pub(crate) fn new() -> Work {
        Work { spent: 0 }
    }

    /// `n` more steps, refused past [`WORK_MAX`].
    pub(crate) fn charge(&mut self, n: usize) -> Result<(), BattleError> {
        self.spent = self.spent.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        if self.spent > WORK_MAX { Err(BattleError::TooMuchWork { max: WORK_MAX }) } else { Ok(()) }
    }

    pub(crate) fn refusal() -> BattleError {
        BattleError::TooMuchWork { max: WORK_MAX }
    }
}

/// A closed walk round one face, its half-walls in order: `(wall, forward)`, forward meaning from `a` to `b`.
#[derive(Clone, Debug)]
pub(crate) struct Cycle {
    pub halves: Vec<(WallId, bool)>,
    pub points: Vec<GridPoint>,
    pub area2: i128,
    pub label: Option<RoomId>,
    /// The cycle whose face holds this one, for a cycle of zero or negative area (a hole, or the outside of a
    /// group of walls).
    pub within: Option<usize>,
}

impl Plan {
    pub fn new() -> Plan {
        Plan { next_wall: 1, next_room: 1, next_opening: 1, ..Plan::default() }
    }

    pub fn walls(&self) -> &BTreeMap<WallId, Wall> {
        &self.walls
    }

    pub fn rooms(&self) -> &BTreeMap<RoomId, Room> {
        &self.rooms
    }

    pub fn openings(&self) -> &BTreeMap<OpeningId, Opening> {
        &self.openings
    }

    /// The walls' cycles: every closed walk round a face of the walls beside a room (freestanding walls
    /// beside none are left out: they split no room), each with the room on its left, which must be one room
    /// or none all round ([`BattleError::Folds`] otherwise).
    pub(crate) fn cycles(&self) -> Result<Vec<Cycle>, BattleError> {
        self.cycles_within(&mut Work::new())
    }

    pub(crate) fn cycles_within(&self, work: &mut Work) -> Result<Vec<Cycle>, BattleError> {
        work.charge(4 * self.walls.len())?;
        // Outgoing half-walls at each corner, counter-clockwise.
        let mut out: BTreeMap<GridPoint, Vec<(GridPoint, WallId, bool)>> = BTreeMap::new();
        for (&id, w) in self.walls.iter().filter(|(_, w)| w.left.is_some() || w.right.is_some()) {
            out.entry(w.a).or_default().push((w.b, id, true));
            out.entry(w.b).or_default().push((w.a, id, false));
        }
        for (&at, list) in out.iter_mut() {
            list.sort_by(|p, q| angle_order(at, p.0, q.0));
        }
        let label = |id: WallId, forward: bool| self.walls.get(&id).and_then(|w| if forward { w.left } else { w.right });
        let mut seen: BTreeSet<(WallId, bool)> = BTreeSet::new();
        let mut cycles = Vec::new();
        let halves: Vec<(WallId, bool)> =
            self.walls.iter().filter(|(_, w)| w.left.is_some() || w.right.is_some()).flat_map(|(&id, _)| [(id, true), (id, false)]).collect();
        let limit = halves.len() + 1;
        for start in halves {
            if seen.contains(&start) {
                continue;
            }
            let mut cycle = Cycle { halves: Vec::new(), points: Vec::new(), area2: 0, label: label(start.0, start.1), within: None };
            let mut h = start;
            loop {
                if !seen.insert(h) || cycle.halves.len() > limit {
                    return Err(BattleError::Folds);
                }
                let Some(w) = self.walls.get(&h.0) else { return Err(BattleError::Folds) };
                let (from, to) = if h.1 { (w.a, w.b) } else { (w.b, w.a) };
                if label(h.0, h.1) != cycle.label {
                    return Err(BattleError::Folds);
                }
                cycle.halves.push(h);
                cycle.points.push(from);
                // The next half-wall round the face: at `to`, the one just clockwise of the way back.
                let Some(list) = out.get(&to) else { return Err(BattleError::Folds) };
                work.charge(list.len())?;
                let Some(back) = list.iter().position(|&(_, id, f)| id == h.0 && f != h.1) else { return Err(BattleError::Folds) };
                let Some(&(_, id, f)) = list.get((back + list.len() - 1) % list.len()) else { return Err(BattleError::Folds) };
                h = (id, f);
                if h == start {
                    break;
                }
            }
            cycle.area2 = twice_area(&cycle.points);
            cycles.push(cycle);
        }
        // Which face each hole lies in: the smallest cycle of positive area, among walls not joined to it,
        // round one of its corners.
        let mut group: BTreeMap<GridPoint, GridPoint> = BTreeMap::new();
        for w in self.walls.values().filter(|w| w.left.is_some() || w.right.is_some()) {
            let (ra, rb) = (root(&mut group, w.a, work)?, root(&mut group, w.b, work)?);
            if ra != rb {
                group.insert(ra.max(rb), ra.min(rb));
            }
        }
        let mut groups: Vec<Option<GridPoint>> = Vec::with_capacity(cycles.len());
        for c in &cycles {
            groups.push(match c.points.first() {
                Some(&p) => Some(root(&mut group, p, work)?),
                None => None,
            });
        }
        for i in 0..cycles.len() {
            let Some(c) = cycles.get(i) else { continue };
            if c.area2 > 0 {
                continue;
            }
            let Some(&p) = c.points.first() else { continue };
            let mut best: Option<(i128, usize)> = None;
            work.charge(cycles.len())?;
            for (j, o) in cycles.iter().enumerate() {
                if o.area2 <= 0 || groups.get(j) == groups.get(i) || best.is_some_and(|(a, _)| a <= o.area2) {
                    continue;
                }
                work.charge(o.points.len())?;
                if point_in(&[o.points.as_slice()], p) {
                    best = Some((o.area2, j));
                }
            }
            let within = best.map(|(_, j)| j);
            let outside = within.and_then(|j| cycles.get(j)).and_then(|o| o.label);
            if outside != c.label {
                return Err(BattleError::Folds);
            }
            if let Some(c) = cycles.get_mut(i) {
                c.within = within;
            }
        }
        Ok(cycles)
    }

    /// The ground of `room` as `geom`'s region, in sub-cells.
    pub fn room_region(&self, room: RoomId) -> Result<MultiPolygon, BattleError> {
        let cycles = self.cycles()?;
        region(&cycles, room)
    }

    /// The ground of every room together, charged to `work`.
    pub(crate) fn all_rooms_within(&self, work: &mut Work) -> Result<MultiPolygon, BattleError> {
        let cycles = self.cycles_within(work)?;
        // Each room's faces and holes are looked for among the cycles.
        work.charge(self.rooms.len().saturating_mul(cycles.len()).saturating_mul(2))?;
        let mut all = Vec::new();
        for &room in self.rooms.keys() {
            all.extend(region(&cycles, room)?.polygons().iter().cloned());
        }
        Ok(MultiPolygon::new(all))
    }

    /// The plan's invariants, each a refusal when it does not hold:
    /// - every wall has two different ends, and bounds a room or stands free; no wall has one room on both sides;
    /// - no two walls cross, overlap or touch but at their ends (the arrangement is planar);
    /// - round every face the walls name one room or none, and each room is exactly one face (with any holes);
    /// - every opening lies on its wall with its whole width.
    pub fn check(&self) -> Result<(), BattleError> {
        self.check_within(&mut Work::new())
    }

    pub(crate) fn check_within(&self, work: &mut Work) -> Result<(), BattleError> {
        if self.walls.len() > MAX_WALLS {
            return Err(BattleError::TooBig { what: "walls", max: MAX_WALLS });
        }
        if self.openings.len() > MAX_OPENINGS {
            return Err(BattleError::TooBig { what: "openings", max: MAX_OPENINGS });
        }
        work.charge(self.walls.len())?;
        for w in self.walls.values() {
            if w.a == w.b || (w.left.is_none() && w.right.is_none() && !w.free) || (w.left.is_some() && w.left == w.right) {
                return Err(BattleError::Folds);
            }
            for r in [w.left, w.right].into_iter().flatten() {
                if !self.rooms.contains_key(&r) {
                    return Err(BattleError::Missing { what: "room", id: r.0 });
                }
            }
        }
        self.check_planar(work)?;
        let cycles = self.cycles_within(work)?;
        let mut faces: BTreeMap<RoomId, usize> = BTreeMap::new();
        for c in cycles.iter().filter(|c| c.area2 > 0) {
            if let Some(r) = c.label {
                *faces.entry(r).or_default() += 1;
            }
        }
        if self.rooms.keys().any(|r| faces.get(r) != Some(&1)) {
            return Err(BattleError::Folds);
        }
        work.charge(self.openings.len())?;
        for (id, o) in &self.openings {
            let Some(w) = self.walls.get(&o.host) else { return Err(BattleError::Missing { what: "wall of an opening", id: id.0 }) };
            if o.width <= 0 || o.at < 0 || o.at.saturating_add(o.width) > length(w.a, w.b) {
                return Err(BattleError::TooWide { width: o.width, length: length(w.a, w.b) });
            }
        }
        Ok(())
    }

    /// That no two walls meet but at their ends: a sweep over the walls sorted by their left end, each
    /// compared with those whose span along x overlaps it.
    pub(crate) fn check_planar(&self, work: &mut Work) -> Result<(), BattleError> {
        let mut spans: Vec<(i64, i64, WallId)> = self.walls.iter().map(|(&id, w)| (w.a.x.min(w.b.x), w.a.x.max(w.b.x), id)).collect();
        spans.sort_unstable();
        for (i, &(_, hi, id)) in spans.iter().enumerate() {
            let Some(w) = self.walls.get(&id) else { continue };
            for &(lo2, _, other) in spans.iter().skip(i + 1) {
                if lo2 > hi {
                    break;
                }
                work.charge(1)?;
                let Some(v) = self.walls.get(&other) else { continue };
                if meet(w.a, w.b, v.a, v.b) != Meet::Apart || (w.a == v.a && w.b == v.b) || (w.a == v.b && w.b == v.a) {
                    return Err(BattleError::Folds);
                }
            }
        }
        Ok(())
    }
}

/// `room`'s region in `geom`'s form, from `cycles`.
pub(crate) fn region(cycles: &[Cycle], room: RoomId) -> Result<MultiPolygon, BattleError> {
    region_scaled(cycles, room, 1)
}

/// [`region`] with every point `scale` times as far from the origin.
pub(crate) fn region_scaled(cycles: &[Cycle], room: RoomId, scale: i64) -> Result<MultiPolygon, BattleError> {
    let limits = Limits::default();
    let ring = |c: &Cycle| -> Result<Ring, BattleError> {
        let points = c.points.iter().map(|p| scaled(*p, scale)).collect::<Result<Vec<_>, _>>()?;
        Ok(Ring::new(points, &limits)?)
    };
    let mut polygons = Vec::new();
    for (i, c) in cycles.iter().enumerate() {
        if c.area2 > 0 && c.label == Some(room) {
            let holes: Result<Vec<Ring>, _> = cycles.iter().filter(|h| h.within == Some(i)).map(ring).collect();
            polygons.push(Polygon::new(ring(c)?, holes?));
        }
    }
    Ok(MultiPolygon::new(polygons))
}

/// `p` `scale` times as far from the origin, refused where that overflows.
pub(crate) fn scaled(p: GridPoint, scale: i64) -> Result<GridPoint, BattleError> {
    match (p.x.checked_mul(scale), p.y.checked_mul(scale)) {
        (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
        _ => Err(BattleError::Coordinate { x: p.x, y: p.y }),
    }
}

/// The id `next` holds, `next` moved on past it: refused ([`BattleError::Exhausted`]) when that would pass
/// `doc`'s [`fantasymapcraft_doc::wall_plan::MAX_PLAN_ID`], so no id is ever made twice, none wraps round and the plan
/// stays storable (a stored plan may hold any counter `doc` admits).
pub(crate) fn take(next: &mut u64, what: &'static str) -> Result<u64, BattleError> {
    let id = *next;
    *next = id.checked_add(1).filter(|n| *n <= fantasymapcraft_doc::wall_plan::MAX_PLAN_ID).ok_or(BattleError::Exhausted { what })?;
    Ok(id)
}

/// The root of `p` in the union-find `group`, each step up charged to `work`; the path walked is pointed at the root
/// after, so a later walk from it is one step.
fn root(group: &mut BTreeMap<GridPoint, GridPoint>, p: GridPoint, work: &mut Work) -> Result<GridPoint, BattleError> {
    let mut r = p;
    while let Some(&up) = group.get(&r) {
        if up == r {
            break;
        }
        work.charge(1)?;
        r = up;
    }
    let mut at = p;
    while at != r {
        work.charge(1)?;
        match group.insert(at, r) {
            Some(up) => at = up,
            None => break,
        }
    }
    Ok(r)
}

/// Directions from `o` to `p` and to `q` in counter-clockwise order from +x, exactly.
fn angle_order(o: GridPoint, p: GridPoint, q: GridPoint) -> std::cmp::Ordering {
    let half = |t: GridPoint| {
        let (dx, dy) = (t.x - o.x, t.y - o.y);
        u8::from(!(dy > 0 || (dy == 0 && dx > 0)))
    };
    half(p).cmp(&half(q)).then_with(|| 0.cmp(&cross(o, p, q)))
}

/// A stretch of wall on its way into the plan.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub a: GridPoint,
    pub b: GridPoint,
    /// Its id, when it is (the start of) a wall already in the plan.
    pub id: Option<WallId>,
    /// The wall it was cut from, for the report.
    pub parent: Option<WallId>,
    pub style: Style,
    pub left: Option<RoomId>,
    pub right: Option<RoomId>,
    pub free: bool,
    pub blocks: bool,
    pub temp: bool,
    pub support: (GridPoint, GridPoint),
}

impl Piece {
    pub fn new(a: GridPoint, b: GridPoint, style: Style, left: Option<RoomId>, right: Option<RoomId>, free: bool) -> Piece {
        Piece { a, b, id: None, parent: None, style, left, right, free, blocks: true, temp: false, support: (a, b) }
    }

    fn of(id: WallId, w: &Wall, temp: bool) -> Piece {
        Piece {
            a: w.a,
            b: w.b,
            id: Some(id),
            parent: None,
            style: w.style,
            left: w.left,
            right: w.right,
            free: w.free,
            blocks: w.blocks,
            temp,
            support: w.support,
        }
    }

    /// Cut at `q`: the part at the start keeps the id; the other is new, cut from it.
    fn cut(self, q: GridPoint) -> (Piece, Piece) {
        let first = Piece { b: q, ..self };
        let second = Piece { a: q, id: None, parent: self.id.or(self.parent), ..self };
        (first, second)
    }
}

/// One operation under way: the plan being changed, what it reports, and the walls drawn for it alone (a cut's
/// or a split's line), which it labels and then keeps or takes away.
pub(crate) struct Editor {
    pub plan: Plan,
    pub rep: Report,
    pub temp: BTreeSet<WallId>,
    /// Walls whose corner was moved by hand, with the line each now runs along from its start to its end.
    pub turned: BTreeMap<WallId, (GridPoint, GridPoint)>,
    /// The operation's one allowance, from its start.
    pub work: Work,
    /// The rooms the operation sets out to remove (a deleted room, the one merged away, the one cut): any other
    /// that loses its ground refuses it.
    pub may_go: BTreeSet<RoomId>,
}

impl Editor {
    pub fn new(plan: &Plan) -> Result<Editor, BattleError> {
        Editor::with_work(plan, Work::new())
    }

    /// An editor that goes on with the allowance `work` the operation began with.
    /// Charges the copy of the plan first.
    pub fn with_work(plan: &Plan, mut work: Work) -> Result<Editor, BattleError> {
        work.charge(1 + plan.walls.len() + plan.rooms.len() + plan.openings.len())?;
        Ok(Editor { plan: plan.clone(), rep: Report::default(), temp: BTreeSet::new(), turned: BTreeMap::new(), work, may_go: BTreeSet::new() })
    }

    fn fresh(&mut self) -> Result<WallId, BattleError> {
        Ok(WallId(take(&mut self.plan.next_wall, "walls")?))
    }

    /// A wall back as a piece to insert again, out of the plan for now (a corner moved).
    pub fn lift(&mut self, id: WallId) -> Option<Piece> {
        let w = self.plan.walls.remove(&id)?;
        let temp = self.temp.remove(&id);
        Some(Piece::of(id, &w, temp))
    }

    /// `work` into the plan, keeping it planar: each piece is cut where it meets a wall, and a wall it crosses
    /// is cut too, at the crossing snapped to the grid ([`crate::grid::snap`]); a stretch where it runs along a
    /// wall is that wall, which takes its rooms and its being freestanding (and keeps its own id and style).
    /// Refused with [`BattleError::Overlap`] where that would give one side of a wall two rooms.
    pub fn insert(&mut self, work: Vec<Piece>) -> Result<(), BattleError> {
        let mut work = self.round(work)?;
        work.reverse();
        while let Some(p) = work.pop() {
            // Each piece is compared with every wall.
            self.work.charge(1 + self.plan.walls.len())?;
            if p.a == p.b {
                if let Some(id) = p.id {
                    self.rep.removed.push(id);
                }
                continue;
            }
            let hit = self.plan.walls.iter().find_map(|(&id, w)| match meet(p.a, p.b, w.a, w.b) {
                Meet::Apart => None,
                m => Some((id, *w, m)),
            });
            let Some((id, w, m)) = hit else {
                self.place(p)?;
                continue;
            };
            match m {
                Meet::Apart => self.place(p)?,
                Meet::EndOfFirst(q) => {
                    // An end of the piece lies inside the wall: the wall is cut there, in line.
                    self.split_in_place(id, &[q])?;
                    work.push(p);
                }
                Meet::EndOfSecond(q) => {
                    let (x, y) = p.cut(q);
                    work.push(y);
                    work.push(x);
                }
                Meet::Cross(s) => {
                    self.rep.stray_crossings += 1;
                    let mut cut = false;
                    if s != w.a
                        && s != w.b
                        && let Some(lifted) = self.lift(id)
                    {
                        let (x, y) = lifted.cut(s);
                        work.push(y);
                        work.push(x);
                        cut = true;
                    }
                    if s != p.a && s != p.b {
                        let (x, y) = p.cut(s);
                        work.push(y);
                        work.push(x);
                        cut = true;
                    } else {
                        work.push(p);
                    }
                    if !cut {
                        return Err(Work::refusal());
                    }
                }
                Meet::Overlap(u, v) => {
                    let core = self.split_in_place(id, &[u, v])?.into_iter().find(|&(_, a, b)| (a == u && b == v) || (a == v && b == u));
                    let Some((core, _, _)) = core else { return Err(Work::refusal()) };
                    let (pre, rest) = if p.a != u {
                        let (x, y) = p.cut(u);
                        (Some(x), y)
                    } else {
                        (None, p)
                    };
                    let (mid, post) = if rest.b != v {
                        let (x, y) = rest.cut(v);
                        (x, Some(y))
                    } else {
                        (rest, None)
                    };
                    self.merge_into(core, &mid)?;
                    if let Some(from) = mid.id.or(mid.parent) {
                        self.rep.absorbed.push((core, from));
                    }
                    work.extend(post);
                    work.extend(pre);
                }
            }
        }
        Ok(())
    }

    /// Snap rounding ([`crate::snap`]) of `work` with the plan's walls: every course routed through the hot
    /// pixels it passes. Walls of the plan rerouted are taken out and come back as parts (the first keeping the
    /// id); the pieces of `work` come back as their parts.
    fn round(&mut self, work: Vec<Piece>) -> Result<Vec<Piece>, BattleError> {
        self.work.charge(2 * (self.plan.walls.len() + work.len()))?;
        let course = |a, b, support| Course { a, b, support };
        let mut courses: Vec<Course> = self.plan.walls.values().map(|w| course(w.a, w.b, w.support)).collect();
        courses.extend(work.iter().filter(|p| p.a != p.b).map(|p| course(p.a, p.b, p.support)));
        let hot = hot_pixels(&courses, &mut self.work)?;
        let mut out = Vec::with_capacity(work.len());
        let mut rerouted: Vec<(WallId, Vec<GridPoint>)> = Vec::new();
        for (&id, w) in &self.plan.walls {
            let via = route(&course(w.a, w.b, w.support), &hot, &mut self.work)?;
            if !via.is_empty() {
                rerouted.push((id, via));
            }
        }
        for (id, via) in rerouted {
            if let Some(p) = self.lift(id) {
                out.extend(through(p, &via));
            }
        }
        for p in work {
            if p.a == p.b {
                out.push(p);
                continue;
            }
            let via = route(&course(p.a, p.b, p.support), &hot, &mut self.work)?;
            out.extend(through(p, &via));
        }
        Ok(out)
    }

    /// `p` as a wall of the plan.
    fn place(&mut self, p: Piece) -> Result<(), BattleError> {
        let id = match p.id {
            Some(id) => id,
            None => {
                let id = self.fresh()?;
                match p.parent {
                    Some(parent) => {
                        if let Some(item) = self.plan.wall_drawings.get(&parent).cloned() {
                            self.plan.wall_drawings.insert(id, item);
                        }
                        self.rep.split.push((parent, id));
                    }
                    None => self.rep.added.push(id),
                }
                id
            }
        };
        if p.temp {
            self.temp.insert(id);
        }
        self.plan.walls.insert(id, Wall { a: p.a, b: p.b, style: p.style, left: p.left, right: p.right, free: p.free, blocks: p.blocks, support: p.support });
        Ok(())
    }

    /// The wall `id` cut, in line, at those of `at` strictly inside it: the part at its start keeps the id, the
    /// others are new. Every part, as `(id, a, b)`.
    pub fn split_in_place(&mut self, id: WallId, at: &[GridPoint]) -> Result<Vec<(WallId, GridPoint, GridPoint)>, BattleError> {
        let Some(w) = self.plan.walls.get(&id).copied() else { return Ok(Vec::new()) };
        let mut cuts: Vec<GridPoint> = at.iter().copied().filter(|&q| strictly_on(w.a, w.b, q)).collect();
        cuts.sort_by_key(|&q| dot(w.a, w.b, q));
        cuts.dedup();
        let mut ends = vec![w.a];
        ends.extend(cuts);
        ends.push(w.b);
        let temp = self.temp.contains(&id);
        let mut parts = Vec::new();
        for (i, pair) in ends.windows(2).enumerate() {
            let (Some(&a), Some(&b)) = (pair.first(), pair.get(1)) else { continue };
            let part = if i == 0 { id } else { self.fresh()? };
            if i > 0 {
                if let Some(item) = self.plan.wall_drawings.get(&id).cloned() {
                    self.plan.wall_drawings.insert(part, item);
                }
                self.rep.split.push((id, part));
                if temp {
                    self.temp.insert(part);
                }
            }
            self.plan.walls.insert(part, Wall { a, b, ..w });
            parts.push((part, a, b));
        }
        Ok(parts)
    }

    /// `p`, which runs along the wall `core`, into it: the wall takes its rooms (by side) and its being
    /// freestanding.
    fn merge_into(&mut self, core: WallId, p: &Piece) -> Result<(), BattleError> {
        let Some(w) = self.plan.walls.get_mut(&core) else { return Ok(()) };
        let same = dot(w.a, w.b, GridPoint::new(w.a.x + (p.b.x - p.a.x), w.a.y + (p.b.y - p.a.y))) > 0;
        let (l, r) = if same { (p.left, p.right) } else { (p.right, p.left) };
        w.left = one(w.left, l)?;
        w.right = one(w.right, r)?;
        w.free |= p.free;
        // A stretch that blocks where it is drawn over one that does not makes it block.
        w.blocks |= p.blocks;
        if p.temp {
            self.temp.insert(core);
        }
        Ok(())
    }

    /// Walls beside no room that are not freestanding go; a wall with one room on both sides lies inside it,
    /// and stays only as a freestanding wall. Then walls in line join ([`Editor::join`]).
    pub fn tidy(&mut self) -> Result<(), BattleError> {
        self.work.charge(2 * self.plan.walls.len())?;
        let ids: Vec<WallId> = self.plan.walls.keys().copied().collect();
        for id in ids {
            let Some(w) = self.plan.walls.get_mut(&id) else { continue };
            if w.left.is_some() && w.left == w.right {
                w.left = None;
                w.right = None;
            }
            if w.a == w.b || (w.left.is_none() && w.right.is_none() && !w.free) {
                self.plan.walls.remove(&id);
                self.temp.remove(&id);
                self.rep.removed.push(id);
            }
        }
        self.join()?;
        self.temp.clear();
        Ok(())
    }

    /// Two walls in line that alone meet at a corner, parts of one support, alike in style, rooms and being
    /// freestanding, become one, which keeps the lower id and its direction. One pass over the corners, each
    /// looked at again only when a join changed a wall ending there.
    fn join(&mut self) -> Result<(), BattleError> {
        self.work.charge(2 * self.plan.walls.len())?;
        let mut at: BTreeMap<GridPoint, Vec<WallId>> = BTreeMap::new();
        for (&id, w) in &self.plan.walls {
            at.entry(w.a).or_default().push(id);
            at.entry(w.b).or_default().push(id);
        }
        let mut queue: BTreeSet<GridPoint> = at.keys().copied().collect();
        while let Some(v) = queue.pop_first() {
            self.work.charge(1)?;
            let Some(&[k, g]) = at.get(&v).map(Vec::as_slice) else { continue };
            let (Some(&wk), Some(&wg)) = (self.plan.walls.get(&k), self.plan.walls.get(&g)) else { continue };
            let far = |w: &Wall| if w.a == v { w.b } else { w.a };
            let (fk, fg) = (far(&wk), far(&wg));
            // Parts of one support only, so the joined wall keeps its corners in that support's band.
            let one_line = cross(wk.support.0, wk.support.1, wg.support.0) == 0 && cross(wk.support.0, wk.support.1, wg.support.1) == 0;
            if self.plan.wall_drawings.get(&k) != self.plan.wall_drawings.get(&g)
                || !strictly_on(fk, fg, v)
                || wk.style != wg.style
                || wk.free != wg.free
                || wk.blocks != wg.blocks
                || !one_line
            {
                continue;
            }
            // Both read from `fk` to `fg`.
            let along = |w: &Wall, from: GridPoint| if w.a == from { (w.left, w.right) } else { (w.right, w.left) };
            if along(&wk, fk) != along(&wg, v) {
                continue;
            }
            let (kept, gone) = if k < g { (k, g) } else { (g, k) };
            let Some(w) = self.plan.walls.get(&kept).copied() else { continue };
            // The kept wall's direction stays: its ends move out to the two far ends.
            let forward = dot(fk, fg, GridPoint::new(fk.x + (w.b.x - w.a.x), fk.y + (w.b.y - w.a.y))) > 0;
            let (a, b) = if forward { (fk, fg) } else { (fg, fk) };
            self.plan.walls.insert(kept, Wall { a, b, ..w });
            self.plan.walls.remove(&gone);
            self.rep.joined.push((kept, gone));
            // The corner is gone; at the gone wall's far end the kept wall now ends instead.
            at.remove(&v);
            let gone_far = if gone == g { fg } else { fk };
            if let Some(list) = at.get_mut(&gone_far) {
                for id in list.iter_mut().filter(|id| **id == gone) {
                    *id = kept;
                }
            }
            queue.insert(fk);
            queue.insert(fg);
        }
        Ok(())
    }

    /// Openings after the walls changed, from where each stood in `before`:
    /// - on a wall turned by a moved corner, at the same offset from the wall's start (decision D-a);
    /// - otherwise at the same place, on whichever of its wall's descendants (its parts, and what they joined) lies
    ///   under its middle, within [`OPENING_REACH`] (a snapped crossing bends a wall by a fraction of a sub-cell);
    /// - facing the side it faced, also where the wall that holds it now runs the other way;
    /// - clamped inside its wall, said, where it would stick out;
    /// - gone, said, where no such wall is left under it or its wall is shorter than it is wide (decision D-h).
    pub fn settle_openings(&mut self, before: &Plan) -> Result<(), BattleError> {
        // What each wall became: its parts and the walls they joined or ran into.
        self.work.charge(1 + self.rep.split.len() + self.rep.joined.len() + self.rep.absorbed.len() + self.plan.openings.len())?;
        let mut became: BTreeMap<WallId, Vec<WallId>> = BTreeMap::new();
        for &(p, c) in &self.rep.split {
            became.entry(p).or_default().push(c);
        }
        for &(k, g) in self.rep.joined.iter().chain(&self.rep.absorbed) {
            became.entry(g).or_default().push(k);
        }
        let ids: Vec<OpeningId> = self.plan.openings.keys().copied().collect();
        for oid in ids {
            let Some(o) = self.plan.openings.get(&oid).copied() else { continue };
            let Some(old) = before.walls.get(&o.host).copied() else { continue };
            // Where its middle stands: on a wall turned by a moved corner, at the same offset from the start of
            // the wall as it now runs (decision D-a), moved back to fit on it whole, said; else where it was.
            let mut clamped = false;
            let (from, to, at) = match self.turned.get(&o.host) {
                Some(&(a, b)) => {
                    let fit = o.at.clamp(0, (length(a, b) - o.width).max(0));
                    clamped = fit != o.at;
                    (a, b, fit)
                }
                None => (old.a, old.b, o.at),
            };
            let den = 2 * i128::from(length(from, to).max(1));
            let t = 2 * i128::from(at) + i128::from(o.width);
            let m = (
                i128::from(from.x) * den + (i128::from(to.x) - i128::from(from.x)) * t,
                i128::from(from.y) * den + (i128::from(to.y) - i128::from(from.y)) * t,
            );
            // Then the wall that holds it: its own or one of its descendants (its parts, and what they joined).
            let mut family = vec![o.host];
            let mut seen = BTreeSet::new();
            while let Some(id) = family.pop() {
                if seen.insert(id) {
                    let next = became.get(&id).map_or(&[][..], Vec::as_slice);
                    self.work.charge(1 + next.len())?;
                    family.extend(next.iter().copied());
                }
            }
            // Each of the family is measured against the opening's middle.
            self.work.charge(1 + seen.len())?;
            let (mx, my) = (m.0 as f64 / den as f64, m.1 as f64 / den as f64);
            let placed = seen
                .iter()
                .filter_map(|id| self.plan.walls.get(id).map(|w| (*id, *w)))
                .map(|(id, w)| (distance2(w.a, w.b, mx, my), id, w))
                .filter(|(d, _, _)| *d <= OPENING_REACH)
                .min_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)))
                .map(|(_, id, w)| (id, w));
            let Some((host, w)) = placed else {
                self.plan.openings.remove(&oid);
                self.rep.said.push(Said::OpeningGone { opening: oid, why: Gone::HostRemoved });
                continue;
            };
            let len = length(w.a, w.b);
            if len < o.width {
                self.plan.openings.remove(&oid);
                self.rep.said.push(Said::OpeningGone { opening: oid, why: Gone::TooShort });
                continue;
            }
            // Twice its middle's offset along the wall that holds it: the middle's share of the way along it,
            // times its length. Exact for a wall that did not change.
            let (dx, dy) = (i128::from(w.b.x) - i128::from(w.a.x), i128::from(w.b.y) - i128::from(w.a.y));
            let num = (m.0 - i128::from(w.a.x) * den) * dx + (m.1 - i128::from(w.a.y) * den) * dy;
            let denom = den * (dx * dx + dy * dy);
            let wanted = i64::try_from((2 * num * i128::from(len) - i128::from(o.width) * denom).div_euclid(2 * denom.max(1))).unwrap_or(0);
            let at = wanted.clamp(0, len - o.width);
            if at != wanted || clamped {
                self.rep.said.push(Said::OpeningClamped { opening: oid });
            }
            let back = (i128::from(to.x) - i128::from(from.x)) * dx + (i128::from(to.y) - i128::from(from.y)) * dy < 0;
            let faces = if back { o.faces.map(Side::other) } else { o.faces };
            self.plan.openings.insert(oid, Opening { host, at, faces, ..o });
        }
        Ok(())
    }

    /// Rooms that came apart into several faces: the one with the most ground (holes left out) keeps its id,
    /// ties to the one whose first corner comes first; each other part is a new room with the same floor (HP-10
    /// edge case 6). Rooms with no face left go.
    pub fn renumber(&mut self) -> Result<(), BattleError> {
        let cycles = self.plan.cycles_within(&mut self.work)?;
        // One pass over the cycles: each face's holes, and each room's faces with their ground (the face's
        // outline less its holes, whose areas are negative) and first corner.
        let corners: usize = cycles.iter().map(|c| c.points.len()).sum();
        self.work.charge(2 * cycles.len() + corners + self.plan.rooms.len())?;
        let mut holes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, c) in cycles.iter().enumerate() {
            if let Some(o) = c.within {
                holes.entry(o).or_default().push(i);
            }
        }
        let mut faces_of: BTreeMap<RoomId, Vec<(i128, GridPoint, usize)>> = BTreeMap::new();
        for (i, c) in cycles.iter().enumerate().filter(|(_, c)| c.area2 > 0) {
            let Some(room) = c.label else { continue };
            let ground = c.area2 + holes.get(&i).into_iter().flatten().filter_map(|&h| cycles.get(h)).map(|h| h.area2).sum::<i128>();
            faces_of.entry(room).or_default().push((ground, c.points.iter().min().copied().unwrap_or_default(), i));
        }
        let rooms: Vec<RoomId> = self.plan.rooms.keys().copied().collect();
        for room in rooms {
            let mut faces = faces_of.remove(&room).unwrap_or_default();
            // A face whose holes cover it has no ground: the room is gone as if it had no face.
            faces.retain(|f| f.0 > 0);
            if faces.is_empty() {
                self.plan.rooms.remove(&room);
                self.rep.rooms_gone.push(room);
                continue;
            }
            self.work.charge(faces.len())?;
            faces.sort_by(|p, q| q.0.cmp(&p.0).then(p.1.cmp(&q.1)));
            let floor = self.plan.rooms.get(&room).copied().unwrap_or(Room { floor: 0 });
            for &(_, _, i) in faces.iter().skip(1) {
                let new = RoomId(take(&mut self.plan.next_room, "rooms")?);
                self.plan.rooms.insert(new, floor);
                if let Some(item) = self.plan.room_drawings.get(&room).cloned() {
                    self.plan.room_drawings.insert(new, item);
                }
                self.rep.rooms_new.push(new);
                let parts: Vec<&Cycle> = std::iter::once(i).chain(holes.get(&i).into_iter().flatten().copied()).filter_map(|j| cycles.get(j)).collect();
                // Charged before the half-walls are gathered: one step a part, one a half-wall.
                self.work.charge(parts.len() + parts.iter().map(|c| c.halves.len()).sum::<usize>())?;
                let halves: Vec<(WallId, bool)> = parts.iter().flat_map(|c| c.halves.iter().copied()).collect();
                for (id, forward) in halves {
                    if let Some(w) = self.plan.walls.get_mut(&id) {
                        if forward { w.left = Some(new) } else { w.right = Some(new) }
                    }
                }
            }
        }
        Ok(())
    }
}

/// How far an opening's middle may lie from the wall that carries it on after an edit, squared, in sub-cells:
/// one and a half sub-cells, room for two snapped crossings' bends.
pub const OPENING_REACH: f64 = 2.25;

/// The squared distance from (`x`, `y`) to the segment `a`–`b`. Only `+ − × ÷`, which IEEE 754 rounds the same
/// everywhere; used to pick a wall, never stored.
fn distance2(a: GridPoint, b: GridPoint, x: f64, y: f64) -> f64 {
    let (ax, ay, dx, dy) = (a.x as f64, a.y as f64, (b.x - a.x) as f64, (b.y - a.y) as f64);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((x - ax) * dx + (y - ay) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (px, py) = (ax + dx * t - x, ay + dy * t - y);
    px * px + py * py
}

/// `p` cut at each of `via` in turn: the part at its start keeps its id, the others are cut from it.
fn through(p: Piece, via: &[GridPoint]) -> Vec<Piece> {
    let mut parts = Vec::with_capacity(via.len() + 1);
    let mut rest = p;
    for &v in via {
        let (first, second) = rest.cut(v);
        parts.push(first);
        rest = second;
    }
    parts.push(rest);
    parts
}

/// One room from two claims on one side of a wall: refused when they name two.
fn one(x: Option<RoomId>, y: Option<RoomId>) -> Result<Option<RoomId>, BattleError> {
    match (x, y) {
        (Some(a), Some(b)) if a != b => Err(BattleError::Overlap),
        (Some(a), _) | (_, Some(a)) => Ok(Some(a)),
        (None, None) => Ok(None),
    }
}
