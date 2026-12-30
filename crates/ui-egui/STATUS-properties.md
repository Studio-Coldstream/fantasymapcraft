# The settings panel, "Properties"

One layout for every tool and every selection (D310, D311), in `src/panels/form.rs`; `src/panels/properties.rs` says which sections there are
and in what order. No section places its own widths.

- **Columns.** A label column of 0.35 of the width, 88 to 160 points, 8 between, the rest for the control; below 290 points the labels
  stand above their controls, all at once. A slider's number is 72 wide and ends at the right edge; a colour is a swatch, its value and
  where it is from, or a Reset in that place once it is its own. The scroll bar stands in the sheet's margin, so nothing moves with it:
  `ui-egui/it::settings_panel::the_controls_of_every_panel_share_their_edges_at_every_width`,
  `ui-egui/it::settings_panel::labels_stand_above_their_controls_in_a_narrow_panel_all_at_once`,
  `ui-egui/lib::panels::form::tests::long_words_wrap_inside_the_panel`.
- **Order.** What it is about (name or count, kinds and layer), which stays in sight as the rest scrolls but keeps at most a quarter of
  the height; size or shape, or a brush's own settings and the new symbols'; colours; names; more; actions, Delete last and apart; the
  whole layer, folded at first. A fill's symbol has the whole fill first, then itself:
  `ui-egui/it::settings_panel::what_is_selected_stays_in_sight_as_the_settings_scroll`.
- **Sections** fold by their headings, for every selection alike, until the program closes; of a mixed choice each says for how many it
  is, folded too, and a row for fewer says so under itself:
  `ui-egui/it::settings_panel::a_folded_section_stays_folded_and_says_for_how_many_it_is`.
- **Choices** are joined strips in as few rows as hold each word whole (`ui-egui/lib::panels::form::tests::a_strips_rows_hold_each_choice_whole`);
  things to do are buttons in two equal columns with their keys at the right edge; one that none stands beside goes across.
- **Mixed** is in the label; the field is a dash, the slider a paler rail with no handle, a box half ticked, no choice is marked and nothing called so can be pressed:
  `ui-egui/it::settings_panel::a_mixed_choice_marks_nothing`.
