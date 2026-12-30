# The editor remembers its settings

The theme, the text size and Less motion are there the next time the editor starts. They are in `config.toml` in the app's data
folder, read and written by craft-libs' `craft-settings`: a file that cannot be read is kept beside it and said, and never stops the
editor.

`settings.set` works, with no map open too: `appearance.theme`, `appearance.text_size` and `appearance.less_motion`. A program connected
to the editor changes the same settings as the View menu does. An agent or a command of its own does not keep them, and says so.

Crates: `engine`, `platform`, `ui-egui`, `mcp`. Roadmap: R8 A1.
