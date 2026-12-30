//! The built-in packs and looks hosts load:
//!
//! - **World Parchment** (`packs/world-parchment/`): the World pack — its Colour look and the
//!   look's theme (its own names style, `names.default`, #423), its Colour and Print palettes, and
//!   its approved symbols — compiled in and parsed once per process ([`world_parchment_pack`]).
//! - **Market Town** (`packs/city-market-town/`): the City pack, its look, theme, palette and
//!   approved town plan pieces, compiled in and parsed once ([`city_market_town_pack`]).
//! - **Stone and Timber** (`packs/battle-stone-and-timber/`): the Battle pack, its look, palette and
//!   approved props, doors and fittings, compiled in and parsed once ([`battle_stone_and_timber_pack`]).
//! - **World Pencil** (`packs/world-pencil/`): pencil drawings on near-white paper, its Graphite and
//!   Ink looks (one set of drawings in soft greys, or in near-black with its tone as dots) and their
//!   theme, which says which of its symbols fill which slots ([`world_pencil_pack`]).
//! - **World Marker** (`packs/world-marker/`): a black and white map drawn with one thick marker, after the owner's own
//!   hand-drawn map; its look and the theme that says which of its symbols fill which slots ([`world_marker_pack`]).
//! - **Basics** (`packs/basics/`): what every new map is made with whatever its look: the brushes of the Land and Sea
//!   brushes' shores, the papers, and the plain letters a name is in when its own pack is not here ([`basics_pack`]).
//! - **The development world symbols** (`packs/dev-world/`): placeholder shapes drawn by hand for
//!   this repository, and their own palette for looks that have none (ATTRIBUTION.md), kept beside
//!   World Parchment for maps that pin it and for existing tests ([`dev_world_pack`],
//!   [`development_packs`]).
//!
//! Every host (the editor, the CLI and MCP) loads [`host_packs`] — World Parchment first so its art
//! wins shared slots, then Market Town, then Stone and Timber, then the engine's development pack (paper presets and brushes), then
//! `dev-world`, then the engine's `shores` pack (the land tips `land-beach`, `land-ragged` and
//! `land-rocky`, CO2 plan §2.2; brushes are found by id and version whatever the order), then World
//! Pencil, World Marker and Basics (the development pack and `shores` are for maps that name them: `looks::left_behind`) — and resolves a map's look with [`host_look`] (Parchment for World, Market Town for City,
//! Stone and Timber for Battle; AGENTS.md rule 14).
//!
//! **Development pinning.** Maps that place `dev-world` symbols by item pin it by exact content hash
//! (a symbol placed by slot stores no pack); its
//! version is bumped with every change to its files (a test pins its digest), so a changed pack is
//! never mistaken for the old one.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};

use fantasymapcraft_base::parallel::{Parallel, Threads};
use fantasymapcraft_base::{Arg, Message};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_engine::looks::{BASICS_PACK, OwnLook, development, development_pack, shores_pack};
use fantasymapcraft_pack::{ItemId, Look, Pack, PackError, PackLimits};

/// The development world pack's id.
pub const DEV_WORLD: &str = "dev-world";

/// The Stone and Timber pack's id.
pub const BATTLE_STONE_AND_TIMBER: &str = "battle-stone-and-timber";

/// Stone and Timber's look id.
pub const STONE_AND_TIMBER_LOOK: &str = "stone-and-timber";

/// The Market Town pack's id.
pub const CITY_MARKET_TOWN: &str = "city-market-town";

/// Market Town's look id.
pub const MARKET_TOWN_LOOK: &str = "market-town";

/// The World Parchment pack's id.
pub const WORLD_PARCHMENT: &str = "world-parchment";

/// The World Pencil pack's id, and its first look's.
pub const WORLD_PENCIL: &str = "world-pencil";
pub const GRAPHITE_LOOK: &str = "graphite";

/// The World Marker pack's id, and its look's.
pub const WORLD_MARKER: &str = "world-marker";
pub const MARKER_LOOK: &str = "black";

/// World Parchment's Colour look id.
pub const PARCHMENT_LOOK: &str = "parchment";

/// Every file of Basics, by its path in the pack.
const BASICS_FILES: &[(&str, &[u8])] = &[
    // sorted
    ("brushes/land-beach.toml", include_bytes!("../../../packs/basics/brushes/land-beach.toml")),
    ("brushes/land-ragged.toml", include_bytes!("../../../packs/basics/brushes/land-ragged.toml")),
    ("brushes/land-rocky.toml", include_bytes!("../../../packs/basics/brushes/land-rocky.toml")),
    ("ledger.toml", include_bytes!("../../../packs/basics/ledger.toml")),
    ("pack.toml", include_bytes!("../../../packs/basics/pack.toml")),
    ("palettes/names-city.toml", include_bytes!("../../../packs/basics/palettes/names-city.toml")),
    ("palettes/names-world.toml", include_bytes!("../../../packs/basics/palettes/names-world.toml")),
    ("papers/aged.toml", include_bytes!("../../../packs/basics/papers/aged.toml")),
    ("papers/plain.toml", include_bytes!("../../../packs/basics/papers/plain.toml")),
    ("papers/rolled.toml", include_bytes!("../../../packs/basics/papers/rolled.toml")),
    ("themes/names-city.toml", include_bytes!("../../../packs/basics/themes/names-city.toml")),
    ("themes/names-world.toml", include_bytes!("../../../packs/basics/themes/names-world.toml")),
];

/// Every file of `dev-world`, by its path in the pack. Pack paths are listed by hand: the crate
/// reads no file system (the bytes are compiled in).
const DEV_WORLD_FILES: &[(&str, &[u8])] = &[
    // sorted
    ("pack.toml", include_bytes!("../packs/dev-world/pack.toml")),
    ("palettes/development.toml", include_bytes!("../packs/dev-world/palettes/development.toml")),
    ("symbols/hill-a.toml", include_bytes!("../packs/dev-world/symbols/hill-a.toml")),
    ("symbols/hill-b.toml", include_bytes!("../packs/dev-world/symbols/hill-b.toml")),
    ("symbols/mountain-a.toml", include_bytes!("../packs/dev-world/symbols/mountain-a.toml")),
    ("symbols/mountain-b.toml", include_bytes!("../packs/dev-world/symbols/mountain-b.toml")),
    ("symbols/mountain-c.toml", include_bytes!("../packs/dev-world/symbols/mountain-c.toml")),
    ("symbols/town.toml", include_bytes!("../packs/dev-world/symbols/town.toml")),
    ("symbols/tree-broadleaf.toml", include_bytes!("../packs/dev-world/symbols/tree-broadleaf.toml")),
    ("symbols/tree-conifer.toml", include_bytes!("../packs/dev-world/symbols/tree-conifer.toml")),
];

