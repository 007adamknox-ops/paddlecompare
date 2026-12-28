# CLAUDE.md — PaddleCompare

## Project Overview

PaddleCompare is a native Linux (**Fedora 45**) desktop application written in **Rust** using **Slint UI** for the graphical interface.

### Core Purpose

A multi-video motion comparison, non-destructive clip-sorting, sports performance analysis, and video compression inspection application tailored for:

1. **Kayak Slalom \& Wildwater Racing (Downriver Sprint \& Classic):** Import one or multiple uncut/pre-cut video files, extract individual runs non-destructively, align runs via custom trigger gates or frame stepping, simulate 2-second slalom gate penalties, map river currents/wave trains, trace boat trajectories, measure hull pitch/trim and paddle/body angles, plot calibrated velocity curves, and compare split times across paddlers.
2. **Video Compression Inspection:** Overlay two or more encodes of the same camera angle with adjustable opacity, split-screen wipe, pixel-level loupe magnification, and objective PSNR/SSIM quality metrics to inspect compression artifacts and motion discrepancies.

---

## Target Environment \& Tech Stack

- **OS:** Fedora Linux 45 (RPM); other Linux from Ubuntu 22.04 on (AppImage); Windows and macOS 12 or newer, Apple and Intel (installers)
- **Language:** Rust (2021/2024 edition, stable toolchain)
- **GUI Framework:** `slint` (with `slint-build` in `build.rs`)
- **File Dialogs:** `rfd` (native Linux XDG portal support)
- **Video Decoding \& Encoding:** `ffmpeg-next` (frame-accurate seeking, multi-stream decoding, and offscreen H.264/MP4 export)
- **Parallel Pixel Compositing \& Metrics:** `rayon`
- **Project Serialization:** `serde` + `serde_json`

---

## Directory \& Module Architecture

