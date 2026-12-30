# The coast cases' test no longer fails by chance on a busy machine

- `testkit`: `gpu_conformance_coast_cases_pass_b3a_on_their_treatment` replayed its strokes with the worker's results as late as this machine
  happened to make them; one slow moment of about 170 ms failed it. It gives the lag now: two frames late all is judged; fourteen late all but the
  seal, so that the land ends the same however late the result. At a fixed lag the case's clock no longer has the machine's speed in it.
- Found with it, and not mended: a result that late makes the coast move by 2 to 4 px once, at pen-up, where a bay has closed since the result
  was made. It is said in `testkit`'s card.

No roadmap item moves.
