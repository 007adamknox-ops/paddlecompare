# Release audit, PaddleCompare 0.1.0

Audited: commit `02cb518`. Fixed on the branch `release/audit-fixes`. Nothing
has been tagged or published. December 2026, Fedora 45, Rust 1.99.1.

The audit was made in the private repository the app was first developed in. The
commits and branches named here are there. This repository starts from the version
with all the fixes.

An independent review then checked the claims below in the code, with the tests
and in the release build. It found N1–N12, of which N1–N6 and R5 were approved
and fixed; N13 and N14 turned up while those fixes were tried out. N13 was then
approved and fixed too, which brought up N15. N16 and N17 turned up while the
guide's pictures were retaken with new test videos; both were approved and are
fixed. N18 turned up while the beginner task was walked through; it is small and
was only listed. It and nine others are fixed since, see "Fixed after 0.1.0".

## Verdict: READY for the documents and the video

Every check passes and no serious fault is known. Three things the review could
not try itself, the owner tried on 23 December 2026 and reported as working:
sound, the RPM, and automatic tracking on a real run. The tracking was tried
again with the build that contains the fix for N17, and the points stayed on the
boat. The review did not see any of the three.

The beginner task for the video, two runs on top of each other, was walked
through in that same build with drawn videos, from an empty first start to the
saved and reopened project.

Publishing the release is a separate step, see below.

## Release blockers

None known in the code. Before publishing:

1. **Try the release workflow once by hand** (GitHub → Actions → Release → Run
   workflow). Its new checks have never run. The normal CI passed on that branch
   on 23 December 2026 (commit `1455f68`), with and without FFmpeg.
2. **The RPM on a clean Fedora 45**, if the owner's test was on the computer the
   app is developed on: only a clean one shows a missing package. The owner's
   test was before N16 and N17 were fixed; the packaging has not changed since.

## What was fixed

Approved: B1–B10, G1–G5, R1–R4, A1 and S1–S3, and A2 afterwards; N1–N6, R5, N13,
N16 and N17 after the review. "Test" is what now fails if the problem comes back.

