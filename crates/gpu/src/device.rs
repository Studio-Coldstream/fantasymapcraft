//! The device: a host's wgpu device and queue, or a headless one for tests, with its [`Caps`].
//!
//! The canvas shares the device eframe creates (architecture §5.2), so [`Gpu::from_host`] takes
//! plain wgpu handles; this crate never creates a window or a surface. [`Gpu::headless`] opens a
//! device of its own (native only) for tests and tools.

use craft_gpu::DeviceCaps;

use crate::GpuError;
use crate::health::{DeviceHealth, Fault};

/// What a device can do, from the created device (never from what its adapter merely
/// advertises): `craft-gpu`'s [`DeviceCaps`] behind our own type, with what the compositor needs
/// that it does not carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caps {
    inner: DeviceCaps,
    max_array_layers: u32,
    software: bool,
    kind: String,
}

/// [`Caps::kind`].
fn kind(info: &wgpu::AdapterInfo) -> String {
    // By the numbers the makers have on the PCI bus, and those Vulkan gives to the others.
    let maker = match info.vendor {
        0x1002 | 0x1022 => "AMD",
        0x10DE => "NVIDIA",
        0x8086 => "Intel",
        0x106B => "Apple",
        0x13B5 => "Arm",
        0x5143 | 0x4D4F_4351 => "Qualcomm",
        0x1010 => "Imagination",
        0x14E4 => "Broadcom",
        0x1414 => "Microsoft",
        0x1_0005 => "Mesa",
        _ => "another maker",
    };
    let what = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => "a card of its own",
        wgpu::DeviceType::IntegratedGpu => "in the processor",
        wgpu::DeviceType::VirtualGpu => "virtual",
        wgpu::DeviceType::Cpu => "software",
        wgpu::DeviceType::Other => "unknown",
    };
    format!("{maker}, {what}, {:?}, {:04x}:{:04x}", info.backend, info.vendor, info.device)
}

impl Caps {
    /// The capabilities of `device`, created on an adapter described by `info`.
    pub fn of(info: &wgpu::AdapterInfo, device: &wgpu::Device) -> Caps {
        let limits = device.limits();
        Caps {
            inner: DeviceCaps {
                backend_name: format!("{:?}", info.backend),
                device_name: info.name.clone(),
                max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
                max_buffer_size: limits.max_buffer_size,
                max_texture_dimension_2d: limits.max_texture_dimension_2d,
                features: device.features().iter_names().map(|(name, _)| name.to_owned()).collect(),
            },
            max_array_layers: limits.max_texture_array_layers,
            software: info.device_type == wgpu::DeviceType::Cpu,
            kind: kind(info),
        }
    }

    /// The graphics API in use (`Vulkan`, `Metal`, `Dx12`, `Gl`, `BrowserWebGpu`).
    pub fn backend(&self) -> &str {
        &self.inner.backend_name
    }

    pub fn device_name(&self) -> &str {
        &self.inner.device_name
    }

    /// The device without the words its driver has for it: who made it and what it is, of those known here, the graphics API, and its two numbers.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The widest or tallest 2D texture.
    pub fn max_texture_side(&self) -> u32 {
        self.inner.max_texture_dimension_2d
    }

    /// The most layers of an array texture (the tile atlas's slots).
    pub fn max_array_layers(&self) -> u32 {
        self.max_array_layers
    }

    pub fn max_buffer_size(&self) -> u64 {
        self.inner.max_buffer_size
    }

    /// The features enabled on the device.
    pub fn features(&self) -> &[String] {
        &self.inner.features
    }

    /// Whether the device is a software renderer on the CPU (Mesa's llvmpipe, WARP).
    pub fn is_software(&self) -> bool {
        self.software
    }

    /// The record `craft-gpu` hosts read.
    pub fn device_caps(&self) -> &DeviceCaps {
        &self.inner
    }
}

/// Which adapter [`Gpu::headless`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterChoice {
    /// A software renderer on the CPU (Mesa's llvmpipe on Linux, WARP on Windows): the same
    /// results on every machine, what the tests use.
    Software,
    /// The system's preferred adapter, hardware when there is one.
    Any,
}

