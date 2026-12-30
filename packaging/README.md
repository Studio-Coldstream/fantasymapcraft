# Packages

What people install. One folder a system, each with a `package` script; the names and the environment are those storytold's shared
release workflow calls (`storytold/craft-common-actions`, `release.yml`), which this repository does not use yet. Nothing here
publishes. The Mac script signs ad hoc, without an Apple certificate.

| System | Script | Makes | State |
|---|---|---|---|
| Linux | `linux/package.sh` | `.tar.gz`, `.deb`; an AppImage and its runtime's source when asked | built and tried |
| Windows | `windows/package.sh`, run on Linux | an installer (`.msi`), a portable `.zip` | built; the zip tried on Windows, 0.2.0-rc.2's installer by hand on Windows 11 |
| macOS | `macos/package.sh`, run on an Apple silicon Mac | `.app` in a `.dmg` and `.zip` | built and tried on a Mac by script (signature, opening the image, all three kinds of map); nobody has sat at its window yet |
| A browser | `web/package.sh` | a folder for a web server, as `.tar.gz` | built, and tried in Chromium and Firefox |

`sign.sh` joins the scripts' lists of checksums into the one the program reads when it updates itself, and signs it: [releasing](../docs/releasing.md),
"Signing a release". Each script builds the program with what it is packaged as (`FANTASYMAPCRAFT_PACKAGE`): a release looks for a newer version once a day, a trial only
when it is asked.

## Versions and package checks

The workspace version is the public version; an outside `FANTASYMAPCRAFT_VERSION` must match it exactly or packaging stops.
`release-checked` adds `-trial` to filenames, package descriptions and the shared version shown in Help, CLI and the browser.
Linux and Windows compare both staged programs' complete `--version` output, including trial and commit identity, before archiving.
Windows needs Wine (`WINE` may name its executable) for this check, including with `--skip-build`; a stale build is refused.
Run `cargo xtask packaging` for both regression suites: `bash packaging/tests.sh` and `python3 -B -m unittest discover -s packaging/macos`.
This runs in `ci` and the local merge gate, including full `gate --auto` selections; never under Wine or on the test boxes.
It needs bash, Python 3.11+, dpkg, GNU-compatible shell utilities and shasum (the complete required tool list is at the start of `tests.sh`).
Missing tools fail by name. Both suites run even if one fails, with the failing part and its last output lines reported.
The suites create their own temporary synthetic fixtures, including `CRAFT_FONTS_DIR`, `DIST`, `CARGO_TARGET_DIR` and AppImage registration data.
No font checkout, existing package, network, Rust package build or Apple tools are needed; Python bytecode writes are disabled by the check.
Every package has a plain-text `README.txt` for the person who has it, made of the parts of `README.txt.in` that are for its system
and for a trial or a release: at the top of an archive and of the Mac's disk image, in the installer's folder on Windows, in
`usr/share/doc/fantasymapcraft` in a `.deb`, and in `Contents/Resources` in the Mac's app.
In a `.deb`'s version a trial and a candidate have `~` for `-` (`0.2.0~rc.1`), by which Debian's tools take them for older than the version itself, and a
trial also has the time of its commit (`0.1.3~trial.202612281118`). `apt` asks before it goes back to an older one, and refuses with `-y`.

## Linux

```sh
CRAFT_FONTS_DIR=<checkout of storytold/craft-fonts> packaging/linux/package.sh
```

