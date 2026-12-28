# Tutorial 1: Getting started — import a video and cut your first clips

[← Back to the guide](../README.md) · Next: [Compare two runs →](02-compare-two-runs.md)

**You will:** import camera files, cut each run into a clip, give it a paddler name and a sync point, and save the project.

**You need:** one or more video files of runs filmed from the same spot (a fixed camera works best).

![The Clip Editor](../images/clip-editor.jpg)

> **Just looking?** Choose **File ▾ → Open the example project**. It has three drawn runs that are already cut, tracked and timed, so you can try every tab before you import anything of your own.

## 1. Import the videos

1. Open the **Clip Editor** tab.
2. Click **Import videos…** (top left) and choose your files. You can also drag them from the file manager onto the window.
3. Each video appears in **Source Videos** with a thumbnail, its size, frame rate and length.

> **Tip: smooth scrubbing.** Large 4K or high-bitrate files can be slow to step through. Choose a smaller size in the toolbar's **Preview ▾** menu (for example *Proxy 720p*), or pick **Build proxies** there once to make small preview copies of every video. If playback can't keep up, the app goes over to those copies by itself. Exports still use the full-quality originals.

## 2. Find the run

1. Click a video in **Source Videos**. It shows in the video area.
2. Play with **Space**, or shuttle with **J / K / L** (press **L** twice to go faster). Step frame by frame with **←** and **→**; hold **Shift** to jump 10 frames.
3. Click or drag on the **timeline** under the video to jump. The **filmstrip** of thumbnails above it helps you spot where the boat is. In a long video, turn the mouse wheel over the timeline to zoom in.

> **Long recording with several paddlers?** Click **Auto-split runs**. The app looks for motion and makes a clip for each run. Check each clip afterwards and adjust its In and Out.

## 3. Mark In, Out and the sync point

On the right, in **New Clip**:

1. Go to a moment just before the run starts and press **I** (or **Set [I]**). That is the clip's first frame.
2. Go to just after the run and press **O** (or **Set [O]**). That is the last frame.
3. Go to the moment you want every run lined up on and press **G** (or **Set [G]**). This is **Sync 1**, also called `t = 0`. Good choices:
   - the bow crossing the start line,
   - the start beep or the paddler's first stroke,
   - for wildwater, a feature every paddler passes.

The timeline shows the marks: green for In, red for Out, blue for sync. **Go** next to each mark jumps back to it.

> **Sync on a line on the water.** For the most accurate line-up, draw an alignment **Line** across the water ([tutorial 3](03-split-times-and-penalties.md)), record each run's bow crossing with **● Here**, then press **⇄ Sync**. Every run's `t = 0` is then the moment its bow touched that line.

## 4. Fill in the run details

1. Type a **clip name** at the top of the **Clip** page on the right (for example *Sarah – Run 2*).
2. Under **Run Metadata**, fill in **Paddler**, **Discipline** and **Boat class**. The boat class sets the boat length used later for speed calibration.
3. Add **Notes** if useful (water level, wind).

## 5. Save the clip

Click **Save clip**. The clip appears in **Extracted Clips** on the left with its paddler and length.

To cut the next run from the same video, click **New** (the paddler details are kept), then repeat steps 3 to 5. To cut from another video, click it in **Source Videos** first.

To change a clip later, click it in **Extracted Clips**. The panel title becomes **Edit Clip (changes apply live)**, and anything you change is saved to the clip straight away.

## 6. Save the project

Press `Ctrl+S` or click **Save** on the toolbar and choose a name, for example `training-2026-12-16.json`. The project stores the paths to your videos and every mark, not copies of the video, so it stays small.

Next time, use **File ▾ → Open recent** to reopen it. The app reopens at the tab, clip and frame you were on.

> **For somebody else?** **File ▾ → Share** puts the project and its videos into one file to send. See [Sharing a project](../reference/main-window.md#sharing-a-project).

> If the app ever closes without saving, the next start shows an amber banner with **Restore** to bring the unsaved work back.

---

Next: [Compare two runs →](02-compare-two-runs.md)
