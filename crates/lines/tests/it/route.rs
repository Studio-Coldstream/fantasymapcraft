//! Routes: casings, fills and dashes anchored by arc length per segment (E4.2, HP-06 §3.8).

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, boolean};
use fantasymapcraft_lines::{DashPattern, LinesBudget, LinesError, Route, RouteStyle, route};

use crate::{Q, Stream, grid};

fn make(steps: &[GridPoint], style: &RouteStyle) -> Route {
    route(steps, style, &Limits::default(), &LinesBudget::default()).unwrap()
}

/// Eight steps wandering east.
fn wander(s: &mut Stream) -> Vec<GridPoint> {
    let mut x = 0.0;
    (0..8)
        .map(|_| {
            x += s.range(8.0, 30.0);
            grid([x, s.range(-10.0, 10.0)])
        })
        .collect()
}

#[test]
fn an_edit_leaves_the_dashes_outside_it_unchanged() {
    let mut s = Stream::new(42);
    for style in [RouteStyle::TRAIL, RouteStyle::SEA_ROUTE, RouteStyle::HIGHWAY] {
        for _ in 0..10 {
            let before = wander(&mut s);
            let moved = 1 + (s.word() % 6) as usize;
            let mut after = before.clone();
            after[moved] = GridPoint::new(after[moved].x + 3 * Q, after[moved].y - 5 * Q);
            let (a, b) = (make(&before, &style), make(&after, &style));
            let outside = |r: &Route| r.dashes.iter().filter(|d| d.segment + 1 != moved && d.segment != moved).cloned().collect::<Vec<_>>();
            assert!(!outside(&a).is_empty());
            assert_eq!(outside(&a), outside(&b), "moving step {moved} changed a dash on a segment that does not touch it");
            let touching = |r: &Route| r.dashes.iter().filter(|d| d.segment + 1 == moved || d.segment == moved).cloned().collect::<Vec<_>>();
            assert_ne!(touching(&a), touching(&b), "moving step {moved} left its own segments' dashes as they were");
        }
    }
}

#[test]
fn a_step_falls_in_a_gap() {
    let mut s = Stream::new(43);
    for _ in 0..10 {
        let steps = wander(&mut s);
        for style in [RouteStyle::TRAIL, RouteStyle::SEA_ROUTE] {
            for d in &make(&steps, &style).dashes {
                for p in &steps {
                    assert!(d.from != *p && d.to != *p, "a dash ends on a step");
                }
                let (a, b) = (steps[d.segment], steps[d.segment + 1]);
                let along = |q: GridPoint| (q.x - a.x) as f64 * (b.x - a.x) as f64 + (q.y - a.y) as f64 * (b.y - a.y) as f64;
                let whole = along(b);
                assert!(along(d.from) > 0.0 && along(d.to) < whole && along(d.from) < along(d.to), "a dash leaves its segment");
            }
        }
    }
}

#[test]
fn a_casing_holds_its_fill() {
    let mut s = Stream::new(44);
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    for _ in 0..10 {
        let r = make(&wander(&mut s), &RouteStyle::ROAD);
        assert!(r.casing.twice_area() > r.fill.twice_area() && r.fill.twice_area() > 0);
        let outside = boolean(&r.fill, &r.casing, BoolOp::Difference, &limits, &budget).unwrap();
        assert!(outside.is_empty(), "the fill pokes out of its casing");
        assert_eq!(r.casing.polygons().len(), 1, "a route's casing is not one band");
    }
}