| ID | Was | Now | Test |
|---|---|---|---|
| B1 | An export could overwrite a source video (934,841 → 48 bytes); cancelling deleted the older file at that path | Written to a temporary file and renamed when complete; source videos are refused; a batch asks before replacing files | `exports_png_and_mp4_with_pause_extended_timeline`, `the_old_file_stays_until_the_new_one_is_complete` |
| B2 | A second running copy took and deleted the first one's recovery file | Each copy has its own file, protected by a lock | `copies_running_together_keep_their_own_recovery_files` |
| B3, S1 | Auto-split, sound sync, the tracking queue and imports ended up in the next project | They stop when another project opens; late results are dropped | `background_work_stays_with_its_clip_and_project`; the same guard on *Locate…* is not tested |
| B4, B5 | Tracking points landed in whichever clip was open; a stopped run cancelled its successor | Points go to the clip being tracked; every run has a number | the same |
| B6 | A project with In after Out crashed the app | The marks are put right on opening, and a notice says so | `a_clip_with_marks_out_of_order_is_put_right_on_opening` |
| B7 | Camera setups with similar names replaced each other or vanished | One file per name | `every_name_is_kept_and_found_again` |
| B8 | The `ffmpeg` program kept measuring VMAF after the app closed | It ends with a cancel, a new project or the app | `background_work_stays_with_its_clip_and_project` |
| B9 | A test failed on computers with few cores or no graphics card | Independent of the computer | `old_files_keep_their_choice_and_get_defaults` |
| B10 | `--version` opened the window | `--version` and `--help` answer in the terminal | `version_and_help_are_answered_without_a_window` |
| S2 | Closing the window during an export stopped it without asking | It asks first | `background_work_stays_with_its_clip_and_project` |
| S3 | A damaged settings file was silently replaced | Kept as `settings-damaged.json` and reported | `a_damaged_file_is_kept_and_reported` |
| G1, G2 | Dialogs, buttons, tabs and rows could not be used from the keyboard | Tab, Space, Enter and Esc work, with a visible ring | `buttons_tabs_and_dialogs_work_from_the_keyboard` |
| G3, G4 | Calibration wizard unreadable in the light theme; its boxes ran out of the panel | Theme colours; shared number boxes that fit | Looked at in both themes |
| G5 | Long messages were cut off | They wrap, and scroll beyond 156 px | Looked at in both themes |
| R1 | Slint's licence asks for a credit that was missing | `AboutSlint` under Settings → About | Looked at in both themes |
| R2 | The RPM needed a package only RPM Fusion has | Needs `/usr/bin/ffmpeg`, from either package | Trial RPM |
| R3 | Releases were built without tests or a version check | Clippy, tests and "tag equals version" come first | Not run: needs GitHub |
| R4 | No repository, keywords, changelog or software-centre entry | Added, and installed by the RPM and `install.sh` | `appstreamcli` |
| A1 | Adam Knox was not named | In `Cargo.toml`, `--version`, `--help`, About, the README and the software-centre entry | `version_and_help_are_answered_without_a_window` |
| A2 | `LICENSE-APACHE` carried the line "Copyright 2020 The simdutf authors" from a copied file | The official text from apache.org, unchanged; the terms are the same | SHA-256 `cfc7749b…c523d30` equals the official file |
| N1 | Saving a project under the name of one of its videos destroyed the video (367,017 → 586 bytes) | Refused, also through a link; a project's name always ends in `.json` (this was S5), and the app asks before replacing a file the dialog did not ask about | `a_project_is_never_saved_over_one_of_its_videos`, `a_project_file_always_ends_in_json` |
| N2 | A leftover *Track all* queue jumped to its next clip later and lost the unsaved one | The queue ends with another video, a single tracking or a new clip | `background_work_stays_with_its_clip_and_project` |
| N3 | *Sync by sound* set a wrong offset (−8 instead of 35 frames) when the second camera started later | Every overlap of the two recordings is tried | `finds_the_offset_between_two_recordings` |
| N4 | Closing the main window left the app running with only the pop-out viewer | The app ends | `closing_the_window_ends_the_app_with_the_viewer_open` |
| N5 | After calibrating from the boat the page still said "Not calibrated" | The page follows, also when a calibration, waterline, stabilise area or water line is removed | `background_work_stays_with_its_clip_and_project` |
| N6 | A missing video gave "no cache directory" in red, and the videos after it got no preview | Missing videos are skipped, unreadable ones are named at the end | `the_app_from_import_to_reopening` |
| R5 | The code was not formatted with rustfmt | Formatted in a commit of its own, layout only | `cargo fmt --check` |
| N13 | Where a post crossed the boat's whole height, automatic tracking could shrink the boat to a dot and call the wrong points sure (up to 200 px off); calibrating there said "Calibrated" although nothing could be measured | Tracking stops when the boat is only a dot, and marks the points since the shrinking began to check. *Track all* leaves such a clip out, and calibrating from a dot says why it cannot | `a_boat_that_shrinks_to_a_dot_is_lost_and_its_points_are_to_check`, `a_boat_that_turns_towards_the_camera_is_not_given_up`, `the_shrinking_is_dated_past_small_bounces_but_not_past_a_turn`, `a_doubted_stretch_leaves_hand_placed_keys_alone`, `background_work_stays_with_its_clip_and_project` |
| N16 | Video of exactly 24, 30, 60, 120 or 240 frames per second was taken as 23.976, 29.97 and so on: the first standard rate within 0.2 % was used, not the nearest. Times were 0.1 % off, and with more than about 500 frames the last ones could not be shown and the preview failed | The nearest rate is used. Older projects are corrected on opening, with a notice. Saved previews are made again once, because those of files without a frame count (`.mkv`) could be a frame or two off | `every_standard_rate_stays_itself`, `the_last_frames_of_a_long_video_can_be_shown` |
| N17 | Automatic tracking slid off the boat on moving water and called the points sure. The cause was as old as the tracker: "up" and "down" were swapped, so it compared the water below the boat and never saw the paddler. Correcting only that was tried and was not enough | It looks at the boat and the paddler, learns which colours are boat and which are water, keeps to the look of the point placed by hand, and stops when the boat is gone. The points since it last fitted well are marked to check | `stays_on_the_boat_on_moving_water`, `a_boat_that_is_gone_is_not_called_sure`, `a_post_in_front_of_the_boat_does_not_stop_it` |

