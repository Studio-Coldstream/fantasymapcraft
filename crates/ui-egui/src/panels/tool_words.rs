//! What the tray calls a layer's tools, in the window's own words, and what each does for the person: a tool's button is
//! named by the first and described by the second (rule 21). The command it runs is `Node::author_id`, for tests and
//! scripts, which a screen reader does not read.

use egui::accesskit::Node;
use fantasymapcraft_doc::{CoreKind, MapKind};

use crate::app::Editor;
use crate::canvas::steps::StepsKind;
use crate::i18n::{tr, trc};

impl Editor {
    /// The tray's name for the tool that runs `id`, and what it does; `None`: the command's own title and summary say it.
    pub(crate) fn tool_words(&self, id: &str) -> Option<(&'static str, &'static str)> {
        self.tool_words_in(self.active_core(), id)
    }

    /// What the active layer's tool `id` is taken to do, for a menu, where a bare name does not say that something is about to be done.
    pub(crate) fn tool_does(&self, id: &str) -> Option<&'static str> {
        let city = self.kind() == Some(MapKind::City);
        Some(match id {
            "symbol.place" => tr("Place symbols"),
            "scatter.fill" => tr("Fill an area with symbols"),
            "world.generate" => tr("Generate land"),
            "world.dress" => tr("Decorate the land"),
            "land.fill_polygon" => tr("Draw land by points"),
            "land.outline" if self.outlines_lakes(self.active_core()) => tr("Draw a lake"),
            "land.outline" => tr("Draw land by its outline"),
            "route.draw" if city => tr("Draw a street"),
            "route.draw" => tr("Draw a road"),
            "river.draw" => tr("Draw a river by points"),
            "realm.draw" => tr("Draw a realm"),
            "surface.draw" if self.active_core() == Some(CoreKind::BattleWater) => tr("Draw a pool"),
            "surface.draw" => tr("Draw an area"),
            "surface.pier" => tr("Build a pier"),
            "houses.row" => tr("Build houses along a street"),
            "walls.draw" | "battle.wall" => tr("Draw a wall"),
            "battle.room" => tr("Draw a room"),
            "battle.cave" => tr("Dig a cave"),
            "battle.opening" => tr("Put in a door or window"),
            "symbol.table_set" => tr("Place a table"),
            "label.add" if self.writes_notes() => tr("Write a note"),
            "label.add" => tr("Write a name"),
            "battle.number_rooms" => tr("Number the rooms"),
            // The others' names say what is done, or name what is set.
            _ => return self.tool_words(id).map(|(name, _)| name),
        })
    }

    /// [`Editor::tool_words`] as the tray of `layer` has them.
    pub(super) fn tool_words_in(&self, layer: Option<CoreKind>, id: &str) -> Option<(&'static str, &'static str)> {
        let city = self.kind() == Some(MapKind::City);
        Some(match id {
            "symbol.place" => (tr("Symbols"), tr("Places symbols, chosen in the side panel.")),
            "scatter.fill" => (tr("Fill with symbols"), tr("Fills an area with symbols.")),
            "world.generate" => (tr("Generate"), tr("Makes land for the map, to keep or discard.")),
            "world.dress" => (tr("Decorate"), tr("Adds rivers, mountains, forests, towns, names and roads to the land, to keep or discard.")),
            "land.fill_polygon" => (tr("Land by points"), tr("Fills the shape of the points you place with land.")),
            "land.outline" if self.outlines_lakes(layer) => (tr("Lake"), tr("Makes a lake from a rough shape.")),
            "land.outline" => (tr("Outline to land"), tr("Makes land with a natural coast from a rough shape.")),
            "route.draw" => (self.steps_name(StepsKind::Road), if city { tr("Draws a street.") } else { tr("Draws a road, a trail or a sea route.") }),
            "river.draw" => (tr("River by points"), tr("Winds a river along the points you place.")),
            "realm.draw" => (tr("Realm"), tr("Draws a realm in a colour of its own.")),
            "surface.draw" if layer == Some(CoreKind::BattleWater) => (tr("Pool"), tr("Draws a pool: sketch the way round it.")),
            "surface.draw" => (tr("Area"), tr("Draws an area of ground, such as a field, a square or water.")),
            "surface.pier" => (tr("Pier"), tr("Builds a pier from the shore out into the water.")),
            "houses.row" => (tr("Houses"), tr("Lines a street with houses.")),
            "walls.draw" => (tr("Wall"), tr("Draws a town wall with its towers and gates.")),
            "battle.room" => (tr("Room"), tr("Draws a room with its floor and walls.")),
            "battle.cave" => (tr("Cave"), tr("Digs a cave or a tunnel.")),
            "battle.wall" => (tr("Wall"), tr("Draws a wall that stands on its own.")),
            "battle.opening" => (tr("Door or window"), tr("Puts a door, a window or an arch in a wall.")),
            "battle.delete" => (tr("Delete"), tr("Deletes a room, a wall or an opening.")),
            "battle.merge" => (tr("Join"), tr("Makes one room of two that share a wall.")),
            "battle.cut" => (tr("Cut"), tr("Takes a shape out of a room.")),
            "battle.split" => (tr("Split"), tr("Divides a room in two.")),
            "battle.restyle" => (tr("Restyle"), tr("Changes what a wall or a floor is made of.")),
            "symbol.table_set" => (tr("Table"), tr("Places a table with its chairs.")),
            "label.add" if self.writes_notes() => (tr("Note"), tr("Writes a note or a room's number on the map.")),
            "label.add" => (trc("tool", "Name"), tr("Writes a name on the map.")),
            "look.recolour" => (tr("Palette"), tr("Changes the map's colours.")),
            "label.arrange" => (tr("Tidy names"), tr("Moves names off what they cover.")),
            "battle.number_rooms" => (tr("Number rooms"), tr("Numbers the rooms that have no number.")),
            "finish.scale_bar" if city => (tr("Scale bar, frame and key"), tr("Adds or changes the scale bar, the frame and the key of places.")),
            "finish.scale_bar" => (tr("Scale bar and frame"), tr("Adds or changes the scale bar and the frame.")),
            "finish.title" => (tr("Title box"), tr("Adds or changes a title box on the map.")),
            "finish.travel_grid" => (tr("Travel grid"), tr("Adds or changes a grid to count journeys by.")),
            _ => return None,
        })
    }
}

/// Describes a tool's button by what the tool `does`; `command` is the id of the command it runs.
pub(super) fn describe(node: &mut Node, does: &str, command: &str) {
    node.set_description(does);
    node.set_author_id(command);
}
