//! Posterised fields (D239 AP4): a field sampled on a grid over the page and contoured at a level
//! by marching squares, each contour with the region above the level on its left, so non-zero
//! winding gives islands and holes exactly; and the simplification and smoothing its contours get.
//! Used by the mottle ([`crate::mottle`]) and the edge's tone ([`crate::tone`]).
//!
//! **Canonical**: only `+ − × ÷ √` and `floor`.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_pack::Colour;

use crate::mottle::MAX_LEVEL_POINTS;
use crate::stain::{At, Mark};

/// The inks of the paper's tone, made from the sheet's own colour so that they stay in the
/// paper's hue whatever its tint (a fixed amber reads peach on fresh cream and olive on an aged
/// tan): a darker shade of it, a little warmer; a lighter one; and grime, darker and warmer still.
#[derive(Clone, Copy)]
pub(crate) enum Ink {
    Shade,
    Light,
    Grime,
}

impl Ink {
    pub(crate) fn of(self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        let f = |c: u8, k: f64| (f64::from(c) * k + 0.5).floor().clamp(0.0, 255.0) as u8;
        let up = |c: u8| (f64::from(c) + (255.0 - f64::from(c)) * 0.5 + 0.5).floor().clamp(0.0, 255.0) as u8;
        match self {
            Ink::Shade => [f(r, 0.7), f(g, 0.56), f(b, 0.4)],
            Ink::Light => [up(r), up(g), up(b)],
            Ink::Grime => [f(r, 0.45), f(g, 0.3), f(b, 0.15)],
        }
    }
}

/// The region of `grid` above `t`, on the page `at` places it on: its contours, each simplified
/// and smoothed, those under three cells left out; none when nothing is left or when they come to
/// more than [`MAX_LEVEL_POINTS`] points, or than `left`, what the sheet's cuts may still come to.
/// `sharp` (recipe 10, whose sheet may reach the page's corners): one over a corner of the page keeps it whole.
pub(crate) fn region(grid: &Grid, t: f64, at: &At, sharp: bool, left: &mut u64, limits: &Limits) -> Result<Option<MultiPolygon>, GeomError> {
    let cell = grid.cell;
    let mut loops = Vec::new();
    let mut points = 0u64;
    for ring in grid.contours(t) {
        if shoelace(&ring).abs() < 3.0 * cell * cell {
            continue;
        }
        // A corner of the page, or past it, where a level's edge lies on or past the page's.
        let past = |v: f64, side: f64| v < 1.0 || v > side - 1.0;
        let whole = |[x, y]: [f64; 2]| sharp && past(x, at.w) && past(y, at.h);
        let ring = smoothed(&simplified(&ring, 0.55 * cell), cell, whole);
        points += ring.len() as u64;
        loops.push(ring.iter().map(|&[x, y]| at.point(x, y)).collect::<Result<Vec<GridPoint>, GeomError>>()?);
    }
    if loops.is_empty() || points > MAX_LEVEL_POINTS.min(*left) {
        return Ok(None);
    }
    *left -= points;
    let region = MultiPolygon::from_loops(&loops, limits, &BooleanBudget::default())?;
    Ok((!region.is_empty()).then_some(region))
}

/// A field's nested `levels` (each a region and its opacity, the widest first) in one `ink`, as
/// bands that do not overlap: each level less the next, in the opacity of all it lay under. The
/// same tone, blended once at each point: blended level by level in 8 bits, some ten roundings a
/// field added up to a green cast the inks do not have (D247, #800).
pub(crate) fn bands(levels: &[(MultiPolygon, f64)], [r, g, b]: [u8; 3], limits: &Limits) -> Result<Vec<Mark>, GeomError> {
    let mut marks = Vec::with_capacity(levels.len());
    let mut clear = 1.0;
    for (k, (level, opacity)) in levels.iter().enumerate() {
        // A level's own opacity is a colour's, in 255ths: the look chosen in D247.
        clear *= 1.0 - (opacity * 255.0 + 0.5).floor().clamp(1.0, 255.0) / 255.0;
        let region = match levels.get(k + 1) {
            Some((next, _)) => boolean(level, next, BoolOp::Difference, limits, &BooleanBudget::default())?,
            None => level.clone(),
        };
        if !region.is_empty() {
            let a = ((1.0 - clear) * 255.0 + 0.5).floor().clamp(1.0, 255.0) as u8;
            marks.push(Mark { region, colour: Colour([r, g, b, a]) });
        }
    }
    Ok(marks)
}

/// What stands for "no paper here" around the grid: below every cut.
const PAD: f64 = -1.0e9;