The fixes behind N1–N6 and the parts of N13 were also switched off one at a
time: a test named here failed every time. The five tests for N16 and N17 all
fail with the code from before. With N17, the direction and the noticing of a
lost boat were switched off one by one as well, and a test failed each time.

The test for N13 used a post that the boat stuck to. The new tracker follows the
boat past it, so that test, and the same scene in
`background_work_stays_with_its_clip_and_project`, now use a boat that really
shrinks away or goes behind a rock.

No dependency, telemetry, licence, public API or saved-file format was changed.
No other third-party copyright notice was touched; A2 was replaced at the
owner's request.

## Files changed

One commit per topic; `git log 02cb518..release/audit-fixes` lists them.

- **New:** `src/export/target.rs`, `src/app/by_keyboard.rs`,
  `packaging/paddlecompare.metainfo.xml`, `CHANGELOG.md`, `docs/release/audit.md`
- **App:** `src/main.rs`; in `src/app/`: `autosplit_ui`, `compare/encode`,
  `compare/metrics`, `compare/mod`, `editor/clips`, `end_to_end`, `export_ui`,
  `jobs`, `leaderboard`, `mod`, `project_io`, `report`, `session`, `settings`,
  `setups`, `soundsync_ui`, `tracking_ui`, `unsaved`; `src/export/mod.rs`,
  `src/export/pdf.rs`, `src/model/clip.rs`, `src/model/project.rs`
- **After the review:** in `src/app/`: `editor/calibration`, `editor/mod`,
  `end_to_end`, `mod`, `project_io`, `proxies_ui`, `tracking_ui`, `unsaved`;
  `src/audiosync.rs`, `src/tracking.rs`, `src/model/clip.rs`,
  `src/model/project.rs`, `src/model/source.rs`, `src/video/ffmpeg.rs`,
  `src/video/proxy_cache.rs`. The formatting commit touches 82 files
- **Interface:** `ui/bridge`, `ui/main`, `ui/settings_page`, `ui/theme`,
  `ui/compare/tool_row`; in `ui/editor/`: `boat_tab`, `calibration_wizard`,
  `copy_dialog`, `rows`; in `ui/widgets/`: `dialog`, `keys`, `layer_row`,
  `status_bar`, `tab_strip`, `tool_bar`
- **Release and docs:** `Cargo.toml`, `Cargo.lock`, `.github/workflows/release.yml`,
  `packaging/install.sh`, `LICENSE-APACHE`, `README.md`, `CLAUDE.md`, `docs/README.md`,
  `docs/reference/` (clip editor, keyboard shortcuts, main window, settings)
- **Guide pictures:** all 36 files in `docs/images`, taken in the release build
  with test videos drawn for the guide; the text that describes them, in
  `docs/README.md`, `docs/reference/` and `docs/tutorials/` 3, 4 and 6; and the
  13 Word copies in `docs/word`, made again from the guide

## Commands and results