/// Every file of `world-parchment`, by its path in the pack (compiled in so no host needs file
/// system access to load the pack).
const WORLD_PARCHMENT_FILES: &[(&str, &[u8])] = &[
    // sorted
    ("ledger.toml", include_bytes!("../../../packs/world-parchment/ledger.toml")),
    ("looks/parchment.toml", include_bytes!("../../../packs/world-parchment/looks/parchment.toml")),
    ("pack.toml", include_bytes!("../../../packs/world-parchment/pack.toml")),
    ("palettes/parchment-print.toml", include_bytes!("../../../packs/world-parchment/palettes/parchment-print.toml")),
    ("palettes/parchment.toml", include_bytes!("../../../packs/world-parchment/palettes/parchment.toml")),
    ("symbols/arches.1.toml", include_bytes!("../../../packs/world-parchment/symbols/arches.1.toml")),
    ("symbols/arches.2.toml", include_bytes!("../../../packs/world-parchment/symbols/arches.2.toml")),
    ("symbols/arches.3.toml", include_bytes!("../../../packs/world-parchment/symbols/arches.3.toml")),
    ("symbols/arches.4.toml", include_bytes!("../../../packs/world-parchment/symbols/arches.4.toml")),
    ("symbols/arrow.1.toml", include_bytes!("../../../packs/world-parchment/symbols/arrow.1.toml")),
    ("symbols/arrow.2.toml", include_bytes!("../../../packs/world-parchment/symbols/arrow.2.toml")),
    ("symbols/arrow.3.toml", include_bytes!("../../../packs/world-parchment/symbols/arrow.3.toml")),
    ("symbols/arrow.4.toml", include_bytes!("../../../packs/world-parchment/symbols/arrow.4.toml")),
    ("symbols/bare-tree.1.toml", include_bytes!("../../../packs/world-parchment/symbols/bare-tree.1.toml")),
    ("symbols/bare-tree.2.toml", include_bytes!("../../../packs/world-parchment/symbols/bare-tree.2.toml")),
    ("symbols/bare-tree.3.toml", include_bytes!("../../../packs/world-parchment/symbols/bare-tree.3.toml")),
    ("symbols/bare-tree.4.toml", include_bytes!("../../../packs/world-parchment/symbols/bare-tree.4.toml")),
    ("symbols/bold-hill.4.toml", include_bytes!("../../../packs/world-parchment/symbols/bold-hill.4.toml")),
    ("symbols/bold-hill.5.toml", include_bytes!("../../../packs/world-parchment/symbols/bold-hill.5.toml")),
    ("symbols/bold-hill.6.toml", include_bytes!("../../../packs/world-parchment/symbols/bold-hill.6.toml")),
    ("symbols/bold-hill.7.toml", include_bytes!("../../../packs/world-parchment/symbols/bold-hill.7.toml")),
    ("symbols/boulder.5.toml", include_bytes!("../../../packs/world-parchment/symbols/boulder.5.toml")),
    ("symbols/boulder.6.toml", include_bytes!("../../../packs/world-parchment/symbols/boulder.6.toml")),
    ("symbols/boulder.7.toml", include_bytes!("../../../packs/world-parchment/symbols/boulder.7.toml")),
    ("symbols/boulder.8.toml", include_bytes!("../../../packs/world-parchment/symbols/boulder.8.toml")),
    ("symbols/bridge.1.toml", include_bytes!("../../../packs/world-parchment/symbols/bridge.1.toml")),
    ("symbols/bridge.2.toml", include_bytes!("../../../packs/world-parchment/symbols/bridge.2.toml")),
    ("symbols/bridge.3.toml", include_bytes!("../../../packs/world-parchment/symbols/bridge.3.toml")),
    ("symbols/bridge.4.toml", include_bytes!("../../../packs/world-parchment/symbols/bridge.4.toml")),
    ("symbols/broadleaf.1.toml", include_bytes!("../../../packs/world-parchment/symbols/broadleaf.1.toml")),
    ("symbols/broadleaf.2.toml", include_bytes!("../../../packs/world-parchment/symbols/broadleaf.2.toml")),
    ("symbols/broadleaf.3.toml", include_bytes!("../../../packs/world-parchment/symbols/broadleaf.3.toml")),
    ("symbols/broadleaf.4.toml", include_bytes!("../../../packs/world-parchment/symbols/broadleaf.4.toml")),
    ("symbols/broadleaf.5.toml", include_bytes!("../../../packs/world-parchment/symbols/broadleaf.5.toml")),
    ("symbols/broadleaf.6.toml", include_bytes!("../../../packs/world-parchment/symbols/broadleaf.6.toml")),
    ("symbols/castle.1.toml", include_bytes!("../../../packs/world-parchment/symbols/castle.1.toml")),
    ("symbols/castle.2.toml", include_bytes!("../../../packs/world-parchment/symbols/castle.2.toml")),
    ("symbols/castle.3.toml", include_bytes!("../../../packs/world-parchment/symbols/castle.3.toml")),
    ("symbols/castle.4.toml", include_bytes!("../../../packs/world-parchment/symbols/castle.4.toml")),
    ("symbols/cave.1.toml", include_bytes!("../../../packs/world-parchment/symbols/cave.1.toml")),
    ("symbols/cave.2.toml", include_bytes!("../../../packs/world-parchment/symbols/cave.2.toml")),
    ("symbols/cave.3.toml", include_bytes!("../../../packs/world-parchment/symbols/cave.3.toml")),
    ("symbols/cave.4.toml", include_bytes!("../../../packs/world-parchment/symbols/cave.4.toml")),
    ("symbols/city.1.toml", include_bytes!("../../../packs/world-parchment/symbols/city.1.toml")),
    ("symbols/city.2.toml", include_bytes!("../../../packs/world-parchment/symbols/city.2.toml")),
    ("symbols/city.3.toml", include_bytes!("../../../packs/world-parchment/symbols/city.3.toml")),
    ("symbols/city.4.toml", include_bytes!("../../../packs/world-parchment/symbols/city.4.toml")),
    ("symbols/close-town.1.toml", include_bytes!("../../../packs/world-parchment/symbols/close-town.1.toml")),
    ("symbols/close-town.2.toml", include_bytes!("../../../packs/world-parchment/symbols/close-town.2.toml")),
    ("symbols/close-town.3.toml", include_bytes!("../../../packs/world-parchment/symbols/close-town.3.toml")),
    ("symbols/close-town.4.toml", include_bytes!("../../../packs/world-parchment/symbols/close-town.4.toml")),
    ("symbols/close-village.1.toml", include_bytes!("../../../packs/world-parchment/symbols/close-village.1.toml")),
    ("symbols/close-village.2.toml", include_bytes!("../../../packs/world-parchment/symbols/close-village.2.toml")),
    ("symbols/close-village.3.toml", include_bytes!("../../../packs/world-parchment/symbols/close-village.3.toml")),
    ("symbols/close-village.4.toml", include_bytes!("../../../packs/world-parchment/symbols/close-village.4.toml")),
    ("symbols/clustered-hamlet.1.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-hamlet.1.toml")),
    ("symbols/clustered-hamlet.2.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-hamlet.2.toml")),
    ("symbols/clustered-hamlet.3.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-hamlet.3.toml")),
    ("symbols/clustered-hamlet.4.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-hamlet.4.toml")),
    ("symbols/clustered-town.1.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-town.1.toml")),
    ("symbols/clustered-town.2.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-town.2.toml")),
    ("symbols/clustered-town.3.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-town.3.toml")),
    ("symbols/clustered-town.4.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-town.4.toml")),
    ("symbols/clustered-village.1.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-village.1.toml")),
    ("symbols/clustered-village.2.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-village.2.toml")),
    ("symbols/clustered-village.3.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-village.3.toml")),
    ("symbols/clustered-village.4.toml", include_bytes!("../../../packs/world-parchment/symbols/clustered-village.4.toml")),
    ("symbols/compass-lettered.1.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-lettered.1.toml")),
    ("symbols/compass-lettered.2.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-lettered.2.toml")),
    ("symbols/compass-lettered.3.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-lettered.3.toml")),
    ("symbols/compass-lettered.4.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-lettered.4.toml")),
    ("symbols/compass-ornate.1.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-ornate.1.toml")),
    ("symbols/compass-ornate.2.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-ornate.2.toml")),
    ("symbols/compass-plain.1.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-plain.1.toml")),
    ("symbols/compass-plain.2.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-plain.2.toml")),
    ("symbols/compass-star.1.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-star.1.toml")),
    ("symbols/compass-star.2.toml", include_bytes!("../../../packs/world-parchment/symbols/compass-star.2.toml")),
    ("symbols/conifer.1.toml", include_bytes!("../../../packs/world-parchment/symbols/conifer.1.toml")),
    ("symbols/conifer.2.toml", include_bytes!("../../../packs/world-parchment/symbols/conifer.2.toml")),
    ("symbols/conifer.3.toml", include_bytes!("../../../packs/world-parchment/symbols/conifer.3.toml")),
    ("symbols/conifer.4.toml", include_bytes!("../../../packs/world-parchment/symbols/conifer.4.toml")),
    ("symbols/conifer.5.toml", include_bytes!("../../../packs/world-parchment/symbols/conifer.5.toml")),
    ("symbols/conifer.6.toml", include_bytes!("../../../packs/world-parchment/symbols/conifer.6.toml")),
    ("symbols/corner-stepped-double.3.toml", include_bytes!("../../../packs/world-parchment/symbols/corner-stepped-double.3.toml")),
    ("symbols/corner-stepped-double.4.toml", include_bytes!("../../../packs/world-parchment/symbols/corner-stepped-double.4.toml")),
    ("symbols/corner-stepped.1.toml", include_bytes!("../../../packs/world-parchment/symbols/corner-stepped.1.toml")),
    ("symbols/corner-stepped.2.toml", include_bytes!("../../../packs/world-parchment/symbols/corner-stepped.2.toml")),
    ("symbols/corner.1.toml", include_bytes!("../../../packs/world-parchment/symbols/corner.1.toml")),
    ("symbols/corner.2.toml", include_bytes!("../../../packs/world-parchment/symbols/corner.2.toml")),
    ("symbols/corner.3.toml", include_bytes!("../../../packs/world-parchment/symbols/corner.3.toml")),
    ("symbols/corner.4.toml", include_bytes!("../../../packs/world-parchment/symbols/corner.4.toml")),
    ("symbols/creature-centaur.1.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-centaur.1.toml")),
    ("symbols/creature-centaur.2.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-centaur.2.toml")),
    ("symbols/creature-centaur.3.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-centaur.3.toml")),
    ("symbols/creature-centaur.4.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-centaur.4.toml")),
    ("symbols/creature-cyclops.1.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-cyclops.1.toml")),
    ("symbols/creature-cyclops.2.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-cyclops.2.toml")),
    ("symbols/creature-cyclops.3.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-cyclops.3.toml")),
    ("symbols/creature-cyclops.4.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-cyclops.4.toml")),
    ("symbols/creature-dragon.1.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-dragon.1.toml")),
    ("symbols/creature-dragon.2.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-dragon.2.toml")),
    ("symbols/creature-dragon.3.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-dragon.3.toml")),
    ("symbols/creature-dragon.4.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-dragon.4.toml")),
    ("symbols/creature-golem.1.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-golem.1.toml")),
    ("symbols/creature-golem.2.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-golem.2.toml")),
    ("symbols/creature-golem.3.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-golem.3.toml")),
    ("symbols/creature-golem.4.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-golem.4.toml")),
    ("symbols/creature-mimic.1.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-mimic.1.toml")),
    ("symbols/creature-mimic.2.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-mimic.2.toml")),
    ("symbols/creature-mimic.3.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-mimic.3.toml")),
    ("symbols/creature-mimic.4.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-mimic.4.toml")),
    ("symbols/creature-warg.1.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-warg.1.toml")),
    ("symbols/creature-warg.2.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-warg.2.toml")),
    ("symbols/creature-warg.3.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-warg.3.toml")),
    ("symbols/creature-warg.4.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-warg.4.toml")),
    ("symbols/creature-watcher.1.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-watcher.1.toml")),
    ("symbols/creature-watcher.2.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-watcher.2.toml")),
    ("symbols/creature-watcher.3.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-watcher.3.toml")),
    ("symbols/creature-watcher.4.toml", include_bytes!("../../../packs/world-parchment/symbols/creature-watcher.4.toml")),
    ("symbols/dam.1.toml", include_bytes!("../../../packs/world-parchment/symbols/dam.1.toml")),
    ("symbols/dam.2.toml", include_bytes!("../../../packs/world-parchment/symbols/dam.2.toml")),
    ("symbols/dam.3.toml", include_bytes!("../../../packs/world-parchment/symbols/dam.3.toml")),
    ("symbols/dam.4.toml", include_bytes!("../../../packs/world-parchment/symbols/dam.4.toml")),
    ("symbols/dry-tree.10.toml", include_bytes!("../../../packs/world-parchment/symbols/dry-tree.10.toml")),
    ("symbols/dry-tree.7.toml", include_bytes!("../../../packs/world-parchment/symbols/dry-tree.7.toml")),
    ("symbols/dry-tree.8.toml", include_bytes!("../../../packs/world-parchment/symbols/dry-tree.8.toml")),
    ("symbols/dry-tree.9.toml", include_bytes!("../../../packs/world-parchment/symbols/dry-tree.9.toml")),
    ("symbols/field.1.toml", include_bytes!("../../../packs/world-parchment/symbols/field.1.toml")),
    ("symbols/field.2.toml", include_bytes!("../../../packs/world-parchment/symbols/field.2.toml")),
    ("symbols/field.3.toml", include_bytes!("../../../packs/world-parchment/symbols/field.3.toml")),
    ("symbols/field.4.toml", include_bytes!("../../../packs/world-parchment/symbols/field.4.toml")),
    ("symbols/hamlet.1.toml", include_bytes!("../../../packs/world-parchment/symbols/hamlet.1.toml")),
    ("symbols/hamlet.2.toml", include_bytes!("../../../packs/world-parchment/symbols/hamlet.2.toml")),
    ("symbols/hamlet.3.toml", include_bytes!("../../../packs/world-parchment/symbols/hamlet.3.toml")),
    ("symbols/hamlet.4.toml", include_bytes!("../../../packs/world-parchment/symbols/hamlet.4.toml")),
    ("symbols/hill.1.toml", include_bytes!("../../../packs/world-parchment/symbols/hill.1.toml")),
    ("symbols/hill.2.toml", include_bytes!("../../../packs/world-parchment/symbols/hill.2.toml")),
    ("symbols/hill.3.toml", include_bytes!("../../../packs/world-parchment/symbols/hill.3.toml")),
    ("symbols/hill.4.toml", include_bytes!("../../../packs/world-parchment/symbols/hill.4.toml")),
    ("symbols/hill.5.toml", include_bytes!("../../../packs/world-parchment/symbols/hill.5.toml")),
    ("symbols/hill.6.toml", include_bytes!("../../../packs/world-parchment/symbols/hill.6.toml")),
    ("symbols/keep.1.toml", include_bytes!("../../../packs/world-parchment/symbols/keep.1.toml")),
    ("symbols/keep.2.toml", include_bytes!("../../../packs/world-parchment/symbols/keep.2.toml")),
    ("symbols/keep.3.toml", include_bytes!("../../../packs/world-parchment/symbols/keep.3.toml")),
    ("symbols/keep.4.toml", include_bytes!("../../../packs/world-parchment/symbols/keep.4.toml")),
    ("symbols/land-bear.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-bear.1.toml")),
    ("symbols/land-bear.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-bear.2.toml")),
    ("symbols/land-bear.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-bear.3.toml")),
    ("symbols/land-bear.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-bear.4.toml")),
    ("symbols/land-camel.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-camel.1.toml")),
    ("symbols/land-camel.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-camel.2.toml")),
    ("symbols/land-camel.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-camel.3.toml")),
    ("symbols/land-camel.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-camel.4.toml")),
    ("symbols/land-elephant.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elephant.1.toml")),
    ("symbols/land-elephant.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elephant.2.toml")),
    ("symbols/land-elephant.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elephant.3.toml")),
    ("symbols/land-elephant.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elephant.4.toml")),
    ("symbols/land-elk.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elk.1.toml")),
    ("symbols/land-elk.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elk.2.toml")),
    ("symbols/land-elk.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elk.3.toml")),
    ("symbols/land-elk.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-elk.4.toml")),
    ("symbols/land-kangaroo.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-kangaroo.1.toml")),
    ("symbols/land-kangaroo.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-kangaroo.2.toml")),
    ("symbols/land-kangaroo.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-kangaroo.3.toml")),
    ("symbols/land-kangaroo.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-kangaroo.4.toml")),
    ("symbols/land-lion.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-lion.1.toml")),
    ("symbols/land-lion.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-lion.2.toml")),
    ("symbols/land-lion.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-lion.3.toml")),
    ("symbols/land-lion.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-lion.4.toml")),
    ("symbols/land-llama.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-llama.1.toml")),
    ("symbols/land-llama.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-llama.2.toml")),
    ("symbols/land-llama.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-llama.3.toml")),
    ("symbols/land-llama.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-llama.4.toml")),
    ("symbols/land-penguin.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-penguin.1.toml")),
    ("symbols/land-penguin.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-penguin.2.toml")),
    ("symbols/land-penguin.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-penguin.3.toml")),
    ("symbols/land-penguin.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-penguin.4.toml")),
    ("symbols/land-stag.1.toml", include_bytes!("../../../packs/world-parchment/symbols/land-stag.1.toml")),
    ("symbols/land-stag.2.toml", include_bytes!("../../../packs/world-parchment/symbols/land-stag.2.toml")),
    ("symbols/land-stag.3.toml", include_bytes!("../../../packs/world-parchment/symbols/land-stag.3.toml")),
    ("symbols/land-stag.4.toml", include_bytes!("../../../packs/world-parchment/symbols/land-stag.4.toml")),
    ("symbols/lighthouse.1.toml", include_bytes!("../../../packs/world-parchment/symbols/lighthouse.1.toml")),
    ("symbols/lighthouse.2.toml", include_bytes!("../../../packs/world-parchment/symbols/lighthouse.2.toml")),
    ("symbols/lighthouse.3.toml", include_bytes!("../../../packs/world-parchment/symbols/lighthouse.3.toml")),
    ("symbols/lighthouse.4.toml", include_bytes!("../../../packs/world-parchment/symbols/lighthouse.4.toml")),
    ("symbols/loose-hamlet.6.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-hamlet.6.toml")),
    ("symbols/loose-hamlet.7.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-hamlet.7.toml")),
    ("symbols/loose-hamlet.8.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-hamlet.8.toml")),
    ("symbols/loose-hamlet.9.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-hamlet.9.toml")),
    ("symbols/loose-town.1.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-town.1.toml")),
    ("symbols/loose-town.2.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-town.2.toml")),
    ("symbols/loose-town.3.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-town.3.toml")),
    ("symbols/loose-town.4.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-town.4.toml")),
    ("symbols/loose-village.1.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-village.1.toml")),
    ("symbols/loose-village.2.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-village.2.toml")),
    ("symbols/loose-village.3.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-village.3.toml")),
    ("symbols/loose-village.4.toml", include_bytes!("../../../packs/world-parchment/symbols/loose-village.4.toml")),
    ("symbols/low-mountain-fine.1.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-fine.1.toml")),
    ("symbols/low-mountain-fine.2.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-fine.2.toml")),
    ("symbols/low-mountain-fine.3.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-fine.3.toml")),
    ("symbols/low-mountain-fine.4.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-fine.4.toml")),
    ("symbols/low-mountain-fine.5.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-fine.5.toml")),
    ("symbols/low-mountain-fine.6.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-fine.6.toml")),
    ("symbols/low-mountain-hatched.1.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-hatched.1.toml")),
    ("symbols/low-mountain-hatched.2.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-hatched.2.toml")),
    ("symbols/low-mountain-hatched.3.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-hatched.3.toml")),
    ("symbols/low-mountain-hatched.4.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-hatched.4.toml")),
    ("symbols/low-mountain-hatched.5.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-hatched.5.toml")),
    ("symbols/low-mountain-hatched.6.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-hatched.6.toml")),
    ("symbols/low-mountain-more.1.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-more.1.toml")),
    ("symbols/low-mountain-more.2.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-more.2.toml")),
    ("symbols/low-mountain-more.3.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-more.3.toml")),
    ("symbols/low-mountain-more.4.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-more.4.toml")),
    ("symbols/low-mountain-more.5.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-more.5.toml")),
    ("symbols/low-mountain-more.6.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-more.6.toml")),
    ("symbols/low-mountain-short.1.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-short.1.toml")),
    ("symbols/low-mountain-short.2.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-short.2.toml")),
    ("symbols/low-mountain-short.3.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-short.3.toml")),
    ("symbols/low-mountain-short.4.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-short.4.toml")),
    ("symbols/low-mountain-short.6.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-short.6.toml")),
    ("symbols/low-mountain-short.8.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain-short.8.toml")),
    ("symbols/low-mountain.1.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain.1.toml")),
    ("symbols/low-mountain.2.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain.2.toml")),
    ("symbols/low-mountain.3.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain.3.toml")),
    ("symbols/low-mountain.4.toml", include_bytes!("../../../packs/world-parchment/symbols/low-mountain.4.toml")),
    ("symbols/marsh.1.toml", include_bytes!("../../../packs/world-parchment/symbols/marsh.1.toml")),
    ("symbols/marsh.2.toml", include_bytes!("../../../packs/world-parchment/symbols/marsh.2.toml")),
    ("symbols/marsh.3.toml", include_bytes!("../../../packs/world-parchment/symbols/marsh.3.toml")),
    ("symbols/marsh.4.toml", include_bytes!("../../../packs/world-parchment/symbols/marsh.4.toml")),
    ("symbols/marsh.5.toml", include_bytes!("../../../packs/world-parchment/symbols/marsh.5.toml")),
    ("symbols/marsh.6.toml", include_bytes!("../../../packs/world-parchment/symbols/marsh.6.toml")),
    ("symbols/mountain.1.toml", include_bytes!("../../../packs/world-parchment/symbols/mountain.1.toml")),
    ("symbols/mountain.2.toml", include_bytes!("../../../packs/world-parchment/symbols/mountain.2.toml")),
    ("symbols/mountain.3.toml", include_bytes!("../../../packs/world-parchment/symbols/mountain.3.toml")),
    ("symbols/mountain.4.toml", include_bytes!("../../../packs/world-parchment/symbols/mountain.4.toml")),
    ("symbols/mountain.5.toml", include_bytes!("../../../packs/world-parchment/symbols/mountain.5.toml")),
    ("symbols/mountain.6.toml", include_bytes!("../../../packs/world-parchment/symbols/mountain.6.toml")),
    ("symbols/open-broadleaf.1.toml", include_bytes!("../../../packs/world-parchment/symbols/open-broadleaf.1.toml")),
    ("symbols/open-broadleaf.2.toml", include_bytes!("../../../packs/world-parchment/symbols/open-broadleaf.2.toml")),
    ("symbols/open-broadleaf.3.toml", include_bytes!("../../../packs/world-parchment/symbols/open-broadleaf.3.toml")),
    ("symbols/open-broadleaf.4.toml", include_bytes!("../../../packs/world-parchment/symbols/open-broadleaf.4.toml")),
    ("symbols/pine.1.toml", include_bytes!("../../../packs/world-parchment/symbols/pine.1.toml")),
    ("symbols/pine.2.toml", include_bytes!("../../../packs/world-parchment/symbols/pine.2.toml")),
    ("symbols/pine.3.toml", include_bytes!("../../../packs/world-parchment/symbols/pine.3.toml")),
    ("symbols/pine.4.toml", include_bytes!("../../../packs/world-parchment/symbols/pine.4.toml")),
    ("symbols/plain.1.toml", include_bytes!("../../../packs/world-parchment/symbols/plain.1.toml")),
    ("symbols/plain.2.toml", include_bytes!("../../../packs/world-parchment/symbols/plain.2.toml")),
    ("symbols/plain.3.toml", include_bytes!("../../../packs/world-parchment/symbols/plain.3.toml")),
    ("symbols/plain.4.toml", include_bytes!("../../../packs/world-parchment/symbols/plain.4.toml")),
    ("symbols/plain.5.toml", include_bytes!("../../../packs/world-parchment/symbols/plain.5.toml")),
    ("symbols/plain.6.toml", include_bytes!("../../../packs/world-parchment/symbols/plain.6.toml")),
    ("symbols/port.1.toml", include_bytes!("../../../packs/world-parchment/symbols/port.1.toml")),
    ("symbols/port.2.toml", include_bytes!("../../../packs/world-parchment/symbols/port.2.toml")),
    ("symbols/port.3.toml", include_bytes!("../../../packs/world-parchment/symbols/port.3.toml")),
    ("symbols/port.4.toml", include_bytes!("../../../packs/world-parchment/symbols/port.4.toml")),
    ("symbols/pyramid.1.toml", include_bytes!("../../../packs/world-parchment/symbols/pyramid.1.toml")),
    ("symbols/pyramid.2.toml", include_bytes!("../../../packs/world-parchment/symbols/pyramid.2.toml")),
    ("symbols/pyramid.3.toml", include_bytes!("../../../packs/world-parchment/symbols/pyramid.3.toml")),
    ("symbols/pyramid.4.toml", include_bytes!("../../../packs/world-parchment/symbols/pyramid.4.toml")),
    ("symbols/range-left.1.toml", include_bytes!("../../../packs/world-parchment/symbols/range-left.1.toml")),
    ("symbols/range-left.2.toml", include_bytes!("../../../packs/world-parchment/symbols/range-left.2.toml")),
    ("symbols/range-left.3.toml", include_bytes!("../../../packs/world-parchment/symbols/range-left.3.toml")),
    ("symbols/range-left.4.toml", include_bytes!("../../../packs/world-parchment/symbols/range-left.4.toml")),
    ("symbols/range-left.5.toml", include_bytes!("../../../packs/world-parchment/symbols/range-left.5.toml")),
    ("symbols/range-left.6.toml", include_bytes!("../../../packs/world-parchment/symbols/range-left.6.toml")),
    ("symbols/range-middle.1.toml", include_bytes!("../../../packs/world-parchment/symbols/range-middle.1.toml")),
    ("symbols/range-middle.2.toml", include_bytes!("../../../packs/world-parchment/symbols/range-middle.2.toml")),
    ("symbols/range-middle.3.toml", include_bytes!("../../../packs/world-parchment/symbols/range-middle.3.toml")),
    ("symbols/range-middle.4.toml", include_bytes!("../../../packs/world-parchment/symbols/range-middle.4.toml")),
    ("symbols/range-middle.5.toml", include_bytes!("../../../packs/world-parchment/symbols/range-middle.5.toml")),
    ("symbols/range-middle.6.toml", include_bytes!("../../../packs/world-parchment/symbols/range-middle.6.toml")),
    ("symbols/range-right.1.toml", include_bytes!("../../../packs/world-parchment/symbols/range-right.1.toml")),
    ("symbols/range-right.2.toml", include_bytes!("../../../packs/world-parchment/symbols/range-right.2.toml")),
    ("symbols/range-right.3.toml", include_bytes!("../../../packs/world-parchment/symbols/range-right.3.toml")),
    ("symbols/range-right.4.toml", include_bytes!("../../../packs/world-parchment/symbols/range-right.4.toml")),
    ("symbols/range-right.5.toml", include_bytes!("../../../packs/world-parchment/symbols/range-right.5.toml")),
    ("symbols/range-right.6.toml", include_bytes!("../../../packs/world-parchment/symbols/range-right.6.toml")),
    ("symbols/ruin.1.toml", include_bytes!("../../../packs/world-parchment/symbols/ruin.1.toml")),
    ("symbols/ruin.2.toml", include_bytes!("../../../packs/world-parchment/symbols/ruin.2.toml")),
    ("symbols/ruin.3.toml", include_bytes!("../../../packs/world-parchment/symbols/ruin.3.toml")),
    ("symbols/ruin.4.toml", include_bytes!("../../../packs/world-parchment/symbols/ruin.4.toml")),
    ("symbols/sea-kraken.1.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-kraken.1.toml")),
    ("symbols/sea-kraken.2.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-kraken.2.toml")),
    ("symbols/sea-kraken.3.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-kraken.3.toml")),
    ("symbols/sea-kraken.4.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-kraken.4.toml")),
    ("symbols/sea-leviathan.1.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-leviathan.1.toml")),
    ("symbols/sea-leviathan.2.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-leviathan.2.toml")),
    ("symbols/sea-leviathan.3.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-leviathan.3.toml")),
    ("symbols/sea-leviathan.4.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-leviathan.4.toml")),
    ("symbols/sea-serpent.1.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-serpent.1.toml")),
    ("symbols/sea-serpent.2.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-serpent.2.toml")),
    ("symbols/sea-serpent.3.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-serpent.3.toml")),
    ("symbols/sea-serpent.4.toml", include_bytes!("../../../packs/world-parchment/symbols/sea-serpent.4.toml")),
    ("symbols/slender-conifer.1.toml", include_bytes!("../../../packs/world-parchment/symbols/slender-conifer.1.toml")),
    ("symbols/slender-conifer.2.toml", include_bytes!("../../../packs/world-parchment/symbols/slender-conifer.2.toml")),
    ("symbols/slender-conifer.3.toml", include_bytes!("../../../packs/world-parchment/symbols/slender-conifer.3.toml")),
    ("symbols/slender-conifer.4.toml", include_bytes!("../../../packs/world-parchment/symbols/slender-conifer.4.toml")),
    ("symbols/soft-hill.1.toml", include_bytes!("../../../packs/world-parchment/symbols/soft-hill.1.toml")),
    ("symbols/soft-hill.2.toml", include_bytes!("../../../packs/world-parchment/symbols/soft-hill.2.toml")),
    ("symbols/soft-hill.3.toml", include_bytes!("../../../packs/world-parchment/symbols/soft-hill.3.toml")),
    ("symbols/soft-hill.4.toml", include_bytes!("../../../packs/world-parchment/symbols/soft-hill.4.toml")),
    ("symbols/stone-ring.5.toml", include_bytes!("../../../packs/world-parchment/symbols/stone-ring.5.toml")),
    ("symbols/stone-ring.6.toml", include_bytes!("../../../packs/world-parchment/symbols/stone-ring.6.toml")),
    ("symbols/stone-ring.7.toml", include_bytes!("../../../packs/world-parchment/symbols/stone-ring.7.toml")),
    ("symbols/stone-ring.8.toml", include_bytes!("../../../packs/world-parchment/symbols/stone-ring.8.toml")),
    ("symbols/stones.1.toml", include_bytes!("../../../packs/world-parchment/symbols/stones.1.toml")),
    ("symbols/stones.2.toml", include_bytes!("../../../packs/world-parchment/symbols/stones.2.toml")),
    ("symbols/stones.3.toml", include_bytes!("../../../packs/world-parchment/symbols/stones.3.toml")),
    ("symbols/stones.4.toml", include_bytes!("../../../packs/world-parchment/symbols/stones.4.toml")),
    ("symbols/temple-columns.1.toml", include_bytes!("../../../packs/world-parchment/symbols/temple-columns.1.toml")),
    ("symbols/temple-columns.2.toml", include_bytes!("../../../packs/world-parchment/symbols/temple-columns.2.toml")),
    ("symbols/temple-columns.3.toml", include_bytes!("../../../packs/world-parchment/symbols/temple-columns.3.toml")),
    ("symbols/temple-columns.4.toml", include_bytes!("../../../packs/world-parchment/symbols/temple-columns.4.toml")),
    ("symbols/temple.1.toml", include_bytes!("../../../packs/world-parchment/symbols/temple.1.toml")),
    ("symbols/temple.2.toml", include_bytes!("../../../packs/world-parchment/symbols/temple.2.toml")),
    ("symbols/temple.3.toml", include_bytes!("../../../packs/world-parchment/symbols/temple.3.toml")),
    ("symbols/temple.4.toml", include_bytes!("../../../packs/world-parchment/symbols/temple.4.toml")),
    ("symbols/tents.5.toml", include_bytes!("../../../packs/world-parchment/symbols/tents.5.toml")),
    ("symbols/tents.6.toml", include_bytes!("../../../packs/world-parchment/symbols/tents.6.toml")),
    ("symbols/tents.7.toml", include_bytes!("../../../packs/world-parchment/symbols/tents.7.toml")),
    ("symbols/tents.8.toml", include_bytes!("../../../packs/world-parchment/symbols/tents.8.toml")),
    ("symbols/timber-bridge.1.toml", include_bytes!("../../../packs/world-parchment/symbols/timber-bridge.1.toml")),
    ("symbols/timber-bridge.2.toml", include_bytes!("../../../packs/world-parchment/symbols/timber-bridge.2.toml")),
    ("symbols/timber-bridge.3.toml", include_bytes!("../../../packs/world-parchment/symbols/timber-bridge.3.toml")),
    ("symbols/timber-bridge.4.toml", include_bytes!("../../../packs/world-parchment/symbols/timber-bridge.4.toml")),
    ("symbols/tower.1.toml", include_bytes!("../../../packs/world-parchment/symbols/tower.1.toml")),
    ("symbols/tower.2.toml", include_bytes!("../../../packs/world-parchment/symbols/tower.2.toml")),
    ("symbols/tower.3.toml", include_bytes!("../../../packs/world-parchment/symbols/tower.3.toml")),
    ("symbols/tower.4.toml", include_bytes!("../../../packs/world-parchment/symbols/tower.4.toml")),
    ("symbols/town.1.toml", include_bytes!("../../../packs/world-parchment/symbols/town.1.toml")),
    ("symbols/town.2.toml", include_bytes!("../../../packs/world-parchment/symbols/town.2.toml")),
    ("symbols/town.3.toml", include_bytes!("../../../packs/world-parchment/symbols/town.3.toml")),
    ("symbols/town.4.toml", include_bytes!("../../../packs/world-parchment/symbols/town.4.toml")),
    ("symbols/village.1.toml", include_bytes!("../../../packs/world-parchment/symbols/village.1.toml")),
    ("symbols/village.2.toml", include_bytes!("../../../packs/world-parchment/symbols/village.2.toml")),
    ("symbols/village.3.toml", include_bytes!("../../../packs/world-parchment/symbols/village.3.toml")),
    ("symbols/village.4.toml", include_bytes!("../../../packs/world-parchment/symbols/village.4.toml")),
    ("symbols/walled.1.toml", include_bytes!("../../../packs/world-parchment/symbols/walled.1.toml")),
    ("symbols/walled.2.toml", include_bytes!("../../../packs/world-parchment/symbols/walled.2.toml")),
    ("symbols/walled.3.toml", include_bytes!("../../../packs/world-parchment/symbols/walled.3.toml")),
    ("symbols/walled.4.toml", include_bytes!("../../../packs/world-parchment/symbols/walled.4.toml")),
    ("symbols/windmill.1.toml", include_bytes!("../../../packs/world-parchment/symbols/windmill.1.toml")),
    ("symbols/windmill.2.toml", include_bytes!("../../../packs/world-parchment/symbols/windmill.2.toml")),
    ("symbols/windmill.3.toml", include_bytes!("../../../packs/world-parchment/symbols/windmill.3.toml")),
    ("symbols/windmill.4.toml", include_bytes!("../../../packs/world-parchment/symbols/windmill.4.toml")),
    ("themes/parchment.toml", include_bytes!("../../../packs/world-parchment/themes/parchment.toml")),
];

