//! Measuring the wet stroke against the dry one (CONCEPT §2.4, Appendix B.3; what spike S4 was):
//! the colour difference of two pictures and the distance between two silhouettes. The seed of
//! the conformance harness (P1-G4), which will add handoff events and the corpus. C5's limits
//! (the coordinator call amending B.3) are checked with [`delta_e_map`], [`regions_above`],
//! [`tile_means`] and [`hausdorff`].
//!
//! Pictures are premultiplied sRGB RGBA8 rows, as `render` and `gpu` give them; coverage is one
//! byte per pixel, 0 to 255. Nothing here draws: the caller renders both sides (`gpu` and `render`
//! are the same layer, so only a dev crate may hold both).

use craft_render_parity::{Image, ParityError, Report, compare};

/// A picture's colour as `craft-render-parity` expects it: straight (not premultiplied) linear
/// RGB, three samples per pixel. sRGB is decoded by IEC 61966-2-1; alpha is dropped, so compare
/// pictures drawn over an opaque ground. A pixel of alpha 0 is black.
pub fn linear_rgb(rgba: &[u8]) -> Vec<f32> {
    let decode = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = f64::from(p[3]) / 255.0;
            (0..3).map(move |i| if a > 0.0 { decode((f64::from(p[i]) / 255.0 / a).min(1.0)) as f32 } else { 0.0 })
        })
        .collect()
}

/// The CIEDE2000 difference of two `width × height` pictures (mean, worst pixel, and where it is).
pub fn delta_e(width: u32, height: u32, expected: &[u8], actual: &[u8]) -> Result<Report, ParityError> {
    let (e, a) = (linear_rgb(expected), linear_rgb(actual));
    compare(&Image::new(width, height, &e)?, &Image::new(width, height, &a)?)
}

/// The silhouette of `coverage` (`width × height`): the line where it crosses one half, as
/// segments in pixels (`[x0, y0, x1, y1]`, a pixel's centre at `(x + 0.5, y + 0.5)`), by marching
/// squares on the samples at pixel centres with linear interpolation along cell edges. Beyond the
/// picture the coverage is 0, so every silhouette is closed. A saddle cell joins its crossings in
/// the order they come; the distance measured does not depend on that choice by more than a cell.
pub fn silhouette(width: u32, height: u32, coverage: &[u8]) -> Vec<[f64; 4]> {
    let (w, h) = (i64::from(width), i64::from(height));
    let value =
        |x: i64, y: i64| -> f64 { if (0..w).contains(&x) && (0..h).contains(&y) { f64::from(coverage[(y * w + x) as usize]) / 255.0 - 0.5 } else { -0.5 } };
    let mut out = Vec::new();
    for y in -1..h {
        for x in -1..w {
            // Corners in order around the cell, with their positions.
            let corners = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
            let v = corners.map(|(cx, cy)| value(cx, cy));
            let mut crossings = Vec::with_capacity(4);
            for i in 0..4 {
                let j = (i + 1) % 4;
                if (v[i] >= 0.0) != (v[j] >= 0.0) {
                    let t = v[i] / (v[i] - v[j]);
                    let (pi, pj) = (corners[i], corners[j]);
                    let px = pi.0 as f64 + t * (pj.0 - pi.0) as f64 + 0.5;
                    let py = pi.1 as f64 + t * (pj.1 - pi.1) as f64 + 0.5;
                    crossings.push([px, py]);
                }
            }
            for pair in crossings.as_chunks::<2>().0 {
                out.push([pair[0][0], pair[0][1], pair[1][0], pair[1][1]]);
            }
        }
    }
    out
}

/// The distance from `p` to the segment `s`.
fn to_segment(p: [f64; 2], s: &[f64; 4]) -> f64 {
    let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - s[0]) * dx + (p[1] - s[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - s[0] - t * dx).hypot(p[1] - s[1] - t * dy)
}

/// The farthest any point of `a`'s segments (ends and midpoints) lies from `b`'s.
fn directed(a: &[[f64; 4]], b: &[[f64; 4]]) -> f64 {
    let mut worst = 0.0_f64;
    for s in a {
        for p in [[s[0], s[1]], [s[2], s[3]], [(s[0] + s[2]) / 2.0, (s[1] + s[3]) / 2.0]] {
            let near = b.iter().map(|t| to_segment(p, t)).fold(f64::INFINITY, f64::min);
            worst = worst.max(near);
        }
    }
    worst
}

/// The Hausdorff distance, in pixels, between the [`silhouette`]s of two coverages of the same
/// size: 0 when neither has one, infinite when only one has.
pub fn hausdorff(width: u32, height: u32, a: &[u8], b: &[u8]) -> f64 {
    let (sa, sb) = (silhouette(width, height, a), silhouette(width, height, b));
    match (sa.is_empty(), sb.is_empty()) {
        (true, true) => 0.0,
        (false, false) => directed(&sa, &sb).max(directed(&sb, &sa)),
        _ => f64::INFINITY,
    }
}

/// The CIEDE2000 difference of every pixel of two `width × height` pictures, rows top to bottom:
/// each pixel compared alone by `craft-render-parity`, so the metric is exactly [`delta_e`]'s.
pub fn delta_e_map(width: u32, height: u32, expected: &[u8], actual: &[u8]) -> Result<Vec<f64>, ParityError> {
    let (e, a) = (linear_rgb(expected), linear_rgb(actual));
    if e.len() != a.len() || e.len() != width as usize * height as usize * 3 {
        return Err(ParityError::Size { expected: (width, height), actual: (width, height) });
    }
    e.as_chunks::<3>().0.iter().zip(a.as_chunks::<3>().0).map(|(e, a)| Ok(compare(&Image::new(1, 1, e)?, &Image::new(1, 1, a)?)?.max_delta_e)).collect()
}

/// The sizes, in pixels, of the 8-connected regions of a `width × height` map whose values are
/// above `threshold`, largest first.
pub fn regions_above(width: u32, height: u32, map: &[f64], threshold: f64) -> Vec<usize> {
    let (w, h) = (width as usize, height as usize);
    let mut seen = vec![false; w * h];
    let mut sizes = Vec::new();
    for start in 0..w * h {
        if seen[start] || map[start] <= threshold {
            continue;
        }
        seen[start] = true;
        let (mut stack, mut size) = (vec![start], 0);
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, y) = (i % w, i / w);
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = ny * w + nx;
                    if !seen[j] && map[j] > threshold {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        sizes.push(size);
    }
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes
}

/// The mean of a `width × height` map over each `tile × tile` tile with a one-pixel border around
/// it (B.3: "the tile and a one-pixel border"), tiles in rows from the top left.
pub fn tile_means(width: u32, height: u32, map: &[f64], tile: u32) -> Vec<f64> {
    let tile = tile.max(1);
    let mut out = Vec::new();
    for ty in 0..height.div_ceil(tile) {
        for tx in 0..width.div_ceil(tile) {
            let (x0, y0) = ((tx * tile).saturating_sub(1), (ty * tile).saturating_sub(1));
            let (x1, y1) = (((tx + 1) * tile + 1).min(width), ((ty + 1) * tile + 1).min(height));
            let (mut sum, mut n) = (0.0, 0_u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += map[(y * width + x) as usize];
                    n += 1;
                }
            }
            out.push(if n > 0 { sum / n as f64 } else { 0.0 });
        }
    }
    out
}
