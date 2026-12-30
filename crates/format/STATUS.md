# fantasymapcraft-format: status history

The companion of [the agent card](README.md): superseded Status entries moved here from the card (#543). `cargo xtask cards` checks every test and path named here as it checks the card's.

## R7 §3: wall plans checked by battle

A Battle map's wall plan (`doc::WallPlan`) is checked by `battle::stored::read` on every bundle read (before the map is built) and every patch that writes one (`ObjectInsert`, `ObjectReplace`, `ObjectRestore`): `doc` checks its shape, `battle`, which is above `doc`, that its walls meet only at their ends, each room is one face and every opening fits on its wall. Refused as `FormatError::Plan`. No tag or codec changes: a plan travels as an object's payload. Guards: `format/it::hostile::wall_plans_from_hostile_bytes_are_refused_or_a_plan` (a hammer over a Battle bundle's document, and crossing walls, a corner off its line, an opening wider than its wall and a room torn open refused in a bundle and in a patch); the specification test's Battle map holds a plan and a grid in feet (`format/it::spec::the_specification_names_every_field_and_kind_of_a_map`). A bundle holding a second plan or a next id outside 1 to `doc`'s `MAX_PLAN_ID`, and a patch adding a second plan (what recovery replays), are refused by `doc`'s checks (review of #883): `format/it::hostile::a_second_wall_plan_or_a_counter_past_the_largest_is_refused_in_a_bundle_and_a_patch`.

## Earlier status

- P1b-D3b: a chunk patch was bound to its base (`before`) by the outlines' trees' keys (constant time) and the full content of every entry and base run, hashed at each build and apply (three times for a drawn stroke), in the same order as `doc`'s whole-object validation in every apply (since #328 3c-3 only a replay's): measured per patch on a coast whose fill is 15k / 60k / 250k vertices, 0.8 / 3.2 / 13.3 ms (build 1.1 / 3.6 / 13.9 ms, apply 2.1 / 7.5 / 30.5 ms, of which `doc`'s whole-object validation 1.0 / 4.0 / 16.2 ms; the whole write it replaced encoded in 6.9 / 28 / 187 ms). Immutable shared entries with a key made at construction (P1b-M1) would remove it; P1b-M1a on the card did, by content keys with the legacy hash kept as a fallback.
- R5 V3b (C10): the title record was then the last patch variant; R4 K1's `look` and `object_style` came after it.

## Stack edits and settles

- P1b-T3 (D128): the stack entry edit (additive tag `stack_entry_edit`: `id`, `before`, `index`, `entry` left out for a
  removal, `insert` left out when false, `outline` left out when empty), what `painted_patch` gives when one entry below
  the top is replaced, taken out or put in (a deletion's undo, the coordinator's reading of D128) and the base is kept; every other change gives the patch it gave before. No existing tag, field or byte changes; a
  build before it refuses the tag by name (serde's unknown variant).
- P1b-T4 (D130): the settle record (additive tag `stack_settle`: `id`, `before`, `settled` left out when 0, `restore`
  left out when empty, `base` (`set` or `clear`, never `keep`), `outline` left out when empty), what `painted_patch`
  gives when the base changes and the stack loses entries from its bottom or gains them there. No existing tag, field
  or byte changes (the frozen fixtures and digests pass unchanged); a build before it refuses the tag by name.

D338: `Patch::CoreAdd` and `Patch::CoreRemove`; `diff` adds first the layer only the target has and takes away last the one it has not, both read as empty where they
are not: `format/it::later::a_layer_comes_with_its_edit_and_goes_with_its_undo`.

#175: a group's layers lie together in every file written, and in every map `bundle::read` gives: a draft's file where they do not opens with them put together
(`Opened::gathered`), a final version's is refused. `bundle::read_checkpoint` leaves them, for a journal's patches name places in that list; the engine puts
them together after the last. No patch changed: `NodeAdd` still puts a node on top of the list and `NodeMove` moves one node.
`format/it::bundle::a_drafts_groups_that_lie_apart_are_put_together_and_never_written_so`.

What nothing used is gone from the draft (docs/map-format.md §5.7): `former` steps over it in a draft's document (`bundle::read`) and in a patch that does not read
otherwise, in development builds alone; a final file with it is refused. Every file lists `short-settings`, for the programs before need the grain that is gone.
`uses::DRAFTS` are the features of the drafts, which `FEATURES` is while version 1 is one; it is empty once it is final, and they are read in drafts' files as
before. Guards: `format/it::bundle::a_drafts_file_opens_without_the_fields_that_are_gone` (a file by the code before),
`format/it::patch::a_patch_with_the_fields_that_are_gone_is_read_without_them`, `testkit/it::golden::a_drafts_map_with_what_is_gone_looks_as_it_did`.

A journal's edits know a settled run by all that is in it, so the channels that are gone are kept while a draft's journal is replayed
(`bundle::read_checkpoint`, `Patch::decode`: read under a name of their own, `RunOutput::FORMER`) and taken out after the last edit (`Map::without_former`), which a new
checkpoint then holds: `testkit/it::golden::a_drafts_journal_that_knew_channels_that_are_gone_is_replayed_whole`, a folder by the code before. `former` copies the text
but for what is gone, each at its own place and of its own form, so damage beside it stays damage:
`format/it::bundle::damage_in_a_drafts_file_is_not_stepped_over`, `format/it::patch::damage_in_a_drafts_patch_is_not_stepped_over`.

A place in a town of a kind this program does not know is refused at opening, in a journal and at saving (`check_places`, by `city::is_key`: a street's rows, a quarter's rows,
back buildings of two ranks and trees, a wall's towers and gates; a lot's number is below 2³¹; only woods, streets, quarters and walls place things), so that a later
version may give one a meaning: `testkit/it::places::a_place_in_a_town_of_a_kind_that_is_not_known_is_refused_with_plain_words`,
`testkit/it::places::a_journal_with_a_place_that_is_not_known_is_refused_and_kept`. The golden maps have each kind:
`testkit/it::golden::the_golden_maps_have_every_kind_of_place_in_a_town`. All 69 maps at hand, with 7,659 such things in towns and 21,809 in woods, open as before.

## Bundle caps (#359)

- #359: default bundle caps are 128 MiB per entry, file and total (3 entries): twice the V2/V3c
  250k-coast / 20k-symbol map's measured 35,469,296-byte document and 35,469,902-byte bundle,
  rounded up to powers of two of MiB. No codec changes; smaller saves keep their bytes (invariant 1).
  The hostile caps test includes a tiny archive declaring an absent entry one byte over the new cap.

## Things drawn as a pack's (D364)

`drawn_as` of a title box, a ground, a room, a wall and the map's own ground is in the objects and settings whole; no patch was added, and a map without one has the
bytes it had. A map is refused with one whose pack it does not list, so `diff` writes the target's list of packs before the first object that needs it, and
takes a `drawn_as` whose pack goes off its object before that, locked layers and objects too. A map that ends with none has its patches in the order they always had.
Guards: `format/it::revert::title_border_packs_precede_their_references_in_both_replay_directions`,
`format/it::revert::future_drawing_packages_replay_before_references_in_both_directions`. The drafts list `title-border` and `drawing-references` in `uses`.
