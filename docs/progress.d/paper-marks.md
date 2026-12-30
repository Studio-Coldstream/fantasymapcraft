# The paper's marks are drawn in the map, above the paper or over everything (D240)

- `doc`: `MapSettings::paper_marks` (`PaperMarks`: over everything or just above the paper, shown or hidden). It is optional and hashed additively, so existing maps keep their bytes and hash. It is named in docs/map-format.md.
- `derive`: draws the paper's stains, foxing and char as one group of the paper layer, clipped to the sheet. By default it lies just above the sheet; set over everything, it comes after every other layer. Hidden marks, or a hidden paper layer, draw none. They are no longer reported as not drawn.
- Not yet: the command and the editor row that set the place and visibility. The built-in papers still use recipe 1.
- Roadmap: R3.3 HP-03 (soft effects), aged paper step 1 (in the map).
