//! The trace report gives the percentiles of the trace it reads.

use craft_testkit::hostile::Rng;
use feelrig::trace::{FrameLine, Line, report};

#[test]
fn report_gives_the_percentiles_of_its_trace() {
    let mut rng = Rng(7);
    let mut lines = Vec::new();
    let mut by_stroke: [Vec<f64>; 3] = Default::default();
    for frame in 0..500u64 {
        let stroke = rng.below(4) as u64;
        let submit = rng.below(10_000) as f64 / 100.0;
        let samples = if stroke == 0 { 0 } else { 1 + rng.below(9) };
        if stroke > 0 {
            by_stroke[stroke as usize - 1].push(submit);
        }
        let line = FrameLine {
            frame,
            stroke: (stroke > 0).then_some(stroke),
            samples,
            sample_to_submit_ms: (stroke > 0).then_some(submit),
            hand_ms: submit / 10.0,
            ..Default::default()
        };
        lines.push(serde_json::to_string(&Line::Frame(line)).unwrap());
    }
    let r = report(&lines.join("\n")).unwrap();
    let check = |values: &[f64], s: &feelrig::trace::Spread| {
        let n = values.len() as f64;
        let at_or_below = |x: f64| values.iter().filter(|v| **v <= x).count() as f64;
        assert_eq!(s.n, values.len());
        assert_eq!(s.max, values.iter().copied().fold(f64::MIN, f64::max));
        for (q, p) in [(0.5, s.p50), (0.95, s.p95)] {
            assert!(values.contains(&p), "a percentile is one of the values");
            assert!(at_or_below(p) >= q * n, "at least {q} of the values are at or below it");
            assert!(values.iter().filter(|v| **v < p).count() as f64 / n < q, "and it is the least such value");
        }
    };
    let all: Vec<f64> = by_stroke.concat();
    check(&all, &r.overall["sample_to_submit_ms"]);
    for (i, values) in by_stroke.iter().enumerate() {
        check(values, &r.strokes[&(i as u64 + 1)]["sample_to_submit_ms"]);
    }
    assert!(report("{\"k\":\"frame\",\"unknown\":1}").is_err());
}
