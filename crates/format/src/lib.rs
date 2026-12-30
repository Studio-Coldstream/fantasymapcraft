//! FantasyMapCraft `format` (layer 5): the map file (`docs/map-format.md`), **version 1, still a
//! draft**, and the journal's patches, bytes in and bytes out.
//!
//! - [`bundle`]: the map bundle (`mimetype`, `meta.json`, `document.json`), its versions and its
//!   reader's checks; a bundle is also the **checkpoint content** the journal stores (the map with
//!   its id floor and `Seq` high water; the journal keeps the invocation ledger in its own books
//!   beside it);
//! - [`patch`]: the journal patch codec, typed patches for the P0c edits, the stroke's stack append, R5's property edits
//!   and the map's title, applied through `doc`'s checked edits, with the restore patches undo and redo need;
//! - [`painted`]: a painted object changed in place by what changed (the chunk patch), and the one
//!   builder of the patch that changes a painted object, which every path uses;
//! - [`parts`]: a patch larger than one journal record as the parts of one group, and their
//!   assembly before the patch is decoded and applied once;
//! - [`revert`]: [`diff`], the patches between two versions of a map (undo and redo, computed
//!   when they happen, so replay never needs the history);
//! - [`zip`]: the minimal ZIP envelope, a deterministic writer and a strict reader of only what it
//!   writes;
//! - [`fmpack`]: a pack as one file (`.fmpack`), in the same envelope (docs/pack-format.md);
//! - [`limits`]: [`BundleLimits`], the byte and entry caps checked before any reader runs, and
//!   [`Build`], which builds read and write a version in development;
//! - [`schema`]: the written schema of a map's two JSON entries (`docs/map-format.schema.json`), made from their types;
//! - [`uses`]: the features newer than version 1's first release that a file lists, and which programs open it;
//! - [`FormatError`]: every refusal, with its `Explain` message.
//!
//! **Version 1 is final** ([`bundle::DRAFT`]): what may be added to it, and what would be a new version, docs/map-format.md §5 says.
//! Its drafts and version 0, the one before it, say `unstable: true` in `meta.json`, and release builds (no `debug_assertions`)
//! refuse to read them. The journal's patches follow the same rule.
//!
//! **Hostile input.** Every read is bounded before it allocates: the bundle's file, entry count,
//! entry and total bytes come from the ZIP directory and are checked before an entry is read, so
//! the bytes handed to `doc`'s readers (which cap each list) are capped too; a patch's length is
//! checked before it is parsed. Values are read through `doc`'s validated types, and a Battle map's wall plan
//! through `battle`'s check as well (that its walls meet only at their ends is above `doc`). Arithmetic is
//! checked; nothing here panics.
//!
//! Not here yet: embedded packs and assets, previews.

#![doc = "Unstable: version 1 is a draft, development only; may change without migration until it is frozen."]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod bundle;
mod error;
pub mod fmpack;
mod former;
mod keys;
pub mod limits;
pub mod painted;
pub mod parts;
pub mod patch;
pub mod revert;
pub mod schema;
pub mod uses;
pub mod zip;

pub use bundle::{Floors, Opened, Stamp};
pub use error::{FormatError, MAX_DETAIL};
pub use keys::check_places;
pub use limits::{Build, BundleLimits};
pub use painted::painted_patch;
pub use patch::{Patch, RecoveryTarget, StrokeRecovery, Target};
pub use revert::{diff, diff_counting, locks_around_restore, restore_patches};
pub use uses::{Feature, FileFormat, Needs, needed};

/// Refuses a wall plan `battle` does not take ([`fantasymapcraft_battle::stored::read`]); any other payload passes.
pub(crate) fn check_plan(payload: &fantasymapcraft_doc::Payload) -> Result<(), FormatError> {
    match payload {
        fantasymapcraft_doc::Payload::WallPlan(p) => fantasymapcraft_battle::stored::read(p).map(|_| ()).map_err(FormatError::Plan),
        _ => Ok(()),
    }
}
