# A placed symbol can have its own colours: `object.restyle` and Properties' Colours (R5 SC5)

- `tools`: `object.restyle` sets or resets one colour role's own colour on placed symbols (or resets every
  role), through R4 K1's `StyleOverrides`, one undo step; only roles the symbol paints are taken, and other
  kinds of object, locked objects, tombstones and missing symbols are refused by name. CLI and MCP get it
  through the registry. A fill's symbol recoloured by hand is kept through re-derivation and re-spacing as
  one swapped by hand is, keeps its name there, and is listed first among the fill's children (D181).
- `derive`: an object's own role colour paints over the look's for that role alone (other roles, geometry
  and line width unchanged; placeholders keep their colours); `symbol_roles` says which roles a placed
  symbol paints and with what. The map's own `LookOverrides` are still not drawn (K2).
- `ui-egui`: Properties shows a Colours section for one selected placed symbol: per role its colour in hex,
  "From the look" or "Own colour" in words, a colour picker (a slider per channel, applied only by
  "Apply colour"; Escape or another selection drops it), a typed hex field and "Reset to look", and
  "Reset all colours to look"; each is `object.restyle`, said in the live region. With several symbols
  selected it says colours change one symbol at a time.
- Roadmap: R5.3's per-instance recolour (SC5). R5.3 stays `[~]`: its line still waits on the full Library (V5).
