# ui-egui: Properties shows size and colour as they change, and can be widened (#651, #652)

- **Size (#651).** Properties' Size is one number to drag, step by the arrow keys or type; it shows one object's size
  and, for several, a factor of each one's own. The map shows it as it changes; letting go, Enter or leaving the field
  sends one `object.transform` (one undo step), Escape puts it back. "Apply size" is gone.
- **Colour (#651).** While the picker is open the symbol shows the picked colour on the map. Done, Enter, a click
  elsewhere or another selection sends one `object.restyle`; Escape, Cancel and Undo put the old colour back. "Apply
  colour" is gone. A typed colour shows on the map once it is whole.
- Both are drawn by what draws a symbol before it is placed (`src/app/draft.rs`), over the map's own drawing: a smaller
  size shows inside the old one, and what overlaps the symbol shows right, only once the change is kept. Several
  symbols are outlined at their new size; a label's size shows once it is kept. A save keeps the change first.
- A size or colour not kept yet is dropped, and said, when something else resizes, recolours, locks or deletes its
  object meanwhile.
- **Panel width (#652).** The side panel's edge is dragged, or moved by the arrow keys, Home and End, from its least
  width to half the window, and stays so until the editor closes. At its least width its rows wrap instead of being cut.
- Crates: `ui-egui`. No command changed.
