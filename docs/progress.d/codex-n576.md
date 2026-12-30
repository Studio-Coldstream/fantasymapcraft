# ui-egui tests: the stroke replay test no longer depends on the machine's speed (#576)

The `ui-egui` replay test controls the short strokes' engine handoffs with existing hooks and waits for their checked wet overlap and commit states. Bulk pacing protects the first three strokes' pen-up measurements; wall deadlines replace both 400-step drying limits. No production code or roadmap item changed.