/// Every file of `battle-stone-and-timber`, by its path in the pack.
const BATTLE_STONE_AND_TIMBER_FILES: &[(&str, &[u8])] = &[
    // sorted
    ("ledger.toml", include_bytes!("../../../packs/battle-stone-and-timber/ledger.toml")),
    ("looks/stone-and-timber.toml", include_bytes!("../../../packs/battle-stone-and-timber/looks/stone-and-timber.toml")),
    ("pack.toml", include_bytes!("../../../packs/battle-stone-and-timber/pack.toml")),
    ("palettes/stone-and-timber.toml", include_bytes!("../../../packs/battle-stone-and-timber/palettes/stone-and-timber.toml")),
    ("symbols/altar.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/altar.1.toml")),
    ("symbols/altar.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/altar.2.toml")),
    ("symbols/altar.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/altar.3.toml")),
    ("symbols/altar.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/altar.4.toml")),
    ("symbols/arch.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/arch.1.toml")),
    ("symbols/arch.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/arch.2.toml")),
    ("symbols/arch.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/arch.3.toml")),
    ("symbols/arch.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/arch.4.toml")),
    ("symbols/bare.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bare.1.toml")),
    ("symbols/bare.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bare.2.toml")),
    ("symbols/barrel.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/barrel.1.toml")),
    ("symbols/barrel.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/barrel.2.toml")),
    ("symbols/barrel.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/barrel.3.toml")),
    ("symbols/barrel.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/barrel.4.toml")),
    ("symbols/bed.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bed.1.toml")),
    ("symbols/bed.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bed.2.toml")),
    ("symbols/bed.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bed.3.toml")),
    ("symbols/bed.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bed.4.toml")),
    ("symbols/bench.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bench.1.toml")),
    ("symbols/bench.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bench.2.toml")),
    ("symbols/bench.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bench.3.toml")),
    ("symbols/bench.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bench.4.toml")),
    ("symbols/bookshelf.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bookshelf.1.toml")),
    ("symbols/bookshelf.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bookshelf.2.toml")),
    ("symbols/bookshelf.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bookshelf.3.toml")),
    ("symbols/bookshelf.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bookshelf.4.toml")),
    ("symbols/boulder.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/boulder.1.toml")),
    ("symbols/boulder.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/boulder.2.toml")),
    ("symbols/boulder.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/boulder.3.toml")),
    ("symbols/boulder.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/boulder.4.toml")),
    ("symbols/brazier.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/brazier.1.toml")),
    ("symbols/brazier.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/brazier.2.toml")),
    ("symbols/brazier.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/brazier.3.toml")),
    ("symbols/brazier.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/brazier.4.toml")),
    ("symbols/broadleaf.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/broadleaf.1.toml")),
    ("symbols/broadleaf.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/broadleaf.2.toml")),
    ("symbols/broadleaf.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/broadleaf.3.toml")),
    ("symbols/broadleaf.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/broadleaf.4.toml")),
    ("symbols/bush.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bush.1.toml")),
    ("symbols/bush.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bush.2.toml")),
    ("symbols/bush.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/bush.3.toml")),
    ("symbols/chair.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chair.1.toml")),
    ("symbols/chair.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chair.2.toml")),
    ("symbols/chair.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chair.3.toml")),
    ("symbols/chair.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chair.4.toml")),
    ("symbols/chest.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chest.1.toml")),
    ("symbols/chest.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chest.2.toml")),
    ("symbols/chest.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chest.3.toml")),
    ("symbols/chest.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/chest.4.toml")),
    ("symbols/conifer.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/conifer.1.toml")),
    ("symbols/conifer.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/conifer.2.toml")),
    ("symbols/conifer.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/conifer.3.toml")),
    ("symbols/counter.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/counter.1.toml")),
    ("symbols/counter.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/counter.2.toml")),
    ("symbols/counter.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/counter.3.toml")),
    ("symbols/counter.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/counter.4.toml")),
    ("symbols/crate.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/crate.1.toml")),
    ("symbols/crate.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/crate.2.toml")),
    ("symbols/crate.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/crate.3.toml")),
    ("symbols/crate.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/crate.4.toml")),
    ("symbols/door.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/door.1.toml")),
    ("symbols/door.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/door.2.toml")),
    ("symbols/door.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/door.3.toml")),
    ("symbols/door.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/door.4.toml")),
    ("symbols/double-door.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/double-door.1.toml")),
    ("symbols/double-door.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/double-door.2.toml")),
    ("symbols/double-door.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/double-door.3.toml")),
    ("symbols/double-door.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/double-door.4.toml")),
    ("symbols/fire.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/fire.1.toml")),
    ("symbols/fire.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/fire.2.toml")),
    ("symbols/fire.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/fire.3.toml")),
    ("symbols/fire.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/fire.4.toml")),
    ("symbols/ladder.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/ladder.1.toml")),
    ("symbols/ladder.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/ladder.2.toml")),
    ("symbols/ladder.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/ladder.3.toml")),
    ("symbols/ladder.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/ladder.4.toml")),
    ("symbols/pillar.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/pillar.1.toml")),
    ("symbols/pillar.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/pillar.2.toml")),
    ("symbols/pillar.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/pillar.3.toml")),
    ("symbols/pillar.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/pillar.4.toml")),
    ("symbols/portcullis.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/portcullis.1.toml")),
    ("symbols/portcullis.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/portcullis.2.toml")),
    ("symbols/portcullis.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/portcullis.3.toml")),
    ("symbols/portcullis.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/portcullis.4.toml")),
    ("symbols/rack.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rack.1.toml")),
    ("symbols/rack.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rack.2.toml")),
    ("symbols/rack.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rack.3.toml")),
    ("symbols/rack.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rack.4.toml")),
    ("symbols/reeds.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/reeds.1.toml")),
    ("symbols/reeds.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/reeds.2.toml")),
    ("symbols/reeds.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/reeds.3.toml")),
    ("symbols/rocks.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rocks.1.toml")),
    ("symbols/rocks.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rocks.2.toml")),
    ("symbols/rocks.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rocks.3.toml")),
    ("symbols/rubble.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rubble.1.toml")),
    ("symbols/rubble.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rubble.2.toml")),
    ("symbols/rubble.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rubble.3.toml")),
    ("symbols/rubble.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rubble.4.toml")),
    ("symbols/rug.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rug.1.toml")),
    ("symbols/rug.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rug.2.toml")),
    ("symbols/rug.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rug.3.toml")),
    ("symbols/rug.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/rug.4.toml")),
    ("symbols/sacks.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sacks.1.toml")),
    ("symbols/sacks.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sacks.2.toml")),
    ("symbols/sacks.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sacks.3.toml")),
    ("symbols/sacks.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sacks.4.toml")),
    ("symbols/sarcophagus.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sarcophagus.1.toml")),
    ("symbols/sarcophagus.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sarcophagus.2.toml")),
    ("symbols/sarcophagus.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sarcophagus.3.toml")),
    ("symbols/sarcophagus.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/sarcophagus.4.toml")),
    ("symbols/secret-door.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/secret-door.1.toml")),
    ("symbols/secret-door.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/secret-door.2.toml")),
    ("symbols/secret-door.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/secret-door.3.toml")),
    ("symbols/secret-door.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/secret-door.4.toml")),
    ("symbols/set-chair.11.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-chair.11.toml")),
    ("symbols/set-chair.12.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-chair.12.toml")),
    ("symbols/set-chair.13.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-chair.13.toml")),
    ("symbols/set-chair.14.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-chair.14.toml")),
    ("symbols/set-table-four.11.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-four.11.toml")),
    ("symbols/set-table-four.12.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-four.12.toml")),
    ("symbols/set-table-four.13.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-four.13.toml")),
    ("symbols/set-table-four.14.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-four.14.toml")),
    ("symbols/set-table-six.11.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-six.11.toml")),
    ("symbols/set-table-six.12.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-six.12.toml")),
    ("symbols/set-table-six.13.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-six.13.toml")),
    ("symbols/set-table-six.14.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/set-table-six.14.toml")),
    ("symbols/stairs.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/stairs.1.toml")),
    ("symbols/stairs.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/stairs.2.toml")),
    ("symbols/stairs.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/stairs.3.toml")),
    ("symbols/stairs.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/stairs.4.toml")),
    ("symbols/statue.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/statue.1.toml")),
    ("symbols/statue.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/statue.2.toml")),
    ("symbols/statue.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/statue.3.toml")),
    ("symbols/statue.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/statue.4.toml")),
    ("symbols/table.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/table.1.toml")),
    ("symbols/table.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/table.2.toml")),
    ("symbols/table.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/table.3.toml")),
    ("symbols/table.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/table.4.toml")),
    ("symbols/trapdoor.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/trapdoor.1.toml")),
    ("symbols/trapdoor.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/trapdoor.2.toml")),
    ("symbols/trapdoor.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/trapdoor.3.toml")),
    ("symbols/trapdoor.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/trapdoor.4.toml")),
    ("symbols/well.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/well.1.toml")),
    ("symbols/well.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/well.2.toml")),
    ("symbols/well.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/well.3.toml")),
    ("symbols/well.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/well.4.toml")),
    ("symbols/window.1.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/window.1.toml")),
    ("symbols/window.2.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/window.2.toml")),
    ("symbols/window.3.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/window.3.toml")),
    ("symbols/window.4.toml", include_bytes!("../../../packs/battle-stone-and-timber/symbols/window.4.toml")),
    ("themes/stone-and-timber.toml", include_bytes!("../../../packs/battle-stone-and-timber/themes/stone-and-timber.toml")),
];

