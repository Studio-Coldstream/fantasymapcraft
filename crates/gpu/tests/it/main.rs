//! Integration tests of `fantasymapcraft-gpu` (one binary, AGENTS.md rule 30): the compositor's
//! pictures against the CPU reference, on a software adapter (Mesa's llvmpipe on Linux), the
//! capsule wet pass against `brush`'s vectors and its own reference, and the refusal of textures,
//! frames and strokes it cannot use.
//!
//! Every test that needs a device is named `gpu_…`. Without an adapter they fail, saying how to
//! get one; with `FMC_GPU_TESTS_MAY_SKIP=1` they are skipped instead, and each skip is written to
//! the test process's standard error (never captured). libtest still counts a skip as a pass, so
//! the merge gate refuses to run with that variable set. `FMC_GPU_ADAPTER=any` runs them on the system's preferred (hardware) adapter. Under Wine
//! the merge gate skips them by name (`xtask/src/gate.rs`, `WINE_SKIPS`).

mod area;
mod compositor;
mod hostile;
mod lattice;
mod lost;
mod region;
mod runs;
mod turns;
mod wet;

use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::OnceLock;

use fantasymapcraft_derive::Pixels;
use fantasymapcraft_gpu::{AdapterChoice, Compositor, Frame, Gpu, GpuError, TileAtlas, TileKey, read_back, reference, target_texture};

/// The test process's one device, opened by the first `gpu_…` test that asks and shared by all.
/// Opening a device per test, concurrently on libtest's threads, crashed the process on D3D12
/// WARP (an access violation, #53); one shared device is also how the canvas uses the host's.
fn shared() -> &'static Result<Gpu, GpuError> {
    static GPU: OnceLock<Result<Gpu, GpuError>> = OnceLock::new();
    GPU.get_or_init(|| {
        let choice = if std::env::var("FMC_GPU_ADAPTER").as_deref() == Ok("any") { AdapterChoice::Any } else { AdapterChoice::Software };
        Gpu::headless(choice)
    })
}

/// The device for a `gpu_…` test, or `None` (reported) when there is no adapter and skipping is
/// allowed with `FMC_GPU_TESTS_MAY_SKIP=1` exactly. Any other failure to open a device fails the
/// test. `cargo xtask gate` refuses to run with that variable set, so a skip never counts there.
pub fn gpu(test: &str) -> Option<Gpu> {
    // Twice the program ended there with its heap spoilt while several of these were at work on the one device; why is not known (#53). In turn it never has.
    if cfg!(windows) {
        turns::alone();
    } else {
        turns::shared();
    }
    match shared() {
        Ok(gpu) => {
            eprintln!("{test}: adapter {} ({})", gpu.caps().device_name(), gpu.caps().backend());
            Some(gpu.clone())
        }
        Err(e @ GpuError::NoAdapter { .. }) if std::env::var("FMC_GPU_TESTS_MAY_SKIP").as_deref() == Ok("1") => {
            // Straight to the process's stderr: libtest captures only the print macros.
            let _ = writeln!(std::io::stderr(), "SKIPPED {test}: no GPU adapter ({e})");
            None
        }
        Err(e @ GpuError::NoAdapter { .. }) => panic!(
            "{test}: no GPU adapter ({e}). Install Mesa's software Vulkan driver (lavapipe, `lvp_icd`), or set FMC_GPU_TESTS_MAY_SKIP=1 to skip the gpu_ tests, reported (never in the merge gate)"
        ),
        Err(e) => panic!("{test}: the GPU adapter could not be opened: {e}"),
    }
}

/// A device of a test's own, to be lost: opened after the shared one, one after the other, while no other test uses the driver (#53).
pub fn own_gpu(test: &str) -> Option<Gpu> {
    turns::alone();
    let shared = gpu(test)?;
    turns::at_rest(&shared);
    Some(Gpu::headless(if shared.caps().is_software() { AdapterChoice::Software } else { AdapterChoice::Any }).unwrap())
}

/// A tile of `width × height` whose pixels are `f(x, y)`, premultiplied RGBA.
pub fn tile(width: u32, height: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Pixels {
    let f = &f;
    let rgba = (0..height).flat_map(|y| (0..width).flat_map(move |x| f(x, y))).collect::<Vec<u8>>();
    Pixels::new(width, height, rgba).unwrap()
}

/// A premultiplied colour of straight `rgb` at alpha `a`.
pub fn premul(rgb: [u8; 3], a: u8) -> [u8; 4] {
    let p = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
    [p(rgb[0]), p(rgb[1]), p(rgb[2]), a]
}

/// Tiles by key, uploaded to an atlas as well.
pub struct Tiles {
    pub cpu: BTreeMap<TileKey, Pixels>,
    pub atlas: TileAtlas,
}

impl Tiles {
    pub fn new(gpu: &Gpu, tiles: Vec<(TileKey, Pixels)>) -> Tiles {
        let mut atlas = TileAtlas::new(gpu, u32::try_from(tiles.len()).unwrap()).unwrap();
        for (key, t) in &tiles {
            atlas.upload(gpu, *key, t).unwrap();
        }
        Tiles { cpu: tiles.into_iter().collect(), atlas }
    }
}

/// `frame` drawn by the compositor into a fresh `format` target and read back.
pub fn draw(gpu: &Gpu, atlas: &TileAtlas, frame: &Frame, format: wgpu::TextureFormat) -> Pixels {
    let target = target_texture(gpu, frame.width(), frame.height(), format).unwrap();
    let mut compositor = Compositor::new(gpu, format).unwrap();
    compositor.draw(gpu, atlas, &[], frame, &target).unwrap();
    read_back(gpu, target.texture()).unwrap()
}

/// The largest difference in any channel of any pixel.
pub fn max_diff(a: &Pixels, b: &Pixels) -> u8 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.rgba().iter().zip(b.rgba()).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
}

/// Asserts that the compositor's picture of `frame` is the CPU reference's, to the GPU's rounding.
pub fn assert_matches_reference(gpu: &Gpu, tiles: &Tiles, frame: &Frame) -> Pixels {
    let got = draw(gpu, &tiles.atlas, frame, wgpu::TextureFormat::Rgba8Unorm);
    let want = reference(frame, &tiles.cpu, &[]).unwrap();
    let d = max_diff(&got, &want);
    assert!(d <= 1, "the GPU picture differs from the CPU reference by {d} in a channel");
    got
}

/// The RGBA of pixel (`x`, `y`).
pub fn at(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * p.width() + x) * 4) as usize;
    p.rgba()[i..i + 4].try_into().unwrap()
}
