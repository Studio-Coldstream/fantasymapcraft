# Release native locks even when a child retains the descriptor

Fix #375 in `platform`, with the child-start contract clarified in `testkit`.
This repairs P0b's native advisory-lock lifetime; no roadmap checkbox changes.

`NativeLock::drop` explicitly unlocks before closing so a child retaining a
forked descriptor cannot prolong the lock, including children started by native
libraries outside testkit's child-start guard; closing remains the fallback if
unlocking fails.

A Unix regression retains a cloned descriptor: a separate opener is blocked
while the guard lives, then can lock after it drops with the duplicate still open.
The existing children test also covers immediate reacquisition beside child
starts; testkit's child-start guard remains defence in depth.
