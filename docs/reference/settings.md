# Settings

[← Back to the guide](../README.md)

Open with **⚙ Settings** on the toolbar. Changes apply straight away and are kept for next time. Settings changes can be undone with `Ctrl+Z` like any other edit.

![Settings page with numbered controls](../images/settings.png)

| # | Setting | What it does |
|---|---|---|
| 1 | **Reset to defaults** | Puts every setting on this page back to how it started. Video options stay as they are. |
| 2 | **Done** | Closes the Settings page and goes back to the tabs. |

### About

At the top of the page: the app's logo, name, version and author, whether there is a newer version, and the toolkit its window is drawn with. **Help ▾ → About PaddleCompare** on the toolbar comes here too.

### Sound

| # | Setting | What it does |
|---|---|---|
| 3 | **Volume**: **Video sound** · **Voice** | How loud the videos are, and how loud voice notes and voice-overs are. All the way to the left is *mute*. Both count while playing and in videos you export. The same two sliders are on the **Coach** and **Export** pages of Overlay & Compare. |

### Appearance

| # | Setting | What it does |
|---|---|---|
| 4 | **Light theme** | Light panels for bright rooms and projectors. The video, theatre mode and the pop-out viewer stay dark. |
| 5 | **Pop-out viewer text and lines** | Size of the HUD, labels and lines on the second-screen / TV viewer (1× to 3×). |

### Bow & stern points (Clip Editor)

| # | Setting | What it does |
|---|---|---|
| 6 | **Older points opacity** | While placing points, how strongly the points on other frames show. 0 % hides them. |
| 7 | **Point size** | Size of the bow and stern squares. |
| 8 | **Clean view: only this frame's points** | While placing points, hide the other frames' points and the track line completely. Same as the **◻ Clean view** button on the Bow & Stern tool. |
| 9 | **Track line in the Clip Editor** | The red line through the middle of the boat along its track. |
| 10 | **Border for points off the picture** | Room around the picture for clicking a bow or stern that has left the frame (0–30 %). |
| 11 | **Frames to step after the stern** | How many frames the playhead moves after each bow & stern pair. Also the spacing of auto-tracked keys. |

### Overlay & Compare display

These are the starting values of the matching toggles in the Overlay & Compare tab.

| # | Setting | What it does |
|---|---|---|
| 12 | **Track line** | The line each tracked boat has travelled, in its layer colour. |
| 13 | **Hull pitch meter** | The bow-to-stern arrow and its angle. |
| 14 | **Sync & alignment markers** | The purple sync lines and points. Hiding them keeps every run synced. |
| 15 | **Split gates** | Show the timing gates. |
| 16 | **River features** | Show currents, eddies, wave trains and apexes. |
| 17 | **Split-time HUD** | Show the race clock panel. |
| 18 | **Notes** | Show the notes at moments of the runs when a run gets there, with their voices and freezes. |
| 19 | **Text size of notes** | How large the text of notes is over the video and in exports: small, medium, large or very large. A note can have a size of its own, see [the note field](overlay-compare.md#the-note-field). |
| 20 | **Copy drawings to every clip** | In side by side, top/bottom, grid and pairs, a drawing made in one tile shows in all of them. |
| 21 | **Runs of different picture shapes** | In side by side, top/bottom and grid: *Keep each shape, with dark bars*, or *All get the lowest layer's shape*. A shape picked in Overlay & Compare goes first. See [Picture shapes](overlay-compare.md#picture-shapes). |
| 22 | **Line thickness** | Thickness of all overlay lines, on screen and in exports. |
| 23 | **Opacity of newly added layers** | The opacity a layer gets when you add it. The bottom layer is always 100 %. At 50 % a third or later layer gets an even share by itself (33 %, 25 %…). |

### Zoom follow

Starting values for new zoom paths (each clip's own values are set in the Clip Editor).

| # | Setting | What it does |
|---|---|---|
| 24 | **Boat fills** | Share of the view the boat spans in *Keep boat size* mode. |
| 25 | **Smoothing** | Seconds of the track averaged so the zoom glides instead of shaking with every stroke. |

### Video

| # | Setting | What it does |
|---|---|---|
| 26 | **Preview quality** | Same as the toolbar's **Preview ▾** menu: 540p, 720p, 1080p or full resolution while you work. Exports always use full quality. |
| 27 | **GPU decoding** | Same as **GPU decode** in the toolbar's **Preview ▾** menu. Files the card can't decode still use the processor. If the card can't decode video at all, a note says so when you first open a video, and everything keeps working on the processor. NVIDIA cards need the package `xorg-x11-drv-nvidia-cuda-libs` (part of the NVIDIA driver from RPM Fusion): install it, then turn this setting off and on again. |
| 28 | **Draw the window with** | *Automatic* uses the graphics card when there is one, and the processor otherwise. Choose one yourself if the window draws slowly or wrongly. Takes effect the next time the app starts. |
| 29 | **Build proxies after importing** | Make the small preview files in the background as soon as videos are imported, for smooth scrubbing. The graphics card helps when it can, whether or not **GPU decoding** is on. |
| 30 | **Space for proxy files** · **Clear** | The most disk space the small preview files may take (20 GB by default). Over the limit, the ones unused for longest are deleted. Those of the open project always stay. The line underneath shows what they take now. **Clear** deletes them all; your videos are not touched. |

### General

| # | Setting | What it does |
|---|---|---|
| 31 | **Crash-recovery save** | How often unsaved work is copied somewhere safe in case the app closes unexpectedly: Off, every 1, 2, 5 or 10 minutes (every minute by default). |
| 32 | **Recent projects · Clear list** | Empties the **File ▾ → Open recent** list. |
| 33 | **New versions** · **Check now** | With **At the start** ticked (it is by default), the app asks GitHub once at each start whether there is a newer version, and shows a [banner](main-window.md#banners) if there is. GitHub sees no more than when you open one of its web pages, nothing about your videos, and nothing is downloaded or installed unasked. Untick it and the app only asks when you click **Check now**. |

### Report a problem

**Report a problem…** under *About* or in the toolbar's **Help ▾** menu, or **Report…** on an error message, puts together a text to send: the version of the app, your system, processor, memory and graphics card, a few settings, the sizes of the videos, the last error messages and the last crash, if there was one in the past two weeks. Write above it what you did and what went wrong.

![The Report a problem window](../images/report-problem.png)

Names of paddlers, clips, videos and folders are left out before you see it. Read it all the same, and change or delete what you like. The app sends nothing by itself.

**Copy text** copies it, for a message or an email. **Open GitHub page** opens the page for problems in your browser with the text filled in. You need a free GitHub account, and everyone can read what you post there.

### If the settings cannot be read

The app starts with the defaults, says so in a red bar, and keeps the unreadable file beside the new one as `settings-damaged.json`.
