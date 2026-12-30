# derive: card corrections and the tests the audit asked for (#555)

- Crate: `fantasymapcraft-derive`. Its card now matches the code: only `render` implements
  `Backend` (`gpu` composites tiles), the junction patch is fills ∩ casings unioned with the
  #234 strip, realm parts that share a whole edge are drawn without that border and the
  omission is not reported, and with no land region rivers draw whole and unclipped. Older
  Status history moved to `crates/derive/STATUS.md` to stay under the card's byte cap.
- Tests added in `crates/derive/tests/it/`: a smooth route drawn as `curved_route` draws it
  and a junction arm on a smooth route (D179), a coast treatment left out within its reach of
  the limits under `only_given` (closer still, working it out fails first: #619), a mouth at about 3° reported slantwise with a bounded cut, each hostile
  fixture on its own, a touching realm, dry ink following the paper seed while flat groups
  stay equal, and a river with no land drawn whole. The instances pattern-grey tests already
  covered that item, so none was added for it.
- No roadmap item changed.
