//! A small map that shows a World theme's drawings for valleys and farmland (`ink.vale`, `pencil.vale`) in use, among the
//! older ones, at map size: once on the look's bare land and once on its grass, for each of the theme's looks. A symbol's
//! ground takes the colour it stands on, as the app draws it.
//!
//! `cargo run -p fantasymapcraft-packtool --example vale_map -- <theme> <out.png> [pixels per map unit] [clusters | monsters | woods | land | creatures | old]`
//!
//! With `clusters`, a second map: a range of low mountains mixed from the older ones and the six shapes, settlements in clusters
//! beside loose ones, withered trees among green ones, the lettered compass, and the corner ornament turned for each corner.
//!
//! With `monsters`, a coast and the open sea before it, the three sea monsters and a compass apart from each other in it, once in
//! the look's colours and once in its Print palette; below them on the same sea, every pose at its size and at half of it.
//!
//! With `woods`, a range of twelve low mountains, the six hatched ones among the older, over a dense wood of slender conifers and
//! one of slender and broad ones, on bare land, on grass and in the Print palette.
//!
//! With `land`, the great landmarks and the animals where they belong: a lighthouse on a cape, a desert with a pyramid and a
//! camel, a wood with an elk and a bear, a temple site in the hills, a plain with a lion and an elephant, a llama under the
//! mountains, kangaroos on dry land and penguins on a white coast; below them every pose at its size on three grounds and at
//! half of it, in the look's colours and in its Print palette.
//!
//! With `creatures`, mountains with a dragon, a wood with a warg, a ruin with a golem, hills with a cyclops, a plain with a
//! centaur, a road with a mimic and a lake with the watcher over it, on bare land, on grass and in the Print palette; below
//! them every pose at half its size, on bare land, on grass and on sand.
//!
//! With `old`, a landscape as an old map has it: a range of low mountains in a fine line beside hatched ones, a town and villages
//! of houses close together by a road, a dam in a river, a keep, ruined arches, tall pines and a plain star, in a frame whose corners are
//! the stepped ones, two kinds to a frame of one line and two to a double one; on bare land, on grass and in the Print palette, with
//! every one of these drawings in rows below.

use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Sink};
use fantasymapcraft_base::{Limits, Seed};
use fantasymapcraft_derive::{CancelToken, Defs, DisplayList, Item, Lod, NoProgress, Paint as Ink, PathStyle, Target, ViewId};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_pack::{Colour, Geometry, ItemId, Paint, Palette, Role, Symbol, SymbolInfo};
use packtool::generators::{self, Theme};
use packtool::hand::pen::pen_line;
use packtool::hand::ridge::ridgeline;
use packtool::hand::{Hand, combine};
use packtool::policy::Repo;
use packtool::rng::Stream;
use packtool::{palette, pencil_sheet};

type Error = Box<dyn std::error::Error>;

/// A strip of the map, in map units.
const STRIP: [f64; 2] = [46.0, 19.0];
const GAP: f64 = 1.0;
/// How far down the third map's sea goes: past the coast, for its rows of monsters.
const SEA: f64 = 40.5;

/// What stands where (its anchor, in map units): slot, which of the slot's own seeds, x, y. Alternatives in one slot name are tried in turn, for the
/// themes name their older places differently.
const SCENE: &[(&str, usize, f64, f64)] = &[
    // Hills: the new bold ones on the left, the older soft and plain ones to their right.
    ("terrain.hill.bold", 1, 3.2, 3.4),
    ("terrain.hill.bold", 2, 6.0, 4.3),
    ("terrain.hill.bold", 3, 2.6, 5.4),
    ("terrain.hill.bold", 4, 8.8, 3.2),
    ("terrain.hill.bold", 1, 5.6, 6.2),
    ("terrain.hill.soft", 1, 13.6, 3.2),
    ("terrain.hill.soft", 2, 16.4, 4.4),
    ("terrain.hill", 1, 20.2, 3.3),
    ("terrain.hill", 2, 21.6, 4.6),
    // The towns of loose houses, with fields, a mill and trees about them.
    ("settlement.town.loose", 1, 24.0, 11.2),
    ("settlement.town.loose", 2, 40.8, 6.4),
    ("settlement.village.loose", 1, 12.4, 10.4),
    ("settlement.village.loose", 3, 33.6, 14.8),
    ("settlement.hamlet.loose", 1, 5.4, 10.2),
    ("settlement.hamlet.loose", 2, 41.0, 11.0),
    ("terrain.field", 1, 28.9, 11.4),
    ("terrain.field", 2, 19.2, 12.8),
    ("terrain.field", 3, 28.6, 9.4),
    ("terrain.field", 4, 8.9, 11.6),
    ("landmark.windmill", 2, 31.4, 10.0),
    ("settlement.village|place.village", 2, 15.6, 16.4),
    ("settlement.town|place.town", 1, 22.6, 17.0),
    ("landmark.tents", 1, 31.4, 5.0),
    ("landmark.tents", 2, 27.6, 4.2),
    ("landmark.tents", 3, 34.6, 3.4),
    ("landmark.stones.ring", 1, 38.0, 17.0),
    ("landmark.stones.ring", 3, 42.6, 15.6),
    ("landmark.stones", 1, 29.4, 17.4),
    ("terrain.boulder", 1, 10.9, 6.4),
    ("terrain.boulder", 2, 14.0, 7.2),
    ("terrain.boulder", 4, 36.6, 9.2),
    // A wood of the open trees, one of the older ones, and trees by themselves.
    ("tree.broadleaf.open", 1, 2.2, 13.6),
    ("tree.broadleaf.open", 2, 3.4, 14.0),
    ("tree.broadleaf.open", 3, 4.6, 13.7),
    ("tree.broadleaf.open", 4, 5.7, 14.2),
    ("tree.broadleaf.open", 3, 1.7, 14.9),
    ("tree.broadleaf.open", 1, 2.9, 15.2),
    ("tree.broadleaf.open", 4, 4.1, 15.0),
    ("tree.broadleaf.open", 2, 5.2, 15.5),
    ("tree.broadleaf.open", 1, 6.4, 15.3),
    ("tree.broadleaf.open", 2, 2.3, 16.4),
    ("tree.broadleaf.open", 3, 3.6, 16.5),
    ("tree.broadleaf.open", 1, 4.8, 16.7),
    ("tree.broadleaf", 1, 8.6, 14.8),
    ("tree.broadleaf", 2, 9.7, 15.0),
    ("tree.broadleaf", 3, 10.8, 14.7),
    ("tree.broadleaf", 4, 9.1, 16.1),
    ("tree.broadleaf", 1, 10.3, 16.3),
    ("tree.broadleaf.open", 4, 20.6, 8.4),
    ("tree.broadleaf.open", 2, 36.8, 13.0),
    ("tree.broadleaf.open", 1, 15.4, 9.8),
    ("tree.conifer", 1, 11.6, 16.0),
];

