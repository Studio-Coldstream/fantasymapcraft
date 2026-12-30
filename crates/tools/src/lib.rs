//! Commands at rank 75, assembled with the engine's existing commands.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod battle;
pub mod battle_describe;
pub mod biome;
pub mod cave;
pub mod copy_paste;
pub mod crop;
pub mod dress;
mod dress_names;
mod dress_roads;
pub mod erase;
pub mod facing;
pub mod finish;
pub mod houses;
pub mod interact;
pub mod joins;
pub mod junction;
pub mod label;
pub mod label_along;
pub mod label_arrange;
pub mod land;
pub mod layer;
pub mod line;
pub mod line_restyle;
pub mod look;
pub mod map_distance;
pub mod map_ground;
pub mod map_scale;
pub mod measure;
pub mod object;
mod object_bounds;
pub mod object_edit;
mod object_settings;
pub mod packs;
pub mod palette;
pub mod paper;
pub mod preview;
pub mod realm;
pub mod reference;
pub mod river;
pub mod room_carry;
pub mod room_numbers;
pub mod rooms;
pub mod route;
pub mod scatter;
pub mod shelf;
pub mod surface;
pub mod symbol;
pub mod symbol_list;
mod take;
pub mod title_borders;
pub mod to_layer;
pub mod transform;
pub mod travel_grid;
pub mod walls;
mod wanting;
pub mod world;

use fantasymapcraft_engine::{Registry, RegistryError, tool::Area};

/// All commands, checked by the engine's registry, with the fills that adapt as its dependents.
/// New areas register in sorted order.
pub fn registry() -> Result<Registry, RegistryError> {
    let mut registry = Registry::with_all_tools()?;
    registry.register(Area::Battle, cave::SPECS)?;
    registry.register(Area::Battle, room_numbers::SPECS)?;
    registry.register(Area::Battle, battle_describe::SPECS)?;
    registry.register(Area::Battle, rooms::SPECS)?;
    registry.register(Area::Battle, room_carry::SPECS)?;
    registry.register(Area::Biome, biome::SPECS)?;
    registry.register(Area::Finish, finish::SPECS)?;
    registry.register(Area::Finish, title_borders::SPECS)?;
    registry.register(Area::Finish, travel_grid::SPECS)?;
    registry.register(Area::Houses, houses::SPECS)?;
    registry.register(Area::Junction, junction::SPECS)?;
    registry.register(Area::Label, label::SPECS)?;
    registry.register(Area::Label, label_arrange::SPECS)?;
    registry.register(Area::Land, land::SPECS)?;
    registry.register(Area::Layer, layer::SPECS)?;
    registry.register(Area::Look, look::SPECS)?;
    registry.register(Area::Look, palette::SPECS)?;
    registry.register(Area::Map, crop::SPECS)?;
    registry.register(Area::Map, map_distance::SPECS)?;
    registry.register(Area::Map, map_ground::SPECS)?;
    registry.register(Area::Map, map_scale::SPECS)?;
    registry.register(Area::Map, measure::SPECS)?;
    registry.register(Area::Object, copy_paste::SPECS)?;
    registry.register(Area::Object, erase::SPECS)?;
    registry.register(Area::Object, object::SPECS)?;
    registry.register(Area::Object, object_edit::SPECS)?;
    registry.register(Area::Object, symbol::RESTYLE_SPECS)?;
    registry.register(Area::Object, to_layer::SPECS)?;
    registry.register(Area::Object, transform::SPECS)?;
    registry.register(Area::Paper, paper::SPECS)?;
    registry.register(Area::Paper, reference::SPECS)?;
    registry.register(Area::Realm, realm::SPECS)?;
    registry.register(Area::River, river::SPECS)?;
    registry.register(Area::Route, route::SPECS)?;
    registry.register(Area::Route, line_restyle::SPECS)?;
    registry.register(Area::Scatter, scatter::SPECS)?;
    registry.register(Area::Surface, surface::SPECS)?;
    registry.register(Area::Surface, surface::paint::SPECS)?;
    registry.register(Area::Surface, surface::pier::SPECS)?;
    registry.register(Area::Symbol, battle::SPECS)?;
    registry.register(Area::Symbol, symbol::SPECS)?;
    registry.register(Area::Symbol, symbol_list::SPECS)?;
    registry.register(Area::World, dress::SPECS)?;
    registry.register(Area::Walls, walls::SPECS)?;
    registry.register(Area::World, world::SPECS)?;
    registry.register_new_look(packs::new_look);
    // Fills that adapt, the towers and gates of a town's walls and the houses of its rows re-arrange as the edits
    // that move what they read commit (R5 AD1a, R6 C4, C5).
    registry.register_dependents(houses::adapt::dependents());
    Ok(registry)
}

/// Faces installed by hosts, parsed once per process. Invalid inputs leave labels with NoFonts.
pub fn host_fonts() -> &'static fantasymapcraft_derive::Fonts {
    static FONTS: std::sync::OnceLock<fantasymapcraft_derive::Fonts> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = fantasymapcraft_derive::Fonts::new();
        for face in fantasymapcraft_platform::LABEL_FONTS {
            let sha = fantasymapcraft_pack::Sha256::of(face.bytes).0;
            let hex = sha.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let Ok(version) = fantasymapcraft_pack::ItemId::new(format!("sha256.{}", &hex[..32])) else {
                return fantasymapcraft_derive::Fonts::new();
            };
            if fonts.add_static(&format!("{} {}", face.family, face.style), version, face.bytes).is_err() {
                return fantasymapcraft_derive::Fonts::new();
            }
        }
        fonts
    })
}

/// Put each externally tagged choice's explanation beside its field. Schemars puts variant
/// comments on the wrapper; MCP clients looking at the field should get the same explanation.
fn describe_variant_fields(schema: &mut schemars::Schema) {
    for variant in schema.get_mut("oneOf").and_then(serde_json::Value::as_array_mut).into_iter().flatten() {
        if variant.get("properties").and_then(serde_json::Value::as_object).is_none_or(|fields| fields.len() != 1) {
            continue;
        }
        let description = variant.as_object_mut().and_then(|object| object.remove("description"));
        if let Some(description) = description
            && let Some(field) = variant
                .get_mut("properties")
                .and_then(serde_json::Value::as_object_mut)
                .and_then(|fields| fields.values_mut().next())
                .and_then(serde_json::Value::as_object_mut)
        {
            field.insert("description".into(), description);
        }
    }
}
