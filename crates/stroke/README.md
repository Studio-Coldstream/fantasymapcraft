# fantasymapcraft-stroke

Agent card (a stub: invariants and contracts are not all listed yet). `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The Hand: conditions timestamped pen, mouse, touch and agent samples into the knots a ribbon stores. It incubates
here as the `craft-stroke` candidate and depends on `base` only, so it can move to craft-libs unchanged. Not here:
device calibration, the brush's dynamics curves, linked parts of 2,048 knots (the engine's).

## Layer and dependencies

Layer L1. Depends on: base. Used by: brush, engine, feelrig, testkit, tools.

## Public API

- `HAND_VERSION`: the version of the Hand's rules and constants, stored on every ribbon it writes.
- `Hand` with `push`, `flush`, `state` and `restore`, the lag query (`Lag`), `HandState`, `Tail`. `restore` needs a
  hand with the same configuration (parameters, device, limits and speed-to-pressure map) as the hand `state` was
  taken from, since the state carries none of those; finals a restored-away push gave must be discarded.
- `HandParams`, `DeviceDefaults` and their precedence (`params`); `SpeedToPressure`.
- `HandKnot`, which mirrors `brush-model`'s `Knot` field for field.
- `taper`: the mouse and touch tapers (`taper_in_factor`, `taper_out_factor`), shared with the evaluator (`brush`).
  The out-taper is applied by the evaluator, so it reaches the wet pass through the brush chain's radii.
- `HandError`.

## Invariants

1. Stored knots (final and flushed) are a function of the sample sequence alone, given the same parameters and limits
   and a pure speed-to-pressure map, not of batching: `stroke/it::batching::every_split_into_pushes_gives_the_same_knots`, `stroke/it::batching::a_zoom_during_the_stroke_gives_the_same_knots_live_and_replayed`.
2. The same samples give the same knots on every target, under the device defaults: `stroke/it::golden::the_corpus_gives_the_recorded_knots_on_every_target`.
3. Final knots never change: `stroke/it::shape::final_knots_never_change_and_little_is_provisional`.
4. Hostile samples never panic: `stroke/it::hostile::hostile_samples_never_panic_and_give_a_ribbon`.
5. A change to the knots the same samples and parameters would give bumps `HAND_VERSION` and the golden hashes together:
   `stroke/it::golden::the_corpus_gives_the_recorded_knots_on_every_target`.
6. Restoring a state gives the knots of never having pushed the restored-away samples, from the same hand or a fresh
   hand of the same configuration: `stroke/it::batching::state_and_restore_give_the_same_knots_as_never_restoring`.

## Contracts

- `brush::hand` adapts recipes to the Hand; the engine and the feel rig call it through there. `tools`' `scatter.spray`
  and its river brush (`river.brush`, beside it) run it with the device's defaults (no recipe), through the same
  `hand_path`.
- The taper functions are shared with `brush` (the evaluator); the out-taper reaches the wet pass through the brush
  chain's radii, never through a taper call in the wet shader.
- A refused batch changes nothing: the whole batch is checked before any work, so a refusal leaves the hand as it
  was: `stroke/it::batching::an_earlier_time_is_refused_and_changes_nothing`.
- The last sample at a repeated time wins, in the same push or a later one:
  `stroke/it::batching::a_repeated_time_in_a_later_push_replaces_the_pending_sample`.

## Status

`stroke`'s Hand (P1 PR 2): pen, mouse, touch and agent samples conditioned into a ribbon's knots, the same for any
batching and on every target: the 1€ de-jitter in screen pixels at each sample's own scale, the pulled-string and
adaptive stabilisers, the knot writer with final and provisional knots, pressure simulated from speed for mouse and
touch (the in-taper written into knots, the out-taper applied at the current end, never written), prediction of at
most one frame that is never written, the flush at pen-up, the lag query and the device defaults; called by the
engine through `brush::hand`. Unstable: names may change until it moves, and constants may change only with a
`HAND_VERSION` bump (and the golden hashes re-recorded with it), since a ribbon stores the version that wrote it.

## Read first, by task

- The module doc in `src/lib.rs` (CONCEPT §2.7, §2.8), then `src/hand.rs`; parameters: `src/params.rs`.

## Checks

`cargo test -p fantasymapcraft-stroke`, `cargo clippy -p fantasymapcraft-stroke --all-targets -- -D warnings`, `cargo xtask wasm`.