/// The second map. Its range takes the older low mountains and the newer ones as they come, twelve in all.
const CLUSTERS: &[(&str, usize, f64, f64)] = &[
    ("terrain.mountain.low", 1, 6.6, 4.4),
    ("terrain.mountain.low.more", 3, 10.4, 3.9),
    ("terrain.mountain.low.more", 1, 13.8, 4.7),
    ("terrain.mountain.low", 3, 17.4, 4.0),
    ("terrain.mountain.low.more", 5, 21.6, 4.6),
    ("terrain.mountain.low.more", 6, 25.8, 4.0),
    ("terrain.mountain.low", 2, 29.6, 4.7),
    ("terrain.mountain.low.more", 2, 8.6, 6.2),
    ("terrain.mountain.low", 4, 13.0, 6.6),
    ("terrain.mountain.low.more", 4, 17.6, 6.3),
    ("terrain.mountain.low.more", 1, 22.0, 6.7),
    ("terrain.mountain.low.more", 3, 26.4, 6.2),
    ("settlement.town.clustered", 1, 10.6, 11.9),
    ("settlement.town.clustered", 2, 27.0, 12.2),
    ("settlement.town.loose", 1, 18.6, 11.4),
    ("settlement.village.clustered", 1, 6.6, 16.4),
    ("settlement.village.clustered", 2, 18.6, 16.6),
    ("settlement.village.clustered", 4, 34.4, 9.2),
    ("settlement.village.loose", 1, 12.6, 16.6),
    ("settlement.hamlet.clustered", 1, 34.6, 13.0),
    ("settlement.hamlet.clustered", 3, 24.4, 16.8),
    ("settlement.hamlet.loose", 1, 35.0, 16.4),
    // A wood gone over in places, and a dead tree or two by itself.
    ("tree.broadleaf.open", 1, 27.6, 15.0),
    ("tree.broadleaf.open", 2, 28.8, 15.3),
    ("tree.dry", 1, 30.0, 15.0),
    ("tree.broadleaf.open", 3, 31.2, 15.4),
    ("tree.bare", 1, 28.2, 16.4),
    ("tree.broadleaf.open", 4, 29.4, 16.5),
    ("tree.broadleaf.open", 1, 30.6, 16.7),
    ("tree.dry", 2, 31.8, 16.6),
    ("tree.broadleaf.open", 2, 28.8, 17.8),
    ("tree.dry", 3, 30.0, 17.9),
    ("tree.bare", 3, 31.2, 17.8),
    ("tree.bare", 2, 3.6, 9.4),
    ("tree.dry", 4, 4.9, 9.8),
    ("tree.bare", 4, 38.4, 15.4),
    ("ornament.compass.lettered", 2, 41.4, 8.4),
];
/// The third map: a town and hills on the land along the left, a compass and a monster of each kind out at sea.
const MONSTERS: &[(&str, usize, f64, f64)] = &[
    ("terrain.mountain.low.more", 1, 3.6, 3.4),
    ("terrain.mountain.low.more", 3, 6.4, 4.4),
    ("terrain.hill.bold", 1, 3.0, 6.2),
    ("tree.broadleaf.open", 1, 6.8, 7.4),
    ("tree.broadleaf.open", 2, 7.9, 7.8),
    ("tree.broadleaf.open", 3, 5.8, 8.0),
    ("settlement.village.clustered", 1, 4.6, 11.0),
    ("terrain.field", 1, 2.6, 12.8),
    ("settlement.hamlet.loose", 2, 5.2, 15.6),
    ("ornament.sea.serpent", 1, 16.0, 7.6),
    ("ornament.sea.leviathan", 1, 26.4, 13.2),
    ("ornament.sea.kraken", 2, 35.0, 7.8),
    ("ornament.compass.lettered", 2, 41.6, 14.6),
];
/// The coast of the third map, from its top edge to its bottom.
const COAST: [[f64; 2]; 9] = [[10.6, 0.0], [9.4, 2.6], [11.2, 5.4], [9.8, 8.4], [8.0, 10.6], [9.4, 13.0], [8.6, 15.4], [6.4, 17.2], [7.4, 19.0]];

/// The fourth map's range.
const RANGE: &[(&str, usize, f64, f64)] = &[
    ("terrain.mountain.low.hatched", 1, 6.1, 3.6),
    ("terrain.mountain.low.more", 1, 9.2, 3.2),
    ("terrain.mountain.low.hatched", 2, 12.7, 3.8),
    ("terrain.mountain.low", 1, 16.4, 3.2),
    ("terrain.mountain.low.hatched", 3, 20.4, 3.9),
    ("terrain.mountain.low.more", 3, 24.5, 3.3),
    ("terrain.mountain.low.hatched", 4, 27.7, 3.9),
    ("terrain.mountain.low.hatched", 5, 8.2, 5.8),
    ("terrain.mountain.low", 3, 12.3, 6.0),
    ("terrain.mountain.low.hatched", 6, 16.8, 6.0),
    ("terrain.mountain.low.more", 2, 21.7, 6.1),
    ("terrain.mountain.low.hatched", 1, 25.6, 5.9),
    ("settlement.village.loose", 1, 38.6, 5.0),
    ("tree.conifer.slender", 1, 34.6, 7.0),
    ("tree.conifer.slender", 2, 36.0, 7.4),
    ("tree.conifer.slender", 4, 41.8, 7.2),
];
/// Its two woods: from where to where across and down, how many trees, and how many in a hundred are broad ones.
const WOODS: [([f64; 4], u32, u32); 2] = [([2.0, 9.6, 22.0, 15.0], 250, 0), ([26.0, 9.6, 44.0, 15.0], 200, 30)];
/// How high its strips are.
const WOODED: f64 = 16.0;

