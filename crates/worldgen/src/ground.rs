//! An area land is made in ([`crate::generate_land_within`]): how deep in it a point lies, which is
//! what the coast falls off by, as it does by the distance to the map's border without one.

use fantasymapcraft_base::{Parallel, parallel};
use fantasymapcraft_geom::MultiPolygon;

/// Cells along the long side of the grid the depth is worked out on; between its points it is even.
const CELLS: usize = 96;

/// An area, in units of the long side of the box round it.
pub(crate) struct Ground {
    /// Points along x and y, and the box's sides.
    nx: usize,
    ny: usize,
    w: f64,
    h: f64,
    /// How far each point is from the area's edge: above 0 inside, below 0 outside.
    depth: Vec<f64>,
    /// How much ground it has.
    pub size: f64,
    /// Its deepest point, and how deep that is.
    pub middle: (f64, f64),
    pub deepest: f64,
}

impl Ground {
    /// `area` lies in the box from the origin to `(w, h)` long sides, a long side being `long` quanta.
    pub(crate) fn new(area: &MultiPolygon, long: f64, (w, h): (f64, f64), parallel: &(impl Parallel + ?Sized)) -> Ground {
        let points = |side: f64| ((side * CELLS as f64) as usize).max(8) + 1;
        let (nx, ny) = (points(w), points(h));
        // An edge finer than the grid by far says nothing more of the depth.
        let step = 0.2 / CELLS as f64;
        let mut edges: Vec<[f64; 4]> = Vec::new();
        for ring in area.rings() {
            let mut kept: Vec<(f64, f64)> = Vec::new();
            for p in ring.points() {
                let q = (p.x as f64 / long, p.y as f64 / long);
                if kept.last().is_none_or(|l| (l.0 - q.0).abs().max((l.1 - q.1).abs()) >= step) {
                    kept.push(q);
                }
            }
            for (i, a) in kept.iter().enumerate() {
                let b = kept.get(i + 1).or(kept.first()).unwrap_or(a);
                edges.push([a.0, a.1, b.0, b.1]);
            }
        }
        let rows: Vec<usize> = (0..ny).collect();
        let depth: Vec<f64> = parallel::map(parallel, &rows, |&j| {
            let y = j as f64 / (ny - 1) as f64 * h;
            (0..nx).map(|i| signed(&edges, i as f64 / (nx - 1) as f64 * w, y)).collect::<Vec<f64>>()
        })
        .into_iter()
        .flatten()
        .collect();
        let mut middle = (0, f64::NEG_INFINITY);
        for (i, &d) in depth.iter().enumerate() {
            if d > middle.1 {
                middle = (i, d);
            }
        }
        let at = ((middle.0 % nx) as f64 / (nx - 1) as f64 * w, (middle.0 / nx) as f64 / (ny - 1) as f64 * h);
        let twice: i128 = area.polygons().iter().map(|p| p.twice_area()).sum();
        // An area narrower than the grid's cells still has some depth.
        Ground { nx, ny, w, h, depth, size: twice as f64 / 2.0 / (long * long), middle: at, deepest: middle.1.max(0.5 / CELLS as f64) }
    }

    /// How deep `(x, y)` lies, between the grid's points in proportion.
    pub(crate) fn depth(&self, x: f64, y: f64) -> f64 {
        let place = |v: f64, side: f64, n: usize| {
            let v = (v / side * (n - 1) as f64).clamp(0.0, (n - 1) as f64);
            let i = (v as usize).min(n - 2);
            (i, v - i as f64)
        };
        let ((i, fx), (j, fy)) = (place(x, self.w, self.nx), place(y, self.h, self.ny));
        let of = |i: usize, j: usize| self.depth.get(j * self.nx + i).copied().unwrap_or(0.0);
        let row = |j: usize| of(i, j) * (1.0 - fx) + of(i + 1, j) * fx;
        row(j) * (1.0 - fy) + row(j + 1) * fy
    }
}

/// How far `(x, y)` is from the nearest of `edges`, below 0 outside the rings they make.
fn signed(edges: &[[f64; 4]], x: f64, y: f64) -> f64 {
    let (mut near, mut inside) = (f64::INFINITY, false);
    for &[ax, ay, bx, by] in edges {
        let (dx, dy) = (bx - ax, by - ay);
        let long = dx * dx + dy * dy;
        let t = if long > 0.0 { (((x - ax) * dx + (y - ay) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
        let (px, py) = (x - ax - t * dx, y - ay - t * dy);
        near = near.min(px * px + py * py);
        if (ay > y) != (by > y) && x < ax + (y - ay) / dy * dx {
            inside = !inside;
        }
    }
    let far = near.sqrt();
    if inside { far } else { -far }
}
