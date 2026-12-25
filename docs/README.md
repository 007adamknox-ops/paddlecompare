# PaddleCompare — User Guide

PaddleCompare is a desktop app for Linux, Windows and macOS that puts several videos on top of, or next to, each other so you can compare them frame by frame. It was built for two jobs:

- **Kayak slalom and wildwater coaching.** Cut runs out of long camera files, line them up at the start (or any gate), time the splits, add slalom penalties, track the boat, measure its speed and hull pitch, draw on the video and export the result.
- **Video compression checks.** Lay two or more encodes of the same footage over each other and inspect them with a wipe, a loupe, difference/heatmap blending and PSNR / SSIM / VMAF scores.

Every edit is **non-destructive**: your video files are never changed. A project is a small `.json` file that remembers where the videos are and what you marked in them.

![The Clip Editor with gates, river features and a tracked boat](images/clip-editor.jpg)

## How the app is laid out

The window has one toolbar, three tabs and a status bar that shows background jobs. You normally work left to right:

| Tab | What you do there |
|---|---|
| **Clip Editor** | Import videos, cut each run into a clip, mark sync points, gates, penalties and strokes, write notes at moments of the run, track the boat and calibrate distances. |
| **Overlay & Compare** | Stack clips as layers, line them up, play them together, draw on them, talk over them, inspect quality and export. |
| **Leaderboard / Summary** | A sortable table of every run with split times, penalties, official times, speeds and stroke rate, plus CSV export. |

## Reference: every control, numbered

Each page has a screenshot with numbered markers and a table saying what each number does.

1. [Main window and toolbar](reference/main-window.md): toolbar and menus, status bar, banners, theatre mode, pop-out viewer
2. [Clip Editor](reference/clip-editor.md): bins, video, timeline, and the Clip, Course, Boat and Zoom pages
3. [Overlay & Compare](reference/overlay-compare.md): the Layers, Sync, Quality, Export and Coach pages, the tool row and graphs
4. [Leaderboard / Summary](reference/leaderboard.md)
5. [Settings](reference/settings.md)
6. [Keyboard shortcuts](reference/keyboard-shortcuts.md)

## Tutorials

Step-by-step guides. Each one builds on the one before, but they can also be read on their own.

1. [Getting started: import a video and cut your first clips](tutorials/01-getting-started.md)
2. [Compare two runs](tutorials/02-compare-two-runs.md)
3. [Split times, penalties and the leaderboard](tutorials/03-split-times-and-penalties.md)
4. [Track the boat and measure speed and pitch](tutorials/04-track-boat-speed-pitch.md)
5. [Coach with drawings, notes and your voice, then export](tutorials/05-coaching-and-export.md)
6. [Inspect video compression](tutorials/06-compression-inspection.md)

## Quick start (5 minutes)

1. **Import videos…** in the Clip Editor (or drag video files onto the window).
2. Click a video in **Source Videos**, play to the start of a run and press **I**, then to the end and press **O**. Press **G** on the moment you want runs lined up on, for example the bow crossing the start line.
3. Type a name and click **Save clip**. Repeat for each run.
4. Open **Overlay & Compare**, pick a clip on the **Layers** page and click **Add**, then add a second one.
5. Press **Space** to play. The runs are lined up at their sync point (`t = 0`).
6. Press **Ctrl+S** (on a Mac **⌘S**) or click **Save** on the toolbar to keep the project.

Nothing filmed yet? **File ▾ → Open the example project** has three runs that are already cut, tracked and timed.

## Where things are stored

| What | Where |
|---|---|
| Your project | The `.json` file you save. It holds where the videos are, not copies of them. |
| Settings | `~/.config/paddlecompare/settings.json` |
| Recent projects list | `~/.config/paddlecompare/recent.json` |
| Crash-recovery copy of unsaved work | `~/.local/share/paddlecompare/recovery.json` (`recovered-….json` while it waits for *Restore* or *Discard*). A second copy of the app running at the same time uses `recovery-2.json`, and so on. |
| Sound of voice-overs in a project that is not saved yet. What nothing needs any more goes after a week | `~/.local/share/paddlecompare/voice-overs/` |
| Saved camera setups | `~/.local/share/paddlecompare/setups/` |
| Where you were in each project (tab, clip, frame) | `~/.local/share/paddlecompare/positions.json` |
| Video of the example project | `~/.local/share/paddlecompare/example/` |
| What went wrong at the last crash, for *Report a problem* | `~/.local/share/paddlecompare/last-crash.txt` |
| Proxy (preview) files | `~/.cache/paddlecompare/proxies/` |

The folders above are those on Linux. On Windows, look in `%APPDATA%\paddlecompare`, and for the proxy files in `%LOCALAPPDATA%\paddlecompare-cache`. On a Mac, look in `~/Library/Application Support/paddlecompare`, and for the proxy files in `~/Library/Caches/paddlecompare`.

**Removing the app.** On Windows, uninstalling it also deletes the proxy files. Everywhere else, delete the proxy folder yourself: it can take up to 20 GB. Your projects, settings, camera setups and recovered work are never deleted with the app.

Until December 2026 the app was called rust_video_comp. The first start under the new name renames its old folders, so settings, camera setups and unsaved work carry over.

A project that sits beside its videos, or in a folder above them, can be moved or copied together with them, for example to a USB stick: it also remembers where the videos are relative to itself. To send one to somebody, use **File ▾ → Share**, which puts it into [one file](reference/main-window.md#sharing-a-project).

If you move only the videos, opening the project shows a banner with **Locate…**. Find one moved file and the others in the same new folder are found for you.

## Requirements

- Fedora Linux 45 with the RPM, any recent Linux (Ubuntu 22.04, Debian 12, Fedora 36 or newer) with the AppImage, Windows, or macOS 12 or newer. All but the RPM have FFmpeg in them.
- Exporting **GIF** and running **VMAF** need the `ffmpeg` command-line program. It comes with the app, or is installed with the RPM. On Linux, sound during playback needs `pw-cat` (package `pipewire-utils` on Fedora, `pipewire-bin` on Debian and Ubuntu; most desktops have it).
- A graphics card that decodes video (on Linux: NVIDIA with its driver, or one that supports VAAPI; in the AppImage VAAPI needs libva 2.21 or newer) is optional. Without one the app draws and decodes on the processor and starts with a 720p preview. Turn off **Preview ▾ → GPU decode** if videos fail to play.

---

*The screenshots were taken from the app itself, using two real wildwater runs and test videos drawn for this guide. The numbered markers were added afterwards.*
