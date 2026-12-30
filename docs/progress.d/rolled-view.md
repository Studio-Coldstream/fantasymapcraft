# The rolled sheet is drawn: its mesh with the flat picture on it, in the oblique view

- `render`: `rolled::draw` (D239 RP2b) draws `paper::roll::mesh`'s mesh with the flat sheet's picture as its texture, the paper's back where a face is turned over, lit by the roll spike's field model, nearest face per pixel; four tests (invariant 18).
- `packtool`: the `paper-rolled` example rolls an aged sheet three ways for review.
- Roadmap R5.8 (aged and rolled paper) stays `[~]`: the roll's shadow and rim (RP2c), its use in the engine and exports (RP2d), controls (RP3) and the 3D export are to come.
