//! E5.2, curved labels (N-W-13): each cluster keeps within the stated bound of its curve, a curve
//! drawn right to left is followed the other way and reported, a curve too tight is reported; and
//! E5.4's half in this crate: the same inputs give the same bits, on one thread or many.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, boolean};
use fantasymapcraft_text::{Align, Anchor, Layout, LayoutWarning, TextBudget, TextStyle, layout};

use crate::{Q, Stream, along, arc, at, distance_to, fonts, grid, style};

const NAMES: [&str; 6] = ["Mistral Reach", "The Sundering Sea", "Kharûn", "נהר הירדן", "Wealdmoor Hills", "नदी गंगा"];

fn tight(l: &Layout) -> Option<(std::ops::Range<usize>, Mu)> {
    l.warnings.iter().find_map(|w| match w {
        LayoutWarning::TooTight { clusters, radius, .. } => Some((clusters.clone(), *radius)),
        _ => None,
    })
}

/// Every cluster's baseline (both ends and the middle) lies within the layout's bound of `curve`,
/// one quantum of rounding allowed.
fn within_bound(l: &Layout, curve: &[GridPoint]) {
    let q = 1.0 / Q as f64;
    for c in &l.clusters {
        let mid = [(c.start[0] + c.end[0]) / 2.0, (c.start[1] + c.end[1]) / 2.0];
        for p in [c.start, mid, c.end] {
            let d = distance_to(p, curve);
            assert!(d <= l.bound.0 + q, "cluster {:?} strays {d} from its curve, past the bound {}", c.text, l.bound.0);
        }
    }
}

#[test]
fn glyphs_stay_within_the_bound_of_the_curve() {
    let mut stream = Stream::new(0x7e1);
    for case in 0..48 {
        let name = NAMES[case % NAMES.len()];
        let size = stream.range(4.0, 30.0);
        // A gentle arch or bowl, drawn left to right: a radius of 6 to 40 ems.
        let radius = size * stream.range(6.0, 40.0);
        // Long enough to hold the name.
        let needed = 0.7 * size * name.chars().count() as f64 * 1.3 / (std::f64::consts::TAU * radius);
        let span = stream.range(0.05, 0.3).max(needed).min(0.45);
        let middle = if case % 2 == 0 { 0.75 } else { 0.25 };
        let (from, to) = if middle == 0.75 { (middle - span / 2.0, middle + span / 2.0) } else { (middle + span / 2.0, middle - span / 2.0) };
        let curve = arc(stream.range(-500.0, 500.0), stream.range(-500.0, 500.0), radius, from, to);
        let s = TextStyle { align: [Align::Start, Align::Centre, Align::End][case % 3], ..style(size) };
        let l = along(name, &s, &curve);
        assert!(tight(&l).is_none(), "case {case}: a gentle curve reported too tight: {:?}", l.warnings);
        assert!(l.warnings.is_empty(), "case {case}: {:?}", l.warnings);
        assert!(!l.clusters.is_empty());
        within_bound(&l, &curve);
        // Clusters follow one another along the curve: each starts where the one before ends.
        for w in l.clusters.windows(2) {
            let (dx, dy) = (w[1].start[0] - w[0].end[0], w[1].start[1] - w[0].end[1]);
            let gap = (dx * dx + dy * dy).sqrt();
            assert!(gap <= 2.0 * l.bound.0, "case {case}: a gap of {gap} between clusters");
        }
    }
    // A bend tighter than the letters allow is reported, over the clusters on it, and the label is
    // still laid out in full.
    let curve = arc(0.0, 0.0, 12.0, 0.55, 0.95);
    let l = along("Hairpin Bend", &style(20.0), &curve);
    let (clusters, radius) = tight(&l).expect("a curve far too tight is reported");
    assert!(radius.0 < 20.0 * 1.5 && !clusters.is_empty() && clusters.end <= l.clusters.len());
    assert_eq!(l.clusters.len(), at("Hairpin Bend", &style(20.0)).clusters.len());
    // A sharp corner in an otherwise straight curve is reported where it is, not everywhere.
    let corner = [grid(0.0, 0.0), grid(300.0, 0.0), grid(300.0, -300.0)];
    let l = along("Corner of the World", &TextStyle { align: Align::Centre, ..style(12.0) }, &corner);
    let (clusters, _) = tight(&l).expect("the corner is reported");
    assert!(clusters.len() < l.clusters.len(), "only the clusters near the corner");
}

