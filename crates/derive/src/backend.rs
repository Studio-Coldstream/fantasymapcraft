//! The contract a back end implements (architecture §5.1, §5.2, §5.6): `render` (the CPU
//! reference, SVG and PDF) draws a [`DisplayList`] under it; `gpu` (the canvas) implements no
//! `Backend` and composites the tiles a back end drew, so parity is a property of the back
//! ends, not of separate scene builders.
//!
//! No implementation lives here.

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_geom::GridRect;

use crate::{CancelToken, DisplayList, Progress};

/// The widest or tallest raster a back end is asked for, in pixels (§5.7: the pixel ceiling,
/// refused in every interface above it).
pub const MAX_RASTER_SIDE: u32 = 16_384;

/// What a back end draws: an area of the map, in quanta, into a raster of `width × height`
/// pixels or a vector document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    area: GridRect,
    kind: TargetKind,
}

/// The kind of output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetKind {
    /// Pixels, 1 to [`MAX_RASTER_SIDE`] each way.
    Raster {
        width: u32,
        height: u32,
    },
    Svg,
    Pdf,
}

impl Target {
    /// A raster target; refused when a side is 0 or past [`MAX_RASTER_SIDE`], or the area is
    /// empty on an axis.
    pub fn raster(area: GridRect, width: u32, height: u32) -> Result<Target, RenderError> {
        if !(1..=MAX_RASTER_SIDE).contains(&width) || !(1..=MAX_RASTER_SIDE).contains(&height) {
            return Err(RenderError::TooLarge { width, height, max: MAX_RASTER_SIDE });
        }
        Self::checked(area, TargetKind::Raster { width, height })
    }

    /// A vector target (`Svg` or `Pdf`); a `Raster` kind goes through [`Target::raster`].
    pub fn vector(area: GridRect, kind: TargetKind) -> Result<Target, RenderError> {
        match kind {
            TargetKind::Raster { width, height } => Self::raster(area, width, height),
            TargetKind::Svg | TargetKind::Pdf => Self::checked(area, kind),
        }
    }

    fn checked(area: GridRect, kind: TargetKind) -> Result<Target, RenderError> {
        if area.min().x < area.max().x && area.min().y < area.max().y { Ok(Target { area, kind }) } else { Err(RenderError::EmptyArea) }
    }

    pub fn area(&self) -> GridRect {
        self.area
    }

    pub fn kind(&self) -> TargetKind {
        self.kind
    }
}

/// Pixels: `width × height`, rows top to bottom, RGBA8 premultiplied in sRGB (§5.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Pixels {
    /// Refused unless `rgba` holds exactly `width × height × 4` bytes and both sides are 1 to
    /// [`MAX_RASTER_SIDE`].
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Pixels, RenderError> {
        if !(1..=MAX_RASTER_SIDE).contains(&width) || !(1..=MAX_RASTER_SIDE).contains(&height) {
            return Err(RenderError::TooLarge { width, height, max: MAX_RASTER_SIDE });
        }
        // Both sides are at most 2¹⁴, so the product fits in a u64.
        let want = u64::from(width) * u64::from(height) * 4;
        if u64::try_from(rgba.len()).ok() == Some(want) { Ok(Pixels { width, height, rgba }) } else { Err(RenderError::BadOutput) }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }
}

/// What a back end produced.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Output {
    Pixels(Pixels),
    /// An encoded document (`image/svg+xml`, `application/pdf`).
    Document {
        media_type: &'static str,
        bytes: Vec<u8>,
    },
}

/// Why a back end did not render.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RenderError {
    Cancelled,
    /// A raster side is 0 or past the ceiling.
    TooLarge {
        width: u32,
        height: u32,
        max: u32,
    },
    /// The target's area is empty.
    EmptyArea,
    /// This back end does not draw this kind of target or item; `what` names it.
    Unsupported {
        what: &'static str,
    },
    /// The back end's output does not match its target.
    BadOutput,
    /// The back end failed, for the reason given.
    Failed(Message),
}

impl Explain for RenderError {
    fn message(&self) -> Message {
        match self {
            RenderError::Cancelled => Message::new("Rendering was cancelled."),
            RenderError::TooLarge { width, height, max } => {
                Message::new("An image of {width} × {height} pixels cannot be made: each side must be from 1 to {max} pixels.")
                    .with("width", *width)
                    .with("height", *height)
                    .with("max", *max)
            }
            RenderError::EmptyArea => Message::new("The area to render is empty."),
            RenderError::Unsupported { what } => Message::new("This renderer cannot draw {what} yet.").with("what", Arg::Literal((*what).to_owned())),
            RenderError::BadOutput => Message::new("The renderer produced output that does not match what was asked for."),
            RenderError::Failed(m) => m.clone(),
        }
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for RenderError {}

/// A back end: draws a display list into a target. It checks `cancel` at least as often as it
/// reports progress, and returns [`RenderError::Cancelled`] when asked to stop (§5.7: progress at
/// least every second, cancel within 500 ms).
pub trait Backend {
    fn render(&self, dl: &DisplayList, target: Target, cancel: &CancelToken, progress: &dyn Progress) -> Result<Output, RenderError>;
}
