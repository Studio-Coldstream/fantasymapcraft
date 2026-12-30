# R5 V4a: the Land and Sea brushes in the editor, on the CPU path

`ui-egui` gains the Land and Sea brushes in the Land tray, with the `land` and `sea` icons. `B` takes the Land brush,
and `[` and `]` change its size. The canvas shows the footprint, a size readout and the path being drawn. A drag, or
Space and the arrows on the canvas, paints through the engine's stroke session: samples are stamped on the host's
monotonic clock, go through the Hand, and are sealed at pen-up. The editor runs `Session::work` on the frame and
commits what is ready, so a stroke appears when its tiles are drawn again. There is no wet stroke under the pen: the
status line says it needs the GPU canvas (D135). The editor keeps a record of what each stroke fed (C7). The desktop
app gives the editor `platform`'s monotonic clock. `tools` gains the E2.6 test (a lake and its island).

Advances R5.1 (V4 split into V4a–V4d) and R5.2 (the Land and Sea brushes in the editor). E2.1 and E2.6 have their
tests. No roadmap checkbox changes. Still to come: the GPU canvas (V4b), wet strokes (V4c) and the brush picker (V4d).
