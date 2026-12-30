//! HP-10 §5 test 7 (R7 spike S2): on the large Battle workload (60 × 60 cells, about 300 walls, 80 openings),
//! how long a merge and a cut take. Prints the median, the 95th percentile and the worst of each, against the
//! budget (100 ms typical, 250 ms worst on the desktop). Run it optimised:
//! `cargo run --release -p fantasymapcraft-battle --example s2_budget`.

use fantasymapcraft_base::Clock;
use fantasymapcraft_base::Limits;
use fantasymapcraft_battle::grid::length;
use fantasymapcraft_battle::grid::{cross, dot};
use fantasymapcraft_battle::{BattleError, OpeningKind, Plan, Report, RoomId, SUB, Style, WallId, ops};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_platform::SystemClock;

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo).max(1) as u64) as i64
    }
}

/// 12 × 12 rooms of 5 × 5 cells (312 walls), with 80 doors on walls between rooms.
fn workload() -> Result<Plan, BattleError> {
    let mut plan = Plan::new();
    for j in 0..12 {
        for i in 0..12 {
            let (x, y) = (i * 5 * SUB, j * 5 * SUB);
            let ring = [GridPoint::new(x, y), GridPoint::new(x + 5 * SUB, y), GridPoint::new(x + 5 * SUB, y + 5 * SUB), GridPoint::new(x, y + 5 * SUB)];
            plan = ops::draw_room(&plan, &ring, Style(((i + j) % 10) as u32), 0)?.0;
        }
    }
    let shared: Vec<WallId> = plan.walls().iter().filter(|(_, w)| w.left.is_some() && w.right.is_some()).map(|(&id, _)| id).collect();
    for (n, &id) in shared.iter().enumerate().filter(|(n, _)| n % 3 == 0).take(80) {
        let w = plan.walls()[&id];
        plan = ops::place_opening(&plan, id, (n as i64 * 7) % (length(w.a, w.b) - SUB), SUB, OpeningKind::Door)?.0;
    }
    Ok(plan)
}

fn stats(name: &str, mut ms: Vec<f64>, refused: usize) {
    ms.sort_by(f64::total_cmp);
    let at = |q: f64| ms.get(((ms.len() as f64 - 1.0) * q) as usize).copied().unwrap_or(f64::NAN);
    println!("{name:<12} runs {:>4} refused {refused:>3}  median {:>8.3} ms  p95 {:>8.3} ms  worst {:>8.3} ms", ms.len(), at(0.5), at(0.95), at(1.0));
}

fn time(clock: &SystemClock, op: impl FnOnce() -> Result<(Plan, Report), BattleError>, ms: &mut Vec<f64>, refused: &mut usize) {
    let t = clock.now();
    let out = op();
    let took = (clock.now() - t).as_secs_f64() * 1000.0;
    match out {
        Ok(_) => ms.push(took),
        Err(_) => *refused += 1,
    }
}

