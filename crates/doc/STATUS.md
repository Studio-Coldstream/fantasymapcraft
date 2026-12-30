# Document changes

## 659: additive point-label turns

`LabelOverrides::rotation` is a default-zero `u16`, in `object::ROTATION_STEPS` per turn.
Zero is omitted from JSON and retains the old label hash encoding, payload tag 4.
A nonzero point turn uses payload tag 8, its `u16`, then the old label fields; curves
refuse this field and turn their points instead. Format 0 needs no migration.
Compatibility and content guard: `doc/it::hash::point_label_turns_are_additive_content_and_survive_reopening`.
The pre-extension byte/hash fixtures remain unchanged.

## Colours of a fill's mix

`MixItem::style` holds the colours of their own that a fill area's symbols of that item wear, by role; `PlacementOverrides::coloured` says of an
instance in such a fill that its colours are by hand, the look's own among them (its `style` alone cannot say, as the mix's are in it too). Both are
left out when unused, so maps without them keep their bytes and hashes; in the hash a mix item's weight carries a bit no weight has, then the
colours, and `coloured` is the second bit of the byte of `variant`. The mixes of houses, back buildings and a quarter's trees may have none.
`doc/it::payloads::a_mixs_colours_are_additive_and_only_a_fills`.

## A frame that ends the map, and outlines by text style

`Frame::outside` (D291) says that only paper lies outside the frame's outer line; `LookOverrides::outlines` (D292) gives the names of a text
style an outline of the map's own, in thousandths of an em. Both are left out when unused, so maps without them keep their bytes, hashes and
look; in the hash a frame that ends the map has decoration tag 8 before the frame as without it, and a look with outlines the byte 4 and they
before the look as without them. `doc/it::hash::every_field_of_lines_labels_realms_and_decorations_changes_the_hash`,
`doc/it::looks::every_group_and_override_changes_the_hash`. The outlines are counted with the look in the
memory of each version: `doc/it::versions::a_maps_outlines_are_counted`.
A style's outline is a width, a colour or both (hash byte 5 where one has a colour), and a label may have `halo_colour`, though not with
`bare`. A title box has a weight, a colour, an outline (width and colour) and a panel colour of its own, each left out when not
given, under decoration tag 9 before the box as without them. The same hash tests cover them.

## Banks, bridges and room for roads

A river's preset may have `bank_mu`, a road or trail `bridges` (`RoadBridges`: a size, 0 for none, and others for rivers it names, `RiverBridge`), and a fill
`roads` and `water` (`RoadRoom`), `off_places` and a `bank_mu` of its own, the width of banks it was made beside where that is not 0.15 (`FillArea::banks_of`: one form for each
width, `doc/it::payloads::a_width_of_banks_has_one_form`). Each is left out when unused, so maps without them keep their bytes and hashes; in the hash each is under a mark nothing else
has at its place. `doc/it::hash::every_field_of_lines_labels_realms_and_decorations_changes_the_hash`,
`doc/it::lines_labels::line_label_realm_and_decoration_values_out_of_range_are_refused_on_every_route`; the rivers a road names are remapped as every
other id: `doc/it::payloads::remapping_ids_maps_every_id_a_payload_holds`.

D338: a map is made with `MapKind::first_core_kinds`, for ever; a later layer of `core_kinds` (`CoreKind::is_later`) is added by `Map::with_core` and
taken away, as empty as it came, by `Map::without_core`; `Map::lacks_core` says one is not there, which reads as empty. Guards:
`doc/it::layers::core_layers_are_fixed_per_kind_with_stable_ids`, `format/it::later::a_layer_comes_with_its_edit_and_goes_with_its_undo`,
`format/it::later::a_map_or_a_patch_with_layers_no_edit_gives_is_refused`, `format/it::patch::a_map_is_made_with_version_ones_layers_and_their_ids_for_ever`.

## The ground outdoors on Battle maps (D338)

`SurfaceKind` has `Bog`, `Stone`, `Rock` and `DeepWater`, which lie only under the rooms (`surface::outdoors`; water's own layer is
`battle.water`, rock's `battle.terrain`, where `surface::home` says new ones go; maps from before have theirs in `battle.ground`), and a `Surface` a `softness`: how far
past its area its colour fades, for the kinds that may (`SurfaceKind::may_fade`), left out when 0, and in the hash only when it is not, so maps without
one keep their bytes and hashes: `doc/it::surfaces::a_kind_of_ground_lies_only_on_the_maps_that_have_it`,
`doc/it::surfaces::every_kind_and_shape_of_a_surface_changes_the_hash`, `doc/it::surfaces::only_an_edge_that_fades_is_written_and_only_as_far_as_it_may`.

## A group's layers stay together (#175)

In a core layer's list what is in a group follows it directly: `CoreLayer::check_groups`, asked of a whole map by `Map::check_groups`. `Map::validate` does not
ask it, for the steps of one edit (`Map::with_new_node`, on top of the list, and `Map::with_node_moved`, one node alone) pass through lists where it is
not so; the engine asks it of every edit's result, `format` of every file. `CoreLayer::block` is where a group and its own lie, `CoreLayer::block_moves` the
steps that move them, to every place that leaves the list so and no other:
`doc/it::layers::a_group_moves_whole_and_to_no_place_between_the_layers_of_another`. A draft's map is put right by `Map::with_groups_together`: each group's
layers go where the fewest drawn ones change places with one outside it, which it tells (`Gathered::seen`):
`doc/it::layers::groups_that_lay_apart_are_put_together_and_what_that_changes_is_said`,
`doc/it::layers::a_group_is_put_together_where_the_fewest_drawn_layers_change_places`.
