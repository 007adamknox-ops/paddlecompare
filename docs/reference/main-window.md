# Main window and toolbar

[← Back to the guide](../README.md)

The toolbar along the top of the window is always visible, whichever tab you are on.

![Toolbar with numbered controls](../images/main-toolbar.png)

| # | Control | What it does |
|---|---|---|
| 1 | **File ▾** | **New project** (`Ctrl+N`), **Open…** (`Ctrl+O`), **Open recent** (each project reopens at the tab, clip and frame you were on), **Open the example project** (three drawn runs to try things out on), **Save** (`Ctrl+S`), **Save as…** (`Ctrl+Shift+S`), **Share** (the project and its videos in [one file](#sharing-a-project)) and **Official times…** (the times from a race's results list [beside your own](leaderboard.md#official-times)). You can also drag a project file onto the window. If there are unsaved changes you are asked to save first. |
| 2 | **View ▾** | **Theatre** (`F`), **Full screen** (`F11`), **Pop-out viewer**, **Light theme** and **Keyboard shortcuts** (`?`). The pop-out viewer opens the comparison in a second window that you can drag to a TV, projector or second monitor. It follows the main window's playhead, layout and drawings. Text size on it is set in Settings. |
| 3 | **Preview ▾** | How the picture is made while you work. Exports always use full quality. **Proxy 540p**, **720p**, **1080p** or **Full resolution**: smaller sizes scrub and play more smoothly. **Build proxies** makes small preview copies of every video so scrubbing is fast; they are kept in a cache and reused next time. They are used at 540p and 720p. **Use the small copies when playback can't keep up** (on by default) does that by itself at 1080p: when too few pictures reach the screen for about two seconds, the preview goes down to 720p and the button says *Preview: 720p (auto)*. Choose a size in the menu to go back; the app then leaves it alone until you close it. How much space they may take is set in [Settings](settings.md#video). **GPU decode** decodes video on the graphics card when it supports the format (NVIDIA cards with their own decoder, others through VAAPI), and falls back to the processor otherwise; turn it off if a video shows errors. |
| 4 | **Save** | Saves the project. The first save asks where to put it. The name always ends in `.json`, and one of the project's own videos is never replaced. |
| 5 | **↶ / ↷** Undo and redo | Undo (`Ctrl+Z`) and redo (`Ctrl+Shift+Z` or `Ctrl+Y`). Works for clip marks, gates, layers, drawings, removed videos and settings changes. |
| 6 | **Clip Editor** tab | Import videos and cut runs into clips. See [Clip Editor](clip-editor.md). |
| 7 | **Overlay & Compare** tab | Compare clips as layers. See [Overlay & Compare](overlay-compare.md). |
| 8 | **Leaderboard / Summary** tab | Table of all runs. See [Leaderboard](leaderboard.md). |
| 9 | **Theatre** | Theatre mode: the current tab's video fills the whole window (see below). |
| 10 | **⚙ Settings** | Opens the Settings page in place of the tabs. See [Settings](settings.md). |
| 11 | **Help ▾** | **About PaddleCompare** (version and author), **Keyboard shortcuts** (`?`), **Look for a new version** and **Report a problem…**. |
| 12 | **?** | Opens the keyboard shortcuts sheet (also the `?` key). See [Keyboard shortcuts](keyboard-shortcuts.md). |

## Status bar

![Status bar with two jobs running](../images/status-bar.png)

The strip along the bottom shows what just happened on the left. On the right is every job running in the background, each with its progress and a **Cancel** button: exports, sharing a project, building proxies, tracking, auto-split, quality measurements, VMAF, sync by sound and downloading a new version of the app. You can keep working while they run. Checking imported videos and writing a report also show here, but cannot be cancelled.

## Banners

Banners appear under the toolbar when something needs your attention.

**Notice banner (blue).** Tells you about something the app did or could not do, for example that it corrected the frame rate of some videos when opening an older project, or that videos are missing. Depending on the message it offers **Save now** (keep the fix), **Locate…** (find moved videos; others in the same new folder are found automatically), **Straighten** (new videos were filmed with a GoPro's wide lens; see [straight pictures from a GoPro](clip-editor.md#straight-pictures-from-a-gopro)) and **Dismiss**.

![Notice banner](../images/banner-notice.png)

**New version banner (blue).** Appears when there is a newer version of the app.

- If you installed the app with its installer, or use the AppImage, **Download** fetches the new version while you carry on. Then **Restart now** closes the app, installs it and opens your project again; it asks first if something is not saved or a video is being exported. If you carry on instead, it is installed the next time you start the app. It never installs while a second copy of the app is open.
- If you installed the RPM on Fedora, there is nothing to download: the new version comes with your next system update. **What's new** opens the web page that says what changed.
- If the app came from another package, or the AppImage is in a folder you may not change, **Download page** opens the web page to get it from.

**Not now** hides the banner until the next start. *Settings → General → New versions* turns it off.

![New version banner](../images/banner-update.png)

**Recovery banner (amber).** If the app closed without saving, the next start offers the work it kept safe. **Restore** brings it back. **Discard** throws it away. The banner comes back at every start until you choose one, so nothing is lost if you carry on without answering. How often this copy is made is set under *Settings → General → Crash-recovery save*.

![Recovery banner](../images/banner-recovery.png)

**Error banner (red).** Says what went wrong, for example a video that cannot be read or a file that could not be saved. Long messages wrap, and can be scrolled. It stays until you click **Dismiss**. **Report…** puts together a text about it that you can send (see [Report a problem](settings.md#report-a-problem)). One about saving or opening a project also goes away once the next save or open works.

**Opening a project.** The app checks every video in the project first and shows *Opening project* meanwhile. **Cancel** keeps the project you had open.

**Unsaved changes.** New, Open, a recent project, dropping a project on the window or closing the window ask **Save**, **Don't save** or **Cancel** when the current project has unsaved work. A clip you are still cutting counts too, from its first mark on. **Save** then saves it as a clip; where In or Out is missing, it reaches to that end of the video. After **Don't save** your work stays until the other project is really open, so you can still change your mind in the file window. Closing the window during an export first asks whether to stop the export.

**Replace "…"?** Appears when you save and the project file was changed after you opened it, in a second PaddleCompare window or on another computer that shares the folder. **Replace** keeps your version and loses those changes. To keep both, choose **Cancel**, then **File ▾ → Save as…** and another name.

**Signing out or shutting down.** With unsaved work, Windows says that PaddleCompare is keeping it from going on. Choose **Cancel** there to go back and save, or carry on: the crash-recovery copy has your work.

## Sharing a project

**File ▾ → Share: project and videos in one file…** makes one `.paddlecompare` file with everything somebody else needs: the videos and all you marked, named and noted.

![The Share project window](../images/share-dialog.png)

| Choice | What it does |
|---|---|
| **Only the runs in Overlay & Compare** | Leaves out the other clips. Shown when some clips are not compared. |
| **Whole original videos** | Off: only the runs go in, with a second to spare at each end, up to 1920 pixels wide and with their sound. That is small enough to send. On: the videos go in as they are, with all you filmed. Choose it to compare video quality, or to keep the speed from a GoPro's GPS, which the small form does not have. |

Making the file runs in the background, with its progress and a **Cancel** button in the status bar. Your own project and videos stay as they are.

Whoever gets the file double-clicks it, drops it on the window or uses **File ▾ → Open…**. The app unpacks it into a folder with the same name beside it, and opens the project there. Opening the same file again opens that copy, with whatever was changed in it since. It needs PaddleCompare 0.1.2 or newer, or 0.2.0 if there are notes, voice-overs or official times in it. Notes with a voice, a freeze or a time of their own need 0.2.1.

Paddlers' names and your notes are in the file. Your folders are not.

## Theatre mode

Press **F** or click **Theatre**. The video of the tab you were on fills the window, with the HUD and all overlays. **F11**, or **Full screen** in the bar, gives it the whole screen.

- **Playback bar:** move the pointer to the bottom edge. The bar stays while the pointer or an open menu is on it, and goes about a second later.
- **Draw** in the bar (Overlay & Compare) brings up all [drawing tools](overlay-compare.md#draw) at the right edge: shapes, colours, show or hide, on all clips, undo and clear. Their keys (`Q W E R T Y U M`) bring them up too. They stay while you draw and play. **Draw** or **Esc** puts them away.
- **A** writes a note here too, and draws in it.
- **Esc** or **F** goes back.

![Theatre mode showing two overlaid runs with HUD, gates and track lines](../images/theatre.jpg)

## Zooming and panning any video

This works in both tabs, in theatre mode and in the pop-out viewer:

- **Mouse wheel**: zoom in or out around the pointer.
- **Middle- or right-drag**: pan. **Left-drag** also pans when no drawing tool is selected.
- **Double-click**, the **Fit** button (shown while zoomed), or `Ctrl+0`: back to the whole picture.
- `+` and `−`: zoom in and out around the centre.

Over the timeline the wheel [zooms the timeline](overlay-compare.md#a-closer-look-at-the-timeline) instead.

Zooming only changes your view. It never changes the video, the marks or the export.

## Drag and drop

Drop video files onto the window to import them. Drop a `.json` project or a shared `.paddlecompare` file to open it. Drop a results list, a `.pdf` or `.csv` file, to add [official times](leaderboard.md#official-times).

You can also open them from the file manager: right-click a video or a project and choose *Open with → PaddleCompare*, or double-click a `.vcproj.json` project or a `.paddlecompare` file (after installing the RPM). If you added the app with `packaging/install.sh` instead, only projects open this way; drag videos onto the window. On a Mac, *Open With* in the Finder works for both. On Windows and on a Mac, a double-click opens a `.paddlecompare` file.
