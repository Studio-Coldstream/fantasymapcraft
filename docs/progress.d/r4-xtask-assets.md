# `cargo xtask assets` checks every pack and pipeline record, in `ci` and the merge gate (R4.1, R4 X1)

- `xtask`: `cargo xtask assets [--base REV] [--write]`, a step of `ci` and the gate (no longer "not implemented").
  It runs `packtool assets` as its own process (the layer map lets nothing depend on a tool) and reads its TOML
  summary: R4 plan §3.5's record rules over every pack in `packs/` and every record in `pipelines/`. It adds rule 4's
  other half: `ATTRIBUTION.md` has a row for every asset file (craft-xtask's check, rows as patterns; every file below
  `packs/` and the pipeline's input roots counts), its new generated section of pack and record rows equals what the
  ledgers give (`--write` writes it), and `pipelines/policy.toml`'s licences are on AGENTS.md's list. It writes
  `target/assets/report.md`: every rule's verdict, every refusal, and the receipts added since the base with their
  sheets (rule 7), which the gate's report repeats.
- Rule 1 (records are append-only) runs against the gate's `origin/main`, or `--base REV` in `ci` and `assets`;
  without a base it is reported not run, never as held. A checkout with no pack passes with "nothing to check".
- `pipelines/packtool` (`fantasymapcraft-packtool`): `assets [--base REV]`, the whole repository's records: each pack
  as `check packs/PACK`, rule 3 across packs, every snapshot and sheet named by its hash whether cited or not, an
  approvals file without its pack refused, rule 1 against a base's records, and ATTRIBUTION.md's rows. Rule 6
  (rebuild) runs on every target the gate tests through `packtool/it::assets::the_committed_packs_hold_on_this_target`.
- `gate --auto`: `packs/` and `pipelines/` select the full gate without durability (they selected the full gate with
  durability as unknown paths before).
- Roadmap: R4.1 stays `[~]`; R4 plan row 8 (X1) done, E2–E4 enforced in `ci` and the gate.

- Review fixes: xtask requires summary arrays and consistent verdicts/base, with a shared packtool golden test.
  The non-auto gate fetches origin/main through the auto fetch path and requires ancestry; self-comparisons
  say nothing to compare. Empty attribution coverage says nothing to check; gate details include art notes.
- Round-2 review: xtask pins the golden's base and approval evidence, reports missing-base failures in one line,
  and labels HEAD comparisons as empty only for a clean working tree. AGENTS.md describes the fetched ancestor
  requirement. Packtool's card again names the guarding tests, with full lists in the ledger/assets module docs.
