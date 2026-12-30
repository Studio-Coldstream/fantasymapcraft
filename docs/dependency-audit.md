# Dependency audit

The audit of architecture §8.3 on the resolved dependency graph. Rerun it whenever a dependency
changes: `cargo xtask deny`, `cargo xtask licences` and `cargo xtask notices --check` (all three
run in `cargo xtask ci`).

## 2026-11-20: first workspace (roadmap R3.5, P0a)

**Scope.** The resolved graph of the whole workspace (4 empty library crates of L0–L1 and `xtask`),
with all features, for the seven targets of `deny.toml` `[graph]`: Linux, Windows and macOS on
x86_64 and aarch64, and `wasm32-unknown-unknown`. Normal, build and dev dependencies, including the
`xtask` tool's. craft-libs at `2d9d096e4fd54ced45385634639fbf407c917be1` (craft-libs `main` on
2026-11-20). Tools: cargo-deny 0.22.0 (advisory database fetched on the day), cargo 1.100.

**The planned dependencies of §8.1 are not in this graph yet**: no library crate has a dependency.
Each one is audited by these same commands in the PR that adds it.

### Graph

The graph `cargo xtask licences` and `notices` read (`metadata::load_resolved`), which is the one
cargo-deny checks: every package and resolve node of

```sh
cargo metadata --format-version 1 --locked --all-features \
  --filter-platform x86_64-unknown-linux-gnu --filter-platform aarch64-unknown-linux-gnu \
  --filter-platform x86_64-pc-windows-msvc --filter-platform aarch64-pc-windows-msvc \
  --filter-platform x86_64-apple-darwin --filter-platform aarch64-apple-darwin \
  --filter-platform wasm32-unknown-unknown
```

with cargo 1.100.0 (3acc79c0c 2026-11-05) on the `Cargo.lock` of this commit. Versions and licence
expressions below are the `version` and `license` fields of that output, unedited (an earlier
version of this table was written from an unfiltered graph, which wrongly listed `proc-macro2`,
`quote`, `serde`, `serde_derive`, `syn` and `unicode-ident` and left out `equivalent`, `hashbrown`
and `indexmap`).

21 packages (21 resolve nodes): our 5 and 16 third-party, all used only by `xtask` (not shipped).

| Crate | Version | Licence | Source |
|---|---|---|---|
| craft-xtask | 0.1.0 | MIT OR Apache-2.0 | storytold/craft-libs at the rev above |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | crates.io |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | crates.io |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | crates.io |
| itoa | 1.0.19 | MIT OR Apache-2.0 | crates.io |
| memchr | 2.8.3 | Unlicense OR MIT | crates.io |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | crates.io |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | crates.io |
| serde_spanned | 1.1.3 | MIT OR Apache-2.0 | crates.io |
| toml | 0.9.12+spec-1.1.0 | MIT OR Apache-2.0 | crates.io |
| toml_datetime | 0.7.5+spec-1.1.0 | MIT OR Apache-2.0 | crates.io |
| toml_parser | 1.1.5+spec-1.1.0 | MIT OR Apache-2.0 | crates.io |
| toml_writer | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | crates.io |
| winnow | 0.7.15 | MIT | crates.io |
| winnow | 1.0.5 | MIT | crates.io |
| zmij | 1.0.23 | MIT | crates.io |

Every identifier in the graph is `MIT`, `Apache-2.0` or `Unlicense`.

The shipped graph (the dependencies of the library crates and apps) is empty, so `NOTICE` and the
dependency table in `ATTRIBUTION.md` say so.

### Results