/// A field sampled every `cell` over `[0, w] × [0, h]`, with a band of [`PAD`] around it.
pub(crate) struct Grid {
    nx: usize,
    ny: usize,
    cell: f64,
    v: Vec<f64>,
}

impl Grid {
    pub(crate) fn sample(w: f64, h: f64, cell: f64, f: impl Fn(f64, f64) -> f64) -> Grid {
        let (nx, ny) = ((w / cell).floor() as usize + 4, (h / cell).floor() as usize + 4);
        let mut v = vec![PAD; nx * ny];
        for j in 1..ny - 1 {
            for i in 1..nx - 1 {
                v[j * nx + i] = f((i - 1) as f64 * cell, (j - 1) as f64 * cell);
            }
        }
        Grid { nx, ny, cell, v }
    }

    /// The field turned over, the band around it kept below every level: the region above `−t`
    /// is the region of the field below `t`.
    pub(crate) fn negated(self) -> Grid {
        Grid { v: self.v.into_iter().map(|x| if x == PAD { x } else { -x }).collect(), ..self }
    }

    /// The field's values at `qs` of the way through them in order.
    pub(crate) fn quantiles(&self, qs: &[f64]) -> Vec<f64> {
        let mut s: Vec<f64> = self.v.iter().copied().filter(|&x| x != PAD).collect();
        s.sort_by(f64::total_cmp);
        let last = s.len().saturating_sub(1);
        qs.iter().filter_map(|q| s.get(((last as f64) * q.clamp(0.0, 1.0)).floor() as usize).copied()).collect()
    }

    fn pos(&self, i: usize, j: usize) -> [f64; 2] {
        [(i as f64 - 1.0) * self.cell, (j as f64 - 1.0) * self.cell]
    }

    /// Edge `e`'s ends: `2·k` runs from sample `k` to its right, `2·k + 1` to the sample below.
    fn ends(&self, e: usize) -> ((usize, usize), (usize, usize)) {
        let k = e / 2;
        let (i, j) = (k % self.nx, k / self.nx);
        ((i, j), if e.is_multiple_of(2) { (i + 1, j) } else { (i, j + 1) })
    }

    fn at(&self, (i, j): (usize, usize)) -> f64 {
        self.v[j * self.nx + i]
    }

    /// Where the field crosses `t` along edge `e`.
    fn crossing(&self, e: usize, t: f64) -> [f64; 2] {
        let (p, q) = self.ends(e);
        let (a, b) = (self.at(p), self.at(q));
        let s = if b == a { 0.5 } else { ((t - a) / (b - a)).clamp(0.0, 1.0) };
        let (pa, pb) = (self.pos(p.0, p.1), self.pos(q.0, q.1));
        [pa[0] + (pb[0] - pa[0]) * s, pa[1] + (pb[1] - pa[1]) * s]
    }

    /// The closed contours of `{v > t}`, each with that region on its left (non-zero winding
    /// gives the region).
    pub(crate) fn contours(&self, t: f64) -> Vec<Vec<[f64; 2]>> {
        let nx = self.nx;
        let mut next = vec![usize::MAX; 2 * nx * self.ny];
        let inside = |p: (usize, usize)| self.at(p) > t;
        // An edge's midpoint and, from its outside end to its inside end, its direction.
        let mid = |e: usize| {
            let (p, q) = self.ends(e);
            (
                [(p.0 + q.0) as f64 * 0.5, (p.1 + q.1) as f64 * 0.5],
                if inside(p) { [p.0 as f64 - q.0 as f64, p.1 as f64 - q.1 as f64] } else { [q.0 as f64 - p.0 as f64, q.1 as f64 - p.1 as f64] },
            )
        };
        let mut link = |e: usize, f: usize| {
            let ((me, into), (mf, _)) = (mid(e), mid(f));
            let d = [mf[0] - me[0], mf[1] - me[1]];
            // The inside end on the left of e → f, or the segment runs the other way.
            if d[0] * into[1] - d[1] * into[0] > 0.0 { next[e] = f } else { next[f] = e }
        };
        for j in 0..self.ny - 1 {
            for i in 0..nx - 1 {
                let (a, b, c, d) = (inside((i, j)), inside((i + 1, j)), inside((i + 1, j + 1)), inside((i, j + 1)));
                let code = u8::from(a) << 3 | u8::from(b) << 2 | u8::from(c) << 1 | u8::from(d);
                let (top, bottom, left, right) = (2 * (j * nx + i), 2 * ((j + 1) * nx + i), 2 * (j * nx + i) + 1, 2 * (j * nx + i + 1) + 1);
                let centre = || (self.at((i, j)) + self.at((i + 1, j)) + self.at((i + 1, j + 1)) + self.at((i, j + 1))) * 0.25 > t;
                match code {
                    1 | 14 => link(left, bottom),
                    2 | 13 => link(bottom, right),
                    3 | 12 => link(left, right),
                    4 | 11 => link(top, right),
                    6 | 9 => link(top, bottom),
                    7 | 8 => link(left, top),
                    5 if centre() => {
                        link(top, left);
                        link(bottom, right);
                    }
                    5 => {
                        link(top, right);
                        link(left, bottom);
                    }
                    10 if centre() => {
                        link(top, right);
                        link(left, bottom);
                    }
                    10 => {
                        link(left, top);
                        link(bottom, right);
                    }
                    _ => {}
                }
            }
        }
        let mut seen = vec![false; next.len()];
        let mut out = Vec::new();
        for start in 0..next.len() {
            if seen[start] || next[start] == usize::MAX {
                continue;
            }
            let (mut ring, mut e) = (Vec::new(), start);
            while e != usize::MAX && !seen[e] {
                seen[e] = true;
                ring.push(self.crossing(e, t));
                e = next[e];
            }
            if ring.len() >= 3 {
                out.push(ring);
            }
        }
        out
    }
}

