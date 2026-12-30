//! The edge's tone (recipe 8; D239 AP4): old paper darkens towards its edges, where hands and air
//! reached it, and stays a little lighter in the middle. Ported from the R3.3a spike
//! (`plan/spikes/vector-paper`, our own code) and made canonical; it follows the sheet's `age`,
//! as the spike's unset wear does: none at age 0.
//!
//! Each part is a field over the page posterised at fixed levels ([`crate::poster`]): each band
//! between two levels is one faint translucent [`Mark`], a little stronger than the one outside it,
//! so the tone changes in small, even steps:
//!
//! - the **vignette**: an ellipse's distance from the page's centre, its levels past 55 % of the
//!   way to the edge, in a darker shade of the sheet's colour, deepest in the corners;
//! - its **light**: a smaller ellipse a little above the centre, its levels within it, in a lighter
//!   shade, so the middle, less handled, looks less aged;
//! - the **grime**: each point's distance to the torn edge itself (so it follows every nick and is
//!   deepest in the notches and corners), pushed about by a slow noise and roughened by a finer
//!   one, at nine levels in a dark, warm grime.
//!
//! The darkened rim that hugs the edge is drawn by [`crate::edge`] ([`crate::edge::RIM_BANDS`]).
//!
//! **Bounded** as the mottle is: each grid has at most [`MAX_GRID_SIDE`] samples a side, and a
//! level too long for what is left of the sheet's points is left out, so the tone is built from at most
//! [`MAX_TONE_POINTS`] points (before each mark is kept to the sheet). The distance field takes
//! the outline's points, each segment longer than half a cell split, and two passes over the grid.
//!
//! **Canonical**: only `+ − × ÷ √`, `floor` and this crate's noise.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GeomError, GridRect, MultiPolygon};

use crate::mottle::MAX_GRID_SIDE;
use crate::noise::{derive, fbm2};
use crate::poster::{Grid, Ink, bands, region};
use crate::stain::{At, Mark};

const GRIME: u64 = 34;
const GRIME_FINE: u64 = 35;

/// The vignette's levels: how many, between 55 % of the way from the centre and the edge.
const VIGNETTE_LEVELS: usize = 6;
/// The light's levels: how far out each reaches (a share of its radius) and its opacity at age 1.
const LIGHT_LEVELS: [(f64, f64); 4] = [(0.9, 0.018), (0.7, 0.027), (0.45, 0.036), (0.25, 0.045)];
/// The grime's levels.
const GRIME_LEVELS: [f64; 9] = [0.12, 0.22, 0.32, 0.42, 0.52, 0.62, 0.72, 0.82, 0.92];

/// The most points the levels come to together; a level past it is left out. 12,960 measured
/// sheets, of nine page shapes and three ages, came to 6,722 at most: none was.
const CUT_POINTS: u64 = 1 << 14;

/// The most points the edge's tone is built from: each level bounds two bands.
pub const MAX_TONE_POINTS: u64 = 2 * CUT_POINTS;

/// The tone of a sheet of `age` and colour `paper` on `page` with trimmed `outline`, seeded by
/// `seed`, in drawing order (the vignette and its light, then the grime, which the caller draws
/// over the mottle): none at age 0. Each mark is the page's: the caller keeps it to the sheet.
/// `sharp` as [`region`] takes it.
pub(crate) fn tone(
    age: f64,
    paper: [u8; 3],
    page: GridRect,
    outline: &MultiPolygon,
    seed: u64,
    sharp: bool,
    limits: &Limits,
) -> Result<(Vec<Mark>, Vec<Mark>), GeomError> {
    if age <= 0.0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    let u = w.min(h) / 1000.0;
    let at = At { origin: page.min(), w, h };
    let floor_cell = w.max(h) / f64::from(MAX_GRID_SIDE - 4);
    let v = 0.9 * age;

    let (mut levels, mut left) = (Vec::new(), CUT_POINTS);
    // The vignette: an ellipse 0.72 of the page each way about its centre, darker past 55 %.
    let cell = (8.0 * u).max(floor_cell);
    let ellipse = |cx: f64, cy: f64, r: f64| {
        Grid::sample(w, h, cell, move |x, y| {
            let (a, b) = ((x - cx) / (r * w), (y - cy) / (r * h));
            a * a + b * b
        })
    };
    let grid = ellipse(0.5 * w, 0.5 * h, 0.72);
    for k in 0..VIGNETTE_LEVELS {
        let t = 0.55 + 0.45 * (k as f64 + 0.5) / VIGNETTE_LEVELS as f64;
        if let Some(region) = region(&grid, t * t, &at, sharp, &mut left, limits)? {
            levels.push((region, 0.3 * v / VIGNETTE_LEVELS as f64));
        }
    }
    let mut under = bands(&levels, Ink::Shade.of(paper), limits)?;
    // Its light: within an ellipse 0.6 of the page about a point a little above the centre.
    let lit = ellipse(0.5 * w, 0.48 * h, 0.6);
    let inside = lit.negated();
    levels.clear();
    for (reach, alpha) in LIGHT_LEVELS {
        if let Some(region) = region(&inside, -(reach * reach), &at, sharp, &mut left, limits)? {
            levels.push((region, alpha * v));
        }
    }
    under.extend(bands(&levels, Ink::Light.of(paper), limits)?);

    // The grime: the distance to the torn edge, wider with age, pushed about and roughened.
    let cell = (5.0 * u).max(floor_cell);
    let wide = (45.0 + 200.0 * v) * u;
    let (slow, fine) = (derive(seed, GRIME), derive(seed, GRIME_FINE));
    let near = Nearest::new(outline, page, w, h, cell);
    let grid = Grid::sample(w, h, cell, |x, y| {
        let d = near.at(x, y) + fbm2(slow, x / (170.0 * u), y / (170.0 * u), 4) * wide * 0.7;
        let q = (1.0 - d / wide).max(0.0);
        q * q.sqrt() + fbm2(fine, x / (45.0 * u), y / (45.0 * u), 3) * 0.15
    });
    let alpha = 0.03 * (0.35 + 0.65 * v);
    levels.clear();
    for t in GRIME_LEVELS {
        if let Some(region) = region(&grid, t, &at, sharp, &mut left, limits)? {
            levels.push((region, alpha));
        }
    }
    Ok((under, bands(&levels, Ink::Grime.of(paper), limits)?))
}

