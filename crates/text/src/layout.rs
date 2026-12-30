//! One label laid out: lines shaped, clusters placed at a point or along a curve, glyphs on the
//! grid, the footprint and the halo. Placement along a curve is adapted from
//! storytold/vectorcraft @ 9d050d2b, `crates/text/src/layout/on_path.rs` (`on_path`,
//! `path_steps`), MIT OR Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: one rigid frame per cluster instead of per glyph (a cluster is never
//! split, HP-07 §3.1), its direction the chord under the cluster rather than the tangent at its
//! middle; the curvature correction of spaced type kept only for lines set off the curve, with
//! the curvature through three points instead of `atan2`; no optical margins, path effects, list
//! markers or brackets; a curve that runs right to left is followed the other way (and reported);
//! a curve too tight is reported per cluster instead of bending glyphs; all arithmetic
//! `+ − × ÷ sqrt`.
//!
//! **Along a curve.** Each cluster has a width (its glyphs' advances, never negative: what its
//! baseline spans) and a step to the next (the width plus tracking). A line's clusters take their
//! steps one after another from where [`Align`] puts the line; a line set off the curve is laid out
//! once, then aligned by the arc length it really takes and laid out again, and a line that runs
//! past either end of the curve is reported as [`LayoutWarning::Overflow`]. A cluster at arc length
//! `s` spans `s` to `s + w` (`w` its width, scaled for a line set off the curve): its baseline runs
//! along the chord between those points with its middle on the curve (raised by the line's
//! offset). Its **deviation** is the furthest of the curve's vertices under it from its baseline and
//! of its baseline's ends from the curve's ends under them; the distance between baseline and curve
//! is at most that, everywhere, so checking it against the bound ([`BOUND_EM`] of the size) is a
//! proof, not a sample. That, and the radius of curvature under it (over at least an em) against
//! [`MIN_RADIUS_EM`], decide whether it is in a [`LayoutWarning::TooTight`] range; it is drawn
//! either way.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use fantasymapcraft_geom::{BooleanBudget, GeomError, GridPoint, MultiPolygon, grow};

use crate::curve::{Curve, P, add, cross, length, scale, sub, to_segment};
use crate::error::{LayoutWarning, TextError, within};
use crate::font::FontSet;
use crate::outline::{El, Frame, outline, place};
use crate::shape::{ShapedCluster, shape_line};
use crate::{
    Align, Anchor, BOUND_EM, Layout, MAX_OFFSET, MAX_TOLERANCE_EM, MIN_RADIUS_EM, MIN_TOLERANCE_EM, PlacedCluster, PlacedGlyph, TextBudget, TextStyle,
};

/// A cluster's frame as placed: baseline start and unit direction, and the width its baseline
/// spans, in map units.
struct Placed {
    start: P,
    along: P,
    width: f64,
}

