//! The reference frames of the isolation diagnostic ([`super::run::CaseResult::isolation`]): a
//! stroke's lattice look drawn by **exact area**, from the contour both sides draw.
//!
//! Both evaluators threshold the stored samples by the same piecewise-linear contour: per lattice
//! cell, the crossings on its edges joined by straight segments, a saddle decided by `brush`'s
//! bilinear decider (`brush::contour`; the wet shader's `cell_inside`, `gpu::lattice::cell_inside`).
//! Inside one cell each level's region is therefore one convex polygon (a triangle, a quadrilateral,
//! a pentagon, a hexagon for a joined saddle, the whole cell) or two triangles (a separated saddle).
//! [`level_pieces`] builds those polygons, and every area here is the exact area of their
//! intersections with a pixel, by convex clipping and the shoelace formula in `f64`: no point
//! sampling.
//!
//! Two compositions of the levels, which differ where more than one level's edge crosses a pixel:
//!
//! - [`Composition::Pointwise`]: the levels composed at every point, `1 − Π (1 − tone · inside)`,
//!   then averaged over the pixel. This is what the wet pass does at each of its 8 samples before it
//!   resolves (`lattice.wgsl`), so the wet frame against this reference is its antialiasing alone.
//! - [`Composition::ByArea`]: each level's area coverage first, the levels then laid over each
//!   other at `tone · area` (src-over). This is what `render` does with the painted builder's one
//!   fill per level (coordinator call C10's dry reference), so the dry frame against this reference
//!   is its fitting, grid rounding and area antialiasing alone.
//!
//! The two references against each other are the composition difference alone.

use super::draw::ViewRect;
use super::measure::Picture;
use fantasymapcraft_marks::{Level, Look, SampleStore, crossing, saddle_joins};

/// How the levels are composed over a pixel (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Composition {
    Pointwise,
    ByArea,
}

type Poly = Vec<[f64; 2]>;

/// The region of `level` inside the cell with corners `tl`, `tr`, `bl`, `br`, as convex polygons in
/// the cell's coordinates (`[0, 1]²`, `y` down): none, one, or two triangles for a saddle whose
/// inside corners are not joined. The same region as `gpu::lattice::cell_inside`.
pub fn level_pieces(tl: f32, tr: f32, bl: f32, br: f32, level: Level) -> Vec<Poly> {
    let inside = [tl, tr, br, bl].map(|v| level.inside(v));
    let n = inside.iter().filter(|i| **i).count();
    if n == 0 {
        return Vec::new();
    }
    if n == 4 {
        return vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]];
    }
    let t = |a: f32, b: f32| crossing(a, b, level).unwrap_or(0.0);
    // The crossing on each edge, walking clockwise (y down): top, right, bottom (from br to bl),
    // left (from bl to tl).
    let pt = [t(tl, tr), 0.0];
    let pr = [1.0, t(tr, br)];
    let pb = [t(bl, br), 1.0];
    let pl = [0.0, t(tl, bl)];
    let [itl, _, ibr, _] = inside;
    if n == 2 && itl == ibr {
        // A saddle.
        let joined = saddle_joins(tl, tr, bl, br, level);
        if !joined {
            return if itl { vec![vec![[0.0, 0.0], pt, pl], vec![[1.0, 1.0], pb, pr]] } else { vec![vec![[1.0, 0.0], pr, pt], vec![[0.0, 1.0], pl, pb]] };
        }
    }
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let crossings = [pt, pr, pb, pl];
    let mut poly = Vec::with_capacity(6);
    for k in 0..4 {
        if inside[k] {
            poly.push(corners[k]);
        }
        if inside[k] != inside[(k + 1) % 4] {
            poly.push(crossings[k]);
        }
    }
    vec![poly]
}

fn twice_signed_area(p: &[[f64; 2]]) -> f64 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// The area of a polygon.
pub fn area(p: &[[f64; 2]]) -> f64 {
    if p.len() < 3 { 0.0 } else { twice_signed_area(p).abs() / 2.0 }
}

/// `subject` clipped to the convex polygon `clip` (Sutherland–Hodgman; either orientation).
pub fn clip(subject: &[[f64; 2]], clip: &[[f64; 2]]) -> Poly {
    let sign = twice_signed_area(clip).signum();
    if sign == 0.0 {
        return Vec::new();
    }
    let mut out: Poly = subject.to_vec();
    for i in 0..clip.len() {
        if out.is_empty() {
            break;
        }
        let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
        let side = |p: [f64; 2]| sign * ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]));
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (p, q) = (input[j], input[(j + 1) % input.len()]);
            let (sp, sq) = (side(p), side(q));
            if sp >= 0.0 {
                out.push(p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                let t = sp / (sp - sq);
                out.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]);
            }
        }
    }
    out
}