#[test]
fn a_label_drawn_right_to_left_flips() {
    for name in ["Hill of Crows", "נהר הירדן", "Ash 12 עיר"] {
        for (points, label) in
            [(vec![grid(0.0, 0.0), grid(400.0, 0.0)], "line"), (arc(200.0, 0.0, 300.0, 0.6, 0.9), "arch"), (arc(200.0, -500.0, 600.0, 0.35, 0.15), "bowl")]
        {
            let reversed: Vec<GridPoint> = points.iter().rev().copied().collect();
            let forward = along(name, &style(16.0), &points);
            let backward = along(name, &style(16.0), &reversed);
            assert!(!forward.warnings.contains(&LayoutWarning::Flipped), "{name} {label}");
            assert!(backward.warnings.contains(&LayoutWarning::Flipped), "{name} {label}: drawn right to left, it is reported flipped");
            // Followed the other way it is the same label: upright and in reading order.
            assert_eq!(backward.ink, forward.ink, "{name} {label}");
            assert_eq!(backward.clusters, forward.clusters, "{name} {label}");
            // Upright: each cluster runs left to right, and the ink rises above the baselines.
            for c in &backward.clusters {
                assert!(c.end[0] > c.start[0], "{name} {label}: a cluster runs right to left");
            }
            let ink = backward.ink.bounds().unwrap();
            let lowest_baseline = backward.clusters.iter().map(|c| c.start[1].max(c.end[1])).fold(f64::MIN, f64::max);
            assert!((ink.min().y as f64) / (Q as f64) < lowest_baseline - 16.0 * 0.5, "{name} {label}: the letters hang below the curve");
        }
    }
    // Left, start and end swap with the flip, so the label stays at the same end of the curve.
    let points = vec![grid(400.0, 0.0), grid(0.0, 0.0)];
    let start = along("Ford", &TextStyle { align: Align::Start, ..style(16.0) }, &points);
    assert!(start.clusters.iter().all(|c| c.start[0] > 300.0), "the label stays where the curve starts");
}

