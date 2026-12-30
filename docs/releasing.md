# Releasing

What must be true before a version is given to anybody, and how each part is checked. It fills in the suite's checklist
([releases](https://github.com/storytold/craft-contrib/blob/main/standards/releases.md)), which stands above this page. The first version
given to everybody was the candidate 0.2.0-rc.2, on 31 December 2026. Publishing, signing, paid hosted runs and the freeze of the map format each need the owner's yes, each time.

## Before a first release

| What | State |
|---|---|
| The map format is final: `DRAFT` in `crates/format/src/bundle.rs` is false, with golden files of version 1 | done on 29 December 2026 |
| Packages for Linux, Windows and macOS (`packaging/README.md`) | built for all three (0.2.0-rc.2, 30 December 2026); on Windows 11 the owner installed it and tried it by hand on 31 December 2026, on macOS everything by script, and nobody has sat at its window yet |
| The app's id, `studio.coldstream.fantasymapcraft`, and the type of its files, `application/vnd.coldstream.fantasymapcraft+zip` | chosen by the owner; neither can change after the first release |
| The repository is where it stays ("When the repository moves", below) | at `Studio-Coldstream/fantasymapcraft`, public since 31 December 2026; its history begins there |
| The key that signs updates, its public half in the program one version before the first signed release ("Signing a release", below) | made by the owner on 29 December 2026, with a spare; both public halves are in the version after 0.1.5, so the release after that one is the first a program installs by itself |
| `FANTASYMAPCRAFT_MAINTAINER`, the mail address the `.deb` names for whoever answers for it | chosen by the owner on 29 December 2026: the project's own address; everybody can read it in the package. `packaging/linux/package.sh` makes no released `.deb` without it |
| Signing | none bought (D354): the README in each package and the release's page say what Windows and the Mac ask and what to press. SignPath, free for open source, is looked at once the repository is public |
| A release manager who is not the app's lead | to be named |
| The suite's shared release workflow, and its smoke runs on hosted machines | not used yet; costs money |

## When the map format is made final

1. Rehearse it: `cargo xtask freeze`. It changes nothing here: on a copy of the tree it makes the version final, writes the golden files
   ([map-format](map-format.md), §5.5) and runs the tests that read them and the format's own; the other crates' tests are the gate's. Look at what it leaves in `target/freeze/golden/`: the pictures,
   and in the `.json` files what each map reads as.
2. The owner says yes. Then change `DRAFT` in `crates/format/src/bundle.rs` to false and run `cargo xtask freeze --write`, which writes the same
   files where they are kept, once: from then on nothing changes them, and `cargo xtask ci` holds them to that. Take the word draft out of
   `docs/map-format.md` and §6 with it, and commit all of it together. The list of what is newer than the first release (`uses`) is empty from then on by
   itself: what the drafts brought is only read in drafts' files (`DRAFTS` in `crates/format/src/uses.rs`), and what comes later goes into `FEATURES`.
3. Bring up the maps that were made during development, **with a development build of that same commit**: only a development build
   reads a draft's file or version 0's, also those with the type maps had before, and a release build refuses them.

   `cargo run -p fantasymapcraft-cli -- update --folder FOLDER`

   Each map in the folder (not in folders below it) goes to a new file beside it, "<name> (updated).fmap", which is read back and compared before it
   is told. No file that was there is changed, a map that is as it should be is left alone, and running it again makes none twice: a new
   file is known by holding what the old one holds, so if either was changed since, another is made and both are named. Links are
   skipped, and listed. Keep the old files until the new ones were looked at.
4. Without that, a development build asks about each such map when it is first saved, and offers the same.

## When the repository moves

**Before anything public is given out, and not after.** A program takes new versions only from the address it was built with. When a repository moves, GitHub answers
at the old address, but its links name the new one, and the library that fetches them refuses a link to another place. So every copy given out before
a move can still say that there is a newer version, and cannot install it: its user has to get it from the page. Trial copies are replaced by hand.

1. Change `repository` under `[workspace.package]` in the root `Cargo.toml`. The program's links (Help: the manual, the project's page, a report), the
   command line's and the packages' (`Homepage` of the .deb, the software centre's links, the installer's) are made from it. The manual is the
   repository's wiki, so the wiki is there.
2. Put the address it leaves into `BEFORE` in `xtask/src/address.rs`, if it is not there. `cargo xtask address` then names every file that still says it, or this
   name under another owner, `README.md` first; it runs in the gate too. The repository may be called otherwise as well: nothing else goes by its name.
3. Build the packages anew, and press each link of the Help menu in one of them.

## What Update Software needs of a release

The program (Help, Update Software) finds a release on GitHub, and installs it only when the key it knows vouches for it. A release has to have:

- a tag `v<version>`, the version of the root `Cargo.toml`, and be no draft and no pre-release: those are never offered;
- the files under the names the packaging scripts give them, all of the same version. A `-trial` file is never taken;
- `SHA256SUMS.txt`, one list of every file, and `SHA256SUMS.txt.sig`, its signature: `packaging/sign.sh dist` makes both. Without them, or signed by a
  key the program does not know, nothing is installed, and the program shows the page;
- packages of at most 512 MiB: a larger one is taken for a forgery;
- notes that a person can read: they are shown as they are, headings and lists alone drawn as such.

Who does what: a `.deb` is installed by the system's own tool after its question for a password. A `.tar.gz` that was unpacked into a folder of its own is replaced
whole: the new version is made beside it, and the two folders change names in one step (`apps/fantasymapcraft/src/updates/linux/unpacked.rs`). The old one stays beside it, in a hidden
folder `.fantasymapcraft-` and a long number, until the new one has drawn its first frames; one that fails before that is followed by the old one by itself. A folder with anything in it that
did not come with the program, a map or programs of others (`~/.local`), is not replaced. Anything else shows the page: a program from another package manager, one built by hand, an AppImage as long as none is given out, and
**everything on Windows and macOS**.

**No key goes into a version of the program that lacks any of these six**, each with tests in `apps/fantasymapcraft/src/updates/tests.rs`; a change that takes one away takes the keys out with it:

1. root is given the bytes that were signed and no path, no more of them than were summed, and sums them again in a folder of its own;
2. nothing goes back: what is installed at that moment decides, dpkg refuses an older one too, and one window updates at a time;
3. the program does not end while its files are replaced, nor are they once it ends; the question for the password can be given up, and the system's installer keeps nobody longer than some minutes;
4. an unpacked copy that is cut off at any moment is whole, the old version or the new one, and the old one can come back; nothing of a person's is copied, moved or deleted, and only
   the new version itself says that it works;
5. the signed list comes before the package, whose size is held to a limit of ours, and what is in it to the room on each disk it is written to; a `.deb` changes no other package;
6. a clock that was set back brings no second look the same day, and all windows share when the last one was.

Run `packaging/linux/try-update.sh` too before a key goes in, and after any change of what root does: it has a real apt and dpkg do it in two containers, breaks it off, and mends it by the
line the program gives. A package this repository made went through the same script there once, on 28 December 2026. The question for the password (`pkexec`) with the
program itself asking was tried by hand on 29 December 2026, on Ubuntu 26.04 with a test's key and `local-mirror`: permission was given by a key login instead of a typed
password, and the new version came. What closing that question does was tried only with a stand-in for `pkexec` that refuses: nothing was installed, and Try again went through.

What it does not hold: another program may fill the disk while the system installs, and one that is changing the system's packages in that same moment may take away what ours needs. Then
the installation stops halfway, which is told with the line that mends it. The hooks other programs have in apt (snapshots, `etckeeper`) do not see the installation, as dpkg does it.

**Windows replaces itself only when all of this is true**, and `current` in `apps/fantasymapcraft/src/updates.rs` says no until then:

1. the installer and every program in it and in the `.zip` are signed by one publisher, as the library asks;
2. craft-libs leaves our installation where it is. Today it would move one in `%LOCALAPPDATA%\Programs\FantasyMapCraft` to `C:\Program Files\ArtCraft\FantasyMapCraft`, for everybody and
   with an administrator's yes (`crates/update`, `msi_migrate`), whether we are of that suite or not;
3. the installer registers the program under `App Paths`, or an installed copy is taken for an unpacked one and the `.zip` is unpacked over it;
4. `main.rs` lets the library finish (`self_update::finish`) before anything else, as its helper is a copy of our program;
5. the signed list is checked there too, and the whole was tried on Windows: an update, a refused one, and one with a map open.

## Signing a release

An Ed25519 key signs `SHA256SUMS.txt`, and the program knows its public half. GitHub has the files and their checksums, so who gets into the account can change both; without the
key that gets nobody's program to install anything. Everything is done by OpenSSL 3; `packaging/sign.sh` only spares the typing.

**The key, once**, by the owner:

1. `packaging/sign.sh new-key FILE`, with FILE outside the repository. It asks for a password. FILE is a PKCS#8 key in PEM, encrypted with AES-256, and
   `openssl pkey -in FILE -text` reads it anywhere.
2. Make a second one, the spare, and keep it apart from the first, with nobody using it. It can take over at once when the first is lost or stolen.
3. Put both public halves, which the command prints, into `apps/fantasymapcraft/src/update-keys.txt`, each with a comment. **The first release signed is one after the first
   version that knows the key**: a program checks with the keys it was built with.
4. Keep two copies of each file and its password, the password not beside the file. Neither can be made again.

**Each release, here**, after the packages are built and tried:

1. `dist/release/` holds what is given out and the lists of checksums beside it, and nothing else.
2. `packaging/sign.sh dist dist/release FILE` checks every file against its list, joins the lists into `SHA256SUMS.txt`, asks for the password and writes `SHA256SUMS.txt.sig`. It
   refuses a trial's files, a file on no list, and a key the program does not know.
3. All of the folder goes to the release: files, `SHA256SUMS.txt` and `SHA256SUMS.txt.sig`.

By hand it is `openssl pkeyutl -sign -rawin -inkey FILE -in SHA256SUMS.txt -out SHA256SUMS.txt.sig`.

**The list of packages to download** ([pack-format.md](pack-format.md) §11.3) is signed by the same keys, each time it was changed: `packaging/sign.sh packages community/packages.toml FILE`, then
`community/packages.toml.sig` is committed with it: a test of the app fails until both fit. What is signed is a line with the list's SHA-256, never the list itself, as others write in it.

**A package somebody offers** ([CONTRIBUTING.md](../CONTRIBUTING.md)) comes as a pull request with one file in `community/files/`:

1. Read the form. One way of making it is ticked (by hand, or with AI), and every line below it: 100 % the sender's own original work, released under `CC0-1.0`. The pull request changes nothing but that file, which has a name no file had before.
2. `fantasymapcraft-cli pack show FILE.fmpack` says its id, version, makers, licence and how it was made: the same as the form and the file's name. The id's first part is not
   another maker's.
3. Add it in the program and look at every drawing.
4. On a branch of our own with the file in it: `cargo run -p fantasymapcraft-ui-egui --example list_entry < FILE.fmpack` writes its entry. Put that into `community/packages.toml` in
   the order of the ids, raise `number` by one, and give the file its row in `ATTRIBUTION.md`: makers, licence, how it was made, and the pull request it came with.
5. Sign the list as above. File, entry, row and signature go to main together.

No test reads the files in `community/files/`: that an entry says of its file what it is holds because the command of step 4 wrote it.

**Later, in a workflow on GitHub:**

- The text of FILE goes into a secret, its password into another; the step has them as `FANTASYMAPCRAFT_UPDATE_KEY` and `FANTASYMAPCRAFT_UPDATE_KEY_PASSWORD` and runs
  `packaging/sign.sh dist FOLDER`. The script prints neither and writes neither to a file.
- **A secret cannot be read back**, by nobody: the owner's own copies stay, or a release could not be signed anywhere else.
- Both secrets belong to an *environment* (`release`), not to the repository: with a required reviewer, so that each use waits for the owner's yes, and only for the branch or
  tags that releases come from. A secret of the repository is there for every workflow on every branch, and so for whoever may push.
- The step that signs runs nothing of others: no action that is not pinned to a commit, and no build.
- Who can approve there can sign. The key is then as safe as the account, no safer; that is the price of the convenience.

**The key is lost**: sign the next release with the spare, make a new spare, and put its public half in. Without a spare no program installs a version again: say so on the page, and
its users get the next one by hand.

**The key is stolen**, or may be: at once take it out of `update-keys.txt`, sign a new version with the spare, and say on the page and in the notes that everyone should install it. Until a
program has that version it still trusts the stolen key, so look at the releases for files that are not ours, change the account's password, and remove its tokens. Then make a new
spare.

## What is given out, and what each needs

| System | Package | By hand, by two people | Of the final file |
|---|---|---|---|
| Linux, x86-64 | `.tar.gz` | the walk below | unpack, start |
| Linux, x86-64 | `.deb` | – | install, start from the menu, open a map from the file manager, remove |
| Windows, x86-64 | `.msi` | the walk below | install, start, open a map from the file manager, install the next version over it, remove |
| Windows, x86-64 | `.zip` | – | unpack, start |
| macOS, Apple silicon | `.dmg`, `.zip`; the commands tried by script | the Mac checks below and the walk | install both archives, Open Anyway, start, File/Open; a double-click in Finder opens no map yet |
| A browser | a folder for a web server | the walk below with its changes for a browser, in Chromium, Firefox and Safari | load over https, start |

## Package identity and installation checks

Before building, run `cargo xtask packaging` (also part of `ci` and the local gate). It runs both shell and macOS regression suites offline with temporary synthetic fixtures; no font checkout or earlier packages are needed. Real package builds still require the font checkout. The package scripts refuse an outside version
that differs from Cargo, and compare the staged desktop and CLI programs' complete version output (Wine on Linux for Windows).
Check the trial label in Help, CLI and the browser. Inspect README.txt in every delivered package.
For each Windows package, trials and candidates included, record the new MSI tuple and the last distributed tuple before building;
set FANTASYMAPCRAFT_MSI_VERSION and FANTASYMAPCRAFT_PREVIOUS_MSI_VERSION as [the package rule](../packaging/README.md) describes.
Never give different contents the same tuple. Review both staged programs' PE imports in target/windows-package/imports.txt.

On a real Windows, in this order, with two installers of growing numbers and an account that is no administrator's:

1. Fetch the `.msi` with Edge. Write down what the browser and Windows (SmartScreen, "Windows protected your PC") say and which buttons lead on.
2. Install the lower number. No administrator is asked; the Start menu has the icon; the window opens without a console; `README.txt` reads
   rightly in Notepad; Settings, Apps shows "FantasyMapCraft" with its version.
3. Make a map, save it, leave another unsaved. Double-click the saved one in Explorer.
4. Install the higher number over it, once with the program open: the older goes, one entry stays in Apps, the maps and the settings are there.
5. Start the lower one again, then the same number with other contents: each says that this version or a newer one is installed, and changes nothing.
   Start the installed `.msi` itself again, and cancel one half way: the program still starts.
6. Remove it in Settings, Apps: the program and its Start menu entry are gone, maps, settings and recovery stay.
7. The `.zip`: Extract All, start both programs. Opened from inside the zip it need not work.
8. On a clean Windows 10, the oldest there is (1507, build 10240, is **to be tried**), with no Visual C++ redistributable: both programs start, the
   graphics device is used. On Windows 8.1 or 7, if there is one, the installer says that it needs Windows 10.

For web deployments retain old hashed assets, publish HTML atomically with Cache-Control: no-cache, and try an old cached page
and an already open tab through the upgrade. For a local AppImage trial, try explicit registration/removal alongside a .deb;
ordinary startup must add nothing and deleting an unregistered AppImage must leave the .deb's launcher usable.

## The walk

About fifteen minutes on each system, on the packaged app and not a build of one's own. Write down the system, the package's SHA-256 and
what happened.

1. Start the app. Make a World map with generated land; paint land and sea; add a wood, a river, a road and a name.
2. Undo all of it, and redo it.
3. Save, close the app, open the file from the file manager: it is the same map.
4. Export a PNG, an SVG and a PDF, and open each in another program.
5. Make a City map with a street, houses along it and a wall. Make a Battle map with two rooms and a door, and export it for a virtual
   tabletop.
6. Draw something, and end the app without closing it (the system's task manager). Start it: it offers the map by name, and nothing is lost.
7. Do step 1 again without a mouse, and once with a screen reader on.
8. Run `fantasymapcraft-cli --version`, and try what this version changed.

**In a browser** some steps are others:

- Step 3: the saved map is a download. Close the page, load it again, and open the file with Open a map.
- Step 6: wait a few seconds after drawing, then end the browser. The page hands its edits to the browser without waiting for them to be
  stored, so what was drawn in the last moment may be missing; everything before it must be there.
- Step 7: without a mouse only. A page tells a screen reader nothing yet: say so in the release's notes.
- Step 8: what this version changed; there is no command-line tool.

## The commit

- The merge gate passes at the exact commit, with `--remote` and `--durability` and both test boxes there (`AGENTS.md`, "The merge gate").
- `cargo xtask determinism` on Linux, Windows and macOS, and no difference between their files.
- The measurements the [scorecard](scorecard.md) says are made by hand before a release, and their dates put there.
- `FANTASYMAPCRAFT_MAINTAINER` is set where the packages are built, to the address chosen for it. A trial's `.deb` needs none.
- Every package is built from that commit, once; its SHA-256 goes into the release's record. What was tested is what is given out: nothing
  is built again.

## Mac checks

No membership of Apple's, no secret and no notarisation is needed (D354). A good ad hoc signature is not Gatekeeper's approval, and the tests on
Linux use stand-ins for the Mac's tools: neither is a reason to release. The macOS version, the commit, the packages' sums and the results go
into the release's record.

By script, over ssh or on the Mac, in a clone at the commit (Xcode's command line tools, Rust with `aarch64-apple-darwin`, some GB free):

1. `cargo fetch --locked --target aarch64-apple-darwin`; `CRAFT_FONTS_DIR` names the checkout of craft-fonts.
2. `cargo clippy --locked --offline -p fantasymapcraft --all-targets -- -D warnings`: it has code only a Mac compiles.
3. `FANTASYMAPCRAFT_PROFILE=release-checked packaging/macos/package.sh`, for a trial. It stops when a program asks for another macOS than
   11.0, is not for Apple silicon, says another version, or is not signed.
4. `packaging/macos/try.sh`: the sums, the disk image, the app copied out of both files with its signature, plist, icon and licences, a map of
   each kind made and drawn, and Gatekeeper's word on a copy marked as downloaded, which must be a refusal and not "damaged".

At the Mac, as a person who uses it. Give the files out from another computer (`python3 -m http.server` in the folder) and fetch them with Safari:

5. The `.dmg`: open it. The icon, Applications and README.txt side by side; README.txt can be read. Drag, eject.
6. Open it from Applications and follow [the Mac page](manual/Install-on-a-Mac.md). Write down the message, each button and the order; mend the page.
   Then quit and open it again: no question. The same once with the `.zip`.
7. The window: sharp text and icon (Dock, Finder, Cmd-Tab), light and dark, a map made, painted, saved, exported; the file chooser; the two-finger
   scroll and the pinch; the map types in Finder's list as "FantasyMapCraft map", and a double-click on one does not unpack it.
8. Leaving, each with unsaved edits: the red button, Cmd-Q, Quit in the menu, Quit in the Dock, Cmd-Q twice. The question comes once; Cancel keeps
   the map; Save and Discard end the program, and it is gone from the Dock. Then each with nothing unsaved: it ends without a question.
9. Log out with unsaved edits: the logout stops, the question is there, and after it the program ends; log out again. Restart the Mac with
   edits and choose to go on: at the next start the edits are offered.
10. Kill it (Activity Monitor, Force Quit) after a stroke: at the next start the map is offered.
11. The walk above, VoiceOver, the menu's About.
12. macOS 11 on a Mac that has it, before that is called supported.
