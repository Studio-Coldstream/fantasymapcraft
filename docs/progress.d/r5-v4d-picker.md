# R5 V4d: the right-click brush picker

A right-click on the canvas opens the brush picker at the pointer (decision D19), and Shift F10 or the context-menu key
opens it at the keyboard cursor. It shows the active layer's brushes, the Land and Sea brushes on the land layer, as
buttons with their icons and names, the one in hand selected, and the brush size as a number of map units to type.
Choosing a brush takes it and gives the canvas the keyboard; Escape closes the picker and gives the keyboard back to
what had it. The right button no longer pans: the canvas pans by a middle drag or a drag with Space held, and a tap of
Space is still the tools' key. Saving the brush in hand, recent brushes and the way to the Library come with V5.

Advances R5.1 and R5.2 (V4d, the last of V4a–V4d) in `ui-egui`. No roadmap checkbox changes. The GPU canvas's at-rest
test now compares with `render` tile by tile (#326).
