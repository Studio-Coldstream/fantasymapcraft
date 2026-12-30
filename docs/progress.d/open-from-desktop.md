# A map named when the app starts is opened

`fantasymapcraft isle.fmap` opens that map, which is what a file manager runs for a double click. If the editor first asks about a map
to recover, the file is opened after the answer. `--version` and `--help` answer; more than one file, or an option there is not, is
refused with the reason.

A released app on Windows opens no console window beside it. Why it could not start is said in a dialog on Windows and macOS.

Not yet: macOS gives a double-clicked file to an app in another way, which the window library does not pass on.

Crates: `ui-egui`, `fantasymapcraft`. Roadmap: R8 P1, begun.
