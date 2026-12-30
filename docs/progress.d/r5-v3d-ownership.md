# One window owns a map: Open attaches before it closes, Save as holds its destination, and Retry decides an edit in doubt (R5 V3d)

- `ui-egui`: Open reads the map and attaches it, taking its recovery folder's lock, before it closes the open map;
  once it holds the lock it reads the file again and adopts it only if it is the same bytes (otherwise the read is
  let go unused, its folder cleared and nothing written, and the open starts once more, refused if the file changed
  again); opening the open map does nothing and says so, and a refused attach (another window has the map, or its folder holds
  a map a lost session left) refuses the open, writing nothing. When the open map's close fails after the attach, the
  map read is closed with no target: its folder is kept and offered at the next start, its lock let go, and the editor
  says so. Save as checks its destination: a new name is claimed with `create_new`, another map's file has that map's
  lock taken (refused while another window holds it) and its id read again once held, and the claim is held until the
  write is published. The map's own file is told by its identity, not its spelling (#360). The title's journal-failure
  row offers Retry (`Session::resolve`, each settlement through the editor's normal handling) and Save elsewhere…,
  which says when it wrote the map as it was before an edit in doubt and leaves editing paused. The recovery prompt
  leaves out maps open in another window.
- `platform`: `UserAuthority::identify`, a file's identity (device and inode, volume serial number and file index).
- `base`: `Authority::identify` and `FileId` (refused by default).
- Roadmap: R5.1 (continuous saving) moves on: R2 and R3 of the V3 brief are retired.
