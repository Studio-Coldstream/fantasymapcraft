//! The hostile-input sweep: whatever arrives, nothing panics or hangs, and what is accepted is
//! canonical.

use craft_testkit::hostile::{HammerConfig, hammer};
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush_model::{Device, Knot};
use fantasymapcraft_geom::{GridPoint, Ring};

use crate::{ribbon, solid_rough};

fn canonical(region: &fantasymapcraft_geom::MultiPolygon) {
    let limits = Limits::default();
    region.rings().for_each(|r| assert_eq!(Ring::new(r.points().iter().copied(), &limits).as_ref(), Ok(r), "body ring not canonical"));
}

/// Dry marks from raw samples (NaN, infinities and exact thresholds among them), pitches and
/// erasers: contouring, fitting, the tile cuts and composition refuse or give canonical shapes,
/// never a panic.
#[test]
fn dry_marks_from_hostile_samples() {
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_brush_model::recipe::Compose;
    use fantasymapcraft_brush_model::{BrushId, BrushRef};
    use fantasymapcraft_marks::{DryBudget, Look, MarkEntry, SampleGrid, TILE_SIDE, TileKey, compose_tile, ink_shapes};
    let seed: Vec<u8> = (0..200u8).map(|i| i.wrapping_mul(53).wrapping_add(7)).collect();
    hammer(&HammerConfig::new("brush dry marks", 1200), &seed, |bytes| {
        let Some((&[head, pitch, base], rest)) = bytes.split_first_chunk::<3>() else { return };
        let recipe = if head & 1 == 0 { solid_rough() } else { crate::dry() };
        let pitch = match head >> 6 {
            0 => recipe.lattice_pitch(1.0).unwrap_or(1),
            1 => u32::from(pitch).max(1),
            2 => (u32::from(pitch) << 9).max(1),
            _ => 1 << (pitch % 24),
        };
        let mut r = ribbon(Vec::new(), 1.0, Device::Pen);
        r.lattice_pitch = pitch;
        let Ok(look) = Look::new(&recipe, &r, Seed(1)) else { return };
        // Points near the origin, a block line or a tile line, with values from the bytes.
        let h = i64::from(pitch);
        let (i0, j0) = match base % 3 {
            0 => (0, 0),
            1 => (60, 62),
            _ => (TILE_SIDE / h - 3, -2),
        };
        let mut g = SampleGrid::new();
        for c in rest.as_chunks::<5>().0.iter().take(60) {
            let v = match c[4] % 4 {
                0 => f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                1 => [0.0, 0.25, 0.55, 1.0, -1.25, f32::NAN, f32::INFINITY][usize::from(c[0]) % 7],
                _ => f32::from(c[0]) / 128.0 - 0.5,
            };
            g.set(i0 + i64::from(c[1] % 12), j0 + i64::from(c[2] % 12), v);
        }
        let budget = DryBudget {
            boolean: fantasymapcraft_geom::BooleanBudget { max_vertices: 50_000, max_segment_pairs: 500_000, ..fantasymapcraft_geom::BooleanBudget::default() },
            ..DryBudget::of(&recipe.budget)
        };
        let tile = TileKey::of(GridPoint::new(i0 * h, j0 * h));
        for tile in [tile, TileKey { x: tile.x + 1, ..tile }, TileKey { y: tile.y - 1, ..tile }] {
            let Ok(ink) = ink_shapes(&g, &look, tile, &Limits::default(), &budget) else { continue };
            ink.levels.iter().for_each(|l| canonical(&l.shape));
            canonical(&ink.silhouette);
            let eraser = fantasymapcraft_geom::MultiPolygon::from_loops(
                &[vec![GridPoint::new(i0 * h, j0 * h), GridPoint::new(i0 * h + 5 * h, j0 * h + i64::from(head)), GridPoint::new(i0 * h, j0 * h + 7 * h)]],
                &Limits::default(),
                &budget.boolean,
            );
            let Ok(eraser) = eraser else { continue };
            let brush = BrushRef { id: BrushId::new("p1.any").unwrap(), version: 1 };
            let entries = [
                MarkEntry::Ink { shapes: &ink, compose: Compose::Unite, brush: &brush, role: 0u8 },
                MarkEntry::Erase { body: &eraser },
                MarkEntry::Ink { shapes: &ink, compose: Compose::Unite, brush: &brush, role: 0u8 },
                MarkEntry::Ink { shapes: &ink, compose: Compose::Unite, brush: &brush, role: 0u8 },
            ];
            if let Ok(paths) = compose_tile(&entries, tile, &Limits::default(), &budget.boolean) {
                paths.iter().for_each(|p| canonical(&p.shape));
            }
        }
    });
}

