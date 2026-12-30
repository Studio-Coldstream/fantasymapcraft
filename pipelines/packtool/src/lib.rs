//! FantasyMapCraft's pack pipeline tool (R4 plan §3.1): an unshipped binary where pack art is made
//! from code, reproducibly. Generators draw symbols as `pack` reads them; sheets lay the candidates
//! out for review through `render`. What it bakes is what the app reads, drawn the way the app
//! draws it. Nothing depends on this package; nothing in the app runs a generator.
//!
//! - [`check`]: the art relations of a theme's candidates, or a built pack's symbols (E6);
//! - [`generators`] (`src/gen/`, the `gen` command): themes, their slots' generators (each a pure function of parameters and a seed, with
//!   an id and a version), and the candidates they write; [`generators::reference`] is the reference
//!   generator;
//! - [`hand`]: the hand kit, a theme's drawing character and the primitives generators draw with;
//! - [`sheet`]: a theme's candidates on a numbered sheet, as SVG and PNG;
//! - [`lines_sheet`]: the review sheet of the `lines` crate's rivers and routes (R5 LI1);
//! - [`text_sheet`]: the specimen sheet of the `text` crate's labels (R5 TE1);
//! - [`font`]: Lex Gwyndor, the Pencil looks' lettering face, cut from LXGW WenKai Lite (D257);
//! - [`pencil_sheet`]: the Pencil theme's anchor sheet, both looks side by side (R4 pencil, D141);
//! - [`out`]: the only place the tool writes, inside the repository's `target/pipeline/`;
//! - [`rng`]: a generator's seeded number stream;
//! - the records (R4 plan §3.3–3.5, P3): [`snapshot`] (parameter snapshots), [`receipt`]
//!   (approvals), [`accept`] (writing them), [`ledger`] (`build` and `check <pack>`),
//!   [`transform`] (what makes derived files), [`policy`] (`pipelines/policy.toml` and the
//!   repository), [`versions`] (the earlier versions a ledger records), [`redrawn`] (which drawings take the place of earlier ones) and [`rules`] (§3.5's rules, refusals and the origin scan);
//! - [`assets`]: the rules over every pack and record of the repository, for `cargo xtask assets`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod accept;
pub mod assets;
pub mod check;
mod error;
pub mod font;
// `gen` is a reserved word in edition 2024; the folder keeps the plan's name (R4 plan §3.1).
#[path = "gen/mod.rs"]
pub mod generators;
pub mod hand;
pub mod ledger;
pub mod lines_sheet;
pub mod out;
pub mod palette;
pub mod palette_sheet;
pub mod pencil_sheet;
pub mod policy;
pub mod receipt;
pub mod redrawn;
pub mod rng;
pub mod rules;
pub mod sheet;
pub mod snapshot;
pub mod text_sheet;
pub mod transform;
pub mod versions;
mod vignette;

pub use error::Error;
