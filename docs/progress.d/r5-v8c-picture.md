# The start screen's live picture: Start makes the land it showed (R5 V8c)

- `ui-egui`: the start screen draws a live picture of its choices. The screen's `StartRecipe` (every seed, the
  extent, the paper and the land settings) runs its own steps on a throw-away, never-attached session on a worker,
  then `render.preview` at 768 px; the frame never waits for it. One worker runs at a time with one pending recipe: a
  change of the choices cancels the running worker, which stays in the slot (and counted) until it exits. The
  picture's readout ("seed 4417 · 3 landmasses · 38 % land", and what the generation noted) comes from its request's
  outcome; Try another beside the seed changes only the land's seed (a replayable hash of the last), and a slider keeps
  every seed. A picture of older choices says "Updating…".
- Start makes only what was shown: with the picture of its choices shown it starts; while that picture is coming it
  waits (choices frozen, "Updating…" said, Escape stops waiting); after the picture failed, the reason is shown and
  said and Start reads "Start with empty land". The picture's memory is a stated upper bound from the recipe's detail
  (`app::preview::bound`), counted with the host's caches beside the canvas while a map is open, until its worker
  exits, so the canvas's tiles give way to it; history, the GPU's surfaces and job admission do not yield to it (a real
  reservation is #369). With no map open it must fit the host's budget. When the memory left cannot hold it, the screen says
  "Preview unavailable: not enough memory" and Start still works. Back and Start let the picture go.
- An empty-sea World map shows a card naming its first tool, the Land brush (B), which takes it (03b §26).
- Roadmap: R5.1 (the start screen, U1) has its picture; the preview bar, Generate and Outline (V8d, V8e) come after
  the user test.