/// The fifth map: the ground each part of it has (a role, its middle, how far it reaches across and down).
const GROUNDS: [(Role, [f64; 2], [f64; 2]); 5] = [
    (Role::BiomeForest, [18.0, 6.4], [8.0, 5.0]),
    (Role::BiomeGrass, [38.0, 14.8], [7.6, 4.4]),
    (Role::BiomeDesert, [21.0, 21.4], [9.0, 4.8]),
    (Role::BiomeDesert, [38.0, 23.6], [7.6, 3.2]),
    (Role::BiomeTundra, [9.6, 22.4], [5.4, 4.8]),
];
/// Its coast, from its top edge to its bottom.
const CAPE: [[f64; 2]; 9] = [[7.4, 0.0], [6.0, 3.0], [4.4, 5.6], [7.4, 8.6], [8.8, 12.0], [7.6, 15.4], [5.4, 18.4], [4.6, 22.6], [6.4, 28.0]];
const LAND: &[(&str, usize, f64, f64)] = &[
    ("landmark.lighthouse", 1, 5.7, 6.4),
    ("ornament.land.elk", 1, 15.4, 8.2),
    ("ornament.land.stag", 2, 14.4, 11.0),
    ("ornament.land.bear", 1, 21.4, 9.4),
    ("tree.conifer.slender", 1, 11.6, 5.6),
    ("tree.conifer.slender", 2, 12.6, 4.6),
    ("tree.conifer", 1, 13.8, 5.0),
    ("tree.conifer.slender", 4, 15.0, 4.2),
    ("tree.conifer", 2, 16.4, 4.6),
    ("tree.conifer.slender", 1, 17.6, 4.0),
    ("tree.conifer.slender", 3, 18.8, 4.8),
    ("tree.conifer", 3, 20.0, 4.4),
    ("tree.conifer.slender", 2, 21.2, 5.2),
    ("tree.conifer", 4, 22.4, 5.4),
    ("tree.conifer.slender", 4, 23.8, 6.2),
    ("tree.conifer.slender", 1, 18.4, 8.4),
    ("tree.conifer", 2, 12.0, 9.0),
    ("tree.conifer.slender", 2, 24.8, 8.2),
    ("terrain.mountain.low.hatched", 1, 28.6, 3.6),
    ("terrain.mountain.low.hatched", 4, 32.4, 3.2),
    ("terrain.mountain.low.hatched", 3, 37.4, 3.8),
    ("terrain.mountain.low.more", 1, 42.4, 3.4),
    ("ornament.land.llama", 1, 31.4, 7.6),
    ("ornament.land.llama", 2, 38.0, 7.8),
    ("terrain.hill.soft", 1, 22.6, 12.6),
    ("terrain.hill.soft", 2, 26.4, 11.6),
    ("terrain.hill.soft", 4, 30.2, 12.4),
    ("landmark.temple.columns", 2, 26.6, 14.8),
    ("tree.broadleaf.open", 1, 23.6, 14.8),
    ("tree.broadleaf.open", 2, 16.0, 13.6),
    ("settlement.village.loose", 1, 12.8, 13.6),
    ("ornament.land.lion", 1, 35.0, 16.4),
    ("ornament.land.elephant", 1, 40.6, 15.6),
    ("tree.broadleaf.open", 3, 44.0, 14.2),
    ("landmark.pyramid", 3, 18.4, 21.2),
    ("ornament.land.camel", 4, 24.0, 22.4),
    ("ornament.land.camel", 3, 19.6, 24.8),
    ("ornament.land.kangaroo", 1, 35.0, 24.8),
    ("ornament.land.kangaroo", 2, 40.8, 24.4),
    ("tree.dry", 1, 32.2, 24.0),
    ("tree.bare", 2, 44.0, 25.0),
    ("ornament.land.penguin", 2, 6.4, 25.4),
    ("ornament.land.penguin", 1, 10.8, 22.6),
];
/// How far down the fifth map's part with the coast reaches, and the whole of it with its rows.
const SHORE: f64 = 28.0;
const LANDED: f64 = 55.0;
const KINDS: [&str; 12] = [
    "landmark.lighthouse",
    "landmark.temple.columns",
    "landmark.pyramid",
    "ornament.land.elk",
    "ornament.land.stag",
    "ornament.land.camel",
    "ornament.land.elephant",
    "ornament.land.bear",
    "ornament.land.lion",
    "ornament.land.kangaroo",
    "ornament.land.llama",
    "ornament.land.penguin",
];
/// The sixth map: a creature in each kind of country, round a lake and along a road.
const LEGENDS: &[(&str, usize, f64, f64)] = &[
    ("terrain.mountain.low", 1, 3.4, 3.4),
    ("terrain.mountain.low.more", 1, 7.2, 2.8),
    ("terrain.mountain.low.more", 3, 11.8, 3.2),
    ("terrain.mountain.low.hatched", 2, 16.0, 3.0),
    ("terrain.mountain.low.more", 5, 3.0, 6.0),
    ("terrain.mountain.low.hatched", 4, 15.6, 5.8),
    ("ornament.creature.dragon", 1, 9.2, 9.6),
    ("settlement.hamlet.loose", 1, 17.4, 9.0),
    ("ornament.creature.watcher", 1, 26.0, 9.4),
    ("landmark.ruin", 1, 36.2, 5.2),
    ("landmark.ruin", 2, 33.6, 9.0),
    ("ornament.creature.golem", 1, 41.4, 9.6),
    ("ornament.creature.warg", 1, 6.4, 18.0),
    ("ornament.creature.mimic", 2, 18.4, 17.4),
    ("settlement.village.clustered", 1, 24.8, 14.4),
    ("ornament.creature.centaur", 1, 27.0, 21.4),
    ("terrain.hill.bold", 1, 34.6, 14.6),
    ("terrain.hill.bold", 2, 43.6, 14.0),
    ("terrain.hill.bold", 3, 35.4, 21.4),
    ("terrain.hill.bold", 4, 44.0, 20.8),
    ("ornament.creature.cyclops", 1, 39.4, 19.8),
    ("terrain.boulder", 1, 31.4, 20.6),
    ("tree.broadleaf.open", 1, 33.0, 18.6),
];
/// How high its scenes are, and the strip of its small ones.
const TOLD: f64 = 23.0;
const SMALL: f64 = 16.2;
/// Its lake, and the road past it.
const LAKE: [[f64; 2]; 10] =
    [[21.0, 8.4], [22.4, 6.6], [25.0, 6.0], [28.4, 6.4], [30.8, 7.6], [31.2, 9.2], [29.4, 10.8], [26.0, 11.4], [23.0, 10.8], [21.4, 9.8]];
const ROAD: [[f64; 2]; 8] = [[0.0, 20.8], [6.0, 21.2], [12.0, 20.4], [17.6, 18.6], [21.0, 16.6], [24.6, 15.6], [30.0, 13.0], [34.0, 10.4]];

