# R5 V4b: the GPU canvas at rest in the editor

`ui-egui` draws the canvas on the GPU when the host has a device: `render`'s tiles go into `gpu`'s tile atlas at the
screen's own pixels (the zoom snapped to whole quanta per pixel, the centre to the pixel grid), are composited as one
static run into a target the size of the canvas, and are shown texel for texel by a paint callback in egui's pass.
The paint callback moved from the feel rig into `ui-egui` (`canvas::present`, C4); the rig uses it from there. The
atlas, the target and the compositor's mask are reported to the session's account for GPU textures (EH1b, D135), and
the atlas takes as many slots as the memory left holds (at most 256); a tile it cannot take is left empty and the
status line says so. With no adapter, a view past the device's texture side, too little memory or a device failure,
the canvas draws CPU tiles as before, and the status line and the canvas's name say why (mockup 25). The status line
names the device, and says when it is a software renderer (C10). `gpu` counts its atlas, target and mask
(`TileAtlas::bytes`, `CanvasTarget::bytes`, `Compositor::mask_bytes`). The desktop app gives the editor eframe's
device. While a zoom's tiles are drawn, the last complete picture is shown warped to the view, never a hole.

Advances R5.1 (the GPU canvas, V4b of V4a–V4d). No roadmap checkbox changes. Still to come: wet strokes on the GPU
(V4c) and the brush picker (V4d).