/// Every file of `city-market-town`, by its path in the pack.
const CITY_MARKET_TOWN_FILES: &[(&str, &[u8])] = &[
    // sorted
    ("ledger.toml", include_bytes!("../../../packs/city-market-town/ledger.toml")),
    ("looks/market-town.toml", include_bytes!("../../../packs/city-market-town/looks/market-town.toml")),
    ("pack.toml", include_bytes!("../../../packs/city-market-town/pack.toml")),
    ("palettes/market-town.toml", include_bytes!("../../../packs/city-market-town/palettes/market-town.toml")),
    ("symbols/abbey.1.toml", include_bytes!("../../../packs/city-market-town/symbols/abbey.1.toml")),
    ("symbols/abbey.2.toml", include_bytes!("../../../packs/city-market-town/symbols/abbey.2.toml")),
    ("symbols/abbey.3.toml", include_bytes!("../../../packs/city-market-town/symbols/abbey.3.toml")),
    ("symbols/abbey.4.toml", include_bytes!("../../../packs/city-market-town/symbols/abbey.4.toml")),
    ("symbols/bridge.1.toml", include_bytes!("../../../packs/city-market-town/symbols/bridge.1.toml")),
    ("symbols/bridge.2.toml", include_bytes!("../../../packs/city-market-town/symbols/bridge.2.toml")),
    ("symbols/bridge.3.toml", include_bytes!("../../../packs/city-market-town/symbols/bridge.3.toml")),
    ("symbols/bridge.4.toml", include_bytes!("../../../packs/city-market-town/symbols/bridge.4.toml")),
    ("symbols/cathedral.1.toml", include_bytes!("../../../packs/city-market-town/symbols/cathedral.1.toml")),
    ("symbols/cathedral.2.toml", include_bytes!("../../../packs/city-market-town/symbols/cathedral.2.toml")),
    ("symbols/cathedral.3.toml", include_bytes!("../../../packs/city-market-town/symbols/cathedral.3.toml")),
    ("symbols/cathedral.4.toml", include_bytes!("../../../packs/city-market-town/symbols/cathedral.4.toml")),
    ("symbols/church.1.toml", include_bytes!("../../../packs/city-market-town/symbols/church.1.toml")),
    ("symbols/church.2.toml", include_bytes!("../../../packs/city-market-town/symbols/church.2.toml")),
    ("symbols/church.3.toml", include_bytes!("../../../packs/city-market-town/symbols/church.3.toml")),
    ("symbols/church.4.toml", include_bytes!("../../../packs/city-market-town/symbols/church.4.toml")),
    ("symbols/gate.1.toml", include_bytes!("../../../packs/city-market-town/symbols/gate.1.toml")),
    ("symbols/gate.2.toml", include_bytes!("../../../packs/city-market-town/symbols/gate.2.toml")),
    ("symbols/gate.3.toml", include_bytes!("../../../packs/city-market-town/symbols/gate.3.toml")),
    ("symbols/gate.4.toml", include_bytes!("../../../packs/city-market-town/symbols/gate.4.toml")),
    ("symbols/guildhall.1.toml", include_bytes!("../../../packs/city-market-town/symbols/guildhall.1.toml")),
    ("symbols/guildhall.2.toml", include_bytes!("../../../packs/city-market-town/symbols/guildhall.2.toml")),
    ("symbols/guildhall.3.toml", include_bytes!("../../../packs/city-market-town/symbols/guildhall.3.toml")),
    ("symbols/guildhall.4.toml", include_bytes!("../../../packs/city-market-town/symbols/guildhall.4.toml")),
    ("symbols/hall.1.toml", include_bytes!("../../../packs/city-market-town/symbols/hall.1.toml")),
    ("symbols/hall.2.toml", include_bytes!("../../../packs/city-market-town/symbols/hall.2.toml")),
    ("symbols/hall.3.toml", include_bytes!("../../../packs/city-market-town/symbols/hall.3.toml")),
    ("symbols/hall.4.toml", include_bytes!("../../../packs/city-market-town/symbols/hall.4.toml")),
    ("symbols/hedge.1.toml", include_bytes!("../../../packs/city-market-town/symbols/hedge.1.toml")),
    ("symbols/hedge.2.toml", include_bytes!("../../../packs/city-market-town/symbols/hedge.2.toml")),
    ("symbols/hedge.3.toml", include_bytes!("../../../packs/city-market-town/symbols/hedge.3.toml")),
    ("symbols/hedge.4.toml", include_bytes!("../../../packs/city-market-town/symbols/hedge.4.toml")),
    ("symbols/house-large.1.toml", include_bytes!("../../../packs/city-market-town/symbols/house-large.1.toml")),
    ("symbols/house-large.2.toml", include_bytes!("../../../packs/city-market-town/symbols/house-large.2.toml")),
    ("symbols/house-large.3.toml", include_bytes!("../../../packs/city-market-town/symbols/house-large.3.toml")),
    ("symbols/house-large.4.toml", include_bytes!("../../../packs/city-market-town/symbols/house-large.4.toml")),
    ("symbols/house-medium.1.toml", include_bytes!("../../../packs/city-market-town/symbols/house-medium.1.toml")),
    ("symbols/house-medium.2.toml", include_bytes!("../../../packs/city-market-town/symbols/house-medium.2.toml")),
    ("symbols/house-medium.3.toml", include_bytes!("../../../packs/city-market-town/symbols/house-medium.3.toml")),
    ("symbols/house-medium.4.toml", include_bytes!("../../../packs/city-market-town/symbols/house-medium.4.toml")),
    ("symbols/house-small.1.toml", include_bytes!("../../../packs/city-market-town/symbols/house-small.1.toml")),
    ("symbols/house-small.2.toml", include_bytes!("../../../packs/city-market-town/symbols/house-small.2.toml")),
    ("symbols/house-small.3.toml", include_bytes!("../../../packs/city-market-town/symbols/house-small.3.toml")),
    ("symbols/house-small.4.toml", include_bytes!("../../../packs/city-market-town/symbols/house-small.4.toml")),
    ("symbols/inn.1.toml", include_bytes!("../../../packs/city-market-town/symbols/inn.1.toml")),
    ("symbols/inn.2.toml", include_bytes!("../../../packs/city-market-town/symbols/inn.2.toml")),
    ("symbols/inn.3.toml", include_bytes!("../../../packs/city-market-town/symbols/inn.3.toml")),
    ("symbols/inn.4.toml", include_bytes!("../../../packs/city-market-town/symbols/inn.4.toml")),
    ("symbols/market-cross.1.toml", include_bytes!("../../../packs/city-market-town/symbols/market-cross.1.toml")),
    ("symbols/market-cross.2.toml", include_bytes!("../../../packs/city-market-town/symbols/market-cross.2.toml")),
    ("symbols/market-cross.3.toml", include_bytes!("../../../packs/city-market-town/symbols/market-cross.3.toml")),
    ("symbols/market-cross.4.toml", include_bytes!("../../../packs/city-market-town/symbols/market-cross.4.toml")),
    ("symbols/mill.1.toml", include_bytes!("../../../packs/city-market-town/symbols/mill.1.toml")),
    ("symbols/mill.2.toml", include_bytes!("../../../packs/city-market-town/symbols/mill.2.toml")),
    ("symbols/mill.3.toml", include_bytes!("../../../packs/city-market-town/symbols/mill.3.toml")),
    ("symbols/mill.4.toml", include_bytes!("../../../packs/city-market-town/symbols/mill.4.toml")),
    ("symbols/quay.1.toml", include_bytes!("../../../packs/city-market-town/symbols/quay.1.toml")),
    ("symbols/quay.2.toml", include_bytes!("../../../packs/city-market-town/symbols/quay.2.toml")),
    ("symbols/quay.3.toml", include_bytes!("../../../packs/city-market-town/symbols/quay.3.toml")),
    ("symbols/quay.4.toml", include_bytes!("../../../packs/city-market-town/symbols/quay.4.toml")),
    ("symbols/rotunda.1.toml", include_bytes!("../../../packs/city-market-town/symbols/rotunda.1.toml")),
    ("symbols/rotunda.2.toml", include_bytes!("../../../packs/city-market-town/symbols/rotunda.2.toml")),
    ("symbols/rotunda.3.toml", include_bytes!("../../../packs/city-market-town/symbols/rotunda.3.toml")),
    ("symbols/rotunda.4.toml", include_bytes!("../../../packs/city-market-town/symbols/rotunda.4.toml")),
    ("symbols/row.1.toml", include_bytes!("../../../packs/city-market-town/symbols/row.1.toml")),
    ("symbols/row.2.toml", include_bytes!("../../../packs/city-market-town/symbols/row.2.toml")),
    ("symbols/row.3.toml", include_bytes!("../../../packs/city-market-town/symbols/row.3.toml")),
    ("symbols/row.4.toml", include_bytes!("../../../packs/city-market-town/symbols/row.4.toml")),
    ("symbols/tower.1.toml", include_bytes!("../../../packs/city-market-town/symbols/tower.1.toml")),
    ("symbols/tower.2.toml", include_bytes!("../../../packs/city-market-town/symbols/tower.2.toml")),
    ("symbols/tower.3.toml", include_bytes!("../../../packs/city-market-town/symbols/tower.3.toml")),
    ("symbols/tower.4.toml", include_bytes!("../../../packs/city-market-town/symbols/tower.4.toml")),
    ("symbols/tree.1.toml", include_bytes!("../../../packs/city-market-town/symbols/tree.1.toml")),
    ("symbols/tree.2.toml", include_bytes!("../../../packs/city-market-town/symbols/tree.2.toml")),
    ("symbols/tree.3.toml", include_bytes!("../../../packs/city-market-town/symbols/tree.3.toml")),
    ("symbols/tree.4.toml", include_bytes!("../../../packs/city-market-town/symbols/tree.4.toml")),
    ("symbols/wall-corner.1.toml", include_bytes!("../../../packs/city-market-town/symbols/wall-corner.1.toml")),
    ("symbols/wall-corner.2.toml", include_bytes!("../../../packs/city-market-town/symbols/wall-corner.2.toml")),
    ("symbols/wall-corner.3.toml", include_bytes!("../../../packs/city-market-town/symbols/wall-corner.3.toml")),
    ("symbols/wall-corner.4.toml", include_bytes!("../../../packs/city-market-town/symbols/wall-corner.4.toml")),
    ("symbols/wall.1.toml", include_bytes!("../../../packs/city-market-town/symbols/wall.1.toml")),
    ("symbols/wall.2.toml", include_bytes!("../../../packs/city-market-town/symbols/wall.2.toml")),
    ("symbols/wall.3.toml", include_bytes!("../../../packs/city-market-town/symbols/wall.3.toml")),
    ("symbols/wall.4.toml", include_bytes!("../../../packs/city-market-town/symbols/wall.4.toml")),
    ("themes/market-town.toml", include_bytes!("../../../packs/city-market-town/themes/market-town.toml")),
];

