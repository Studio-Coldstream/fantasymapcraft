# ui-egui: the layer list shows where a selected symbol is (#445)

The `ui-egui` layer list marks a collapsed fill holding a selected symbol and says
so in its translated accessible name. The first 200 object rows and fill children
are followed by up to 20 selected rows in their existing order; remainder counts
exclude those extra rows. Selection changes scroll once without moving focus.
Rows are cached by view, history, expansion, language and selection generation;
selection changes reuse the order index, and idle frames reuse both caches.

A regression test confirms hiding and showing a fill leaves the symbols of a fill
that avoids it exactly unchanged. Fill-name truncation already uses the label-name
cutter in `tools`, so no truncation change was needed. No roadmap item changed.

Offline work omits network issue/PR searches. The accessibility standard was not
available locally; the change follows AGENTS rule 21 and existing AccessKit patterns.

Review fixes preserve tree focus and scrolling across selection commands, announce discarded renames, and reset counts between maps, with regression tests.