| Check | Result |
|---|---|
| `cargo xtask deny` (cargo-deny advisories, licences, bans, sources) | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` (every identifier of every expression on our list) | **pass after one change**: 21 packages, 7 targets |
| `cargo xtask notices --check` | **pass**: no third-party crate in the shipped graph |
| `cargo xtask pins` | **pass**: 1 craft-libs crate at one rev, merged on `main`; 15 patch entries equal craft-libs' |

**Finding: `Unlicense` added to our list.** The first run of `cargo xtask licences` failed on
`memchr` (`Unlicense OR MIT`, through `serde_json` and `toml`). cargo-deny accepts it through `MIT`;
the licence standard requires every identifier to be allowed. The list proposed in §8.2 left
`Unlicense` out, but it is on the suite allowlist (standards/licences.md), and memchr and the other
`Unlicense OR MIT` crates (aho-corasick, byteorder, walkdir and others) sit under most Rust
graphs, including the planned one. So `Unlicense` joins `deny.toml` and AGENTS.md
"## This repository" together, as §8.3 permits. Its notice is kept like every other.

**Warnings, not failures.**

- cargo-deny: `winnow` in two versions (0.7.15 through `toml`, 1.0.5 through `toml_parser`);
  `multiple-versions = "warn"`.
- cargo-deny: allowed licences, the `option-ext` MPL-2.0 exception and the egui and winit git sources
  are "not encountered": they are there for the planned graph.
- Cargo: each `[patch.crates-io]` entry prints "patch was not used in the crate graph" until a crate
  uses egui or winit. The block stays because the patches must already be in place when the first
  egui crate arrives, and `cargo xtask pins` keeps it equal to craft-libs'.

### Not covered

- The planned dependencies of §8.1 (see above).
- Whether a licence file's text matches its declared expression: cargo-deny's `confidence-threshold`
  applies only to crates without an expression, and there are none.

## 2026-11-21: `base` vocabulary (roadmap R3.7, P0c)

**Scope.** As above, on the `Cargo.lock` of this commit, with cargo-deny 0.22.0.

**Added to the shipped graph:** `serde` (with `derive`) in `fantasymapcraft-base`, which brings
`serde_core`, `serde_derive`, `proc-macro2`, `quote`, `syn` and `unicode-ident`. All are
`MIT OR Apache-2.0`, except `unicode-ident` (`(MIT OR Apache-2.0) AND Unicode-3.0`); every identifier
is on our list. `NOTICE` and the dependency table of `ATTRIBUTION.md` now list them.

**Not added: the `blake3` crate.** Architecture §1.2 plans it for derived ids and seeds, but its
dependency `constant_time_eq` is licensed `CC0-1.0 OR MIT-0 OR Apache-2.0`, and `MIT-0` is on neither
our list nor the suite's, so `cargo xtask licences` refuses it (rule 26). `base` instead adapts
BLAKE3's reference implementation (`CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception`),
reduced to inputs of one block, in `crates/base/src/blake3.rs`, listed in `third_party/vendored.toml`
with its notices in `third_party/blake3/`. The `journal` and `format` uses of BLAKE3 (§1.2) meet the
same question when they arrive: an RFC for `MIT-0`, or this adaptation extended to full length.

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 29 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |

## 2026-11-21: licence texts for packages that publish none

**Tooling, no dependency change.** Some crates.io packages declare a licence but ship no licence
file (i_overlay and i_key_sort, which `geom` brings, are the first). `cargo xtask notices` refuses
them, as it should: the texts must ship. It now also reads `third_party/crates/<name>-<version>/`,
where their upstream licence files are kept unchanged, from the published version's tag:

- only for a package whose own files were all read and hold no licence text (a package that ships
  one never uses the folder);
- only for that exact version, so a version bump asks for the texts again;
- the package's own `NOTICE` and `COPYRIGHT` files stay beside the supplied texts;
- every read error, in the package or the folder, fails the run, and so does a folder without
  licence text.

## 2026-11-21: `geom` (roadmap R3.7, P0c)

**Scope.** As above, on the `Cargo.lock` of this commit, with cargo-deny 0.22.0 and cargo 1.100.

**Added to the shipped graph**, by `fantasymapcraft-geom`:

| Crate | Version | Licence | Through |
|---|---|---|---|
| i_overlay | 9.2.0 | MIT OR Apache-2.0 | `geom` (polygon booleans), default features off |
| i_float | 5.0.0 | MIT | i_overlay |
| i_shape | 5.0.0 | MIT | i_overlay |
| i_tree | 0.20.0 | MIT | i_overlay |
| i_key_sort | 0.12.0 | MIT | i_overlay |
| libm | 0.2.16 | MIT | i_float (its float API, which `geom` does not call) |
| kurbo | 0.13.1 | Apache-2.0 OR MIT | `geom` (adapters), default features off, `std` on |
| polycool | 0.4.0 | MIT OR Apache-2.0 | kurbo |
| arrayvec | 0.7.8 | MIT OR Apache-2.0 | kurbo, polycool |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | kurbo |

Every identifier is `MIT` or `Apache-2.0`. i_overlay's `allow_multithreading` feature (rayon) stays
off: the booleans run on one thread, so their work never depends on scheduling.

**Finding: two packages publish no licence text.** `i_overlay` 9.2.0 and `i_key_sort` 0.12.0 ship
no licence file in their crates.io packages. Their upstream texts are kept unchanged, as the
previous section describes, in `third_party/crates/i_overlay-9.2.0/` (`LICENSE-MIT`,
`LICENSE-APACHE`, from iShape-Rust/iOverlay at tag `9.2.0`) and `third_party/crates/i_key_sort-0.12.0/`
(`LICENSE`, from iShape-Rust/iKeySort at tag `0.12.0`).

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 42 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |

## 2026-11-21: `brush-model` (roadmap R3.7, P0c)

**Scope.** As above, on the `Cargo.lock` of this commit, with cargo-deny 0.22.0 and cargo 1.100.

**Added to the shipped graph**, by `fantasymapcraft-brush-model` (`schemars`, for the JSON Schema of
brush recipes, architecture §1.2; default features off, `derive` and `std` on):

| Crate | Version | Licence | Through |
|---|---|---|---|
| schemars | 1.2.3 | MIT | `brush-model` |
| schemars_derive | 1.2.3 | MIT | schemars |
| serde_derive_internals | 0.30.0 | MIT OR Apache-2.0 | schemars_derive |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 | schemars |
| ref-cast | 1.0.27 | MIT OR Apache-2.0 | schemars |
| ref-cast-impl | 1.0.27 | MIT OR Apache-2.0 | ref-cast |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | schemars (schemas are JSON values) |
| itoa | 1.0.19 | MIT OR Apache-2.0 | serde_json |
| memchr | 2.8.3 | Unlicense OR MIT | serde_json |
| zmij | 1.0.23 | MIT | serde_json |

`serde_json`, `itoa`, `memchr` and `zmij` were already in the graph through `xtask`; they now ship.
Every identifier is `MIT`, `Apache-2.0` or `Unlicense`. Every package ships its licence text.

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 49 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |

## 2026-11-21: `pack` (roadmap R3.7, P0c)

**Scope.** As above, on the `Cargo.lock` of this commit, with cargo-deny 0.22.0 and cargo 1.100.

**Added to the shipped graph**, by `fantasymapcraft-pack`: `toml`, because pack files are TOML
(architecture §6.5). It and its dependencies were already in the graph through `xtask`; they now
ship. No craft-libs crate is used: SVG import (`craft-svg`) belongs to the pack-build tool, and
packs ship symbols baked to grid geometry.

| Crate | Version | Licence | Through |
|---|---|---|---|
| toml | 0.9.12+spec-1.1.0 | MIT OR Apache-2.0 | `pack` |
| toml_datetime | 0.7.5+spec-1.1.0 | MIT OR Apache-2.0 | toml |
| toml_parser | 1.1.5+spec-1.1.0 | MIT OR Apache-2.0 | toml |
| toml_writer | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | toml |
| serde_spanned | 1.1.3 | MIT OR Apache-2.0 | toml |
| winnow | 0.7.15, 1.0.5 | MIT | toml's parser |

Every identifier is `MIT` or `Apache-2.0`. Every package ships its licence text.

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 51 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |

## 2026-11-21: `format` (roadmap R3.7, P0c)

**Scope.** As above, on the `Cargo.lock` of this commit, with cargo-deny 0.22.0 and cargo 1.100.

**Added to the shipped graph**, by `fantasymapcraft-format`: `crc32fast`, for the CRC-32 of format
0's ZIP entries. `serde_json`, already in the graph, now ships too (bundle and patch JSON).

| Crate | Version | Licence | Through |
|---|---|---|---|
| crc32fast | 1.5.5 | MIT OR Apache-2.0 | `format` |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | crc32fast |

**Not added: `craft-zip`.** Architecture §1.4 and the reuse audit plan it for the bundle envelope.
At our craft-libs rev it depends on `zip` 9.8.1, whose dependency `constant_time_eq` 0.6.1 is not
optional and is licensed `CC0-1.0 OR MIT-0 OR Apache-2.0`; `MIT-0` is on neither our list nor the
suite's, so `cargo xtask licences` refuses it (the same question as `blake3` above). Its graph was
otherwise acceptable: no other app's crates, the wasm32 build passed, and its writer is
deterministic. The map file instead writes and reads a minimal ZIP of its own
(`crates/format/src/zip.rs`, our own code from the PKWARE APPNOTE layout).

**`miniz_oxide` 0.9 (R8 F1b).** Packs and unpacks the map's document with DEFLATE in that ZIP. Pure Rust, no
`unsafe`, `MIT OR Zlib OR Apache-2.0`, and in the graph already, under `png`. `flate2`, also there, is a layer
over it that adds streams we do not need.

**Not added: `chrono`.** AGENTS.md rule 12 asks for it for calendar dates, but cargo-deny reports
RUSTSEC-2026-0543 (chrono unmaintained, every version, no fixed release), so `cargo xtask deny`
fails with it. `meta.json` stores Unix milliseconds from `base::Clock` and does no calendar
arithmetic, so the rule is not engaged; which date library to use is a question with the owner.

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 55 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |

## 2026-11-21: `render` (roadmap R3.7, P0c)

**Scope.** As above, on the `Cargo.lock` of this commit, with cargo-deny 0.22.0 and cargo 1.100.

**Added to the shipped graph**, by `fantasymapcraft-render`: `vello_cpu` (the CPU reference
rasteriser, features `std` and `u8_pipeline` only: no text, no PNG of its own, no threads),
`fearless_simd` named directly only for its `force_support_fallback` feature (see below), and `png`
for export, taken directly rather than through craft-image-codecs, which the reuse audit found heavy
for the wasm build. No other app's crates (rule 9). With `cargo tree -e normal,build`:

| Crate | Version | Licence | Through |
|---|---|---|---|
| vello_cpu | 0.4.0 | Apache-2.0 OR MIT | `render` |
| vello_common | 0.4.0 | Apache-2.0 OR MIT | vello_cpu |
| fearless_simd | 1.2.0 | Apache-2.0 OR MIT | `render`, vello_cpu |
| fearless_simd_macros | 0.1.0 | Apache-2.0 OR MIT | vello_cpu |
| peniko | 0.6.1 | Apache-2.0 OR MIT | vello_common |
| color | 0.3.3 | Apache-2.0 OR MIT | peniko |
| linebender_resource_handle | 0.1.1 | Apache-2.0 OR MIT | peniko |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | vello_cpu |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | bytemuck |
| guillotiere | 0.7.0 | MIT/Apache-2.0 | vello_common |
| euclid | 0.22.14 | MIT OR Apache-2.0 | guillotiere |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | euclid |
| autocfg | 1.5.1 | Apache-2.0 OR MIT | num-traits (build) |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | vello_cpu |
| foldhash | 0.2.0 | Zlib | hashbrown |
| log | 0.4.35 | MIT OR Apache-2.0 | vello_common |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | vello_common |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | thiserror |
| png | 0.18.1 | MIT OR Apache-2.0 | `render` |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | png |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | png |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | png |
| miniz_oxide | 0.8.9, 0.9.1 | MIT OR Zlib OR Apache-2.0 | png, flate2 |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | miniz_oxide |
| simd-adler32 | 0.3.10 | MIT | fdeflate, miniz_oxide |

The policy graph (all features) also holds vello_cpu's optional text stack (`glifo`, `skrifa`,
`read-fonts`, `font-types`, `yoke`, `zerofrom`, …) and flate2's `zlib-rs`; we do not enable those
features, and every identifier of theirs is on our list too (`cargo xtask licences`).

**Determinism (§4.3; the CPU renderer is the oracle).** vello_cpu is **not** bit-identical across
targets as it comes: it picks a SIMD level at run time (`Level::try_detect`), and
`fearless_simd`'s `mul_add` is a fused multiply-add on Neon (`vfmaq_f32`) and AVX2 (`_mm_fmadd_ps`)
but separately rounded on SSE4.2, wasm32 without relaxed-simd and the scalar level; vello_common
uses `mul_add` in strip coverage (`strip.rs`) and curve flattening (`flatten_simd.rs`). kurbo's
stroker, which vello_cpu uses for strokes, calls the platform's `hypot` and `atan2`. So `render`
(1) always passes `Level::fallback()`, the scalar level, which `force_support_fallback` makes exist on
every target; (2) runs single-threaded with the u8 pipeline; (3) hands vello_cpu only straight-edged
paths (no curve flattening) and expands strokes itself with `+ − × ÷ sqrt` only; (4) snaps
coordinates to 1/256 pixel after clipping, so they are exact in `f32`. Measured: the same raster
and SVG bytes on x86_64 (scalar and AVX2 levels) and wasm32 (Node), for a scene with translucent
clipped groups, strokes and slanted edges. The test `golden` keeps that scene's raster, SVG and
PNG hashes and checks them on every CI target, macOS aarch64 included.

**PNG bytes** do not depend on Cargo features elsewhere in the build: `render` pins png's filter
(`Adaptive`) and its compression to `FdeflateUltraFast` (`fdeflate`, one implementation). png's
levelled compression would go through `flate2`, whose back end (miniz_oxide, zlib-rs, system
zlib) any crate can switch by a feature, changing the compressed bytes.

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 90 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |
| `cargo xtask wasm` | **pass**: 10 crates of L0–L6 |

## 2026-11-21: `platform` authorities, `mcp` and `fantasymapcraft-cli` (roadmap R3.7, P0c)

**Added.** `cap-std` 4.0 in `platform` (the automation roots' confinement: files opened beneath an
open root directory, never by path; architecture §4.2 names it as the candidate), and
`craft-mcp-server` from craft-libs at the workspace's one rev in `mcp` (the protocol layer; reuse
audit row "mcp", action 5). Both are at the edge: `cap-std` only in `platform`, `craft-mcp-server`
only in `mcp` (L8).

**`craft-mcp-server`'s gate** (reuse audit; architecture §1.4 "not rmcp"): its whole tree is
`serde_json`, already in the graph; no other app's crates, no async runtime (craft-libs'
`craft-jsonrpc` has an optional `tokio` feature, but `craft-mcp-server` does not depend on it).
It publishes no licence text, so craft-libs' `LICENSE-MIT` and `LICENSE-APACHE` at the rev are in
`third_party/crates/craft-mcp-server-0.1.0/`, unchanged.

**`cap-std`'s tree**, all `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` or `MIT OR
Apache-2.0`: `cap-primitives`, `ambient-authority`, `fs-set-times`, `io-extras`, `io-lifetimes`
(2.0 and 3.0: a duplicate cargo-deny warns about, not denies), `ipnet`, `maybe-owned`, `rustix`,
`rustix-linux-procfs`, `linux-raw-sys`, `errno`, `libc`, `once_cell`, `winx` and `windows-sys` with
its target crates on Windows. The `unsafe` of `openat`-style calls is in these crates, not ours
(every crate here keeps `unsafe_code = "forbid"`). `platform` also names two of them directly,
per target, to read where an opened root is and what it is (its identity, and its ancestors'
through handles) and to sync a folder through its handle: `rustix` (`fs`, Unix: `fstat`,
`openat(fd, "..")`, and `F_GETPATH` on macOS and iOS) and `winx` (Windows:
`GetFinalPathNameByHandleW`, `GetFileInformationByHandle`, `ReOpenFile`); both were already in the
graph at the same versions, with the licences above.

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 121 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |

**Dev-dependency `cap` 0.1.2** (`MIT OR Apache-2.0`, no dependencies of its own) in `engine`: the
counting global allocator of `tests/memory`, its own test binary, which checks that exports
allocate no more than they were admitted for. Its `unsafe` `GlobalAlloc` implementation is in the
crate; the test only declares `#[global_allocator]`, which is safe code.

