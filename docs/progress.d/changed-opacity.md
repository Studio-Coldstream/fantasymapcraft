# A symbol being changed is drawn at its layer's opacity

#676, second half, in part. While a symbol's size or colour is being changed, the canvas draws it over the map at the opacity of its layer and the groups it is in, times the dimming's when its layer is not the active one (R5 V3h), instead of at full strength. Over another object of the same translucent layer, it is a little darker than once let go, because the map composes a layer whole. Still to do: the symbols stacked above it draw under it until it is let go. Crates: `ui-egui`.