/// The seventh map: the hatched range on the left, the fine one on the right with a river through it, a town and villages by a road.
const OLD: &[(&str, usize, f64, f64)] = &[
    ("terrain.mountain.low.hatched", 1, 5.4, 4.6),
    ("terrain.mountain.low.hatched", 3, 8.6, 4.0),
    ("terrain.mountain.low.hatched", 2, 12.2, 4.7),
    ("terrain.mountain.low.hatched", 6, 7.2, 6.4),
    ("terrain.mountain.low.hatched", 4, 11.0, 6.6),
    ("terrain.mountain.low.fine", 1, 16.4, 4.3),
    ("terrain.mountain.low.fine", 5, 19.6, 3.9),
    ("terrain.mountain.low.fine", 3, 23.0, 4.2),
    ("terrain.mountain.low.fine", 2, 26.6, 4.5),
    ("terrain.mountain.low.fine", 6, 15.0, 6.2),
    ("terrain.mountain.low.fine", 3, 18.2, 6.0),
    ("terrain.mountain.low.fine", 4, 21.6, 6.3),
    ("terrain.mountain.low.fine", 1, 25.2, 6.1),
    ("terrain.mountain.low.fine", 5, 35.4, 4.4),
    ("terrain.mountain.low.fine", 1, 38.8, 4.0),
    ("terrain.mountain.low.fine", 3, 37.0, 5.9),
    ("terrain.mountain.low.fine", 2, 40.6, 6.2),
    ("settlement.town.close", 1, 11.4, 14.6),
    ("settlement.village.close", 1, 22.8, 13.0),
    ("settlement.village.close", 4, 19.4, 20.9),
    ("settlement.village.loose", 1, 5.0, 19.8),
    ("landmark.dam", 1, 31.4, 11.8),
    ("landmark.keep", 1, 27.0, 19.4),
    ("landmark.arches", 1, 36.4, 20.6),
    ("landmark.bridge", 1, 32.6, 17.2),
    ("terrain.field", 2, 11.0, 20.4),
    ("tree.pine", 1, 35.8, 11.2),
    ("tree.pine", 2, 37.2, 11.8),
    ("tree.pine", 3, 38.8, 11.0),
    ("tree.pine", 4, 40.4, 11.9),
    ("tree.pine", 2, 42.0, 11.2),
    ("tree.pine", 1, 36.4, 13.2),
    ("tree.pine", 3, 38.0, 13.6),
    ("tree.pine", 1, 39.8, 13.4),
    ("tree.pine", 4, 41.6, 13.7),
    ("tree.broadleaf.open", 1, 24.6, 20.6),
    ("tree.broadleaf.open", 2, 29.6, 20.8),
    ("ornament.compass.star", 1, 42.4, 19.0),
];
/// How high its scenes are, and the strip with every drawing.
const AGED: f64 = 23.0;
const ROWS: f64 = 24.4;
/// Its river to the lake behind the dam and on from it, that lake, and its road.
const RIVER: [[f64; 2]; 4] = [[30.8, 2.6], [30.2, 4.6], [31.4, 6.4], [31.2, 8.0]];
const BELOW: [[f64; 2]; 5] = [[31.4, 10.8], [31.8, 13.6], [32.8, 16.8], [31.6, 19.6], [32.6, 22.5]];
const MERE: [[f64; 2]; 9] = [[29.2, 9.8], [29.0, 8.2], [30.0, 7.2], [31.6, 6.8], [33.2, 7.4], [34.0, 8.4], [33.6, 9.8], [32.6, 10.4], [30.4, 10.4]];
const HIGHWAY: [[f64; 2]; 8] = [[0.5, 17.2], [5.0, 17.8], [10.0, 16.8], [17.0, 15.8], [24.0, 16.4], [32.6, 16.9], [39.0, 16.0], [45.5, 15.0]];

/// How far inside the strip's edge its corners' ornaments stand, and the line that joins them.
const INSET: f64 = 0.45;

struct Bytes(Vec<u8>);

impl Sink for Bytes {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        Ok(())
    }
}

fn q(mu: f64) -> i64 {
    (mu * 1024.0).round() as i64
}

fn fill(region: MultiPolygon, colour: Colour) -> Item {
    Item::Path { geom: Arc::new(region), style: PathStyle::Fill, paint: Ink::Solid(colour) }
}

fn shape(loops: &[Vec<GridPoint>]) -> Result<MultiPolygon, Error> {
    Ok(MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default())?)
}

fn colour(palette: &Palette, role: Role) -> Colour {
    match palette.paint(role) {
        Some(Paint::Colour(c)) => *c,
        _ => Colour([0x80, 0x80, 0x80, 255]),
    }
}

/// What a look's sea is painted with: its colour, or the paper where the Print palette leaves it to water lines.
fn water(palette: &Palette) -> Colour {
    colour(palette, if matches!(palette.paint(Role::Sea), Some(Paint::Colour(_))) { Role::Sea } else { Role::Paper })
}

/// The third map for one palette, its upper left corner at `(x0, y0)` in map units: the land, its coast, `scene`, and a row of
/// `rows`, every pose at its size and at half of it.
fn monsters(palette: &Palette, dots: Colour, [x0, y0]: [f64; 2], scene: &[(Symbol, f64, f64)], rows: &[Symbol], items: &mut Vec<Item>) -> Result<(), Error> {
    let to = |[x, y]: [f64; 2]| GridPoint::new(q(x0 + x), q(y0 + y));
    let mut rng = Stream::new("example.coast", Seed(3));
    let mut coast: Vec<GridPoint> = Vec::new();
    for w in COAST.windows(2) {
        coast.extend(ridgeline(&mut rng, to(w[0]), to(w[1]), 420.0, 0.55, 4)?.into_iter().skip(usize::from(!coast.is_empty())));
    }
    let land: Vec<GridPoint> = [to([0.0, 0.0])].into_iter().chain(coast.iter().copied()).chain([to([0.0, STRIP[1]])]).collect();
    let sea = [[0.0, 0.0], [0.0, SEA], [STRIP[0], SEA], [STRIP[0], 0.0]].map(to).to_vec();
    items.push(fill(shape(&[sea])?, water(palette)));
    let ground = colour(palette, Role::Ground);
    items.push(fill(shape(&[land])?, ground));
    let pen = Hand { weight: 90.0, taper: 0.0, ..Hand::default() };
    items.push(fill(pen_line(&pen, &mut rng, &coast)?, colour(palette, Role::Ink)));
    for (s, x, y) in scene {
        place(s, to([*x, *y]), 0, palette, ground, dots, items)?;
    }
    for (n, s) in rows.iter().enumerate() {
        let x = 4.4 + 3.35 * n as f64;
        place(s, to([x, STRIP[1] + 7.2 * (n % 2) as f64 + 7.0]), 0, palette, ground, dots, items)?;
        place(&halved(s)?, to([x, STRIP[1] + 19.0]), 0, palette, ground, dots, items)?;
    }
    Ok(())
}

/// `symbol` at half its size on the map.
fn halved(s: &Symbol) -> Result<Symbol, Error> {
    let info = SymbolInfo { default_size: s.info().default_size / 2, ..s.info().clone() };
    Ok(Symbol::new(info, s.size(), s.anchor(), s.footprint().clone(), s.parts().to_vec())?)
}

/// `symbol` with its anchor at `at`, turned clockwise by `quarters` of a turn, its ground painted `ground`; a patterned role as `dots` of that colour.
fn place(symbol: &Symbol, at: GridPoint, quarters: usize, palette: &Palette, ground: Colour, dots: Colour, items: &mut Vec<Item>) -> Result<(), Error> {
    let (w, size, anchor) = (symbol.info().default_size, symbol.size().x, symbol.anchor());
    let to = |p: &GridPoint| {
        let (x, y) = (0..quarters).fold((p.x - anchor.x, p.y - anchor.y), |(x, y), _| (-y, x));
        GridPoint::new(at.x + x * w / size, at.y + y * w / size)
    };
    for part in symbol.parts() {
        let Geometry::Fill(region) = &part.geometry else { continue };
        let (region, paint) = match palette.paint(part.role) {
            Some(Paint::Pattern(_)) => (pencil_sheet::stipple(region)?, dots),
            _ if part.role == Role::Ground => (region.clone(), ground),
            _ => (region.clone(), colour(palette, part.role)),
        };
        let region = shape(&region.rings().map(|r| r.points().iter().map(to).collect()).collect::<Vec<_>>())?;
        if !region.is_empty() {
            items.push(fill(region, paint));
        }
    }
    Ok(())
}