## 2026-11-21: `ui-egui` and the desktop app (roadmap R3.7, P0c)

**Added.** In `ui-egui` (L8): `egui` 0.37 (the storytold fork, through the root `[patch]`),
`craft-i18n` and `craft-keymap` (feature `egui`) from craft-libs at the workspace's one rev, each
behind one module (`i18n`, `keys`; reuse audit row "ui-egui"). In the desktop app: `eframe` 0.37
(the fork; `wgpu`, and `glow` as the renderer when wgpu cannot start, `accesskit`, `default_fonts`, `wayland`, `x11`, no other defaults) and `rfd`
0.17.2 (file dialogs). Dev only: `egui_kittest` 0.37 (the fork; headless UI tests, no renderer).
`craft-ui` is not used (reuse audit). `craft-control` is left out until `--connect` has a caller.

**Gate.** No other app's crates (rule 9): the only git crates are craft-libs' and the fork's. The
egui family stays in `ui-egui` and the desktop app (`cargo xtask layers`); L0–L6 are unchanged
and still build for wasm32 (`cargo xtask wasm`). About 360 packages join the graph, almost all
the windowing, GPU and accessibility stacks of eframe (winit, wgpu, naga, AccessKit, zbus on
Linux, objc2 on macOS, windows-rs on Windows) and ICU4X data behind `craft-i18n`.

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` (duplicate versions warned, not denied) |
| `cargo xtask licences` | **fails on one package**: `self_cell 1.3.0`, `Apache-2.0 OR GPL-2.0-only`, which `epaint` (any egui) requires; our list wants every identifier of an `OR` allowed. Waiting for the owner's decision (N20) |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices`. `dispatch 0.2.0` (macOS only, through the winit fork's `objc2-foundation` feature `dispatch`) declares `MIT` but publishes no licence text, in the package or its repository at the published commit: its text is the standard MIT text naming its declared author, reconstructed (coordinator call C4) and marked so by `third_party/crates/dispatch-0.2.0/RECONSTRUCTED.md`, which `notices` records in `ATTRIBUTION.md` |

**Licence texts supplied** (`third_party/crates/`, unchanged): for the egui fork's crates, the
fork's `LICENSE-MIT` and `LICENSE-APACHE` at the pinned rev (and `epaint_default_fonts`' font
licences, `fonts/*.txt`, under `LICENSES/`); for `craft-i18n` and `craft-keymap`, craft-libs' at the
rev; for AccessKit, objc2's crates, `block2`, `dispatch2`, `objc-sys`, `clipboard-win`,
`profiling` and `spirv`, the licence files of the commit each published version was cut from
(its `.cargo_vcs_info.json`), from the crate's folder or else the repository root.

