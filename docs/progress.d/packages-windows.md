# Packages for Windows, built on Linux

`packaging/windows/package.sh` makes an installer (`.msi`) and a portable `.zip`. The installer is for the person who runs it and asks
for no administrator; it makes a Start menu entry and offers the app for `.fmap` files. The programs show our icon and their version.

`cargo xtask windows` runs cargo for Windows from Linux, as the merge gate does for its tests.

Tried: the zip on the Windows test box (both programs start, a map is made and exported); the installer under Wine, where the installed
app opened a map. Not tried: the installer and a double click on a real Windows desktop. Nothing is signed or published.

Crates: `ui-egui` (the `app-icons` example). Roadmap: R8 P1, Windows.