fn symbol(theme: &Theme, slots: &str, nth: usize) -> Result<Symbol, Error> {
    let slot = slots.split('|').find(|s| theme.slot(s).is_ok()).ok_or_else(|| format!("no slot {slots}"))?;
    let seeds = theme.seeds_of(theme.slot(slot)?);
    let seed = *seeds.get((nth - 1) % seeds.len()).ok_or("a slot without seeds")?;
    Ok(generators::generate(theme, Some(slot), &[seed])?.remove(0).symbol)
}

/// Writes `items` over `size` map units to the PNG `out`.
fn write(items: Vec<Item>, size: [f64; 2], out: &str, px: f64) -> Result<(), Error> {
    let list = DisplayList::new(items, Defs::default(), ViewId(0), Lod::FULL)?;
    let area = GridRect::new(GridPoint::new(0, 0), GridPoint::new(q(size[0]), q(size[1])));
    let target = Target::raster(area, (size[0] * px) as u32, (size[1] * px) as u32)?;
    let mut png = Bytes(Vec::new());
    fantasymapcraft_render::write_png(&list, target, &mut png, &CancelToken::new(), &NoProgress)?;
    std::fs::write(out, png.0)?;
    Ok(())
}

/// The map with the sea monsters, for each look: its colours, then its Print palette.
fn at_sea(theme: &Theme, looks: &[(Palette, Colour)], out: &str, px: f64) -> Result<(), Error> {
    let mut scene: Vec<(Symbol, f64, f64)> = MONSTERS.iter().map(|&(slot, nth, x, y)| Ok((symbol(theme, slot, nth)?, x, y))).collect::<Result<_, Error>>()?;
    scene.sort_by(|a, b| a.2.total_cmp(&b.2));
    let kinds = ["ornament.sea.serpent", "ornament.sea.leviathan", "ornament.sea.kraken"];
    let rows: Vec<Symbol> = kinds.iter().flat_map(|slot| (1..=4).map(|nth| symbol(theme, slot, nth))).collect::<Result<_, Error>>()?;
    let size = [STRIP[0] + 2.0 * GAP, 2.0 * looks.len() as f64 * (SEA + GAP) + GAP];
    let mut items = Vec::new();
    for (k, (palette, dots)) in looks.iter().enumerate() {
        let print = palette::print(palette, &ItemId::new(format!("{}-print", palette.id))?)?;
        for (j, palette) in [palette, &print].into_iter().enumerate() {
            let y0 = GAP + (2 * k + j) as f64 * (SEA + GAP);
            let [x1, top, foot] = [size[0], y0 - GAP, y0 + SEA + GAP].map(q);
            let margin = [(0, top), (0, foot), (x1, foot), (x1, top)].map(|(x, y)| GridPoint::new(x, y));
            items.push(fill(shape(&[margin.to_vec()])?, colour(palette, Role::Paper)));
            monsters(palette, *dots, [GAP, y0], &scene, &rows, &mut items)?;
        }
    }
    write(items, size, out, px)
}

/// The map with the range and the woods, for each look: on its land, on its grass and in its Print palette.
fn woods(theme: &Theme, looks: &[(Palette, Colour)], out: &str, px: f64) -> Result<(), Error> {
    let mut scene: Vec<(Symbol, f64, f64)> = RANGE.iter().map(|&(slot, nth, x, y)| Ok((symbol(theme, slot, nth)?, x, y))).collect::<Result<_, Error>>()?;
    let trees = |slot: &str| (1..=4).map(|nth| symbol(theme, slot, nth)).collect::<Result<Vec<Symbol>, Error>>();
    let (slender, broad) = (trees("tree.conifer.slender")?, trees("tree.conifer")?);
    let mut rng = Stream::new("example.woods", Seed(1));
    for ([x0, y0, x1, y1], n, some) in WOODS {
        // Each where it stands freest of a few places in an oval.
        let mut stood: Vec<[f64; 2]> = Vec::new();
        for _ in 0..n {
            let mut best = (-1.0, [x0, y0]);
            for _ in 0..12 {
                let [u, d] = [rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)];
                if u * u * u * u + d * d <= 1.0 {
                    let q = [(x0 + x1) / 2.0 + u * (x1 - x0) / 2.0, (y0 + y1) / 2.0 + d * (y1 - y0) / 2.0];
                    let free = stood.iter().map(|o| (o[0] - q[0]) * (o[0] - q[0]) + 1.6 * (o[1] - q[1]) * (o[1] - q[1])).fold(9.0, f64::min);
                    if free > best.0 {
                        best = (free, q);
                    }
                }
            }
            stood.push(best.1);
            let kind = if rng.next_u64() % 100 < u64::from(some) { &broad } else { &slender };
            scene.push((kind[(rng.next_u64() % 4) as usize].clone(), best.1[0], best.1[1]));
        }
    }
    scene.sort_by(|a, b| a.2.total_cmp(&b.2));
    let size = [STRIP[0] + 2.0 * GAP, 3.0 * looks.len() as f64 * (WOODED + GAP) + GAP];
    let mut items = Vec::new();
    for (k, (palette, dots)) in looks.iter().enumerate() {
        let print = palette::print(palette, &ItemId::new(format!("{}-print", palette.id))?)?;
        for (j, (palette, land)) in [(palette, Role::Ground), (palette, Role::BiomeGrass), (&print, Role::Ground)].into_iter().enumerate() {
            let y0 = GAP + (3 * k + j) as f64 * (WOODED + GAP);
            let ground = colour(palette, land);
            let sides = |x0: f64, y0: f64, x1: f64, y1: f64| [(x0, y0), (x0, y1), (x1, y1), (x1, y0)].map(|(x, y)| GridPoint::new(q(x), q(y))).to_vec();
            items.push(fill(shape(&[sides(0.0, y0 - GAP, size[0], y0 + WOODED + GAP)])?, colour(palette, Role::Paper)));
            items.push(fill(shape(&[sides(GAP, y0, GAP + STRIP[0], y0 + WOODED)])?, ground));
            for (s, x, y) in &scene {
                place(s, GridPoint::new(q(GAP + x), q(y0 + y)), 0, palette, ground, *dots, &mut items)?;
            }
        }
    }
    write(items, size, out, px)
}

