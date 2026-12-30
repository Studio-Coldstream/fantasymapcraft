# Which content a map gets of the packs it names

Beside the card ([README.md](README.md)); D328, docs/map-format.md §4.4, `src/build/looks.rs`, `src/build/absent.rs`.

A map names a pack by id, version and hash. A list changes none of that, and for the map's look, slots and text styles it takes

1. the very content named;
2. else another version of the same pack, older or newer, that may speak for it (`pack::Pack::may_speak_for`: ours, until a person can say so
   of a pack made by others), the newest of several and of two contents of it the one with the greater hash, said with both versions and
   hashes (`Notice::OtherLookVersion`, `Notice::OtherPackVersion`), also where a symbol named by its drawing is only recorded to be the
   same: `derive/it::absent::of_several_versions_that_may_stand_in_every_program_takes_the_same`,
   `derive/it::instances::an_item_draws_from_a_newer_version_only_when_that_records_the_same_drawing`;
3. else nothing. Never other content under the same version, nor another pack:
   `derive/it::absent::another_version_of_ours_stands_in_and_another_copy_or_a_strangers_does_not`.

- **A gap ends the search** (`looks::asked`). What no pack asked before the missing one has is a marked placeholder that names it, also where a
  later one has the slot: `derive/it::absent::a_missing_pack_the_map_is_filled_from_ends_the_search_and_is_told_once`. An older version that
  stands in is a gap too, for what it lacks; a newer one is not, for it has all its older ones had:
  `derive/it::absent::an_older_version_that_stands_in_ends_the_search_and_a_newer_does_not`.
- **A look** whose pack is not here is no other pack's: the host gives its plain one (`engine`'s `looks::drawn`), and the pack that was asked first is a
  gap: `derive/it::absent::a_missing_look_is_never_anothers`.
- **A look whose own pack has no symbols, or no text styles,** for the map's kind is named without the group `symbols`, or `text`
  (`look_given`, which `map.new` and `look.apply` write it with; `doc::MapLook::uniform_look` is still that look). It is then not asked for them,
  so without its pack the map is in plain colours with all its symbols: `derive/it::absent::a_missing_look_costs_only_what_its_pack_had`,
  `tools/it::absent::a_look_of_colours_only_given_and_missing_leaves_the_symbols`. So symbols (`pack_order`, `map_packs`) and text styles
  (`map_text_packs`) are asked for in turns of their own.
- **A name** whose style is so missing is in the program's plain letters, `names.default` of the pack `basics`, where that has a theme for the map's kind:
  `derive/it::absent::a_name_whose_style_a_missing_pack_may_have_is_counted`.
- **A map that names no packs** to be filled from (development's) asks ours only: `derive/it::absent::a_map_that_names_no_packs_asks_ours_only`.
- **By its name too**: where the map has the name a pack gave itself (`PackRef::name`), it stands before the id, never in its place.
- **Told once a pack** (`Notice::PackNotHere`): the symbols and names wanted of it over the whole map, whatever part a list draws, so the
  tiles of a canvas all say the same (a frame's ornament at each of its four corners:
  `derive/it::absent::a_frames_missing_ornament_is_counted_at_each_corner`); its placeholders are not told one by one. The walk is made only for a map with such a pack.
- Opened, edited, exported and saved without the pack, a map keeps all it names:
  `tools/it::absent::a_map_keeps_what_it_names_of_a_pack_that_is_not_here_through_edits_and_saving`.
- In the window: `ui-egui/it::symbols::a_pack_that_is_not_here_is_told_once_with_what_the_map_wants_of_it`.

## Drawn as a pack's (D364)

A pack's border goes round any title box, and where it cannot the one named beside it does, which is said, as another version that stands in is (`src/build/title.rs`): `derive/it::finish::a_packs_border_goes_round_any_title_and_what_is_beside_it_where_it_cannot`. Floors, walls and grounds drawn as a pack's show the program's own kind, said (`Notice::DrawingFallback`): `derive/it::wall_plans::future_drawings_keep_fixed_geometry_and_report_every_fallback`. A frame nobody here knows is drawn and cuts as the plain one: `derive/it::finish::a_frame_that_cannot_be_drawn_is_reported`.

The text of a title keeps clear of what runs along the border's edges, and all pieces in one paint are one shape, so that no seam shows between two copies. How the pieces are laid is docs/pack-format.md §5.5; it stays as it is once the map file is final.