The packages land in `dist/release/` with their SHA-256 sums. Each holds the app, the command-line tool, the icon, the `.fmap` file type
and every licence and notice. With [zig](https://ziglang.org) on the `PATH` they run from glibc 2.35 on (Ubuntu 22.04, Debian 12).
The menu entry is the one in this folder; once there are translations in `i18n/`, it is the one
`cargo xtask i18n` makes of it with them, in target/i18n/packaging. Only translated GenericName, Comment and Keywords rows are
added; the rest stays English, and the app's identity, launch command and file types stay as they are. The tar, .deb and AppImage have the same one.

The `.deb` asks for the window libraries of both X11 and Wayland, without which the app ends as it starts; the graphics drivers and a
file chooser (the desktop's portal, or `zenity`) are recommended, and so is `pkexec`, by which the program installs a newer `.deb`; it asks for `ca-certificates`, as it
fetches that over https. Who unpacks the `.tar.gz` needs the same libraries (`Depends` in `linux/package.sh`).

- **To try the app before the map format is final**: `FANTASYMAPCRAFT_PROFILE=release-checked`. A release build neither saves nor opens
  maps until then; this one does, and its files are named `-trial`.
- **AppImage**: `--formats "tar deb appimage"`; it has rules of its own, below.
- **Not made**: `.rpm`, Flatpak.

### AppImage

Starting an AppImage installs nothing. Run `./file.AppImage --integrate` to register a launcher, and
`./file.AppImage --unintegrate` before moving or deleting it. Its separate desktop ID ends in `.AppImage.desktop`, so it never
shadows the .deb's launcher. An existing AppImage registration is refused, rather than taken over, while that AppImage is there; unregister its owner first.
Only the matching AppImage can unregister it. Integration adds only that launcher, with a generic graphics icon; it does not
install MIME definitions or icons over system files. An old trial's legacy launcher with the .deb's ID may need manual removal
from the user's applications folder; check its Exec path first. Desktop menu behaviour remains to be tried on a real desktop.

What starts an AppImage is a program of the AppImage project, its runtime, with our files behind it. It has libfuse in it, which is
LGPL-2.1, a licence that is not on our list. The owner allowed it as an exception for this one file: the runtime of
[type2-runtime release 20251108](https://github.com/AppImage/type2-runtime/releases/tag/20251108), commit `dd6cebe`, unchanged, SHA-256
`2fca8b44…ec260d` (x86-64) and `00cbdfcf…d87444` (ARM); the script has the whole sums and takes no other. Nothing of ours is linked
with it, and the `.tar.gz` and the `.deb` do not have it.

| In it | Version | Licence | Source |
|---|---|---|---|
| type2-runtime | 20251108 | MIT | https://github.com/AppImage/type2-runtime |
| libfuse, with one patch of the AppImage project | 3.15.0 | LGPL-2.1 | https://github.com/libfuse/libfuse |
| squashfuse | 0.5.2 | BSD-2-Clause | https://github.com/vasi/squashfuse |
| zlib | 1.3.1 | Zlib | https://zlib.net |
| zstd | 1.5.6 | BSD-3-Clause | https://github.com/facebook/zstd |
| mimalloc (the runtime's own notice leaves it out) | 2.1.7 | MIT | https://github.com/microsoft/mimalloc |
| musl, with Alpine Linux's patches | 1.2.5 | MIT | https://musl.libc.org |
| libgcc, small parts | 14.2.0 | GPL-3.0-or-later with the GCC Runtime Library Exception | https://gcc.gnu.org |

- **In the AppImage**, in `usr/share/doc/fantasymapcraft/appimage-runtime/` beside our own `NOTICE`: `NOTICE.txt`, which says all this and
  how to put a changed libfuse in, and every licence's text. They are kept in `third_party/appimage-runtime/`.
- **Beside the AppImage**: `….AppImage.runtime-source.tar`, made with it: the source of all of these but libgcc, from the addresses in
  `third_party/appimage-runtime/sources.txt`. LGPL-2.1 (section 6) asks for it, and the AppImage project gives out no such file.
  **Whoever gives out an AppImage gives out this file at the same place, for as long as the AppImage is there**, and the page
  says: "The AppImage uses libfuse, under the LGPL 2.1; its source is in the `.runtime-source.tar` file." Do not unpack it if you write
  code here (AGENTS.md, rule 23).
- The script makes no AppImage when a text is missing or another, when the runtime or a source has another sum, or when `NOTICE.txt` is
  about another runtime. **A newer runtime is a new decision**: its parts, texts and sources are read and recorded again.
- **None is given out yet.** The suite's licence standard lists no LGPL, says that a licence not on it must not be used until it is
  added, and has no exception for one file. Until a proposal is accepted there, or its maintainers say that a package's starter is not
  meant, the script refuses the `release` profile and makes an AppImage only to try here (`release-checked`).

## Windows

```sh
CRAFT_FONTS_DIR=<checkout of storytold/craft-fonts> packaging/windows/package.sh
```

It runs on Linux: `cargo xtask windows` builds with zig, as the merge gate's Windows tests are built, and wixl (from msitools) makes the
installer. Where wixl is not installed, `WIXL` names a command that runs it, such as
`podman run --rm -v $PWD/target:$PWD/target <image> wixl`. The suite's release workflow builds on Windows and calls a `package.ps1`:
that one is not written.

The installer is for the person who runs it, in `%LOCALAPPDATA%\Programs\FantasyMapCraft`, so it asks for no administrator. It makes a
Start menu entry and offers the app for `.fmap` files (Windows asks once, where no app is chosen yet), and a newer version takes the older one's place. Nothing is signed, so Windows warns before
it starts one.

### Installer language

Once there are translations, the MSI build uses the source that `cargo xtask i18n` makes with them.
Set `FANTASYMAPCRAFT_INSTALLER_LANGUAGE` to en (default), de, es, fi, fr, sv, uk
or zh-hans. A non-English choice requires a catalog with real translated rows;
missing installer rows fall back to English. Locale variants have a locale suffix
in their MSI file name. The portable ZIP is unchanged.
The few application-authored conditions, shortcut description and map-type name
come from the translations; identity, GUIDs, paths, build macros and commands
stay fixed. No installer-language picker is added. Product language and database
code page follow the selected locale (1252, Ukrainian 1251, Simplified Chinese 936).
The [WiX Product](https://docs.firegiant.com/wix3/xsd/wix/product/) and
[Package](https://docs.firegiant.com/wix3/xsd/wix/package/) attributes distinguish
its database and summary code pages; [Microsoft's code-page guidance](https://learn.microsoft.com/en-us/windows/win32/msi/code-page-handling-windows-installer-)
requires localized strings to fit that database. Generation/XML escaping is tested;
actual localized MSI compilation and installation still need wixl and Windows.
There are no translations yet.

### Installer numbers and Windows minimum

Set both `FANTASYMAPCRAFT_MSI_VERSION` (new) and `FANTASYMAPCRAFT_PREVIOUS_MSI_VERSION` (last distributed), also for ZIPs.
They are three decimal numbers, major 0–255, minor 0–255, build 0–65535, without leading zeroes; the new tuple must be greater.
The release manager keeps the last distributed tuple in the release record and never resets it for a public version or channel.
Use `0.1.3` as the previous tuple before the first package under this rule (the old script's workspace version); start at `1.0.0`.
Every distributed build consumes a tuple (its ZIP and MSI share it), trials and candidates included: for example `1.0.0` trial, `1.0.1` rc.1, `1.0.2` final.
Increment the last field; after 65535 increment the middle field and reset the last, then similarly the first after 255.
After 255.255.65535 stop: a new installer strategy needs a separate decision. Rebuilding the same unpublished artifact may reuse
its number; never distribute different contents with a consumed number. Keep public SemVer separately in filenames and display strings;
the numeric Windows resources and MSI ProductVersion use the ordered tuple. Packaging checks against the supplied previous tuple;
it cannot independently know what has been distributed, so recording the truthful previous value is a release-manager obligation.

A newer MSI replaces the older package. A different MSI with an equal or older tuple is blocked with
"This version of FantasyMapCraft, or a newer one, is installed already. To install this one, first remove the other in Settings, Apps. Your maps stay."
Running the identical installed MSI may offer Windows maintenance/repair; it does not silently install a different build.
These paths, including cancel, removal and preserved maps, **are to be tried on real Windows**.

The name in the list of installed programs has the public version ("FantasyMapCraft 0.1.3-trial"); the version Windows shows beside it is this tuple.

The declared minimum is **x64 Windows 10 version 1507 (build 10240), with UCRT; to be tried**. The installer reads the native registry's
CurrentBuildNumber, rather than trusting VersionNT (which reports 603 on Windows 10), and refuses older builds.
Real PE imports are saved by packaging to target/windows-package/imports.txt for both staged programs; review them again for each release.
The current inspection and its limits are in [the import audit](windows/imports.md). No VC++ redistributable is prescribed without imports requiring it.

## macOS

```sh
CRAFT_FONTS_DIR=<checkout of storytold/craft-fonts> packaging/macos/package.sh
```

Run on Apple silicon, outside Rosetta, with Rust and Xcode command line tools. The script uses `cargo --offline --locked -j 4`;
fetch the locked dependencies beforehand if they are not cached. To try draft maps, set `FANTASYMAPCRAFT_PROFILE=release-checked`.
It always takes the workspace version, rather than `FANTASYMAPCRAFT_VERSION`. Prerelease text stays in the archive name and the programs;
the two Apple bundle version fields use the numeric core (for example, 1.2.3 from 1.2.3-rc.1).

The app has both programs in `Contents/MacOS`, where `Automation::program` finds the CLI, the sextant from
`crates/ui-egui/assets/logo` as an icns, and the same licences and notices as the other packages in `Contents/Resources/licences`.
The icon is generated by the existing `app-icons` example, with `iconutil` making the icns. No new asset is imported.
The plist exports `.fmap` as `studio.coldstream.fantasymapcraft.fmap`, not as a ZIP archive (Finder would unpack it), with MIME type
`application/vnd.coldstream.fantasymapcraft+zip`. It declares the graphics and design category, high resolution and system light/dark appearance.
It does not say that the app opens the type (`CFBundleDocumentTypes`): **a map double-clicked in Finder does not reach the editor yet**, and
the Mac would start the app only to say that it cannot open maps. Use File, Open.

The minimum is **macOS 11.0**, Rust's minimum for `aarch64-apple-darwin` and the first macOS on Apple silicon. The script sets
`MACOSX_DEPLOYMENT_TARGET=11.0` for Rust and native builds, checks arm64 architecture and both Mach-O deployment load commands,
and refuses outputs with a different floor. This is a build minimum, not a claim that the app has run on macOS 11.
Graphics and system framework compatibility still need a real Mac, including the oldest supported system.

**D354: no Apple Developer ID certificate and no notarisation.** The CLI is signed ad hoc first, the whole bundle last,
with `codesign --force --sign -`, then both are checked (`--deep --strict` for the bundle). Nothing in the app changes afterward.
This satisfies the arm64 code-signature requirement but does not confer Gatekeeper trust. Nothing removes quarantine.
The [Mac installation guide](../docs/manual/Install-on-a-Mac.md) uses System Settings, Privacy & Security, Open Anyway.

`hdiutil` makes a compressed read-only image, with the app beside a link to Applications; `ditto` makes a ZIP containing the app.
The names are `fantasymapcraft-VERSION-macos-aarch64.dmg` and `.zip` (`-trial` after VERSION for a trial), with
`SHA256SUMS-macos-aarch64.txt` (or `SHA256SUMS-macos-aarch64-trial.txt`), in `dist/release/`.
The signed staging bundle and load-command reports stay in a unique folder under target/macos-package.* for inspection.
Metadata and staging can be tested here: `python3 -m unittest discover -s packaging/macos -p 'test_*.py'` (Python 3.11 or later; not needed by the package script).
The staging tests use stand-ins for Mac tools; they check paths, resources, archive names, checksum contents, signing order and refusal of an incompatible architecture or deployment floor.
`macos/try.sh`, run after it on the same Mac, also over ssh, tries both files as far as that goes without a screen.
Both scripts ran on a Mac for 0.2.0-rc.1 (29 December 2026): the signature, the icon, the disk image and all three kinds of map hold. The window, opening the files in Finder, **Open Anyway** and quitting remain untried.

The pinned winit fork (`a517b38`) exposes `with_close_requested_on_terminate`; the app enables it through eframe's event-loop builder.
Cmd-Q, the native menu and Dock Quit become close requests through our own question; the last window ends the program.
The default native menu has About, Services, Hide and Quit; File/Edit and other map menus stay inside the window.
The Mac asks a program to quit in the same way when a person logs out, and winit answers every time that it does not quit, then closes the
window: so logging out is stopped once by an open FantasyMapCraft, also with nothing to save (`docs/manual/Install-on-a-Mac.md` says so).
These paths are inspected in source and the shared barrier is tested on Linux, but native delivery is not yet tried.
Finder support needs winit to expose Cocoa open-document events (including launch and already running), eframe to forward them,
and the app to queue each through the editor's existing open/recovery/unsaved-work flow. No new dependency is added here.

**Intel:** not made. It needs a separately built and tried `x86_64-apple-darwin` pair, an explicit deployment floor checked against
all its dependencies, the same bundle/sign/archive steps and separate architecture names/checksums. A universal app would need both
architectures combined before signing and tests on both kinds of Mac. This script deliberately requires arm64.

## A browser

```sh
cargo install --locked wasm-bindgen-cli --version <that of Cargo.lock>
CRAFT_FONTS_DIR=<checkout of storytold/craft-fonts> packaging/web/package.sh
```

Any web server can give out the folder in the `.tar.gz` as it is, over https; nothing runs on the server, and no map leaves the
browser. To try it here: unpack it and run `python3 -m http.server --bind 127.0.0.1` in it. About 12 MB are loaded. What a page cannot
do is in the [app's card](../apps/fantasymapcraft-web/README.md).

### Upgrading a hosted page

The packager gives WASM, its generated JS glue, the folder of the libraries' JavaScript (`snippets-…`) and the icon SHA-256 names made from their contents. The glue names the hashed
WASM and index.html names the hashed glue. Serve `.wasm` as `application/wasm`, JavaScript as `text/javascript`, over HTTPS
(localhost is suitable for trials). Send `Cache-Control: no-cache` for index.html, including a request for `/`, so it is revalidated;
ETag or Last-Modified should accompany it. Hashed assets may use `Cache-Control: public, max-age=31536000, immutable`.
Upload new assets first without deleting old ones, then atomically replace index.html. Keep the old JS, WASM, snippets and icons for at least
30 days, and longer if your allowed lifetime for an open tab or a cached old HTML page is longer; reloading old tabs must keep working.
Do not replace an entire deployment directory while dropping its old assets. Keep the HTTPS origin stable: recovery and settings
belong to it. The regression script checks old and new HTML/glue/WASM references against a merged deployment.
On 28 December 2026 a built page was updated on such a server under headless Chromium: the page loaded its new files, and the old HTML still ran
with the old ones. Another browser, a proxy in between and a tab open through the update remain to be tried. Do not cache HTML as immutable or apply a blanket asset rule to it.

## Names

The app's id is `studio.coldstream.fantasymapcraft`, the owner's choice: the `.desktop` file, the icon, and the window's id
(`APP_ID` in `apps/fantasymapcraft/src/main.rs`), by which a desktop finds the icon. On Windows the installer's `UpgradeCode` is its like. It cannot be changed after
a first release without losing people's settings of which app opens a map.
