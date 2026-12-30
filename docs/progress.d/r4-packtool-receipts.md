# Packtool records art and approvals: snapshots, receipts, `accept` and `build` (R4.1, R4 P3)

- `pipelines/packtool` (`fantasymapcraft-packtool`): generators now draw from **parameter snapshots**, the slot's
  parameters written one way and named by their SHA-256 (`gen`, `accept` and every rebuild draw alike; the reference
  hill's parameters are checked before drawing). The candidates' bytes and E1 digests are unchanged.
- **Receipts** (pipelines/approvals/PACK.toml, append-only): each approves one exact output of one pack path, with a
  kind-specific identity (generated: generator, version, seed, snapshot; authored: path and revision; derived:
  transform, version, input hashes), its evidence (a sheet and cell, or a pull request), reviewer, day, source commit
  and code digest, licence and authors.
- **`accept`** in three forms: cells of a reviewed sheet, which must be the sheet the candidates draw now, each
  candidate exactly what its generator draws from the snapshot (symbol into packs/PACK/symbols/, sheet and snapshot
  kept by hash); a hand-written file with its pull request and method; a derived file made by a transform (the first,
  `palette.print`: a palette's print form). Everything is checked before anything is written.
- **`build PACK`** writes packs/PACK/ledger.toml from the files and receipts, and **`check packs/PACK`** holds a built
  pack to the same rules, its ledger to the one derived and its symbols to E6's relations (an argument under packs/ is
  a pack, anything else a theme). R4 plan §3.5's rules run inside the tool, each refusal naming its rule, path and
  cause: binding, progression (a path keeps its kind), coverage, origin (D77; each kind only where R4 plan §3.3's
  kind table puts it, and files written by hand name no model), rebuild, inputs under `pipelines/policy.toml`'s
  input roots, readable; append-only against a commit with `--base` (`check packs/PACK` takes `HEAD` in a git
  checkout; reported as not run without a base), with the receipts added since listed. `accept` refuses text with
  CR line endings. New `pipelines/policy.toml`: licences, reviewers, default authors, input roots.
- E1 for a built pack (one expected digest), E2, E3 (every kind; a receipt edited in place together with its file
  and code is caught by rule 1, so only against a base), E4 at `accept` and `build`, failing fixtures per
  rule and per E2, E3 and E4 case (not yet one per refusal message), and a hostile-record sweep. No pack, approval or art is committed: W1 follows.
- Not yet: `cargo xtask assets` and the gate's select rules (X1), ATTRIBUTION.md's generated pack rows and `rebuild`
  for every pack, previews and specimens (K3).
- Roadmap R4.1 stays `[~]`.
