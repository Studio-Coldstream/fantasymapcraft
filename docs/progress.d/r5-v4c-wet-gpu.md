# R5 V4c: wet Land and Sea strokes on the GPU canvas

On the GPU canvas a Land or Sea stroke is drawn wet from pen-down until its tiles show it dry. The user layer strokes
paint into is a target run: its own tiles drawn alone, each pending stroke's capsules (from the engine's stroke
session) added in the land fill or, for the Sea brush, erasing it, what lies below and above as static runs; tiles the
capsules cross are drawn split there, and whole again once dry. Each tile takes the contributions its view does not hold (decision C8: the views the
session gives, no engine query), so a stroke is never wet and dry at once, nor missing. The layer is clipped once by
the paper's sheet, and a translucent layer is composed whole and drawn at its opacity, decided from the map (C9,
`gpu`'s `TargetRun::with_opacity` and `StaticRun::with_opacity`). Past what the memory ledger leaves, the frame is drawn simplified (§5.3's combined run),
never blank, and the status line and the canvas's name say so. `gpu` counts the wet overlays and their page mirrors
(`WetOverlay::bytes`), and retired surfaces are freed by the work-done callback itself (#87). The desktop app presents
with `Fifo` on native Wayland and `AutoNoVsync` elsewhere, with a frame cap (C6). E1.7's replay test replays the
owner's mouse recording through the editor.

Advances R5.1 and R5.2 (V4c of V4a–V4d). No roadmap checkbox changes. Still to come: the brush picker (V4d), and land
edge v2 wet once the canvas draws land's rough edge dry.