| Command | Before (`02cb518`) | After |
|---|---|---|
| `cargo fmt --check` | Fails, 1,002 differences | Passes |
| `cargo clippy --all-targets --locked -- -D warnings` | Passes, 0 warnings | Passes, 0 warnings |
| the same with `--no-default-features` | Passes, 0 warnings | Passes, 0 warnings |
| `cargo test --locked` | 99 passed, 0 failed | 119 passed, 0 failed; 1 not run (needs a graphics card), 3 more run inside other tests |
| `cargo test --locked --no-default-features` | 87 passed, 0 failed | 104 passed, 0 failed |
| Tests with the address and leak sanitizer (Rust code only) | No memory errors; one failure, B9 | 107 passed, no memory errors, before the review. Leaks: see the last known issue |
| `cargo check --all-targets` on every commit of the branch | – | Passes on the 11 commits before the first report and on the 4 fix commits after the review, 0 warnings |
| `cargo build --release`, `cargo generate-rpm` (trial, not installed) | Built | Built, 0 warnings; `--version` and `--help` answer; the RPM asks for `/usr/bin/ffmpeg`, which Fedora's `ffmpeg-free` provides, and `rpm -i --test` finds nothing missing on this computer |
| `cargo audit` (0.23.0, 23 December 2026, 1,689 advisories, 565 crates) | Not installed | No known vulnerabilities; 7 warnings about unmaintained crates, see the known issues |
| `desktop-file-validate`, `xmllint --noout`, `sh -n install.sh` | Pass | Pass |
| `appstreamcli validate --no-net` | No file | Passes; one pedantic note: no release listed yet |
| The app on an invisible display, 1600×960 and 1200×700, dark and light | Problems G1–G5 | G1–G5 confirmed fixed; G7 still there |
| N1–N6 and N13 in the release build, with made-up videos | All seen | All seven confirmed fixed; N1–N6 before N13 was changed |
| N16 in the release build: 70 s of exactly 30 frames per second | 29.970 fps, no preview, no last frame | 30.000 fps, the preview is built, the last of 2,100 frames shows; a project saved with the old rate is corrected with a notice |
| N17 in the release build: *Track all clips* on the six runs drawn for the guide, one point placed by hand each (boat 300 px long) | 164 of 299 points more than 30 px off, the worst 294 px; one point marked to check | All 274 points within 18 px, up to where the boat leaves the picture; none marked to check |
| A boat that goes behind a rock, in the release build | – | Tracking stops there; the two last points are marked to check, all others are within 5 px; *Track all* leaves the clip out |
| Open, import and save through Fedora's own (GTK) file dialog | – | Works |
| The tracker alone on 19 videos with plain water, poles and turns (boat 181 px long) | In 7 the boat became a dot, called sure | All followed to the end, every point within 10 px |
| The tracker alone on 18 drawn river videos: grey, green, brown and blue water, rapids, evening light, a moving camera. Six of them were not used to set any limit | 566 of 868 points called sure were more than 12 % of the boat's length off | None of 793, the worst 8.6 % |
| The tracker alone on 5 videos in which the boat vanishes or goes behind a rock | 47 of 117 points called sure were more than 12 % off | None of 80 |
| Time to track 140 frames on this computer | 1.6 s | 2.8 s |
| The 13 Word copies: opened and drawn by LibreOffice, text compared with the copies before | – | Open; the text changed only where the guide did. Two were made again after N17 |

Last of all, `Cargo.lock` moved off four withdrawn ("yanked") versions: `serde`,
`serde_core` and `serde_derive` to 1.0.230 and `owned_ttf_parser` to 0.25.3,
which needs `ab_glyph` 0.2.33. The review repeated all checks after that, except
the sanitizer. After N1–N6 and R5, after N13, and again after N16 and N17, it
repeated the formatting check, Clippy, both test runs, the release build and the
trial RPM; `Cargo.lock` and the packaging files had not changed, so `cargo audit`
and their own checks still stand.

## Checks skipped

- **Not installed:** valgrind, heaptrack, miri, `cargo-deny`.
- **Thread sanitizer:** not run; FFmpeg and the driver libraries are not built for it.
- **One test** needs a graphics card and sample videos (`RVC_VIDEOS`).
- **The release workflow** was only checked for valid YAML; it runs on GitHub.
- **Installing the RPM** and starting it from the applications menu: done by the
  owner, not by the review.