/// Lays out `text` in `style` with `fonts` on `anchor` (see the crate and [module](self) docs).
///
/// Refused, before any work, when a setting or the budget is out of range, the text is empty or
/// over budget, the curve has fewer than two different points or too many, or (after shaping,
/// before any outline) the label has more clusters or glyphs than the budget allows; and when a
/// glyph, the footprint or the halo would leave the map's extent or the boolean budget.
pub fn layout(text: &str, style: &TextStyle, fonts: &FontSet, anchor: &Anchor<'_>, limits: &Limits, budget: &TextBudget) -> Result<Layout, TextError> {
    style.check()?;
    let tolerance_em = within("tolerance_em", budget.tolerance_em, MIN_TOLERANCE_EM, MAX_TOLERANCE_EM)?;
    if let Anchor::RotatedPoint { pivot, turns, .. } = anchor {
        pivot.check(limits)?;
        within("turns", *turns, 0.0, 1.0)?;
    }
    let curve = match anchor {
        Anchor::Point(p) => {
            p.check(limits)?;
            None
        }
        // Its place once turned has to be on the map, not where the offset puts it before.
        Anchor::RotatedPoint { point, pivot, turns } => {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(*turns);
            let (dx, dy) = (point.x as f64 - pivot.x as f64, point.y as f64 - pivot.y as f64);
            let turned = |at: i64, d: f64| fantasymapcraft_base::canon::to_grid(at as f64 + d).unwrap_or(i64::MAX);
            GridPoint::new(turned(pivot.x, cos * dx - sin * dy), turned(pivot.y, sin * dx + cos * dy)).check(limits)?;
            None
        }
        Anchor::Curve { points, offset, .. } => {
            within("offset", *offset, -MAX_OFFSET, MAX_OFFSET)?;
            if points.len() > budget.curve_points() {
                return Err(TextError::TooManyCurvePoints { got: points.len(), max: budget.curve_points() });
            }
            for p in points.iter() {
                p.check(limits)?;
            }
            Some((Curve::new(points).ok_or(TextError::TooFewCurvePoints)?, *offset))
        }
    };
    if text.is_empty() {
        return Err(TextError::NoText);
    }
    if text.len() > budget.text_bytes() {
        return Err(TextError::TooMuchText { bytes: text.len(), max: budget.text_bytes() });
    }
    // Lines split on line feeds (a carriage return before one goes with it).
    let mut lines: Vec<(usize, &str)> = Vec::new();
    let mut at = 0;
    for piece in text.split('\n') {
        lines.push((at, piece.strip_suffix('\r').unwrap_or(piece)));
        at += piece.len() + 1;
        if lines.len() > budget.lines() {
            return Err(TextError::TooManyLines { got: text.split('\n').count(), max: budget.lines() });
        }
    }

    // Shape every line, then check the counts before any outline is drawn.
    let shaped: Vec<Vec<ShapedCluster>> = lines.iter().map(|(start, line)| shape_line(line, *start, fonts)).collect();
    let clusters: usize = shaped.iter().map(Vec::len).sum();
    let glyphs: usize = shaped.iter().flatten().map(|c| c.glyphs.len()).sum();
    let max = budget.clusters();
    if clusters > max {
        return Err(TextError::TooManyClusters { got: clusters, max });
    }
    if glyphs > max.saturating_mul(4) {
        return Err(TextError::TooManyClusters { got: glyphs, max: max.saturating_mul(4) });
    }

    let size = style.size.0;
    let primary = fonts.primary();
    let em = f64::from(primary.units_per_em());
    let ascender = primary.ascender() / em * size;
    let descender = primary.descender() / em * size;
    let lead = style.leading * size;
    let tracking = style.tracking * size;
    let bound = BOUND_EM * size;
    let mut warnings = Vec::new();

    // Each cluster's width (its glyphs' advances, never negative: what its baseline spans) and its
    // step to the next (the width plus tracking, after every cluster but a line's last and outside
    // joining scripts; negative tracking may make it negative).
    let metrics: Vec<Vec<(f64, f64)>> = shaped
        .iter()
        .map(|line| {
            line.iter()
                .enumerate()
                .map(|(k, c)| {
                    let units = fonts.face(c.face).map_or(em, |f| f64::from(f.units_per_em()));
                    let width = (c.advance() as f64 / units * size).max(0.0);
                    let step = if c.joining || k + 1 == line.len() { width } else { width + tracking };
                    (width, step)
                })
                .collect()
        })
        .collect();
    let widths: Vec<f64> = metrics.iter().map(|line| line.iter().map(|m| m.1).sum()).collect();
    let steps: Vec<f64> = metrics.iter().flatten().map(|m| m.1).collect();

    // Where every cluster goes.
    let mut placed: Vec<Placed> = Vec::with_capacity(clusters);
    let mut tight: Vec<(usize, f64, f64)> = Vec::new();
    match &curve {
        None => {
            let p = match anchor {
                Anchor::Point(p) | Anchor::RotatedPoint { point: p, .. } => p,
                Anchor::Curve { .. } => return Err(TextError::TooFewCurvePoints),
            };
            let (ax, ay) = p.to_mu();
            let n = lines.len() as f64;
            let height = ascender + (n - 1.0) * lead + descender;
            let first = ay.0 - height / 2.0 + ascender;
            for (i, (line, w)) in metrics.iter().zip(&widths).enumerate() {
                let y = first + i as f64 * lead;
                let mut x = match style.align {
                    Align::Start => ax.0,
                    Align::Centre => ax.0 - w / 2.0,
                    Align::End => ax.0 - w,
                };
                for &(width, step) in line {
                    placed.push(Placed { start: [x, y], along: [1.0, 0.0], width });
                    x += step;
                }
            }
        }
        Some((curve, offset)) => {
            let length = curve.len();
            let from = |align: Align, w: f64| match align {
                Align::Start => 0.0,
                Align::Centre => (length - w) / 2.0,
                Align::End => length - w,
            };
            // Upright: the widest line's span must run left to right as the map is seen, or right to left when the label
            // asks to read the other way.
            let widest = widths.iter().copied().fold(0.0, f64::max);
            let (a, b) = (curve.at(from(style.align, widest)), curve.at(from(style.align, widest) + widest));
            let other_way = matches!(anchor, Anchor::Curve { flip: true, .. });
            let flipped = (b[0] < a[0]) != other_way;
            let (curve, align) = if flipped {
                warnings.push(LayoutWarning::Flipped);
                let align = match style.align {
                    Align::Start => Align::End,
                    Align::Centre => Align::Centre,
                    Align::End => Align::Start,
                };
                (curve.reversed(), align)
            } else {
                (curve.clone(), style.align)
            };
            let mut overflow = 0.0_f64;
            for (i, (line, w)) in metrics.iter().zip(&widths).enumerate() {
                let raise = offset * size - i as f64 * lead;
                // A line set off the curve takes more or less of it than its advances: lay it out
                // once from where its advances would align it, then align what it took and lay it
                // out again there.
                let lay = |from: f64| {
                    let mut s = from;
                    let mut out = Vec::with_capacity(line.len());
                    for &(width, step) in line {
                        let c = on_curve(&curve, s, width, step, raise, size);
                        s += c.step;
                        out.push(c);
                    }
                    (out, s)
                };
                let (first, end) = lay(from(align, *w));
                let taken = end - from(align, *w);
                let (laid, start) = if raise == 0.0 { (first, from(align, *w)) } else { (lay(from(align, taken)).0, from(align, taken)) };
                let end = start + laid.iter().map(|c| c.step).sum::<f64>();
                overflow = overflow.max(-start).max(end - length);
                for c in laid {
                    let index = placed.len();
                    if c.radius < MIN_RADIUS_EM * size || c.deviation > bound {
                        tight.push((index, c.radius, c.deviation));
                    }
                    placed.push(c.placed);
                }
            }
            // A thousandth of the bound is rounding, not overflow.
            if overflow > bound * 1e-3 {
                warnings.push(LayoutWarning::Overflow { by: Mu(overflow) });
            }
        }
    }
    if let Anchor::RotatedPoint { pivot, turns, .. } = anchor
        && *turns != 0.0
    {
        let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(*turns);
        let (x, y) = pivot.to_mu();
        for p in &mut placed {
            let (dx, dy) = (p.start[0] - x.0, p.start[1] - y.0);
            p.start = [x.0 + cos * dx - sin * dy, y.0 + sin * dx + cos * dy];
            p.along = [cos, sin];
        }
    }
    // Consecutive tight clusters are reported as one range.
    let mut run: Option<(std::ops::Range<usize>, f64, f64)> = None;
    for (i, r, d) in tight {
        run = match run {
            Some((range, rr, dd)) if range.end == i => Some((range.start..i + 1, rr.min(r), dd.max(d))),
            Some((range, rr, dd)) => {
                warnings.push(LayoutWarning::TooTight { clusters: range, radius: Mu(rr), deviation: Mu(dd) });
                Some((i..i + 1, r, d))
            }
            None => Some((i..i + 1, r, d)),
        };
    }
    if let Some((range, r, d)) = run {
        warnings.push(LayoutWarning::TooTight { clusters: range, radius: Mu(r), deviation: Mu(d) });
    }

    // Glyph outlines, each read once per face and glyph. Their vertices are counted as they are
    // drawn against one budget for the whole label, so a face whose glyphs are each just within
    // it cannot multiply it by the clusters.
    let tolerance = Mu((tolerance_em * size).max(1.0 / 1024.0));
    let max_vertices = budget.boolean.max_vertices;
    let mut left = max_vertices;
    let mut cache: BTreeMap<(usize, u32), Option<Arc<Vec<El>>>> = BTreeMap::new();
    let mut out_clusters = Vec::with_capacity(clusters);
    let mut out_glyphs = Vec::with_capacity(glyphs);
    let mut missing: Vec<(usize, char)> = Vec::new();
    let mut unreadable: Vec<(usize, char)> = Vec::new();
    let mut boxed = true;
    let mut boxes: Vec<Vec<GridPoint>> = Vec::with_capacity(clusters);
    // The weight is laid half on each side of the letters' edge.
    let heavier = style.weight * size / 2.0;
    let margin = style.halo * size + heavier;
    for (index, (line, c)) in shaped.iter().enumerate().flat_map(|(l, cs)| cs.iter().map(move |c| (l, c))).enumerate() {
        let Some(p) = placed.get(index) else { continue };
        let face = fonts.face(c.face).unwrap_or(primary);
        let units = f64::from(face.units_per_em());
        let frame = Frame { origin: p.start, along: p.along, scale: size / units };
        let first = out_glyphs.len();
        let mut pen = 0.0;
        let (mut blank, mut notdef_blank) = (false, false);
        for g in &c.glyphs {
            let els = cache.entry((c.face, g.id)).or_insert_with(|| outline(face, g.id).map(Arc::new)).clone();
            let region = match els {
                Some(els) => {
                    let room = BooleanBudget { max_vertices: left, ..budget.boolean };
                    let (region, flattened) =
                        place(&els, &frame, pen + f64::from(g.x_offset), f64::from(g.y_offset), tolerance, limits, &room).map_err(|e| match e {
                            TextError::Geom(GeomError::TooManyVertices { .. }) => TextError::TooManyVertices { max: max_vertices },
                            e => e,
                        })?;
                    // Charged what it was flattened into, or what it resolved to if more (crossings
                    // add points): never less than the work done.
                    let resolved: usize = region.rings().map(|r| r.points().len()).sum();
                    left = left.checked_sub(flattened.max(resolved)).ok_or(TextError::TooManyVertices { max: max_vertices })?;
                    region
                }
                None => {
                    blank = true;
                    MultiPolygon::empty()
                }
            };
            if g.id == 0 && region.is_empty() {
                notdef_blank = true;
            }
            out_glyphs.push(PlacedGlyph { cluster: index, face: c.face, id: g.id, outline: region });
            pen += f64::from(g.x_advance);
        }
        // Name only the characters it concerns: those no face of the set has are missing; the
        // others of a cluster with an unreadable glyph are unreadable.
        let chars: Vec<(usize, char)> = text.get(c.text.clone()).map(|t| t.char_indices().map(|(i, ch)| (c.text.start + i, ch)).collect()).unwrap_or_default();
        let lacking: Vec<(usize, char)> = chars.iter().copied().filter(|&(_, ch)| !fonts.faces().any(|f| f.has_char(ch))).collect();
        if c.missing {
            missing.extend(if lacking.is_empty() { chars.clone() } else { lacking.clone() });
            boxed &= !notdef_blank;
        }
        if blank {
            unreadable.extend(chars.iter().copied().filter(|x| !lacking.contains(x)));
        }
        let ink = out_glyphs.get(first..).unwrap_or_default().iter().flat_map(|g| g.outline.rings().flat_map(|r| r.points().iter().copied()));
        if let Some(b) = footprint_box(&frame, ink, p.width, ascender, descender, margin)? {
            boxes.push(b);
        }
        out_clusters.push(PlacedCluster {
            line,
            text: c.text.clone(),
            rtl: c.rtl,
            face: c.face,
            glyphs: first..out_glyphs.len(),
            start: p.start,
            end: add(p.start, scale(p.along, p.width)),
            advance: Mu(steps.get(index).copied().unwrap_or(p.width)),
            missing: c.missing,
        });
    }
    if !unreadable.is_empty() {
        warnings.insert(0, LayoutWarning::UnreadableGlyphs { chars: unreadable });
    }
    if !missing.is_empty() {
        warnings.insert(0, LayoutWarning::MissingGlyphs { chars: missing, boxed });
    }

    let ink_rings: Vec<&[GridPoint]> = out_glyphs.iter().flat_map(|g| g.outline.rings().map(|r| r.points())).collect();
    let ink = MultiPolygon::from_loops(&ink_rings, limits, &budget.boolean)?;
    let ink = if heavier > 0.0 { grow(&ink, Mu(heavier), tolerance, limits, &budget.boolean)? } else { ink };
    let footprint = MultiPolygon::from_loops(&boxes, limits, &budget.boolean)?;
    let halo = if style.halo > 0.0 { Some(grow(&ink, Mu(style.halo * size), tolerance, limits, &budget.boolean)?) } else { None };
    let bounds = footprint.bounds().map(|b| match halo.as_ref().and_then(MultiPolygon::bounds) {
        Some(h) => b.union(h),
        None => b,
    });
    Ok(Layout { clusters: out_clusters, glyphs: out_glyphs, ink, footprint, bounds, halo, bound: Mu(bound), warnings })
}

