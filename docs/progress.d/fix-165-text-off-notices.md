# Exclude label notices when exporting without text

Issue #165, first part: derive attributes MissingFont, NoFonts and LowContrast to
the core layer; engine export filters every label notice for omitted names layers.
Public Rust Notice variants gain a layer field; no serialized format changes and
English messages stay unchanged. Regression coverage uses the existing no-font
host behavior, with derive checking the missing-face and no-font layers.
R5 TE2 / EX2a corrected; no roadmap checkbox changes. Battle Notes awaits EH1
session fonts; issue #165 remains open.