/// A wgpu device and queue with their capabilities.
#[derive(Clone, Debug)]
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    caps: Caps,
    /// What became of the device, where somebody watches it ([`Gpu::watched`]).
    health: DeviceHealth,
}

impl Gpu {
    /// The host's device (eframe's), shared with it.
    pub fn from_host(device: wgpu::Device, queue: wgpu::Queue, info: &wgpu::AdapterInfo) -> Gpu {
        let caps = Caps::of(info, &device);
        Gpu { device, queue, caps, health: DeviceHealth::default() }
    }

    /// The device, its loss and its uncaptured errors recorded from now on instead of panicked on: everything asked of
    /// it after one is refused. `wake` as [`DeviceHealth::watch`] has it. For the one who opened the device: it has one
    /// handler of each kind.
    pub fn watched(mut self, wake: impl Fn() + Send + Sync + 'static) -> Gpu {
        self.health = DeviceHealth::watch(&self.device, wake);
        self
    }

    pub fn health(&self) -> &DeviceHealth {
        &self.health
    }

    /// Refuses a device that is gone or failed.
    pub fn usable(&self) -> Result<(), GpuError> {
        match self.health.fault() {
            None => Ok(()),
            Some(Fault::Lost(detail)) => Err(GpuError::DeviceLost { detail }),
            Some(Fault::Error(detail)) => Err(GpuError::DeviceError { detail }),
        }
    }

    /// Waits until the work submitted so far is done.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn wait(&self) -> Result<(), GpuError> {
        self.usable()?;
        let done = self.health.poll_by(|| self.device.poll(wgpu::PollType::wait_indefinitely()));
        self.usable()?;
        match done {
            Some(Err(e)) => Err(GpuError::Wait { detail: e.to_string() }),
            _ => Ok(()),
        }
    }

    /// A device of its own, without a window, on the primary backends (Vulkan, Metal, DX12; the
    /// `WGPU_BACKEND` variable may name others). No adapter is [`GpuError::NoAdapter`], which
    /// callers report; tests never treat it as a pass. Native only: a browser hands its device
    /// over asynchronously, through [`Gpu::from_host`].
    ///
    /// Open one per process and share it (a [`Gpu`] is a cheap clone, usable from any thread):
    /// opening devices concurrently on several threads crashed the process on D3D12 with WARP
    /// (an access violation in the driver stack, #53).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn headless(choice: AdapterChoice) -> Result<Gpu, GpuError> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        if wgpu::Backends::from_env().is_none() {
            desc.backends = wgpu::Backends::PRIMARY;
        }
        let instance = wgpu::Instance::new(desc);
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: choice == AdapterChoice::Software,
            compatible_surface: None,
            ..Default::default()
        };
        let adapter =
            now(instance.request_adapter(&options), |detail| GpuError::NoAdapter { detail })?.map_err(|e| GpuError::NoAdapter { detail: e.to_string() })?;
        let info = adapter.get_info();
        if choice == AdapterChoice::Software && info.device_type != wgpu::DeviceType::Cpu {
            return Err(GpuError::NoAdapter { detail: format!("no software adapter; the fallback offered is {} ({:?})", info.name, info.device_type) });
        }
        let desc = wgpu::DeviceDescriptor {
            label: Some("fantasymapcraft-gpu headless"),
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        };
        let (device, queue) =
            now(adapter.request_device(&desc), |detail| GpuError::NoDevice { detail })?.map_err(|e| GpuError::NoDevice { detail: e.to_string() })?;
        Ok(Gpu::from_host(device, queue, &info))
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn caps(&self) -> &Caps {
        &self.caps
    }
}

/// The output of a future that is already complete. wgpu's native back ends answer adapter and
/// device requests at once; one that does not is reported as `pending` makes it (no adapter for an
/// adapter request, a failed device for a device request), never waited on in a loop.
#[cfg(not(target_arch = "wasm32"))]
fn now<F: std::future::Future>(future: F, pending: impl FnOnce(String) -> GpuError) -> Result<F::Output, GpuError> {
    use std::task::{Context, Poll, Waker};
    let mut future = std::pin::pin!(future);
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => Ok(out),
        Poll::Pending => Err(pending("the graphics driver did not answer at once".into())),
    }
}
