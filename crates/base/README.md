# fantasymapcraft-base

Agent card (a stub: invariants and contracts are not all listed yet). `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The vocabulary every other crate shares: ids, seeds, units, limits, messages, input samples, canonical arithmetic,
BLAKE3, the file capabilities and the clock and parallelism traits. It has no file system or clock of its own:
`platform` implements `Clock` and `WallClock` for it.

## Layer and dependencies

Layer L0. Depends on: none. Used by: fantasymapcraft, battle, brush, brush-model, city, cli, derive, doc, engine, feelrig, format, geom, gpu, journal, lines, marks, mcp, pack, pack-build, packtool, paper, platform, region, render, scatter, stroke, testkit, text, tools, ui-egui, web, worldgen.

## Public API

- `ids`: `ObjectId` (`from_raw`, `raw`, `is_derived`, `derived`), `MapId` (bytes and text, `BadMapId` on a bad spelling),
  `CommandId`, `TxId`, `InvocationId` (1 to `MAX_INVOCATION_ID` bytes), the never-rewinding `IdAllocator` (`new`, `from_floor`,
  `floor`, `raise_floor`, `allocate`, `allocate_range`) with `IdRange` (`first`, `count`, `end`, `iter`) and `IdsExhausted`;
  `seed`: `Seed` and `Seed::for_transaction`.
- `units`: `Mu` (`to_quanta`), `Quanta` (`to_mu`), `ScreenPx`, `QUANTA_PER_MU`; `limits`: `Limits` (`with_max_extent_mu`,
  `max_extent_mu`, `max_extent_quanta`, `check_coordinate`), `DEFAULT_MAX_EXTENT_MU`, `MAX_EXTENT_MU_CEILING`, `BadExtent`, `OutsideExtent`.
- `message`: the English-keyed `Message` (`new`, `plural`, `with`, `key`, `plural_form`, `args`, `english`), `Plural`, `Arg`,
  the error contract `Explain`, and `unwritable`: what no name or heading a person gives may have.
- `sample`: `Sample` (`check`, refusing as `BadSample`), `Tool`, `Tilt`.
- `blake3`: `hash`; `Hasher` (`new`, `new_keyed`, `new_derive_key`, `update`, `finalize`, `finalize_xof`). There is no public
  free `derive_key` function (the crate-internal one serves `ObjectId::derived` only).
- `canon`: `round_half_even`, `to_grid`, `canon_sin_cos`, `tolerance`, `wang_cubic_steps`, `disc_vertex_count`, `DiscRefusal`.
- `io`: `DirCap`, `Source` (with its `file_len` and `read_to_end` defaults), `Sink`, `Name`, `TempName`, `Entry`, `EntryKind`,
  `LockGuard`, `ReplaceTarget` (its `write_durable`, `write_durable_with` and `write_durable_over_with`), `OwnedDir` (`sweep_temporaries`), `PathRequest`,
  `IoRefusal` with `RefusalKind`, the durable writes `write_durable`, `write_durable_with`, `write_durable_over` and, for what is written as it is made, `write_durable_over_with` (each keeps who may open the file, by `DirCap::admit`, or answers that its owner alone may, `Access`; over what the caller `Found` alone, by `DirCap`'s `publish_new` and `exchange`, or `take_aside` and `mark` where files are not swapped; a `Doubt` where it cannot leave a file as it was) and `remove_looked_at` (a file only while it is what was looked at), `TEMP_SUFFIX`, `NAME_MAX`, `PATH_MAX`,
  and the `Authority` trait (`describe`, `open_read`, `replace_target`, `stat`, a file's `FileStamp`, `identify`, its `FileId` whatever its spelling;
  refused by default, R5 V3d) with `AuthorityKind` and `FileId`.
- `clock` and `parallel`: the `Clock` and `WallClock` traits, the `Parallel` trait, `parallel::map` (results in input order), `parallel::Bounded` (at most so many at once) and `parallel::Threads` (this thread and a few more for one long job, such as an export's picture; one alone on wasm).

## Invariants

1. Canonical arithmetic gives the same bits on every target, for finite inputs: `base/it::canon::sine_and_cosine_bits_are_the_recorded_ones`, `base/it::canon::rounding_ties_go_to_the_even_neighbour`, `base/it::canon::tolerance_golden_cases_take_the_larger_arm` (both arms of the `max`).
2. Allocated ids are never handed out twice: the allocator never rewinds, and its persisted floor is restored as a maximum (`raise_floor` keeps the largest), so an id below every restored floor stays handed out. Derived ids live in their own namespace, so none equals an allocated one; two derived ids can still collide by chance (about 2⁻⁶³ per pair), which the engine detects and refuses: `base/it::ids::the_allocator_never_rewinds_across_a_persisted_floor`, `base/it::ids::derived_ids_never_meet_allocated_ones`, `base/it::ids::a_zero_range_is_one_id_and_the_next_id_differs`, `base/it::ids::a_range_crossing_the_allocated_end_is_refused_with_the_allocator_unchanged`, `base/it::ids::invocation_ids_are_one_to_128_bytes`.
3. BLAKE3 matches the published vectors: `base/it::blake3::matches_the_published_vectors`.
4. `Limits` read from hostile bytes is refused or valid (its extent inside the boolean kernel's range), never a panic: `base/it::hostile::limits_from_hostile_bytes_are_refused_or_valid`, `base/it::values::extents_stay_inside_the_boolean_kernels_range`.
5. A durable write leaves the old content or the new, never a mix, after a crash at any step: `testkit/it::durable_write::durable_write_leaves_old_or_new_content_after_a_fault_at_any_step` (`crates/testkit/tests/it/durable_write.rs`:42).
6. A write over a file others may write too replaces only what its caller looked at, and takes a new name only while it is free: `testkit/it::durable_write::a_write_over_a_shared_file_replaces_only_what_was_looked_at`, which also names the one moment left, right before the rename, where a folder has neither a swap nor a step that takes a file aside, or a new name has to be claimed with an empty file. What is written into the old file at any moment is kept but there: `testkit/it::durable_write::what_is_written_into_a_file_while_it_is_replaced_is_kept`. A removal is held to the same: `testkit/it::durable_write::a_file_that_comes_while_another_is_removed_stays`, and one that fails leaves the file where it is found (`was_called`): `testkit/it::durable_write::a_removal_that_fails_leaves_the_file_where_it_is_found`. A claimed name whose write fails is left, empty, and told: `testkit/it::durable_write::a_claimed_name_is_not_removed_when_the_write_over_it_fails`. The write, killed anywhere, leaves the old file, none, or the whole new one, and where the old one is taken aside it may leave none under the name with the old one beside it: `testkit/it::durable_write::a_write_over_a_shared_file_leaves_the_old_or_the_new_after_a_fault_at_any_step`. Where a folder has neither step (`platform`'s card says where) it looks right before the replacing rename, and a file put there between the two is lost. One taken aside goes back when the write does not go through, by a step that replaces nothing, or stays aside and is told: `testkit/it::durable_write::a_file_taken_aside_goes_back_or_is_told_where_it_is`, `testkit/it::durable_write::a_file_that_comes_while_the_old_one_cannot_go_back_stays`. A file it swapped out though nobody looked at it is swapped back, durably before the refusal; if that fails, the refusal is `InDoubt` and names the file it is kept as: `testkit/it::durable_write::a_file_that_cannot_be_swapped_back_is_told_and_kept`.

## Contracts

- Every crate rounds its stored geometry through `canon`, so stored results agree bit for bit (CONCEPT B.6); `.round()` sites that only place display or transient values (in `derive`, `tools` and `region`) are not stored geometry.
- An error that can reach a person implements `Explain` with an English `Message` (the translation key). `IoRefusal` explains itself by its `RefusalKind`, its English detail (the system's words and the name) a literal; its `Display` is that detail, for logs: `base/it::message::a_file_refusal_is_keyed_by_its_kind_with_its_detail_literal`.
- Callers check input samples with `Sample::check` before any work (the Hand checks its whole batch); an unchecked sample is not admitted: `base/it::values::sample_check_boundaries`, `base/it::values::samples_with_impossible_values_are_refused`.

## Status

- R5 CO2b: `Limits::widest`, what a stroke's place before its land was moved is checked against.
- The `base` vocabulary: ids, seeds, units, `Limits`, `Message`, `Sample`, canonical arithmetic, BLAKE3, the `Clock`, `WallClock` and `Parallel` traits. Complete for roadmap P0c's first step. `platform` implements `Clock` and `WallClock`; `Parallel`'s is `parallel::Threads`, or the host's own.
- The file capabilities (`base::io`), implemented natively by `platform::fs` and in memory with fault injection by `testkit`.
- The file authorities' trait, `base::io::Authority`, implemented in `platform` (the user's and the confined one).

## Read first, by task

- Any change: the module doc in `src/lib.rs`, then the module.
- File access: `src/io.rs` (architecture §4.2); arithmetic: `src/canon.rs` (CONCEPT B.6).

## Checks

`cargo test -p fantasymapcraft-base`, `cargo clippy -p fantasymapcraft-base --all-targets -- -D warnings`, `cargo xtask wasm`. A change to `io` touches durability: `cargo xtask gate --durability`.