/// Every file of World Pencil, by its path in the pack, as [`DEV_WORLD_FILES`].
const WORLD_PENCIL_FILES: &[(&str, &[u8])] = &[
    // sorted
    ("ledger.toml", include_bytes!("../../../packs/world-pencil/ledger.toml")),
    ("looks/graphite.toml", include_bytes!("../../../packs/world-pencil/looks/graphite.toml")),
    ("looks/ink.toml", include_bytes!("../../../packs/world-pencil/looks/ink.toml")),
    ("pack.toml", include_bytes!("../../../packs/world-pencil/pack.toml")),
    ("palettes/pencil-graphite.toml", include_bytes!("../../../packs/world-pencil/palettes/pencil-graphite.toml")),
    ("palettes/pencil-ink.toml", include_bytes!("../../../packs/world-pencil/palettes/pencil-ink.toml")),
    ("symbols/arches.1.toml", include_bytes!("../../../packs/world-pencil/symbols/arches.1.toml")),
    ("symbols/arches.2.toml", include_bytes!("../../../packs/world-pencil/symbols/arches.2.toml")),
    ("symbols/arches.3.toml", include_bytes!("../../../packs/world-pencil/symbols/arches.3.toml")),
    ("symbols/arches.4.toml", include_bytes!("../../../packs/world-pencil/symbols/arches.4.toml")),
    ("symbols/arrow.1.toml", include_bytes!("../../../packs/world-pencil/symbols/arrow.1.toml")),
    ("symbols/arrow.2.toml", include_bytes!("../../../packs/world-pencil/symbols/arrow.2.toml")),
    ("symbols/arrow.3.toml", include_bytes!("../../../packs/world-pencil/symbols/arrow.3.toml")),
    ("symbols/arrow.4.toml", include_bytes!("../../../packs/world-pencil/symbols/arrow.4.toml")),
    ("symbols/bare-tree.1.toml", include_bytes!("../../../packs/world-pencil/symbols/bare-tree.1.toml")),
    ("symbols/bare-tree.2.toml", include_bytes!("../../../packs/world-pencil/symbols/bare-tree.2.toml")),
    ("symbols/bare-tree.3.toml", include_bytes!("../../../packs/world-pencil/symbols/bare-tree.3.toml")),
    ("symbols/bare-tree.4.toml", include_bytes!("../../../packs/world-pencil/symbols/bare-tree.4.toml")),
    ("symbols/bold-hill.10.toml", include_bytes!("../../../packs/world-pencil/symbols/bold-hill.10.toml")),
    ("symbols/bold-hill.11.toml", include_bytes!("../../../packs/world-pencil/symbols/bold-hill.11.toml")),
    ("symbols/bold-hill.12.toml", include_bytes!("../../../packs/world-pencil/symbols/bold-hill.12.toml")),
    ("symbols/bold-hill.9.toml", include_bytes!("../../../packs/world-pencil/symbols/bold-hill.9.toml")),
    ("symbols/boulder.5.toml", include_bytes!("../../../packs/world-pencil/symbols/boulder.5.toml")),
    ("symbols/boulder.6.toml", include_bytes!("../../../packs/world-pencil/symbols/boulder.6.toml")),
    ("symbols/boulder.7.toml", include_bytes!("../../../packs/world-pencil/symbols/boulder.7.toml")),
    ("symbols/boulder.8.toml", include_bytes!("../../../packs/world-pencil/symbols/boulder.8.toml")),
    ("symbols/bridge.1.toml", include_bytes!("../../../packs/world-pencil/symbols/bridge.1.toml")),
    ("symbols/bridge.2.toml", include_bytes!("../../../packs/world-pencil/symbols/bridge.2.toml")),
    ("symbols/bridge.3.toml", include_bytes!("../../../packs/world-pencil/symbols/bridge.3.toml")),
    ("symbols/bridge.4.toml", include_bytes!("../../../packs/world-pencil/symbols/bridge.4.toml")),
    ("symbols/broadleaf.1.toml", include_bytes!("../../../packs/world-pencil/symbols/broadleaf.1.toml")),
    ("symbols/broadleaf.2.toml", include_bytes!("../../../packs/world-pencil/symbols/broadleaf.2.toml")),
    ("symbols/broadleaf.3.toml", include_bytes!("../../../packs/world-pencil/symbols/broadleaf.3.toml")),
    ("symbols/broadleaf.4.toml", include_bytes!("../../../packs/world-pencil/symbols/broadleaf.4.toml")),
    ("symbols/castle.1.toml", include_bytes!("../../../packs/world-pencil/symbols/castle.1.toml")),
    ("symbols/castle.2.toml", include_bytes!("../../../packs/world-pencil/symbols/castle.2.toml")),
    ("symbols/castle.3.toml", include_bytes!("../../../packs/world-pencil/symbols/castle.3.toml")),
    ("symbols/castle.4.toml", include_bytes!("../../../packs/world-pencil/symbols/castle.4.toml")),
    ("symbols/cave.1.toml", include_bytes!("../../../packs/world-pencil/symbols/cave.1.toml")),
    ("symbols/cave.2.toml", include_bytes!("../../../packs/world-pencil/symbols/cave.2.toml")),
    ("symbols/cave.3.toml", include_bytes!("../../../packs/world-pencil/symbols/cave.3.toml")),
    ("symbols/cave.4.toml", include_bytes!("../../../packs/world-pencil/symbols/cave.4.toml")),
    ("symbols/city.1.toml", include_bytes!("../../../packs/world-pencil/symbols/city.1.toml")),
    ("symbols/city.2.toml", include_bytes!("../../../packs/world-pencil/symbols/city.2.toml")),
    ("symbols/city.3.toml", include_bytes!("../../../packs/world-pencil/symbols/city.3.toml")),
    ("symbols/city.4.toml", include_bytes!("../../../packs/world-pencil/symbols/city.4.toml")),
    ("symbols/close-town.1.toml", include_bytes!("../../../packs/world-pencil/symbols/close-town.1.toml")),
    ("symbols/close-town.2.toml", include_bytes!("../../../packs/world-pencil/symbols/close-town.2.toml")),
    ("symbols/close-town.3.toml", include_bytes!("../../../packs/world-pencil/symbols/close-town.3.toml")),
    ("symbols/close-town.4.toml", include_bytes!("../../../packs/world-pencil/symbols/close-town.4.toml")),
    ("symbols/close-village.1.toml", include_bytes!("../../../packs/world-pencil/symbols/close-village.1.toml")),
    ("symbols/close-village.2.toml", include_bytes!("../../../packs/world-pencil/symbols/close-village.2.toml")),
    ("symbols/close-village.3.toml", include_bytes!("../../../packs/world-pencil/symbols/close-village.3.toml")),
    ("symbols/close-village.4.toml", include_bytes!("../../../packs/world-pencil/symbols/close-village.4.toml")),
    ("symbols/clustered-hamlet.1.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-hamlet.1.toml")),
    ("symbols/clustered-hamlet.2.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-hamlet.2.toml")),
    ("symbols/clustered-hamlet.3.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-hamlet.3.toml")),
    ("symbols/clustered-hamlet.4.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-hamlet.4.toml")),
    ("symbols/clustered-town.1.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-town.1.toml")),
    ("symbols/clustered-town.2.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-town.2.toml")),
    ("symbols/clustered-town.3.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-town.3.toml")),
    ("symbols/clustered-town.4.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-town.4.toml")),
    ("symbols/clustered-village.1.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-village.1.toml")),
    ("symbols/clustered-village.2.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-village.2.toml")),
    ("symbols/clustered-village.3.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-village.3.toml")),
    ("symbols/clustered-village.4.toml", include_bytes!("../../../packs/world-pencil/symbols/clustered-village.4.toml")),
    ("symbols/compass-lettered.1.toml", include_bytes!("../../../packs/world-pencil/symbols/compass-lettered.1.toml")),
    ("symbols/compass-lettered.2.toml", include_bytes!("../../../packs/world-pencil/symbols/compass-lettered.2.toml")),
    ("symbols/compass-lettered.3.toml", include_bytes!("../../../packs/world-pencil/symbols/compass-lettered.3.toml")),
    ("symbols/compass-lettered.4.toml", include_bytes!("../../../packs/world-pencil/symbols/compass-lettered.4.toml")),
    ("symbols/compass-star.1.toml", include_bytes!("../../../packs/world-pencil/symbols/compass-star.1.toml")),
    ("symbols/compass-star.2.toml", include_bytes!("../../../packs/world-pencil/symbols/compass-star.2.toml")),
    ("symbols/compass.1.toml", include_bytes!("../../../packs/world-pencil/symbols/compass.1.toml")),
    ("symbols/compass.2.toml", include_bytes!("../../../packs/world-pencil/symbols/compass.2.toml")),
    ("symbols/compass.3.toml", include_bytes!("../../../packs/world-pencil/symbols/compass.3.toml")),
    ("symbols/compass.4.toml", include_bytes!("../../../packs/world-pencil/symbols/compass.4.toml")),
    ("symbols/conifer.1.toml", include_bytes!("../../../packs/world-pencil/symbols/conifer.1.toml")),
    ("symbols/conifer.2.toml", include_bytes!("../../../packs/world-pencil/symbols/conifer.2.toml")),
    ("symbols/conifer.3.toml", include_bytes!("../../../packs/world-pencil/symbols/conifer.3.toml")),
    ("symbols/conifer.4.toml", include_bytes!("../../../packs/world-pencil/symbols/conifer.4.toml")),
    ("symbols/corner-stepped-double.3.toml", include_bytes!("../../../packs/world-pencil/symbols/corner-stepped-double.3.toml")),
    ("symbols/corner-stepped-double.4.toml", include_bytes!("../../../packs/world-pencil/symbols/corner-stepped-double.4.toml")),
    ("symbols/corner-stepped.1.toml", include_bytes!("../../../packs/world-pencil/symbols/corner-stepped.1.toml")),
    ("symbols/corner-stepped.2.toml", include_bytes!("../../../packs/world-pencil/symbols/corner-stepped.2.toml")),
    ("symbols/corner.1.toml", include_bytes!("../../../packs/world-pencil/symbols/corner.1.toml")),
    ("symbols/corner.2.toml", include_bytes!("../../../packs/world-pencil/symbols/corner.2.toml")),
    ("symbols/corner.3.toml", include_bytes!("../../../packs/world-pencil/symbols/corner.3.toml")),
    ("symbols/corner.4.toml", include_bytes!("../../../packs/world-pencil/symbols/corner.4.toml")),
    ("symbols/creature-centaur.1.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-centaur.1.toml")),
    ("symbols/creature-centaur.2.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-centaur.2.toml")),
    ("symbols/creature-centaur.3.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-centaur.3.toml")),
    ("symbols/creature-centaur.4.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-centaur.4.toml")),
    ("symbols/creature-cyclops.1.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-cyclops.1.toml")),
    ("symbols/creature-cyclops.2.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-cyclops.2.toml")),
    ("symbols/creature-cyclops.3.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-cyclops.3.toml")),
    ("symbols/creature-cyclops.4.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-cyclops.4.toml")),
    ("symbols/creature-dragon.1.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-dragon.1.toml")),
    ("symbols/creature-dragon.2.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-dragon.2.toml")),
    ("symbols/creature-dragon.3.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-dragon.3.toml")),
    ("symbols/creature-dragon.4.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-dragon.4.toml")),
    ("symbols/creature-golem.1.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-golem.1.toml")),
    ("symbols/creature-golem.2.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-golem.2.toml")),
    ("symbols/creature-golem.3.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-golem.3.toml")),
    ("symbols/creature-golem.4.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-golem.4.toml")),
    ("symbols/creature-mimic.1.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-mimic.1.toml")),
    ("symbols/creature-mimic.2.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-mimic.2.toml")),
    ("symbols/creature-mimic.3.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-mimic.3.toml")),
    ("symbols/creature-mimic.4.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-mimic.4.toml")),
    ("symbols/creature-warg.1.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-warg.1.toml")),
    ("symbols/creature-warg.2.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-warg.2.toml")),
    ("symbols/creature-warg.3.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-warg.3.toml")),
    ("symbols/creature-warg.4.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-warg.4.toml")),
    ("symbols/creature-watcher.1.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-watcher.1.toml")),
    ("symbols/creature-watcher.2.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-watcher.2.toml")),
    ("symbols/creature-watcher.3.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-watcher.3.toml")),
    ("symbols/creature-watcher.4.toml", include_bytes!("../../../packs/world-pencil/symbols/creature-watcher.4.toml")),
    ("symbols/dam.1.toml", include_bytes!("../../../packs/world-pencil/symbols/dam.1.toml")),
    ("symbols/dam.2.toml", include_bytes!("../../../packs/world-pencil/symbols/dam.2.toml")),
    ("symbols/dam.3.toml", include_bytes!("../../../packs/world-pencil/symbols/dam.3.toml")),
    ("symbols/dam.4.toml", include_bytes!("../../../packs/world-pencil/symbols/dam.4.toml")),
    ("symbols/dry-tree.1.toml", include_bytes!("../../../packs/world-pencil/symbols/dry-tree.1.toml")),
    ("symbols/dry-tree.2.toml", include_bytes!("../../../packs/world-pencil/symbols/dry-tree.2.toml")),
    ("symbols/dry-tree.3.toml", include_bytes!("../../../packs/world-pencil/symbols/dry-tree.3.toml")),
    ("symbols/dry-tree.4.toml", include_bytes!("../../../packs/world-pencil/symbols/dry-tree.4.toml")),
    ("symbols/field.5.toml", include_bytes!("../../../packs/world-pencil/symbols/field.5.toml")),
    ("symbols/field.6.toml", include_bytes!("../../../packs/world-pencil/symbols/field.6.toml")),
    ("symbols/field.7.toml", include_bytes!("../../../packs/world-pencil/symbols/field.7.toml")),
    ("symbols/field.8.toml", include_bytes!("../../../packs/world-pencil/symbols/field.8.toml")),
    ("symbols/hamlet.1.toml", include_bytes!("../../../packs/world-pencil/symbols/hamlet.1.toml")),
    ("symbols/hamlet.2.toml", include_bytes!("../../../packs/world-pencil/symbols/hamlet.2.toml")),
    ("symbols/hamlet.3.toml", include_bytes!("../../../packs/world-pencil/symbols/hamlet.3.toml")),
    ("symbols/hamlet.4.toml", include_bytes!("../../../packs/world-pencil/symbols/hamlet.4.toml")),
    ("symbols/hill.1.toml", include_bytes!("../../../packs/world-pencil/symbols/hill.1.toml")),
    ("symbols/hill.2.toml", include_bytes!("../../../packs/world-pencil/symbols/hill.2.toml")),
    ("symbols/hill.3.toml", include_bytes!("../../../packs/world-pencil/symbols/hill.3.toml")),
    ("symbols/hill.4.toml", include_bytes!("../../../packs/world-pencil/symbols/hill.4.toml")),
    ("symbols/keep.1.toml", include_bytes!("../../../packs/world-pencil/symbols/keep.1.toml")),
    ("symbols/keep.2.toml", include_bytes!("../../../packs/world-pencil/symbols/keep.2.toml")),
    ("symbols/keep.3.toml", include_bytes!("../../../packs/world-pencil/symbols/keep.3.toml")),
    ("symbols/keep.4.toml", include_bytes!("../../../packs/world-pencil/symbols/keep.4.toml")),
    ("symbols/land-bear.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-bear.1.toml")),
    ("symbols/land-bear.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-bear.2.toml")),
    ("symbols/land-bear.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-bear.3.toml")),
    ("symbols/land-bear.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-bear.4.toml")),
    ("symbols/land-camel.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-camel.1.toml")),
    ("symbols/land-camel.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-camel.2.toml")),
    ("symbols/land-camel.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-camel.3.toml")),
    ("symbols/land-camel.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-camel.4.toml")),
    ("symbols/land-elephant.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elephant.1.toml")),
    ("symbols/land-elephant.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elephant.2.toml")),
    ("symbols/land-elephant.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elephant.3.toml")),
    ("symbols/land-elephant.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elephant.4.toml")),
    ("symbols/land-elk.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elk.1.toml")),
    ("symbols/land-elk.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elk.2.toml")),
    ("symbols/land-elk.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elk.3.toml")),
    ("symbols/land-elk.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-elk.4.toml")),
    ("symbols/land-kangaroo.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-kangaroo.1.toml")),
    ("symbols/land-kangaroo.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-kangaroo.2.toml")),
    ("symbols/land-kangaroo.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-kangaroo.3.toml")),
    ("symbols/land-kangaroo.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-kangaroo.4.toml")),
    ("symbols/land-lion.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-lion.1.toml")),
    ("symbols/land-lion.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-lion.2.toml")),
    ("symbols/land-lion.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-lion.3.toml")),
    ("symbols/land-lion.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-lion.4.toml")),
    ("symbols/land-llama.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-llama.1.toml")),
    ("symbols/land-llama.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-llama.2.toml")),
    ("symbols/land-llama.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-llama.3.toml")),
    ("symbols/land-llama.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-llama.4.toml")),
    ("symbols/land-penguin.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-penguin.1.toml")),
    ("symbols/land-penguin.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-penguin.2.toml")),
    ("symbols/land-penguin.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-penguin.3.toml")),
    ("symbols/land-penguin.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-penguin.4.toml")),
    ("symbols/land-stag.1.toml", include_bytes!("../../../packs/world-pencil/symbols/land-stag.1.toml")),
    ("symbols/land-stag.2.toml", include_bytes!("../../../packs/world-pencil/symbols/land-stag.2.toml")),
    ("symbols/land-stag.3.toml", include_bytes!("../../../packs/world-pencil/symbols/land-stag.3.toml")),
    ("symbols/land-stag.4.toml", include_bytes!("../../../packs/world-pencil/symbols/land-stag.4.toml")),
    ("symbols/lighthouse.1.toml", include_bytes!("../../../packs/world-pencil/symbols/lighthouse.1.toml")),
    ("symbols/lighthouse.2.toml", include_bytes!("../../../packs/world-pencil/symbols/lighthouse.2.toml")),
    ("symbols/lighthouse.3.toml", include_bytes!("../../../packs/world-pencil/symbols/lighthouse.3.toml")),
    ("symbols/lighthouse.4.toml", include_bytes!("../../../packs/world-pencil/symbols/lighthouse.4.toml")),
    ("symbols/loose-hamlet.10.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-hamlet.10.toml")),
    ("symbols/loose-hamlet.7.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-hamlet.7.toml")),
    ("symbols/loose-hamlet.8.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-hamlet.8.toml")),
    ("symbols/loose-hamlet.9.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-hamlet.9.toml")),
    ("symbols/loose-town.1.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-town.1.toml")),
    ("symbols/loose-town.2.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-town.2.toml")),
    ("symbols/loose-town.3.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-town.3.toml")),
    ("symbols/loose-town.4.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-town.4.toml")),
    ("symbols/loose-village.4.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-village.4.toml")),
    ("symbols/loose-village.5.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-village.5.toml")),
    ("symbols/loose-village.6.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-village.6.toml")),
    ("symbols/loose-village.7.toml", include_bytes!("../../../packs/world-pencil/symbols/loose-village.7.toml")),
    ("symbols/low-mountain-fine.1.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-fine.1.toml")),
    ("symbols/low-mountain-fine.2.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-fine.2.toml")),
    ("symbols/low-mountain-fine.3.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-fine.3.toml")),
    ("symbols/low-mountain-fine.4.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-fine.4.toml")),
    ("symbols/low-mountain-fine.5.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-fine.5.toml")),
    ("symbols/low-mountain-fine.6.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-fine.6.toml")),
    ("symbols/low-mountain-hatched.1.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-hatched.1.toml")),
    ("symbols/low-mountain-hatched.2.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-hatched.2.toml")),
    ("symbols/low-mountain-hatched.3.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-hatched.3.toml")),
    ("symbols/low-mountain-hatched.4.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-hatched.4.toml")),
    ("symbols/low-mountain-hatched.5.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-hatched.5.toml")),
    ("symbols/low-mountain-hatched.6.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-hatched.6.toml")),
    ("symbols/low-mountain-more.1.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-more.1.toml")),
    ("symbols/low-mountain-more.2.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-more.2.toml")),
    ("symbols/low-mountain-more.3.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-more.3.toml")),
    ("symbols/low-mountain-more.4.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-more.4.toml")),
    ("symbols/low-mountain-more.5.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-more.5.toml")),
    ("symbols/low-mountain-more.6.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-more.6.toml")),
    ("symbols/low-mountain-short.1.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-short.1.toml")),
    ("symbols/low-mountain-short.2.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-short.2.toml")),
    ("symbols/low-mountain-short.3.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-short.3.toml")),
    ("symbols/low-mountain-short.4.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-short.4.toml")),
    ("symbols/low-mountain-short.6.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-short.6.toml")),
    ("symbols/low-mountain-short.8.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain-short.8.toml")),
    ("symbols/low-mountain.1.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain.1.toml")),
    ("symbols/low-mountain.2.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain.2.toml")),
    ("symbols/low-mountain.3.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain.3.toml")),
    ("symbols/low-mountain.4.toml", include_bytes!("../../../packs/world-pencil/symbols/low-mountain.4.toml")),
    ("symbols/marsh.1.toml", include_bytes!("../../../packs/world-pencil/symbols/marsh.1.toml")),
    ("symbols/marsh.2.toml", include_bytes!("../../../packs/world-pencil/symbols/marsh.2.toml")),
    ("symbols/marsh.3.toml", include_bytes!("../../../packs/world-pencil/symbols/marsh.3.toml")),
    ("symbols/marsh.4.toml", include_bytes!("../../../packs/world-pencil/symbols/marsh.4.toml")),
    ("symbols/marsh.5.toml", include_bytes!("../../../packs/world-pencil/symbols/marsh.5.toml")),
    ("symbols/marsh.6.toml", include_bytes!("../../../packs/world-pencil/symbols/marsh.6.toml")),
    ("symbols/mountain.1.toml", include_bytes!("../../../packs/world-pencil/symbols/mountain.1.toml")),
    ("symbols/mountain.2.toml", include_bytes!("../../../packs/world-pencil/symbols/mountain.2.toml")),
    ("symbols/mountain.3.toml", include_bytes!("../../../packs/world-pencil/symbols/mountain.3.toml")),
    ("symbols/mountain.4.toml", include_bytes!("../../../packs/world-pencil/symbols/mountain.4.toml")),
    ("symbols/open-broadleaf.1.toml", include_bytes!("../../../packs/world-pencil/symbols/open-broadleaf.1.toml")),
    ("symbols/open-broadleaf.2.toml", include_bytes!("../../../packs/world-pencil/symbols/open-broadleaf.2.toml")),
    ("symbols/open-broadleaf.3.toml", include_bytes!("../../../packs/world-pencil/symbols/open-broadleaf.3.toml")),
    ("symbols/open-broadleaf.4.toml", include_bytes!("../../../packs/world-pencil/symbols/open-broadleaf.4.toml")),
    ("symbols/pine.1.toml", include_bytes!("../../../packs/world-pencil/symbols/pine.1.toml")),
    ("symbols/pine.2.toml", include_bytes!("../../../packs/world-pencil/symbols/pine.2.toml")),
    ("symbols/pine.3.toml", include_bytes!("../../../packs/world-pencil/symbols/pine.3.toml")),
    ("symbols/pine.4.toml", include_bytes!("../../../packs/world-pencil/symbols/pine.4.toml")),
    ("symbols/plain.1.toml", include_bytes!("../../../packs/world-pencil/symbols/plain.1.toml")),
    ("symbols/plain.2.toml", include_bytes!("../../../packs/world-pencil/symbols/plain.2.toml")),
    ("symbols/plain.3.toml", include_bytes!("../../../packs/world-pencil/symbols/plain.3.toml")),
    ("symbols/plain.4.toml", include_bytes!("../../../packs/world-pencil/symbols/plain.4.toml")),
    ("symbols/plain.5.toml", include_bytes!("../../../packs/world-pencil/symbols/plain.5.toml")),
    ("symbols/plain.6.toml", include_bytes!("../../../packs/world-pencil/symbols/plain.6.toml")),
    ("symbols/port.1.toml", include_bytes!("../../../packs/world-pencil/symbols/port.1.toml")),
    ("symbols/port.2.toml", include_bytes!("../../../packs/world-pencil/symbols/port.2.toml")),
    ("symbols/port.3.toml", include_bytes!("../../../packs/world-pencil/symbols/port.3.toml")),
    ("symbols/port.4.toml", include_bytes!("../../../packs/world-pencil/symbols/port.4.toml")),
    ("symbols/pyramid.1.toml", include_bytes!("../../../packs/world-pencil/symbols/pyramid.1.toml")),
    ("symbols/pyramid.2.toml", include_bytes!("../../../packs/world-pencil/symbols/pyramid.2.toml")),
    ("symbols/pyramid.3.toml", include_bytes!("../../../packs/world-pencil/symbols/pyramid.3.toml")),
    ("symbols/pyramid.4.toml", include_bytes!("../../../packs/world-pencil/symbols/pyramid.4.toml")),
    ("symbols/range-left.1.toml", include_bytes!("../../../packs/world-pencil/symbols/range-left.1.toml")),
    ("symbols/range-left.2.toml", include_bytes!("../../../packs/world-pencil/symbols/range-left.2.toml")),
    ("symbols/range-left.3.toml", include_bytes!("../../../packs/world-pencil/symbols/range-left.3.toml")),
    ("symbols/range-left.4.toml", include_bytes!("../../../packs/world-pencil/symbols/range-left.4.toml")),
    ("symbols/range-middle.1.toml", include_bytes!("../../../packs/world-pencil/symbols/range-middle.1.toml")),
    ("symbols/range-middle.2.toml", include_bytes!("../../../packs/world-pencil/symbols/range-middle.2.toml")),
    ("symbols/range-middle.3.toml", include_bytes!("../../../packs/world-pencil/symbols/range-middle.3.toml")),
    ("symbols/range-middle.4.toml", include_bytes!("../../../packs/world-pencil/symbols/range-middle.4.toml")),
    ("symbols/range-right.1.toml", include_bytes!("../../../packs/world-pencil/symbols/range-right.1.toml")),
    ("symbols/range-right.2.toml", include_bytes!("../../../packs/world-pencil/symbols/range-right.2.toml")),
    ("symbols/range-right.3.toml", include_bytes!("../../../packs/world-pencil/symbols/range-right.3.toml")),
    ("symbols/range-right.4.toml", include_bytes!("../../../packs/world-pencil/symbols/range-right.4.toml")),
    ("symbols/ruin.1.toml", include_bytes!("../../../packs/world-pencil/symbols/ruin.1.toml")),
    ("symbols/ruin.2.toml", include_bytes!("../../../packs/world-pencil/symbols/ruin.2.toml")),
    ("symbols/ruin.3.toml", include_bytes!("../../../packs/world-pencil/symbols/ruin.3.toml")),
    ("symbols/ruin.4.toml", include_bytes!("../../../packs/world-pencil/symbols/ruin.4.toml")),
    ("symbols/sea-kraken.1.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-kraken.1.toml")),
    ("symbols/sea-kraken.2.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-kraken.2.toml")),
    ("symbols/sea-kraken.3.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-kraken.3.toml")),
    ("symbols/sea-kraken.4.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-kraken.4.toml")),
    ("symbols/sea-leviathan.1.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-leviathan.1.toml")),
    ("symbols/sea-leviathan.2.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-leviathan.2.toml")),
    ("symbols/sea-leviathan.3.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-leviathan.3.toml")),
    ("symbols/sea-leviathan.4.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-leviathan.4.toml")),
    ("symbols/sea-serpent.1.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-serpent.1.toml")),
    ("symbols/sea-serpent.2.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-serpent.2.toml")),
    ("symbols/sea-serpent.3.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-serpent.3.toml")),
    ("symbols/sea-serpent.4.toml", include_bytes!("../../../packs/world-pencil/symbols/sea-serpent.4.toml")),
    ("symbols/slender-conifer.1.toml", include_bytes!("../../../packs/world-pencil/symbols/slender-conifer.1.toml")),
    ("symbols/slender-conifer.2.toml", include_bytes!("../../../packs/world-pencil/symbols/slender-conifer.2.toml")),
    ("symbols/slender-conifer.3.toml", include_bytes!("../../../packs/world-pencil/symbols/slender-conifer.3.toml")),
    ("symbols/slender-conifer.4.toml", include_bytes!("../../../packs/world-pencil/symbols/slender-conifer.4.toml")),
    ("symbols/soft-hill.1.toml", include_bytes!("../../../packs/world-pencil/symbols/soft-hill.1.toml")),
    ("symbols/soft-hill.2.toml", include_bytes!("../../../packs/world-pencil/symbols/soft-hill.2.toml")),
    ("symbols/soft-hill.3.toml", include_bytes!("../../../packs/world-pencil/symbols/soft-hill.3.toml")),
    ("symbols/soft-hill.4.toml", include_bytes!("../../../packs/world-pencil/symbols/soft-hill.4.toml")),
    ("symbols/stone-ring.1.toml", include_bytes!("../../../packs/world-pencil/symbols/stone-ring.1.toml")),
    ("symbols/stone-ring.2.toml", include_bytes!("../../../packs/world-pencil/symbols/stone-ring.2.toml")),
    ("symbols/stone-ring.3.toml", include_bytes!("../../../packs/world-pencil/symbols/stone-ring.3.toml")),
    ("symbols/stone-ring.4.toml", include_bytes!("../../../packs/world-pencil/symbols/stone-ring.4.toml")),
    ("symbols/stones.1.toml", include_bytes!("../../../packs/world-pencil/symbols/stones.1.toml")),
    ("symbols/stones.2.toml", include_bytes!("../../../packs/world-pencil/symbols/stones.2.toml")),
    ("symbols/stones.3.toml", include_bytes!("../../../packs/world-pencil/symbols/stones.3.toml")),
    ("symbols/stones.4.toml", include_bytes!("../../../packs/world-pencil/symbols/stones.4.toml")),
    ("symbols/temple-columns.1.toml", include_bytes!("../../../packs/world-pencil/symbols/temple-columns.1.toml")),
    ("symbols/temple-columns.2.toml", include_bytes!("../../../packs/world-pencil/symbols/temple-columns.2.toml")),
    ("symbols/temple-columns.3.toml", include_bytes!("../../../packs/world-pencil/symbols/temple-columns.3.toml")),
    ("symbols/temple-columns.4.toml", include_bytes!("../../../packs/world-pencil/symbols/temple-columns.4.toml")),
    ("symbols/temple.1.toml", include_bytes!("../../../packs/world-pencil/symbols/temple.1.toml")),
    ("symbols/temple.2.toml", include_bytes!("../../../packs/world-pencil/symbols/temple.2.toml")),
    ("symbols/temple.3.toml", include_bytes!("../../../packs/world-pencil/symbols/temple.3.toml")),
    ("symbols/temple.4.toml", include_bytes!("../../../packs/world-pencil/symbols/temple.4.toml")),
    ("symbols/tents.10.toml", include_bytes!("../../../packs/world-pencil/symbols/tents.10.toml")),
    ("symbols/tents.11.toml", include_bytes!("../../../packs/world-pencil/symbols/tents.11.toml")),
    ("symbols/tents.12.toml", include_bytes!("../../../packs/world-pencil/symbols/tents.12.toml")),
    ("symbols/tents.13.toml", include_bytes!("../../../packs/world-pencil/symbols/tents.13.toml")),
    ("symbols/timber-bridge.1.toml", include_bytes!("../../../packs/world-pencil/symbols/timber-bridge.1.toml")),
    ("symbols/timber-bridge.2.toml", include_bytes!("../../../packs/world-pencil/symbols/timber-bridge.2.toml")),
    ("symbols/timber-bridge.3.toml", include_bytes!("../../../packs/world-pencil/symbols/timber-bridge.3.toml")),
    ("symbols/timber-bridge.4.toml", include_bytes!("../../../packs/world-pencil/symbols/timber-bridge.4.toml")),
    ("symbols/tower.1.toml", include_bytes!("../../../packs/world-pencil/symbols/tower.1.toml")),
    ("symbols/tower.2.toml", include_bytes!("../../../packs/world-pencil/symbols/tower.2.toml")),
    ("symbols/tower.3.toml", include_bytes!("../../../packs/world-pencil/symbols/tower.3.toml")),
    ("symbols/tower.4.toml", include_bytes!("../../../packs/world-pencil/symbols/tower.4.toml")),
    ("symbols/town.1.toml", include_bytes!("../../../packs/world-pencil/symbols/town.1.toml")),
    ("symbols/town.2.toml", include_bytes!("../../../packs/world-pencil/symbols/town.2.toml")),
    ("symbols/town.3.toml", include_bytes!("../../../packs/world-pencil/symbols/town.3.toml")),
    ("symbols/town.4.toml", include_bytes!("../../../packs/world-pencil/symbols/town.4.toml")),
    ("symbols/village.1.toml", include_bytes!("../../../packs/world-pencil/symbols/village.1.toml")),
    ("symbols/village.2.toml", include_bytes!("../../../packs/world-pencil/symbols/village.2.toml")),
    ("symbols/village.3.toml", include_bytes!("../../../packs/world-pencil/symbols/village.3.toml")),
    ("symbols/village.4.toml", include_bytes!("../../../packs/world-pencil/symbols/village.4.toml")),
    ("symbols/walled.1.toml", include_bytes!("../../../packs/world-pencil/symbols/walled.1.toml")),
    ("symbols/walled.2.toml", include_bytes!("../../../packs/world-pencil/symbols/walled.2.toml")),
    ("symbols/walled.3.toml", include_bytes!("../../../packs/world-pencil/symbols/walled.3.toml")),
    ("symbols/walled.4.toml", include_bytes!("../../../packs/world-pencil/symbols/walled.4.toml")),
    ("symbols/windmill.1.toml", include_bytes!("../../../packs/world-pencil/symbols/windmill.1.toml")),
    ("symbols/windmill.2.toml", include_bytes!("../../../packs/world-pencil/symbols/windmill.2.toml")),
    ("symbols/windmill.3.toml", include_bytes!("../../../packs/world-pencil/symbols/windmill.3.toml")),
    ("symbols/windmill.4.toml", include_bytes!("../../../packs/world-pencil/symbols/windmill.4.toml")),
    ("themes/pencil.toml", include_bytes!("../../../packs/world-pencil/themes/pencil.toml")),
];

