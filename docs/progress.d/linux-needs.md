# The Linux package asks for what the app cannot start without

- The `.deb` only recommended the libraries of X11 and Wayland. Installed without what is recommended, the app ended as it started, with nothing
  said on the screen. They are required now; graphics drivers and the file dialogs' service stay recommended.
- The words after a recovery no longer speak of a checkpoint, nor say "1 edits".
- Tried in a clean Debian 13 and Ubuntu 22.04: install, make maps of each kind, export, paint, kill, recover, install over it, remove. The `.tar.gz` unpacked in a clean
  Debian 13 starts under Wayland.

Crates: ui-egui (words). Packaging: Linux. Roadmap: R8 (P1).
