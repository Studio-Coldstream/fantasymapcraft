# The Houses tool's keyboard test draws from one map seed, so it no longer fails now and then (#864)

- `ui-egui`: `city::the_houses_tool_lines_a_street_by_click_drag_and_keyboard` compares the count of a packed row with a close one. Each run drew both from a fresh session seed, and the counts overlap (close 17 to 27 on the north side, packed 22 to 31), so about one run in thirty lost the comparison. The build that Space starts had always landed by then; the wait was not the cause. The test now starts its map with a fixed seed, as the coast and export tests do. No roadmap item moves.