/// Every file of `world-marker`, by its path in the pack.
const WORLD_MARKER_FILES: &[(&str, &[u8])] = &[
    // sorted
    ("ledger.toml", include_bytes!("../../../packs/world-marker/ledger.toml")),
    ("looks/black.toml", include_bytes!("../../../packs/world-marker/looks/black.toml")),
    ("pack.toml", include_bytes!("../../../packs/world-marker/pack.toml")),
    ("palettes/marker-black.toml", include_bytes!("../../../packs/world-marker/palettes/marker-black.toml")),
    ("symbols/arrow.1.toml", include_bytes!("../../../packs/world-marker/symbols/arrow.1.toml")),
    ("symbols/arrow.2.toml", include_bytes!("../../../packs/world-marker/symbols/arrow.2.toml")),
    ("symbols/arrow.3.toml", include_bytes!("../../../packs/world-marker/symbols/arrow.3.toml")),
    ("symbols/arrow.4.toml", include_bytes!("../../../packs/world-marker/symbols/arrow.4.toml")),
    ("symbols/bridge.1.toml", include_bytes!("../../../packs/world-marker/symbols/bridge.1.toml")),
    ("symbols/bridge.2.toml", include_bytes!("../../../packs/world-marker/symbols/bridge.2.toml")),
    ("symbols/bridge.3.toml", include_bytes!("../../../packs/world-marker/symbols/bridge.3.toml")),
    ("symbols/bridge.4.toml", include_bytes!("../../../packs/world-marker/symbols/bridge.4.toml")),
    ("symbols/broadleaf.1.toml", include_bytes!("../../../packs/world-marker/symbols/broadleaf.1.toml")),
    ("symbols/broadleaf.2.toml", include_bytes!("../../../packs/world-marker/symbols/broadleaf.2.toml")),
    ("symbols/broadleaf.3.toml", include_bytes!("../../../packs/world-marker/symbols/broadleaf.3.toml")),
    ("symbols/broadleaf.4.toml", include_bytes!("../../../packs/world-marker/symbols/broadleaf.4.toml")),
    ("symbols/broadleaf.5.toml", include_bytes!("../../../packs/world-marker/symbols/broadleaf.5.toml")),
    ("symbols/broadleaf.6.toml", include_bytes!("../../../packs/world-marker/symbols/broadleaf.6.toml")),
    ("symbols/castle.1.toml", include_bytes!("../../../packs/world-marker/symbols/castle.1.toml")),
    ("symbols/castle.2.toml", include_bytes!("../../../packs/world-marker/symbols/castle.2.toml")),
    ("symbols/castle.3.toml", include_bytes!("../../../packs/world-marker/symbols/castle.3.toml")),
    ("symbols/castle.4.toml", include_bytes!("../../../packs/world-marker/symbols/castle.4.toml")),
    ("symbols/cave.2.toml", include_bytes!("../../../packs/world-marker/symbols/cave.2.toml")),
    ("symbols/cave.3.toml", include_bytes!("../../../packs/world-marker/symbols/cave.3.toml")),
    ("symbols/cave.4.toml", include_bytes!("../../../packs/world-marker/symbols/cave.4.toml")),
    ("symbols/cave.5.toml", include_bytes!("../../../packs/world-marker/symbols/cave.5.toml")),
    ("symbols/city.1.toml", include_bytes!("../../../packs/world-marker/symbols/city.1.toml")),
    ("symbols/city.2.toml", include_bytes!("../../../packs/world-marker/symbols/city.2.toml")),
    ("symbols/city.3.toml", include_bytes!("../../../packs/world-marker/symbols/city.3.toml")),
    ("symbols/city.4.toml", include_bytes!("../../../packs/world-marker/symbols/city.4.toml")),
    ("symbols/compass.1.toml", include_bytes!("../../../packs/world-marker/symbols/compass.1.toml")),
    ("symbols/compass.2.toml", include_bytes!("../../../packs/world-marker/symbols/compass.2.toml")),
    ("symbols/compass.3.toml", include_bytes!("../../../packs/world-marker/symbols/compass.3.toml")),
    ("symbols/compass.4.toml", include_bytes!("../../../packs/world-marker/symbols/compass.4.toml")),
    ("symbols/conifer.1.toml", include_bytes!("../../../packs/world-marker/symbols/conifer.1.toml")),
    ("symbols/conifer.2.toml", include_bytes!("../../../packs/world-marker/symbols/conifer.2.toml")),
    ("symbols/conifer.3.toml", include_bytes!("../../../packs/world-marker/symbols/conifer.3.toml")),
    ("symbols/conifer.4.toml", include_bytes!("../../../packs/world-marker/symbols/conifer.4.toml")),
    ("symbols/conifer.5.toml", include_bytes!("../../../packs/world-marker/symbols/conifer.5.toml")),
    ("symbols/conifer.6.toml", include_bytes!("../../../packs/world-marker/symbols/conifer.6.toml")),
    ("symbols/hamlet.1.toml", include_bytes!("../../../packs/world-marker/symbols/hamlet.1.toml")),
    ("symbols/hamlet.2.toml", include_bytes!("../../../packs/world-marker/symbols/hamlet.2.toml")),
    ("symbols/hamlet.3.toml", include_bytes!("../../../packs/world-marker/symbols/hamlet.3.toml")),
    ("symbols/hamlet.4.toml", include_bytes!("../../../packs/world-marker/symbols/hamlet.4.toml")),
    ("symbols/hill.1.toml", include_bytes!("../../../packs/world-marker/symbols/hill.1.toml")),
    ("symbols/hill.2.toml", include_bytes!("../../../packs/world-marker/symbols/hill.2.toml")),
    ("symbols/hill.3.toml", include_bytes!("../../../packs/world-marker/symbols/hill.3.toml")),
    ("symbols/hill.4.toml", include_bytes!("../../../packs/world-marker/symbols/hill.4.toml")),
    ("symbols/hill.5.toml", include_bytes!("../../../packs/world-marker/symbols/hill.5.toml")),
    ("symbols/hill.6.toml", include_bytes!("../../../packs/world-marker/symbols/hill.6.toml")),
    ("symbols/marsh.1.toml", include_bytes!("../../../packs/world-marker/symbols/marsh.1.toml")),
    ("symbols/marsh.2.toml", include_bytes!("../../../packs/world-marker/symbols/marsh.2.toml")),
    ("symbols/marsh.3.toml", include_bytes!("../../../packs/world-marker/symbols/marsh.3.toml")),
    ("symbols/marsh.4.toml", include_bytes!("../../../packs/world-marker/symbols/marsh.4.toml")),
    ("symbols/marsh.5.toml", include_bytes!("../../../packs/world-marker/symbols/marsh.5.toml")),
    ("symbols/marsh.6.toml", include_bytes!("../../../packs/world-marker/symbols/marsh.6.toml")),
    ("symbols/mountain.1.toml", include_bytes!("../../../packs/world-marker/symbols/mountain.1.toml")),
    ("symbols/mountain.2.toml", include_bytes!("../../../packs/world-marker/symbols/mountain.2.toml")),
    ("symbols/mountain.3.toml", include_bytes!("../../../packs/world-marker/symbols/mountain.3.toml")),
    ("symbols/mountain.4.toml", include_bytes!("../../../packs/world-marker/symbols/mountain.4.toml")),
    ("symbols/mountain.5.toml", include_bytes!("../../../packs/world-marker/symbols/mountain.5.toml")),
    ("symbols/mountain.6.toml", include_bytes!("../../../packs/world-marker/symbols/mountain.6.toml")),
    ("symbols/plain.1.toml", include_bytes!("../../../packs/world-marker/symbols/plain.1.toml")),
    ("symbols/plain.2.toml", include_bytes!("../../../packs/world-marker/symbols/plain.2.toml")),
    ("symbols/plain.3.toml", include_bytes!("../../../packs/world-marker/symbols/plain.3.toml")),
    ("symbols/plain.4.toml", include_bytes!("../../../packs/world-marker/symbols/plain.4.toml")),
    ("symbols/plain.5.toml", include_bytes!("../../../packs/world-marker/symbols/plain.5.toml")),
    ("symbols/plain.6.toml", include_bytes!("../../../packs/world-marker/symbols/plain.6.toml")),
    ("symbols/port.1.toml", include_bytes!("../../../packs/world-marker/symbols/port.1.toml")),
    ("symbols/port.2.toml", include_bytes!("../../../packs/world-marker/symbols/port.2.toml")),
    ("symbols/port.3.toml", include_bytes!("../../../packs/world-marker/symbols/port.3.toml")),
    ("symbols/port.4.toml", include_bytes!("../../../packs/world-marker/symbols/port.4.toml")),
    ("symbols/range-left.1.toml", include_bytes!("../../../packs/world-marker/symbols/range-left.1.toml")),
    ("symbols/range-left.2.toml", include_bytes!("../../../packs/world-marker/symbols/range-left.2.toml")),
    ("symbols/range-left.3.toml", include_bytes!("../../../packs/world-marker/symbols/range-left.3.toml")),
    ("symbols/range-left.4.toml", include_bytes!("../../../packs/world-marker/symbols/range-left.4.toml")),
    ("symbols/range-middle.1.toml", include_bytes!("../../../packs/world-marker/symbols/range-middle.1.toml")),
    ("symbols/range-middle.2.toml", include_bytes!("../../../packs/world-marker/symbols/range-middle.2.toml")),
    ("symbols/range-middle.3.toml", include_bytes!("../../../packs/world-marker/symbols/range-middle.3.toml")),
    ("symbols/range-middle.4.toml", include_bytes!("../../../packs/world-marker/symbols/range-middle.4.toml")),
    ("symbols/range-right.1.toml", include_bytes!("../../../packs/world-marker/symbols/range-right.1.toml")),
    ("symbols/range-right.2.toml", include_bytes!("../../../packs/world-marker/symbols/range-right.2.toml")),
    ("symbols/range-right.3.toml", include_bytes!("../../../packs/world-marker/symbols/range-right.3.toml")),
    ("symbols/range-right.4.toml", include_bytes!("../../../packs/world-marker/symbols/range-right.4.toml")),
    ("symbols/ruin.2.toml", include_bytes!("../../../packs/world-marker/symbols/ruin.2.toml")),
    ("symbols/ruin.3.toml", include_bytes!("../../../packs/world-marker/symbols/ruin.3.toml")),
    ("symbols/ruin.4.toml", include_bytes!("../../../packs/world-marker/symbols/ruin.4.toml")),
    ("symbols/ruin.5.toml", include_bytes!("../../../packs/world-marker/symbols/ruin.5.toml")),
    ("symbols/stones.1.toml", include_bytes!("../../../packs/world-marker/symbols/stones.1.toml")),
    ("symbols/stones.2.toml", include_bytes!("../../../packs/world-marker/symbols/stones.2.toml")),
    ("symbols/stones.3.toml", include_bytes!("../../../packs/world-marker/symbols/stones.3.toml")),
    ("symbols/stones.4.toml", include_bytes!("../../../packs/world-marker/symbols/stones.4.toml")),
    ("symbols/temple.1.toml", include_bytes!("../../../packs/world-marker/symbols/temple.1.toml")),
    ("symbols/temple.2.toml", include_bytes!("../../../packs/world-marker/symbols/temple.2.toml")),
    ("symbols/temple.3.toml", include_bytes!("../../../packs/world-marker/symbols/temple.3.toml")),
    ("symbols/temple.4.toml", include_bytes!("../../../packs/world-marker/symbols/temple.4.toml")),
    ("symbols/tower.1.toml", include_bytes!("../../../packs/world-marker/symbols/tower.1.toml")),
    ("symbols/tower.2.toml", include_bytes!("../../../packs/world-marker/symbols/tower.2.toml")),
    ("symbols/tower.3.toml", include_bytes!("../../../packs/world-marker/symbols/tower.3.toml")),
    ("symbols/tower.4.toml", include_bytes!("../../../packs/world-marker/symbols/tower.4.toml")),
    ("symbols/town.1.toml", include_bytes!("../../../packs/world-marker/symbols/town.1.toml")),
    ("symbols/town.2.toml", include_bytes!("../../../packs/world-marker/symbols/town.2.toml")),
    ("symbols/town.3.toml", include_bytes!("../../../packs/world-marker/symbols/town.3.toml")),
    ("symbols/town.4.toml", include_bytes!("../../../packs/world-marker/symbols/town.4.toml")),
    ("symbols/village.2.toml", include_bytes!("../../../packs/world-marker/symbols/village.2.toml")),
    ("symbols/village.3.toml", include_bytes!("../../../packs/world-marker/symbols/village.3.toml")),
    ("symbols/village.4.toml", include_bytes!("../../../packs/world-marker/symbols/village.4.toml")),
    ("symbols/village.5.toml", include_bytes!("../../../packs/world-marker/symbols/village.5.toml")),
    ("symbols/walled.1.toml", include_bytes!("../../../packs/world-marker/symbols/walled.1.toml")),
    ("symbols/walled.2.toml", include_bytes!("../../../packs/world-marker/symbols/walled.2.toml")),
    ("symbols/walled.3.toml", include_bytes!("../../../packs/world-marker/symbols/walled.3.toml")),
    ("symbols/walled.4.toml", include_bytes!("../../../packs/world-marker/symbols/walled.4.toml")),
    ("symbols/windmill.1.toml", include_bytes!("../../../packs/world-marker/symbols/windmill.1.toml")),
    ("symbols/windmill.2.toml", include_bytes!("../../../packs/world-marker/symbols/windmill.2.toml")),
    ("symbols/windmill.3.toml", include_bytes!("../../../packs/world-marker/symbols/windmill.3.toml")),
    ("symbols/windmill.4.toml", include_bytes!("../../../packs/world-marker/symbols/windmill.4.toml")),
    ("themes/marker.toml", include_bytes!("../../../packs/world-marker/themes/marker.toml")),
];

