# Apple silicon Mac package script, not yet tried

`packaging/macos/package.sh` builds both programs into FantasyMapCraft.app on an Apple silicon Mac, with the sextant as its icon, the licences
and a README, signs it ad hoc (D354: no certificate of Apple's, no notarisation), checks it and makes a `.dmg` and a `.zip` with their sums. Both
programs must run from macOS 11.0. `packaging/macos/try.sh` tries both files there as far as that goes without a screen. Tests on Linux read
the plist again and run the script with stand-ins for the Mac's tools; neither script has run on a Mac.

Cmd-Q and Quit in the Mac's menu and the Dock go through the editor's own question (`fantasymapcraft`: the pinned winit's close request at a quit).
A map double-clicked in Finder does not reach the editor, which needs winit and eframe, so the app does not say that it opens maps. No roadmap
item moves: the package waits for the Mac. `docs/manual-mac.md` says how a person installs and opens it, `docs/releasing.md` what to try.
