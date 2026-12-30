# Rivers that join, banks, bridge sizes and deep mouths

A part of the status history of [`derive`](README.md), checked as [STATUS.md](STATUS.md) is.

- Two rivers one of which joins the other (`doc::LineEnd::Joins`) are one water on a World map (`src/build/lines.rs`, `outside`): the banks of
  each only outside the other, one of another colour with the other's water over its own: `derive/it::lines::rivers_that_join_have_no_bank_across_their_meeting`.
  One that ends in a narrower one narrows into it over its last stretch, with a round end, and shows neither water nor bank past its far bank
  (`build::river_of`, `lines::confluence`; nothing is stored, a hidden receiver counts too): `derive/it::lines::a_river_ending_in_a_narrower_one_stays_inside_its_far_bank`.
  Each is fitted to the next as that is drawn, laid out from the last up, once a build and charged; where they go round, or more than 16 follow
  (`MAX_ON`), to the next as it is by itself: `derive/it::lines::each_of_a_chain_of_rivers_fits_the_next_as_it_is_drawn`. The last 512 laid out in
  the process, at most 16 MiB with what they are made from (4 MiB in a browser), are kept by that (`kept::laid_river`), for the canvas and for strokes
  beside them alike. The process's, not a session's: in no session's memory account, and there after its map is closed, until others take their place;
  every buffer counts: `derive/lib::build::lines::tests::what_is_kept_of_many_streams_is_counted_whole_and_bounded`,
  `derive/lib::build::lines::tests::a_river_is_laid_out_once_however_often_it_is_asked_for`. One that lies whole in
  the other keeps inside both its banks: `derive/it::lines::a_short_river_inside_the_one_it_ends_in_stays_inside_it`.
  Any other is drawn as by itself, to the bit: `derive/it::lines::a_river_that_fits_the_water_it_ends_in_is_drawn_as_it_was`.
  A river's `bank_mu` is its banks' width, 0 none: `derive/it::lines::a_river_has_banks_as_wide_as_it_says`.
- A road's `bridges` (`src/build/crossings.rs`): its bridges as many times as large as made, all or over one river (the one a deck covers most of), or
  none, and then no ford: `derive/it::crossings::a_roads_bridges_have_the_size_it_says_over_each_river`. A build in a room makes the rivers as far off as the map's
  farthest bridge reaches: `derive/it::crossings::a_tile_at_the_end_of_a_large_bridge_draws_it_as_the_whole_map_does`. The widest bank and that reach are looked up once a build, charged:
  `derive/it::crossings::looking_for_far_bridges_costs_as_much_as_there_are_roads_and_rivers`.
- A mouth farther out in its water than `land::MARGIN` opens the shore where the river crossed it: `derive/it::mouths::a_mouth_deep_in_its_water_opens_the_shore_it_crossed`.
  `Notice::MouthsUnbroken` and `Notice::SourcesUnbroken` are only for what is seen (an end short of its water, one too slantwise, hatching left across it) and
  say what to do; a cut that stops where the far shore's lines begin leaves nothing across the mouth, so nothing is said:
  `derive/it::mouths::a_mouth_into_a_narrow_bay_does_not_cut_the_far_shore`.

## Bends nobody sees

That the letters of a name crowd or stray in a bend is told only of more than two in a row, or of one a third of its size off its line (`hardly_bent` in `src/build/labels.rs`): a name along a river
has a letter or two just off nearly always: `tools/it::dress::nothing_is_said_of_bends_in_river_names_that_nobody_sees`.
