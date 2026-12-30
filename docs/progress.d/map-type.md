# A map file's type is application/vnd.coldstream.fantasymapcraft+zip

The type written in every map file, and told to Linux by the packages, is the one the owner chose, after the app's id; before, it was a
stand-in. Nothing was released with the old one. A map that has it counts as one from development, as version 0's and the earlier
drafts' do: a development build opens it, asks before it is written over, and brings a folder of them up to date with
`fantasymapcraft-cli update --folder`; a release build refuses it. What is in a map does not change, and neither does its hash.

Crates: `format`, `testkit`; `packaging/`, `xtask` (a release-only test). Roadmap: R8 F1.
