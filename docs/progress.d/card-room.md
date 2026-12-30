# Cards may have more than one companion, by topic

`xtask`: `cargo xtask cards` takes `STATUS-<topic>.md` files beside `STATUS.md`, each linked from its card and held to the same rules, at most four a card. A card and its companion could both be full, so a change had nowhere to say what it did.

`ui-egui`, `engine`, `tools`, `derive`: text moved word for word, with a summary left where it was. The work off the frame goes to `ui-egui`'s and `engine`'s `STATUS-frame.md`, the City commands to `tools`' `STATUS-town.md`, and the longest entries of each card to its companions. No behaviour changes.

No roadmap item changes state.