/// The part of the cell with samples `[tl, tr, bl, br]` inside `window` (a convex polygon in the
/// cell's coordinates): each level's exact area there, and the integral of the pointwise composite
/// opacity `1 − Π (1 − tone · inside)` over it, both in the cell's units of area. The pointwise
/// integral expands the product over the sets of levels:
/// `Σ_S (−1)^{|S|+1} Π_{k∈S} tone_k · area(∩_{k∈S} level_k)`.
pub fn cell_coverage(samples: [f32; 4], levels: &[(Level, f64)], window: &[[f64; 2]]) -> (Vec<f64>, f64) {
    let [tl, tr, bl, br] = samples;
    let pieces: Vec<Vec<Poly>> =
        levels.iter().map(|(l, _)| level_pieces(tl, tr, bl, br, *l).into_iter().map(|p| clip(&p, window)).filter(|p| p.len() >= 3).collect()).collect();
    let cov = pieces.iter().map(|ps| ps.iter().map(|p| area(p)).sum::<f64>()).collect();
    let mut pointwise = 0.0;
    for mask in 1u32..(1 << levels.len()) {
        let members: Vec<usize> = (0..levels.len()).filter(|k| mask & (1 << k) != 0).collect();
        let mut parts: Vec<Poly> = vec![window.to_vec()];
        for &k in &members {
            parts = parts.iter().flat_map(|a| pieces[k].iter().map(|b| clip(a, b))).filter(|p| p.len() >= 3).collect();
        }
        let a: f64 = parts.iter().map(|p| area(p)).sum();
        let weight: f64 = members.iter().map(|&k| levels[k].1).product();
        pointwise += if members.len() % 2 == 1 { weight * a } else { -weight * a };
    }
    (cov, pointwise)
}

/// One pixel's exact coverages: each level's area, and the pointwise composite's mean opacity
/// (`1 − Π (1 − tone · inside)` averaged), both as fractions of the pixel.
fn pixel(store: &SampleStore, levels: &[(Level, f64)], pitch: f64, rect: [f64; 4]) -> (Vec<f64>, f64) {
    // The pixel in lattice units.
    let [x0, y0, x1, y1] = rect.map(|v| v / pitch);
    let px_area = (x1 - x0) * (y1 - y0);
    let mut cov = vec![0.0; levels.len()];
    let mut pointwise = 0.0;
    for j in (y0.floor() as i64)..(y1.ceil() as i64) {
        for i in (x0.floor() as i64)..(x1.ceil() as i64) {
            let (fi, fj) = (i as f64, j as f64);
            let bx = [(x0 - fi).max(0.0), (y0 - fj).max(0.0), (x1 - fi).min(1.0), (y1 - fj).min(1.0)];
            if bx[2] <= bx[0] || bx[3] <= bx[1] {
                continue;
            }
            let window = [[bx[0], bx[1]], [bx[2], bx[1]], [bx[2], bx[3]], [bx[0], bx[3]]];
            let (tl, tr, bl, br) = (store.get(i, j), store.get(i + 1, j), store.get(i, j + 1), store.get(i + 1, j + 1));
            let (c, p) = cell_coverage([tl, tr, bl, br], levels, &window);
            for (k, a) in c.iter().enumerate() {
                cov[k] += a;
            }
            pointwise += p;
        }
    }
    (cov.into_iter().map(|c| (c / px_area).clamp(0.0, 1.0)).collect(), (pointwise / px_area).clamp(0.0, 1.0))
}

/// The reference frame of a stroke's look over `view` in `composition`, with each level's exact
/// coverage mask; computed wherever either `near` picture has ink within two pixels (elsewhere no
/// level reaches, and the frame is paper).
pub fn reference_picture(
    store: &SampleStore,
    look: &Look,
    view: &ViewRect,
    ink: [u8; 4],
    paper: [u8; 4],
    near: &[&Picture],
    composition: Composition,
) -> Picture {
    let (w, h) = (view.width, view.height);
    let levels: Vec<(Level, f64)> = look
        .levels()
        .into_iter()
        .map(|(t, tone)| (if look.has_deposit() { Level::at_least(t) } else { Level::SILHOUETTE }, tone * f64::from(ink[3]) / 255.0))
        .collect();
    let pitch = f64::from(look.pitch());
    let qpp = view.qpp as f64;
    let mut inked = vec![false; (w * h) as usize];
    for p in near {
        for l in &p.levels {
            for (i, v) in l.iter().enumerate() {
                inked[i] |= *v > 0;
            }
        }
    }
    let near_ink =
        |x: u32, y: u32| (y.saturating_sub(2)..(y + 3).min(h)).any(|ny| (x.saturating_sub(2)..(x + 3).min(w)).any(|nx| inked[(ny * w + nx) as usize]));
    let mut masks = vec![vec![0u8; (w * h) as usize]; levels.len()];
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let mut c = [f64::from(paper[0]), f64::from(paper[1]), f64::from(paper[2])];
            if near_ink(x, y) {
                let x0 = view.origin[0] as f64 + f64::from(x) * qpp;
                let y0 = view.origin[1] as f64 + f64::from(y) * qpp;
                let (cov, pointwise) = pixel(store, &levels, pitch, [x0, y0, x0 + qpp, y0 + qpp]);
                for (k, a) in cov.iter().enumerate() {
                    masks[k][i] = (a * 255.0).round() as u8;
                }
                match composition {
                    Composition::Pointwise => {
                        for (ch, v) in c.iter_mut().enumerate() {
                            *v = f64::from(ink[ch]) * pointwise + *v * (1.0 - pointwise);
                        }
                    }
                    Composition::ByArea => {
                        for (k, a) in cov.iter().enumerate() {
                            let alpha = levels[k].1 * a;
                            for (ch, v) in c.iter_mut().enumerate() {
                                *v = f64::from(ink[ch]) * alpha + *v * (1.0 - alpha);
                            }
                        }
                    }
                }
            }
            rgba.extend(c.iter().map(|v| v.round() as u8));
            rgba.push(255);
        }
    }
    Picture { width: w, height: h, rgba, levels: masks }
}