fn main() -> Result<(), BattleError> {
    let clock = SystemClock::new();
    let t = clock.now();
    let plan = workload()?;
    println!(
        "workload: {} walls, {} rooms, {} openings (built in {:.0} ms)",
        plan.walls().len(),
        plan.rooms().len(),
        plan.openings().len(),
        (clock.now() - t).as_secs_f64() * 1000.0
    );
    let mut rng = Rng(0x5EED);
    let rooms: Vec<RoomId> = plan.rooms().keys().copied().collect();
    let pairs: Vec<(RoomId, RoomId)> = plan.walls().values().filter_map(|w| Some((w.left?, w.right?))).collect();
    let runs = 300;
    let (mut merge, mut cut, mut split, mut draw) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut rm, mut rc, mut rs, mut rd) = (0, 0, 0, 0);
    for n in 0..runs {
        let (a, b) = pairs[n % pairs.len()];
        time(&clock, || ops::merge(&plan, a, b, None), &mut merge, &mut rm);
        // A shape off the grid in a room, crossing its walls: a square or a diamond about two cells across.
        let room = rooms[(rng.next() % rooms.len() as u64) as usize];
        let b = plan.room_region(room)?.bounds().ok_or(BattleError::Unchanged)?;
        let c = GridPoint::new(rng.range(b.min().x, b.max().x), rng.range(b.min().y, b.max().y));
        let r = rng.range(SUB / 2, 2 * SUB);
        let shape = if n % 2 == 0 {
            vec![GridPoint::new(c.x - r, c.y - r), GridPoint::new(c.x + r, c.y - r), GridPoint::new(c.x + r, c.y + r), GridPoint::new(c.x - r, c.y + r)]
        } else {
            vec![GridPoint::new(c.x + r, c.y), GridPoint::new(c.x, c.y + r + 3), GridPoint::new(c.x - r, c.y), GridPoint::new(c.x, c.y - r - 3)]
        };
        time(&clock, || ops::cut(&plan, room, &shape, Style(3)), &mut cut, &mut rc);
        let line = [GridPoint::new(c.x - 4 * SUB, c.y - rng.range(-SUB, SUB)), GridPoint::new(c.x + 4 * SUB, c.y + rng.range(-3 * SUB, 3 * SUB))];
        time(&clock, || ops::split(&plan, room, &line, Style(4)), &mut split, &mut rs);
        let corner = GridPoint::new(rng.range(-30, 70) * SUB, rng.range(-30, 70) * SUB);
        let ring = [
            corner,
            GridPoint::new(corner.x + 3 * SUB, corner.y),
            GridPoint::new(corner.x + 3 * SUB, corner.y + 3 * SUB),
            GridPoint::new(corner.x, corner.y + 3 * SUB),
        ];
        time(&clock, || ops::draw_room(&plan, &ring, Style(1), 0).map(|(p, r, _)| (p, r)), &mut draw, &mut rd);
    }
    // Model R's floor (not built; HP-10 §3): rooms kept as polygons, a merge as `geom`'s union of two of them,
    // then every shared wall found again by overlap among all the rooms' edges. No ids are matched: that layer,
    // which test 1 needs, is what model R would add on top.
    let limits = Limits::default();
    let regions: Vec<MultiPolygon> = rooms.iter().map(|&r| plan.room_region(r)).collect::<Result<_, _>>()?;
    let mut model_r = Vec::new();
    for n in 0..runs {
        let (a, b) = pairs[n % pairs.len()];
        let (ia, ib) = (rooms.binary_search(&a).unwrap_or(0), rooms.binary_search(&b).unwrap_or(0));
        let t = clock.now();
        let union = boolean(&regions[ia], &regions[ib], BoolOp::Union, &limits, &BooleanBudget::default())?;
        let mut all: Vec<&MultiPolygon> = regions.iter().enumerate().filter(|&(i, _)| i != ia && i != ib).map(|(_, r)| r).collect();
        all.push(&union);
        let edges: Vec<(GridPoint, GridPoint)> = all.iter().flat_map(|m| m.rings()).flat_map(|r| r.edges()).collect();
        let mut shared = 0usize;
        for (i, &(p, q)) in edges.iter().enumerate() {
            for &(u, v) in &edges[i + 1..] {
                if cross(p, q, u) == 0 && cross(p, q, v) == 0 {
                    let (s, e, len) = (dot(p, q, u), dot(p, q, v), dot(p, q, q));
                    if s.max(e).min(len) > s.min(e).max(0) {
                        shared += 1;
                    }
                }
            }
        }
        model_r.push((clock.now() - t).as_secs_f64() * 1000.0);
        std::hint::black_box(shared);
    }
    stats("merge", merge, rm);
    stats("cut", cut, rc);
    stats("split", split, rs);
    stats("draw room", draw, rd);
    stats("R: merge", model_r, 0);
    println!("budget (HP-10 §5 test 7): merge or cut, median under 100 ms, worst under 250 ms");
    adversarial(&clock)
}

/// One operation's time and outcome.
fn once(clock: &SystemClock, name: &str, op: impl FnOnce() -> Result<(Plan, Report), BattleError>) -> Option<Plan> {
    let t = clock.now();
    let out = op();
    let took = (clock.now() - t).as_secs_f64() * 1000.0;
    match out {
        Ok((plan, rep)) => {
            println!("{name:<44} {took:>9.2} ms  {} walls, {} splits, {} joins", plan.walls().len(), rep.split.len(), rep.joined.len());
            Some(plan)
        }
        Err(e) => {
            println!("{name:<44} {took:>9.2} ms  refused: {e}");
            None
        }
    }
}

/// Layouts chosen to be hard (review of #881, finding 5): each operation's time, or its refusal once it would
/// pass the work allowance (`plan::WORK_MAX`).
fn adversarial(clock: &SystemClock) -> Result<(), BattleError> {
    println!("adversarial layouts:");
    // A thousand-point zigzag running along a long diagonal wall, crossing it and its own strokes.
    let (diagonal, _) = ops::draw_wall(&Plan::new(), &[GridPoint::new(0, 0), GridPoint::new(1000, 2000)], Style(7))?;
    let zigzag: Vec<GridPoint> = (1..=500).flat_map(|k| [GridPoint::new(500, 1000 + k), GridPoint::new(501, 999 + k)]).collect();
    once(clock, "zigzag of 1000 points along a wall", || ops::draw_wall(&diagonal, &zigzag, Style(1)));
    // A long chain of 1000 pieces in line, all joining at once.
    let chain: Vec<GridPoint> = (0..=1000).map(|i| GridPoint::new(i * 4, i)).collect();
    once(clock, "a chain of 1000 pieces in line, joined", || ops::draw_wall(&Plan::new(), &chain, Style(1)));
    // Walls stacked one above another, every one spanning the whole width, then a wall across them all.
    for n in [300usize, 1000, 2000] {
        let mut stack = Plan::new();
        for i in 0..n as i64 {
            stack = ops::draw_wall(&stack, &[GridPoint::new(0, 2 * i), GridPoint::new(4000, 2 * i + 1)], Style(1))?.0;
        }
        let across = [GridPoint::new(1000, -10), GridPoint::new(1013, 2 * n as i64 + 10)];
        once(clock, &format!("a wall across {n} stacked long walls"), || ops::draw_wall(&stack, &across, Style(2)));
        once(clock, &format!("restyling one of {n} stacked long walls"), || ops::restyle(&stack, WallId(1), Style(3)));
    }
    Ok(())
}
