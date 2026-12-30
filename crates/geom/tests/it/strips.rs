//! The region of many short-edged loops made in strips side by side is the one made at once.

use fantasymapcraft_base::{Limits, QUANTA_PER_MU, canon::canon_sin_cos};
use fantasymapcraft_geom::{Account, BooleanBudget, GeomError, GridPoint, MultiPolygon};

use crate::{Rng, pt};

const Q: i64 = QUANTA_PER_MU;

/// A line of ink round `(cx, cy)`, `n` steps of it, `radius` from it and swaying by `sway`: its outer side, and its inner
/// one the other way round, every point a multiple of `grid`.
fn ink((cx, cy): (i64, i64), n: i64, radius: i64, sway: i64, width: i64, grid: i64, rng: &mut Rng) -> [Vec<GridPoint>; 2] {
    let (mut outer, mut inner) = (Vec::new(), Vec::new());
    for k in 0..n {
        let (sin, cos) = canon_sin_cos(k as f64 / n as f64);
        let slow = canon_sin_cos((k * 37 % n) as f64 / n as f64).0;
        let r = radius as f64 + sway as f64 * slow + rng.int(-width / 4, width / 4 + 1) as f64;
        let at = |r: f64| pt(cx + (r * cos / grid as f64).round() as i64 * grid, cy + (r * sin / grid as f64).round() as i64 * grid);
        outer.push(at(r + width as f64 / 2.0));
        inner.push(at(r - width as f64 / 2.0));
    }
    inner.reverse();
    [outer, inner]
}

/// A walk of `n` short steps that crosses itself over and over, closed by short steps home.
fn scribble(at: (i64, i64), n: usize, step: i64, rng: &mut Rng) -> Vec<GridPoint> {
    let (mut x, mut y) = at;
    let mut points = vec![pt(x, y)];
    for _ in 0..n {
        x += rng.int(-step, step + 1);
        y += rng.int(-step, step + 1);
        points.push(pt(x, y));
    }
    while (x, y) != at {
        x -= (x - at.0).clamp(-step, step);
        y -= (y - at.1).clamp(-step, step);
        points.push(pt(x, y));
    }
    points
}

fn beside(loops: &[Vec<GridPoint>], workers: usize, account: &mut Account) -> Result<MultiPolygon, GeomError> {
    MultiPolygon::from_loops_beside(&mut loops.to_vec(), &Limits::default(), &BooleanBudget::default(), account, workers, |_| Ok(()))
}

/// Every case, on one thread and several, is what one thread makes of it at once, and the lines of ink
/// need less memory on one; the last two cannot be made in strips (an edge as long as a strip is wide).
#[test]
fn a_region_made_in_strips_is_the_one_made_at_once() {
    let mut rng = Rng::new(0x57a1);
    let far = Limits::default().max_extent_quanta();
    // Lines that cross each other, and one whose points lie on a coarse grid: it touches itself and runs straight.
    let lines = |at: (i64, i64), grid: i64, rng: &mut Rng| -> Vec<Vec<GridPoint>> {
        [(400, 30), (395, 25), (330, 60)].iter().flat_map(|&(radius, sway)| ink(at, 30_000, radius * Q, sway * Q, Q / 3, grid, rng)).collect()
    };
    let mut with_a_long_edge = lines((0, 0), 1, &mut rng);
    with_a_long_edge.push(vec![pt(-500 * Q, 0), pt(500 * Q, 3), pt(500 * Q, 90)]);
    let cases = [
        ("lines", lines((0, 0), 1, &mut rng), Some(true)),
        ("lines on a coarse grid", lines((0, 0), 64, &mut rng), Some(true)),
        ("lines beside the map's edge", lines((far - 440 * Q, 0), 1, &mut rng), Some(true)),
        ("scribbles", (0..20).map(|k| scribble((k * 4 * Q, (k % 5) * 9 * Q), 4_000, 300, &mut rng)).collect(), None),
        ("a long edge", with_a_long_edge, Some(false)),
        ("few points", ink((0, 0), 2_000, 400 * Q, 30 * Q, Q / 3, 1, &mut rng).to_vec(), Some(false)),
    ];
    for (name, loops, strips) in cases {
        let mut at_once = Account::new(u64::MAX);
        let whole = MultiPolygon::from_loops_counted(&loops, &Limits::default(), &BooleanBudget::default(), &mut at_once).unwrap();
        for workers in [1, 5] {
            let mut account = Account::new(u64::MAX);
            let made = beside(&loops, workers, &mut account).unwrap();
            assert!(made == whole, "{name}, {workers} at once");
            assert_eq!(Some(account.held()), made.heap_bytes(), "{name}: what is left counted is the region");
            if let (1, Some(strips)) = (workers, strips) {
                assert_eq!(account.peak() < at_once.peak(), strips, "{name}: {} B, made at once {} B", account.peak(), at_once.peak());
            }
        }
        // With room for one strip after another and little more, and with half of what that takes.
        let mut least = Account::new(u64::MAX);
        beside(&loops, 1, &mut least).unwrap();
        for workers in [1, 5] {
            let mut enough = Account::new(least.peak() / 2 * 3);
            assert!(beside(&loops, workers, &mut enough).unwrap() == whole, "{name}, {workers} at once with room for one");
            let mut short = Account::new(least.peak() / 2);
            assert!(matches!(beside(&loops, workers, &mut short), Err(GeomError::TooMuchMemory { .. })), "{name}, {workers} at once in half the room");
            assert_eq!(short.held(), 0, "{name}: nothing is left counted");
        }
    }
}

