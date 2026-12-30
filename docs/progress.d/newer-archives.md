# A later version may change how the map file is packed

A reader now looks at a file's first two entries (`mimetype` and `meta.json`) before anything else, and before the file's
size. So a map that a later version packs another way, or that is larger than this version opens, is refused with "needs a
newer version" and the name of the one that saved it, not as "not a map file". The written rule (`docs/map-format.md` §5.3)
now fixes only that start: packs inside the file or very large maps can come later.

Crates: `format` (`bundle::needs_newer`, `zip::stored_at`), `ui-egui`, the CLI. Roadmap: R8 F1.
