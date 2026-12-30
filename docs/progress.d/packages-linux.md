# Packages for Linux

`packaging/linux/package.sh` builds a `.deb` and a `.tar.gz` with the app, the command-line tool, the icon, the `.fmap` file type and the
licences; a double click on a map opens it. They run from glibc 2.35 on. An AppImage can be made only to try: its runtime holds an
LGPL library, so shipping it is the owner's decision. `FANTASYMAPCRAFT_PROFILE=release-checked` makes a package to try, which can save maps
while the format is a draft.

Tried: the `.deb` in a clean Ubuntu 22.04, the AppImage on this computer; both opened a map in the window. Nothing is published.

`fantasymapcraft-cli --version` answers.

Crates: `ui-egui` (the `app-icons` example, `icons::logo`), `fantasymapcraft`, `fantasymapcraft-cli`. Roadmap: R8 P1, Linux.
