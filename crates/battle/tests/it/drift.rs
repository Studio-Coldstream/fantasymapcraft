//! Drift (HP-10 rule 3.1, "no drift after repeated operations"): long walls crossed again and again by rooms
//! drawn, cut, split and deleted across them and by corners moved over them. Every part of such a wall must stay
//! within a fixed distance of the line it was drawn along, however many operations go by.

use fantasymapcraft_battle::grid::cross;
use fantasymapcraft_battle::{OpeningKind, Plan, RoomId, SUB, Style, ops};
use fantasymapcraft_geom::GridPoint;

use crate::support::Rng;

/// The long walls: their style (each its own, so its parts can be told apart: styles follow ids) and the line
/// each was drawn along, in sub-cells. Slopes off the grid's axes and diagonals, so their crossings fall between
/// sub-cells.
type LongWall = (u32, (i64, i64), (i64, i64));

const LINES: [LongWall; 4] = [(90, (-30, -11), (530, 197)), (91, (-25, 410), (515, 230)), (92, (100, -40), (330, 560)), (93, (-40, 260), (540, 300))];

/// How far `p` lies from the line through `a` and `b`, squared, in sub-cells.
fn off2(a: GridPoint, b: GridPoint, p: GridPoint) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let c = cross(a, b, p) as f64;
    c * c / (dx * dx + dy * dy)
}

/// The farthest any part of a long wall lies from its line, squared, in sub-cells.
fn worst(plan: &Plan) -> f64 {
    let mut worst = 0.0f64;
    for w in plan.walls().values() {
        if let Some(&(_, a, b)) = LINES.iter().find(|l| l.0 == w.style.0) {
            let (a, b) = (GridPoint::new(a.0, a.1), GridPoint::new(b.0, b.1));
            worst = worst.max(off2(a, b, w.a)).max(off2(a, b, w.b));
        }
    }
    worst
}

/// A point near one of the long walls, within `spread` sub-cells.
fn near_line(rng: &mut Rng, spread: i64) -> GridPoint {
    let (_, a, b) = LINES[(rng.next() % LINES.len() as u64) as usize];
    let t = rng.range(0, 1001);
    GridPoint::new(a.0 + (b.0 - a.0) * t / 1000 + rng.range(-spread, spread + 1), a.1 + (b.1 - a.1) * t / 1000 + rng.range(-spread, spread + 1))
}

/// A small shape round `c`: a square or a diamond off the grid, `r` sub-cells across its middle.
fn shape(rng: &mut Rng, c: GridPoint, r: i64) -> Vec<GridPoint> {
    if rng.range(0, 2) == 0 {
        vec![GridPoint::new(c.x - r, c.y - r), GridPoint::new(c.x + r, c.y - r), GridPoint::new(c.x + r, c.y + r), GridPoint::new(c.x - r, c.y + r)]
    } else {
        let s = rng.range(r / 2, r + 1);
        vec![GridPoint::new(c.x + r, c.y), GridPoint::new(c.x, c.y + s), GridPoint::new(c.x - r, c.y), GridPoint::new(c.x, c.y - s)]
    }
}