## 2026-11-21: `gpu` (roadmap R3.8, P1-G1)

**Added.** In `gpu` (L6): `wgpu` 30.0.2 with its default features, the version and features
egui-wgpu already resolves for the desktop app, so the host's device can be shared and no crate
joins the graph through it; and `craft-gpu` from craft-libs at the workspace's one rev, for its
`DeviceCaps` behind `gpu::Caps` (reuse audit, P1 plan §3.7). `craft-gpu`'s own dependencies,
`serde` and `thiserror` 2.0.21, were already in the graph. `craft-gpu-null` is not used: the
compositor's tests need a real device (a software one, Mesa's llvmpipe), and `craft-gpu-wgpu` is
not used: it creates devices by its own policy, while ours is the host's. `craft-gpu` publishes no
licence text, so craft-libs' `LICENSE-MIT` and `LICENSE-APACHE` at the rev are in
`third_party/crates/craft-gpu-0.1.0/`, unchanged. No other app's crates (rule 9).

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 434 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |
| `cargo xtask wasm` | **pass**: 13 crates of L0–L6 |

## 2026-11-21: the capsule wet pass (roadmap R3.8, P1-G2a)

**Added.** `gpu` now depends on our `brush` (L4) and `brush-model` (L2), no third-party crate.
`testkit` (dev only) depends on `craft-render-parity` from craft-libs at the workspace's one rev,
for CIEDE2000 between two pictures (the wet/dry measure, `testkit::parity`), and dev-depends on
`gpu`, `render`, `brush` and their types for its parity test. Through `craft-render-parity` and
its `craft-cms` (craft-libs, same rev) these join the graph, in test builds only: `md-5` 0.10.6,
`digest` 0.10.7, `block-buffer` 0.10.4, `crypto-common` 0.1.7, `typenum` 1.20.1, `rayon` 1.12.0,
`rayon-core` 1.13.0, `crossbeam-deque` 0.8.8, `crossbeam-epoch` 0.9.21 (each `MIT OR Apache-2.0`,
both alternatives on our list) and `generic-array` 0.14.7 (`MIT`). None ships (`testkit` is a
dev-dependency only), so `notices` is unchanged. No other app's crates (rule 9).

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 446 packages, 7 targets |
| `cargo xtask notices --check` | **pass**: NOTICE and ATTRIBUTION.md current, nothing new ships |
| `cargo xtask wasm` | **pass**: 13 crates of L0–L6 |

