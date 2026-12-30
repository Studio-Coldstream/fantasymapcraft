# Marks: an entry deleted from a mark group, composed again inside its body (R3.9, P1b-O7)

- `marks` (`compose`): `composition_in` composes a mark group as `compose_in` does and keeps every ink entry's
  erased shapes in a `Composition`; `delete_entry` deletes one entry, a mark or an eraser, under later ones too (D66:
  marks erase and delete only; no restyle, reorder or cut), and gives what composing the stack rebuilt without it
  gives. A deleted eraser computes again only the ink below it that its body's bounds reach; a deleted mark only its
  own run; the other runs' paths are kept, renumbered, and two `Unite` runs the deleted entry stood between are
  joined, as the rebuilt stack joins them. An eraser is now left out of the boolean of ink whose bounds (its silhouette's and
  levels') its bounds miss, so it changes no such ink, not even by rounding; crafted cases differ from before by
  slivers under half a quantum, nothing stored depends on composition, and the golden hashes are unchanged.
- Tests: E7 (`an_eraser_between_two_marks_takes_only_the_first_and_deleting_it_restores_it`), deletion of every entry
  of seeded stacks against the rebuilt stack (`deleting_any_entry_equals_composing_the_stack_rebuilt_without_it`) and
  locality (`deleting_an_eraser_composes_again_only_the_ink_its_body_reaches`), all in `marks/it::dry`.
- Not called yet: `derive` composes a group afresh, and the engine's `stroke.delete` comes with P1b-T3.
- Roadmap R3.9 stays `[~]`.
