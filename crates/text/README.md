# fantasymapcraft-text

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

Names on the map (HP-07; N-W-13, N-S-11). Fonts come in as bytes; a label's text is shaped (bidi runs,
a face per grapheme from the style's fallback chain, HarfRust), laid out at a point or along a curve
cluster by cluster, and leaves the crate as glyph polygons on the grid with its footprint and halo,
the same bits on every target (architecture §10.4 Q5). Pure functions: no document, no commands, no
I/O, no font discovery. The design and its open questions: hard problem HP-07's solution note, in
the private plan.

## Layer and dependencies

Layer L4. Depends on: base, geom. Used by: derive, packtool.

## Public API

- `Face` (`new` from owned bytes, `from_static`; `units_per_em`, `ascender`, `descender`,
  `has_char`), `FontSet` (`new`, `faces`, `face`, `primary`, `len`): faces parsed and checked, in
  fallback order; bounds `MAX_FONT_BYTES`, `MAX_FACES`. A face is refused when its bytes exceed
  `MAX_FONT_BYTES`, hold no readable font at the index (a font with no glyphs included), or its
  units per em are outside 16..=16384. Its ascender and descender are clamped to 0..=4 ems (a face
  stating no line metrics gets 0.8 and 0.2 em; a non-finite metric becomes 0).
- `layout(text, style, fonts, anchor, limits, budget) -> Layout`: `TextStyle` (`size` in map units,
  `tracking`, `leading`, `align`, `weight`, `halo`; `check`), `Align` (`Start`, `Centre`, `End`), `Anchor`
  (`Point`, `RotatedPoint { point, pivot, turns }`, `Curve { points, offset }`: a polyline on the grid, flattened by the caller),
  `TextBudget` (text bytes, lines, clusters, curve points, flattening tolerance, the boolean's
  budget; clamped to `MAX_TEXT_BYTES`, `MAX_LINES`, `MAX_CLUSTERS`, `MAX_CURVE_POINTS`).
- `Layout`: `clusters` (`PlacedCluster`: line, text bytes, direction, face, glyphs, baseline `start`
  and `end` (`end` is `start` plus the cluster's width along its frame, never reversed), advance,
  missing), `glyphs` (`PlacedGlyph`: cluster, face, glyph id, outline on the grid), `ink`,
  `footprint`, `bounds`, `halo`, `bound`, `warnings`. A cluster's width is its glyphs' advances
  scaled to map units, never negative. Its `advance` is the unscaled step to the next cluster: the
  width plus tracking, except in joining scripts and for a line's last cluster, whose advance is
  the width alone. On an offset curve the arc a cluster takes is its advance scaled by the
  curvature factor; the reported `advance` is not scaled.
- `LayoutWarning` (`MissingGlyphs`, `UnreadableGlyphs`, `TooTight`, `Overflow`, `Flipped`) and
  `TextError` (with `TooManyVertices`), both implementing `Explain`. Constants `BOUND_EM`, `MIN_RADIUS_EM`, the style's
  ranges (`MIN_SIZE_MU` … `MAX_OFFSET`), `MAX_OUTLINE_ELEMENTS`.

## Invariants

1. A cluster is never split: every cluster starts and ends between graphemes, the clusters cover
   the text once, and each cluster's glyphs are drawn by its one frame, on a curve too; Arabic
   letters join: `text/it::shape::clusters_are_never_split`.
2. Mixed-direction text keeps the bidi order: left-to-right runs read left to right, right-to-left
   runs right to left, each where UAX #9 puts it: `text/it::shape::mixed_direction_text_keeps_its_order`.
3. Characters no face has are reported by byte and character and drawn as the face's missing-glyph
   box, never dropped. Only those characters are named for a cluster, not the covered ones in it,
   unless no character of the cluster lacks coverage, when every character of the cluster is
   named. `boxed` is true when every missing glyph drawn is a box and false when a missing glyph
   is blank (its outline resolves to nothing, so nothing is drawn):
   `text/it::shape::missing_glyphs_are_reported`,
   `text/it::shape::a_blank_missing_glyph_is_reported_unboxed`.
4. On a curve every cluster's whole baseline lies within the stated bound (`Layout::bound`,
   `BOUND_EM` of the size) of the lifted curve — under each cluster, the curve moved along that
   cluster's frame normal by the line's offset, later lines lowered by their leading, its straight
   run-on past an end included — or the cluster is in
   a `TooTight` range; a radius under `MIN_RADIUS_EM` of the size puts it there too. The check is
   against the lifted curve's vertices under the cluster and its points under the cluster's ends,
   so it bounds the distance everywhere between samples, on zigzags and scribbles too. On gentle
   arcs nothing is reported; a bend too tight is reported where it is, and the label is still laid
   out in full:
   `text/it::path::glyphs_stay_within_the_bound_of_the_curve`,
   `text/it::path::every_cluster_is_within_the_bound_or_reported`. A line set off the curve keeps
   its letter spacing round a bend, and one that runs past the curve's end is reported:
   `text/it::path::lines_set_off_a_curve_keep_their_spacing_and_report_overflow`.
5. A curve drawn right to left is followed the other way and reports the flip, so the label reads
   upright. With `Centre` the placement is identical to the forward curve's; `Start` and `End`
   swap, so the label stays at the same end of the curve as drawn (the forward curve's opposite
   alignment): `text/it::path::a_label_drawn_right_to_left_flips`. An anchor's `flip` asks for the other way.
