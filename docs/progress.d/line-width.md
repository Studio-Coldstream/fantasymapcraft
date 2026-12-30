# How wide roads and rivers are

The Road and River tools' bars have a Width, in percent of what is usual on the map, and Properties has a slider for the
road or river selected. A river can be one width all along (`taper` below 0). For agents: `route.draw` and `route.edit`
take a `width`, and `river.draw` takes only the settings to change. Hand-drawn maps are full of thin roads and
even rivers (D272). `lines`, `doc` (a wider range, the format otherwise as it was), `tools`, `ui-egui`.
