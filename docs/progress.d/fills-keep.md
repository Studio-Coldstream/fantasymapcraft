# Mountains placed by hand in a mountain fill take only those they stand on

- Crates: `scatter` (`Mask::stands`, `Stand`), `tools` (`src/scatter/stands.rs`, `sources.rs`). No roadmap item moved.
- A symbol of a fill's own kind placed by hand in it (a mountain, a hill or a tree in a mountain fill) takes only the symbols
  that would stand on it, about one or two, and the others stay where they are. Before, each one cleared a space as a town
  does and the fill was arranged again around it: 12 mountains placed in a fill of 73 left 21, and now leave 56.
- Towns, castles, houses and furniture still keep their ground clear, and fills arrange themselves around them as before.
- A fill still keeps off the whole area of another fill it is told to keep off. When what it keeps off turns away most of its
  places, `scatter.fill`, `scatter.update`, `scatter.rederive` and their previews now say what covers them, name the other
  fills, and say what to change.
- The map file is unchanged. A fill stored before is arranged whole once, the next time it adapts.
- Guards: `tools/it::stands::symbols_placed_by_hand_in_a_fill_of_their_kind_take_only_those_they_stand_on`,
  `tools/it::stands::a_fill_mostly_in_a_fill_it_keeps_off_says_so`,
  `scatter/it::fill::a_symbol_among_the_instances_takes_those_near_it_and_moves_no_other`.
