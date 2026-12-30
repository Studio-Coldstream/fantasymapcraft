# `pack` reads and checks `ledger.toml`, the pack's provenance record (R4.1, R4 S3)

- `crates/pack`, new `ledger` module: `Ledger` and `LedgerEntry` (path, SHA-256, licence, authors, kind, revision,
  receipt and the fields of each kind: `generated`, `authored`, `derived`, `preview`), read with its own byte limit
  before parsing (`PackLimits::max_ledger_bytes`). Entries are sorted and unique and never list the ledger itself;
  the licence is CC0-1.0 (D46); each kind has exactly its fields; receipt dates are calendar days checked with `jiff`
  (D35, a new workspace dependency, `Unlicense OR MIT`, no default features).
- `Pack::load` checks a present ledger against the files: every file but the ledger listed, no entry without its
  file, each hash the file's, each local derived input another file at its recorded hash. A pack without a ledger
  still loads (the engine's development pack has none); `Pack::require_ledger` refuses it, for installation (K2a) and
  `cargo xtask assets` (X1).
- SHA-256 (FIPS 180-4) written in `pack`, tested against the standard's vectors; `xtask` has its own copy.
- The basic test pack gains a ledger and is now CC0-1.0, as pack art is. The hostile sweep covers ledger bytes, alone
  and in a whole pack.
- Not yet: receipts, snapshots and the approval rules (P3), `cargo xtask assets` (X1), previews as pack files.
- Roadmap R4.1 stays `[~]`.