```
paddlecompare/
├── README.md                     # Overview, downloads, install help, build steps last; LICENSE-MIT and LICENSE-APACHE beside it
├── CHANGELOG.md                  # What changed for users, newest first
├── CLAUDE.md
├── docs/                         # User guide (README, reference, tutorials, Word copies, images); index.html: the download page for GitHub Pages (nothing from other sites); release/audit.md
├── Cargo.toml
├── build.rs
├── .github/workflows/ci.yml      # Fedora 45 CI: clippy -D warnings + tests, with and without FFmpeg; Windows and macOS CI: the same with FFmpeg; Windows also makes a folder to try (artifact)
├── .github/workflows/release.yml # On a v* tag (must equal the Cargo version): clippy, tests, release build → RPM (cargo generate-rpm), the AppImage (built in Ubuntu 22.04, run and updated on a plain runner) the Windows installer (installed, updated and removed on the runner, with a picture of the window) and the Mac ones (one job per processor: installed, opened with a project, quit and updated, with a picture of the window as an artifact), all with Velopack's `vpk` → one GitHub release once all are there, whose text is packaging/release-notes.md (links to the files) + the version's part of CHANGELOG.md; packaging/label-downloads.sh says in the file list what each file is for. Never rename the files: updates and links go by the names
├── .github/actions/ffmpeg/       # The pinned FFmpeg that comes with the app everywhere but in the RPM; on a Mac it is built from the same versions and cached
├── .cargo/config.toml            # Windows: the C runtime is linked in
├── packaging/                    # .desktop entry, project file type (.xml), software-centre entry (.metainfo.xml), logo / app icon (SVG, and PNG for the window), installed by the RPM; install.sh does it for one user; windows/: stage.sh (app + FFmpeg in one folder), installer.sh, try-installer.sh (CI only); linux/: AppRun, appdir.sh (app + FFmpeg in one folder), appimage.sh, try-appimage.sh (CI only), fedora/: the RPM's update source and public signing key, source.sh (the list dnf reads), try-source.sh (CI only), publish-source.sh (puts the list on the branch `fedora` after a release; the private key is the secret RPM_SIGNING_KEY); macos/: ffmpeg.sh (builds FFmpeg), app.sh (.app with FFmpeg in it), installer.sh, try-installer.sh (CI only); THIRD-PARTY.txt goes with all three
├── ui/
│   ├── theme.slint               # Theme global: dark / light colours (video, theatre and pop-out stay dark)
│   ├── main.slint                # Root window: toolbar, banners, the three workspaces, status bar, dialogs
│   ├── toolbar.slint             # File / View / Preview menus, save, undo/redo, workspace tabs, theatre, settings, ?
│   ├── settings_page.slint       # Settings page: appearance (light theme, pop-out text size), bow/stern point display, overlay & compare display, zoom defaults, video (incl. renderer), autosave, new versions, about (logo, version, author, Slint)
│   ├── bridge.slint              # Shared structs, EditorTool/TeleTool enums + AppBridge/EditorBridge/CompareBridge/LeaderboardBridge/SettingsBridge globals; notes_bridge, speed_bridge, voice_bridge and results_bridge have those of their parts
│   ├── clip_editor.slint         # Source/clip bins (thumbnails, auto-split), viewport, filmstrip + timeline, transport
│   ├── editor/                   # side_panel (page tabs), clip_tab (marks, strokes, run form), course_tab (gates, markers, river, ROI, saved setups),
│   │                             #   boat_tab (tracking incl. track all, calibration, waterline), zoom_tab (zoom follow, straighten wide-angle lens), calibration_wizard, copy_dialog (copy marks and details to other clips), rows (bin/marker/gate rows, Accent, ToolHelp)
│   ├── comparison_view.slint     # Canvas, HUD, timeline, transport and graphs (speed/gap/stroke rate)
│   ├── compare/                  # tool_row (Draw / Layout / Inspect / Show), draw_tools (shared with theatre mode, and its strip of tools), side_panel (page tabs), layers_page (solid boats switch, match backgrounds + clicking points, + groups), sync_page (sync 1/2/3, by sound, pauses, gate-lock),
│   │                             #   quality_page (PSNR/SSIM/VMAF, worst frames, frame-type strips), export_page (in/out range, batch, phone MP4, GIF), shared
│   ├── theatre_view.slint        # Full-window video with auto-hiding transport (theatre mode)
│   ├── viewer_window.slint       # Pop-out comparison viewer window (second screen / TV)
│   ├── leaderboard.slint         # Leaderboard tab: filters (group, discipline, class, name), sortable run metadata, split times, speeds, stroke rate, CSV export, per-gate time-lost chart, perfect run
│   ├── share_dialog.slint        # "Share project": what goes into the one file
│   ├── results_dialog.slint      # "Official times": what was read from a results list, beside the runs
│   ├── problem_dialog.slint      # "Report a problem": the text to send, for reading and changing first
│   ├── fonts/                    # symbols.ttf: every special character the app shows, for systems whose interface font lacks them (Windows, macOS); made by make.py from the Noto fonts (OFL.txt), `cargo test` fails when one is missing
│   └── widgets/                  # keys (Shortcut: how labels write Ctrl or ⌘; PlayerKeys: playback/zoom keys of every view; AppKeys: window-wide keys; FocusRing: Tab/Space/Enter for our own controls), dialog (Modal: Tab stays inside, Enter, Esc), tab_strip, status_bar (jobs, MessageBar, ErrorBar),
│                                 #   transport (sound button, loop buttons), video_canvas (zoom/pan, wipe, loupe), vector_overlay, timeline_bar, speed_graph, layer_row, mark_field, tool_bar (hover tooltips), hud_panel, note_field (with drawing) / note_row / note_captions, speed_parts (button and list), volumes (writing, listing and showing notes), voice_pill (a voice-over is recorded or played), shortcuts_help
└── src/
    ├── main.rs                   # App bootstrap: allocator and worker threads, backend init, saved settings, render engine, controller install/shutdown
    ├── dirs.rs                   # The app's settings, data and cache folders on each system (renamed once from rust_video_comp)
    ├── sys.rs                    # The computer: GPU detection, memory, low-priority background threads, returning freed frames, running ffmpeg, writing a file so that a power cut cannot lose it, names of the system and graphics card; sys/linux.rs, sys/windows.rs, sys/macos.rs hold the same functions per system (macos: also Quit from the menu or Dock, and files opened in the Finder)
    ├── app/                      # UI-thread controllers (`on!` connects bridge callbacks): editor/ (view, clips, playback, triggers, calibration), tools, handles (drag existing points),
    │                             #   compare/ (frame building, playback, layers, graph, tele, groups, metrics, encode: frame types/VMAF/worst frames),
    │                             #   clock (real-time playback), jobs (status-bar jobs with cancel, error bar, confirm dialog), view (theatre/pop-out),
    │                             #   history (undo/redo incl. settings), session (autosave, recovery per running copy, recent, per-project position), settings (saved preferences),
    │                             #   setups (saved camera setups), unsaved ("Save changes?", also about a clip being cut), updates_ui (new version banner, "Check now"; installing asks what closing asks), telemetry_ui (GoPro GPS speed, find strokes), lens_ui (straighten: offer after import, switch, slider), thumbs (+ filmstrip), sound_ui (sound during playback),
    │                             #   tracking_ui (incl. track all), autosplit_ui, soundsync_ui, solid_ui (learns rivers in the background), banks_ui (match backgrounds: background job, clicking fixed points), proxies_ui (+ auto build, size limit), report (2-page PDF), export_ui, fonts (adds ui/fonts/symbols.ttf),
    │                             #   leaderboard (filters, perfect runs), project_io (+ locate moved videos, "Open with" files, the example), notes_ui (notes at moments of a run), note_play (the video waits at notes, voices are heard), speed_ui (slow and fast parts, what is dragged along the timelines), note_voice (speaking a note), voice_ui (recording and replaying voice-overs; a replay is a project of its own on screen: use AppState::shown), results_ui (official times), share_ui (share a project, open a shared one),
    │                             #   problem (report text without names or folders, note of the last crash),
    │                             #   end_to_end (tests: the real window without a screen, import to crash recovery, background jobs), by_keyboard (test: shared controls by keyboard), readable (test: contrast of small text)
    ├── updates.rs                # New versions: Velopack for copies from the installer and AppImages (installing closes every running copy, so never with a second one open; an AppImage's updates wait in the user's cache folder, not in /var/tmp), the newest GitHub release for the rest
    ├── engine.rs                 # Coalescing background render worker (editor frame / compare composite, idle prefetch)
    ├── render.rs                 # Composite spec (overlay / side-by-side / top-bottom / grid / pairs, ghosts) → decoded, stabilised, blended frame
    ├── share.rs                  # A project with its videos in one `.paddlecompare` file (a zip): writing it (only the runs, or whole videos) and unpacking one from somebody else safely
    ├── example/                  # The example project in the app: example.paddlecompare and draw.rs (test code), which draws its video (`cargo test make_the_example -- --ignored`)
    ├── solid.rs                  # "Solid boats": learns a clip's river (median of 25 frames + how restless each spot is), finds the boat in a frame as a mask
    ├── camera/                   # How a camera that turns and zooms moved: corners matched between pictures (corners, turn), a path per clip (learn), two clips of one place tied together (link, banks)
    ├── tracking.rs               # Background whole-boat tracker (forwards/backwards, scored keys; bow may leave the frame; uses solid.rs's river when the camera stands still) → hull keyframes, zoom-follow
    ├── sound.rs                  # Sound during playback: decoded ahead, kept in step with the picture; sent to pw-cat on Linux (sound/pipewire.rs), to the sound device through cpal elsewhere (sound/device.rs); sound/spoken.rs plays a voice-over, where the picture follows the voice
    ├── voice.rs                  # Recording a voice-over: voice/recorder.rs writes what a Source hears (voice/pipewire.rs: pw-record on Linux, voice/device.rs: cpal elsewhere, made-up sound in tests), voice/files.rs says where the sound files lie and which may go
    ├── results/                  # Official results: reads a race's results list (pdf.rs and font.rs: a small PDF reader that trusts nothing; page.rs finds the rows and headings on its pages; csv.rs; table.rs: what headings and rows mean; classes.rs: names of classes) and pairs it with the runs (pair.rs: offers nothing, or says what to check, where it is not sure); other people's names are never kept
    ├── audiosync.rs              # Sync by sound: onset curves + best-lag match between two soundtracks
    ├── autosplit.rs              # Motion-activity scan that splits long footage into runs
    ├── model/                    # Non-destructive project data model, timing (pauses, gate-lock, sync 1–3), penalties, calibration, kinematics (smoothed speed), strokes (auto detection), zoom-follow crop path, clicked fixed points (banks), warps between two camera views (warp), wide-angle lenses and moving marks along (lens),
    │                             #   perfect (best parts of several runs added up), cut (a copy with only some clips and the parts of videos they show), coaching (notes at moments, voice-overs, official results), stops (where the video waits; which picture of an export comes when), speed (slow and fast parts)
    ├── overlay/                  # Renderer-agnostic overlay scene (gates, water, trails, telestrator, HUD) for Slint and export
    ├── video/                    # ffmpeg-next decoders (NVDEC on NVIDIA; other cards VAAPI on Linux, Direct3D 11 on Windows, VideoToolbox on macOS; CPU fallback; never NVIDIA through VAAPI: wrong frames after seeks), decoder pool, saved proxy cache, ±60 frame ring buffer,
    │                             #   gpmf (GoPro GPS / accelerometer), gopro (camera and lens angle from the file), straighten (takes out a lens's bend; every reader of pictures but the metrics), frameinfo (I/P/B type and size per frame)
    ├── compositor/               # rayon RGBA alpha-blending, solid boats over the blend, wipe and tile regions, bilinear zoom crops, 2D template-matching stabilization
    ├── metrics/                  # Background PSNR/SSIM worker
    └── export/                   # Offscreen export loop, target (written beside the chosen file, renamed when complete, never over a source video), tiny-skia overlay rasteriser, PNG, H.264+AAC MP4 (slow and fast parts, silent where it is not at real speed, phone size), spoken (a voice-over's sound with the videos under it), GIF, multi-page PDF
```
