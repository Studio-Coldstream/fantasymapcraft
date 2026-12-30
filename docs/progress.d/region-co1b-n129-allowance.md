# Coast treatment per-cell allowance for ordinary coasts (R5 CO1b, D189, N129)

- `region`: raised `CELL_FLOOR_VERTICES` from 32 to 96 (`per_level = 4` → 384 points = 120 mu of
  ripple at the pen's 0.625 mu step per drawing cell) and gave every cell drawn in (owned off-coast
  sea cells too) a floor's share (`per_level · floor`) that pays for its own drawing only, the
  paying coast cell's points past the floor paying for the rest, so an empty sea cell's unused
  share is not lent to a dense coast beside it (#510's review; guarded by `a_dense_coast_with_open_sea_round_it_still_coarsens`). The
  hatching now costs only the stations drawn at its zoom (`kept(j, lod)`); the others cost nothing
  at any level, so zoomed-out plans and output are unchanged. Keeps every coarsening decision local over the same owned-cell neighbourhood, so
  `CoastTreatment::change_reach`, the `3R + 1` / `3R + H` coarsening neighbourhoods, `max_points`,
  `max_work` and metering are unchanged; so are `change_reach_over` and a set's areas (#503).
  Updated `the_corpus_hashes_to_the_recorded_treatments` once (ripple and hatching ink only: the
  rough coast draws at full detail, the star's dense 1 mu hatching still coarsens once) and added
  `ordinary_coasts_draw_at_full_detail_and_dense_coasts_still_coarsen`.
- `derive`: updated `a_coarsened_or_refused_treatment_says_so_and_the_list_still_builds` to use
  dense comb coasts that honestly coarsen and refuse under the new allowance.
- `testkit`: added `an_ordinary_generated_world_draws_world_parchment_ripples_without_coarsening`
  guarding default generated World maps under World Parchment (`coarsened == 0`, no coarsening
  notice in `derive`).
- Roadmap: R5.2 (CO1b part B) moves; nothing flips.
