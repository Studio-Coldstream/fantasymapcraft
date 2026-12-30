# The repository is at Studio-Coldstream/fantasymapcraft, and the test maps are out

`repository` in the root `Cargo.toml` names the new place (D371); the program's links, the packages' and the updates' follow it. The names of the two maps
that were made for tests are gone from tests, cards and notes, and their step from `docs/releasing.md`: it is passed (D369).

The desktop app knows the two keys that updates and the list of packages are signed with (D372, `src/update-keys.txt`): the owner's and a spare. From the release after
that version on, a copy on Linux installs what they sign; the card, the scorecard, `docs/releasing.md` and the manual say so. The list of packages, empty so far, is signed.

Tests: `engine/memory::a_ref_id_from_a_large_buffer_keeps_only_what_it_is_charged` measures a few times and takes the middle one; the harness' own thread was counted now and then.

The window's last review: a new map's first message names what to begin with and is short enough for large text; Water says how a lake is made, step by step; the
Select tool's hint is in plain words.

A trial, whose map files are drafts, does not install a release by itself and says why: a release does not read them. It ends by itself with the final format.
