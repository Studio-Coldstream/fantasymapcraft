# Lines drawn in their own colours, names sized on the map, plainer refusals (D272)

What an agent new to the app stumbled over when it redrew a map. `route.draw` and `river.draw` take `colours`. `label.add` takes a
`size` in map units and says how large a name came out. `object.restyle` over objects that differ recolours those that have the role
and names the others. A stroke's samples need no scale. A map's own `shade` may be see-through, as a look's may. The commands say that
bridges and fords come by themselves, what a solid line is and where a symbol's point lies. Crates: `tools`, `derive`, `pack`.