#[test]
fn smooth_spans_interpolate_without_local_loops_and_have_bounded_deterministic_samples() {
    use fantasymapcraft_lines::{MAX_SPAN_SEGMENTS, route_spans};
    let limits = Limits::default();
    let budget = LinesBudget::default();
    // Uneven steps, a near reversal, and a repeated point, as well as an ordinary bend.
    for steps in [
        vec![grid([0.0, 0.0]), grid([30.0, 40.0]), grid([100.0, 0.0]), grid([130.0, 25.0])],
        vec![grid([0.0, 0.0]), grid([100.0, 0.0]), grid([0.1, 0.01]), grid([0.1, 0.01]), grid([10.0, 10.0])],
    ] {
        let spans = route_spans(&steps, true, &limits, &budget).unwrap();
        assert_eq!(spans, route_spans(&steps, true, &limits, &budget).unwrap());
        for (span, w) in spans.iter().zip(steps.windows(2)) {
            assert_eq!(span.first(), Some(&w[0]));
            assert_eq!(span.last(), Some(&w[1]));
            assert!(span.len() <= MAX_SPAN_SEGMENTS as usize + 1);
            let (dx, dy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
            let len = (dx * dx + dy * dy).sqrt();
            let projection = |p: GridPoint| ((p.x - w[0].x) as f64 * dx + (p.y - w[0].y) as f64 * dy) / len.max(1.0);
            // Rounding can move a projection by at most two quanta between neighbours.
            assert!(span.windows(2).all(|p| projection(p[1]) + 2.0 >= projection(p[0])), "a local loop");
            for p in span {
                let dist = (((p.x - w[0].x) as f64 * dy - (p.y - w[0].y) as f64 * dx) / len.max(1.0)).abs();
                assert!(dist <= len / 6.0 + 2.0, "outside the handle hull's bound");
            }
        }
        assert_ne!(spans, route_spans(&steps, false, &limits, &budget).unwrap(), "smooth must bend");
    }
    let short = LinesBudget { max_samples: 2, ..budget };
    assert!(route_spans(&[grid([0.0, 0.0]), grid([30.0, 40.0]), grid([100.0, 0.0])], true, &limits, &short).is_err());
    let tiny = LinesBudget { tolerance: fantasymapcraft_base::Mu(0.001), ..budget };
    assert!(
        route_spans(&[grid([0.0, 0.0]), grid([3000.0, 4000.0]), grid([10000.0, 0.0])], true, &limits, &tiny).is_err(),
        "span cap must refuse rather than silently lose tolerance"
    );
}

#[test]
fn smooth_casings_fills_and_dashes_follow_the_same_curve() {
    use fantasymapcraft_lines::{curved_route, route_spans};
    let steps = [grid([0.0, 0.0]), grid([40.0, 40.0]), grid([90.0, 0.0])];
    let budget = LinesBudget::default();
    let limits = Limits::default();
    let smooth = curved_route(&steps, true, &RouteStyle::HIGHWAY, &limits, &budget).unwrap();
    let straight = make(&steps, &RouteStyle::HIGHWAY);
    assert_ne!(smooth.casing, straight.casing);
    assert_ne!(smooth.fill, straight.fill);
    assert_ne!(smooth.dashes, straight.dashes);
    let spans = route_spans(&steps, true, &limits, &budget).unwrap();
    for dash in &smooth.dashes {
        let nearest = fantasymapcraft_lines::junction::nearest(&spans[dash.segment], dash.from).unwrap();
        assert!(nearest.d2 <= 2, "dash starts on its curved span");
    }
    let outside = boolean(&smooth.fill, &smooth.casing, BoolOp::Difference, &limits, &BooleanBudget::default()).unwrap();
    assert!(outside.is_empty());
}

#[test]
fn curved_route_without_smooth_is_the_straight_route() {
    use fantasymapcraft_lines::curved_route;
    let (limits, budget) = (Limits::default(), LinesBudget::default());
    let lines: Vec<Vec<GridPoint>> = vec![
        vec![grid([0.0, 0.0]), grid([80.0, 0.0])],
        vec![grid([0.0, 0.0]), grid([40.0, 40.0]), grid([90.0, 0.0]), grid([140.0, 30.0])],
        vec![grid([0.0, 0.0]), grid([40.0, 40.0]), grid([40.0, 40.0]), grid([90.0, 0.0])],
    ];
    for steps in &lines {
        for style in [RouteStyle::ROAD, RouteStyle::HIGHWAY, RouteStyle::TRAIL] {
            assert_eq!(
                curved_route(steps, false, &style, &limits, &budget).unwrap(),
                make(steps, &style),
                "without smooth the curved route is not the straight one"
            );
        }
    }
    let one = [grid([0.0, 0.0])];
    assert_eq!(curved_route(&one, false, &RouteStyle::ROAD, &limits, &budget), route(&one, &RouteStyle::ROAD, &limits, &budget));
}

#[test]
fn a_smooth_route_past_its_sample_budget_is_refused_as_curve_samples() {
    use fantasymapcraft_lines::{curved_route, route_spans};
    let steps = [grid([0.0, 0.0]), grid([30.0, 40.0]), grid([100.0, 0.0])];
    let short = LinesBudget { max_samples: 2, ..LinesBudget::default() };
    let (limits, budget) = (Limits::default(), &short);
    match route_spans(&steps, true, &limits, budget) {
        Err(LinesError::CurveSamples { needed, max }) => assert!(needed > max, "the refusal needed no more than the budget"),
        other => panic!("expected CurveSamples from the spans, got {other:?}"),
    }
    match curved_route(&steps, true, &RouteStyle::ROAD, &limits, budget) {
        Err(LinesError::CurveSamples { needed, max }) => assert!(needed > max, "the route needed no more than the budget"),
        other => panic!("expected CurveSamples from the route, got {other:?}"),
    }
}

#[test]
fn smooth_dashes_keep_arc_length_spacing_and_butt_ends() {
    use fantasymapcraft_lines::{curved_route, route_spans};
    let steps = [grid([0.0, 0.0]), grid([55.0, 35.0]), grid([115.0, 5.0]), grid([175.0, 35.0])];
    let (limits, budget) = (Limits::default(), LinesBudget { tolerance: Mu(2.0), ..LinesBudget::default() });
    let style = RouteStyle { casing: Mu(0.0), fill: Mu(0.0), dash: Some(DashPattern { width: Mu(1.0), on: Mu(12.0), off: Mu(8.0) }) };
    let spans = route_spans(&steps, true, &limits, &budget).unwrap();
    let route = curved_route(&steps, true, &style, &limits, &budget).unwrap();
    // The arc position of `p` along `span` and the index of the piece it lies on (quanta).
    let arc_at = |span: &[GridPoint], p: GridPoint| -> (f64, usize) {
        let (mut cum, mut best) = (0.0, (f64::INFINITY, 0usize, 0.0));
        for (i, w) in span.windows(2).enumerate() {
            let a = [w[0].x as f64, w[0].y as f64];
            let b = [w[1].x as f64, w[1].y as f64];
            let ab = [b[0] - a[0], b[1] - a[1]];
            let l2 = ab[0] * ab[0] + ab[1] * ab[1];
            let t = if l2 > 0.0 { (((p.x as f64 - a[0]) * ab[0] + (p.y as f64 - a[1]) * ab[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let (ex, ey) = (a[0] + ab[0] * t - p.x as f64, a[1] + ab[1] * t - p.y as f64);
            let d2 = ex * ex + ey * ey;
            if d2 < best.0 {
                best = (d2, i, cum + t * l2.sqrt());
            }
            cum += l2.sqrt();
        }
        (best.2, best.1)
    };
    let mut per_span: Vec<Vec<(f64, f64)>> = vec![Vec::new(); spans.len()];
    for dash in &route.dashes {
        let span = &spans[dash.segment];
        let (start, from_piece) = arc_at(span, dash.from);
        let (end, to_piece) = arc_at(span, dash.to);
        per_span[dash.segment].push((start, end));
        let unit = |a: GridPoint, b: GridPoint| {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            [dx / len, dy / len]
        };
        let (from_dir, to_dir) = (unit(span[from_piece], span[from_piece + 1]), unit(span[to_piece], span[to_piece + 1]));
        assert!(!dash.region.is_empty(), "a dash has no drawable region");
        let (mut nearest_start, mut nearest_end) = (f64::INFINITY, f64::INFINITY);
        for ring in dash.region.rings() {
            for q in ring.points() {
                let behind = (q.x - dash.from.x) as f64 * from_dir[0] + (q.y - dash.from.y) as f64 * from_dir[1];
                let past = (q.x - dash.to.x) as f64 * to_dir[0] + (q.y - dash.to.y) as f64 * to_dir[1];
                nearest_start = nearest_start.min(behind.abs());
                nearest_end = nearest_end.min(past.abs());
                assert!(behind >= -3.0, "the dash reaches {} quanta behind its butt start", -behind);
                assert!(past <= 3.0, "the dash reaches {} quanta past its butt end", past);
            }
        }
        assert!(nearest_start <= 3.0, "the region stops short of its declared start");
        assert!(nearest_end <= 3.0, "the region stops short of its declared end");
    }
    for (span, dashes) in spans.iter().zip(&per_span) {
        assert!(dashes.len() >= 2, "a span holds fewer than two dashes to space");
        let total: f64 = span
            .windows(2)
            .map(|w| {
                let (dx, dy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
                (dx * dx + dy * dy).sqrt()
            })
            .sum();
        assert!(dashes.first().is_some_and(|d| d.0 > 2.0), "the first dash starts on the step");
        assert!(dashes.last().is_some_and(|d| d.1 < total - 2.0), "the last dash ends on the step");
        let pattern = style.dash.unwrap();
        let periods: Vec<f64> = dashes.windows(2).map(|w| w[1].0 - w[0].0).collect();
        let (shortest_period, longest_period) = periods.iter().fold((f64::INFINITY, 0.0f64), |(s, l), &p| (s.min(p), l.max(p)));
        assert!(longest_period - shortest_period <= 4.0, "dash starts are spaced unevenly along the span");
        for w in dashes.windows(2) {
            let gap = w[1].0 - w[0].1;
            assert!(gap > 2.0, "neighbouring dashes touch or overlap along the span");
            let on = w[0].1 - w[0].0;
            assert!((on - gap * pattern.on.0 / pattern.off.0).abs() <= 8.0, "dash and gap lengths do not keep the pattern's on/off ratio");
        }
        let lengths: Vec<f64> = dashes.iter().map(|d| d.1 - d.0).collect();
        let (shortest, longest) = lengths.iter().fold((f64::INFINITY, 0.0f64), |(s, l), &d| (s.min(d), l.max(d)));
        assert!(longest - shortest <= total * 0.02 + 4.0, "dashes on one span are spaced unevenly");
    }
}

#[test]
fn a_near_reversal_shrinks_its_tangent_instead_of_bulging_sideways() {
    use fantasymapcraft_lines::route_spans;
    let steps = [grid([0.0, 0.0]), grid([100.0, 0.0]), grid([0.0, 0.1])];
    let spans = route_spans(&steps, true, &Limits::default(), &LinesBudget::default()).unwrap();
    let gap = steps[2].y - steps[0].y;
    assert!(spans.iter().flatten().all(|p| p.y >= -gap && p.y <= steps[2].y + gap), "a thin hairpin must not bulge by a fraction of its long chords");
}

/// A seeded road of 3 to 7 steps, short ones beside long ones, turning at most `turn` of a full
/// turn either way at each.
fn winding(s: &mut Stream, turn: f64) -> Vec<GridPoint> {
    let n = 3 + (s.word() % 5) as usize;
    let (mut p, mut heading) = ([0.0, 0.0], 0.0);
    let mut out = vec![grid(p)];
    for _ in 1..n {
        heading += s.range(-turn, turn);
        let len = 0.5 + s.range(0.0, 1.0) * s.range(0.0, 100.0);
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(heading);
        p = [p[0] + len * cos, p[1] + len * sin];
        out.push(grid(p));
    }
    out
}

/// Roads whose turns are too sharp for a band to follow with a mitre, or whose pieces are shorter
/// than the band is wide.
fn sharp_roads() -> [(&'static str, Vec<GridPoint>); 8] {
    let road = |points: &[[f64; 2]]| points.iter().map(|&p| grid(p)).collect();
    [
        ("a hairpin", road(&[[0.0, 0.0], [60.0, 0.0], [64.0, 3.0], [60.0, 6.0], [0.0, 6.0]])),
        ("a hairpin of one step", road(&[[0.0, 0.0], [100.0, 0.0], [0.0, 0.1]])),
        ("a right angle", road(&[[0.0, 0.0], [50.0, 0.0], [50.0, 50.0]])),
        ("a reversal", road(&[[0.0, 0.0], [50.0, 20.0], [0.0, 0.0]])),
        ("a closed road", road(&[[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0], [0.0, 0.0]])),
        ("a very short piece", road(&[[0.0, 0.0], [40.0, 0.0], [40.01, 0.01], [60.0, 40.0]])),
        ("a loop tighter than the band", road(&[[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0], [0.0, 0.5], [30.0, -10.0]])),
        ("zigzags shorter than the band", road(&[[0.0, 0.0], [1.0, 1.0], [2.0, 0.0], [3.0, 1.0], [4.0, 0.0], [5.0, 1.0]])),
    ]
}

/// The spans of a smooth route, end to end.
fn flat(steps: &[GridPoint]) -> Vec<GridPoint> {
    let spans = fantasymapcraft_lines::route_spans(steps, true, &Limits::default(), &LinesBudget::default()).unwrap();
    spans.iter().enumerate().flat_map(|(i, s)| s.iter().skip(usize::from(i != 0)).copied()).collect()
}

/// The bands of a smooth road flattened to `curve`, `casing` map units wide and the fill a little
/// narrower, are as wide as asked all the way round: every point of their edge lies half the width
/// from the curve, to within the round joins' tolerance, so there is no gap or sliver at a joint
/// and nothing juts out; and the casing holds the fill.
fn bands(case: &str, curve: &[GridPoint], casing: f64) -> Route {
    let (limits, budget) = (Limits::default(), LinesBudget::default());
    let style = RouteStyle { casing: Mu(casing), fill: Mu(casing - 0.2), dash: None };
    let r = fantasymapcraft_lines::flattened_route(curve, &style, &limits, &budget).unwrap();
    // The tolerance, and the grid's rounding of a corner and of a crossing.
    let slack = budget.tolerance.0 * Q as f64 + 2.0;
    for (band, width) in [(&r.casing, style.casing), (&r.fill, style.fill)] {
        assert!(!band.is_empty(), "{case}: no band {} wide", width.0);
        for p in band.rings().flat_map(|r| r.points()) {
            let off = crate::to_steps(*p, curve) - width.0 * Q as f64 / 2.0;
            assert!(off.abs() <= slack, "{case}: the edge of a band {} wide is {off} quanta off at {p:?}", width.0);
        }
    }
    let outside = boolean(&r.fill, &r.casing, BoolOp::Difference, &limits, &budget.boolean).unwrap();
    assert!(outside.is_empty(), "{case}: the fill pokes out of its casing");
    r
}

/// A smooth road's bands, joined along their curve, stay as wide as asked ([`bands`]) whatever the
/// road's turns, and take fewer vertices than a disc at every point of the curve did (#449).
#[test]
fn a_smooth_band_is_as_wide_as_asked_all_along_its_curve() {
    let mut s = Stream::new(449);
    let (limits, budget) = (Limits::default(), LinesBudget::default());
    let (mut joined, mut discs) = (0, 0);
    for case in 0..200 {
        // Every other road turns any way at each step, back on itself too.
        let steps = winding(&mut s, if case % 2 == 0 { 0.08 } else { 0.5 });
        let casing = s.range(0.4, 12.0);
        let curve = flat(&steps);
        let r = bands(&format!("case {case}"), &curve, casing);
        let style = RouteStyle { casing: Mu(casing), fill: Mu(casing - 0.2), dash: None };
        let road = fantasymapcraft_lines::curved_route(&steps, true, &style, &limits, &budget).unwrap();
        assert_eq!(road, r, "case {case}: a road is drawn unlike its curve");
        let vertices = |r: &Route| r.casing.rings().map(|r| r.points().len()).sum::<usize>();
        joined += vertices(&r);
        discs += vertices(&route(&curve, &style, &limits, &LinesBudget { max_steps: 4096, ..budget }).unwrap());
    }
    assert!(joined < discs, "joined bands take {joined} vertices, discs {discs}");
    // A bend of many small turns, each shorter than a band's inner edge would slide on it.
    let bend = (0..=60)
        .map(|k| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(k) / 80.0);
            grid([2.0 * cos, 2.0 * sin])
        })
        .collect();
    // Each sharp road's curve, and its steps as a curve with corners as hard as they are.
    let curves = sharp_roads().into_iter().flat_map(|(name, steps)| [(name, flat(&steps)), (name, steps)]);
    for (name, curve) in curves.chain([("a bend tighter than the band", bend)]) {
        for casing in [0.5, 3.0, 12.0] {
            bands(&format!("{name}, {casing} wide"), &curve, casing);
        }
    }
}

/// A step put onto a smooth route's curve, as a road junction is, moves the curve by no more than a
/// sixteenth of its segment, and nowhere past the steps on either side of that segment.
#[test]
fn a_step_put_on_a_smooth_route_shifts_it_little_and_only_beside_it() {
    let mut s = Stream::new(450);
    let (limits, budget) = (Limits::default(), LinesBudget { tolerance: Mu(0.005), ..LinesBudget::default() });
    let spans = |steps: &[GridPoint]| fantasymapcraft_lines::route_spans(steps, true, &limits, &budget).unwrap();
    let mut moved = 0;
    for case in 0..400 {
        // Every other road turns any way at each step, back on itself too.
        let steps = winding(&mut s, if case % 2 == 0 { 0.08 } else { 0.5 });
        let k = (s.word() as usize) % (steps.len() - 1);
        let before = spans(&steps);
        if before[k].len() < 3 {
            continue;
        }
        let at = before[k][1 + (s.word() as usize) % (before[k].len() - 2)];
        let mut with = steps.clone();
        with.insert(k + 1, at);
        let after = spans(&with);
        // Spans not beside the new step, and not beside those: the same points.
        for i in 0..before.len() {
            if i + 1 < k {
                assert_eq!(before[i], after[i], "case {case}: span {i} moved");
            } else if i > k + 1 {
                assert_eq!(before[i], after[i + 1], "case {case}: span {i} moved");
            }
        }
        let (old, new) = (before.concat(), after.concat());
        let shift = |a: &[GridPoint], b: &[GridPoint]| a.iter().map(|&p| crate::to_steps(p, b)).fold(0.0, f64::max);
        let shift = shift(&old, &new).max(shift(&new, &old));
        let (dx, dy) = ((steps[k + 1].x - steps[k].x) as f64, (steps[k + 1].y - steps[k].y) as f64);
        let chord = (dx * dx + dy * dy).sqrt();
        assert!(shift <= chord / 16.0 + 4.0, "case {case}: the curve moved {shift} quanta along a segment of {chord}");
        moved += usize::from(shift > 4.0);
    }
    assert!(moved > 0, "no case moved the curve, so the bound tests nothing");
}
