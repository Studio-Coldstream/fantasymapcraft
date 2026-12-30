# Translating FantasyMapCraft

Translations begin after the first release, as the English texts still change until then. Use our
English and glossary, not another product's wording. Ask when a meaning is unclear.

## Add or mend a language

Run `cargo xtask i18n --catalog sv`, substituting es, de, fr, uk, zh-hans, sv or fi.
Edit its UTF-8 `i18n/<locale>.json`: sorted keys, two spaces, one text per line;
associate `i18n/catalog.schema.json` in your editor. Keep English keys unchanged.
`language` is the native language name; `texts` holds translations, `in_context`
distinguishes meanings, and `counted` maps `one|other` to an array of plural forms.
An empty string means English fallback. Leave an entire plural row empty until
all its forms are ready. `obsolete` retains removed rows; refresh never loses them.

Keep placeholders exactly, though their order may change. Counted forms all keep
`{n}`, including when the English singular spells its count out. Keep a final `…`;
JSON uses `\n` for a newline and `\"` for a quotation mark. Do not put `|` in plural forms.
Run `cargo xtask i18n` to check placeholders, catalogs and narrow-caption budgets.
Shared meaning notes and budgets live in `i18n/notes.json`; generated source locations
are in target/i18n/notes.json. Add a real note when another translator would need it.
The command also writes target/i18n/translation-review.md: English texts with a count or a name in them
that may be hard to translate. `i18n/reviewed.json` names those that are right as they are, and why.

A catalog does not list every text yet: the command finds a text where it is looked up or in a table, and misses
one that gets there through a variable, some entries of menus among them, and the names in packs. They stay English.

Desktop and browser builds embed the catalogs. View, Language and System language
use only catalogs with actual translations; missing rows/files show English.
To register another locale, update i18n/catalog.rs, engine Language, the editor's
language lists and font coverage; keep the dependency pin and file formats unchanged.

## Tone and grammar

Plain, warm and direct: familiar verbs, short sentences, and errors that say what
the person can do. These address forms are proposals for native reviewers:

| Locale | Native name | Plural array order | Address |
|---|---|---|---|
| es | Español | one, other | tú; avoid regional idioms |
| de | Deutsch | one, other | du; short impersonal instructions |
| fr | Français | one, other | vous; neutral infinitives on controls |
| uk | Українська | one, few, many | polite ви; neutral instructions |
| zh-hans | 简体中文 | other | omit pronouns; polite neutral instructions |
| sv | Svenska | one, other | du |
| fi | Suomi | one, other | sinä, usually implicit |

Keep natural sentences. Quoted names may stay in them: add the noun your language
needs before the quoted name; never inflect or change what the person typed.
A colon introducing a list or value is also fine. Report a sentence whose grammar
depends on an unknown name's gender or possessive. Variable counts need plural rows,
even when English forms are identical; a fixed limit needs no plural alternatives.
Use `tool/Name` for the action that writes lettering, `date-month` for months in dates.

## Glossary

Meanings, not prescribed translations; distinguish a map's look from the UI theme.

| Word | Meaning here |
|---|---|
| land | dry ground, as opposed to sea |
| sea | open water around land |
| coast | boundary between land and sea |
| shore | the land beside water; also the edge's drawing |
| realm | a political area or territory |
| region | an area of a world, rather than a city or battle grid |
| world | mode for geographical maps |
| city | mode for streets and buildings |
| battle | mode for rooms and tactical maps |
| map | the document being drawn |
| look | coordinated map colours, symbols and lettering |
| theme | appearance of the application's controls |
| paper | bottom surface and its edge, wear and tint |
| stamp | place one symbol; also the placement tool |
| symbol | a reusable drawing placed on the map |
| slot | semantic kind of symbol, resolved by a look |
| fill | cover an area with a colour or repeated symbols |
| scatter | seeded distribution of symbols |
| spray | place many symbols while moving a brush |
| brush | tool with a width that paints along a movement |
| stroke | one continuous gesture with a brush |
| pen | the pointing or drawing instrument |
| eraser | brush that removes the painted material |
| snap | align or join to a nearby eligible point or grid |
| grid | regular reference lines or cells |
| layer | a named group of map content with stacking order |
| main layer | built-in structural layer for a kind of content |
| group | objects collected to act together |
| object | one selectable map item |
| selection | the objects currently chosen |
| properties | editable attributes of the selection or tool |
| opacity | how much underlying content shows through |
| lock | prevent editing an object or layer |
| hide | stop displaying an object or layer |
| name | user-written lettering identifying a map feature |
| label | a piece of lettering on the map |
| note | explanatory text on the map |
| lettering | visual style of map text |
| font | a particular typeface and style used for letters |
| halo | light or dark outline behind lettering |
| river | flowing water represented by a shaped line |
| route | a road, path or trail represented by a line |
| junction | the shared meeting of connected routes |
| point | editable position defining a shape or line |
| outline | the boundary of a shape |
| contour | a line following an edge or level |
| room | an enclosed battle-map area |
| wall | boundary of a room or town |
| opening | door, window or passage through a wall |
| prop | a placed battle-map furnishing or item |
| street | a city route along which buildings can be placed |
| lot | a parcel allocated to a city building |
| block | land enclosed by city streets |
| quarter | a district filled with city buildings |
| tower | structure attached to a defensive wall |
| gate | entrance through a defensive wall |
| package | collection of map art, looks or presets |
| preset | named starting values for settings |
| seed | value determining reproducible generated results |
| history | list of edits that can be undone or redone |
| recovery | bringing back work kept after an interrupted session |
| export | write a picture or other delivery format from the map |
| crop | choose the part of the map to export |
| scale | relation of map distances to real-world distances |
| settle | fold earlier paint strokes into a simpler stored result |

## Keep unchanged

FantasyMapCraft, user-written names, command/JSON/setting keys, locale codes,
file extensions, font identities, hashes, keyboard codes and stored seeds are literal.
Files, commands and the program's protocols keep their number syntax. In messages counts are grouped as the
language groups them, and a measure is written without groups, so that it can be typed as it was read: a number
field of the window takes `1.5` and `1,5` alike, and a few take only the point.
Which letters the fonts have, and what is planned for Chinese: [translation-fonts.md](translation-fonts.md).
