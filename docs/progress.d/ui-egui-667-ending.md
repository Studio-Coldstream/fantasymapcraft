# A file name typed without its ending is saved and exported with it (#667)

- Crate: `ui-egui` (`src/app/names.rs`, new; `files.rs`, `export.rs`, `panels/prompts.rs`). No roadmap item moved.
- Save, Save as… and the Save a close asks for add `.fmap`, and an export its format's ending, when the name chosen in
  the system's dialog lacks it (any letter case counts as having it). Any other ending is part of the name and stays:
  `harbour.v2` is saved as `harbour.v2.fmap`, and `harbour.png` exported as a PDF is `harbour.png.pdf`.
- The system's dialog asked about the name as typed. So when the completed name is already there, the editor asks
  "Replace the file?" (`Prompt::Replace`; Cancel has the keyboard, Escape cancels) and writes nothing until Replace is
  chosen, the map's own file included. A save tells by claiming the name, so a file made there meanwhile is asked about
  too; Replace then goes through the checks any destination does (another window's open map and a file that is no map
  are refused). An export looks just before it starts. Cancel at a close goes back to "Save changes?".
  The question goes with the map it was asked for, when that is replaced or closed, and a second one is refused while
  one is open.
- An export suggests the map's file name, without `.fmap`, while the map has a file and its title is the default one
  (`Untitled`); otherwise the title, as before.
- The command line and the automation interface are unchanged: they write to exactly the path they are given.
- Guards: `ui-egui/it::saving::a_map_name_without_its_ending_gets_it_and_a_taken_one_is_asked_about`,
  `ui-egui/it::saving::a_taken_name_at_a_close_is_asked_about_and_the_close_goes_on`,
  `ui-egui/it::export::an_export_name_without_its_ending_gets_it_and_a_taken_one_is_asked_about`,
  `ui-egui/it::export::a_replace_question_goes_with_the_map_it_was_asked_for`,
  `ui-egui/it::export::an_export_suggests_the_files_name_until_the_map_has_a_title`.
