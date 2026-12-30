# Engine: a demanded look keeps the kept cell index unless dropping it makes the look's room (#472)

`engine`: at 250k vertices a demanded look as large as the whole derived room dropped the kept cell index though that could not make it fit, and every later commit then ran without an index (seal to commit p50 424 ms, max 567 ms). The index now gives way only when that makes the look's room; at 250k seal to commit is p50 26 to 27 ms, max 79 to 139 ms, as at 60k (p50 22 ms), with 2k, 15k and 60k unchanged.

P2: #472's commit time at 250k. The rough edge at 250k is still the plain one while the look does not fit (P1b's F7).
