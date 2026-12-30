# The canvas draws coasts rough, as exports do (#328)

- `ui-egui`: lands on the canvas have their brush's rough edge, with the water line and ripples made from it. A stroke is painted smooth and its shore turns rough once, when the pen lifts. Tests that compare a wet stroke with its dry land pixel for pixel run with smooth coasts.
- Roadmap: #328 stays `[~]`: rough to the pen (D63) is its last part.
