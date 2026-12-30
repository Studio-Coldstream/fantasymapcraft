# pack: a derived entry names a pipeline input; Parchment's palettes join its pack (#227)

`pack` (L3): a derived ledger entry's input may now be a pipeline file, `pipeline = "pipelines/…"` with its SHA-256,
beside a file of the pack (`path`) and another pack (`pack`). `pack` holds it to its form only: a plain repository path
under `pipelines/`, one kind per input. Whether the file exists with that hash is the pipeline's rebuild. Readers
before this change refuse the new key by name, since unknown keys are refused.

`packtool`: the Oklab-to-sRGB step is a versioned derived transform, `palette.srgb` v1. It reads a palette snapshot:
the theme's mode and `[palette]` table, kept in `pipelines/snapshots/` and named by its hash, never the editable theme
file (R4 plan §3.3). `accept --pack PACK --palettes THEME --pr N` keeps the snapshot and makes both palettes, the
Colour one by `palette.srgb` and the Print one by `palette.print` from it. It refuses palettes that break E7. Rule 6
rebuilds derived files from pipeline inputs, read through rule 8's input checks. `packs/world-parchment/` now holds
`palettes/parchment.toml` and `palettes/parchment-print.toml`, derived and approved by the coordinator with this PR.
R4 W1's deferred palette step is done.
