# Crop to the map

- `tools`: `map.crop` takes away what lies wholly outside the map and trims land, lakes, realms and ground colours that run on far beyond its edge, at a margin outside it. The page is drawn
  before and after; what would be drawn otherwise is left whole, and what stays is told by kind. A battle map's rooms outside go too.
- `ui-egui`: Edit, Crop to the map asks first, with how much goes; the first time something is put wholly outside, the status line says that it is kept but not exported.
- `derive`: `Brushes::whole`, the brushes an export draws with.
