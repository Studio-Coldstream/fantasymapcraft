//! Why the GPU did not do what was asked (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};

/// The longest detail an error keeps, in bytes.
pub const MAX_DETAIL: usize = 256;

/// A refusal or failure of this crate.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GpuError {
    /// No adapter could be found (no GPU, and no software renderer such as Mesa's llvmpipe).
    NoAdapter { detail: String },
    /// The adapter would not give a device.
    NoDevice { detail: String },
    /// The device is gone: its driver was reset, the computer slept, or it was taken away.
    DeviceLost { detail: String },
    /// The device reported an error nobody asked for, so what it draws is not trusted.
    DeviceError { detail: String },
    /// The host's target is in a format the compositor does not draw into; `format` names it.
    TargetFormat { format: String },
    /// A texture to draw into or read back is not one the crate can use (its size, format,
    /// layers, samples or usage).
    TargetMismatch,
    /// A size is 0 or past what the device or this crate allows: `what` is `width × height`, `max`
    /// the most each side may be.
    TooLarge { what: &'static str, width: u32, height: u32, max: u32 },
    /// More of something than allowed: `what` names it.
    TooMany { what: &'static str, max: u32 },
    /// A value is outside its range: `field` names it.
    OutOfRange { field: &'static str },
    /// Every slot of the tile atlas holds a tile.
    AtlasFull { slots: u32 },
    /// A frame places a tile the atlas does not hold.
    MissingTile,
    /// A frame has a target run for which no wet overlay of that target was handed over.
    MissingOverlay,
    /// This kind of run is not composited yet; `what` names it.
    Unsupported { what: &'static str },
    /// Reading pixels back from the GPU failed, for the reason given.
    Readback { detail: String },
    /// Waiting for the GPU to finish its work failed, for the reason given.
    Wait { detail: String },
    /// The memory `what` needs, `needed` bytes, is past the `budget` the host gave it.
    OverBudget { what: &'static str, needed: u64, budget: u64 },
    /// A region's tip loops (`EdgeGeometry::tips`) are not convex, not all turned one way, or not
    /// filled by the positive rule, so their overlap cannot be counted exactly.
    TipNotConvex,
}

/// `detail` cut to at most [`MAX_DETAIL`] bytes, on a character boundary.
pub(crate) fn short(detail: &str) -> String {
    let mut end = detail.len().min(MAX_DETAIL);
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    detail.get(..end).unwrap_or_default().to_owned()
}

impl Explain for GpuError {
    fn message(&self) -> Message {
        match self {
            GpuError::NoAdapter { detail } => {
                Message::new("No graphics adapter was found, so the canvas cannot draw on the GPU: {detail}").with("detail", Arg::Literal(short(detail)))
            }
            GpuError::NoDevice { detail } => Message::new("The graphics adapter could not be opened: {detail}").with("detail", Arg::Literal(short(detail))),
            GpuError::DeviceLost { detail } => Message::new("The graphics device was lost: {detail}").with("detail", Arg::Literal(short(detail))),
            GpuError::DeviceError { detail } => Message::new("The graphics device reported an error: {detail}").with("detail", Arg::Literal(short(detail))),
            GpuError::TargetFormat { format } => {
                Message::new("The canvas cannot draw into a {format} surface; it draws into 8-bit RGBA or BGRA without sRGB conversion.")
                    .with("format", Arg::Literal(short(format)))
            }
            GpuError::TargetMismatch => Message::new("The canvas surface does not match the picture drawn into it (its size, format or use)."),
            GpuError::TooLarge { what, width, height, max } => {
                Message::new("A {what} of {width} × {height} pixels cannot be made: each side must be from 1 to {max} pixels.")
                    .with("what", Arg::Literal((*what).to_owned()))
                    .with("width", *width)
                    .with("height", *height)
                    .with("max", *max)
            }
            GpuError::TooMany { what, max } => {
                Message::new("There are more {what} than the {max} allowed.").with("what", Arg::Literal((*what).to_owned())).with("max", *max)
            }
            GpuError::OutOfRange { field } => Message::new("The value of {field} is out of range.").with("field", Arg::Literal((*field).to_owned())),
            GpuError::AtlasFull { slots } => Message::new("All {slots} tile slots on the GPU are in use.").with("slots", *slots),
            GpuError::MissingTile => Message::new("A tile to draw has not been uploaded to the GPU."),
            GpuError::TipNotConvex => {
                Message::new("The tip of a land stroke could not be drawn wet: its parts are not convex or do not all turn the same way.")
            }
            GpuError::OverBudget { what, needed, budget } => {
                Message::new("The {what} would need {needed} bytes of GPU memory, more than the {budget} bytes allowed.")
                    .with("what", Arg::Literal((*what).to_owned()))
                    .with("needed", i64::try_from(*needed).unwrap_or(i64::MAX))
                    .with("budget", i64::try_from(*budget).unwrap_or(i64::MAX))
            }
            GpuError::MissingOverlay => Message::new("The stroke being painted into a target has no live overlay to draw it from."),
            GpuError::Unsupported { what } => Message::new("The GPU canvas cannot draw {what} yet.").with("what", Arg::Literal((*what).to_owned())),
            GpuError::Readback { detail } => {
                Message::new("The picture could not be read back from the GPU: {detail}").with("detail", Arg::Literal(short(detail)))
            }
            GpuError::Wait { detail } => Message::new("Waiting for the GPU to finish its work failed: {detail}").with("detail", Arg::Literal(short(detail))),
        }
    }
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for GpuError {}
