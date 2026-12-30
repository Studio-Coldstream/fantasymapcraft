//! Numbers as SVG writes them. Adapted from storytold/craft-libs @ 2d9d096,
//! `crates/svg/src/write.rs` (`shortest`), MIT OR Apache-2.0; see `third_party/vendored.toml`.
//!
//! Changed from upstream: a function over `fmt::Write` instead of returning a `String`, and
//! negative zero written as `0`.
//!
//! The shortest decimal that reads back as the same `f64` (Rust's `Display`, which never uses an
//! exponent and does not depend on the platform), so output is the same on every target. SVG has
//! no spelling for a value that is not finite, so one is written as `0`.

use std::fmt::{self, Write};

pub(crate) fn shortest(out: &mut impl Write, value: f64) -> fmt::Result {
    if value.is_finite() && value != 0.0 { write!(out, "{value}") } else { out.write_char('0') }
}