- **By eye:** drawing with a real graphics card, GNOME's own file dialog, a
  screen reader, the pop-out viewer on a second screen.
- **By ear:** the review only checked sound as data handed to a stand-in player.
  The owner heard it.
- **Microsoft Word:** the Word copies were only opened in LibreOffice.
- **Real footage:** the review tried automatic tracking and GoPro speed only with
  made-up videos and data. The owner tracked a real run, before and after N17 was
  fixed; GoPro speed is untried.

## Fixed after 0.1.0

Ten known issues of 0.1.0 were small enough to wait. They are fixed for 0.1.1, on
the branch `small-fixes-0.1.1` of this repository. Each was looked at again first
and was still there. The tests named here fail when the fix is taken out, except
the one for S8.

| ID | What was wrong | What it does now | Test |
|---|---|---|---|
| N8 | Marks beyond the end of a video were put right without a word when its frame rate had changed too. With the same frame rate, worse than first listed, nothing was put right and the last picture stood still | Both are put right, and the banner asks to check those clips | `clips_stop_at_the_end_of_a_video_that_got_shorter`, `what_a_shorter_video_changed_is_told`, `a_project_is_saved_under_its_own_name` |
| N9 | In the PDF all runs had the same blue when no comparison was set up | Each run has its own colour, fastest first | `builds_report_with_runs_and_splits` |
| N10 | The title showed no "•" after a penalty was added | It does after every change to a saved clip, and not after only looking at one | `a_project_is_saved_under_its_own_name` |
| N11 | A project opened while the save dialog was open was saved under the name chosen for the first one | Nothing is saved, and an error says so | `a_project_is_saved_under_its_own_name` |
| N14 | A red error stayed after the next save or open worked | An error about saving or opening goes then; others stay | `a_project_is_saved_under_its_own_name` |
| N18 | The list of playback speeds stayed open after an arrow key and could not be reached from the keyboard. The lists *Metric on the timeline*, *Clip group* and *Save new marks to* had the same fault | Arrows choose, Enter or Esc closes | `open_lists_keep_the_keyboard` |
| G6 | Some small text had less than 4.5:1 contrast | The text colours of both themes have at least 4.5:1 on every background they are used on | `small_text_is_readable_in_both_themes` |
| G7 | In a window 1200 px wide the panel on the right went 9 px over the edge on every page. Only the Zoom tab showed it, because it is the last one. The hint under the video was cut off before "? all shortcuts" | Under 1300 px the *Loop* button shows only its symbol, so everything fits. "? all shortcuts" comes first in the hint; the end of the hint is still cut off when there is no room | `the_clip_editor_fits_in_the_smallest_window` |
| S7 | Names starting with `=` went into the CSV as they were, and a spreadsheet could run them as a formula | Names starting with `=`, `+`, `-` or `@` get an apostrophe in front | `a_name_in_the_csv_is_never_a_formula` |
| S8 | Saves were not forced to the disk | Projects and saved camera setups are on the disk before the old file is replaced. The recovery copy is sent there right after it is written, without making the window wait | `a_safe_write_replaces_the_file_and_leaves_nothing_else`. It cannot show a power cut: a recorder of the calls showed that the file is forced to the disk before it takes the old one's place |

## Found after 0.1.0

A second review looked at the parts for Windows, macOS, the AppImage and the
updates, and at how projects are saved. It read the Windows and Mac code but could
not run it. The faults below are fixed on the branch `review-fixes`. Each fix was
taken out once, and the test named here then failed or, for the time limit in P5,
never ended.

