# ui-egui: off-screen keyboard painting and placement are refused and announced (#332)

ui-egui preserves free panning, but refuses keyboard painting and placement outside the visible canvas through a translated status and live-region notice. A keyboard stroke moved out of view is lifted without an unseen final sample, keeping visible ink. Select taps and polygon points or close are also refused off screen; finishing existing steps stays available. This closes the V4d unseen Space-painting defect; no roadmap checkbox changes.