/// A pack compiled into the program: its files, read and checked as any pack's are, once a process.
struct BuiltIn {
    id: &'static str,
    files: &'static [(&'static str, &'static [u8])],
    read: OnceLock<Result<Arc<Pack>, ToolError>>,
}

impl BuiltIn {
    const fn new(id: &'static str, files: &'static [(&'static str, &'static [u8])]) -> BuiltIn {
        BuiltIn { id, files, read: OnceLock::new() }
    }

    fn get(&self) -> Result<&Arc<Pack>, ToolError> {
        self.read_by(|files| Pack::load(files, &PackLimits::default()))
    }

    /// A copy of it, for whoever changes or measures one: [`host_packs`] shares it.
    fn copy(&self) -> Result<Pack, ToolError> {
        self.get().map(|p| p.as_ref().clone())
    }

    /// The pack as `load` reads it the first time, on whichever thread asks first. A panic there is a refusal, the same each time.
    fn read_by(&self, load: impl FnOnce(&'static [(&'static str, &'static [u8])]) -> Result<Pack, PackError>) -> Result<&Arc<Pack>, ToolError> {
        let read = || match catch_unwind(AssertUnwindSafe(|| load(self.files))) {
            Ok(pack) => pack.map(Arc::new).map_err(|e| ToolError::from_explain(&e)),
            Err(_) => Err(ToolError::Failed(
                Message::new("The package {pack}, which the program carries, could not be read: the program failed as it read it.")
                    .with("pack", Arg::Literal(self.id.to_owned())),
            )),
        };
        self.read.get_or_init(read).as_ref().map_err(Clone::clone)
    }
}

static WORLD_PENCIL_PACK: BuiltIn = BuiltIn::new(WORLD_PENCIL, WORLD_PENCIL_FILES);
static WORLD_PARCHMENT_PACK: BuiltIn = BuiltIn::new(WORLD_PARCHMENT, WORLD_PARCHMENT_FILES);
static CITY_MARKET_TOWN_PACK: BuiltIn = BuiltIn::new(CITY_MARKET_TOWN, CITY_MARKET_TOWN_FILES);
static BATTLE_STONE_AND_TIMBER_PACK: BuiltIn = BuiltIn::new(BATTLE_STONE_AND_TIMBER, BATTLE_STONE_AND_TIMBER_FILES);
static WORLD_MARKER_PACK: BuiltIn = BuiltIn::new(WORLD_MARKER, WORLD_MARKER_FILES);
static BASICS: BuiltIn = BuiltIn::new(BASICS_PACK, BASICS_FILES);
static DEV_WORLD_PACK: BuiltIn = BuiltIn::new(DEV_WORLD, DEV_WORLD_FILES);

/// Reads those of `packs` not read yet, each on a thread of its own as far as the computer runs that many at once, else on this
/// one (a browser's). What each gives is kept for whoever asks for it, so the threads decide nothing.
fn read_at_once(packs: &[&BuiltIn]) {
    let unread: Vec<&BuiltIn> = packs.iter().copied().filter(|p| p.read.get().is_none()).collect();
    Threads::up_to(unread.len()).for_each_index(unread.len(), &|i| {
        if let Some(pack) = unread.get(i) {
            // A refusal is said when the pack is asked for.
            let _ = pack.get();
        }
    });
}

/// The Stone and Timber pack, read and checked as any pack is (parsed once per process).
pub fn battle_stone_and_timber_pack() -> Result<Pack, ToolError> {
    BATTLE_STONE_AND_TIMBER_PACK.copy()
}

/// The Market Town pack, read and checked as any pack is (parsed once per process).
pub fn city_market_town_pack() -> Result<Pack, ToolError> {
    CITY_MARKET_TOWN_PACK.copy()
}

/// The development world symbols, read and checked as any pack is (parsed once per process).
pub fn dev_world_pack() -> Result<Pack, ToolError> {
    DEV_WORLD_PACK.copy()
}

/// The World Parchment pack, read and checked as any pack is (parsed once per process).
pub fn world_parchment_pack() -> Result<Pack, ToolError> {
    WORLD_PARCHMENT_PACK.copy()
}

/// The World Pencil pack, read and checked as any pack is (parsed once per process).
pub fn world_pencil_pack() -> Result<Pack, ToolError> {
    WORLD_PENCIL_PACK.copy()
}

/// The World Marker pack, read and checked as any pack is (parsed once per process).
pub fn world_marker_pack() -> Result<Pack, ToolError> {
    WORLD_MARKER_PACK.copy()
}

/// The Basics pack, read and checked as any pack is (parsed once per process).
pub fn basics_pack() -> Result<Pack, ToolError> {
    BASICS.copy()
}

/// The development packs: the engine's development pack (paper presets, brushes) and the
/// development world symbols. Kept for tests that read development colours or `dev-world` slots.
pub fn development_packs() -> Result<[Pack; 2], ToolError> {
    Ok([development_pack()?, dev_world_pack()?])
}

/// What the packs of [`host_packs`] hold in memory, once for the program: a session that has them counts them, and a host counts them where
/// no session does. 0 when they cannot be read, as then there are none.
pub fn host_packs_bytes() -> u64 {
    host_packs().map_or(0, |packs| packs.iter().fold(0, |n, p| n.saturating_add(p.bytes())))
}

/// The packs every host's session loads: World Parchment first so its art wins shared slots, then
/// Market Town (City; no slot of its own is a World one), then Stone and Timber (Battle only),
/// then the engine's development pack (paper presets, brushes), then `dev-world` for maps from
/// development that name it (a new map does not: [`filled_from`]), then the engine's `shores` pack (land tips), then World Pencil and World Marker: last of
/// those with symbols, so a slot is drawn from them only under their own looks, or when no other pack has the slot; then Basics. The first time they are read at once,
/// each on a thread of its own; which packs, their order and the first refusal are as they were one after another. All who ask have the
/// same ones, about 29 MB once a process, however many sessions there are.
pub fn host_packs() -> Result<[Arc<Pack>; 9], ToolError> {
    static DEVELOPMENT: OnceLock<Result<Arc<Pack>, ToolError>> = OnceLock::new();
    static SHORES: OnceLock<Result<Arc<Pack>, ToolError>> = OnceLock::new();
    // The largest first, so that with few cores they end about together.
    read_at_once(&[&WORLD_PENCIL_PACK, &WORLD_PARCHMENT_PACK, &CITY_MARKET_TOWN_PACK, &BATTLE_STONE_AND_TIMBER_PACK, &WORLD_MARKER_PACK, &DEV_WORLD_PACK]);
    Ok([
        WORLD_PARCHMENT_PACK.get()?.clone(),
        CITY_MARKET_TOWN_PACK.get()?.clone(),
        BATTLE_STONE_AND_TIMBER_PACK.get()?.clone(),
        DEVELOPMENT.get_or_init(|| development_pack().map(Arc::new)).clone()?,
        DEV_WORLD_PACK.get()?.clone(),
        SHORES.get_or_init(|| shores_pack().map(Arc::new)).clone()?,
        WORLD_PENCIL_PACK.get()?.clone(),
        WORLD_MARKER_PACK.get()?.clone(),
        BASICS.get()?.clone(),
    ])
}

/// The look every host gives a map of `kind` that names none: World Parchment's Colour look for World maps, Market
/// Town's for City maps, and the development look for Battle maps, which every Battle map made before R7 B0 is drawn
/// in (a new map of any kind names its own: [`new_look`]).
pub fn host_look(kind: MapKind) -> Result<Look, ToolError> {
    match kind {
        MapKind::World => look_of(WORLD_PARCHMENT_PACK.get()?, PARCHMENT_LOOK),
        MapKind::City => look_of(CITY_MARKET_TOWN_PACK.get()?, MARKET_TOWN_LOOK),
        MapKind::Battle => development(kind),
    }
}

/// The look `map.new` gives a new map of `kind` as its own ([`fantasymapcraft_engine::looks::NewLook`], registered by
/// [`crate::registry`]), with the packs the map is drawn from.
pub fn new_look(kind: MapKind) -> Option<OwnLook> {
    let (pack, look) = match kind {
        MapKind::World => (WORLD_PARCHMENT, PARCHMENT_LOOK),
        MapKind::City => (CITY_MARKET_TOWN, MARKET_TOWN_LOOK),
        MapKind::Battle => (BATTLE_STONE_AND_TIMBER, STONE_AND_TIMBER_LOOK),
    };
    Some(OwnLook { pack, look, filled_from: filled_from(kind), brushes: BRUSH_PACKS })
}

/// The packs that fill what a look of a map of `kind` has not, in this order, when it is given a look.
pub fn filled_from(kind: MapKind) -> &'static [&'static str] {
    match kind {
        MapKind::World => &[WORLD_PARCHMENT, WORLD_PENCIL, WORLD_MARKER],
        MapKind::City => &[CITY_MARKET_TOWN],
        MapKind::Battle => &[BATTLE_STONE_AND_TIMBER],
    }
}

