//! Integration tests of the feel rig (one binary, AGENTS.md rule 30), headless. The window, its
//! present modes on this machine, the latency and the feel are not checked here: the coordinator
//! and the owner run the rig.
//!
//! Every test that needs a device is named `gpu_…` and runs on a software adapter (Mesa's llvmpipe
//! on Linux; `FMC_GPU_ADAPTER=any` for the hardware one). Without an adapter they fail, unless
//! `FMC_GPU_TESTS_MAY_SKIP=1`, which skips each and says so on standard error (never in the merge
//! gate). Under Wine the merge gate skips them by name (`xtask/src/gate.rs`, `WINE_SKIPS`).

mod canvas;
mod failures;
mod input;
mod record;
mod rig;
mod stroke;
mod trace;

use std::io::Write as _;
use std::sync::OnceLock;

use fantasymapcraft_gpu::{AdapterChoice, Gpu, GpuError};

/// The test process's one device, shared by every `gpu_…` test (as `gpu`'s tests do, #53).
fn shared() -> &'static Result<Gpu, GpuError> {
    static GPU: OnceLock<Result<Gpu, GpuError>> = OnceLock::new();
    GPU.get_or_init(|| {
        let choice = if std::env::var("FMC_GPU_ADAPTER").as_deref() == Ok("any") { AdapterChoice::Any } else { AdapterChoice::Software };
        Gpu::headless(choice)
    })
}

/// The device for a `gpu_…` test, or `None` (reported) when there is no adapter and skipping is
/// allowed with `FMC_GPU_TESTS_MAY_SKIP=1` exactly.
pub fn gpu(test: &str) -> Option<Gpu> {
    match shared() {
        Ok(gpu) => Some(gpu.clone()),
        Err(e @ GpuError::NoAdapter { .. }) if std::env::var("FMC_GPU_TESTS_MAY_SKIP").as_deref() == Ok("1") => {
            let _ = writeln!(std::io::stderr(), "SKIPPED {test}: no GPU adapter ({e})");
            None
        }
        Err(e @ GpuError::NoAdapter { .. }) => panic!(
            "{test}: no GPU adapter ({e}). Install Mesa's software Vulkan driver (lavapipe), or set FMC_GPU_TESTS_MAY_SKIP=1 to skip the gpu_ tests, reported (never in the merge gate)"
        ),
        Err(e) => panic!("{test}: the GPU adapter could not be opened: {e}"),
    }
}
