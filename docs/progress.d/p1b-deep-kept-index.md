# A deep edit replays in the cell index kept for its object and hands it back (D146, PR 4 of 4)

- `engine`: the scheduler and the commit hand a deep edit of an entry the cell index they keep for its object, as they hand a stroke its index. The replay carries the index to its start instead of building one, and hands it back carried to the stack it gives; the scheduler keeps it again only when that result is staged. A refused, cancelled or restaged edit, or one whose result is dropped, drops the index.
- `engine`: such an edit is reserved with the index's own bytes in place of the estimate for one built, held from the start to the end; admission reserves that less the index, which the scheduler holds already and spares from its eviction. `stroke.*` results report `whole` and `indexed`.
- `region`: `KeyedOps::cells` takes a host's index of the stack's outline; `Edited::cells` gives it back, describing the outline published. Without one the replay builds and drops its own, as before.
- Roadmap: R3.9 stays `[~]`.