/// The map with the landmarks and the animals, for each look: its colours, then its Print palette.
fn on_land(theme: &Theme, looks: &[(Palette, Colour)], out: &str, px: f64) -> Result<(), Error> {
    let mut scene: Vec<(Symbol, f64, f64)> = LAND.iter().map(|&(slot, nth, x, y)| Ok((symbol(theme, slot, nth)?, x, y))).collect::<Result<_, Error>>()?;
    scene.sort_by(|a, b| a.2.total_cmp(&b.2));
    let every: Vec<[Symbol; 4]> = KINDS
        .iter()
        .map(|slot| Ok([symbol(theme, slot, 1)?, symbol(theme, slot, 2)?, symbol(theme, slot, 3)?, symbol(theme, slot, 4)?]))
        .collect::<Result<_, Error>>()?;
    let size = [STRIP[0] + 2.0 * GAP, 2.0 * looks.len() as f64 * (LANDED + GAP) + GAP];
    let mut items = Vec::new();
    for (k, (palette, dots)) in looks.iter().enumerate() {
        let print = palette::print(palette, &ItemId::new(format!("{}-print", palette.id))?)?;
        for (j, palette) in [palette, &print].into_iter().enumerate() {
            let y0 = GAP + (2 * k + j) as f64 * (LANDED + GAP);
            let to = |[x, y]: [f64; 2]| GridPoint::new(q(GAP + x), q(y0 + y));
            let sides = |x0: f64, y0: f64, x1: f64, y1: f64| shape(&[[[x0, y0], [x0, y1], [x1, y1], [x1, y0]].map(to).to_vec()]);
            // On a coloured look each part has its ground; in print the grounds are the paper.
            let ground = |role: Role| if j == 0 { colour(palette, role) } else { colour(palette, Role::Paper) };
            items.push(fill(sides(-GAP, -GAP, STRIP[0] + GAP, LANDED + GAP)?, colour(palette, Role::Paper)));
            items.push(fill(sides(0.0, 0.0, STRIP[0], SHORE)?, water(palette)));
            let mut rng = Stream::new("example.cape", Seed(5));
            let mut coast: Vec<GridPoint> = Vec::new();
            for w in CAPE.windows(2) {
                coast.extend(ridgeline(&mut rng, to(w[0]), to(w[1]), 420.0, 0.55, 4)?.into_iter().skip(usize::from(!coast.is_empty())));
            }
            let land = shape(&[coast.iter().copied().chain([to([STRIP[0], SHORE]), to([STRIP[0], 0.0])]).collect()])?;
            items.push(fill(land.clone(), ground(Role::Ground)));
            for (role, c, reach) in GROUNDS {
                let mut ring = Vec::new();
                for t in 0..64 {
                    let [x, y] = turned(f64::from(t) / 64.0);
                    let far = 1.0 + 0.025 * turned(f64::from(t * 7) / 64.0)[1];
                    ring.push(to([c[0] + reach[0] * x * far, c[1] + reach[1] * y * far]));
                }
                items.push(fill(combine(&shape(&[ring])?, &land, fantasymapcraft_geom::BoolOp::Intersection)?, ground(role)));
            }
            let pen = Hand { weight: 90.0, taper: 0.0, ..Hand::default() };
            items.push(fill(pen_line(&pen, &mut rng, &coast)?, colour(palette, Role::Ink)));
            for (s, x, y) in &scene {
                let under = GROUNDS.iter().rev().find(|(_, c, r)| ((x - c[0]) / r[0]) * ((x - c[0]) / r[0]) + ((y - c[1]) / r[1]) * ((y - c[1]) / r[1]) < 1.0);
                place(s, to([*x, *y]), 0, palette, ground(under.map_or(Role::Ground, |g| g.0)), *dots, &mut items)?;
            }
            // Every drawing: a pose to a row, and all of them again at half their size in two.
            for (row, role) in [Role::Ground, Role::BiomeGrass, Role::BiomeDesert, Role::BiomeTundra].into_iter().enumerate() {
                let top = SHORE + 0.6 + 4.9 * row as f64;
                items.push(fill(sides(0.0, top, STRIP[0], top + 4.9)?, ground(role)));
                for (n, poses) in every.iter().enumerate() {
                    place(&poses[row], to([2.1 + 3.8 * n as f64, top + 4.4]), 0, palette, ground(role), *dots, &mut items)?;
                }
            }
            for (row, role) in [Role::BiomeGrass, Role::BiomeDesert].into_iter().enumerate() {
                let top = SHORE + 20.6 + 2.8 * row as f64;
                items.push(fill(sides(0.0, top, STRIP[0], top + 2.8)?, ground(role)));
                for (n, s) in every.iter().flat_map(|poses| &poses[2 * row..2 * row + 2]).enumerate() {
                    place(&halved(s)?, to([1.1 + 1.9 * n as f64, top + 2.5]), 0, palette, ground(role), *dots, &mut items)?;
                }
            }
        }
    }
    write(items, size, out, px)
}

/// The map with the creatures, for each look.
fn legends(theme: &Theme, looks: &[(Palette, Colour)], out: &str, px: f64) -> Result<(), Error> {
    let mut scene: Vec<(Symbol, f64, f64)> = LEGENDS.iter().map(|&(slot, nth, x, y)| Ok((symbol(theme, slot, nth)?, x, y))).collect::<Result<_, Error>>()?;
    // The wood round the warg, open where it stands.
    let mut rng = Stream::new("example.legends", Seed(2));
    let trees = (1..=4).map(|nth| symbol(theme, "tree.conifer.slender", nth)).collect::<Result<Vec<Symbol>, Error>>()?;
    for row in 0..9 {
        for k in 0..15 {
            let (x, y) = (0.9 + 0.84 * f64::from(k) + rng.range(-0.42, 0.42), 12.8 + 0.95 * f64::from(row) + rng.range(-0.3, 0.3));
            let (dx, dy) = ((x - 6.4) / 4.6, (y - 16.6) / 2.9);
            if dx * dx + dy * dy > 1.0 && y < 20.2 {
                scene.push((trees[(rng.next_u64() % 4) as usize].clone(), x, y));
            }
        }
    }
    scene.sort_by(|a, b| a.2.total_cmp(&b.2));
    let kinds = ["dragon", "golem", "cyclops", "watcher", "centaur", "warg", "mimic"];
    let all: Vec<Symbol> = kinds
        .iter()
        .flat_map(|kind| (1..=4).map(move |nth| halved(&symbol(theme, &format!("ornament.creature.{kind}"), nth)?)))
        .collect::<Result<_, Error>>()?;
    let sides = |x0: f64, y0: f64, x1: f64, y1: f64| [(x0, y0), (x0, y1), (x1, y1), (x1, y0)].map(|(x, y)| GridPoint::new(q(x), q(y))).to_vec();
    let one = 3.0 * (TOLD + SMALL + 2.0 * GAP);
    let size = [STRIP[0] + 2.0 * GAP, one * looks.len() as f64 + GAP];
    let mut items = Vec::new();
    for (k, (palette, dots)) in looks.iter().enumerate() {
        let print = palette::print(palette, &ItemId::new(format!("{}-print", palette.id))?)?;
        items.push(fill(shape(&[sides(0.0, one * k as f64, size[0], one * (k + 1) as f64 + GAP)])?, colour(palette, Role::Paper)));
        for (j, (palette, land)) in [(palette, Role::Ground), (palette, Role::BiomeGrass), (&print, Role::Ground)].into_iter().enumerate() {
            let y0 = GAP + one * k as f64 + j as f64 * (TOLD + GAP);
            let to = |[x, y]: [f64; 2]| GridPoint::new(q(GAP + x), q(y0 + y));
            let ground = colour(palette, land);
            items.push(fill(shape(&[sides(GAP, y0, GAP + STRIP[0], y0 + TOLD)])?, ground));
            // Drawn through its points with a pen that trembles, closed or not.
            let mut drawn = |through: &[[f64; 2]], rough: f64| -> Result<Vec<GridPoint>, Error> {
                let mut line: Vec<GridPoint> = Vec::new();
                for w in through.windows(2) {
                    line.extend(ridgeline(&mut rng, to(w[0]), to(w[1]), rough, 0.55, 4)?.into_iter().skip(usize::from(!line.is_empty())));
                }
                Ok(line)
            };
            let shore = drawn(&LAKE.iter().chain(LAKE.first()).copied().collect::<Vec<_>>(), 160.0)?;
            let road = drawn(&ROAD, 110.0)?;
            items.push(fill(shape(std::slice::from_ref(&shore))?, water(palette)));
            let pen = Hand { weight: 80.0, taper: 0.0, ..Hand::default() };
            items.push(fill(pen_line(&pen, &mut rng, &shore)?, colour(palette, Role::Ink)));
            // The road: ink, and the ground laid along its middle.
            for (weight, paint) in [(560.0, colour(palette, Role::Ink)), (400.0, ground)] {
                let pen = Hand { weight, taper: 0.0, variation: 0.1, ..Hand::default() };
                items.push(fill(pen_line(&pen, &mut rng, &road)?, paint));
            }
            for (s, x, y) in &scene {
                place(s, to([*x, *y]), 0, palette, ground, *dots, &mut items)?;
            }
        }
        for (j, land) in [Role::Ground, Role::BiomeGrass, Role::BiomeDesert].into_iter().enumerate() {
            let y0 = GAP + one * k as f64 + 3.0 * (TOLD + GAP) + j as f64 * (SMALL + GAP);
            let ground = colour(palette, land);
            items.push(fill(shape(&[sides(GAP, y0, GAP + STRIP[0], y0 + SMALL)])?, ground));
            for (n, s) in all.iter().enumerate() {
                let at = GridPoint::new(q(GAP + 2.6 + 4.5 * (n % 10) as f64), q(y0 + 5.0 + 5.1 * (n / 10) as f64));
                place(s, at, 0, palette, ground, *dots, &mut items)?;
            }
        }
    }
    write(items, size, out, px)
}

