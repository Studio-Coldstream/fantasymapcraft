//! Expected identities for the optional host faces; checked against engine styles in tests.
pub const LABEL_FONT_HASHES: &[(&str, &str, &str)] = &[
    ("Source Serif 4", "Regular", "e5a4ee6a3d87bb9024796be390c6771e2a0eb1883dae25effaf57ca01668e24b"),
    ("Noto Sans Hebrew", "Regular", "671951828bd5c95db818e5bb12dcea2d0c0dda00311888522be061ee6835125e"),
    ("Noto Sans Arabic", "Regular", "63111b5b2e074dd48cc67692e0a2726d86ee94c1c37fe8598257b7b4e87e869e"),
    ("Noto Sans Devanagari", "Regular", "573e525d9f4923d34645fe752475419f45f8dec5a8e43f3e83c5c5f43d1f2ff9"),
];

/// The faces kept in this repository, each a Latin-only cut of an OFL-1.1 face made by packtool's
/// `font` command (D257, D264), compiled in beside the craft-fonts faces whenever they are, since
/// the looks that name them name those as their fallback: (family, style, SHA-256, file from this
/// crate's folder). The one place in code a kept face's name is written: packtool's cuts read their
/// names from here, and a rename is a change to an entry and a new cut.
pub const KEPT_FACES: &[(&str, &str, &str, &str)] = &[
    // The Pencil looks' lettering face (D257): LXGW WenKai Lite v1.530, renamed (its names are reserved).
    ("Lex Gwyndor", "Regular", "618509bb0a1fae654466c7a0b87c0394f7fbcb5fde7e5f1cd321c2cdaa87b2f3", "fonts/lex-gwyndor/LexGwyndor-Regular.ttf"),
    // Stone and Timber's room numbers (D264): Barlow Condensed Bold v1.422, its name kept (none reserved).
    ("Barlow Condensed", "Bold", "68117116e199e3eb960415ff2ed28188cb043b8a0b137c15a454f10408cba94c", "fonts/barlow-condensed/BarlowCondensed-Bold.ttf"),
    // Stone and Timber's notes (D264): Fira Sans Regular v4.301, renamed Lex Tirador Sans by the owner (D268), since it reserves "Fira".
    ("Lex Tirador Sans", "Regular", "4c86ab8346c0ca875b59aa0c66f75151d8427ce1cf52470bfeecaadb05c4bc60", "fonts/battle-notes/Regular.ttf"),
];
