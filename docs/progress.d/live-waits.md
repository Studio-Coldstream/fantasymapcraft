# The live coast's tests wait for its run shown whole

- `ui-egui` (tests): the live coast's GPU tests waited a fixed count of frames. They now wait, within a deadline, until its run is shown in every cell it draws in (`Editor::live_settled`) and, where they waited for the view, until the picture is complete.
- With aged paper on new maps (train 1), a cell's split drawing reaches the atlas more slowly, and the Windows box failed these tests. No assertion changed.