/// Lattice sampling from raw knots, pitches, scales and budgets: refused or sampled, never a
/// panic; the store keeps its page limit, and every stored value is a number from `EMPTY` to 1.
#[test]
fn lattice_samples_from_hostile_strokes() {
    use fantasymapcraft_base::Seed;
    use fantasymapcraft_brush::{Evaluator, Spine};
    use fantasymapcraft_marks::{EMPTY, Look, SampleBudget, Sampler};
    let seed: Vec<u8> = (0..120u8).map(|i| i.wrapping_mul(37)).collect();
    hammer(&HammerConfig::new("brush lattice", 1500), &seed, |bytes| {
        let Some((&[head, pitch, pages, points], rest)) = bytes.split_first_chunk::<4>() else { return };
        let mut u = 0i64;
        let knots: Vec<Knot> = rest
            .as_chunks::<8>()
            .0
            .iter()
            .take(40)
            .map(|c| {
                // Mostly a walk in small steps (so strokes are sampled), sometimes a leap.
                let leap = if c[6] > 250 { 1 << 22 } else { 16 };
                let (x, y) = (i64::from(i16::from_le_bytes([c[0], c[1]])) * leap, i64::from(i16::from_le_bytes([c[2], c[3]])) * leap);
                u += i64::from(c[4]) * 64;
                Knot {
                    x,
                    y,
                    u,
                    dt_ms: u32::from(c[5]),
                    pressure: u16::from_le_bytes([c[6], c[7]]),
                    tilt_x: 0,
                    tilt_y: 0,
                    twist: 0,
                    speed: u32::from(c[4]) << 12,
                }
            })
            .collect();
        let scales = [1.0, 0.25, 8.0, 1e-9, 4096.0, 1e300, f64::NAN, 0.0];
        let draw_scale = scales[usize::from(head & 7)];
        let recipe = if head & 8 == 0 { solid_rough() } else { crate::dry() };
        let mut r = ribbon(Vec::new(), draw_scale, Device::Pen);
        r.seed = Seed(u64::from(head));
        r.lattice_pitch = match head >> 6 {
            0 => recipe.lattice_pitch(draw_scale).unwrap_or(0),
            1 => u32::from(pitch),
            2 => u32::from(pitch) << 8,
            _ => u32::MAX >> (pitch & 31),
        };
        let budget = SampleBudget {
            max_pages: u32::from(pages & 15),
            max_scratch_pages: u32::from(pages >> 6),
            max_points_per_call: u32::from(points) << 3,
            max_index_entries: 1 << 16,
        };
        let (Ok(evaluator), Ok(look)) = (Evaluator::new(&recipe, draw_scale, &r.overrides, Mu(0.0)), Look::new(&recipe, &r, Seed(1))) else { return };
        let Ok(spine) = Spine::new(evaluator.tolerance(), 512, &Limits::default()) else { return };
        let mut s = Sampler::new(evaluator, spine, look, budget);
        let (now, later) = knots.split_at(knots.len() / 2);
        let _ = s.push(now, later, None);
        let _ = s.push(later, &[], None);
        for _ in 0..4 {
            let _ = s.push(&[], now, None);
            let _ = s.finish(None);
        }
        assert!(s.store().page_count() <= budget.max_pages as usize && s.store().scratch_pages().count() <= budget.max_scratch_pages as usize);
        let values = s.store().pages().chain(s.store().scratch_pages()).flat_map(|(_, page)| page.iter());
        values.for_each(|v| assert!((EMPTY..=1.0).contains(v), "a stored value out of range: {v}"));
    });
}
