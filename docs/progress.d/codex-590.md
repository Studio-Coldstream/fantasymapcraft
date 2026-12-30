# xtask: notices list what the apps ship, not test-only crates (#590)

xtask now resolves normal dependencies from shipped apps for every policy target, without dev-dependency feature unification, before joining exact packages to licence metadata. Whole-graph licence checks remain unchanged. The layer map marks the unshipped feel rig as a repository tool. No roadmap item changed.

## Shipped graph evidence

Offline normal-edge cargo trees for both shipped apps across all seven policy targets retain craft-pdf, krilla and its writer dependencies and omit the test reader stack. The authored fixture independently enables a reader through a dev feature and a rig-only dependency through an unshipped member; neither ships. Package matching includes version and source and refuses unknown or ambiguous displays. The all-feature licence check still checks 529 packages.

The dependency table shrinks from 468 packages to 407 (61 removed). Retained NOTICE blocks are byte-for-byte unchanged; no package was added. Not every removal is test-only: feature and target over-approximation also contributed entries.

## Removed packages and reasons

- Test reader features: render dev-dependency craft-pdf `paths`/`raster`, and engine dev-dependency `paths`; their hayro interpreter, decoder, font and raster dependencies: `alloc-no-stdlib 2.0.4`, `alloc-stdlib 0.2.4`, `brotli 8.0.4`, `brotli-decompressor 5.0.3`, `hayro 0.7.1`, `hayro-ccitt 0.3.0`, `hayro-cmap 0.1.2`, `hayro-interpret 0.7.0`, `hayro-jbig2 0.3.0`, `hayro-jpeg2000 0.3.5`, `hayro-postscript 0.2.0`, `hayro-syntax 0.7.2`, `phf 0.13.1`, `phf_generator 0.13.1`, `phf_macros 0.13.1`, `phf_shared 0.13.1`, `pic-scale 0.7.16`, `pxfm 0.2.0`, `stringprep 0.1.5`, `tinyvec 1.13.3`, `unicode-normalization 0.1.26`, `vello_common 0.0.8`, `vello_common 0.0.9`, `vello_cpu 0.0.8`, `zlib-rs 0.6.8`.
- Disabled text features of normal vello_cpu dependencies (epaint 0.2 and render 0.4), plus test hayro raster 0.0.8 text dependencies; production keeps the non-text pipelines: `glifo 0.1.1`, `glifo 0.3.0`, `glifo 0.5.0`, `read-fonts 0.44.0`, `read-fonts 0.46.0`, `skrifa 0.47.0`, `skrifa 0.49.0`.
- Disabled eframe/egui-winit clipboard features and their arboard, Wayland clipboard, image TIFF and temporary-file dependencies: `arboard 3.7.0`, `clipboard-win 5.4.3`, `error-code 3.4.0`, `fax 0.2.7`, `fixedbitset 0.5.9`, `foldhash 0.1.5`, `getrandom 0.4.3`, `hashbrown 0.15.5`, `nom 8.0.0`, `os_pipe 1.2.3`, `petgraph 0.8.3`, `tempfile 3.27.0`, `tiff 0.11.3`, `tree_magic_mini 3.2.2`, `wl-clipboard-rs 0.9.5`.
- Disabled icu_decimal `unstable` feature (craft-i18n uses `serde`): `icu_pattern 0.5.1`.
- Cross-target metadata feature leakage in objc2 frameworks; these optional framework edges are absent in the normal app trees for the configured Apple targets: `objc2-core-data 0.2.2`, `objc2-core-image 0.2.2`, `objc2-io-surface 0.3.2`, `objc2-metal 0.2.2`, `objc2-quartz-core 0.2.2`.
- Cross-target metadata leakage: winit WebAssembly pin-project support (winit itself is native-only in the app graph) and zbus Windows uds_windows support are not active app dependencies on any configured target: `memoffset 0.9.1`, `pin-project 1.2.0`, `pin-project-internal 1.2.0`, `uds_windows 1.2.1`.
- Disabled codespan-reporting `termcolor` feature beneath naga (including the unshipped rig root): `termcolor 1.4.1`, `winapi-util 0.1.11`.
- Windows GNU support libraries: deny.toml selects Windows MSVC targets, not Windows GNU: `windows_x86_64_gnu 0.52.6`, `windows_x86_64_gnu 0.53.1`.

## Validation

Passed offline with four build jobs: `cargo xtask fmt`, `cargo clippy -j 4 -p xtask --all-targets -- -D warnings`, `cargo test -j 4 -p xtask` (154 tests), `cargo xtask licences`, `cargo xtask notices`, `cargo xtask notices --check`, `cargo xtask lists`, `cargo xtask secrets`, and `cargo xtask layers`. `git diff --check` reports two trailing spaces in unchanged upstream licence text that the diff presents as additions; the retained licence blocks are byte-for-byte unchanged. The equivalent deny checks, `cargo deny --offline check advisories licenses bans sources`, could not acquire the advisory database lock on the read-only path outside the sandbox. No network, workspace tests, commit or push. GitHub duplicate-work searches were unavailable offline; local origin/main history was inspected.
