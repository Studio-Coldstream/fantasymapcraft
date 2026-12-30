# format: a stroke record that could not be read back is refused when it is written (#539)

- `fantasymapcraft-format`: `StrokeRecovery::check` now refuses a derived user-layer id in a
  `New` recovery target, as the reader already did, so `encode` no longer writes a stroke
  recovery envelope that `decode` refuses. No valid envelope changes a byte; the format
  version and hashes stay.
- Guards: `format/it::patch::a_stroke_recovery_envelope_round_trips_and_what_could_not_be_replayed_is_refused`
  (a derived layer refused by `encode`, and crafted bytes for a derived target, a derived
  layer and a bad reserved range refused by `decode`) and the `layer: Some(..)` seed in
  `format/it::hostile::stroke_recovery_envelopes_from_hostile_bytes_are_refused_or_valid`.
- Crates: `fantasymapcraft-format` (and its tests); no roadmap item changed.
