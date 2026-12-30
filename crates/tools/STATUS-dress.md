# fantasymapcraft-tools: dressing a World map, cropping to the map, and packs made by others

## world.dress

N-W-24 (HP-08's dress pass): `world.dress` draws what `worldgen::dress_land` finds on the map's land, painted or generated: rivers with
tributaries as `river.draw` keeps them, and mountains, hills, pines and broadleaves as `scatter.fill` fills them (`src/dress.rs`'s docs).

- What it adds is ordinary, its symbols on land, recorded, one undo step, and the same for the same seed:
  `tools/it::dress::a_dressing_is_ordinary_rivers_and_fills_on_the_land_in_one_step`.
- `replace` takes away the last dressing and nothing drawn by hand; a locked part of it refuses the whole:
  `tools/it::dress::dressing_again_replaces_only_the_last_dressing`.
- Any dressing can be replaced: before anything is drawn, its symbols are counted from above (`Spread::fitting`), and where more
  would stand than one deletion removes, or a fill's grid would pass `scatter`'s cells, they are drawn larger and farther apart
  alike, then (past the largest size a symbol takes) only farther apart, which a notice says and the result gives
  (`enlarged`, `spread`): `tools/it::dress::a_dressing_too_large_to_replace_is_drawn_larger_and_can_be_replaced`. So a large
  map, whose symbols are small beside it, is dressed: `tools/it::dress::a_large_map_is_dressed_within_what_one_deletion_removes`.
  The count is an estimate; one that still places too many is refused whole after all.
- No land is refused; what found no room is said, and so is nothing asked for:
  `tools/it::dress::a_map_without_land_is_refused_and_what_found_no_room_is_said`.

- What a caller showed on a copy of the map (the editor's Dress tool) is kept as shown, or refused when the map changed (`stamp_for`):
  `tools/it::dress::a_dressing_shown_on_a_copy_is_kept_as_shown_or_refused`.

- R5.7, settlements and names (`src/dress_names.rs`): cities, towns and villages as symbols of the `settlement.*` slots in the
  Places layer, apart by the width their symbols are drawn (`towns`, 0 to 60, 12 when left out), and names of our own making
  (`worldgen::names`; `names: false` gives none) as labels in the Names layer, rivers' along their courses,
  the rest at a point and arranged as `label.arrange` arranges them (D203), all in the same undo step and record. Settlements on
  the land and apart, names unique, called by their settlement, none covering another's letters, and editable:
  `tools/it::dress::settlements_stand_apart_on_the_land_and_their_names_cover_no_other`. A slot or text style the packs lack
  is said, and what needs it left out. What one deletion removes keeps room for them (`RESERVED`).
- #888's review: a name along a river is tried at five places along it (the middle first) and stays where it covers least,
  placed symbols first, before the names at a point are arranged round it; one that still covers a name or a placed symbol is in
  `arranged.crowded` and a notice: `tools/it::dress::a_river_name_moves_along_its_river_off_what_blocks_it_or_says_it_cannot`.
  With `towns: 0` and `names: false` the Places and Names layers are not touched, so they may be locked:
  `tools/it::dress::a_dressing_without_settlements_or_names_leaves_their_locked_layers_alone`. A settlement symbol wider than
  the map is a settlement left out and said, not a refusal (`worldgen`'s card). Records are never run again: the recipe version
  says what made a dressing, and `replace` reads only its outputs (`worldgen`'s card, "Records").
- The owner's look at the dressed worlds (hills drawn over hills): each fill's symbols were back to front, but the dressing's
  mountains, hills and forests are four fills in one layer, listed one after another, so every hill stood over every mountain it
  touched and a symbol placed by hand later over all of them. `derive` now draws a layer's standing symbols in painter's order
  (`derive`'s STATUS, "Painter's order"), and picking follows it (`HitIndex::build` stacks a layer as it is drawn): where two
  overlap, the one whose foot is lower covers the other, and is the one `object.at` gives first; a town plan's symbols, drawn
  from above, keep their order: `tools/it::dress::a_symbol_lower_on_the_map_is_never_covered_by_one_higher_up`.

- D267, themed names: `language` (`plain`, `northern`, `flowing`, `southern`, `old_english`; left out, the look's: old English for
  the pencil looks, plain for the others, `NameLanguage::of_look`), `name_length` (`short`, `medium`, `long`) and `name_forms`
  (`few`, `some`, `many`: bare names; as the language mixes them; or an ending on most settlements, left off where the name would
  grow too long or its join run too many consonants together, and "Port …" or another descriptive form on about one in three);
  the record keeps all three (`names`, `name_length`, `name_forms`): `tools/it::dress::names_are_made_in_the_looks_language_or_the_one_asked_for`.
  The stamp binds the language the names are made in, asked for or the look's (review of #892), so a dressing shown in one look
  is not kept on a map drawn in another: `tools/it::dress::a_dressing_shown_in_one_looks_language_is_not_kept_in_anothers`.
  The look's language is matched on its theme id for now (#895: the look's pack should say it). The Dress sheet has a radio
  group for each, named by its heading, by keyboard: `ui-egui/it::dress::the_names_language_length_and_forms_are_chosen_by_keyboard`
  (here, as ui-egui's card and companion are at their byte caps). No command yet renames chosen places in another language.

- Roads (`src/dress_roads.rs`, recipe 3; `roads`: `none`, `few` when left out, `many`): `worldgen`'s network laid as `route.*`
  lines, trunk roads (`route.road`) between the cities and towns and lanes (`route.trail`, given a fill as wide as their
  dashes so the fills keep off them) to the villages, `route.junction`s where two or more ends meet, in the same undo step and
  record; the search is charged to the command's work, so a cancel stops it. Every settlement at a road's end, joined where
  ends meet, both classes, no mountain symbol on a road, none when none are asked:
  `tools/it::dress::roads_join_the_settlements_on_the_land_clear_of_the_mountains`. A record of recipe 2 has no `roads`
  and reads as none. #890's review: a road's whole centreline as drawn lies on the land, exactly: drawn smooth only where its
  curve, flattened as `derive` flattens it, keeps to the land (`worldgen::keeps_to`), else straight through its steps, which
  `worldgen` keeps on it: `tools/it::dress::a_dressing_is_ordinary_rivers_and_fills_on_the_land_in_one_step`,
  `tools/lib::dress_roads::tests::a_road_is_drawn_smooth_only_where_its_curve_keeps_to_the_land`.
- Crossings: where a road crosses a river the map draws a bridge or a ford (`derive`'s STATUS, "A world road's crossings"),
  derived from the road and the rivers as they are, a hand-drawn road's too; the result's `crossings` still counts the dress
  pass's. Every crossing a dressed road makes is drawn, none where it makes none, each tile of four draws what the whole map
  does, and a road drawn by hand across a river has its crossing and keeps one when moved along it:
  `tools/it::dress::every_river_a_road_crosses_has_a_crossing_drawn_the_same_in_every_tile`.

Not yet: road names. A name that finds no free place stays where it covers least, and
is counted in the result's `arranged.crowded` and a notice. New rivers may cross rivers already there. A map wider than the land generator's widest (half extent
past 500,000 map units) is refused by the dress pass's own bounds, as `world.generate` refuses it.

## Cropping to the map

`map.crop` (`src/crop.rs`, D340) takes away what draws nothing on the page nor within its own size of it, and trims land, lakes, realms, ground colours and areas at a margin beyond the
edge (`crop::MARGINS_MU`). A long straight edge that comes near the page is kept to its far end, with a hair beside it (`tools/it::crop::of_long_straight_edges_a_hair_is_left`): cut anywhere,
even at a point of the grid that lies on it, it is drawn otherwise all along, as a rough coast is drawn from its last rough point to the edge's far end, and that shows at the largest export. Then the page is drawn before and after and compared line by
line (`src/crop/page.rs`): what would be drawn otherwise is tried at the wider margin and else left whole. The picture is the same to the pixel, near each side, with a rolled edge and
with a frame, in every look a World map may have: `tools/it::crop::the_page_is_the_same_picture_in_every_look`. The comparison is of the map's own look: that what the
page shows now is the same is the promise, and for another look, or a pack not yet there, the margin has to do.
What stays keeps the order it is drawn in: a standing symbol that goes takes a place of its layer's list with it, so others are put elsewhere in the list (`src/crop/order.rs`) and a town that
lay under its road does after: `tools/it::crop::what_lay_under_a_road_lies_under_it_after`.
What reaches out no farther than the margin, a cave a cell past the page, stays, and how many is said (`tools/it::crop::what_reaches_a_little_way_out_is_told_of`), by all that is drawn
of it (`tools/it::crop::what_is_drawn_past_the_edge_counts_though_it_stands_on_the_page`), hidden things apart (`tools/it::crop::hidden_things_at_the_edge_are_told_of_as_hidden`), those of a layer at 0 % too
(`tools/it::crop::what_is_seen_through_wholly_is_told_of_as_hidden`). Where the edge cannot be drawn to be looked at, that is said, and the crop goes on: `tools/lib::crop::tests::an_edge_that_could_not_be_looked_at_is_said`. Rivers, roads, town walls, fills and quarters that run on are left whole and told by kind, as is what is locked or hidden: `tools/it::crop::what_is_locked_hidden_or_near_stays`. A battle map's
rooms and freestanding walls wholly outside go (`tools/it::crop::a_battle_maps_rooms_outside_go`), but for those joined to a wall that would be drawn otherwise on the page, as timber's
grain lies along the whole beam: `tools/it::crop::only_the_rooms_joined_to_what_shows_stay`. One undo step; a second crop has nothing to do: `tools/it::crop::a_crop_is_one_step_and_a_second_has_nothing_to_do`. The window works its plan out beside it and
hands that in: a plan is taken from it alone, for that very map, by its id and content, with the packs, look and letters it was drawn with:
`tools/it::crop::a_plan_is_the_windows_own_and_for_that_very_map`. What is not here cannot be measured: a symbol, name or stroke whose pack or letters are missing stays, told as such
(`tools/it::crop::what_is_not_here_stays`), and so does a street or fill with a hidden or locked part (`tools/it::crop::a_street_with_hidden_houses_stays`). All its drawings and
comparisons share one allowance (`crop::ROOM_BYTES`, some 20 MiB of it for a crowded map of 4,700 things); a map past it is not cropped, said. Land is trimmed by an entry that takes away, as the Eraser's, so its strokes
stay; trimming makes a file no smaller. Land round the whole page, a page in a lake, 3,000 symbols: `tools/it::crop::land_round_the_page_and_thousands_of_symbols`.

## What was changed by hand

`dress::by_hand` and `world::by_hand` count what a person changed of the decoration, or of the land, made last, against the map as it was made: the window ticks Replace only at none,
and where there is such a map to tell it by (`ui-egui/it::dress::what_was_changed_by_hand_is_not_replaced_unasked`).

## What finishes a map stays on its paper

A new frame starts clear of the paper's torn edge, a new title box, scale bar and key inside the frame's lines, or on the paper without one (`finish::room`; the key by its corner). When the frame's lines go elsewhere, the title, the bar
and the panel of the key (its numbers stay on their places) that were whole inside them, or on a page without a frame, are moved inside in the same step and `moved_in` names them; one put across the frame by hand, and a locked one, stay:
`tools/it::finish::a_frame_and_a_bar_start_on_the_paper_and_the_bar_stays_inside`, `tools/it::places::a_frame_takes_the_keys_panel_along_and_leaves_its_numbers`.

## Packs made by others

(D328, D357) What such a pack is, `pack` and docs/pack-format.md say; how a map draws from one, and without it, is `derive`'s
([its companion](../derive/STATUS-packs.md)).

- **`shelf::PackShelf`**: the packs a person added, in a folder the host gives (`platform`'s `AppPrivate::packs`). The file that was added stays byte for byte:
  `tools/it::shelf::an_added_pack_is_its_very_file_and_stays_until_it_is_removed`. Beside it is the person's word: whether it is shown, and whether it may stand in
  for other versions of itself; ours can be hidden too, but each kind of map keeps a look to begin with:
  `tools/it::shelf::what_is_shown_is_said_beside_the_packs_ours_too`. `consider` tells before adding what there is of the same id, by the new pack's own account, and
  nothing that calls itself one of ours is taken: `tools/it::shelf::a_pack_is_looked_at_before_it_is_added_and_none_passes_for_ours`, nor used when somebody
  laid it into the folder: `tools/it::shelf::a_file_laid_in_the_folder_never_passes_for_one_of_ours`.
- Two windows take turns under the folder's lock (`tools/it::shelf::two_windows_share_the_packs`,
  `tools/it::shelf::adding_a_pack_that_another_window_just_removed_adds_it`); a file somebody changed, damaged or deleted gives no pack
  and is told (`tools/it::shelf::a_file_that_somebody_touched_is_told_and_never_used_for_another`); a change cut short leaves each pack whole or gone
  (`tools/it::shelf::a_change_cut_short_leaves_every_pack_whole_or_gone`). All added packs hold at most `MAX_HELD_BYTES` together; one past it is listed and not read in.
- **`take`**: what a map takes from a pack named with a slot (`pack` beside `slot`). A kind the map draws from that pack goes by its slot; one it draws from nowhere
  too, and `symbol.place` puts the pack last among those the map is filled from; one that another pack draws goes by that pack's drawings, so nothing on the map
  changes: `tools/it::chain::a_map_takes_a_new_kind_by_its_slot_and_a_known_one_by_its_drawing`. A fill, a spray, a row of houses, a quarter and a wall name the drawings
  where the pack does not fill the map yet. Whatever names such a pack for the first time lists it, for its name.
- An `item` without a `pack` is never taken from a pack made by others that the map does not list.
- What is shown goes by the very pack, not by its id. What is new comes from the version the map lists, else from the newest that is shown, else from the newest
  (`engine`'s `Loaded::choose`): `tools/it::chain::what_is_taken_by_name_is_of_the_newest_version_that_is_shown`.
- Lists leave out what `Session::set_not_offered` names, and the map is drawn as ever: `tools/it::chain::a_pack_that_is_not_shown_is_not_offered_and_draws_as_ever`.
  A kind the program has no word for goes by the pack's (`object::slot_label_of`).
- A look from outside may name the pack of ours that fills a map with nothing on it yet: `tools/it::chain::a_look_from_outside_names_the_pack_that_fills_a_new_map`.
- **The whole way**, with the test pack of `testkit`: saved, opened without the pack and with it again, to the byte
  (`tools/it::chain::a_map_with_a_pack_from_outside_goes_through_a_program_without_it`); another version, with the yes and without
  (`tools/it::chain::another_version_stands_in_only_with_the_persons_yes`); taken away under an open map
  (`tools/it::chain::a_pack_taken_away_while_its_map_is_open_leaves_the_map_whole`); another of the same name and version
  (`tools/it::chain::another_pack_of_the_same_name_and_version_is_not_taken_for_it`); after a crash
  (`tools/it::chain::a_map_with_the_pack_comes_back_after_a_crash`). `crates/testkit/pack-chain.sh` does it by commands and leaves pictures.