/// The map of an old landscape, for each look: on its land, on its grass and in its Print palette, each followed by every drawing in rows.
fn old(theme: &Theme, looks: &[(Palette, Colour)], out: &str, px: f64) -> Result<(), Error> {
    let mut scene: Vec<(Symbol, f64, f64)> = OLD.iter().map(|&(slot, nth, x, y)| Ok((symbol(theme, slot, nth)?, x, y))).collect::<Result<_, Error>>()?;
    scene.sort_by(|a, b| a.2.total_cmp(&b.2));
    let of = |slot: &str, n: usize| (1..=n).map(|nth| symbol(theme, slot, nth)).collect::<Result<Vec<Symbol>, Error>>();
    let corners = [of("ornament.corner.stepped", 2)?, of("ornament.corner.stepped.double", 2)?].concat();
    let kinds = [
        ("settlement.town.close", 4),
        ("settlement.village.close", 4),
        ("landmark.dam", 4),
        ("landmark.keep", 4),
        ("landmark.arches", 4),
        ("tree.pine", 4),
        ("terrain.mountain.low.fine", 6),
    ];
    let rows = kinds.iter().map(|&(slot, n)| of(slot, n)).collect::<Result<Vec<_>, Error>>()?;
    let one = AGED + ROWS + 2.0 * GAP;
    let size = [STRIP[0] + 2.0 * GAP, 3.0 * one * looks.len() as f64 + GAP];
    let sides = |x0: f64, y0: f64, x1: f64, y1: f64| shape(&[[(x0, y0), (x0, y1), (x1, y1), (x1, y0)].map(|(x, y)| GridPoint::new(q(x), q(y))).to_vec()]);
    let mut items = Vec::new();
    let mut rng = Stream::new("example.old", Seed(4));
    for (k, (palette, dots)) in looks.iter().enumerate() {
        let print = palette::print(palette, &ItemId::new(format!("{}-print", palette.id))?)?;
        let top = 3.0 * one * k as f64;
        items.push(fill(sides(0.0, top, size[0], top + 3.0 * one + GAP)?, colour(palette, Role::Paper)));
        for (j, (palette, land)) in [(palette, Role::Ground), (palette, Role::BiomeGrass), (&print, Role::Ground)].into_iter().enumerate() {
            let y0 = top + GAP + one * j as f64;
            let to = |[x, y]: [f64; 2]| GridPoint::new(q(GAP + x), q(y0 + y));
            let (ground, ink) = (colour(palette, land), colour(palette, Role::Ink));
            items.push(fill(sides(GAP, y0, GAP + STRIP[0], y0 + AGED)?, ground));
            let mut drawn = |through: &[[f64; 2]], rough: f64| -> Result<Vec<GridPoint>, Error> {
                let mut line: Vec<GridPoint> = Vec::new();
                for w in through.windows(2) {
                    line.extend(ridgeline(&mut rng, to(w[0]), to(w[1]), rough, 0.55, 4)?.into_iter().skip(usize::from(!line.is_empty())));
                }
                Ok(line)
            };
            let (river, below, road) = (drawn(&RIVER, 160.0)?, drawn(&BELOW, 160.0)?, drawn(&HIGHWAY, 110.0)?);
            let shore = drawn(&MERE.iter().chain(MERE.first()).copied().collect::<Vec<_>>(), 130.0)?;
            // The road, the water's edge, and the water over it.
            for (path, weight, paint) in [(&road, 520.0, ink), (&road, 370.0, ground), (&river, 560.0, ink), (&below, 900.0, ink), (&shore, 170.0, ink)] {
                let pen = Hand { weight, taper: 0.0, variation: 0.1, ..Hand::default() };
                items.push(fill(pen_line(&pen, &mut rng, path)?, paint));
            }
            items.push(fill(shape(std::slice::from_ref(&shore))?, water(palette)));
            for (path, weight) in [(&river, 390.0), (&below, 730.0)] {
                let pen = Hand { weight, taper: 0.0, variation: 0.1, ..Hand::default() };
                items.push(fill(pen_line(&pen, &mut rng, path)?, water(palette)));
            }
            for (s, x, y) in &scene {
                place(s, to([*x, *y]), 0, palette, ground, *dots, &mut items)?;
            }
            // The frame as the app draws it, as shares of its shorter side: a broad line and, on grass, a fine one inside it.
            let (double, side) = (land == Role::BiomeGrass, AGED - 2.0 * INSET);
            let (broad, space, fine, reach) = (0.0045 * side, 0.0045 * side, 0.0018 * side, 0.159 * side);
            for (from, wide) in [(0.0, broad)].into_iter().chain(double.then_some((broad + space, fine))) {
                let (x0, y1, x1, y2) = (GAP + INSET + from, y0 + INSET + from, GAP + STRIP[0] - INSET - from, y0 + AGED - INSET - from);
                let (a, b, c, d) = (GAP + INSET + reach, GAP + STRIP[0] - INSET - reach, y0 + INSET + reach, y0 + AGED - INSET - reach);
                for [x0, y0, x1, y1] in [[a, y1, b, y1 + wide], [a, y2 - wide, b, y2], [x0, c, x0 + wide, d], [x1 - wide, c, x1, d]] {
                    items.push(fill(sides(x0, y0, x1, y1)?, ink));
                }
            }
            let (x0, y1, x1, y2) = (INSET + broad / 2.0, INSET + broad / 2.0, STRIP[0] - INSET - broad / 2.0, AGED - INSET - broad / 2.0);
            for (quarters, at) in [[x0, y2], [x0, y1], [x1, y1], [x1, y2]].into_iter().enumerate() {
                let corner = &corners[2 * usize::from(double) + quarters / 2];
                // As far along each side as the frame asks of an ornament.
                let far = corner.parts().iter().filter_map(|p| match &p.geometry {
                    Geometry::Fill(r) => r.bounds().map(|b| b.max().x - corner.anchor().x),
                    Geometry::Line(_) => None,
                });
                let far = far.max().ok_or("a corner with nothing in it")?;
                let wide = (0.15 * side * 1024.0 * corner.size().x as f64 / far as f64) as i64;
                let info = SymbolInfo { default_size: wide, ..corner.info().clone() };
                let corner = Symbol::new(info, corner.size(), corner.anchor(), corner.footprint().clone(), corner.parts().to_vec())?;
                place(&corner, to(at), quarters, palette, ground, *dots, &mut items)?;
            }
            // Every drawing, in five rows.
            let y0 = y0 + AGED + GAP;
            items.push(fill(sides(GAP, y0, GAP + STRIP[0], y0 + ROWS)?, ground));
            for (row, kinds) in [&rows[..1], &rows[1..2], &rows[2..4], &rows[4..6], &rows[6..]].into_iter().enumerate() {
                let drawings: Vec<&Symbol> = kinds.iter().flatten().collect();
                let step = STRIP[0] / drawings.len() as f64;
                for (n, s) in drawings.into_iter().enumerate() {
                    let at = GridPoint::new(q(GAP + step * (n as f64 + 0.5)), q(y0 + 4.6 * (row as f64 + 1.0) + 0.5));
                    place(s, at, 0, palette, ground, *dots, &mut items)?;
                }
            }
        }
    }
    write(items, size, out, px)
}

