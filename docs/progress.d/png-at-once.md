# Large pictures export faster

The 8,192 × 8,192 picture of the large test map takes 6.9 s instead of 10.8 s on a desktop computer (R8 B1). The file is the same, byte for
byte.

- Counting which edges of two shapes may meet, done before every shape operation, takes less than half the time (`geom::overlap_pairs`). It was two
  fifths of what preparing that picture took, and painting land asks it too.
- A PNG export draws up to eight parts of the picture at once, fewer where the memory it may use is short; the tabletop file's picture is
  drawn so too. A rolled sheet's and a 3D model's picture are drawn band by band as before. The export of the large map holds about 100 MiB
  more at its peak (945 MiB, of the 2 GiB allowed).

Crates: base, engine, geom, render. Roadmap: none.
