//! Why an export did not finish (the error contract of `base::message`).

use std::fmt;

use fantasymapcraft_base::{Arg, Explain, Message};
use fantasymapcraft_derive::RenderError;

/// The longest detail an error keeps, in bytes.
pub const MAX_DETAIL: usize = 256;

/// A failed export: the rendering failed, the sink refused the bytes, or the encoder did.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ExportError {
    Render(RenderError),
    /// The sink refused to take the bytes, for the reason given.
    Write {
        detail: String,
    },
    /// The image encoder failed, for the reason given.
    Encode {
        detail: String,
    },
    /// Even the thinnest part of the image (four rows) needs more memory than the export was
    /// allowed: `needed` bytes of `allowance` ([`crate::memory`]).
    OverBudget {
        needed: u64,
        allowance: u64,
    },
}

impl From<RenderError> for ExportError {
    fn from(e: RenderError) -> Self {
        ExportError::Render(e)
    }
}

/// `detail` cut to at most [`MAX_DETAIL`] bytes, on a character boundary.
fn short(detail: &str) -> String {
    let mut end = detail.len().min(MAX_DETAIL);
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    detail.get(..end).unwrap_or_default().to_owned()
}

impl Explain for ExportError {
    fn message(&self) -> Message {
        match self {
            ExportError::Render(e) => e.message(),
            ExportError::Write { detail } => Message::new("The export could not be written: {detail}").with("detail", Arg::Literal(short(detail))),
            ExportError::Encode { detail } => Message::new("The image could not be encoded: {detail}").with("detail", Arg::Literal(short(detail))),
            ExportError::OverBudget { needed, allowance } => Message::new(
                "Drawing even four rows of this image at once needs {needed} bytes of memory, more than the {allowance} bytes the map's budget leaves free. Export a smaller width or area.",
            )
            .with("needed", Arg::Literal(needed.to_string()))
            .with("allowance", Arg::Literal(allowance.to_string())),
        }
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message().english())
    }
}

impl std::error::Error for ExportError {}
