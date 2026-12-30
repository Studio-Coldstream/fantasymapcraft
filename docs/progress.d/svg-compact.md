# SVG exports are a third of the size

SVG files write each point as a short whole-number step from the one before, instead of two long decimals. The drawing is
the same, pixel for pixel in another viewer, and the document is still in map units. The reference World map's SVG goes
from 6.5 MB to 1.9 MB; the R5 budget is 50 MB for a map of 250,000 coast points (R5 plan §5, BU1).

Crates: `render`.
