# A map from a newer version opens to look at, and is never damaged

A map file saved by a later version of the program opens when that version says this one can show it right (R8 F1c, D90). What
this version does not know is left out and named. The map can be looked at and exported, every edit and save is refused in
plain words, and its file is never written. Save a copy (the title bar's button, Ctrl+S, or `fantasymapcraft-cli copy`) writes
what this version knows as a file of its own, which can be edited. A map that needs the newer version is refused, as before.

In `format` (the reader and what it leaves out), `engine` (`Session::newer`, `Session::save_copy_to`), `ui-egui` and
`fantasymapcraft-cli`; `testkit::newer` makes such files for tests. `docs/map-format.md` §5 and §6 say what a later version may and may not
do; nothing else has to change in the format before it is frozen.
