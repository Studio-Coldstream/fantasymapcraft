# A language setting, and a test that every text of the editor can be translated

`general.language` is a setting: the system's language where there is a translation for it, or English. There is no translation yet, so
the editor speaks English either way, and View offers the choice only in development builds, which add a test language that marks each
text.

A test goes through the editor in that test language: the start screen, the menus, every tool, the sheets, a selected symbol, a refusal
and the question before closing, in all three modes. Of about 8,800 texts one could not be translated: the title "Untitled". It can be
now, where it is shown; the map's file keeps the English word.

Crates: `engine`, `ui-egui`. Roadmap: R8 T1.
