# fantasymapcraft

Agent card (a stub). `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The desktop app: the editor (`ui-egui`) in an eframe window, with the system's file dialogs (rfd) under the user's
authority, the app-private recovery folders and maps folder, and the close barrier. Newer versions of the program are looked for and installed here too, and packages to download are fetched. Everything else is in `ui-egui`.

## Layer and dependencies

App. Depends on: base, engine, mcp, pack, platform, tools, ui-egui. Used by: none.

## Public API

None: a binary. `cargo run -p fantasymapcraft -- [MAP]`: the map file is opened (`Editor::start_with`, after the recovery question; after an update `start_again_with`, before it); `--version`, `--help`.

## Invariants

None listed: the behaviour is tested through `ui-egui`'s tests, but for what Status names.

## Contracts

- Automation clients (`mcp::window`, File ▸ Let automation connect) get a `ConfinedAuthority` of their own roots that bars the app's data folder; never the user's authority.
- Files are written in the map format, which release builds refuse while it is a draft (`format::bundle::SAVES`, architecture §6.0).

## Status

`ui-egui` with `apps/fantasymapcraft`: the editor at skeleton fidelity (see the `ui-egui` card). Every map gets a file in your maps folder, `maps` in the app's data folder (D161, `AppPrivate::maps`), and the
Open and Save as dialogs start there (R5 V3c). Save as and the export dialogs set no filter, so the system's dialog takes a name without its ending; the editor adds it (#785, #667). The window draws with
wgpu, and the editor's GPU canvas with it on eframe's device (`GpuHost`, R5 V4b); it starts again with OpenGL (glow)
when wgpu cannot start, and says so, and the canvas is then drawn on the CPU and the status line says so. The present
mode is the feel rig's (C6, R5 V4c): `Fifo` on native Wayland, `AutoNoVsync` elsewhere with the editor's frame cap
(240 Hz while strokes are drawn, 60 for other work), frame latency 1. Dialogs are modal and run on the frame; on a Linux system with no file chooser the editor names what to install (one that is there and stops by itself still reads as cancelled) (`Told` hears it in rfd's log, whose module path a new rfd may change: `fantasymapcraft/fantasymapcraft::tests::a_dialog_that_could_not_open_is_said_once` does not see that). The window's icon is the logo, a brass sextant on stitched leather (D238), drawn from its small SVG (`fantasymapcraft_ui_egui::icons::window_icon`). The host gives the editor `platform`'s monotonic clock, which stamps
brush samples (R5 V4a), and the platform's label faces (`fantasymapcraft_ui_egui::host_fonts`, `Host::fonts`; none unless built with `CRAFT_FONTS_DIR`), which every map's session and the canvas draw labels in (D166 J7b).

On a Linux desktop the app asks the settings portal whether it is light or dark (`desktop_theme`, `craft-platform`'s `appearance::Watcher`; GNOME's own setting where the portal has none), and hears of a change; the start waits at most 100 ms for it. Windows, macOS and browsers tell the window library.

A release build has no console on Windows, so why it did not start is also shown in a dialog (Windows, macOS). A file double-clicked on macOS does not reach the app yet: Finder sends an event that winit does not pass on.

On macOS, the event-loop builder enables the pinned winit fork's `with_close_requested_on_terminate`: Cmd-Q, native menu Quit and Dock Quit go through the same close barrier as the last window. Map menus stay inside the window; winit supplies About, Services, Hide and Quit. The Mac asks the same at a logout, which an open window therefore stops once, with nothing to save too. Native delivery has not been tried on the Mac; the shared barrier is guarded by `fantasymapcraft/fantasymapcraft::again::tests::a_window_that_closes_for_its_lost_device_does_not_quit`. `packaging/macos/package.sh` makes the bundle and `packaging/macos/try.sh` tries it there; neither has run yet (D354: signed ad hoc only).

Packages are made by the scripts in `packaging/` (`packaging/README.md`); the window's id is the `.desktop` file's name, so a desktop finds its icon.

- **Update Software** (`src/updates.rs`, D352, D353): craft-libs' `craft-update` looks and fetches, without its own window: that opens a card as soon as it finds something and shows neither what is
  new nor how far it is. Its interface was read at craft-libs 2d9d096; what is relied on is listed at the top of the file, to be read again when the rev moves.
- **The installing is ours** (`src/updates/linux/`), as the library's gives root the path of a file in the person's folder, lets apt go back to an older version, and renames an unpacked copy's files one by one with no
  way back. The order of an update and what each step holds is at the top of `src/updates/linux/mod.rs`:
  - a file is installed only when a key in `src/update-keys.txt` signs the release's list and the list has the file, under the name that version has for it:
    `fantasymapcraft/fantasymapcraft::updates::tests::only_what_a_known_key_vouches_for_is_installed`, `fantasymapcraft/fantasymapcraft::updates::tests::what_nobody_signed_costs_nothing`;
  - root gets bytes and no path: `fantasymapcraft/fantasymapcraft::updates::tests::root_installs_what_was_signed_whatever_becomes_of_the_file`, `fantasymapcraft/fantasymapcraft::updates::tests::root_goes_back_to_nothing_older_and_changes_nothing_else`,
    and `dpkg` installs that one file, after apt was asked whether anything else would have to change;
  - only an installation containing its listed files is exchanged; a map or foreign folder refuses it, including a save during staging: `fantasymapcraft/fantasymapcraft::updates::tests::a_map_saved_meanwhile_stays_what_it_is`;
  - cleanup requires a recorded transaction; a replaced staging directory is left: `fantasymapcraft/fantasymapcraft::updates::tests::a_replaced_staging_folder_is_left_alone`;
  - every failure after dpkg began is possibly partial, even with an unchanged recorded version, and the one line that mends it works, as the copy root summed stays: `fantasymapcraft/fantasymapcraft::updates::tests::an_installation_that_was_broken_off_is_told_as_one`; with a real apt and dpkg in containers: `packaging/linux/try-update.sh`;
  - an unpacked copy changes in one step, and the version before can come back: `fantasymapcraft/fantasymapcraft::updates::tests::an_update_cut_off_anywhere_leaves_one_whole_version`,
    `fantasymapcraft/fantasymapcraft::updates::tests::a_version_that_fails_as_it_starts_is_followed_by_the_one_before`;
  - one window at a time, never back: `fantasymapcraft/fantasymapcraft::updates::tests::an_older_window_takes_nothing_back`; and never while the program ends:
    `fantasymapcraft/fantasymapcraft::updates::tests::the_gate_lets_one_through`.

  - what is fetched is held to a signed list, a limit and the room there is by `src/signed.rs`, which knows nothing of the program's own update, so other signed files can be fetched by it;
  - a program that ends itself in the middle of it (no window came back) leaves a whole version: `fantasymapcraft/fantasymapcraft::updates::tests::a_program_that_ends_itself_in_an_update_leaves_one_whole_version`.

  **Two keys are in since the version after 0.1.5** (D372), the owner's and a spare, so a `.deb` and an unpacked `.tar.gz` install what they sign. No release is signed yet. Every copy on Windows and macOS (`src/updates/elsewhere.rs`), one from another
  package manager and one built by hand look, tell and open the page: `docs/releasing.md` says what has to be true before Windows may, and what keeps the keys in.
- **Who asks the network, and when**: only a program packaged as a release asks by itself, once a day; a trial, a pre-release or a build by hand only when the person does. A request says the program and its
  version: `fantasymapcraft/fantasymapcraft::updates::tests::a_request_says_which_program_it_is_and_no_more`. What is fetched goes to the folder updates in the data folder, which no automation client reaches.
- **To try an update** without GitHub: build with the feature `local-mirror` and name a server on this computer in `FANTASYMAPCRAFT_UPDATE_MIRROR`; no package is built with it.
- **Packages to download** (`src/downloads.rs`, `src/downloads/web.rs`, D363): our list, taken only as a key of the program signs its sum: `fantasymapcraft/fantasymapcraft::downloads::tests::nothing_unsigned_is_taken_as_ours`;
  kept in the folder "downloads" of the data folder, and never replaced by an older one: `fantasymapcraft/fantasymapcraft::downloads::tests::our_list_is_kept_and_never_goes_back`. The highest number seen, the list and its signature are one
  record, written under a lock: `fantasymapcraft/fantasymapcraft::downloads::tests::the_newest_list_is_kept_whichever_window_writes_last`,
  `fantasymapcraft/fantasymapcraft::downloads::tests::a_list_whose_number_is_not_kept_is_not_taken`, `fantasymapcraft/fantasymapcraft::downloads::tests::a_record_that_cannot_be_read_is_no_first_use`. A person's own lists lead to
  no other host but GitHub, and are bounded in size and time: `fantasymapcraft/fantasymapcraft::downloads::tests::a_strangers_list_leads_nowhere_and_is_bounded`,
  `fantasymapcraft/fantasymapcraft::downloads::tests::a_slow_server_can_be_stopped_and_ends`. Only a host the person typed may lie in
  their own network, looked at where the connection is made (`src/downloads/near.rs`): `fantasymapcraft/fantasymapcraft::downloads::tests::nothing_but_what_was_typed_leads_into_the_own_network`,
  `fantasymapcraft/fantasymapcraft::downloads::tests::near_is_what_answered_and_not_what_a_name_could_mean`. A proxy is asked only for what was typed and for GitHub:
  `fantasymapcraft/fantasymapcraft::downloads::tests::a_proxy_is_asked_for_nothing_but_what_was_typed_and_github`. That is why it uses `ureq` itself: craft-update's `Http` follows every
  redirect. Files of a folder are opened by `platform::chosen`, and a folder without an end is not read to it: `fantasymapcraft/fantasymapcraft::downloads::tests::a_folder_without_an_end_is_not_read_to_it`.
  The list in the repository says of each file what it is: `fantasymapcraft/fantasymapcraft::downloads::tests::the_list_in_the_repository_is_whole`.
- **Whether a text was copied** is read from egui-winit's log, the only place that tells it (`NOT_COPIED` in `src/main.rs`): the seven messages of one version, whose rev a test
  holds, so they are read again when it moves. One of them, "arboard copy/cut error", is said of a picture too and cannot be told apart, so it counts: the text is shown, never
  falsely said to be copied. A clipboard that did not start counts as none for the window that goes by it: always, off Wayland.
  `fantasymapcraft/fantasymapcraft::tests::only_a_text_that_was_not_copied_counts`, `fantasymapcraft/fantasymapcraft::tests::what_egui_winit_logs_was_read_at_the_version_used`.

- **The graphics device lost** (#323: a driver reset or updated, a sleep, a card taken away): `src/again.rs` closes the window and opens another with the same editor (`ui-egui`'s
  `lost`), which lets go of the old device before the next is asked for (`fantasymapcraft/fantasymapcraft::again::tests::gpu_the_lost_device_is_gone_when_the_next_window_is_asked_for`). It is seen to close and open. It comes back with its size, place and state; on Wayland the desktop decides the place, and no program is told where its window
  is. After three losses in ten minutes a software device draws; where wgpu opens no window, OpenGL does. When none opens for half a minute, or windows keep ending at
  once, the map is closed with its file untouched and its edits kept for recovery, and a dialog says so.
  `fantasymapcraft/fantasymapcraft::again::tests::the_card_is_tried_again_until_it_is_lost_again_and_again`, `fantasymapcraft/fantasymapcraft::again::tests::a_window_that_does_not_open_is_waited_for_and_then_given_up`, `fantasymapcraft/fantasymapcraft::again::tests::windows_that_end_as_soon_as_they_open_come_to_an_end`, `fantasymapcraft/fantasymapcraft::again::tests::the_next_window_is_where_the_last_one_was`.
- **A loss while a frame is drawn**: egui-wgpu panics when the device goes between the end of the editor's frame and its own uploads. That one panic, known by its words, on a lost device and from
  outside any work on the editor, is caught and the window opened again; every other ends the program as ever (`fantasymapcraft/fantasymapcraft::again::tests::gpu_only_the_panic_of_the_drawing_on_a_lost_device_is_gone_on_from`, by
  a panic egui-wgpu itself makes). A lost OpenGL context is not noticed.
- **A driver that never answers**: a recovery has one deadline, 45 seconds of the computer awake, from the loss to the first frame of the window that comes back, over all its tries and on a thread of its own
  (`src/deadline.rs`): `fantasymapcraft/fantasymapcraft::deadline::tests::a_deadline_ends_its_own_recovery_and_no_later_one`, `fantasymapcraft/fantasymapcraft::deadline::tests::a_recovery_keeps_its_deadline_over_every_try`, `fantasymapcraft/fantasymapcraft::deadline::tests::a_window_that_came_is_left_alone`.
  Then the program starts another of itself that only shows why, in a dialog (`--tell`; the window's thread cannot, and on macOS a dialog belongs to it), and ends. Every edit that was acknowledged is offered at the next
  start (`ui-egui/it::lost::every_edit_acknowledged_before_a_panic_in_the_drawing_comes_back_with_recover`), which also says why the last session ended, however it did: a note in the app's data folder stands there from the
  loss until the window is back (`src/note.rs`; `fantasymapcraft/fantasymapcraft::note::tests::a_session_that_ended_without_its_window_is_told_of_once`, `ui-egui/it::lost::the_next_start_says_why_the_last_session_ended`).
- **What is no quit**: the window that closes for its lost device is none of the person's closes, so nothing is asked and nothing is started; a newer version starts only after the last window
  (`run` in `src/again.rs`): `fantasymapcraft/fantasymapcraft::again::tests::a_window_that_closes_for_its_lost_device_does_not_quit`.
- **To see it** (development builds only, no real card is touched): `FMC_LOSE_DEVICE=15,40-drawing cargo run -p fantasymapcraft` loses the program's device 15 seconds after the start, and
  after 40 while a frame is drawn; `-opengl`, `-nothing` and `-hangs` after a number leave only OpenGL, no window at all, or an opening that never ends (`src/drill.rs`). On Windows: `set FMC_LOSE_DEVICE=15,40-drawing`, then start the program from
  that prompt. `fantasymapcraft/fantasymapcraft::drill::on_purpose::what_is_asked_is_read_and_what_is_not_understood_left_out`.

## Read first, by task

- `src/main.rs`, then the `ui-egui` card. For the window opened again: `src/again.rs`, then `crates/ui-egui/STATUS-frame.md`, "The graphics device lost".
- Packages to download: `src/downloads.rs`, then docs/pack-format.md §11.
- Updates: `src/updates.rs`, `src/signed.rs`, `src/keys.rs`, `src/updates/linux/mod.rs`, then `docs/releasing.md` ("What Update Software needs of a release", "Signing a release").

## Checks

`cargo clippy -p fantasymapcraft --all-targets -- -D warnings`, `cargo test -p fantasymapcraft -p fantasymapcraft-ui-egui`.