/// The stress from `seed`: the long walls, then `ops` operations across them. Returns the worst distance after
/// each of `marks` operations, how many times a long wall was split and how many operations went through.
pub fn stress(seed: u64, ops_count: usize, marks: &[usize]) -> (Vec<f64>, usize, usize) {
    let mut rng = Rng::new(seed);
    let mut plan = Plan::new();
    for (style, a, b) in LINES {
        plan = ops::draw_wall(&plan, &[GridPoint::new(a.0, a.1), GridPoint::new(b.0, b.1)], Style(style)).expect("the long walls").0;
    }
    let member = |plan: &Plan, id| plan.walls().get(&id).is_some_and(|w| LINES.iter().any(|l| l.0 == w.style.0));
    let mut out = Vec::new();
    let mut splits = 0;
    let mut done = 0;
    let mut running = 0.0f64;
    for n in 1..=ops_count {
        let rooms: Vec<RoomId> = plan.rooms().keys().copied().collect();
        let style = Style(rng.range(0, 10) as u32);
        let result = match rng.range(0, 100) {
            // Rooms drawn across the long walls (freestanding walls don't stop them).
            0..35 => {
                let c = near_line(&mut rng, 2 * SUB);
                let r = rng.range(SUB / 2, 3 * SUB);
                let pts = shape(&mut rng, c, r);
                ops::draw_room(&plan, &pts, style, 0).map(|(p, r, _)| (p, r))
            }
            // Cuts out of rooms, across the long walls.
            35..55 => match rng.pick(&rooms) {
                Some(room) => {
                    let c = near_line(&mut rng, SUB);
                    let r = rng.range(SUB / 3, 2 * SUB);
                    let pts = shape(&mut rng, c, r);
                    ops::cut(&plan, room, &pts, style)
                }
                None => Err(fantasymapcraft_battle::BattleError::Unchanged),
            },
            // Splits of rooms along lines that cross the long walls.
            55..65 => match rng.pick(&rooms) {
                Some(room) => {
                    let c = near_line(&mut rng, SUB);
                    let (dx, dy) = (rng.range(-40, 41), rng.range(-40, 41));
                    ops::split(&plan, room, &[GridPoint::new(c.x - dx * 3, c.y - dy * 3), GridPoint::new(c.x + dx * 3, c.y + dy * 3)], style)
                }
                None => Err(fantasymapcraft_battle::BattleError::Unchanged),
            },
            // Corners of other walls moved across the long walls.
            65..85 => {
                let corners: Vec<GridPoint> = plan
                    .walls()
                    .iter()
                    .filter(|(id, _)| !member(&plan, **id))
                    .flat_map(|(_, w)| [w.a, w.b])
                    .filter(|&p| !plan.walls().values().any(|w| LINES.iter().any(|l| l.0 == w.style.0) && (w.a == p || w.b == p)))
                    .collect();
                match rng.pick(&corners) {
                    Some(p) => ops::move_vertex(&plan, p, GridPoint::new(p.x + rng.range(-20, 21), p.y + rng.range(-20, 21))),
                    None => Err(fantasymapcraft_battle::BattleError::Unchanged),
                }
            }
            // Rooms deleted, so new ones fit again; doors on the long walls, to be carried along.
            85..95 => match rng.pick(&rooms) {
                Some(room) => ops::delete_room(&plan, room),
                None => Err(fantasymapcraft_battle::BattleError::Unchanged),
            },
            _ => {
                let ids: Vec<_> = plan
                    .walls()
                    .iter()
                    .filter(|(id, w)| member(&plan, **id) && fantasymapcraft_battle::grid::length(w.a, w.b) > SUB)
                    .map(|(&id, _)| id)
                    .collect();
                match rng.pick(&ids) {
                    Some(id) => ops::place_opening(&plan, id, 0, SUB, OpeningKind::Door),
                    None => Err(fantasymapcraft_battle::BattleError::Unchanged),
                }
            }
        };
        if let Ok((next, rep)) = result {
            splits += rep.split.iter().filter(|(p, _)| member(&plan, *p)).count();
            assert_eq!(rep.stray_crossings, 0, "seed {seed}: snap rounding left crossings");
            done += 1;
            plan = next;
            running = running.max(worst(&plan));
        }
        if marks.contains(&n) {
            out.push(running);
        }
    }
    (out, splits, done)
}

/// The bound: a wall's every corner stays within half a sub-cell of its line on each axis (inside the pixel
/// band of snap rounding), so under √½ sub-cells from it, after any number of operations.
#[test]
fn long_walls_crossed_again_and_again_stay_by_their_lines() {
    let (seeds, ops_count) = std::env::var("BATTLE_DRIFT")
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(s, o)| Some((s.parse::<u64>().ok()?, o.parse::<usize>().ok()?))))
        .unwrap_or((4, 600));
    let marks: Vec<usize> = [10, 30, 100, 300, 1000, 3000, 10000, 30000].into_iter().filter(|&m| m < ops_count).chain([ops_count]).collect();
    let mut table = vec![0.0f64; marks.len()];
    let mut all_splits = 0;
    let mut all_done = 0;
    for seed in 1..=seeds {
        let (worst, splits, done) = stress(seed, ops_count, &marks);
        all_splits += splits;
        all_done += done;
        for (t, w) in table.iter_mut().zip(&worst) {
            *t = t.max(*w);
        }
        assert!(worst.iter().all(|&w| w <= 0.5), "seed {seed}: a long wall drifted {worst:?} sub-cells² (squared) from its line (after {marks:?} operations)");
    }
    eprintln!(
        "drift: {seeds} seeds, {all_done} operations went through, long walls split {all_splits} times; worst squared distance after {marks:?} operations: {table:?}"
    );
    assert!(all_splits > seeds as usize * 10, "the long walls were crossed");
}