#[test]
fn the_same_label_lays_out_the_same_bits_on_one_thread_or_many() {
    let curve = arc(0.0, 400.0, 400.0, 0.62, 0.88);
    let style = TextStyle { halo: 0.1, ..style(18.0) };
    let one: Vec<Layout> = NAMES.iter().map(|n| along(n, &style, &curve)).collect();
    let many: Vec<Layout> = std::thread::scope(|s| {
        let handles: Vec<_> = NAMES.iter().map(|n| s.spawn(|| along(n, &style, &curve))).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(one, many);
    // The halo holds the ink and reaches past it.
    for l in &one {
        let halo = l.halo.as_ref().unwrap();
        let outside = boolean(&l.ink, halo, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
        assert!(outside.is_empty(), "ink outside the halo");
        assert!(halo.twice_area() > l.ink.twice_area() * 3 / 2, "the halo reaches past the ink");
        // The footprint holds the halo, and so the ink.
        let outside = boolean(halo, &l.footprint, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap();
        assert!(outside.is_empty(), "halo outside the footprint");
    }
}

/// The clusters a `TooTight` warning names.
fn reported(l: &Layout) -> Vec<usize> {
    l.warnings
        .iter()
        .filter_map(|w| match w {
            LayoutWarning::TooTight { clusters, .. } => Some(clusters.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn every_cluster_is_within_the_bound_or_reported() {
    let q = 1.0 / Q as f64;
    let mut curves: Vec<(String, Vec<GridPoint>, f64)> = Vec::new();
    // A zigzag whose teeth are a quarter of a "W" wide and 0.14 em high: the chord's ends sit on
    // it, but the baseline's middle does not.
    let tooth = 9.62 / 4.0;
    curves.push(("zigzag".into(), (0..60).map(|i| grid(i as f64 * tooth, if i % 2 == 0 { 0.0 } else { 1.4 })).collect(), 10.0));
    // Seeded zigzags and scribbles, non-convex all.
    let mut stream = Stream::new(0xb0d);
    for k in 0..30 {
        let size = stream.range(4.0, 20.0);
        let n = 4 + (stream.word() % 40) as usize;
        let step = size * stream.range(0.1, 1.5);
        let amp = size * stream.range(0.02, 0.5);
        let points =
            (0..n).map(|i| grid(i as f64 * step + stream.range(0.0, step / 3.0), if i % 2 == 0 { 0.0 } else { amp } + stream.range(-amp, amp) / 3.0)).collect();
        curves.push((format!("seeded {k}"), points, size));
    }
    let (mut checked, mut told_zigzag) = (0, false);
    for (name, curve, size) in &curves {
        // Past its ends a curve runs on straight (a label longer than it overflows there).
        let mut extended = curve.clone();
        let mut ends = curve.iter().copied().filter({
            let mut last = None;
            move |p| last.replace(*p) != Some(*p)
        });
        let (a, b) = (ends.next().unwrap(), ends.next().unwrap());
        let (y, z) = (curve[curve.len() - 2], curve[curve.len() - 1]);
        let far = |from: GridPoint, to: GridPoint| {
            let (dx, dy) = ((to.x - from.x) as f64, (to.y - from.y) as f64);
            let k = 1e8 / (dx * dx + dy * dy).sqrt();
            GridPoint::new(to.x + (dx * k) as i64, to.y + (dy * k) as i64)
        };
        extended.insert(0, far(b, a));
        extended.push(far(y, z));
        for (text, align) in [("W", Align::Start), ("Wave of Mirrors", Align::Centre), ("नदी गंगा", Align::End)] {
            let s = TextStyle { align, ..style(*size) };
            let l = along(text, &s, curve);
            let told = reported(&l);
            told_zigzag |= name == "zigzag" && text == "W" && told == [0];
            for (i, c) in l.clusters.iter().enumerate() {
                if told.contains(&i) {
                    continue;
                }
                checked += 1;
                for k in 0..=16 {
                    let t = k as f64 / 16.0;
                    let p = [c.start[0] + (c.end[0] - c.start[0]) * t, c.start[1] + (c.end[1] - c.start[1]) * t];
                    let d = distance_to(p, &extended);
                    assert!(d <= l.bound.0 + q, "{name} {text:?}: cluster {i} strays {d} past the bound {} unreported", l.bound.0);
                }
            }
        }
    }
    assert!(told_zigzag, "the W on the zigzag is reported");
    assert!(checked > 200, "most clusters are within the bound, not reported: {checked}");
}

#[test]
fn lines_set_off_a_curve_keep_their_spacing_and_report_overflow() {
    let size = 10.0;
    let s = style(size);
    let text = "Mmmmmmmm";
    let width: f64 = at(text, &s).clusters.iter().map(|c| c.advance.0).sum();
    // An arch of 30 ems' radius, 4 % longer than the text.
    let radius = 30.0 * size;
    let turns = width * 1.04 / (std::f64::consts::TAU * radius);
    let arch = arc(0.0, radius, radius, 0.75 - turns / 2.0, 0.75 + turns / 2.0);
    let set_off =
        |offset: f64| layout(text, &s, &fonts(), &Anchor::Curve { points: &arch, offset, flip: false }, &Default::default(), &TextBudget::default()).unwrap();
    for offset in [0.0, 3.0, -3.0, 8.0] {
        let l = set_off(offset);
        // Each cluster starts where the one before ends, set off the curve or on it.
        for w in l.clusters.windows(2) {
            let (dx, dy) = (w[1].start[0] - w[0].end[0], w[1].start[1] - w[0].end[1]);
            let gap = (dx * dx + dy * dy).sqrt();
            assert!(gap < 0.02 * w[0].advance.0, "offset {offset}: a gap of {gap} between clusters");
        }
    }
    // Round the inside of the arch the line needs more of the curve than its advances: it runs off
    // the end, and says so; on the curve and round the outside it fits.
    let overflows = |l: &Layout| l.warnings.iter().any(|w| matches!(w, LayoutWarning::Overflow { .. }));
    assert!(!overflows(&set_off(0.0)) && !overflows(&set_off(3.0)));
    assert!(overflows(&set_off(-3.0)), "a line set inside the arch runs past its end unreported");
}

#[test]
fn a_point_turn_rotates_its_frames_and_keeps_ink_inside_the_footprint() {
    let pivot = GridPoint::new(0, 0);
    let point = GridPoint::new(0, -2048);
    let style = TextStyle { halo: 0.1, ..style(20.0) };
    let fonts = fonts();
    let limits = Limits::default();
    let budget = TextBudget::default();
    let level = layout("Harrowmere", &style, &fonts, &Anchor::Point(point), &limits, &budget).unwrap();
    let lay = |turns| layout("Harrowmere", &style, &fonts, &Anchor::RotatedPoint { point, pivot, turns }, &limits, &budget).unwrap();
    assert_eq!(lay(0.0), level, "a zero turn keeps every layout value");
    let turned = lay(0.25);
    let (a, b) = (level.ink.bounds().unwrap(), turned.ink.bounds().unwrap());
    assert!(a.max().x - a.min().x > a.max().y - a.min().y);
    assert!(b.max().y - b.min().y > b.max().x - b.min().x);
    for (old, new) in level.clusters.iter().zip(&turned.clusters) {
        assert_eq!(new.start, [-old.start[1], old.start[0]], "the offset turns about the anchor too");
    }
    let outside = boolean(&turned.ink, &turned.footprint, BoolOp::Difference, &limits, &budget.boolean).unwrap();
    assert!(outside.is_empty(), "the rotated footprint contains all the ink");
}

#[test]
fn a_turned_point_is_checked_against_the_map_where_it_ends_up() {
    let limits = Limits::default();
    let edge = (0..62).map(|b| 1_i64 << b).take_while(|x| GridPoint::new(*x, 0).check(&limits).is_ok()).last().unwrap();
    let (pivot, reach) = (GridPoint::new(edge, 0), edge / 2 + edge);
    let lay = |point, turns| layout("Harrowmere", &style(20.0), &fonts(), &Anchor::RotatedPoint { point, pivot, turns }, &limits, &TextBudget::default());
    // A quarter turn takes "above" to the right and "below" to the left.
    assert!(lay(GridPoint::new(edge, -reach), 0.25).is_err(), "turned off the map");
    assert!(lay(GridPoint::new(edge + reach, 0), 0.5).is_ok(), "off the map only before the turn");
}

/// D272: a weight thickens the letters all round, within their halo and footprint.
#[test]
fn heavier_letters_hold_the_lighter_ones_and_stay_inside_their_footprint() {
    let light = TextStyle { halo: 0.1, ..style(18.0) };
    for name in NAMES {
        let (thin, thick) = (at(name, &light), at(name, &TextStyle { weight: 0.08, ..light }));
        let outside = |a: &fantasymapcraft_geom::MultiPolygon, b: &fantasymapcraft_geom::MultiPolygon| {
            !boolean(a, b, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap().is_empty()
        };
        assert!(!outside(&thin.ink, &thick.ink) && outside(&thick.ink, &thin.ink), "{name}: thicker all round");
        assert!(!outside(&thick.ink, thick.halo.as_ref().unwrap()) && !outside(thick.halo.as_ref().unwrap(), &thick.footprint), "{name}");
    }
}
