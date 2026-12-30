# Bridges drawn in every tile that holds a part of them, and the town's water charged before it is worked out

Follow-ups of the reviews of #863 and #858.

- `derive`: a tile that holds only a bridge's parapet, wing or shadow draws the bridge, as the whole map does. The street's first cull reaches as far as its bridges can, and each bridge is culled by its deck, parapets, wings and shadow together. `town_water` takes a `Work`: each water object is charged before it is read, the unions before they are made, and a cancel stops it between objects.
- `tools`: `surface.pier` works the water out against its cancel token.
- Cards: `tools` STATUS loses the stale sentences on the Ink look and the look chooser; packtool's card says where `font lex-gwyndor` writes; `ui-egui` STATUS names the Pier tool's keyboard test.
- Roadmap: no item moves.