The fixes passed GitHub's tests on Linux, Windows and macOS (commit `33e2662`), among
them those for a sleeping computer (P4), a dead connection (P5) and noticing that
the sound output is gone (P6: `only_an_output_that_goes_away_breaks_the_sound_off`).
The tests that use the whole window run on Linux only: `nothing_unsaved_is_lost_unasked`,
`an_update_never_closes_work_unasked`, `the_sound_comes_back_after_its_output_went_away`
and `the_app_from_import_to_reopening`. Nobody has tried the fixes by hand on Windows
or a Mac.

| ID | What was wrong | What it does now | Test |
|---|---|---|---|
| P1 | A clip being cut was no unsaved work: closing, opening and updating lost it without a question, and the recovery copy did not have it | It is asked about and in the recovery copy | `nothing_unsaved_is_lost_unasked` |
| P2 | *Don't save* gave the work up before the other project was open. Cancelling the file window left it on screen, counted as saved. Changes made meanwhile were lost | The answer counts for the work as it was, and only once the other project is open or the app closes | `nothing_unsaved_is_lost_unasked`, `an_update_never_closes_work_unasked` |
| P3 | Of two windows with the same project, the last to save won without a word | Saving asks if the file changed since it was read or written | `nothing_unsaved_is_lost_unasked` |
| P4 | Windows: after a long sleep in looped playback the sound "missed" was collected, 1.4 GB for each hour | More than 10 s behind, the sound starts again at the picture | `a_sleeping_computer_does_not_collect_the_sound_it_missed` |
| P5 | A download over a dead connection never ended and could not be cancelled | It ends after a minute without an answer, and has *Cancel* | `a_download_over_a_dead_connection_ends`, `an_update_never_closes_work_unasked` |
| P6 | Sound stayed off after its output went away, on Windows with every change of the output | It starts again on the output there is now, and after three failures in a row says so | `the_sound_comes_back_after_its_output_went_away` |
| P7 | On a Mac or Linux, a project from Windows did not find its videos in subfolders | It does, also for projects saved by 0.1.0 | `a_project_folder_from_windows_finds_its_videos` |
| P8 | Uninstalling on Windows left up to 20 GB of preview files | They are deleted; settings and recovered work stay | `the_app_from_import_to_reopening` (the deleting only) |
| P13 | Starting the release workflow by hand on a tag published | It only builds | – |

**Still to try by hand on Windows:** plug in headphones while a clip plays; let the
computer sleep with a clip looping; uninstall and look for
`%LOCALAPPDATA%\paddlecompare-cache`, which should be gone.

## Measured on real runs after 0.1.0

Automatic tracking, speed and split times were compared with marks made by eye on
two real wildwater runs, filmed from one spot with the camera standing still: 24
tracks, 12 forwards and 12 backwards, 276 points. The faults below are fixed on the
branch `tracking-real-runs`. The tests use drawn videos and made-up data.

| ID | What was wrong | What it does now | Test |
|---|---|---|---|
| R1 | With a camera that stands still, tracking stuck to the bank behind the boat. No forward track followed the boat until it left the picture, and 35 points more than a fifth of the boat's length off were called sure | It learns the river without the boat and looks at what moved. 10 of 12 forward tracks follow the boat until it leaves the picture, and 2 such points are called sure. Split times came within 0.02 s in the 8 of 10 tracks that reach the line; before, 1 did. Backwards it still loses the boat before the end of the clip, after about a second instead of at once | `follows_a_boat_past_a_bank_that_stands_still`, `a_boat_that_vanishes_is_lost_past_a_bank_too`, `a_boat_hidden_for_a_moment_leaves_the_points_after_it_to_check`, `an_end_that_is_not_boat_is_noticed_and_moved_in` |
| R2 | *Calibrate speed → Use the boat* measured with the boat of one frame, so the speed was far too low while the boat was far away and too high close to the camera | It can measure with the boat in every frame. The middle speed was within 1 m/s in 15 of 19 tracks, and up to 2.1 m/s off in the others | `the_boat_is_the_right_ruler_near_and_far`, `a_boat_that_is_only_a_dot_is_no_ruler`, `the_boat_as_ruler_is_saved_only_when_it_is_used`, `background_work_stays_with_its_clip_and_project` |
| S4 | GoPro files with only the newer GPS9 data (HERO13) gave no speed. The HERO11 writes the older data too, and the HERO12 has no GPS | They are read | `reads_the_speed_of_newer_cameras`, `a_speed_written_both_ways_counts_once`, `mixed_data_without_its_types_is_ignored` |