/// As [`filled_from`], for a map from development that names no packs to fill its look and is given another: it drew from every
/// loaded pack, `dev-world` among them, and its symbols stay as they are.
pub fn filled_from_before(kind: MapKind) -> &'static [&'static str] {
    match kind {
        MapKind::World => &[WORLD_PARCHMENT, DEV_WORLD, WORLD_PENCIL, WORLD_MARKER],
        MapKind::City | MapKind::Battle => filled_from(kind),
    }
}

/// Whether `map` may be given symbols of the pack `id`: `dev-world`'s placeholder shapes only where it names them already, or names no
/// packs at all (a map from development). A pack a map names has to be kept for as long as maps are read.
pub fn offered(map: &fantasymapcraft_doc::Map, id: &str) -> bool {
    if fantasymapcraft_engine::looks::left_behind(map, id) {
        return false;
    }
    id != DEV_WORLD || map.look().filled_from.is_empty() || map.packs().iter().any(|r| r.id.as_str() == DEV_WORLD)
}

/// The pack the brushes, papers and plain letters of a new map come from.
const BRUSH_PACKS: &[&str] = &[BASICS_PACK];

/// The look a new map of `kind` is drawn in: its own ([`new_look`]).
pub fn new_map_look(kind: MapKind) -> Result<Look, ToolError> {
    match kind {
        MapKind::Battle => look_of(BATTLE_STONE_AND_TIMBER_PACK.get()?, STONE_AND_TIMBER_LOOK),
        MapKind::World | MapKind::City => host_look(kind),
    }
}

/// `pack`'s look `name`.
fn look_of(pack: &Pack, name: &str) -> Result<Look, ToolError> {
    let id = ItemId::new(name).map_err(|e| ToolError::from_explain(&e))?;
    pack.look(&id).cloned().ok_or_else(|| ToolError::from_explain(&PackError::UnknownReference { look: name.into(), kind: "look", id: name.into() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read at once or one after another, each pack gives what it gives alone: one that cannot be read its own refusal, one whose
    /// reading panics a refusal that names it, both the same when asked again; and the others are there.
    #[test]
    fn packs_read_at_once_give_each_its_own_and_a_panic_is_a_refusal() {
        for _ in 0..8 {
            let (whole, broken, panics) =
                (BuiltIn::new(DEV_WORLD, DEV_WORLD_FILES), BuiltIn::new("broken", &DEV_WORLD_FILES[1..]), BuiltIn::new("panics", DEV_WORLD_FILES));
            let said = |p: &BuiltIn| p.get().map(|p| p.content_hash()).map_err(|e| fantasymapcraft_base::Explain::message(&e).english());
            let first = panics.read_by(|_| panic!("this test's own")).unwrap_err();
            read_at_once(&[&whole, &broken, &panics]);
            assert_eq!(said(&whole), Ok(dev_world_pack().unwrap().content_hash()));
            let alone = Pack::load(broken.files, &PackLimits::default()).unwrap_err();
            assert_eq!(broken.get().unwrap_err(), ToolError::from_explain(&alone));
            assert_eq!(panics.get().unwrap_err(), first);
            assert!(said(&panics).unwrap_err().contains("panics"));
        }
    }
}
