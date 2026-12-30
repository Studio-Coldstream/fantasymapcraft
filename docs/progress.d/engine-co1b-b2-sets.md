# The engine's land looks carry their style's coast treatment (R5 CO1b part B2 step 3)

- `engine`: opt-in (`Session::with_coast_treatments`, off by default: a look's set is its water line alone, with no
  treatment room and nothing said, as before; step 5 turns it on in ui-egui together with drawing it). On,
  `Session::work` derives a land look whose style has a `coast` table (D187) with its coast treatment beside
  its water line (`Drawing::Region`'s water set, `.coast`), metered on a room `hold::treatment` reserves (an estimate
  from the stored outline, or what the room has left), the lines' spines dropped once built. Past its room, or refused
  by its own budget, the look keeps its edge and water line with no coast and `ObjectLook::coast_left_out` says why.
  `ObjectLook::held` counts the treatment, checked against the counting allocator. Review round: the meter keeps
  what each operation settles to (`region::Meter::reserve`), with the room as each `geom` operation's byte cap, so
  ordinary coasts fit the default room; the treatment's room is reserved for the route taken, without the previous
  treatment counted twice, and none when the edge is unchanged; one left out past its room is tried again only with
  more room or a smaller coast; the reason is a translatable message; determinism hashes the treatment. `Overload`'s notices now say water
  lines and coast treatments update less often. The reservation does not bound a `geom` operation's own working memory
  or the water line (#508); see the engine card. The canvas does not draw the treatment yet.
- `region`: `ConsequenceSet::derive_or_line` / `next_or_line` keep the water line when the treatment is refused and
  return the refusal beside the set.
- Roadmap: R5.2 stays `[~]` (CO1b part B: coast treatments in the engine's looks; the canvas's run is still to come).