/// The signed area of a closed ring.
fn shoelace(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    (0..n).map(|k| ring[k][0] * ring[(k + 1) % n][1] - ring[(k + 1) % n][0] * ring[k][1]).sum::<f64>() * 0.5
}

/// The squared distance from `p` to the segment `a`–`b`.
fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx * dx + dy * dy;
    let s = if len > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a[0] + dx * s - p[0], a[1] + dy * s - p[1]);
    x * x + y * y
}

/// The closed ring with the points within `eps` of the line through their kept neighbours left
/// out (Ramer–Douglas–Peucker, from its first point and the point farthest from it).
fn simplified(ring: &[[f64; 2]], eps: f64) -> Vec<[f64; 2]> {
    let n = ring.len();
    if n < 4 {
        return ring.to_vec();
    }
    let far = (1..n).max_by(|&a, &b| to_segment(ring[a], ring[0], ring[0]).total_cmp(&to_segment(ring[b], ring[0], ring[0]))).unwrap_or(n / 2);
    let mut keep = vec![false; n + 1];
    (keep[0], keep[far], keep[n]) = (true, true, true);
    let point = |k: usize| ring[k % n];
    let mut stack = vec![(0, far), (far, n)];
    while let Some((a, b)) = stack.pop() {
        let worst = (a + 1..b).map(|k| (to_segment(point(k), point(a), point(b)), k)).max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((d, k)) = worst
            && d > eps * eps
        {
            keep[k] = true;
            stack.push((a, k));
            stack.push((k, b));
        }
    }
    (0..n).filter(|&k| keep[k]).map(|k| ring[k]).collect()
}

/// The closed ring with each corner cut once: a quarter of the way along each side, but at most
/// `most` along it, so where a cut runs along the page's edge (one long side after the
/// simplification) its corners stay where the page's are. A corner that is `whole` is not cut.
fn smoothed(ring: &[[f64; 2]], most: f64, whole: impl Fn([f64; 2]) -> bool) -> Vec<[f64; 2]> {
    let n = ring.len();
    let mut out = Vec::with_capacity(2 * n);
    for k in 0..n {
        let (p, q) = (ring[k], ring[(k + 1) % n]);
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let len = (dx * dx + dy * dy).sqrt();
        let f = if len > 0.0 { (most / len).min(0.25) } else { 0.25 };
        out.push(if whole(p) { p } else { [p[0] + dx * f, p[1] + dy * f] });
        if !whole(q) {
            out.push([q[0] - dx * f, q[1] - dy * f]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Grid, shoelace, simplified, smoothed};

    /// A field above the level everywhere on the page: its cut is the whole page, the page's
    /// corners kept (a corner cut a quarter of the way along a side took a large triangle from
    /// each).
    #[test]
    fn a_cut_over_the_whole_page_keeps_its_corners() {
        let (w, h, cell) = (1000.0, 700.0, 5.0);
        let grid = Grid::sample(w, h, cell, |_, _| 1.0);
        let rings = grid.contours(0.5);
        assert_eq!(rings.len(), 1);
        let ring = smoothed(&simplified(&rings[0], 0.55 * cell), cell, |_| false);
        assert!(shoelace(&ring).abs() >= w * h - 4.0 * cell * cell, "{} of {}", shoelace(&ring).abs(), w * h);
    }
}
