# Shore tips on polygon fills and the runs settled from them (R5 CO2a PR a3)

- `brush-model`: `PolygonEntry::tips` and `SettledRun::tips`, an optional `Tips` table (a draw scale and runs of
  first source segment and brush; the first at 0, increasing, adjacent brushes differing, each inside the body, at
  most `MAX_TIP_RUNS` = 4,096). Additive: absent, nothing is written and every stream keeps its bytes. The content
  key appends `b"tips"` and the counted table (draw scale bits, run count, each run's first segment and brush) only
  when there is one.
- `doc`: a tipped fill hashes under tag 2 (untipped stays 1), a settled run with tips under tag 3 (without, 2), the
  counted table after; maps without tips keep their recorded hashes.
- `format`: no byte changes without tips, proved by a painted bundle and journal of settles frozen at 5b3151e1 with
  their semantic hashes, fingerprints and content keys; tips change both fingerprints.
- `region`: the rough edge looks its style up per owner and source segment (`EdgeStyles`, `OwnerStyles`); a change of
  tip cross-fades like a change of owner; settling keeps one run per entry carrying the table (no new ids, no span
  rewriting). A missing tip, or one whose edge is refused, draws its run smooth and is listed (the latter with
  why); the other runs keep their tips.
- `derive`, `engine`: tips resolve through the one brush resolver and a refused or missing tip is reported as a
  stroke's brush is, one whose edge is refused as a region drawn plainer (in exports) and in the look's refused
  brushes (in the editor's looks); the scheduler counts, compares and draws runs. Copy, deep edits, settles,
  undo and the journal carry tips unchanged. No producer, editor or tool sets tips yet.
- Roadmap: R5.2 shore character (CO2) moves on; tips are stored and drawn, not yet made by outline to land (a4) or
  chosen in the editor (a5).
