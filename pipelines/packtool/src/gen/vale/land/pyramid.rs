//! A pyramid, seen toward its corner so that one face is lit and one dark: smooth; stepped, a stair up its face; three
//! together; and an old one with its top gone, half drowned in sand.

use fantasymapcraft_geom::BoolOp;

use super::super::form::{Space, smooth};
use super::super::{Figure, Line, Nib, Room, Tone, closed, line, poly};
use super::{POSES, sand};
use crate::hand::{HandError, V, combine, lerp};
use crate::rng::Stream;

/// A pyramid by its three near feet (left, corner, right) and its top.
#[derive(Clone, Copy)]
struct Shape {
    left: V,
    corner: V,
    right: V,
    top: V,
}

/// `points` as a face, `dark` or lit, `weight` its outline.
fn face(at: Space, points: &[V], dark: bool, weight: f64) -> Result<Figure, HandError> {
    let ring = at.path(points);
    let body = poly(&ring)?;
    let mut faces = vec![(Tone::Pale, body.clone())];
    if dark {
        faces.push((Tone::Dark, body.clone()));
    }
    Ok(Figure { body: Some(body), faces, lines: vec![line(closed(&ring), weight, Nib::Edge)], pressed: Vec::new() })
}

/// Joints between the stones of a face, from its near edge (`a` foot, `b` top) to its far one: `n` courses, a stretch of each.
fn joints(at: Space, rng: &mut Stream, [a, b]: [V; 2], [c, d]: [V; 2], n: u32, often: f64) -> Vec<Line> {
    let mut out = Vec::new();
    for k in 1..n {
        let up = f64::from(k) / f64::from(n);
        let (p, q) = (lerp(a, b, up), lerp(c, d, up));
        let mut t = rng.range(0.02, 0.3);
        while t < 0.94 {
            let long = rng.range(0.06, 0.2);
            if rng.unit() < often {
                out.push(line(at.path(&[lerp(p, q, t), lerp(p, q, (t + long).min(0.97))]), 0.4, Nib::Texture));
                // Now and then an upright joint down from it.
                if rng.unit() < 0.4 {
                    let from = lerp(p, q, (t + long).min(0.97));
                    out.push(line(at.path(&[from, [from[0], from[1] - 0.8 * (b[1] - a[1]) / f64::from(n)]]), 0.36, Nib::Texture));
                }
            }
            t += long + rng.range(0.08, 0.36);
        }
    }
    out
}

fn smooth_one(at: Space, rng: &mut Stream, s: Shape, n: u32) -> Result<Vec<Figure>, HandError> {
    let mut lit = face(at, &[s.left, s.top, s.corner], false, 0.54)?;
    lit.lines.extend(joints(at, rng, [s.corner, s.top], [s.left, s.top], n, 0.5));
    let mut dark = face(at, &[s.corner, s.top, s.right], true, 0.54)?;
    dark.lines.extend(joints(at, rng, [s.corner, s.top], [s.right, s.top], n, 0.8));
    Ok(vec![lit, dark])
}

/// The pyramid in its `shape` (0 to [`POSES`] − 1).
pub(in super::super) fn pyramid(rng: &mut Stream, r: Room, shape: u32) -> Result<Vec<Figure>, HandError> {
    let shape = shape % POSES;
    let at = Space::new(r, 62.0, false);
    let mut out = Vec::new();
    match shape {
        0 => {
            let s = Shape { left: [3.0, 7.0], corner: [58.0, 0.6], right: [97.0, 9.0], top: [50.0 + rng.range(-1.0, 1.0), 60.0] };
            out.extend(smooth_one(at, rng, s, 13)?);
            // The way in, low on the lit face.
            let door = [[36.0, 9.0], [37.0, 15.4], [41.4, 15.0], [41.0, 8.4]];
            out.push(Figure { faces: vec![(Tone::Black, poly(&at.path(&door))?)], ..Figure::default() });
            out.push(sand(at, rng, &[[4.0, 24.0, 2.4], [28.0, 50.0, -1.6], [66.0, 90.0, 0.4]]));
        }
        1 => stepped(at, rng, &mut out)?,
        2 => {
            for (s, n) in [
                (Shape { left: [62.0, 14.0], corner: [83.0, 11.4], right: [98.0, 15.0], top: [80.0, 36.0] }, 6),
                (Shape { left: [2.0, 12.0], corner: [32.0, 8.0], right: [54.0, 13.0], top: [28.0, 45.0] }, 9),
                (Shape { left: [26.0, 5.0], corner: [64.0, 0.4], right: [91.0, 7.0], top: [58.0, 56.0] }, 12),
            ] {
                out.extend(smooth_one(at, rng, s, n)?);
            }
            out.push(sand(at, rng, &[[3.0, 22.0, 5.0], [28.0, 52.0, -1.4], [70.0, 96.0, 2.0]]));
        }
        _ => broken(at, rng, &mut out)?,
    }
    Ok(out)
}

