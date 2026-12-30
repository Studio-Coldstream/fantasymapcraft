# No bridge over water that is not shown

- **A road runs on where it crosses a river that is hidden** (`derive`): its layer, a group above it, or 0 % opacity. A street does so over a hidden
  canal, and a hidden quay no longer keeps a bridge away. Shown again, the bridge or ford is as before (#1014).
- **A river that runs into a hidden lake, or out of one, is not reported** for a shore line that is not there.
- Maps where nothing is hidden are drawn as before.
- The test of mountains on the canvas compares the sea and the paper with the picture drawn at once again, not the land alone (`ui-egui`).

No roadmap item moves.
