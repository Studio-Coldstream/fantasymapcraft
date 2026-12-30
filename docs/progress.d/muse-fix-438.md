# ui-egui: the start screen rests while a recent map's disk doesn't answer (#438, #435)

In `fantasymapcraft-ui-egui` (with `Source::file_len` in `base`, its platform and testkit
implementations): a held recent-map probe no longer asks for a timed repaint every 100 ms —
its worker wakes the window when it answers — and an empty recent list starts no probe. A
saved map's preview now admits its read at the file's own length, read first through the file
capability, refusing a file that grew past the admitted length; the read cap stays the hard
limit. No roadmap item changed.
