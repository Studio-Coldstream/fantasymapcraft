# Pictures of large maps export in a third of the time

Each strip of a PNG now looks only at the outlines that reach its rows, both when its memory is estimated and when it is
drawn, instead of the whole map's. Strips are cut less thin, since the estimate no longer counts outlines elsewhere. The
R5 budget map (245,000 coast points, 8,192 pixels wide) exports in 24 s instead of 64, byte for byte the same file; the
recorded target is 15 s (R5 plan §5, BU1).

Crates: `render`.
