//! Stonework seen from the front, the light from the upper left: walls with corners, round towers, battlements, openings, courses
//! of stone and the rock they stand on.

use super::super::form::{Space, bulk, smooth};
use super::super::{Figure, Nib, Tone, closed, line, poly};
use crate::hand::{HandError, V};
use crate::rng::Stream;

/// A piece with corners, `tone` over its pale body, the part right of `edge` (from its foot to its top) in shade.
pub(super) fn block(at: Space, points: &[V], tone: Option<Tone>, edge: Option<[V; 2]>) -> Result<Figure, HandError> {
    let ring = at.path(points);
    let body = poly(&ring)?;
    let mut faces = vec![(Tone::Pale, body.clone())];
    faces.extend(tone.map(|t| (t, body.clone())));
    if let Some([foot, top]) = edge {
        let far = if at.flip { -100.0 } else { 200.0 };
        let right = poly(&at.path(&[foot, top, [far, top[1] + 60.0], [far, foot[1] - 60.0]]))?;
        faces.push((Tone::Dark, crate::hand::combine(&body, &right, fantasymapcraft_geom::BoolOp::Intersection)?));
    }
    Ok(Figure { body: Some(body), faces, lines: vec![line(closed(&ring), 0.44, Nib::Edge)], pressed: Vec::new() })
}

/// A tapering round tower from `foot` to `top` (its middle, its height, half its breadth), `bands` of it coloured by turns.
pub(super) fn tower(at: Space, foot: [f64; 3], top: [f64; 3], bands: u32) -> Result<Vec<Figure>, HandError> {
    let edge = |s: f64, t: f64| {
        let [x, y, half] = std::array::from_fn(|n| foot[n] + (top[n] - foot[n]) * t);
        [x + s * half, y]
    };
    // The light comes from the upper left whichever way it looks.
    let s = if at.flip { -1.0 } else { 1.0 };
    let shade = [edge(0.24 * s, 0.0), edge(0.24 * s, 1.0)];
    let mut out = vec![block(at, &[edge(-1.0, 0.0), edge(-1.0, 1.0), edge(1.0, 1.0), edge(1.0, 0.0)], None, Some(shade))?];
    for k in (0..bands).filter(|k| k % 2 == 1) {
        let (a, b) = (f64::from(k) / f64::from(bands), f64::from(k + 1) / f64::from(bands));
        let bow = |t: f64| [edge(0.0, t)[0], edge(0.0, t)[1] - 1.4];
        let ring = [smooth(&[edge(-1.0, a), bow(a), edge(1.0, a)], 4), smooth(&[edge(1.0, b), bow(b), edge(-1.0, b)], 4)].concat();
        out.push(block(at, &ring, Some(Tone::Roof), None)?);
    }
    Ok(out)
}

/// A rock: its ring, its edges inside it.
pub(super) fn rock(at: Space, ring: &[V], cracks: &[&[V]]) -> Result<Figure, HandError> {
    let page = at.path(ring);
    let (body, faces) = bulk(at, &page, 7.0)?;
    let mut lines = vec![line(closed(&page), 0.56, Nib::Edge)];
    lines.extend(cracks.iter().map(|c| line(at.path(c), 0.42, Nib::Stroke)));
    Ok(Figure { body: Some(body), faces, lines, pressed: Vec::new() })
}

/// A door or a window: dark, with a round head.
pub(super) fn opening(at: Space, [x, y]: V, half: f64, tall: f64) -> Result<Figure, HandError> {
    let ring = [vec![[x - half, y]], smooth(&[[x - half, y + 0.66 * tall], [x, y + tall], [x + half, y + 0.66 * tall]], 4), vec![[x + half, y]]].concat();
    Ok(Figure { faces: vec![(Tone::Black, poly(&at.path(&ring))?)], ..Figure::default() })
}

/// `n` merlons along the top of a stage, from and to across, at `y`.
pub(super) fn battlement(at: Space, [x0, x1]: V, y: f64, n: u32) -> Result<Figure, HandError> {
    let step = (x1 - x0) / f64::from(2 * n - 1);
    let mut ring = vec![[x0, y - 1.0]];
    for k in 0..n {
        let x = x0 + 2.0 * step * f64::from(k);
        ring.extend([[x, y + 5.0], [x + step, y + 5.0]]);
        if k + 1 < n {
            ring.extend([[x + step, y + 1.6], [x + 2.0 * step, y + 1.6]]);
        }
    }
    ring.push([x1, y - 1.0]);
    block(at, &ring, None, None)
}

/// A few courses of stone showing in a wall between two corners.
pub(super) fn courses(at: Space, rng: &mut Stream, [[x0, x1], [y0, y1]]: [V; 2], n: u32) -> Figure {
    let lines = (0..n)
        .map(|k| {
            let y = y0 + (y1 - y0) * (f64::from(k) + 0.5) / f64::from(n);
            let x = rng.range(x0, x1 - 6.0);
            line(at.path(&[[x, y], [x + rng.range(3.6, 6.0), y]]), 0.36, Nib::Texture)
        })
        .collect();
    Figure { lines, ..Figure::default() }
}
