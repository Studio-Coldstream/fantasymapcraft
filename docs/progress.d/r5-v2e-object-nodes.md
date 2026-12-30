# The map's objects reached by keyboard: object nodes on the canvas (R5 V2e)

- Tab from the canvas walks the active layer's objects in view, row by row and left to right, each a widget that takes
  egui's own focus and an AccessKit list option in one list per layer under the canvas's node (architecture §7.7, C7).
  Tab past the last object leaves the canvas. On an object, Space selects only it, Ctrl Space adds or removes it
  alone, and a locked or hidden one is not selected, which is said. Escape gives the keyboard back to the canvas. The
  view and the keyboard cursor follow the focus.
- A node is named by its label, kind and layer ("Mirewood, forest, Terrain"), then "locked" or "hidden"; whether it is
  selected is its AccessKit state.
- Membership: the first 200 objects in view, then the selected ones elsewhere, and the focused one always. It stays
  put while a node has the keyboard, so the view following the focus never reorders it. Anchors come from the objects'
  payloads, not the hit index, so the nodes work while the index is still being built. A map of thousands of objects
  builds no more nodes than that, and the canvas's description says how many objects are in view past the cap.
- Invariant 2's keyboard-only test now selects the land by Tab to its node and renames it by F2 (E1.1).
- Shortcuts are drawn with the installed fonts on every platform: on macOS, where they lack `⌘` and its kin, menus,
  Properties and tooltips write chords in words (`Cmd+Shift+S`), keeping the symbols once craft-fonts supplies them;
  screen readers always get the words. This fixes the macOS gate's missing-glyph panic.
- Crates: `ui-egui` (card updated; V2f's Status prose moved into `src/lib.rs`'s docs). Roadmap: R5.1's keyboard
  object nodes (V2e of V2a–V2g).