## Fixed for 0.1.2

Both were found by reading the code before 0.1.1. The first is tested on every
system with a file that cannot be replaced; the second only on Windows, with a
hidden window that is sent what Windows sends. Nobody has tried either by hand
on Windows yet.

| ID | What was wrong | What it does now | Test |
|---|---|---|---|
| P9 | Windows: exporting over a file that is open in a player could fail at the very end, and the finished export was then deleted | It tries again for a moment, then saves the export beside the file under a free name and says so | `a_file_that_cannot_be_replaced_gets_a_neighbour` |
| P10 | Signing out of Windows or shutting it down asked nothing about unsaved work | Windows waits and says why. The recovery copy is written at that moment, whatever is chosen | `signing_out_waits_for_unsaved_work` |

## Known issues

Not approved for 0.1.0, or left over, and still open:

| ID | Issue | How to see it |
|---|---|---|
| N15 | While something covers the bow or stern, a point called sure can be up to about 15 % of the boat's length off. Before N17 was fixed, a plain bar without a paddler could also stick to a post and be called sure; tried again, tracking stopped there and marked its points | Track a boat past a pole that starts above it and ends below it, and look at the points at the pole |
| N7 | Two running copies making the same preview share one temporary file: one of them shows an error, the finished file is intact | Import the same large video in two copies at once |
| N12 | The RPM is not signed. `dnf install ./…rpm` takes it with a warning, `rpm -i` refuses it | Tried with an empty test package |
| P11 | A file named with a relative path on the command line is not opened if a fetched update is installed at that start | From the code: `at_start` in `src/updates.rs` |
| P12 | A publish step that failed half way cannot be run again before the draft release is deleted | From the code of `vpk upload` |
| P14 | Two version tags pushed close together can finish in the wrong order, and the older one is then the "latest" | `.github/workflows/release.yml` |
| – | CI does not check the formatting | `.github/workflows/ci.yml` |
| A3 | `LICENSE-MIT:3` names "The PaddleCompare contributors". Needs the owner's decision | Read the line |
| G8 | Fixed colours outside `ui/theme.slint`, some on purpose over video | `grep -rn '#[0-9a-f]\{6\}' ui` |
| S4 | Speed from the GPS of a GoPro HERO13 is read since 0.1.1, but that was tried with made-up data only, see "Measured on real runs" | Import a HERO13 recording made on the boat and look for GPS speed |
| – | On real white water with a camera that stands still, automatic tracking was measured on two runs from one spot only. A boat less than about 30 px long in a picture 960 px wide can still be lost to the paddler or a splash; most such points are marked to check. A moving camera, trees or poles in front and other rivers were not measured on real videos | Track a boat from far away, and compare its bow and stern with the picture every ten frames |
| S6 | Undo keeps up to 200 full copies of the project in memory | From the code: `src/app/history.rs` |
| – | Seven crates are no longer maintained, with no fixed version: `chrono`, `pin-utils`, `zbus_names`, `zvariant`, `zvariant_derive` (through Slint), `ttf-parser` (through `ab_glyph`), and `bincode`, which is not part of the Linux build | `cargo audit` |
| – | In a dialog, going round with Tab passes one step (two with Shift+Tab) where no button has the ring. Enter is the main button there | Open "Unsaved changes", press Tab four times |
| – | The leak checker reports 144 bytes in 3 allocations from an unknown library, the same as before the fixes. Leaks in NVIDIA's driver start-up are left out of the count | Run the tests with the address sanitizer |