/// Six tiers and a stair between low walls up the lit face to a small house on top.
fn stepped(at: Space, rng: &mut Stream, out: &mut Vec<Figure>) -> Result<(), HandError> {
    let whole = Shape { left: [3.0, 7.0], corner: [61.0, 0.6], right: [97.0, 9.0], top: [52.0, 66.0] };
    let tiers = 6;
    // Where a corner of the tier's foot or roof lies: a share of the way to the top, kept that far out until the step in.
    let at_height = |foot: V, up: f64, out: f64| {
        let q = lerp(foot, whole.top, out);
        [q[0], q[1] + (up - out) * (whole.top[1] - 4.0)]
    };
    let each = 0.125;
    for k in 0..tiers {
        let inward = each * f64::from(k);
        let (low, high) = (inward, inward + each);
        let p = |foot: V, up: f64| at_height(foot, up, inward);
        let (l0, c0, r0) = (p(whole.left, low), p(whole.corner, low), p(whole.right, low));
        let (l1, c1, r1) = (p(whole.left, high), p(whole.corner, high), p(whole.right, high));
        // The walk on top of it, then its two walls.
        let back = [l1[0] + r1[0] - c1[0], l1[1] + r1[1] - c1[1]];
        out.push(face(at, &[l1, back, r1, c1], false, 0.4)?);
        let mut lit = face(at, &[l0, l1, c1, c0], false, 0.46)?;
        lit.lines.extend(joints(at, rng, [c0, c1], [l0, l1], 3, 0.4));
        out.push(lit);
        let mut dark = face(at, &[c0, c1, r1, r0], true, 0.46)?;
        dark.lines.extend(joints(at, rng, [c0, c1], [r0, r1], 3, 0.6));
        out.push(dark);
    }
    // The stair up the middle of the lit side.
    let foot = |t: f64| lerp(whole.left, whole.corner, t);
    let top = each * f64::from(tiers);
    let line_up = |t: f64, up: f64| {
        let q = lerp(foot(t), whole.top, up - 0.012);
        [q[0], q[1] + 1.2]
    };
    let (a, b) = (0.42, 0.7);
    let base = |t: f64| [foot(t)[0] - 1.6, foot(t)[1] - 2.0];
    let mut stair = face(at, &[base(a), line_up(a, top), line_up(b, top), base(b)], false, 0.46)?;
    for k in 1..15 {
        let up = f64::from(k) / 15.0;
        let (p, q) = (lerp(base(a), line_up(a, top), up), lerp(base(b), line_up(b, top), up));
        stair.lines.push(line(at.path(&[lerp(p, q, 0.14), lerp(p, q, 0.86)]), 0.34, Nib::Edge));
    }
    for t in [0.14, 0.86] {
        stair.lines.push(line(at.path(&[lerp(base(a), base(b), t), lerp(line_up(a, top), line_up(b, top), t)]), 0.42, Nib::Edge));
    }
    out.push(stair);
    // The house on top.
    let y = at_height(whole.corner, top, top - each)[1] + 0.6;
    let (x0, xc, x1) = (43.4, 55.0, 61.0);
    out.push(face(at, &[[x0, y + 1.4], [x0, y + 9.4], [xc, y + 8.4], [xc, y]], false, 0.44)?);
    out.push(face(at, &[[xc, y], [xc, y + 8.4], [x1, y + 9.4], [x1, y + 1.6]], true, 0.44)?);
    out.push(face(at, &[[x0 - 1.0, y + 9.4], [x0 - 0.4, y + 12.0], [xc, y + 11.0], [x1 + 0.6, y + 12.0], [x1 + 1.0, y + 9.6], [xc, y + 8.2]], false, 0.44)?);
    let door = [[47.0, y + 1.0], [47.0, y + 6.4], [51.0, y + 6.0], [51.0, y + 0.6]];
    out.push(Figure { faces: vec![(Tone::Black, poly(&at.path(&door))?)], ..Figure::default() });
    out.push(sand(at, rng, &[[2.0, 20.0, 3.0], [66.0, 92.0, 1.0]]));
    Ok(())
}

