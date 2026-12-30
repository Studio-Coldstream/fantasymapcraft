# Preview tokens: `brush.preview` and `brush.stroke`'s `preview_token`, checked at admission and at `Committing` (R3.9, P1b-T2)

- `engine`: `brush.preview` (a query, same parameters as `brush.stroke`) stages the stroke on the newest view as the
  next transaction would, with the ids and seed it would take, and admits nothing. It returns what the stroke would
  (`stroke`, `ids`, the resolved `seed`, `base_view`, `changes`, `bounds`, …) and a `preview_token`. It has no image
  of the stroke yet and says so with each result.
- `engine`: the token is an opaque handle (the session's tag and a handle, both derived under its nonce) into the
  session's table of its last 64 previews (`tools::brush::MAX_PREVIEWS`), which keeps what each binds: the first id,
  the resolved seed, a hash of what the stroke reads under the session's nonce (the target's content, lock and layer
  or the core layer's structure, the map's meta, the brush's recipe and pack, the look, the Hand's and evaluator's
  versions) and the request. Nothing the caller holds can be altered to change what commits. `brush.stroke` with it
  is admitted with its seed; it is refused with `base_changed` at admission, on a rebase that computes it again, or on
  entering `Committing` when anything bound changed, and commits unchanged when only what it does not read changed.
  A token sent with another request is refused as a bad parameter, and an altered, dropped or other session's token
  with `unknown_preview`; until now any token was refused. A preview, failing or not, leaves the session's
  bookkeeping (ids, generations, journal, memory) as it was.
- `mcp`, the CLI: `brush-preview` comes from the registry like every command. A token is kept by its session, so one
  from another CLI run is refused with `unknown_preview`.
- Tests for the P1b plan's §4 row 10 are in `engine/it::txn`.
- Roadmap: R3.9 P1b-T2; R3.9 stays `[~]`.
