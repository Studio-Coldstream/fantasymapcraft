# Refuse unmeasurable replay coverage and align hit-query stand-ins

ui-egui's GPU replay picture measurement now requires at least half the pixels to
have a land/below RGB channel difference of at least 16, preserving coverage maths
and directing low-contrast setups to a paperless look. Adapter-free tests cover
12-unit contrast rejection and nonzero contrasting coverage. Both current replay
callers already remove or hide paper; neither needs a setup change.

tools hit-query stand-ins now use packs::host_look, matching host defaults.
Roadmap: hardens existing R5 V4c replay validation and V2b1 hit inputs; no checkbox flips.
