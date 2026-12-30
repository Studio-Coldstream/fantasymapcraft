# ui-egui: a crop starts as the current view, and the Export sheet says what it draws (#629)

ui-egui's Export sheet now says exports draw the map as it is now, also
before it is saved, and leave out a stroke still being drawn. Choosing
Crop for the first time on a map fills the crop fields from the current
view, through the same code as Use the current view, or from the whole
map with no error said when the view is not ready or off the map. Typed
or view-taken fields survive Whole map and back, and another map starts
from its own view.

No roadmap item changed.
