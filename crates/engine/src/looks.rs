//! The development looks: one flat look per map kind, which the editor, the CLI and the MCP server
//! draw with until looks are loaded from packs (roadmap P1). Plain fills only, chosen for this
//! project (our own work, no source); provisional, and named so in every interface that shows a
//! look's name.
//!
//! Beside them, the built-in development pack ([`development_pack`]): a few paper presets for
//! `paper.set` and the three development brushes of the P1 plan §2.2 for `brush.stroke`, which
//! every session the editor, the CLI and the MCP server open loads, so each of them can give a map
//! a paper and paint marks (AGENTS.md rule 14). Our own values, provisional like the looks: the
//! brushes are tuned at the look check, and replaced by World Parchment's when that pack exists.
//!
//! The development pack is frozen per version (CO2 plan §2.1): maps do not record which pack a
//! brush came from, so a shipped version's content never changes. A change to any of its files
//! bumps its `version` and records the new content hash beside the old ones
//! (`tools/it::packs::built_in_packs_keep_their_content_hash`); a new brush version ships beside
//! the old one.
//!
//! Beside it, the built-in **`shores`** pack ([`shores_pack`], CO2 plan §2.2): three land tips,
//! `land-beach`, `land-ragged` and `land-rocky`, each `land-rough`'s hand and body with only its
//! one rough edge term changed, so one gesture stores the same outline whatever its tip. A pack of
//! its own, so the development pack's content (and its hash, which saved maps' papers name, #408)
//! stays as it is; frozen per version the same way. Our own values (no source), chosen on the tips
//! sheet; [`shores_pack`] says what each is and why.

use std::sync::{Arc, OnceLock};

use fantasymapcraft_doc::{Map, MapKind};
use fantasymapcraft_pack::{Look, Pack, PackLimits, read_look};

use crate::error::ToolError;

const WORLD: &str = r##"
id = "development"
name = "Development (flat colours)"
mode = "world"

[styles."world.paper"]
fill = "#f0e6d0"

[styles."world.land"]
fill = "#d8c49a"
ink = "#3b2f22"
water_line = { distance = 1.5, width = 0.15 }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"
"##;

const CITY: &str = r##"
id = "development"
name = "Development (flat colours)"
mode = "city"

[styles."city.paper"]
fill = "#efe8da"

[styles."city.ground"]
fill = "#d9cfb8"
ink = "#3b2f22"

[styles."city.water"]
fill = "#a3bcc4"
"##;

const BATTLE: &str = r##"
id = "development"
name = "Development (flat colours)"
mode = "battle"

[styles."battle.ground"]
fill = "#c9c2b2"

[styles."battle.floors"]
fill = "#e4ddcc"

[styles."battle.walls"]
ink = "#2e2a24"
"##;

/// Which look a new map of a kind is given as its own (R7 B0): a host registers it
/// ([`crate::Registry::register_new_look`]), and `map.new` stores it with the map, with the packs the map is drawn from,
/// each pinned to its newest loaded version, so maps made before keep the host's look they were drawn in. `None`: the
/// map names no look, and is drawn in the host's.
pub type NewLook = fn(MapKind) -> Option<OwnLook>;

/// A look by its pack's and its own id, and the packs a map drawn in it takes from.
#[derive(Clone, Copy, Debug)]
pub struct OwnLook {
    pub pack: &'static str,
    pub look: &'static str,
    /// The packs that fill what the look's has not, in this order ([`fantasymapcraft_doc::MapLook::filled_from`]); one
    /// not loaded is left out.
    pub filled_from: &'static [&'static str],
    /// The packs its brushes come from, pinned too; one not loaded is left out.
    pub brushes: &'static [&'static str],
}

/// The look `map` is drawn in: the one it names (`derive::map_look`); the program's own flat colours, for a map whose look
/// is not here, which every list then says; or the host's `host`, for a map that names none.
pub fn drawn<'a>(map: Option<&Map>, packs: &'a [Arc<Pack>], host: Option<&'a Look>) -> Option<&'a Look> {
    let Some(map) = map.filter(|m| m.look().uniform_look().is_some()) else { return host };
    fantasymapcraft_derive::map_look(map, packs).or_else(|| plain(map.kind())).or(host)
}