/// The distance from each sample of a grid over the page to the nearest point of the outline:
/// each sample keeps the outline point nearest it found, seeded from the points themselves and
/// passed on to its neighbours in a pass forward and a pass back (the vector propagation of a
/// Euclidean distance transform; near-exact, and the same on every target).
struct Nearest {
    nx: usize,
    ny: usize,
    cell: f64,
    near: Vec<Option<[f64; 2]>>,
}

impl Nearest {
    fn new(outline: &MultiPolygon, page: GridRect, w: f64, h: f64, cell: f64) -> Nearest {
        let (nx, ny) = ((w / cell).floor() as usize + 4, (h / cell).floor() as usize + 4);
        let mut this = Nearest { nx, ny, cell, near: vec![None; nx * ny] };
        let (ox, oy) = (page.min().x as f64, page.min().y as f64);
        for ring in outline.rings() {
            let pts = ring.points();
            for (k, p) in pts.iter().enumerate() {
                let a = [p.x as f64 - ox, p.y as f64 - oy];
                let q = pts.get((k + 1) % pts.len()).map_or(a, |q| [q.x as f64 - ox, q.y as f64 - oy]);
                let (dx, dy) = (q[0] - a[0], q[1] - a[1]);
                // Split a segment longer than half a cell, so no sample misses the edge between.
                let n = ((dx * dx + dy * dy).sqrt() / (0.5 * cell)).floor() as usize + 1;
                for s in 0..n {
                    let f = s as f64 / n as f64;
                    this.seed([a[0] + dx * f, a[1] + dy * f]);
                }
            }
        }
        this.pass(true);
        this.pass(false);
        this
    }

    fn pos(&self, i: usize, j: usize) -> [f64; 2] {
        [(i as f64 - 1.0) * self.cell, (j as f64 - 1.0) * self.cell]
    }

    fn index(&self, x: f64, y: f64) -> usize {
        let i = ((x / self.cell + 1.5).floor().max(0.0) as usize).min(self.nx - 1);
        let j = ((y / self.cell + 1.5).floor().max(0.0) as usize).min(self.ny - 1);
        j * self.nx + i
    }

    fn offer(&mut self, k: usize, site: [f64; 2]) {
        let (i, j) = (k % self.nx, k / self.nx);
        let p = self.pos(i, j);
        let d = |s: [f64; 2]| (s[0] - p[0]) * (s[0] - p[0]) + (s[1] - p[1]) * (s[1] - p[1]);
        if let Some(slot) = self.near.get_mut(k)
            && slot.is_none_or(|now| d(site) < d(now))
        {
            *slot = Some(site);
        }
    }

    fn seed(&mut self, site: [f64; 2]) {
        let k = self.index(site[0], site[1]);
        self.offer(k, site);
    }

    /// One pass over the grid, forward (from the top left) or back, each sample offered what its
    /// already visited neighbours hold.
    fn pass(&mut self, forward: bool) {
        let (nx, ny) = (self.nx as isize, self.ny as isize);
        let s: isize = if forward { 1 } else { -1 };
        let behind = [(-s, 0), (-s, -s), (0, -s), (s, -s)];
        let order: Vec<isize> = if forward { (0..nx * ny).collect() } else { (0..nx * ny).rev().collect() };
        for k in order {
            let (i, j) = (k % nx, k / nx);
            for (di, dj) in behind {
                let (a, b) = (i + di, j + dj);
                if (0..nx).contains(&a)
                    && (0..ny).contains(&b)
                    && let Some(&Some(site)) = self.near.get((b * nx + a) as usize)
                {
                    self.offer(k as usize, site);
                }
            }
        }
    }

    /// The distance from (`x`, `y`) to the outline point nearest the sample it falls on.
    fn at(&self, x: f64, y: f64) -> f64 {
        match self.near.get(self.index(x, y)).copied().flatten() {
            Some(s) => ((s[0] - x) * (s[0] - x) + (s[1] - y) * (s[1] - y)).sqrt(),
            None => f64::MAX,
        }
    }
}
