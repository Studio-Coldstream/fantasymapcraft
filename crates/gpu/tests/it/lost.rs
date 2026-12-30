//! The device lost at every stage of a stroke's frame (#323): nothing panics, whether the loss was told of or not,
//! and what is asked of the device afterwards is refused as such.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush::{Chain, ChainVertex};
use fantasymapcraft_brush_model::Mode;
use fantasymapcraft_derive::RunKind;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_gpu::{
    AreaFill, CanvasTarget, Compositor, Frame, Gpu, GpuError, LandFrame, LatticeLook, LatticeUpdate, Placed, StaticRun, TargetRun, TileAtlas, TileKey,
    WetOverlay, WetView, read_back, target_texture,
};
use fantasymapcraft_region::{EdgeBudget, Lod, derive, edge_geometry};

use crate::lattice::{BUDGET, sampler, solid_rough, wave, wave_view};
use crate::{own_gpu, premul, tile};

const SIDE: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// What a frame is made of, as far as it could be made before the device went.
#[derive(Default)]
struct Made {
    atlas: Option<TileAtlas>,
    target: Option<CanvasTarget>,
    compositor: Option<Compositor>,
    capsules: Option<WetOverlay>,
    lattice: Option<WetOverlay>,
    land: Option<WetOverlay>,
    area: Option<WetOverlay>,
}

