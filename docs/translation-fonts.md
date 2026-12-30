# Letters for the translations

Which letters the program's fonts have, and what is planned for Chinese. No font is added before a translation needs it.

## What the fonts have

Measured with `fc-query` on the files (craft-fonts 26a7923 and this repository's own), for the whole Ukrainian alphabet and, for Chinese,
the sample 中文地图森林, which is no proof of every character. All of them have ß.

| Font | Bytes | Ukrainian | Chinese sample | Used for |
|---|---:|---|---|---|
| Ubuntu Light | 361,676 | yes | no | the window (egui's default) |
| Source Serif 4 Regular | 261,868 | yes | no | names on maps, and letters a look's own font lacks |
| Lex Gwyndor Regular | 258,168 | no | no | Pencil's names |
| Barlow Condensed Bold | 136,936 | no | no | room numbers |
| Lex Tirador Sans Regular | 227,728 | no | no | battle notes |
| Noto Sans CJK SC Regular | 16,437,364 | no | yes | nothing |
| LXGW WenKai Lite Regular | 13,949,472 | yes | yes | nothing yet |

Ukrainian needs no new font: `ui-egui/it::language::every_look_draws_ukrainian_and_expanding_capitals_without_losing_letters` draws it in
every look and text style of the packages that come with the program, `ui-egui/lib::theme::tests::window_fonts_keep_ukrainian_names_drawable`
in the window. A package from somebody else is as good as the fonts it names.

## Chinese

With the Chinese translation **LXGW WenKai Lite Regular** (OFL-1.1, SHA-256
f799a538a3355877e597a0ae04050e897932c9ae7689eb9227c2953c5dd549ea, 13.3 MiB) is built in whole, once, for the window and for maps. A cut to
the letters of the translation would not do: people type names. What it adds to the packages is not measured. A map must look the same on
every computer, so the system's fonts are never used in its place.

Until then a Chinese name is kept as it was typed, drawn as boxes, and a notice names the letters that are missing and suggests another
style: `ui-egui/it::labels::a_chinese_name_is_kept_and_its_missing_letters_are_reported`.

## Capitals, line breaks and typing

A look that writes names in capitals changes what is drawn, not the name (`crates/derive/src/build/labels.rs`), by Unicode's rules for every
language alike: ß becomes SS, i becomes I. Turkish would need rules of its own.

A name on a map breaks where the person breaks it (`crates/text/src/layout.rs`); the window breaks lines as egui does, and Chinese
punctuation there is not looked at. Typing Chinese with an input method goes through egui and has not been tried.
