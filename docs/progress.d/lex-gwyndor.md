# Lex Gwyndor: the Pencil looks' names hand-lettered in a Latin-only cut of LXGW WenKai Lite (D257)

- `packtool`: `font lex-gwyndor` cuts LXGW WenKai Lite Regular v1.530 (OFL-1.1, from the craft-fonts checkout, its SHA-256
  pinned) to the Latin script it covers (Basic Latin, Latin-1 Supplement, Latin Extended-A and -B, Latin Extended Additional,
  Spacing Modifier Letters, Combining Diacritical Marks), General Punctuation and Currency Symbols with fontations' subsetter (`skera`),
  keeping GSUB and GPOS, and renames it Lex Gwyndor in its name table ("LXGW" is a Reserved Font Name). 13,949,472 bytes to
  258,168. `--check` rebuilds and compares; the pencil sheet letters its labels in it.
- `platform`: the cut and the upstream OFL.txt live in `crates/platform/fonts/lex-gwyndor/` (D257, a departure from rule 25)
  and are compiled in beside the craft-fonts faces whenever the build has them.
- `packs/world-pencil` 6: every names style of the Pencil theme names Lex Gwyndor first, the hosts' other faces after it.
- `xtask notices`: a vendored binary file says how it was changed (`changed = "…"`), and a font's `OFL.txt` counts as
  licence text, so NOTICE carries the cut's licence.
- Roadmap: R4 pencil (D253's hand-lettered names); no item flips.
