# Packtool sheets show art on a map, and `packtool check` holds candidates to E6 (R4.1, R4 P2)

- `pipelines/packtool` (`fantasymapcraft-packtool`), `src/sheet.rs`: below the numbered cells (unchanged), one band
  per slot puts its candidates on a stretch of land on the paper, at map size and without overlays: each once, side
  by side with anchors on one line and their cell numbers under them, then all of them in a staggered two-row
  cluster, back row first, so siblings are judged as they read, join and overlap on a map. `sheet.toml` adds each
  band's slot and cells.
- New `src/check.rs` and the `check THEME` command (it was "not implemented yet"): E6's relations over a theme's
  candidates, each finding named by relation and candidate: `pack` reads it (box, anchor in footprint), a budget
  (bytes, parts, points) tighter than `pack`'s caps, the art over its footprint, and each slot's variants pairwise
  distinct (silhouette overlap, anchors aligned, below a ceiling) yet one family (above a floor). Exact integer
  arithmetic; the command exits with failure when a relation breaks.
- Tests: `packtool/it::check::*`, a passing reference set and one failing fixture per relation (identical variants,
  art past its footprint, an anchor outside it, a budget exceeded, a stranger in a slot); the sheet's map band.
- Review round 1: variants compare within their variant group; a candidate must sit in its slot's folder; files are
  read no further than `pack`'s limit; past-budget candidates and boolean overruns are findings, not errors; skipped
  files are named; exit 1 means relations broken, 2 could not run. The thresholds are provisional (measured basis in
  `check::Rules`), to be recalibrated before W1.
- Roadmap R4.1 stays `[~]`.
