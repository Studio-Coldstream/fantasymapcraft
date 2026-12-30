# A dragged name is never left behind at its old place (#782)

- `derive`: `labels_list` draws chosen names on a list of their own, as the map's list draws them (halos under letters, their layers' name scales), with the rectangle they cover.
- `ui-egui`: a Select move of names (with placed symbols, up to 7 in all) draws each name where the move carries it, with the tiles leaving it out. Once let go, the name is drawn there until tiles that have it are shown.
- Before, the name's letters were outlined at the new place at once, while the tiles drew it at the old place for a second or two: two names on screen (UT6, D243).
