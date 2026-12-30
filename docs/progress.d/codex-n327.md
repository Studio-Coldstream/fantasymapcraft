# A stroke is finished under any memory budget (#327)

`ui-egui` leaves room for the engine's waiting stored result beside its surfaces, so the atlas cannot keep a sealed
stroke pending for ever under a tight budget. `engine` computes the oldest result inline when the scheduler has just
failed to reserve it and nothing is out that could give room back (`Session::commit_ready_with_fallback`); the editor
asks for that only after the canvas gave its room back, with the pen up. Estimates never refuse paint; evaluation and
the commit's own checks still report real limits. Results over the derived cap, which waited for a save, are computed
on a frame too. No roadmap item changed.
