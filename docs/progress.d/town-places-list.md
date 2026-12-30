# A town's places are numbered with a key that lists them, and a name can point to its place

R6 C8 (N-C-11, N-C-12), part two, on part one's bridges and piers. R6 stays `[~]`; no roadmap item flips.

- `doc`: `PlaceKey` (a fourth decoration, hashed under decoration tag 4: where, style, heading, an order of the user's) and `Label::leader` (payload tag 13, only when set), both in the id walk; `finish::numbered`: a town's places, the user's order first, then reading order. Maps without either keep their bytes and hash.
- `derive`: the key drawn: a number in a disc on each place, a panel at its corner listing them, sized by the text laid out; a label's pointer line to its place when it stands away from it.
- `tools`: `finish.place_key` (City), `label.add` and `label.edit` take `leader`; hunt cases, `docs/tools.md`.
- `ui-egui`: the Finish sheet adds, retitles, reorders and removes the key and lists the places; a name's Properties have a "Pointer line" checkbox; all by keyboard.
- Review of #866: a map draws one key, on a town only, and says when it cannot show every place (more than 999 numbered, or more than its 96 listed: "and N more"); the key is reached, dragged and moved like any object and not duplicated; a heading refuses invisible and bidirectional characters, as names do; numbers go by fixed rows of 128 map units; pointer lines to hidden places are not drawn, and one that cannot be worked out is said instead of failing the list; the editor works the places out once per change of the map.