## 2026-11-21: the feel rig, first touch (roadmap R3.8, P1-R1)

**Added.** `apps/fantasymapcraft-feelrig` (unshipped, `publish = false`) depends on eframe and egui
(the workspace's storytold fork, already resolved for the desktop app), `wgpu` 30.0.2 (already in the
graph through `gpu` and egui-wgpu), `png`, `serde`, `serde_json` and `toml` (all already in the
graph), and our `base`, `stroke`, `brush-model`, `brush`, `geom`, `pack`, `derive`, `render`, `gpu`,
`engine` (the development pack's recipes only) and `platform`; `craft-testkit` as a dev-dependency.
It turns on `serde_json`'s `float_roundtrip` feature (no new crate), so a recording's `f64` sample
times and positions read back bit for bit; Cargo unifies features, so other crates built together
with the rig parse floats exactly too. `platform` now depends on `base` on every target (it was
native only) and, on wasm32 only, on `web-time` 1.1.0 (`MIT OR Apache-2.0`, both on our list; already
in the graph through winit and egui) for `SystemClock`. The rig's dab walker is adapted from
storytold/photocraft (MIT OR Apache-2.0) at `0dfd74d`, with its `LICENSE-MIT`, `LICENSE-APACHE` and
`NOTICE` in `third_party/photocraft/` and an entry in `third_party/vendored.toml`; no PhotoCraft crate
is a dependency (rule 9).

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 447 packages, 7 targets |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` (PhotoCraft's notices added) |
| `cargo xtask wasm` | **pass**: 13 crates of L0–L6 |

## 2026-11-25: `jiff` for the pack ledger's dates (roadmap R4.1, R4 S3)

**Added to the shipped graph**, by `fantasymapcraft-pack`: `jiff` with no default features (civil dates
only: no time zone database, no `std` or `alloc` feature, no `serde`), for checking that a ledger's
receipt dates are calendar days. Decision D35 chose `jiff` over `chrono`, a recorded departure from
AGENTS.md rule 12: `chrono` fails `cargo xtask deny` (RUSTSEC-2026-0543, see the `format` entry above).
Both alternatives of `Unlicense OR MIT` are on our list, so no licence choice is recorded (D38 applies
only when one alternative is off it). `jiff-static` is in `Cargo.lock` only through jiff's never-true
`cfg(any())` dependency and is not built; `portable-atomic` and `portable-atomic-util` are built only
on targets without pointer-sized atomics, none of ours.

| Crate | Version | Licence | Through |
|---|---|---|---|
| jiff | 1.0.1 | Unlicense OR MIT | `pack` |
| jiff-core | 1.0.1 | Unlicense OR MIT | jiff |

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass**: `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo xtask licences` | **pass**: 450 packages, 7 targets, 1 recorded OR choice (unchanged) |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` (jiff and jiff-core added to `NOTICE` and `ATTRIBUTION.md`) |
| `cargo xtask wasm` | **pass**: 13 crates of L0–L6 |

## 2026-12-14: `craft-control` for `mcp --connect` (roadmap R5.6, AU3b)

**Added to the shipped graph**, by `fantasymapcraft-mcp`: `craft-control` from craft-libs at the
workspace's one rev, without its `agents` feature: the loopback listener with its token files and
the client, the edge the reuse audit planned for `--connect`. It brings no other new package
(`getrandom`, `serde` and `serde_json` were here). Only `mcp` (L8) uses it; the desktop app and the
CLI reach it through `mcp::window`. It publishes no licence file of its own: craft-libs' two texts
are in `third_party/crates/craft-control-0.1.0/`, unchanged.

| Crate | Version | Licence | Through |
|---|---|---|---|
| craft-control | 0.1.0 | MIT OR Apache-2.0 | `mcp` |

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass** |
| `cargo xtask licences` | **pass**: 530 packages, 7 targets, 1 recorded OR choice (unchanged) |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |
| `cargo xtask pins` | **pass** |

## 2026-12-14: `zune-jpeg` and `base64` used directly (roadmap R5.1, RI)

**No package added to the graph.** `fantasymapcraft-render` now uses `zune-jpeg` and `zune-core`, hayro's
JPEG reader (through `craft-pdf`), to read a JPEG laid under the map to trace, and
`fantasymapcraft-doc` uses `base64` (krilla's) for that file in the map's JSON. craft-libs' own
`craft-jpeg` was tried first (AGENTS.md rule 9): at our rev it reads many progressive photos wrongly
(its AC refinement skips 17 zeros for a ZRL's 16) and calls them damaged. `craft-image-codecs`, which
wraps both, would add readers for some twenty formats. Move to craft-libs' reader once it is fixed.
`zune-jpeg` asserts on some subsampled frames: `render::picture` refuses those before decoding.

| Crate | Version | Licence | Through |
|---|---|---|---|
| base64 | 0.22.1 | MIT OR Apache-2.0 | `doc` |
| zune-core | 0.5.3 | MIT OR Apache-2.0 OR Zlib | `render` |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | `render` |

## 2026-12-19: `craft-settings` (roadmap R8 A1)

**Added.** In `platform` (L1) and `engine` (L7), `craft-settings` from craft-libs at the workspace's one rev, as the
architecture names it for the app's settings: `platform` opens the settings file in the app's data folder and is the only one that
reads or writes it, `engine` implements its trait for the settings' type. It brings `craft-atomic` (craft-libs) and `dirs` with
`dirs-sys` and `option-ext`; `toml_edit` was here. `dirs` finds a system's configuration folder, which is not asked for: ours is
the data folder. `option-ext` is the MPL-2.0 crate `deny.toml` excepts by name, unmodified. Neither craft-libs crate publishes a
licence text: craft-libs' two are in their folders in `third_party/crates/`, unchanged.

| Crate | Version | Licence | Through |
|---|---|---|---|
| craft-atomic | 0.1.0 | MIT OR Apache-2.0 | `craft-settings` |
| craft-settings | 0.1.0 | MIT OR Apache-2.0 | `platform`, `engine` |
| dirs | 7.0.0 | MIT OR Apache-2.0 | `craft-settings` |
| dirs-sys | 0.5.0 | MIT OR Apache-2.0 | `dirs` |
| option-ext | 0.2.0 | MPL-2.0 | `dirs-sys` |
| redox_users | 0.5.3 | MIT | `dirs-sys`, Redox only |

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass** |
| `cargo xtask licences` | **pass** |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |
| `cargo xtask pins` | **pass** |

## 2026-12-21: `craft-platform` (the system's light or dark theme)

**Added.** In the desktop app, `craft-platform` from craft-libs at the workspace's one rev, features `appearance` and `egui`: whether a
Linux desktop is light or dark, which the window library does not know. It does nothing on Windows and macOS. It brings no other
crate: `zbus`, `async-io`, `async-channel`, `async-process` and `futures-lite` were in the lock file.

| Crate | Version | Licence | Through |
|---|---|---|---|
| craft-platform | 0.1.0 | MIT OR Apache-2.0 | the desktop app |

| Check | Result |
|---|---|
| `cargo xtask deny` | **pass** |
| `cargo xtask licences` | **pass** |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |
| `cargo xtask pins` | **pass** |

## 2026-12-22: `jiff`'s time zones (the time of day in the editor's questions)

**Added.** `fantasymapcraft-platform` uses `jiff`, which `pack` and `ui-egui` had, with its features `tz-system` and `tzdb-zoneinfo`: how far
this computer's time zone is from UTC, read from the system's own database on Linux and macOS. Windows has none that `jiff` reads, so
there, and only there, `tzdb-bundle-always` brings `jiff-tzdb`, the IANA database as `jiff` packs it (about 200 KB). A browser tells it
itself. `std`, `log` and `windows-link` were in the graph.

| Crate | Version | Licence | Through |
|---|---|---|---|
| jiff-tzdb | 1.0.0 | Unlicense OR MIT | `jiff`, Windows only |

| Check | Result |
|---|---|
| `cargo deny --offline check` | **pass** |
| `cargo xtask licences` | **pass** |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |

## 2026-12-25: the system's clipboard (what is copied reaches other programs)

**Added.** In the desktop app, `egui-winit`'s feature `clipboard`, by naming the crate that eframe already uses. Without it egui keeps a clipboard of
its own, and nothing copied in the app could be pasted anywhere else.

- **On Wayland, GNOME above all,** what is copied goes through the window's own connection (`wl_data_device`, in the winit fork), which every Wayland
  desktop has. The feature `arboard` alone would go by the data-control protocol, which GNOME mostly does not offer to a program. This path is only
  there with the whole feature, and that needs `smithay-clipboard`, though a Wayland window starts neither it nor `arboard`.
- **0.7.2, not newer:** the egui fork pins it, as 0.7.3 brings a second `smithay-client-toolkit` and `calloop` beside winit's. It is the one new entry
  in the lock file; its dependencies (`smithay-client-toolkit` 0.19.2, `wayland-backend`, `libc`) were there. It has no build script. No version
  of another crate changed.
- `arboard` and what it brings were in the lock file, and are now built: it is the clipboard on X11, Windows and macOS.

| Crate | Version | Licence | Through |
|---|---|---|---|
| smithay-clipboard | 0.7.2 | MIT | egui-winit, Linux |
| arboard | 3.7.0 | MIT OR Apache-2.0 | egui-winit |
| wl-clipboard-rs, os_pipe, tree_magic_mini, petgraph, fixedbitset, nom, hashbrown 0.15, foldhash 0.1 | `Cargo.lock` | MIT, Apache-2.0 or Zlib | arboard, Linux |
| clipboard-win, error-code | 5.4.3, 3.4.0 | BSL-1.0 | arboard, Windows |
| tiff, fax, pin-project | `Cargo.lock` | MIT or Apache-2.0 | arboard's pictures |

| Check | Result |
|---|---|
| `cargo deny --offline check` | **pass** |
| `cargo xtask licences` | **pass** |
| `cargo xtask notices --check` | **pass** after `cargo xtask notices` |
