//! The hostile sweep of the paper's parameters and page: whatever arrives, nothing panics or
//! hangs, anything out of bounds is refused before any work, and an accepted sheet lies inside its
//! page, within its margin.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, QUANTA_PER_MU};
use fantasymapcraft_doc::{Folds, PaperParams};
use fantasymapcraft_geom::{GridPoint, GridRect};
use fantasymapcraft_paper::{MIN_SIDE_MU, RECIPES, sheet};

use crate::{Threads, assert_edges_within_margin, paper};

fn f64_at(bytes: &[u8], k: usize) -> f64 {
    let mut b = [0u8; 8];
    for (i, slot) in b.iter_mut().enumerate() {
        *slot = bytes.get(k * 8 + i).copied().unwrap_or(0);
    }
    f64::from_le_bytes(b)
}

fn i32_at(bytes: &[u8], k: usize) -> i32 {
    let mut b = [0u8; 4];
    for (i, slot) in b.iter_mut().enumerate() {
        *slot = bytes.get(k * 4 + i).copied().unwrap_or(0);
    }
    i32::from_le_bytes(b)
}

#[test]
fn parameters_and_pages_from_hostile_bytes_are_refused_or_make_a_sheet_within_its_margin() {
    let values = [0.5, 0.4, 0.4, 0.1, 0.1, 0.0, 0.3, 0.2];
    // Page corners in units of 64 quanta: (0, 0) to (900, 600) map units; then folds, version, seed.
    let corners = [0i32, 0, 900 * 16, 600 * 16];
    let mut seed: Vec<u8> = values.iter().flat_map(|v: &f64| v.to_le_bytes()).collect();
    seed.extend(corners.iter().flat_map(|c| c.to_le_bytes()));
    seed.extend([1, 1, 1, 9]);
    hammer(&HammerConfig::new("paper sheet", 200), &seed, |bytes| {
        let limits = Limits::default();
        let f = |k| f64_at(bytes, k);
        let rest = &bytes[bytes.len().min(64)..];
        let tail = |k: usize| rest.get(16 + k).copied().unwrap_or(0);
        let params = PaperParams {
            age: f(0),
            edge_jaggedness: f(1),
            edge_wear: f(2),
            stains: f(3),
            foxing: f(4),
            burn: f(5),
            tint: f(6),
            grain: f(7),
            folds: Folds { cols: tail(0) % 20, rows: tail(1) % 20 },
        };
        let mut p = paper(params, u64::from(tail(3)));
        p.recipe_version = u32::from(tail(2) % 6);
        let corner = |k| i64::from(i32_at(rest, k)) * 64;
        let pg = GridRect::new(GridPoint::new(corner(0), corner(1)), GridPoint::new(corner(2), corner(3)));
        let (w, h) = (pg.max().x - pg.min().x, pg.max().y - pg.min().y);
        let acceptable = p.validate().is_ok()
            && RECIPES.contains(&p.recipe_version)
            && pg.min().check(&limits).is_ok()
            && pg.max().check(&limits).is_ok()
            && w.min(h) as f64 >= MIN_SIDE_MU * QUANTA_PER_MU as f64;
        match sheet(&p, pg, &limits, &Threads(2)) {
            Ok(s) => {
                assert!(acceptable, "accepted only when everything is in bounds");
                assert!(!s.outline.is_empty());
                assert_edges_within_margin(&s, pg, "a hostile sheet");
                for mark in &s.marks {
                    let b = mark.region.bounds().unwrap();
                    assert!(pg.contains(b.min()) && pg.contains(b.max()), "a stain stays on the page");
                }
            }
            Err(_) => assert!(!acceptable, "refused only for something out of bounds"),
        }
    });
}