/// The budget is each strip's, and what one strip cannot be made within is refused the same however many are made at once;
/// points off the map are refused before any arithmetic on them, and empty loops change nothing.
#[test]
fn strips_are_refused_the_same_however_many_are_made_at_once() {
    let mut rng = Rng::new(0x0ff);
    let lines: Vec<Vec<GridPoint>> = (0..3).flat_map(|k| ink((0, 0), 30_000, (300 + 40 * k) * Q, 10 * Q, Q / 3, 1, &mut rng)).collect();
    let points: usize = lines.iter().map(Vec::len).sum();
    let made = |loops: &[Vec<GridPoint>], budget: &BooleanBudget, workers: usize| {
        let mut account = Account::new(u64::MAX);
        MultiPolygon::from_loops_beside(&mut loops.to_vec(), &Limits::default(), budget, &mut account, workers, |_| Ok::<(), GeomError>(()))
    };
    let whole = MultiPolygon::from_loops(&lines, &Limits::default(), &BooleanBudget::default()).unwrap();
    // A knot of long crossings, its edges no longer than the lines': past its strip's pairs, and no other's.
    let mut knotted = lines.clone();
    knotted.push((0..3_000).map(|_| pt(350 * Q + rng.int(0, 90), rng.int(0, 90))).collect());
    let (small, few_pairs) =
        (BooleanBudget { max_vertices: points - 1, ..BooleanBudget::default() }, BooleanBudget { max_segment_pairs: 200_000, ..BooleanBudget::default() });
    let mut corner = lines.clone();
    corner.push(vec![pt(i64::MIN, i64::MIN), pt(i64::MAX, i64::MIN), pt(i64::MIN, i64::MAX)]);
    let mut empty = lines.clone();
    empty.extend((0..1_000).map(|k| vec![pt(k, k); (k % 3) as usize]));
    for workers in [1, 4] {
        assert!(made(&lines, &small, workers).unwrap() == whole, "{workers} at once: more points than one operation may have");
        assert!(made(&empty, &BooleanBudget::default(), workers).unwrap() == whole, "{workers} at once, with empty loops");
        let none = BooleanBudget { max_vertices: 1, ..BooleanBudget::default() };
        assert!(matches!(made(&lines, &none, workers), Err(GeomError::TooManyVertices { .. })), "{workers} at once");
        assert!(matches!(made(&knotted, &few_pairs, workers), Err(GeomError::TooComplex { .. })), "{workers} at once");
        assert!(made(&corner, &BooleanBudget::default(), workers).is_err(), "{workers} at once: off the map");
    }
}