type Step = (&'static str, fn(&Gpu, &mut Made) -> Result<(), GpuError>);

/// One step on what was made; nothing to do where it was not.
fn on<T>(made: &mut Option<T>, step: impl FnOnce(&mut T) -> Result<(), GpuError>) -> Result<(), GpuError> {
    made.as_mut().map_or(Ok(()), step)
}

fn id(n: u64) -> ObjectId {
    ObjectId::from_raw(n).unwrap()
}

fn view() -> WetView {
    WetView::new([0.0, 0.0], 16.0).unwrap()
}

fn chain(to: i64) -> Chain {
    let at = |x: i64| ChainVertex {
        pos: GridPoint::new(x * 16, 320),
        u: 0.0,
        t_ms: 0.0,
        pressure: 1.0,
        speed: 0.0,
        size: 1.0,
        load: 1.0,
        roughness: 0.0,
        radius: 80.0,
    };
    Chain { vertices: vec![at(8), at(to), at(to + 8)], stable_segments: 1 }
}

const KEY: TileKey = TileKey { surface: 0, col: 0, row: 0 };

/// Every stage, in a frame's order.
const STEPS: &[Step] = &[
    ("the atlas", |gpu, m| TileAtlas::new(gpu, 2).map(|a| m.atlas = Some(a))),
    ("a tile", |gpu, m| on(&mut m.atlas, |a| a.upload(gpu, KEY, &tile(SIDE, SIDE, |_, _| premul([90, 60, 30], 255))))),
    ("the target", |gpu, m| target_texture(gpu, SIDE, SIDE, FORMAT).map(|t| m.target = Some(t))),
    ("the compositor", |gpu, m| Compositor::new(gpu, FORMAT).map(|c| m.compositor = Some(c))),
    ("an overlay", |gpu, m| WetOverlay::new(gpu, id(1), SIDE, SIDE, view()).map(|o| m.capsules = Some(o))),
    ("a stroke", |gpu, m| on(&mut m.capsules, |o| o.update(gpu, &chain(30), Mu(1.0 / 64.0), None))),
    ("the stroke's next frame", |gpu, m| on(&mut m.capsules, |o| o.update(gpu, &chain(30), Mu(1.0 / 64.0), Some([900.0, 320.0])))),
    ("a move of the view", |gpu, m| on(&mut m.capsules, |o| o.set_view(gpu, WetView::new([16.0, 0.0], 16.0).unwrap()))),
    ("the stroke forgotten", |gpu, m| on(&mut m.capsules, |o| o.clear(gpu))),
    ("a lattice stroke", |gpu, m| {
        let mut s = sampler(&solid_rough());
        let look = LatticeLook::new(s.look(), BUDGET).unwrap();
        s.push(&wave(24), &[], None).unwrap();
        let frame = s.finish(None).unwrap();
        let dirty = s.store_mut().drain_dirty();
        let (view, w, h) = wave_view(1.0);
        let mut o = WetOverlay::new(gpu, id(2), w, h, view)?;
        let drawn = o.update_lattice(gpu, &LatticeUpdate::of_sampler(&look, &s, &frame, &dirty));
        m.lattice = Some(o);
        drawn
    }),
    ("a land stroke", |gpu, m| {
        let (outline, styles) = crate::region::island(24, 30.0, 3.0);
        let geometry = edge_geometry(&outline, &styles, Lod::FULL, &EdgeBudget::default()).unwrap();
        let detailed = derive(&outline, &styles, Lod::FULL, &Limits::default(), &EdgeBudget::default(), None).unwrap();
        let (validated, factors) = (detailed.region_in(None), detailed.factors());
        let zone = crate::region::polygon(&[[0, -20480], [40960, -20480], [40960, 20480], [0, 20480]]);
        let (view, w, h) = crate::region::view_of(&outline, 1024.0);
        let mut o = WetOverlay::new(gpu, id(3), w, h, view)?;
        let drawn = o.update_land(gpu, &LandFrame { displaced: &geometry, validated: &validated, zone: &zone, factors: Some((1, &factors)) });
        m.land = Some(o);
        drawn.map(|_| ())
    }),
    ("an area", |gpu, m| {
        let mut o = WetOverlay::new(gpu, id(4), SIDE, SIDE, view())?;
        let fill: AreaFill = crate::area::shapes();
        let drawn = o.update_area_fill(gpu, Some(fill));
        m.area = Some(o);
        drawn
    }),
    ("the frame", |gpu, m| {
        let (Some(atlas), Some(target), Some(c), Some(o)) = (&m.atlas, &m.target, &mut m.compositor, &m.capsules) else { return Ok(()) };
        let ground = StaticRun::new(RunKind::Static, vec![Placed { key: KEY, x: 0, y: 0 }], false).unwrap();
        let stroke = TargetRun::new(RunKind::Target(id(1)), Mode::Add, premul([200, 180, 120], 255), false).unwrap();
        let frame = Frame::new(SIDE, SIDE, Some([0; 4]), None, vec![ground.into(), stroke.into()]).unwrap();
        c.draw(gpu, atlas, &[o], &frame, target)
    }),
    ("the wait for it", |gpu, m| on(&mut m.compositor, |c| c.settle(gpu))),
    ("reading it back", |gpu, m| on(&mut m.target, |t| read_back(gpu, t.texture()).map(|_| ()))),
];

/// wgpu tells of a device destroyed once what it was doing is done.
fn hear(gpu: &Gpu) {
    let told = (0..60_000).any(|_| {
        gpu.health().probe(gpu.device());
        gpu.health().device_lost() || {
            std::thread::sleep(Duration::from_millis(1));
            false
        }
    });
    assert!(told, "the loss was never told of");
}

#[test]
fn gpu_a_device_lost_at_any_stage_is_refused_and_never_a_panic() {
    // A frame with nothing lost: every stage does what it is there for.
    let woken = Arc::new(AtomicBool::new(false));
    let watched = |test: &str| {
        let told = Arc::clone(&woken);
        own_gpu(test).map(|g| g.watched(move || told.store(true, Ordering::Release)))
    };
    let Some(gpu) = watched("gpu_a_device_lost_at_any_stage_is_refused_and_never_a_panic") else { return };
    let mut made = Made::default();
    for (what, step) in STEPS {
        assert_eq!(step(&gpu, &mut made), Ok(()), "{what}");
    }
    assert!(!woken.load(Ordering::Acquire) && gpu.usable().is_ok());

    for (lost_before, (stage, _)) in STEPS.iter().enumerate() {
        // `told`: wgpu has said so, as after a submission the driver refused; else nobody knows yet, as when the driver
        // took the device while we were at work.
        for told in [true, false] {
            let Some(gpu) = watched("lost") else { return };
            woken.store(false, Ordering::Release);
            let mut made = Made::default();
            for (n, (what, step)) in STEPS.iter().enumerate() {
                if n == lost_before {
                    gpu.device().destroy();
                    if told {
                        hear(&gpu);
                    }
                }
                let done = step(&gpu, &mut made);
                if n >= lost_before && told {
                    assert!(matches!(done, Err(GpuError::DeviceLost { .. }) | Ok(())), "{what}, lost before {}: {done:?}", stage);
                    assert!(matches!(gpu.usable(), Err(GpuError::DeviceLost { .. })));
                }
            }
            hear(&gpu);
            assert!(woken.load(Ordering::Acquire), "lost before {}, told {told}", stage);
        }
    }
}
