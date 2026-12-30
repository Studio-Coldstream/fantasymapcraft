#!/bin/sh
# The linker package.sh gives to cargo: zig's, which links for an older glibc than this computer's.
exec zig cc -target "$FANTASYMAPCRAFT_ZIG_TARGET" "$@"
