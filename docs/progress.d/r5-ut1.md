# A release build says at launch that it cannot save maps (D164)

- `ui-egui`: a build whose `Build::CURRENT` is `Release` refuses format 0 (architecture §6.0), so it can neither open,
  save nor recover a map. At launch, before any map, it now says so once in the live region, on the start screen and
  in Start's description, naming the build that saves (`cargo run --profile release-checked -p fantasymapcraft`); the
  start screen no longer says the map saves as you work there. In that build no Recover prompt is offered, a new map
  claims no file in the maps folder (no empty `.fmap` left), the title says "Not saved: this build cannot save maps."
  with no action, and closing an unsaved map offers only Discard and Cancel. §6.0 is unchanged.
- `xtask`: the new test runs in the gate's release tests (`RELEASE_TESTS`).
