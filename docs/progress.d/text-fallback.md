# text: after a letter from a fallback face, the next letters go back to the first face (#859)

- `text`: a grapheme takes the first face of the style's chain that has it, whatever face the letter
  before it was in; spaces and punctuation between two fallback letters stay in their face. Before,
  a run stayed in a fallback face while that face had the letters, so "Hold Kaλon Fen" was in the
  fallback face from "λ" to the end. Labels with mixed faces are drawn differently from before.
- Roadmap: no item flips (a fix to R5 TE1's fallback).
