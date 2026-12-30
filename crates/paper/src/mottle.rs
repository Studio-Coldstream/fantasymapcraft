//! Mottle (recipe 7; D239 AP4): the uneven tone of old paper, ported from the R3.3a spike
//! (`plan/spikes/vector-paper`, our own code) and made canonical. It follows the sheet's `age`, as
//! the spike's unset wear does: none at age 0.
//!
//! Three noise fields over the page are posterised: each is cut at a few of its own quantiles,
//! and each band between two cuts is one faint translucent [`Mark`], a little stronger than the one
//! outside it ([`crate::poster::bands`]), so where the field is high the tone deepens in small,
//! even steps, with no visible terraces:
//!
//! - a warped field (gradient noise whose position is itself pushed about by a slower noise), at
//!   ten cuts in a darker, warmer shade of the sheet's colour, the broad clouds;
//! - a slow field at six cuts in a lighter one, paler patches between them;
//! - a fine field at three cuts in the shade, small detail.
//!
//! Each field is sampled on a grid over the page with a band of cells below every cut around it,
//! so each cut's boundary closes, and contoured by marching squares. Each contour runs with the
//! cut's inside on its left, so non-zero winding makes islands and holes exactly; it is then
//! simplified (Ramer–Douglas–Peucker) and smoothed once (corner cutting). Contours smaller than a
//! few cells are left out.
//!
//! **Bounded.** The grid has at most [`MAX_GRID_SIDE`] samples a side (its cells grow on a large
//! sheet), and a cut whose contours come to more than [`MAX_LEVEL_POINTS`] points, or than
//! what is left of the cuts' total, is left out, so
//! a sheet's mottle is built from at most [`MAX_MOTTLE_POINTS`] points (as the folds' bound, before
//! each is kept to the sheet, which adds at most the outline's points where it follows the edge).
//!
//! **Canonical**: only `+ − × ÷ √`, `floor` and this crate's noise.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{GeomError, GridRect};

use crate::noise::{derive, fbm2};
use crate::poster::{Grid, Ink, bands, region};
use crate::stain::{At, Mark};

const MOTTLE: u64 = 30;
const MOTTLE_WARP: u64 = 31;
const MOTTLE_LIGHT: u64 = 32;
const MOTTLE_DETAIL: u64 = 33;

/// The most samples along a side of a field's grid.
pub const MAX_GRID_SIDE: u32 = 256;

/// The most points of one cut; a cut past it is left out.
pub const MAX_LEVEL_POINTS: u64 = 1 << 14;

/// The most points the cuts of the three fields come to together; a cut past it is left out. 12,960
/// measured sheets, of nine page shapes and three ages, came to 28,380 at most: none was.
const CUT_POINTS: u64 = 1 << 16;

/// The most points a sheet's mottle is built from: each cut bounds two bands.
pub const MAX_MOTTLE_POINTS: u64 = 2 * CUT_POINTS;

/// One field: its noise, its scale and cell (in `u`, a thousandth of the page's shorter side),
/// the quantiles it is cut at, its ink and each cut's opacity at age 1.
pub(crate) struct Field {
    feature: u64,
    scale: f64,
    cell: f64,
    octaves: u32,
    warped: bool,
    cuts: &'static [f64],
    ink: Ink,
    alpha: f64,
}

const BROAD: [f64; 10] = [0.42, 0.475, 0.53, 0.585, 0.64, 0.695, 0.75, 0.805, 0.86, 0.915];
const LIGHT: [f64; 6] = [0.6, 0.66, 0.72, 0.78, 0.84, 0.9];
const DETAIL: [f64; 3] = [0.7, 0.82, 0.92];

pub(crate) const FIELDS: [Field; 3] = [
    Field { feature: MOTTLE, scale: 250.0, cell: 5.0, octaves: 5, warped: true, cuts: &BROAD, ink: Ink::Shade, alpha: 0.022 },
    Field { feature: MOTTLE_LIGHT, scale: 330.0, cell: 6.0, octaves: 4, warped: false, cuts: &LIGHT, ink: Ink::Light, alpha: 0.04 },
    Field { feature: MOTTLE_DETAIL, scale: 70.0, cell: 4.0, octaves: 3, warped: false, cuts: &DETAIL, ink: Ink::Shade, alpha: 0.02 },
];

/// The mottle of a sheet of `age` and colour `paper` on `page`, seeded by `seed`, in drawing
/// order: none at age 0. Each mark is the page's: the caller keeps it to the sheet.
/// `sharp` as [`region`] takes it.
pub(crate) fn mottle(age: f64, paper: [u8; 3], page: GridRect, seed: u64, sharp: bool, limits: &Limits) -> Result<Vec<Mark>, GeomError> {
    if age <= 0.0 {
        return Ok(Vec::new());
    }
    let (w, h) = ((page.max().x - page.min().x) as f64, (page.max().y - page.min().y) as f64);
    let u = w.min(h) / 1000.0;
    let at = At { origin: page.min(), w, h };
    let warp = derive(seed, MOTTLE_WARP);
    let (mut marks, mut left) = (Vec::new(), CUT_POINTS);
    for field in &FIELDS {
        let noise = derive(seed, field.feature);
        let cell = (field.cell * u).max(w.max(h) / f64::from(MAX_GRID_SIDE - 4));
        let (sc, ws, wa) = (field.scale * u, 520.0 * u, 90.0 * u);
        let grid = Grid::sample(w, h, cell, |x, y| {
            let (x, y) = if field.warped { (x + fbm2(warp, x / ws, y / ws, 3) * wa, y + fbm2(warp, x / ws + 5.2, y / ws + 1.3, 3) * wa) } else { (x, y) };
            fbm2(noise, x / sc, y / sc, field.octaves)
        });
        let mut levels = Vec::new();
        for t in grid.quantiles(field.cuts) {
            if let Some(region) = region(&grid, t, &at, sharp, &mut left, limits)? {
                levels.push((region, field.alpha * age));
            }
        }
        marks.extend(bands(&levels, field.ink.of(paper), limits)?);
    }
    Ok(marks)
}
