# The program is ready to be translated

`ui-egui`, `platform`, `engine`, `xtask`, packaging. Nothing is translated yet, and English stays what is shown where a translation is missing.

- Translations are JSON files anybody can edit, `i18n/<locale>.json`; `cargo xtask i18n --catalog <locale>` writes one or brings it up to
  date. The desktop app, the browser app, the Linux menu entry and the Windows installer take their words from them, and View, Language
  offers a language once it has translations.
- Counted texts follow the plural rules of each language; numbers in messages are written as the language writes them, counts grouped in
  English too. Names stand in quotation marks in more sentences, so that a translator can set a noun before them.
- Longer words and larger text have room: rows of tools stand apart, a sheet's title takes a second line instead of running under Close,
  and a menu higher than the window scrolls. At 200 % the View menu's last entries were out of reach in English too.
- What a translator needs to know: [translating.md](../translating.md); which letters the fonts have:
  [translation-fonts.md](../translation-fonts.md).