/// The unit vector of `v`, or `None` for a zero vector.
fn unit(v: P) -> Option<P> {
    let l = length(v);
    (l > 0.0 && l.is_finite()).then(|| scale(v, 1.0 / l))
}

/// A cluster placed on a curve: its frame, the arc length it takes to the next, the radius of
/// curvature under it and the furthest its baseline strays from the curve.
struct OnCurve {
    placed: Placed,
    step: f64,
    radius: f64,
    deviation: f64,
}

/// The cluster of `width` (its baseline) and `step` (to the next cluster) at arc length `s` on
/// `curve`, its baseline `raise` map units off it.
fn on_curve(curve: &Curve, s: f64, width: f64, step: f64, raise: f64, size: f64) -> OnCurve {
    // The signed curvature under the cluster, through three points an em or its width apart,
    // whichever is more: positive where the curve bends away from the letters' tops.
    let w = width.max(size) / 2.0;
    let centre = s + width / 2.0;
    let (q0, q1, q2) = (curve.at(centre - w), curve.at(centre), curve.at(centre + w));
    let (u, v) = (sub(q1, q0), sub(q2, q1));
    let chord = length(add(u, v));
    let denom = length(u) * length(v) * chord;
    let curvature = if denom > 0.0 { 2.0 * cross(u, v) / denom } else { 0.0 };
    let radius = if curvature != 0.0 { 1.0 / curvature.abs() } else { f64::INFINITY };
    // A line set off the curve lies on the offset line, longer round the outside of a bend and
    // shorter round the inside (`path_steps` upstream): it takes `1 / (1 + κ·raise)` of the curve
    // per unit of its own length.
    let factor = if raise != 0.0 { 1.0 / (1.0 + curvature * raise).clamp(0.25, 4.0) } else { 1.0 };
    let (span, step) = (width * factor, step * factor);
    let (a, b) = (s, s + span);
    let middle = curve.at(s + span / 2.0);
    let h = size / 2.0;
    // Along the chord under the cluster; a cluster with no width (a lone mark) along the curve.
    let along = (span > 0.0)
        .then(|| unit(sub(curve.at(b), curve.at(a))))
        .flatten()
        .or_else(|| unit(sub(curve.at(s + span / 2.0 + h), curve.at(s + span / 2.0 - h))))
        .unwrap_or([1.0, 0.0]);
    let up = [along[1], -along[0]];
    let lift = scale(up, raise);
    let mid = add(middle, lift);
    let start = sub(mid, scale(along, width / 2.0));
    let end = add(mid, scale(along, width / 2.0));
    // How far the baseline strays from the curve under it (set off by the same lift): the furthest
    // of the curve's vertices under it from the baseline, and of the baseline's ends from the
    // curve's points under them. The distance between the two is at most the larger of these, so
    // this bounds it everywhere, not at samples.
    let (pa, pb) = (add(curve.at(a), lift), add(curve.at(b), lift));
    let mut deviation = length(sub(start, pa)).max(length(sub(end, pb))).max(to_segment(pa, start, end)).max(to_segment(pb, start, end));
    for p in curve.vertices_between(a, b) {
        deviation = deviation.max(to_segment(add(p, lift), start, end));
    }
    OnCurve { placed: Placed { start, along, width }, step, radius, deviation }
}

