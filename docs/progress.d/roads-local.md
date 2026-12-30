# A tile builds only the roads near it

- Every canvas tile, click index and `object.at` built every road on the map, about 11 ms each, before dropping those away from it. They are now ruled out from their stored steps first, and so are road junctions.
- On the measuring map (50 roads, 2,000 coast points): a tile's list 580 ms to 25 ms, the click index after an edit 560 ms to 125 ms.
- Crate: `derive`. Issue #337; still open there: a tile holding coast works out its land's whole water line.
