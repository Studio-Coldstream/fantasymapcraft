# The layer section and Group: opacity slider, the adapt chip and Ctrl G (R5 V3f)

- The All layers sheet's current layer or group row gets a section (03b §13, mockup 13): its opacity, a slider with a
  typed percent, sent as one `layer.set_opacity` when the pointer lets go, so a drag is one undo step (a key press or
  a typed value is sent at once). The context bar shows the same control for the layer new content in the active core
  layer goes into (Q7). Rows have no opacity control; a percent below 100 is in their spoken name.
- The adapt chip (Q6, D110, row 16b): Adapts, Frozen or Mixed for the fills in the layer and the layers inside it,
  hidden with no fill. It is a switch whose AccessKit state is checked, unchecked or mixed; pressed, it lets them all
  adapt (or freezes them when they all adapt) through `scatter.adapt`, one undo step. The row shows and says the
  same word.
- Group (E1.3, D54): Ctrl G, and a button in the sheet and in Properties, send `layer.group` with only the selected
  objects `tools::layer::groupable` takes. It makes one group per core layer they are in, named after the first, and
  keeps the selection (each object keeps its id). It names what it left out, such as painted land; with nothing
  groupable, nothing is sent and it says why. Ctrl G does not run while a text field has the keyboard.
- Each outcome is said in the status line's polite live region. Focused controls are scrolled into view below a
  long tree.
- Not here: thumbnails (V3g), dimming (V3h), ungroup, moving objects between layers, choosing where new content goes.
- Crates: `ui-egui` (card updated). Roadmap: R5.1's layer section and Group (V3f of V3a–V3h; r5-plan row 16b).
