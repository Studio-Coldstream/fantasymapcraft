# ui-egui tests: the off-view turn test waits for what it expects to be said (part of #577)

`transform::off_view_turn_refused_and_said` in `ui-egui` expected the refusal in the frame of the key press; on a
busy machine the editor first says that the selection is being made ready, then refuses. The test now waits for
the announcement, counted as before. Test code only; no roadmap item changed.