/// [`development`] by the name a map is told to be shown in, read once.
fn plain(kind: MapKind) -> Option<&'static Look> {
    static WORLD_LOOK: OnceLock<Option<Look>> = OnceLock::new();
    static CITY_LOOK: OnceLock<Option<Look>> = OnceLock::new();
    static BATTLE_LOOK: OnceLock<Option<Look>> = OnceLock::new();
    let read = match kind {
        MapKind::World => &WORLD_LOOK,
        MapKind::City => &CITY_LOOK,
        MapKind::Battle => &BATTLE_LOOK,
    };
    read.get_or_init(|| development(kind).ok().map(|look| Look { name: "plain colours".to_owned(), ..look })).as_ref()
}

/// The development look for maps of `kind`.
pub fn development(kind: MapKind) -> Result<Look, ToolError> {
    let text = match kind {
        MapKind::World => WORLD,
        MapKind::City => CITY,
        MapKind::Battle => BATTLE,
    };
    read_look(text.as_bytes(), &PackLimits::default()).map_err(|e| ToolError::from_explain(&e))
}

/// The development pack's id, as `paper.set` names it.
pub const DEVELOPMENT_PACK: &str = "development";

const PACK_MANIFEST: &str = r#"
format = 1
id = "development"
version = 4
name = "Development (built in)"
licence = "MIT OR Apache-2.0"
modes = ["world", "city"]
"#;

const PLAIN: &str = r#"
id = "plain"
name = "Plain sheet"
recipe_version = 10

[params]
age = 0.0
edge_jaggedness = 0.0
edge_wear = 0.0
stains = 0.0
foxing = 0.0
burn = 0.0
tint = 0.1
grain = 0.2
folds = { cols = 0, rows = 0 }
"#;

const AGED: &str = r#"
id = "aged"
name = "Aged sheet"
recipe_version = 10

[params]
age = 0.6
edge_jaggedness = 0.35
edge_wear = 0.3
stains = 0.2
foxing = 0.15
burn = 0.0
tint = 0.4
grain = 0.5
folds = { cols = 1, rows = 1 }
"#;

const ROLLED: &str = r#"
id = "rolled"
name = "Rolled sheet"
recipe_version = 10

[params]
age = 0.4
edge_jaggedness = 0.25
edge_wear = 0.2
stains = 0.1
foxing = 0.05
burn = 0.0
tint = 0.3
grain = 0.4
folds = { cols = 0, rows = 0 }

[roll]
turns = 0.8
looseness = 0.5
taper = 0.0
skew = 0.0
waviness = 0.2
corner_curl = 0.1
end_flare = [0.1, 0.1]
edges = { top = true, bottom = true, left = false, right = false }
"#;

const SOLID_ROUGH: &str = r#"
format = 1
id = "solid-rough"
version = 1
name = "Solid rough (development)"
kind = "mark"
compose = "layer"

[hand]
# No dejitter, stabiliser or prediction_ms: every device keeps its own defaults
# (stroke::DeviceDefaults), by brush::hand's rule.

