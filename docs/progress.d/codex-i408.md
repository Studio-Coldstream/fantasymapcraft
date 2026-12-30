# Readable default place names at whole-map scale

Engine development names themes now scale their em with the default new-map
extent (7/256 of its full width) for World and City, currently 56 map units. Source Serif capitals target
about 15 pixels on an 800-pixel whole map, above the 1.5% readable floor. Halos
retain their 0.1-em proportion (5.6 map units, written cleanly in TOML). Tools tests export both modes via
the registered label and PNG commands and measure dark capital ink, excluding halo.
The City restyle fixture grows to remain larger than the default.

The development pack content hash changes again: old exact-hash paper references
refuse resolution and unfinished old dev-brush recovery strokes are retained but
refused as changed brushes. Preset-based existing labels redraw at the new size.
World Parchment still obtains names through the development theme fallback; a
Parchment-owned names style belongs in a separate pack follow-up. No packs changed.
Advances R5.5 (labels and text); no roadmap checkbox changes.

Sizing trace: derive multiplies the preset size by the label override scale;
text scales font-unit outlines by size / units_per_em before grid rounding.
The size is an em, not a cap height or screen pixels. The old 2-unit em is
subpixel at an 800-pixel whole-map view, rather than 12 map units tall.
Regression check: temporarily restoring 2-unit ems and 0.2-unit halos makes both
World and City fail the new test (no dark capital rows); restored defaults give
15/800 in each mode. Existing label tests still pass. The selection test's fixed
one-unit box margin now uses only the 5.6-unit halo width to enclose the halo;
the City larger-style fixture changes from 4 to 112 units, retaining its assertion.