/// The top gone in ragged steps, blocks slid down its side, sand blown up against it.
fn broken(at: Space, rng: &mut Stream, out: &mut Vec<Figure>) -> Result<(), HandError> {
    let s = Shape { left: [3.0, 2.0], corner: [56.0, -4.0], right: [97.0, 3.0], top: [51.0, 66.0] };
    let ragged = [
        [0.0, 70.0],
        [0.0, 40.0],
        [33.0, 41.6],
        [35.0, 45.6],
        [40.0, 45.0],
        [41.6, 49.0],
        [46.0, 48.0],
        [48.0, 44.0],
        [52.0, 45.0],
        [53.6, 41.0],
        [58.0, 42.0],
        [60.0, 37.0],
        [66.0, 38.0],
        [100.0, 36.0],
        [100.0, 70.0],
    ];
    // The sand's line across its foot.
    let drift = smooth(&[[0.0, 7.0], [12.0, 9.0], [26.0, 14.0], [40.0, 11.0], [54.0, 5.0], [66.0, 9.0], [80.0, 16.0], [92.0, 11.0], [100.0, 7.0]], 5);
    let gone = poly(&at.path(&ragged))?;
    let under = poly(&at.path(&drift.iter().copied().chain([[100.0, -12.0], [0.0, -12.0]]).collect::<Vec<V>>()))?;
    let mut lines = Vec::new();
    for (points, far, dark) in [([s.left, s.top, s.corner], s.left, false), ([s.corner, s.top, s.right], s.right, true)] {
        let kept = combine(&combine(&poly(&at.path(&points))?, &gone, BoolOp::Difference)?, &under, BoolOp::Difference)?;
        let mut faces = vec![(Tone::Pale, kept.clone())];
        if dark {
            faces.push((Tone::Dark, kept.clone()));
        }
        lines.extend(kept.polygons().iter().map(|p| line(closed(&p.outer().points().iter().map(|&q| crate::hand::v(q)).collect::<Vec<V>>()), 0.54, Nib::Edge)));
        // The stones show larger where the casing has gone.
        for l in joints(at, rng, [s.corner, s.top], [far, s.top], 12, 0.85) {
            let inside = l.path.iter().all(|&q| crate::hand::pt(q).is_ok_and(|q| crate::hand::covers(&kept, q)));
            if inside {
                lines.push(l);
            }
        }
        out.push(Figure { body: Some(kept), faces, ..Figure::default() });
    }
    out.push(Figure { lines, ..Figure::default() });
    // Blocks come to rest on the sand.
    for (x, y, w) in [(17.0, 6.0, 5.0), (24.0, 9.6, 4.0), (70.0, 6.4, 6.0), (79.0, 10.0, 4.4), (46.0, 3.0, 4.6)] {
        out.push(face(at, &[[x, y], [x + 0.3, y + 0.62 * w], [x + 0.62 * w, y + 0.5 * w], [x + 0.6 * w, y - 0.1 * w]], false, 0.42)?);
        out.push(face(at, &[[x + 0.6 * w, y - 0.1 * w], [x + 0.62 * w, y + 0.5 * w], [x + w, y + 0.66 * w], [x + w, y + 0.1 * w]], true, 0.42)?);
    }
    // The drifts: their crests and the wind's lines on them.
    let mut dunes = vec![line(at.path(&smooth(&[[2.0, 7.0], [12.0, 9.0], [26.0, 14.0], [40.0, 11.0], [50.0, 6.4]], 5)), 0.6, Nib::Stroke)];
    dunes.push(line(at.path(&smooth(&[[58.0, 5.0], [66.0, 9.0], [80.0, 16.0], [92.0, 11.0], [98.0, 7.4]], 5)), 0.6, Nib::Stroke));
    out.push(Figure { lines: dunes, ..Figure::default() });
    out.push(sand(at, rng, &[[6.0, 26.0, 3.4], [16.0, 36.0, 0.4], [44.0, 68.0, -0.8], [72.0, 94.0, 4.0]]));
    Ok(())
}
