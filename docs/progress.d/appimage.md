# The AppImage carries the licences of what starts it

An AppImage made by `packaging/linux/package.sh --formats appimage` has the notice and the licence texts of its
runtime and of the seven projects in it, libfuse (LGPL-2.1) among them, and the script makes the runtime's source as a file to be given
out beside it. It stops when a text is missing or changed, or the runtime or a source is another file. The runtime is an exception by
name, for that one file: the licence list and `deny.toml` are as they were.

It is still made only to try here: a release build refuses it until the suite's licence standard allows that runtime.

No crate changed. Roadmap: R8 P1, Linux. Nothing is published.
