# Determinism replay forces inverted completion and stops abandoned workers

- `testkit` (P1-D1, #81): three independently eligible sealed strokes fill three scheduler slots on three threads. A controlled executor finishes later jobs before the first and compares publication and map hashes with one worker. The land look hash already covers the stored-fallback and kept-ring flags through the validation cache.
- `testkit` (#82): the watchdog cancels workers when it gives up; workers check cancellation before claiming cases and stop on disconnected sends. Configurable grace permits a short in-process blocked-job test that releases and observes worker exit without another case starting. Running jobs cannot be forcibly interrupted.
- Roadmap: P1-D1 follow-up; no checkbox changes.
