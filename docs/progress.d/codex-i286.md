# Bound lattice-crossing near misses

Geom counts lattice crossings near a third segment when any segment of the triple carries a rounded mark, closing #286’s memory-bound gap. Filtering precedes window reads; dense sliver stacks saturate from 24. The crossing-distance width is documented and pinned by targeted regressions, including a rounded mark on the third segment alone.

Testkit’s memory guards require finite bounds, use counted sliver stacks, and check that the larger stacks need the near-miss term. Tight-budget refusal requires finite needed bytes.

Supports R3.9 (P1b memory budgets); no roadmap checkbox changes.
