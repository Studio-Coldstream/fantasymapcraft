# A long derived name is cut between characters as people see them

#442, items 1 and 2. A label's or fill's derived name (`tools::object::resolved_name`) is now cut at grapheme boundaries (`unicode-segmentation`, already in the workspace for `text`). Emoji sequences and flags stay whole, as letters with their marks already did. A word that ends exactly at the limit keeps its last letter: it used to be dropped when that letter had a mark. Crates: `tools`. Test: `tools/it::label::described_label_names_follow_text_until_renamed`.
