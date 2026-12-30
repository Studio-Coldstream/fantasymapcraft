# The click index no longer works out the coast's water line

- The list that clicks, boxes and `object.at` read already left out coast ripples, which are never selected. It now leaves out the water line too, which was worked out along the whole coast of every land near the view.
- Crates: `derive` (`LeaveOut::water_lines`), `tools`. Issue #337.
