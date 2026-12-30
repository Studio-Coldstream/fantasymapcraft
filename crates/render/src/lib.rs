//! FantasyMapCraft `render` (layer 6): the CPU reference back end of `derive`'s display list
//! (architecture §5.2), PNG, SVG and PDF writers (§5.7).
//!
//! - [`raster`]: [`CpuBackend`], the [`fantasymapcraft_derive::Backend`] that is the oracle: a
//!   display list drawn by `vello_cpu` on its scalar level, the same bytes on every target, into
//!   bands of [`BAND_ROWS`] rows, tiles of [`TILE`] pixels and previews; geometry is prepared
//!   once per target ([`scene`]: quanta to pixels, strokes expanded, clipped, snapped);
//! - [`png_export`]: [`write_png`], the raster streamed band by band to a `base::io` sink;
//! - [`picture`]: a PNG's or JPEG's pixels, for the editor's reference picture (never an export's);
//! - [`glb`]: the map on its sheet, flat or rolled, as a 3D model (glTF 2.0 in one file);
//! - [`svg`]: [`write_svg`], the same list as an SVG document, one user unit per map unit.
//!
//! Cancel tokens and progress are `derive`'s; cancellation is checked, and progress reported,
//! every few thousand vertices while preparing or writing (however long one ring is), after every
//! drawing operation and after each band. Refusals are [`RenderError`] (from `derive`) or
//! [`ExportError`], each with its [`fantasymapcraft_base::Explain`] message.
//!
//! **Status.** Paths (fills and strokes) and groups (opacity, clip) are drawn, and since R4-R1a
//! symbol instances: each part in its role's paint (none: not drawn), lines stroked in the
//! symbol's box, placeholders in their own colours, and pattern paints on paths and parts alike;
//! the SVG writer defines each symbol and paints once (`<symbol>`, paints compared on the roles
//! the symbol uses) and places it with `<use>`. A pattern too detailed for the area it fills is
//! drawn in its average colour where its tile is finer than the raster shows, reported by
//! [`Raster::notices`] ([`RenderNotice`]), and refused by name where its tiles show. Since R5-TE2 labels' glyph runs are drawn as their outlines (a fill on the CPU, a `<path>` in
//! SVG and PDF: no text or embedded fonts). PDF uses [`PdfBackend`] through craft-pdf (D29). Golden
//! tests pin the output's hashes across targets — scenes of paths, instances, placed symbols,
//! lines and realms, labels, paper, a half-opaque layer and a junction across layers
//! (determinism, blessed with `FMCRAFT_BLESS=1`); golden images with parity tolerances
//! (`docs/parity.md`) come with the first feature whose look they fix. `examples/specimen.rs` draws fixture symbols under
//! two looks and a placeholder.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod error;
pub mod glb;
pub mod memory;
mod num;
pub mod pdf;
pub use pdf::{PdfBackend, write_pdf_sized};
pub mod picture;
pub mod png_export;
pub mod raster;
pub mod rolled;
pub mod scene;
pub mod svg;

pub use error::{ExportError, MAX_DETAIL};
pub use fantasymapcraft_derive::RenderError;
pub use png_export::{ENCODER_SMALL, write_pixels_png, write_png, write_png_within};
pub use raster::{BAND_ROWS, CpuBackend, MAX_PREVIEW_SIDE, PixelRect, Plan, Raster, TILE};
pub use scene::RenderNotice;
pub use svg::{write_svg, write_svg_sized};
