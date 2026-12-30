# A rolled map can lie whole between its rolls, and a new one does

D330. `doc`, `format`: rolled paper has an optional `whole_map`; maps rolled before are as they were. `paper`, `derive`: with it the sheet goes on
past the page at its rolled edges and that paper is what is rolled, so nothing of the map is hidden. `render`, `engine`: exports of the map show
the rolls beyond it, a picture as wide as asked with them in it, and the 3D model has them too. `ui-egui`: the canvas shows them beside the page,
and the Paper sheet has the tick "The map runs into the rolls". `tools`: `paper.roll` takes `whole_map`.