6. The same inputs give the same bits on one thread or many:
   `text/it::path::the_same_label_lays_out_the_same_bits_on_one_thread_or_many`. Whatever the
   tracking (down to −0.5 em) and with marks that have no base, every cluster stays upright and
   the footprint holds the ink and the halo:
   `text/it::shape::negative_tracking_and_lone_marks_stay_upright_and_inside_the_footprint`; so it does with a letter weight,
   `text/it::path::heavier_letters_hold_the_lighter_ones_and_stay_inside_their_footprint`.
7. Every setting and budget is checked before work and refused by name; malformed font bytes,
   empty and huge text, absurd sizes and curves are refused or laid out, never a panic:
   `text/it::hostile::every_setting_out_of_range_is_refused_by_name`,
   `text/it::hostile::labels_past_the_budget_are_refused_before_work`,
   `text/it::hostile::malformed_font_bytes_are_refused_or_lay_out`,
   `text/it::hostile::hammered_font_bytes_never_panic`,
   `text/it::hostile::absurd_sizes_and_curves_are_laid_out_or_refused`; a label's glyph vertices
   are counted against one budget as they are drawn, each charged what it was flattened into even
   when it resolves to nothing: `text/it::hostile::glyph_geometry_is_counted_against_one_budget_before_work`,
   `text/it::hostile::a_glyph_placed_twice_past_the_budget_is_refused_before_the_second_is_kept`,
   `text/it::hostile::glyphs_that_resolve_to_nothing_are_charged_what_they_were_flattened_into`
   (a hairpin face built in the test).
8. A glyph whose outline cannot be read whole — the bytes are damaged, the outline passes
   `MAX_OUTLINE_ELEMENTS`, a point is not finite, or a segment comes before any move — draws
   nothing (its placed outline is empty) but keeps its place: the pen still takes its advance, so
   cluster widths, advances and starts are a sound face's. Such a cluster is reported as
   `UnreadableGlyphs`, naming its characters that some face has (characters no face has are
   reported missing): `text/it::hostile::a_damaged_glyph_is_unreadable_but_keeps_its_place`. A
   glyph a sound font leaves without an outline (a space) is complete and blank, not unreadable.
9. A letter from a fallback face does not pull the next letters into it: each grapheme takes the first face that has it (base and marks together), but inside a word of a joining script (Arabic and the like) a letter stays in the face before while it has it; graphemes with no letter or digit keep their neighbours' face when both sides share it (#859):
   `text/it::shape::letters_after_a_fallback_letter_go_back_to_the_first_face`.
10. Tracking is added after a cluster only outside joining scripts, and never after a line's last
   cluster (see `advance`): Arabic at nonzero tracking is placed exactly as at zero tracking,
   starts and advances alike, where Latin moves:
   `text/it::shape::tracking_is_skipped_inside_joining_scripts`.

## Contracts

- On the grid (E5.4): shaping and outlines are in font units (the font's integers; skrifa draws
  unhinted, with no size); after that only `+ − × ÷ sqrt` in a fixed order, control points rounded
  half to even onto the grid and flattened by `geom`'s canonical flattening; the halo is `geom`'s
  `grow` (integer outline, round joins stepped within the flattening tolerance). Its `clippy.toml` carries geom's
  canonical-arithmetic bans, and it is in `cargo xtask determinism`'s geometry list. The four-target
  determinism cases (DT) come later.
- Layouts are derived, never stored (`derive` lays labels out, `crates/derive/src/build/labels.rs`; TE3's commands store labels).
- Sizes are in map units (labels scale with the map). Faces are the caller's: tests and packtool use
  craft-fonts' stand-ins (Source Serif 4, Noto Sans Hebrew, Arabic, Devanagari) until R4-FN1.
- Warnings are for the user (rule 15): TE3's commands and the GUI show them.

## Status

#659: `Anchor::RotatedPoint` turns point blocks with canonical sine/cosine before outlining,
including the offset about the original anchor. Zero takes the original layout unchanged.
The turned place, not the one before the turn, has to be on the map.
Guards: `text/it::path::a_point_turn_rotates_its_frames_and_keeps_ink_inside_the_footprint`,
`text/it::path::a_turned_point_is_checked_against_the_map_where_it_ends_up`.

#859: a run goes back to the first face after a letter from a fallback face ("Hold Kaλon Fen" was in the fallback face from "λ" on); spaces and punctuation between two fallback letters stay in their face; no kerning across a face change.

R5 TE1: faces from bytes and fallback sets, shaping with bidi and per-grapheme fallback, multi-line
labels at a point and along a curve, glyph outlines on the grid, footprint and halo, warnings; the
specimen sheet is packtool's `text` command.
Since R5 TE2 `derive` lays stored labels out with it and `render` draws them.
Not here, by plan: label commands and text styles
from the pack (TE3), the label tool (V7), placement assistance, labels bound to objects, vertical
text, kashida, language-specific forms and user OpenType features. A curve too tight is reported,
not smoothed; glyphs are placed rigidly per cluster, not bent; lines set off a curve take the
curvature correction, the curve itself is not offset; tracking is skipped inside joining scripts.

## Read first, by task

- Shaping and fallback: the module doc of `src/shape.rs`; faces: `src/font.rs`.
- Placement: the module doc of `src/layout.rs`, then `src/curve.rs`; outlines on the grid:
  `src/outline.rs`.
- Tests: `tests/it/main.rs` (faces and helpers), `tests/it/shape.rs`, `tests/it/path.rs`,
  `tests/it/hostile.rs`.

## Checks

`cargo test -p fantasymapcraft-text`, `cargo clippy -p fantasymapcraft-text --all-targets -- -D warnings`,
`cargo xtask wasm`, `cargo xtask determinism --static`; the sheet: `cargo run -p fantasymapcraft-packtool -- text`.
