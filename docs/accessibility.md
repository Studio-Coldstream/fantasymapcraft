# Accessibility: what is checked, and how

The criteria are the project's own (synthesis §5.4, rule 21) and the suite's standard, "Accessibility" in
storytold/craft-contrib, which follows WCAG 2.2 AA. The states are the [scorecard's](scorecard.md), and `cargo xtask scorecard` checks
this page too. The tests are in `crates/ui-egui` and read the accessibility tree the program gives the system.

**Nobody has used the editor with a screen reader yet.** The tree is checked by tests only: what NVDA, VoiceOver or Orca say is unknown.

| Promise | State | Checked by | Not checked |
|---|---|---|---|
| A whole map by keyboard alone, from the start screen to the exported picture | checked | `ui-egui/it::a_world_map_is_made_painted_labelled_and_exported_by_keyboard_alone`, `ui-egui/it::keyboard::a_city_map_is_made_and_exported_by_keyboard_alone`, `ui-egui/it::keyboard::a_battle_map_is_made_and_exported_by_keyboard_alone` |  |
| Objects are reached, selected, renamed and deleted by keyboard | checked | `ui-egui/it::rename_lock_duplicate_and_delete_run_from_properties_by_keyboard`, `ui-egui/it::a_polygon_selection_is_made_by_keyboard_alone` |  |
| Objects are moved, turned and resized by keyboard | checked | `ui-egui/it::points::canvas_arrows_nudge_the_selection_and_shift_moves_farther`, `ui-egui/it::transform::the_keyboard_turns_and_resizes_as_the_handles_do` |  |
| Points are edited by keyboard | checked | `ui-egui/it::points::keyboard_only_select_edit_focus_nudge_insert_delete_and_escape` |  |
| Openings slide along their wall by keyboard | checked | `ui-egui/it::battle::a_room_and_its_door_are_drawn_slid_and_undone_by_keyboard` |  |
| Tab comes back round; no trap | partly | `ui-egui/it::start::the_start_screen_is_used_by_keyboard_alone`, `ui-egui/it::large_text::every_control_the_keyboard_reaches_is_in_sight_at_twice_the_text_size`, `ui-egui/it::large_text::tab_goes_through_every_sheet_in_sight_at_twice_the_text_size` | it is checked on the start screen, a new map of each kind with Properties and Export, and ten sheets of a World map; that it passes every control, on the start screen only |
| Tab goes as a row is read, and F10 goes to the menus | partly | `ui-egui/it::reading::tab_goes_along_a_row_as_it_is_read` | rows other than the title bar and the zoom controls |
| The control with the keyboard is in sight, in a window as small as text at 200 % leaves it | partly | `ui-egui/it::large_text::every_control_the_keyboard_reaches_is_in_sight_at_twice_the_text_size`, `ui-egui/it::large_text::tab_goes_through_every_sheet_in_sight_at_twice_the_text_size` | the forms of most commands, which are made alike |
| Every control has a name, and says whether it is on | partly | `ui-egui/it::controls::every_control_has_a_name_its_state_and_room_to_be_hit`, `ui-egui/it::controls::every_commands_sheet_has_controls_with_a_name_a_state_and_room_to_be_hit` | controls that are greyed out, scroll bars, the side panel's edge and list rows; sheets with something selected. Every tool and every command's sheet in the three modes and the start screen are |
| Controls are at least 24 points high and wide | partly | `ui-egui/it::controls::every_control_has_a_name_its_state_and_room_to_be_hit`, `ui-egui/it::controls::every_commands_sheet_has_controls_with_a_name_a_state_and_room_to_be_hit` | the same controls; scroll bars are narrower (the wheel and the keyboard scroll), and the side panel's edge is 10 points wide (the arrow keys move it) |
| What changes away from the keyboard is announced | partly | `ui-egui/it::battle::rooms_joined_by_keyboard_and_undone`, `ui-egui/it::map_scale::layer_size_keyboard_changes_the_drawing_and_undoes_once` | what is said goes through the status line, a live region; few tests look at the region itself |
| Text has 4.5:1 contrast and controls 3:1, in every theme | partly | `ui-egui/lib::theme::tests::text_and_controls_keep_their_contrast_in_every_theme` | what a panel draws; the themes' pairs of colours are |
| Two high-contrast themes: text 7:1, edges 4.5:1 | partly | `ui-egui/lib::theme::tests::text_and_controls_keep_their_contrast_in_every_theme` | the same |
| Text at up to 200 % | checked | `ui-egui/it::reading::a_look_keeps_the_text_size_and_less_motion_stops_the_rest`, `ui-egui/it::large_text::every_control_the_keyboard_reaches_is_in_sight_at_twice_the_text_size` |  |
| Less motion | checked | `ui-egui/it::reading::a_look_keeps_the_text_size_and_less_motion_stops_the_rest` |  |
| The choices are kept | checked | `ui-egui/it::reading::the_looks_chosen_are_kept_for_the_next_start` |  |
| Colour is never the only signal | not checked |  | no test; the code was read and pictures of the window looked at |
| The editor is usable with a screen reader | not checked |  | nobody has tried NVDA, VoiceOver or Orca |

## Not done

- **Of the system's own settings only light or dark is followed** (View, Same as the system, unless another look is chosen): high
  contrast, less motion and text size are chosen in View, because the window library does not pass them on.
- **The map's own picture** can have any colours: a look or a person's palette is not checked for contrast.
- **Translated names**: English is the only language until the translations exist.
- **The exported files**: PDF and SVG exports carry no description of what is drawn.
