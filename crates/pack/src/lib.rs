//! FantasyMapCraft `pack` (layer 3): the pack and look model (architecture §6.5) and exact pack
//! resolution (§6.4).
//!
//! - [`manifest`]: [`PackId`], [`ItemId`], [`Mode`] and the [`Manifest`] (`pack.toml`);
//! - [`look`]: [`Look`], its [`Style`]s keyed by core layer id ([`StyleKey`]), [`Colour`], and the
//!   palette it paints its roles with;
//! - [`role`]: [`Role`], the fixed colour-role vocabulary of each [`Mode`] ([`Mode::roles`]);
//! - [`palette`]: [`Palette`], role → [`Paint`] (sRGB, authored in Oklab by the pipeline) with a
//!   print mapping ([`PrintPaint`]), and [`palette_for`], the fallback between two looks;
//! - [`paper`]: [`PaperPreset`], the paper and roll parameters a map's sheet starts with,
//!   mirroring the fields the document stores (no dependency on `doc`);
//! - [`symbol`]: [`Symbol`], art baked to canonical `geom` geometry (fills and lines in quanta)
//!   by the pack-build tool, which owns SVG import; the runtime reads integers only. Each part
//!   names the role it paints and its kind; the symbol names its slot, variant group and weight,
//!   footprint, default size and view;
//! - [`theme`]: bounded themes, exact inheritance, aliases, line/text classes and schemas,
//!   font identities and preset references (design 05 §1, R4 §3.6);
//! - [`ledger`]: [`Ledger`], the pack's provenance record (`ledger.toml`, R4 §3.3): every other
//!   file's SHA-256 ([`Sha256`]), licence, authors, kind, revision and receipt, checked against
//!   the files by [`Pack::load`];
//! - [`mod@pack`]: [`Pack`] (every file read, checked and cross-referenced), its content hash,
//!   [`PackKey`], [`PackLimits`] and [`resolve`]. Brush recipes are `brush-model`'s
//!   [`fantasymapcraft_brush_model::Recipe`], which checks them as they are read;
//! - [`outside`]: format 3, packs made by others (docs/pack-format.md): what a pack says it is before anything else ([`head`]), its
//!   files' forms, what it says of itself ([`About`]), and all it is refused for that ours are not;
//! - [`items`]: [`resolve_item`], the one way a symbol named by its exact drawing is found: in its exact
//!   pack, or in a newer version whose ledger records that the drawing is the same, or declares one in its place;
//! - [`list`]: a list of packages to download, and the addresses of one (docs/pack-format.md §11);
//! - [`brushes`]: [`resolve_brush`], the one way a stroke's brush is found among the loaded packs
//!   (the map's pinned packs first; differing duplicates refused, [`BrushRefusal`]).
//!
//! **Validation.** As in `brush-model` and `doc`: every public type with a constraint is read
//! through a private copy and a checked conversion, so there is no public way to deserialize one
//! unchecked; lists and tables stop reading at their caps and texts at their byte limits. Each file
//! is refused past its byte limit before it is parsed, which bounds what the TOML and XML readers
//! build, and the pack's file count and total bytes are checked before any file is.
//!
//! No file system (bytes in; `format` decodes bundles through `base::io`), no clock, no
//! randomness; ordered maps only.
//!
//! **Status: unstable P0c skeleton** (roadmap §10.1): the schema may change without migration until
//! format 1. Not here yet: previews, frames, patterns and textures.

#![doc = "Unstable: provisional schema (P0c), may change without migration until format 1."]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod border;
pub mod brushes;
mod check;
mod error;
pub mod items;
pub mod ledger;
pub mod list;
pub mod look;
pub mod manifest;
pub mod outside;
pub mod pack;
pub mod palette;
pub mod paper;
pub mod role;
mod sha256;
pub mod symbol;
pub mod theme;

pub use border::{Border, BorderPaint, BorderPart, BorderPiece};
pub use brushes::{BrushRefusal, resolve_brush, resolve_brush_source, resolve_brush_sources};
pub use check::MAX_NAME_CHARS;
pub use error::{BorderFault, PackError};
pub use items::{Found, resolve_item};
pub use ledger::{
    AssetKind, CalendarDate, DerivedInput, EarlierVersion, GeneratorRef, LEDGER_PATH, Ledger, LedgerEntry, PIPELINE_ROOT, Receipt, RenderRecord, TransformRef,
};
pub use look::{CoastPenStyle, CoastStyle, Colour, HatchingStyle, Look, RipplesStyle, ShallowsStyle, Style, StyleKey, WaterLineStyle};
pub use manifest::{ItemId, MAX_SIZE_PERCENT, MIN_SIZE_PERCENT, Manifest, Mode, PACK_FORMAT, PackId, SlotId};
pub use outside::{About, Head, Made, OUTSIDE_FORMAT, PAPER_RECIPE, SlotName, head};
pub use pack::{
    Pack, PackCounts, PackKey, PackLimits, read_border, read_ledger, read_look, read_manifest, read_palette, read_paper, read_recipe, read_symbol, read_theme,
    resolve,
};
pub use palette::{Paint, PaintSource, Palette, PrintPaint, palette_for};
pub use paper::{Folds, PaperParams, PaperPreset, RollEdges, RollPreset};
pub use role::{Role, TRANSLUCENT};
pub use sha256::Sha256;
pub use symbol::{Geometry, Line, PartKind, Symbol, SymbolInfo, SymbolPart, View};

pub use theme::{FontRef, LabelClass, LineClass, LineStyle, OrnamentClass, OrnamentStyle, PresetRef, SymbolSet, TextCase, TextStyle, Theme, ThemeRef};
