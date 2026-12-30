# doc: Map::with_new_objects inserts many objects in work near-linear in the map and the batch

- `doc`: `Map::with_new_objects` (and `with_new_objects_counting`, with its work) puts many objects into one user layer at once, exactly as inserting them one by one with `with_new_object` would (ids, order, content, refusals), collecting the map's ids, copying its layers and unsharing each object chunk once for the batch instead of once per object (#194). `with_new_object` is unchanged in behaviour.
- Not yet used by any command: scatter fills insert through `Patch::ObjectInsert`, one `tx.apply` each, so their bulk path needs a batch through `format`/`engine` and the scatter call sites (left for the scatter work, #232).
