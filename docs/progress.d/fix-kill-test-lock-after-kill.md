# Process kill tests: no child starts while the parent holds a recovered folder's lock (#191)

`testkit`: `kill::process::no_child_starts` keeps `kill_child` and `run_test_alone` from starting a child while it is
held. `engine`'s two process kill tests (`kill_test_real_process`, `kill_test_real_process_with_strokes`) hold it while
their recovered session holds the folder's lock. They run side by side in one test binary, and on Unix a child that one
started while the other held its lock got a copy of that lock's open file, so the `flock` stayed held after the session
was dropped, until the child's exec; under load that outlasted the start of the next round, whose child or recovery was
refused as "another window or process is editing this map". The product lock (`platform`'s `flock`) is unchanged: a
dead holder's lock is released when it exits. New test: `testkit/it::children::a_lock_released_while_another_thread_starts_children_can_be_taken_again`.
No roadmap items moved.