- **A brush's size** is a slider and a number of map units, on the bar and here. Each doubling has as much of the slider; its ends are
  what `[` and `]` stop at, its arrow keys take their steps, Home and End its ends:
  `ui-egui/it::settings_panel::the_brush_size_slider_and_the_keys_agree_over_the_whole_range`. A number typed past them goes to the end and
  that is said; Escape puts the old one back: `ui-egui/it::settings_panel::a_brush_size_is_typed_in_its_field`. A brush whose recipe
  fixes its size (#675) says so in place of the keys. What the bar has for a brush, the panel has too, in
  one order, the size first: `ui-egui/it::settings_panel::a_brushs_bar_and_panel_have_one_order`. Only what the brush sprays (Open, Slender,
  Scatter's mix) stands with its name on the bar.
- **A number typed** is read whole, with its own unit or without, or refused and said; a field that was not edited changes nothing, though it
  shows its number rounded, and that very number typed is taken: `ui-egui/it::settings_panel::a_number_left_untouched_stays_as_it_is`,
  `ui-egui/lib::panels::form::tests::a_number_is_read_with_its_unit`.
- **The keyboard** opens a folded section only when what is in it is asked for, as by F2:
  `ui-egui/it::settings_panel::f2_opens_the_section_the_name_is_in`, `ui-egui/it::battle::a_doors_folded_settings_open_only_for_f2`. A slider is ringed
  only once a key is used.
- **The next name's style** is chosen here as on the Name tool's bar, and the name being typed stays:
  `ui-egui/it::settings_panel::the_next_names_style_is_chosen_in_the_panel`.
- **Settings are where the thing is.** A title box, a scale bar (with what the map measures), a frame and a key of places have in Properties the
  sections of their tool's own sheet, drawn by the same code in this grid (`Editor::title_sections`, `Editor::finish_parts`); only taking them away is Delete's
  here: `ui-egui/it::by_hand::properties_of_a_title_box_and_a_scale_bar_have_their_tools_settings`. The land, and the water, have their colour,
  which is the whole map's (`look.recolour`, as Palette sets it) and says so, and a tick for the paper's marks over the map
  (`paper.place_marks`): `ui-egui/it::by_hand::the_land_has_its_colour_and_the_papers_marks_in_its_properties`. What
  is typed there is applied by Enter, its button or as the panel closes or another thing is selected (`Editor::settle_parts`), Escape puts the
  map's back: `ui-egui/it::by_hand::a_title_typed_is_applied_as_its_panel_is_left`. While a tool that draws is in hand the
  panel is about the tool ([more](STATUS-frame.md#by-hand)).
- **Places and names in sight.** The brushes' "Keep on land" keeps clear of settlements, landmarks and names too, and says so:
  `ui-egui/it::spray::a_stroke_keeps_clear_of_places_and_names_until_the_tick_is_off`. A World map's fill has a tick of its own for them, "Clear of
  places and names", under the room it leaves roads and water.
- **One thing's own settings come first**, then its size and turn; of several, those of all of them as one come first
  (`src/panels/whole.rs`): `ui-egui/it::by_hand::one_things_own_settings_come_before_its_size_and_turn`. What several differ in reads "mixed", with
  how it is changed: `ui-egui/it::by_hand::what_several_things_differ_in_is_told_as_a_value`. A locked or hidden thing whose row is pressed in Layers lets
  go of what was selected, and Properties says why it cannot be changed: `ui-egui/it::by_hand::a_locked_or_hidden_thing_chosen_in_layers_says_why_it_cannot_be_changed`.
- **A tool's choices on its bar are told here**: `ui-egui/it::by_hand::what_a_tools_bar_has_to_choose_is_told_in_properties`.
- **Layers** keeps "+ Layer", Group and Delete below its list, in sight, and lights the active layer's row as it opens and as another is entered:
  `ui-egui/it::by_hand::what_is_done_with_a_layer_stays_in_sight_below_the_list`. That row, the tab and where a layer is added are of one
  layer: `ui-egui/it::by_hand::the_lit_row_the_tab_and_where_a_layer_is_added_are_one_layer`. An eye or a lock that something further up decides is greyed, and says what.
- **What stands below a list that scrolls** (`Editor::sheet_with_foot`: Layers, and what is done with Palette's chosen colour) stays in sight; in a window too low for
  both all of it scrolls: `ui-egui/it::palette::what_is_done_with_the_chosen_colour_is_in_sight_in_a_small_window`.
- **Sizes are in percent** wherever they are told or typed (`form::percent`, `form::factor`, which reads "×1.5" too); the commands keep their factors. What does not fit
  is refused in the panel's words. They are shown in whole percents, the size itself kept until another is typed. While one types, the "%" stands beside the
  number (`form::number_field`, `form::keep_percent`), and what is said has the size it became (`form::percent_whole`):
  `ui-egui/it::settings_panel::a_plain_number_typed_as_a_size_shows_its_percent_and_is_said_back`.
- **One word for a thing**: `select::kind` names it for the panel, Layers, the tag on the map and "Select all": name, note, trail, sea route, lake, ground
  colour; the commands keep their ids: `ui-egui/it::by_hand::a_thing_goes_by_one_word_wherever_it_is_spoken_of`.
- **A few short choices are joined buttons** (`form::strip`) in Decorate, Export and Set paper too; Export's sizes, Decorate's languages and where Generate
  makes land, whose names are long or many, are not. An eraser with one thing to rub out says it as text:
  `ui-egui/it::by_hand::x_takes_the_eraser_and_goes_back_to_the_tool_before`.
- **The Symbols sheet** has the use and the tags of the symbol pointed out above its list; in a low window they are folded away with the kinds:
  `ui-egui/it::symbols::a_small_windows_sheet_shows_two_rows_of_symbols_and_folds_sizes_and_kinds`.
- **What is typed for a title box, a scale bar, a frame or a key** is applied before the map closes, is replaced or is saved; what does not fit is asked about;
  it is for the very object it was typed for, and is dropped, said, where another stands in its place:
  `ui-egui/it::by_hand::a_title_typed_is_not_lost_as_the_map_closes_nor_given_to_another`.
  Every way out goes through `Editor::settle_leaving`: `ui-egui/it::saving::what_does_not_fit_is_asked_about_on_every_way_out`,
  `ui-egui/it::saving::opening_the_changed_file_keeps_what_is_typed`, `ui-egui/it::saving::a_quit_past_a_hung_write_keeps_what_is_typed_for_recovery`.

Layers and Symbols keep their own layouts so far.

## Paste

It duplicates into each object's own layer, selects the copies and names anything deleted or locked since:
`ui-egui/it::a_paste_duplicates_into_the_same_layer_and_selects_the_copies`. In another map, or its own opened again, it places what was
copied (`object.paste`): `ui-egui/it::a_paste_into_another_map_places_what_was_copied`.

## A map made by hand, with fewer presses

- Undo in a field takes back what was typed there and never brings another object's text (`src/typing.rs`: egui keeps a field's undo by its id, which
  is one for everything it shows); with nothing typed, or once Enter has kept it, it is the map's:
  `ui-egui/it::typing::undo_in_a_field_never_brings_another_objects_text`, `ui-egui/it::typing::undo_takes_back_what_was_typed_and_then_the_maps_last_step`;
  so with letters typed in the very frame the field takes the keyboard: `ui-egui/it::typing::what_is_typed_in_the_frame_a_field_takes_the_keyboard_is_undone_there`.
  A click on the map that leaves a field keeps what was typed and counts: `ui-egui/it::typing::a_click_that_leaves_a_field_keeps_what_was_typed_and_selects`.
  Properties opens at the sheet's first control, not in Name, and the selection's keys (nudge, turn, size) work beside it; F2 goes to Name:
  `ui-egui/it::typing::properties_opens_without_taking_the_maps_keys`.
- "Only the active layer" holds for hover, clicks, drags and shapes, and what a click finds in another layer is said, the choice kept. Ticked,
  nothing of another layer stays selected (`canvas::select::Select::keep_to`; what is chosen by name in a search does), so a drag, the keys, Delete and
  Properties all go to what is seen selected; what is let go is said, and with Alt a drag lets it go first:
  `ui-egui/it::only_active::nothing_of_another_layer_stays_selected_with_only_the_active_layer_ticked`. What is said of a selection's handles goes with
  it: `ui-egui/it::only_active::the_notice_about_handles_goes_with_the_selection`. A drag with Shift draws the
  selection shape wherever it starts, but for the transform box's handles, and adds:
  `ui-egui/it::only_active::with_only_the_active_layer_ticked_clicks_and_drags_leave_the_others_alone`,
  `ui-egui/it::only_active::a_drag_with_shift_draws_a_box_from_an_object_and_adds`.
- `A`, the Edit menu (which has Select all too) and Properties select every one like those selected (`canvas::select::Select::like`: the symbol, a river, a
  road's class, a name's style): `ui-egui/it::many::every_one_like_it_is_selected_by_key_menu_and_properties`. Edit, Select none (Shift A) lets go of all: `ui-egui/it::many::select_none_lets_go_of_everything`.
  Edit, Crop to the map (`src/app/crop.rs`): its question has how much goes, is trimmed and stays before anything does; that is worked out on a copy beside the window, as the page is drawn twice
  for it; Escape leaves the map as it was (`ui-egui/it::crop::what_would_go_is_said_first_and_escape_leaves_the_map_as_it_was`,
  `ui-egui/it::crop::a_map_with_nothing_outside_is_told_of`). The first edit whose result lies wholly outside says it is kept but not exported; search goes to what lies there and Alt with the
  arrows moves it (`ui-egui/it::crop::what_lies_outside_is_found_and_moved`). The canvas draws whole tiles, so up to one tile's width beside the page is seen, more or less of it at each zoom, and none while the page
  itself is out of view: as far as that (`Canvas::reach`, `ui-egui/lib::canvas::tiles::tests::what_is_taken_hold_of_is_what_the_tiles_on_screen_show`) a click, a box, a drag and the Eraser find what
  is there, and no farther (`ui-egui/it::crop::what_is_seen_beside_the_page_is_taken_hold_of`, `ui-egui/it::crop::the_eraser_leaves_what_stands_where_nothing_is_drawn`,
  `ui-egui/it::crop::a_room_beside_the_page_is_found_and_what_the_paper_hides_is_not`); with the whole page in view the index
  built once serves while the view shifts: `ui-egui/lib::canvas::tiles::tests::an_index_of_the_whole_page_serves_while_the_view_shifts`; brushes that paint stop at the page. Of a mixed choice each section of
  Properties is for those that have what it changes, and says for how many, a group so named to a screen reader; a colour says what it is on, the list has a line a kind, and where they
  differ no choice is marked: `ui-egui/it::many::a_mixed_choices_size_goes_to_those_that_have_one`.
  Widths, one width all along, banks and bridges go to several at once by `route.restyle`, a step each:
  `ui-egui/it::many::several_rivers_and_roads_are_changed_together`. More objects than one call takes are sent in parts that are undone as one
  (`Editor::edit_many`): `ui-egui/it::many::more_than_a_thousand_are_changed_and_undone_as_one`.
- A size before placing (`src/app/sizes.rs`), in percent, on the bar and in Properties: each spray brush, the fill, each group of
  symbols in hand and each text style keep their own: `ui-egui/it::next_size::brushes_fills_and_symbols_in_hand_are_sized_before_they_are_placed`. Until
  one is chosen a new name is as much smaller than its style as the map's symbols are than a new map's; before, it followed the page's size alone:
  `ui-egui/it::next_size::the_next_names_size_is_chosen_and_begins_with_the_symbols`.
  The bar leaves none of its numbers out: how to use the tool gives way, a row that is full goes on in the next, and a window under 1460 points has two
  rows whatever the tool: `ui-egui/it::next_size::the_bar_has_the_sizes_and_densities_in_every_window`.
  Where the map's symbols are smaller than a new map's, the sizes of symbols reach four times as large as there, at most the 64 times a symbol is
  placed at, by a slider on which a double is as long as a half; at half as large or less, what is as large as on a new map is told under the size in
  the settings, on hover, and with a size chosen that is still small (`Editor::size_range`, `Editor::small_here`). A size past what a map offers is not
  taken along to it: `ui-egui/it::next_size::on_a_map_of_small_symbols_the_next_can_be_as_large_as_on_a_new_one`.
- A river let go within 10 points of another, or of a lake, flows into it, as a road's end joins a road; said, one step:
  `ui-egui/it::steps::a_river_drawn_just_short_of_another_flows_into_it`.
- A fill has a density, on the bar and in Properties, where 100 % is as close as it is filled and a range of mountains spreads out below it:
  `ui-egui/it::fill::a_fills_density_is_chosen_before_and_after`. Changed through one of its symbols, the fill is what is selected then.
- A river shows its points once they are asked for (`E`, Edit points), a road as it is selected:
  `ui-egui/it::points::a_rivers_points_are_shown_only_to_edit_them`.
- What commands say names things, not their numbers (`i18n::message_about`): `ui-egui/lib::i18n::tests::things_are_told_by_their_names`; the command line and
  MCP keep the numbers.
- Enter pressed while a shape's land or lake is still being made keeps it as the map shows it, or before the next shape begins:
  `ui-egui/it::outline::enter_waits_for_a_lake_and_the_next_shape_is_another`; and nobody is asked for Enter again meanwhile:
  `ui-egui/it::outline::enter_pressed_early_is_not_asked_for_again`.
- The title bar and the window's title have the file's name beside the map's, or in its place while the map has none:
  `ui-egui/it::saving::the_title_bar_says_the_files_name`.

## Battle maps outdoors

A Battle map's tabs are in World's build-up (D339), each there whether the map has its layer yet or not: one that comes with the edit that first needs it
(`CoreKind::is_later`) says "empty", in Layers too, and the first thing made there brings it, in the same undo step. The doors and windows are on Walls, the grid is
a switch: `ui-egui/it::outdoors::a_tab_is_there_before_its_layer_and_the_first_thing_made_brings_it`.

- **Ground, Water and Cliff brushes** are the Ground colour brush with other things to lay (`src/canvas/biome.rs`: `Paint`, and a `Wash` of settings each), through
  `surface.paint`; what a brush lays is `biome::paints`, its layer's brush `Brush::wash_of`:
  `ui-egui/it::outdoors::the_ground_brush_paints_a_clearing_and_a_bog_and_the_eraser_takes_them_away`.
- **The Eraser** on those tabs takes what is painted there, and leaves what lies on other layers. Water that an older map has on Ground stays under the one on Water,
  which says where it goes: `ui-egui/it::outdoors::water_and_rock_are_painted_as_the_ground_is`. A pool is sketched with the Area tool, which is called Pool on Water and
  has the Water brush's depths, bank and roughness: `ui-egui/it::outdoors::a_pool_is_the_water_brushes_own`.
- **A cliff under the pen** is as pale as an outcrop until it is as long as a mass, with the cliff it joins:
  `ui-egui/lib::canvas::biome::tests::a_cliff_under_the_pen_is_pale_until_it_is_a_mass`.
- **Water runs on** over ground and through a cliff, which a stroke that it does so over says, once (`biome::over_water`), and what to erase:
  `ui-egui/it::outdoors::a_river_runs_through_a_cliff_and_takes_nothing_from_it`. The **Rocks brush** on Terrain sprays rocks and boulders, as the Forests brush trees:
  `ui-egui/it::outdoors::a_path_over_a_stream_says_so_and_rocks_are_sprayed_beside_it`.
- **Trees** are sprayed and filled on Trees and Terrain (`Editor::spray_core`, `Editor::drawn_core`), into the tab the tool was taken on; "Keep clear of rooms and
  water" stands for "Keep on land": `ui-egui/it::outdoors::a_wood_is_sprayed_and_filled_on_its_own_tab_clear_of_the_hut`. The Forests brush sprays three
  broadleaves to two conifers and a bush (`canvas::spray::share`), eight cells across from the start: `ui-egui/lib::canvas::spray::tests::a_spray_brush_takes_its_kinds_slots_or_says_why_none`.
- **The Scatter brush and Fill with symbols** put a mix where a click puts its symbols (`Editor::mix_core`), and say which tab that is when it is not the open one:
  `ui-egui/it::outdoors::reeds_scattered_from_trees_go_where_a_click_puts_them`. Reeds are Marsh on the other kinds of map (`library::name_symbols_on`).
- **What a brush lays is chosen by name**, its colour before it, on the bar and in Properties; a cliff is one thing and has no choice. Its own Erase stands apart, says what
  it takes in the words the Eraser has (`biome::erase_words`), and pressed again goes back to what was painted before.
- **One rule for the tray**: the Eraser stands right after the brushes, and where there are none after the tab's own tools, before Fill with symbols and Symbols; where a row
  more would be needed the tools stand closer, and then "Fill" and "Scatter" are enough (`panels::tray_word`), their whole names told.
- **A closed panel gives the keyboard back** to the tab entered since, not to the one it was opened on:
  `ui-egui/it::outdoors::the_tab_left_by_a_click_keeps_no_mark`.
- **Erasing keeps to one layer**: where a tab has several, the brush's own Erase and the Eraser give `surface.paint` the one the bar names:
  `ui-egui/it::outdoors::erasing_keeps_to_the_layer_the_bar_names`. World's ground colours are erased whatever their layer, and say so. An Area is given no layer, so it
  takes away the water and rock it is drawn over. A brush put away with Erase on has it still, and says so as it is taken; F6 goes there.
- **Sizes** of brushes are said, shown and typed in cells (`Editor::measured_in`), soft edges in percent of a cell.
- **Arrange again**, a fill's: what an edit had no room to arrange, or one that is switched off, by a press (`panels::mix`, `scatter.rederive`):
  `ui-egui/it::fill::a_fills_density_is_chosen_before_and_after`.
- **Search** finds the brushes by what people look for: `ui-egui/it::outdoors::search_finds_the_outdoors_by_the_words_people_use`. A tool found there is taken on
  the tab it belongs to, on every kind of map (`panels::search::Action::ToolOn`): `ui-egui/it::search::a_tool_is_taken_on_the_tab_it_belongs_to`.

## Trees in a town

The Forests and the Scatter brush are on a City map's Ground too. Their symbols go into Ground, never into Buildings, where the houses along the streets would make way
for each. "Keep clear of streets and houses" stands for "Keep on land": the four layers `scatter.fill` keeps off in a town (streets, walls, buildings, water), without
`keep_on_land`, as a town has no land. Off, a tree may lie under a street or a house, and no house moves:
`ui-egui/it::city_brush::trees_sprayed_over_a_street_leave_its_houses_and_keep_off_it`, `ui-egui/it::city_brush::a_click_on_a_street_places_no_tree_and_says_why`. Houses
in a Ground layer of a person's own are kept off by `places`, and trees go among the trees there: `ui-egui/it::city_brush::houses_in_ground_are_kept_off_and_trees_go_among_trees`;
a wall and a river: `ui-egui/it::city_brush::trees_keep_off_a_town_wall_and_a_river`. A town's names are not kept off. By the keyboard:
`ui-egui/it::city_brush::a_stroke_in_a_town_is_made_by_the_keyboard`. Hedges and houses that a package lends to the mix go into Ground too, as symbols of no street:
`ui-egui/it::city_brush::a_scattered_mix_with_houses_goes_into_ground_and_moves_no_house`. On every kind of map a spray brush places nothing in a hidden layer and says so,
where the tab has one layer too: `ui-egui/it::city_brush::a_brush_places_nothing_in_a_layer_that_is_hidden`. A kind of trees or mountains that no pack here draws for this kind of map is not in the bar, the picker or the
search (`Editor::has_kinds`; World greys it with its reason): `ui-egui/it::city_brush::a_towns_ground_has_the_forests_and_the_scatter_brush`.

## The layer one works in

`src/app/worked.rs`. Where a tab has several layers of a person's own, one of them is the one what is made there goes into and is rubbed out in: the one its row in Layers
was chosen by a click or Enter, or added last (`Editor::work_in`). Kept for each tab while the map is open; the map file and the commands' own defaults have none of it, for
the window names it as `layer` in what it runs (`Editor::name_worked`; `object.paste` takes `layers`).

- Every tool of a tab goes by it, on every kind of map, and both ways of erasing: `ui-egui/it::worked::what_is_made_goes_into_the_layer_chosen_in_layers`,
  `ui-egui/it::worked::a_worlds_tools_work_in_the_layer_of_their_tab`. An area within a room still goes on its floor. New land goes into land of that layer or is new there.
- Generate takes the place only of land generated in that layer, else it adds there, and the panel says which:
  `ui-egui/it::worked::generated_land_replaces_only_what_is_in_the_layer_worked_in`.
- The Eraser on Land too takes from that layer's land alone (`brush.stroke`'s `within_layer`).
- **Not by it**, and the words say so: a town's houses and landmarks, and a map's rooms, walls and doors, are the tab's; Finish has one of each thing a map; Decorate and the Start fill several tabs.
  What is pasted in its own map, while that is open, keeps its layer.
- **What the bar names is where it goes, and nowhere else**, the tab's first layer too: `ui-egui/it::worked::land_goes_into_the_first_layer_when_that_is_chosen`,
  `ui-egui/it::worked::water_and_areas_keep_to_the_layer_chosen_and_cut_as_ever` (an Area cuts the water and rock over it as painting does, by `surface.draw`'s `cuts`),
  `ui-egui/it::worked::a_paste_after_the_map_was_opened_again_goes_into_the_layer_worked_in`.
- **Locked or hidden**, itself or by its group, nothing is begun there, and a name being typed and an outline stay: `ui-egui/it::worked::nothing_is_begun_in_a_hidden_layer`,
  `ui-egui/it::worked::an_outline_is_not_kept_in_a_hidden_layer_by_its_button`.
- The layer a tab came with is called "First layer" where there are others, until it is renamed (`worked::layer_name`): shown, not stored.
- **It is seen**: "working here" on its row and in the row's name ("used for Props" while another tab is open: `ui-egui/it::worked::how_to_drag_is_seen_and_one_works_in_one_place`), "Into: …" on the bar of every tool that makes something there, and "into …" beside
  the pointer; all layers of the tab are scrolled into sight: `ui-egui/it::worked::the_tabs_layers_are_in_sight_and_the_pointer_names_the_one_worked_in`. With one layer nothing is new.
- **Gone, locked or hidden** it is said, and nothing goes elsewhere instead but where it is gone, into the tab's first: `ui-egui/it::worked::a_layer_that_is_gone_locked_or_hidden_is_said`.
- **A symbol placed goes there whatever its kind** (`Editor::symbol_core`), a bush into a layer of one's own under Props, where the tab keeps symbols; on a Battle map that is
  Props, Terrain and Trees. In the tab's first layer each goes to the tab of its kind as before. The words of the other tabs say what goes elsewhere as a layer is chosen or
  added: `ui-egui/it::worked::a_bush_goes_into_the_layer_of_props_worked_in`.
- **Into another layer** (`src/app/to_layer.rs`, `object.to_layer`): what is selected, by Layer in Properties, by "Move to layer…" in its menu, whose entries are then the
  layers, or by its row dragged onto one in Layers; a new layer is offered last. One undo step, or none and why: `ui-egui/it::worked::what_is_selected_moves_to_another_layer_in_three_ways`.
  Up to 1,024 things go into a new layer at a time; more go into one that is there in parts, bottom first, so they stay stacked as they were, undone as one (and
  taken back where a later part is refused, by `edit_many`): `ui-egui/it::worked::a_great_many_things_move_as_they_are_stacked`.
- **While a row is dragged** a label at the pointer says what letting go does ("Move 3 bushes to Props › Ambushers") or why it cannot (`Landing` in `src/panels/layers.rs`,
  the one rule for the label and for what is done). What is carried is dimmed in a broken line; the row it goes into is filled.
- **Said by number**, "3 bushes", or "5 things" of several kinds, never one name over again (`counted_ids`; also of what is deleted, copied, locked and grouped); and a place is
  called the same by the choice, under the title of Properties, in the menu and by the tag on the map (`to_layer::place_name`):
  `ui-egui/it::worked::a_move_says_how_many_and_the_place_has_one_name`.
- **What is said to have moved is what the command moved** (`edit_parts`, its `moved`), and the label says the same before (`tools::to_layer::goes`): not what was there already, and
  deep water with its water: `ui-egui/it::worked::what_moved_is_counted_not_what_was_chosen`. Neither promises what the command refuses: `tools::to_layer::check` is the
  one check, of locks on things, on their layers and on water that goes along: `ui-egui/it::worked::what_is_locked_is_said_before_it_is_let_go`. Escape puts a dragged row back, let go
  in the same frame too: `ui-egui/it::worked::escape_puts_a_dragged_row_back`, `ui-egui/it::worked::escape_and_the_release_in_one_frame_put_a_row_back`.
- **Names are whole** where they are read, offered in the menu and said; painted in little room a long one loses its middle, between characters as they are read (`worked::short`), with the whole on hover:
  `ui-egui/it::worked::long_names_that_begin_alike_are_told_apart`.
- **The tabs stand still.** Their form and each one's width go by the window's width, their names and the font (`tab_width`): counts end at "999+", and one place at a tab's end
  is for the dot of what is selected or the sign for hidden or locked, whose words are in its name. Where the window has no room for counts there are none:
  `ui-egui/it::worked::the_tabs_stand_still_whatever_is_on_them`, `ui-egui/it::worked::the_tabs_stand_still_past_a_thousand_things`.
- What was looked for in Symbols ends with its tab: `ui-egui/it::worked::a_search_ends_with_its_tab`. Ctrl+Y redoes beside Ctrl+Shift+Z (`keys::ALSO`), which is the one shown:
  `ui-egui/it::worked::ctrl_y_redoes_what_was_undone`.

What the Room, Door or window and Table tools make next is chosen in Properties too: `ui-egui/it::worked::a_battle_maps_tools_are_set_in_properties`.

A kind of symbol a pack keeps for the maps that have it (`kept_slots`, D346) and the kind offered in its stead are one kind to who works here: one name, one tile in
Symbols that counts both ("In this map"), one row in what is selected, "Select all" of either takes both, and "Change the picture" of an earlier one gives one of those
of now: `ui-egui/it::by_hand::an_earlier_kind_of_mountain_is_one_kind_with_that_of_now`.
Symbols, the spray brushes, the search and the kinds' small pictures ask the packs the map asks, in its order (`Editor::asked_packs`), and leave out what those retire
as the commands decide it (`tools::symbol::instead_among`): `ui-egui/lib::panels::library::tests::the_sheet_offers_what_the_commands_take_whatever_is_loaded`.

## With an agent

- **History says what was changed** (`src/app/step_told.rs`, `src/panels/history.rs`): the thing's name and how many ("Move Kilefair, windmill", "Delete 3 pines"), for a
  person's steps as for a program's; the same words after each other are one line with a count, and an edit made in several parts is one step, told whole. A line chosen, by click or
  keyboard, selects what of it can be selected and brings it in sight; what is gone, hidden or locked is counted: `ui-egui/it::undo::history_names_what_was_changed_and_shows_it`,
  `ui-egui/it::undo::what_is_hidden_is_said_and_not_selected`. The lines are made again only when History has changed (`History::version`), and only those in sight are drawn.
- **A request is one entry, folded**, its name and below it who made it, as the program calls itself, and how much of it is done ("12 of 13 steps"); its steps stand inside, the
  undone ones struck. Undo takes all of it back; opened, "Undo last step: …" takes back its last alone, again and again, and Redo gives them back:
  `ui-egui/it::undo::the_last_step_of_a_request_is_undone_alone`. One another request came into is two entries: `ui-egui/it::undo::a_request_another_came_into_is_two_lines_of_their_own`.
  Its words are never cut: `ui-egui/it::undo::a_long_request_is_not_cut`. One without a name is told by the program and the time it came: `ui-egui/it::undo::a_request_without_a_name_is_told_by_its_time`.
- **What an undo or a redo takes is said before it is pressed** (`Editor::takes_next`), on hover and to a screen reader, and by History's own button:
  `ui-egui/it::undo::an_undo_says_beforehand_what_it_takes`.
- **The automation menu** says in three steps how a program connects, with what an assistant takes in its settings to copy, and the command for a terminal, quoted for the shell of
  the system (`Automation::program` gives its place; the desktop app looks beside itself): `ui-egui/it::agents::the_menu_has_what_connects_a_program`.
- **Copied is said once the system has it** (`src/app/copy_out.rs`, `Editor::set_clipboard_watch`): on the frame after; else the text is shown, to be copied by hand:
  `ui-egui/it::agents::a_text_is_said_to_be_copied_only_when_the_system_took_it`. What it allows is said on "Let automation connect", before it is on.
- **"Lock what is on the map now"** locks every object that is not, in one step, and "Unlock it again" the same ones: `ui-egui/it::agents::the_menu_says_how_to_connect_and_keeps_the_persons_things`.
  That no command changes a locked object is held by `tools/it::hunt::no_command_changes_what_is_locked`. A program can still lay new things over them, and the menu says so.
- **Fills an edit had no room to arrange again** (`src/app/fills.rs`) are one short line, "5 woods were not arranged again."; their names stand in the list of notices with "Arrange
  them again", which runs `scatter.adapt` for one fill a frame, all one step to undo: `ui-egui/it::fill::fills_left_as_they_were_are_told_in_a_line_and_arranged_by_a_button`. What programs
  ask for meanwhile waits, and a person's edit ends it: `ui-egui/it::fill::arranging_fills_stays_one_step_whatever_is_edited_meanwhile`. What waits keeps to the map it was meant for: with another open, or
  none, or automation stopped, it is refused and says why: `ui-egui/lib::app::files::tests::what_a_program_asked_of_one_map_is_never_done_on_another`,
  `ui-egui/it::fill::what_waits_for_fills_is_refused_when_automation_stops`.
- **Every command has one answer when automation stops**: the host lets in no more, what had not begun is refused and says why, and an edit under way is answered as it settles:
  `ui-egui/it::agents::a_command_that_arrives_as_automation_stops_is_refused_and_not_done`,
  `ui-egui/it::agents::an_edit_under_way_is_answered_as_it_settles_after_automation_stopped`.
  Not held: connections stay open for those answers for up to about 30 seconds, in which nothing of the map is read or changed; an answer still being written after that, or
  when the program is quit, is cut off, and the program at the other end sees the connection end.
- **Why there are no handles** is told by names, not numbers: `ui-egui/it::only_active::why_there_are_no_handles_names_things`.
- "One width all along" is on the bar of the river brush too: `ui-egui/it::line_width::a_river_by_hand_is_one_width_all_along_when_asked`.

## Help

`src/panels/help.rs`. The menu has the manual, the keys, the project's page, a report, where to support the developer (D367), the licences and what the program is; every entry works over a map, on the start screen and by
keyboard alone: `ui-egui/it::help::every_entry_of_help_works_by_keyboard_with_a_map_and_without`. Search finds them by other names too ("bug", "license"):
`ui-egui/it::help::search_finds_what_help_has`.

- **Links** are `platform::about`'s addresses and no others, opened by the host's browser (`Editor::set_browser`). Where none opens the address is shown, to copy, and for a report
  the plain address with the text beside it: `ui-egui/it::help::an_address_is_shown_when_no_browser_opens`, `ui-egui/it::help::a_report_that_no_browser_opened_is_an_address_and_a_text`.
- **A report** shows all that the page is filled in with, before it opens: the version, the system and the graphics device, nothing of the map, its file or a folder. It is in English,
  for who reads it: `ui-egui/it::help::a_report_says_what_it_sends_and_nothing_of_the_map`, `ui-egui/it::help::a_report_is_seen_whole_with_large_text`. Opening the page gives GitHub
  the text, as it is in the address, and the window says so.
- The filled button has the keyboard as a window opens, so Enter does what looks chosen; not while the key that opened it is still down.
- **Licences**: in plain words first (`about::IN_SHORT`, no more than the packs' and fonts' records say), then each text whole. The notices, some megabytes, are packed in the program and
  unpacked while they are read; only the lines in sight are laid out, broken to the
  window's width, prose flowing on (`Lines::fit`): `ui-egui/it::help::the_licences_are_read_whole_by_keyboard`.
- What is taller than the window is scrolled by the keyboard, its buttons in sight: `ui-egui/it::help::about_is_read_to_its_end_in_a_small_window_with_large_text`.
- They are windows of `Prompt::Help`, so the keyboard stays in them and goes back to the menu; unlike a question they do not hold a quit:
  `ui-egui/it::help::an_open_window_of_help_does_not_hold_a_quit`.

## Update Software

`src/app/updates.rs` has when the editor looks and what it says; `src/panels/update.rs` the window and the two entries in Help. The host finds, fetches and installs (`Updates`, the desktop app's
is `apps/fantasymapcraft/src/updates.rs`); without one, as in a browser, there is no such entry.

- **By itself** once a day at most, where the host's build does so and the setting `updates.at_start` is on: not before the person could know of it, and
  not in the first minute: `ui-egui/it::updates::it_looks_by_itself_once_a_day_and_says_so_first`. A clock set back brings no look too many, nor does what cannot be written down:
  `ui-egui/it::updates::a_clock_set_back_and_a_full_disk_bring_no_look_too_many`. A note above the status line says whom it asks and where that is turned off, until it is let go or was
  there for a day: `ui-egui/it::updates::the_note_of_the_daily_look_stays_until_it_was_seen`, `ui-egui/it::updates::looking_by_itself_can_be_turned_off_in_help`. What is found is a line, never a
  window over the work; what failed, or a version that was skipped, is not said: `ui-egui/it::updates::what_nobody_asked_for_is_said_only_when_it_is_news`,
  `ui-egui/it::updates::a_skipped_version_is_not_told_of_again`.
- **The window** (`Prompt::Update`) has words and a way out by the keyboard in every state, the program's own words for a failure under Details, and the keyboard on what most want there, never on what
  stops what was begun or, unless this copy cannot replace itself, opens a page: `ui-egui/it::updates::each_state_has_its_words_and_a_way_out`. A file that is not signed by the program's makers leads to
  no page, only to a report. In a low window what is new gives way first: `ui-egui/it::updates::the_buttons_stay_in_a_low_window`. Closed, it lets what is under way go on:
  `ui-egui/it::updates::a_version_fetched_in_the_background_waits_for_the_person`.
- **The restart** is a close like any other, with its questions, which say why they come, also that about a map whose file is gone (`ui-egui/it::updates::a_restart_does_not_take_the_only_copy_of_a_map`): `ui-egui/it::updates::a_version_is_read_about_fetched_and_started_by_keyboard`. Cancelled there, nothing starts at a later quit:
  `ui-egui/it::updates::a_restart_that_is_cancelled_starts_nothing_later`. No file of the program is replaced while the map is being written, and the program does not end while they are:
  `ui-egui/it::updates::a_write_of_the_map_and_an_installation_wait_for_each_other`. Asked at the moment of the close and not as the last frame saw it (`Updates::closing`), and a close that
  had to wait comes by itself: `ui-egui/it::updates::a_close_and_the_replacing_of_the_files_shut_each_other_out`. After it the map that was open is there first (`Editor::start_again_with`), and another one to recover, or a recovery
  folder that cannot be read, is asked about over it; the open one is let go only for one that can be read: `ui-egui/it::updates::the_open_map_is_back_before_anything_is_asked`.
- **Each state is said in words** with a way out: `ui-egui/it::updates::each_state_has_its_words_and_a_way_out`. A `.deb` the system did not finish has the line that mends it (`MENDS`), there as often as the window
  is opened: `ui-egui/it::updates::what_mends_a_broken_installation_stays_to_be_found`.
- **A window lost with its graphics device** ([STATUS-frame.md](STATUS-frame.md)) is no such close: nothing is asked, installed or started by it, and a restart it was asked for closes the next window instead:
  `ui-egui/it::updates::a_window_lost_with_its_graphics_device_neither_quits_nor_updates`. The newer version is started once no window is left (`Editor::ends`).

## The first hour

What a person met in their first hour with the program:

- **How large a town is**: step 2 of a new City map asks for a village, a town (chosen first) or a large city, with its width in metres to type (`src/panels/start.rs`; `map.new`'s
  `settlement`): `ui-egui/it::start::a_city_map_starts_as_a_village_a_town_or_a_city`.
- **Keep waits**: pressed in Generate or Decorate while it is still being made, it keeps what the map shows last (`src/app/propose.rs`, `keep_when_shown`); the button
  is off and says "Keeping…" meanwhile, and one line says that Escape discards it:
  `ui-egui/it::dress::keep_pressed_too_early_keeps_what_is_shown_last`.
  A preview told to stop, while it is made or after, is made again: that is no failure, and Keep goes on waiting:
  `ui-egui/it::dress::cancelled_proposals_retry_and_keep_the_latest_for_both_tools`. Keep waits for the newest engine view through a look change or undo;
  closing the sheet ends it at once: `ui-egui/it::dress::a_waiting_keep_follows_look_and_undo_but_ends_at_close`, and so does taking
  another tool: `ui-egui/it::dress::a_keep_that_waits_is_forgotten_with_its_tool`.
- **Replace** is ticked of itself only while it is certain that nothing made last was changed by hand or put into another layer; else it is off and says how many changes would go, or that after
  opening the map again it cannot be told (`Editor::made_by_hand`, forgotten with the map): `ui-egui/it::dress::what_was_changed_by_hand_is_not_replaced_unasked`,
  `ui-egui/it::generate::land_of_a_map_opened_again_is_not_replaced_unasked`.
- **Over a street** the next name's style is the street's, before the click, unless one was chosen; a size set for the next name is that of a street's too, the last one set of the two:
  `ui-egui/it::city::over_a_street_the_style_changes_and_the_size_set_stays`.
- **Search** has every tool and brush with the word first, then commands, then the map; things of one name are one line with their number, which selects them all, and what is called just as was typed is what
  Enter takes, and is never cut from the list: `ui-egui/it::search::tools_come_first_and_things_of_one_name_are_one_line`,
  `ui-egui/it::search::a_thing_called_what_was_typed_is_not_cut_by_those_that_begin_with_it`.
- **What is locked** is refused in words that say where it is unlocked, whatever command met it (`src/i18n.rs`, `IN_THE_WINDOW`): `ui-egui/lib::i18n::tests::the_windows_words_name_no_command_and_replace_what_is_said`.
- **A click takes no ground by chance** (D365; `src/canvas/select.rs`, `Aim`): land and its ground colours on a World map, the gardens and fields of a City, the painted ground of a Battle map are taken by a click on their
  own tab alone; elsewhere the click takes nothing and the line, as the hover does, says how they are picked. A box, Select all, Layers and Search take them as ever, and what is selected already is still dragged:
  `ui-egui/it::by_hand::bare_land_is_taken_on_its_own_tab_alone`. A locked thing that hides what is under it stops the click and is named, with where it is unlocked; a locked realm's wash stops nothing:
  `ui-egui/it::by_hand::a_locked_thing_that_is_seen_stops_the_click`. `object.at` is as it was.
- **Keep on Outline to land's bar** leaves the keys with the map, so Escape puts the tool away: `ui-egui/it::outline::escape_puts_the_tool_away_after_its_keep_button`. The Reference picture tool's bar is about the picture:
  `ui-egui/it::reference::the_picture_stays_in_sight_under_other_tools_and_escape_leaves_its_own`.
- **A drag of the Houses tool** lines the street from where it began to where it ended (`houses.row`'s `exact`): `ui-egui/it::city::the_houses_tool_lines_a_street_by_click_drag_and_keyboard`.

## Asset packages

What brings symbols, papers and looks (D357): the program's own and those a person added. `src/app/packages.rs` has the folder (`tools::shelf`'s, from the host's `RecoveryFolders::packs`), read and
changed beside the window, one ask after another, and what sessions and lists get of it; `src/panels/packages.rs` the window (`Prompt::Packages`), over a map and over the start screen.

- **Every session draws with every package**, shown or not (`Editor::loaded_packs`); until the folder was read the first time with the program's own, then the open map gets them once no edit is under way. Which are not
  shown, each version by itself, goes to `Session::set_not_offered` each time the session is another.
- **Which version** a list means where several are here is the engine's rule, the one its commands take a package by (`Loaded::offered`, of what the open map lists; of nothing on the start screen, whose picture is made by it too):
  `ui-egui/it::packages::the_lists_mean_the_version_that_is_shown`. Two of one name are read out with their versions.
- **A tick is about the lists**: Symbols (`library::OfferedPacks`), Set paper, Look, Search and the start screen are without what is not shown, the map stays as it is, and a line under each list leads to the window and
  names the packages without which that very list is shorter: `ui-egui/it::packages::a_package_is_added_shown_and_not_shown`. What the open map's own look draws is offered all the same. Of the program's own the last with a look for a kind of map, and Basics, stay; their
  boxes are reached by the keyboard and say why when they are pressed:
  `ui-egui/it::packages::our_own_packages_can_be_hidden_but_not_the_last_of_a_kind`.
- **In Symbols** what a person's package has that the map draws from elsewhere, or not at all, is in a part of its own, "From {name}". It is known there by its slot and its package (`library::slot_key`), and placed,
  sprayed and filled with by both (`pack` beside `slot`).
- **Adding** shows first what the file has in it and says of itself, all of it read out as the dialog opens (its description), with the keyboard on Cancel. Where another version is here, or the open map wants another one, it is asked
  whether this one may be used in its place, No from the start: `ui-egui/it::packages::another_version_is_asked_about`. A file let go over the window is looked at too, and the
  window is found by Search: `ui-egui/it::packages::the_window_is_found_and_takes_a_dropped_file`.
- **Beside the window**: the chosen file is read there, at most as large as a package can be, and no further once it is given up: `ui-egui/it::packages::a_file_too_large_is_refused_and_one_given_up_is_forgotten`. A card's
  drawings are made one after another, as many as it has room for and only while it is in sight: `ui-egui/it::packages::drawings_are_made_only_while_the_window_shows_them`.
- **What a map lacks** (`canvas::Lacks`, from `derive`'s notice) is a line above the status line, which asks for the package's file at once, or is let be, for that map; a file that is not the one the map needs is told as such before it is added:
  `ui-egui/it::packages::a_map_says_what_it_lacks_until_the_package_is_back`. Where several are missing the line leads to the window, which has a line for each: `ui-egui/it::packages::a_map_that_lacks_two_packages_leads_to_the_window`.
- **To download** (D357, D363): `src/app/downloads.rs` and `src/panels/downloads.rs`; who goes to the network and into a person's folders is the host's `Downloads`. Places are looked at as the
  part is opened, on the web at most once an hour, and with the switch in Help off only when asked: `ui-egui/it::downloads::our_list_is_looked_at_as_it_is_opened_and_once_an_hour`. Without a
  key of ours nobody is asked for our list: `ui-egui/it::downloads::without_a_key_there_is_nothing_of_ours_yet`. What was fetched is asked about as a chosen file is, never added by itself, and says where it is
  from: `ui-egui/it::downloads::what_is_fetched_is_asked_about_and_not_added`; it waits for the window: `ui-egui/it::downloads::what_comes_after_the_window_was_closed_waits_for_it`.
- **A person's addresses** are in the settings, which no command changes (a departure from rule 14, the owner's word in D363): `engine/it::invoke::addresses_of_packages_are_the_persons_alone`,
  `ui-egui/it::downloads::links_and_folders_are_kept_once_they_were_found`. A link that leads on to another place is asked about:
  `ui-egui/it::downloads::a_link_that_leads_on_is_asked_about`. A map that lacks a package is offered the very version from a list that is known: `ui-egui/it::downloads::a_map_gets_what_it_lacks_from_a_list`. What our
  list withdrew is told to who has it: `ui-egui/it::downloads::a_withdrawn_package_is_told_to_who_has_it`. A long list is shown in parts: `ui-egui/it::downloads::a_long_list_is_shown_in_parts`.
- **Before a package is added**, what there is to decide comes before what the file says of itself, and where not all of it is in sight Add is at its end: `ui-egui/it::downloads::with_large_text_the_question_comes_before_add`.
- `examples/list_entry.rs` writes a package's entry for a list, its little picture made as its card's drawings are.
- **Words**: a person reads "package", and its name, never its id (`i18n::in_packages`, `name_packages`): `ui-egui/lib::i18n::tests::a_pack_is_a_package_to_the_person_at_the_map`. Commands and the makers' papers say pack.
- **To download** says that there is no list yet. Nothing is asked of anybody.
- In a browser there is no folder for them, and the window says so.

## The first hour

What people met who tried the program for an hour, and the tests that hold what was mended.

First-hour repairs: Size changes a name still being typed without adding it (`ui-egui/it::next_size::size_changes_the_name_still_being_typed`), nor does F6 to the bar and back (`ui-egui/it::next_size::f6_goes_from_the_name_being_typed_to_its_bar_and_back`); Shift+F6 reaches Paint river's width (`ui-egui/it::line_width::f6_reaches_the_painted_rivers_settings`). Stored labels and styles stay unchanged. The Enter or Space that takes a tool in the tray does nothing on the map (`ui-egui/it::labels::the_name_tool_taken_again_goes_on`); a tray button keeps its width in every state, so its row does not break anew (`ui-egui/it::words::a_tools_button_is_as_wide_in_hand_as_before`).

N235: the editor's next Battle note starts at half a cell in em size; the map's styles, stored text and room numbers stay unchanged (`ui-egui/it::next_size::a_new_battle_note_is_about_half_a_cell_high_without_resizing_stored_text`). A typed point or curved name is proposed on a private session and drawn by the tile lane in its chosen style and size, without history or document edits; its accessible field stays and stands clear of the letters (`ui-egui/it::labels::a_typed_name_is_drawn_in_its_style_and_size_before_it_is_committed`); why it cannot be shown is said once (`ui-egui/it::labels::why_a_typed_name_is_not_shown_is_said_once`). Invalid Size input keeps the prior value (`ui-egui/it::next_size::first_hour_malformed_or_out_of_range_size_keeps_the_previous_value`).

Manual consistency: Search opens Search; All commands opens the full list (`ui-egui/it::manual_words::manual_all_commands_menu_opens_the_full_list`, `ui-egui/it::manual_words::manual_search_menu_and_shortcut_open_search`). Different shore algorithms explain their names (`ui-egui/it::manual_words::manual_mixed_shore_explains_its_beaches_and_rocky_runs`); both river tools say River width. Battle exports name notes and omit decorations; Alt+8 reaches Notes and Alt+0 focuses Grid (`ui-egui/it::manual_words::manual_battle_export_says_notes_and_offers_no_decorations`, `ui-egui/it::manual_words::manual_alt_eight_reaches_notes_and_alt_zero_focuses_grid`).

Text arguments stay literal (`ui-egui/it::manual_words::words_duplicate_confirmation_keeps_a_name_that_looks_like_a_placeholder`). Plural presentation uses locale categories, not an English choice before lookup (`ui-egui/lib::i18n::plural_preparation_tests::words_counted_messages_use_the_locales_plural_categories`); Duplicate/Paste have complete sentence keys. Polygon hints follow the platform chord (`ui-egui/lib::canvas::select::word_tests::words_polygon_help_uses_the_macs_actual_finishing_chord`); reference actions wrap (`ui-egui/lib::panels::reference::word_tests::words_reference_actions_wrap_long_translations_inside_the_panel`).

Refused names: Opening another map with a refused name asks first: `ui-egui/it::labels::opening_another_map_keeps_a_refused_name_until_discard_is_chosen`; it can be corrected: `ui-egui/it::labels::a_refused_name_can_be_corrected_before_switching_tools`. Open, New and Close add the draft before asking: `ui-egui/it::labels::close_adds_the_typed_name_before_asking_about_unsaved_edits`. Tidy names runs `label.arrange` (D203): `ui-egui/it::labels::find_room_parts_names_that_cover_each_other`.

## Borders from packages (D364)

The row Border of the Title box, in its sheet and in Properties, has the borders of the packages ticked in Asset packages after the program's own, each with its package's name, and
is one group of radio buttons (`src/panels/title.rs`). Below it the sheet names the packages it is shorter without. What the box has is always there and chosen: "current" where its package is
not ticked, "missing" where it is not here; another version that nobody let stand in is not taken for it. A map whose title has a border of a package that is not here says
so in the line about packages, also when that is all it lacks. The packages' cards count borders and show them round the word "Title", and can be narrowed to those with some. Guard:
`ui-egui/it::finish::a_packages_borders_are_offered_by_its_tick_and_kept_without_it`.

## Newcomer corrections

The Title field asks for a title and refuses a blank one in the panel's own words, including when applied on leaving: `ui-egui/it::finish::a_title_box_is_added_changed_and_removed`. The Symbols sheet always offers Asset packages even with Kinds folded in a short window: `ui-egui/it::symbols::packages_are_reachable_with_kinds_folded_in_an_860_high_window`.

Package cards containing title borders give their drawings twice the usual room, bounded by the card width and with fewer pictures where needed: `ui-egui/lib::panels::packages::tests::border_cards_give_their_drawings_more_room_and_fit_a_narrow_card`.

**The side a door or window faces (D385).** Door or window puts it facing the side of the wall that is clicked; on the body of a wall with a room on one side only, the room. The canvas shows its gap and an arrow to that side before the click, worked out by the same `canvas::steps::OpeningAim`. Turn round in its Properties, and Alt with an arrow that points more across the wall than along it, face it the other way (`battle.set_opening`), said: `ui-egui/it::battle_rooms::a_door_in_a_slanted_wall_is_turned_and_slid_by_arrows`, `ui-egui/it::battle_rooms::a_door_faces_the_side_of_the_wall_that_is_clicked`, `ui-egui/it::battle::a_room_and_its_door_are_drawn_slid_and_undone_by_keyboard`.
