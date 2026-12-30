# A new Battle map starts on rock or outdoors, on grass

D338, the last piece of the outdoors. Start asks a Battle map what it starts from, **Rock** as before or **Outdoors**, each with a small picture, and Properties on
the Ground tab changes it later (`ui-egui`). `map.new` takes it as `ground`, `map.set_ground` takes `grass` on a Battle map, and `map.describe` tells it (`engine`,
`tools`). It is the setting `ground` that maps have had all along, so the file format does not change; `derive` draws it as grass that is painted. A clearing with a
stream, a hut with its door and a wood takes 12 clicks and 6 drags from Start.