[hand.mouse]
# Speed over 4,096 screen pixels per second → pressure: faster is lighter.
speed_to_pressure = { points = [[0.0, 1.0], [0.3, 0.7], [1.0, 0.45]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }

[[dynamics]]
input = "pressure"
output = "size"
curve = { points = [[0.0, 0.35], [1.0, 1.0]] }

[body]
nib = "round"
size = { px = 6.0 }
min_size_ratio = 0.3
end_taper = { length = { px = 12.0 } }

[[edge]]
rough = { amp = { px = 0.8 }, scale = { px = 6.0 }, octaves = 3, style = "ragged" }

[lattice]
cells_across = 6

[deposit]
levels = [{ threshold = 0.1, tone = 1.0 }]

[budget]
max_vertices_per_mu = 65536
max_cells = 4096
max_instances = 0
"#;

const DRY: &str = r#"
format = 1
id = "dry"
version = 1
name = "Dry (development)"
kind = "mark"
compose = "layer"

[hand]
# No dejitter, stabiliser or prediction_ms: every device keeps its own defaults
# (stroke::DeviceDefaults), by brush::hand's rule.

[hand.mouse]
# Speed over 4,096 screen pixels per second → pressure: faster is lighter.
speed_to_pressure = { points = [[0.0, 1.0], [0.3, 0.7], [1.0, 0.45]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }

[[dynamics]]
input = "pressure"
output = "size"
curve = { points = [[0.0, 0.5], [1.0, 1.0]] }

[[dynamics]]
input = "pressure"
output = "load"
curve = { points = [[0.0, 0.4], [1.0, 1.0]] }

[body]
nib = "round"
size = { px = 14.0 }
min_size_ratio = 0.4
# No end taper (D80): on top of the mouse's out-taper it took the end below the out-taper's
# round end, a narrower stub (the "shoelace tip").
end_taper = { length = { px = 0.0 } }

[[edge]]
rough = { amp = { px = 0.5 }, scale = { px = 4.0 }, octaves = 2, style = "smooth" }

[lattice]
cells_across = 10

[deposit]
terms = [
    { tooth = { strength = 0.6, scale = { px = 3.0 } } },
    { run_dry = { length = { px = 600.0 } } },
    { bristles = { count = 12, wander = 0.3 } },
]
levels = [{ threshold = 0.25, tone = 0.35 }, { threshold = 0.55, tone = 0.7 }]

[budget]
max_vertices_per_mu = 65536
max_cells = 4096
max_instances = 0
"#;

const LAND_ROUGH: &str = r#"
format = 1
id = "land-rough"
version = 1
name = "Land rough (development)"
kind = "region"
compose = "unite"

[hand]
# No dejitter, stabiliser or prediction_ms: every device keeps its own defaults
# (stroke::DeviceDefaults), by brush::hand's rule.

[hand.mouse]
# Land draws at a set width (D60): a mouse's speed does not change the pressure
# (brush::hand::speed_sets_pressure is false). The tapers scale only the pressure, and no
# dynamics map pressure to size, so land keeps its set width to both ends: a pressure → size
# map turned the tapers into a bead at each end (D74).
speed_to_pressure = { points = [[0.0, 1.0], [1.0, 1.0]] }
taper_in = { px = 24.0 }
taper_out = { px = 24.0 }

[body]
nib = "round"
size = { px = 40.0 }
min_size_ratio = 0.25
# No end taper: on top of the mouse's out-taper it took the end below the smallest size,
# a thin stub with a round cap (the "knob" of D60).
end_taper = { length = { px = 0.0 } }

[[edge]]
rough = { amp = { px = 4.0 }, scale = { px = 28.0 }, octaves = 4, style = "rocky" }

[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#;

/// The built-in development pack: paper presets `plain`, `aged` and `rolled` for World and City
/// maps, and the three development brushes of the P1 plan §2.2, `solid-rough` and `dry` (marks)
/// and `land-rough` (land) (see the [module](self) docs). Its names style (`names.default`, one
/// theme per mode) has its World halo in the look's `paper` colour, not `ground`: a World look's
/// ground is its land (World Parchment's is), so a ground halo over the sea was a patch of land;
/// the paper is the sheet's own colour (in World Parchment lighter than both land and sea), so the
/// halo reads as a glow of the sheet on land and sea alike (D166 J7b). City keeps `ground` (City
/// has no paper role). Looks without a palette take the pack's own `names` palettes.
pub fn development_pack() -> Result<Pack, ToolError> {
    let references = crate::fonts::references().map_err(|e| ToolError::from_explain(&e))?;
    let fonts = references
        .iter()
        .map(|font| {
            let sha = font.sha256.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
            format!("{{ family = \"{}\", version = \"{}\", sha256 = [{sha}] }}", font.family, font.version)
        })
        .collect::<Vec<_>>()
        .join(",");
    let fonts = format!("[{fonts}]");
    // One names style per mode, each haloed in its mode's lightest ground: World's paper (a World
    // look's `ground` is its land), City's ground (City has no paper role).
    // Scale the em with the new-map extent: 7/256 of its full width gives
    // Source Serif capitals about 15 pixels at 800 pixels; keep the halo at 0.1 em.
    let names_size = f64::from(crate::tools::map::DEFAULT_HALF_EXTENT_MU) * 2.0 * 7.0 / 256.0;
    let theme = |mode: &str, halo: &str, size: f64| {
        format!(
            r#"id = "names-{mode}"
name = "Development names"
modes = ["{mode}"]
[texts."names.default"]
fonts = {fonts}
size = {size}
case = "preserve"
spacing = 0.0
fill = "ink"
halo = "{halo}"
halo_width = {halo_width}
"#,
            halo_width = size / 10.0,
        )
    };
    let palette = |mode: &str, halo: &str| {
        format!(
            r##"id = "names-{mode}"
name = "Development names"
mode = "{mode}"
[roles]
ink = "#3b2f22"
{halo} = "#f0e6d0"
[print]
ink = {{ grey = 20 }}
{halo} = {{ grey = 240 }}
"##
        )
    };
    let (world_theme, city_theme) = (theme("world", "paper", names_size), theme("city", "ground", names_size));
    let world_palette = palette("world", "paper");
    let city_palette = palette("city", "ground");
    let files: [(&str, &[u8]); 11] = [
        ("themes/names-world.toml", world_theme.as_bytes()),
        ("themes/names-city.toml", city_theme.as_bytes()),
        ("palettes/names-world.toml", world_palette.as_bytes()),
        ("palettes/names-city.toml", city_palette.as_bytes()),
        ("pack.toml", PACK_MANIFEST.as_bytes()),
        ("papers/plain.toml", PLAIN.as_bytes()),
        ("papers/aged.toml", AGED.as_bytes()),
        ("papers/rolled.toml", ROLLED.as_bytes()),
        ("brushes/solid-rough.toml", SOLID_ROUGH.as_bytes()),
        ("brushes/dry.toml", DRY.as_bytes()),
        ("brushes/land-rough.toml", LAND_ROUGH.as_bytes()),
    ];
    Pack::load(&files, &PackLimits::default()).map_err(|e| ToolError::from_explain(&e))
}

/// The id of the pack of brushes, papers and plain letters every new map names (`packs/basics/`, loaded by the hosts).
pub const BASICS_PACK: &str = "basics";

/// What a map keeps of `pack`'s name, for whoever opens it without the pack ([`fantasymapcraft_doc::PackRef::name`]): its own word for itself, where
/// others made it. The app's own packs are known by their ids.
pub fn told_name(pack: &Pack) -> Option<String> {
    (!pack.is_ours()).then(|| pack.manifest().name.clone())
}

/// Whether the pack `id` is one from development that `map` is given nothing more from: a map that names [`BASICS_PACK`] and not it.
/// A pack a map names has to be kept for as long as maps are read, and `basics` has what these are chosen for. A map from before
/// names `basics` nowhere and goes on as it was; what is drawn already is found in whatever pack has it.
pub fn left_behind(map: &Map, id: &str) -> bool {
    let names = |pack: &str| map.packs().iter().any(|r| r.id.as_str() == pack);
    [DEVELOPMENT_PACK, SHORES_PACK].contains(&id) && names(BASICS_PACK) && !names(id)
}

/// The refusal of a new stroke or shore with `brush`, which only a pack [`left_behind`] has: it names the brushes `map` takes.
pub fn brush_left_behind(map: &Map, packs: &[Arc<Pack>], brush: &str) -> ToolError {
    let taken = packs.iter().filter(|p| !left_behind(map, p.manifest().id.as_str()));
    let ids: std::collections::BTreeSet<&str> = taken.flat_map(|p| p.brushes()).map(|b| b.id.as_str()).collect();
    let literal = |s: &str| fantasymapcraft_base::Arg::Literal(s.to_owned());
    let ids = ids.into_iter().collect::<Vec<_>>().join(", ");
    let detail = fantasymapcraft_base::Message::new(
        "The brush {brush} is one from development, for the maps that name its package. The brushes this map takes are {brushes}.",
    );
    ToolError::BadParams { detail: detail.with("brush", literal(brush)).with("brushes", literal(&ids)) }
}

/// The `shores` pack's id.
pub const SHORES_PACK: &str = "shores";

const SHORES_MANIFEST: &str = r#"
format = 1
id = "shores"
version = 1
name = "Shores (built in)"
licence = "MIT OR Apache-2.0"
modes = ["world"]
"#;

/// A land tip: `land-rough`'s hand and body (the values of [`LAND_ROUGH`]'s, so the same gesture
/// stores the same outline) with its own id, name and one rough edge term.
fn shore_tip(id: &str, name: &str, rough: &str) -> String {
    format!(
        r#"
format = 1
id = "{id}"
version = 1
name = "{name}"
kind = "region"
compose = "unite"

[hand]
# No dejitter, stabiliser or prediction_ms: every device keeps its own defaults
# (stroke::DeviceDefaults), by brush::hand's rule.

[hand.mouse]
# Land draws at a set width (D60): land-rough's hand, unchanged.
speed_to_pressure = {{ points = [[0.0, 1.0], [1.0, 1.0]] }}
taper_in = {{ px = 24.0 }}
taper_out = {{ px = 24.0 }}

[body]
nib = "round"
size = {{ px = 40.0 }}
min_size_ratio = 0.25
end_taper = {{ length = {{ px = 0.0 }} }}

[[edge]]
rough = {rough}

[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#
    )
}

/// The built-in `shores` pack, version 1 (CO2 plan §2.2): three land tips that differ from
/// `land-rough` only in their rough edge term (see the [module](self) docs).
///
/// - **`land-beach`**, "Beach shore": smooth value noise, 3 px high over a 64 px first cell, three
///   octaves: long, low swells with no small notches. Measured on one body (`region/it::character`'s
///   stray, the area between coast and body over the body's perimeter), it strayed about three
///   fifths as far as Rocky (0.72 px against 1.20) and was hardly longer than the body; it
///   samples about a third as often (its finest cell is coarse).
/// - **`land-ragged`**, "Ragged shore": ragged noise (each octave three quarters of the one
///   before, so the fine octaves carry more), 4 px high over a 24 px first cell, four octaves: a
///   torn, finely notched coast that keeps closer to the body than Rocky's but is as much longer
///   than it, so it crinkles more for how far it strays. Its finest cell is 3 px against Rocky's
///   3.5 px: about a sixth more samples (3.5 ÷ 3; measured 1.16–1.18×), inside the 1.25× cost
///   guard (CO2 plan §7).
/// - **`land-rocky`**, "Rocky shore": `land-rough`'s term, unchanged (ridged noise, 4 px over
///   28 px, four octaves): crags and headlands, today's land.
///
/// The terms are repeated in `region/it::character` (which measures them);
/// `engine/it::looks::every_tip_is_land_rough_but_for_its_edge` holds the two copies equal and
/// every tip to `land-rough` but for its edge.
pub fn shores_pack() -> Result<Pack, ToolError> {
    let beach = shore_tip("land-beach", "Beach shore", r#"{ amp = { px = 3.0 }, scale = { px = 64.0 }, octaves = 3, style = "smooth" }"#);
    let ragged = shore_tip("land-ragged", "Ragged shore", r#"{ amp = { px = 4.0 }, scale = { px = 24.0 }, octaves = 4, style = "ragged" }"#);
    let rocky = shore_tip("land-rocky", "Rocky shore", r#"{ amp = { px = 4.0 }, scale = { px = 28.0 }, octaves = 4, style = "rocky" }"#);
    let files: [(&str, &[u8]); 4] = [
        ("pack.toml", SHORES_MANIFEST.as_bytes()),
        ("brushes/land-beach.toml", beach.as_bytes()),
        ("brushes/land-ragged.toml", ragged.as_bytes()),
        ("brushes/land-rocky.toml", rocky.as_bytes()),
    ];
    Pack::load(&files, &PackLimits::default()).map_err(|e| ToolError::from_explain(&e))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_kind_has_a_development_look_of_its_own_mode() {
        for kind in [super::MapKind::World, super::MapKind::City, super::MapKind::Battle] {
            let look = super::development(kind).unwrap();
            assert_eq!(look.mode, crate::tx::mode_of(kind));
        }
    }

    #[test]
    fn development_brushes_leave_every_device_its_own_hand_defaults() {
        let pack = super::development_pack().unwrap();
        for id in ["solid-rough", "dry", "land-rough"] {
            let hand = &pack.brush(id).unwrap().hand;
            assert_eq!((hand.dejitter, hand.stabiliser, hand.prediction_ms), (None, None, None), "{id}");
        }
    }
}