/// The point `turn` round a circle of radius 1.
fn turned(turn: f64) -> [f64; 2] {
    let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(turn);
    [c, s]
}

fn main() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [id, out, rest @ ..] = args.as_slice() else { return Err("vale_map <theme> <out.png> [pixels per map unit]".into()) };
    let px: f64 = rest.first().map_or(Ok(32.0), |s| s.parse())?;
    let repo = Repo::here()?;
    let theme = generators::theme(&repo, id)?;
    let palettes = palette::load(&repo, id)?;
    let looks: Vec<(Palette, Colour)> = if palettes.looks.is_empty() {
        let p = theme.palette.clone().ok_or("the theme has no palette")?;
        vec![(p, Colour([0, 0, 0, 255]))]
    } else {
        pencil_sheet::looks(&palettes)?.into_iter().map(|l| (l.palette, l.dots)).collect()
    };
    let clusters = match rest.get(1).map(String::as_str) {
        None => false,
        Some("clusters") => true,
        Some("monsters") => return at_sea(&theme, &looks, out, px),
        Some("woods") => return woods(&theme, &looks, out, px),
        Some("land") => return on_land(&theme, &looks, out, px),
        Some("creatures") => return legends(&theme, &looks, out, px),
        Some("old") => return old(&theme, &looks, out, px),
        Some(other) => return Err(format!("no map called {other}").into()),
    };
    let mut scene: Vec<(Symbol, f64, f64)> =
        if clusters { CLUSTERS } else { SCENE }.iter().map(|&(slot, seed, x, y)| Ok((symbol(&theme, slot, seed)?, x, y))).collect::<Result<_, Error>>()?;
    scene.sort_by(|a, b| a.2.total_cmp(&b.2));
    let corner = if clusters { Some(symbol(&theme, "ornament.corner", 1)?) } else { None };
    let strips = 2 * looks.len();
    let size = [STRIP[0] + 2.0 * GAP, strips as f64 * (STRIP[1] + GAP) + GAP];
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
        shape(&[vec![GridPoint::new(q(x0), q(y0)), GridPoint::new(q(x0), q(y1)), GridPoint::new(q(x1), q(y1)), GridPoint::new(q(x1), q(y0))]])
    };
    let mut items = Vec::new();
    let top = |k: usize| 2.0 * k as f64 * (STRIP[1] + GAP);
    for (k, (palette, _)) in looks.iter().enumerate() {
        items.push(fill(rect(0.0, top(k), size[0], size[1])?, colour(palette, Role::Paper)));
    }
    for (k, (palette, dots)) in looks.iter().enumerate() {
        for (j, land) in [Role::Ground, Role::BiomeGrass].into_iter().enumerate() {
            let y0 = top(k) + GAP + j as f64 * (STRIP[1] + GAP);
            let ground = colour(palette, land);
            items.push(fill(rect(GAP - 0.05, y0 - 0.05, GAP + STRIP[0] + 0.05, y0 + STRIP[1] + 0.05)?, colour(palette, Role::Ink)));
            items.push(fill(rect(GAP, y0, GAP + STRIP[0], y0 + STRIP[1])?, ground));
            for (s, x, y) in &scene {
                place(s, GridPoint::new(q(GAP + x), q(y0 + y)), 0, palette, ground, *dots, &mut items)?;
            }
            if let Some(corner) = &corner {
                let (x0, y0, x1, y1) = (GAP + INSET, y0 + INSET, GAP + STRIP[0] - INSET, y0 + STRIP[1] - INSET);
                let (near, far) = (3.0, 0.05);
                for (a, b, c, d) in [
                    (x0 + near, y0, x1 - near, y0 + far),
                    (x0 + near, y1 - far, x1 - near, y1),
                    (x0, y0 + near, x0 + far, y1 - near),
                    (x1 - far, y0 + near, x1, y1 - near),
                ] {
                    items.push(fill(rect(a, b, c, d)?, colour(palette, Role::Ink)));
                }
                for (quarters, (x, y)) in [(x0, y1), (x0, y0), (x1, y0), (x1, y1)].into_iter().enumerate() {
                    place(corner, GridPoint::new(q(x), q(y)), quarters, palette, ground, *dots, &mut items)?;
                }
            }
        }
    }
    write(items, size, out, px)
}