/// A cluster's box: its width by ascender over descender, widened to every ink point its glyphs
/// reach past it (marks before a zero-width base, accents above the ascender, tails below the
/// descender) and a quantum for the corners' rounding, grown by `margin`, in the frame's
/// handedness (every box turns the same way, so their union is plain). `None` when it encloses
/// nothing.
fn footprint_box(
    frame: &Frame,
    ink: impl Iterator<Item = GridPoint>,
    width: f64,
    ascender: f64,
    descender: f64,
    margin: f64,
) -> Result<Option<Vec<GridPoint>>, TextError> {
    let [ux, uy] = frame.along;
    let local = |x: f64, y: f64| -> Result<GridPoint, TextError> {
        let p = [frame.origin[0] + ux * x + uy * y, frame.origin[1] + uy * x - ux * y];
        Ok(GridPoint::from_mu(Mu(p[0]), Mu(p[1]))?)
    };
    let (mut x0, mut x1, mut y0, mut y1) = (0.0, width, -descender, ascender);
    let q = 1.0 / QUANTA_PER_MU as f64;
    for g in ink {
        let (gx, gy) = g.to_mu();
        let (dx, dy) = (gx.0 - frame.origin[0], gy.0 - frame.origin[1]);
        let (x, y) = (dx * ux + dy * uy, dx * uy - dy * ux);
        (x0, x1, y0, y1) = (f64::min(x0, x - q), f64::max(x1, x + q), f64::min(y0, y - q), f64::max(y1, y + q));
    }
    let (x0, x1, y0, y1) = (x0 - margin, x1 + margin, y0 - margin, y1 + margin);
    if x1 - x0 <= q || y1 - y0 <= q {
        return Ok(None);
    }
    Ok(Some(vec![local(x0, y0)?, local(x1, y0)?, local(x1, y1)?, local(x0, y1)?]))
}
