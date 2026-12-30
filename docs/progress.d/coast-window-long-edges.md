# Straight diagonal strokes no longer make a large coast slow

- A stroke whose side runs along an exact diagonal leaves one long edge in the coast. The part worked out again around it was then too
  small, and the whole coast was worked out instead, sometimes twice (`region`: `treat_in`, `treat_again`). It is now made as large as that edge needs.
- On a map of 64,500 coast vertices such a stroke is drawn 3.0 s after it ends, where it took 5.4 s and at worst 9.1 s.

Crates: region. Roadmap: none.
