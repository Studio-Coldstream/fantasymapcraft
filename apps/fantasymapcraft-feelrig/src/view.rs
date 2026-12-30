//! The view: how the canvas on screen lies on the map, and the map rectangle the rig paints on.
//!
//! The canvas is drawn at whole pixels of a **zoomed pixel grid** anchored at the map's origin:
//! zoomed pixel `(i, j)` covers the square of side `quanta_per_px` quanta whose top-left corner is
//! `(i, j) · quanta_per_px`. The canvas shows zoomed pixels `offset .. offset + size`, so a pan
//! moves it by whole pixels and the vector side's tiles (the same grid, cut every [`TILE`] pixels)
//! stay valid at one zoom. Every zoom level is a whole number of quanta per pixel, so tile corners
//! are grid points, and the wet overlay ([`WetView`]) lies on the same pixels as the tiles.
//!
//! Positions are in **physical pixels**: a sample's `scale` is map units per physical pixel.

use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_gpu::{TILE, WetView};
use serde::{Deserialize, Serialize};

/// The zoom levels, in quanta per screen pixel (1,024 is one map unit per pixel). Each is a whole
/// number, so tile corners fall on the grid.
pub const ZOOM_LEVELS: [u32; 11] = [128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 3072, 4096];
/// One map unit per pixel.
pub const ZOOM_ONE: u32 = 1024;
/// The largest canvas side the rig asks for, in pixels.
pub const MAX_VIEW_SIDE: u32 = 8192;

/// Where the canvas is on the map, and its size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// Quanta per screen pixel: one of [`ZOOM_LEVELS`].
    pub quanta_per_px: u32,
    /// The zoomed pixel at the canvas's top-left corner.
    pub offset: [i64; 2],
    pub width: u32,
    pub height: u32,
}

impl View {
    /// A view of `width × height` at one map unit per pixel, with the map's origin a margin in from
    /// the top-left.
    pub fn new(width: u32, height: u32) -> View {
        View { quanta_per_px: ZOOM_ONE, offset: [-32, -32], width, height }
    }

    /// Checked: a known zoom level, sides from 1 to [`MAX_VIEW_SIDE`], an offset within ±2³⁰.
    pub fn validate(&self) -> Result<(), String> {
        if !ZOOM_LEVELS.contains(&self.quanta_per_px) {
            return Err(format!("{} quanta per pixel is not one of the rig's zoom levels", self.quanta_per_px));
        }
        if !(1..=MAX_VIEW_SIDE).contains(&self.width) || !(1..=MAX_VIEW_SIDE).contains(&self.height) {
            return Err(format!("a view of {} × {} pixels is outside 1 to {MAX_VIEW_SIDE}", self.width, self.height));
        }
        if self.offset.iter().any(|o| o.unsigned_abs() > 1 << 30) {
            return Err("the view's offset is too far from the map".into());
        }
        Ok(())
    }

    /// Map units per screen pixel: a sample's `scale`.
    pub fn scale(&self) -> f64 {
        f64::from(self.quanta_per_px) / QUANTA_PER_MU as f64
    }

    /// The map position, in map units, of canvas position `px` (in pixels, fractions allowed).
    pub fn to_map(&self, px: [f64; 2]) -> [f64; 2] {
        let s = self.scale();
        [(self.offset[0] as f64 + px[0]) * s, (self.offset[1] as f64 + px[1]) * s]
    }

    /// The wet overlay's view of the same pixels.
    pub fn wet_view(&self) -> Result<WetView, String> {
        let q = f64::from(self.quanta_per_px);
        WetView::new([self.offset[0] as f64 * q, self.offset[1] as f64 * q], q).map_err(|e| e.to_string())
    }

    /// The tiles of the zoomed pixel grid the canvas shows, column and row, that meet `map`.
    pub fn visible_tiles(&self, map: &MapRect) -> Vec<(i32, i32)> {
        let t = i64::from(TILE);
        let cols = self.offset[0].div_euclid(t)..=(self.offset[0] + i64::from(self.width) - 1).div_euclid(t);
        let rows = self.offset[1].div_euclid(t)..=(self.offset[1] + i64::from(self.height) - 1).div_euclid(t);
        let area = map.grid();
        let q = self.quanta_per_px;
        rows.flat_map(|r| cols.clone().map(move |c| (c, r)))
            .filter_map(|(c, r)| Some((i32::try_from(c).ok()?, i32::try_from(r).ok()?)))
            .filter(|&(c, r)| tile_area(q, c, r).intersects(&area))
            .collect()
    }

    /// The tiles of this view's grid that `rect` (in quanta) reaches, among `visible`.
    pub fn tiles_meeting(&self, rect: &GridRect, visible: &[(i32, i32)]) -> Vec<(i32, i32)> {
        let q = self.quanta_per_px;
        visible.iter().copied().filter(|&(c, r)| tile_area(q, c, r).intersects(rect)).collect()
    }

    /// Where tile `(col, row)` is placed on the canvas, in pixels.
    pub fn tile_origin(&self, col: i32, row: i32) -> Option<(i32, i32)> {
        let t = i64::from(TILE);
        let x = i64::from(col) * t - self.offset[0];
        let y = i64::from(row) * t - self.offset[1];
        Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?))
    }

    /// The view zoomed to `quanta_per_px`, keeping the map point under canvas position `px` where
    /// it is (to the nearest pixel).
    pub fn zoomed(&self, quanta_per_px: u32, px: [f64; 2]) -> View {
        let q0 = f64::from(self.quanta_per_px);
        let q1 = f64::from(quanta_per_px);
        let at = |i: usize| ((self.offset[i] as f64 + px[i]) * q0 / q1 - px[i]).round() as i64;
        View { quanta_per_px, offset: [at(0), at(1)], ..*self }
    }

    /// The next zoom level in (`steps` > 0, more pixels per map unit) or out, clamped.
    pub fn zoom_step(&self, steps: i32) -> u32 {
        let i = ZOOM_LEVELS.iter().position(|&q| q == self.quanta_per_px).unwrap_or(6) as i32;
        // Zooming in is fewer quanta per pixel.
        let j = (i - steps).clamp(0, ZOOM_LEVELS.len() as i32 - 1) as usize;
        ZOOM_LEVELS.get(j).copied().unwrap_or(ZOOM_ONE)
    }
}

/// The map area of tile `(col, row)` of the grid at `quanta_per_px`, in quanta.
pub fn tile_area(quanta_per_px: u32, col: i32, row: i32) -> GridRect {
    let side = i64::from(TILE) * i64::from(quanta_per_px);
    let (x, y) = (i64::from(col) * side, i64::from(row) * side);
    GridRect::new(GridPoint::new(x, y), GridPoint::new(x + side, y + side))
}

/// The map rectangle the rig paints on: `0 .. width` × `0 .. height` map units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapRect {
    pub width: u32,
    pub height: u32,
}

impl MapRect {
    /// The largest side, in map units: the raster canvas holds one texel per map unit.
    pub const MAX_SIDE: u32 = 8192;

    pub fn validate(&self) -> Result<(), String> {
        if (16..=Self::MAX_SIDE).contains(&self.width) && (16..=Self::MAX_SIDE).contains(&self.height) {
            Ok(())
        } else {
            Err(format!("a map of {} × {} map units is outside 16 to {}", self.width, self.height, Self::MAX_SIDE))
        }
    }

    /// The rectangle in quanta.
    pub fn grid(&self) -> GridRect {
        let q = QUANTA_PER_MU;
        GridRect::new(GridPoint::new(0, 0), GridPoint::new(i64::from(self.width) * q, i64::from(self.height) * q))
    }
}
