//! Integration tests of `fantasymapcraft-worldgen` (one binary, AGENTS.md rule 30).

mod dress;
mod hostile;
mod lake;
mod land;
mod outline;
mod rough;

use std::sync::atomic::{AtomicUsize, Ordering};

use fantasymapcraft_base::{Parallel, blake3};
use fantasymapcraft_geom::{GridPoint, MultiPolygon};

/// Jobs in index order on this thread.
pub struct InOrder;

impl Parallel for InOrder {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(job);
    }
}

/// Jobs in reverse order on this thread.
pub struct Reversed;

impl Parallel for Reversed {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).rev().for_each(job);
    }
}

/// Worker threads taking the next index from a shared counter: the order changes run to run.
pub struct Threads(pub usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..self.0 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        job(i);
                    }
                });
            }
        });
    }
}

/// BLAKE3 of every ring's points, hex.
pub fn digest(regions: &[&MultiPolygon]) -> String {
    let mut bytes = Vec::new();
    for region in regions {
        for polygon in region.polygons() {
            bytes.extend_from_slice(b"P");
            for ring in polygon.rings() {
                bytes.extend_from_slice(b"R");
                for p in ring.points() {
                    bytes.extend_from_slice(&p.x.to_le_bytes());
                    bytes.extend_from_slice(&p.y.to_le_bytes());
                }
            }
        }
    }
    blake3::hash(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Half the region's twice-area: its area in square quanta.
pub fn area(region: &MultiPolygon) -> f64 {
    region.twice_area() as f64 / 2.0
}

/// The distance from `p` to the segment `a`–`b`.
pub fn to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a.0 + dx * t - p.0, a.1 + dy * t - p.1);
    (qx * qx + qy * qy).sqrt()
}

/// The distance from `p` to a closed polyline.
pub fn to_loop(p: (f64, f64), ring: &[(f64, f64)]) -> f64 {
    (0..ring.len()).map(|i| to_segment(p, ring[i], ring[(i + 1) % ring.len()])).fold(f64::INFINITY, f64::min)
}

pub fn f(p: GridPoint) -> (f64, f64) {
    (p.x as f64, p.y as f64)
}

/// Whether `p` is in `region` (non-zero winding over all its rings).
pub fn contains(region: &MultiPolygon, p: (f64, f64)) -> bool {
    let mut winding = 0i32;
    for ring in region.rings() {
        let pts = ring.points();
        for i in 0..pts.len() {
            let (a, b) = (f(pts[i]), f(pts[(i + 1) % pts.len()]));
            let side = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
            if a.1 <= p.1 && b.1 > p.1 && side > 0.0 {
                winding += 1;
            } else if a.1 > p.1 && b.1 <= p.1 && side < 0.0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}
