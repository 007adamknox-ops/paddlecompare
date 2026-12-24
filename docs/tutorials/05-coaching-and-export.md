# Tutorial 5: Coach with drawings, then export

[← Back to the guide](../README.md) · Previous: [Track the boat](04-track-boat-speed-pitch.md) · Next: [Compression inspection →](06-compression-inspection.md)

**You will:** draw lines, arrows, circles, angles and notes on the video, show the boat's path with ghosts, and export stills, videos, a GIF and a one-page PDF report to send to paddlers.

**You need:** a comparison with at least one layer ([tutorial 2](02-compare-two-runs.md)).

## 1. Draw on the video

The drawing tools are in the **Draw** group of the tool row, above the video in **Overlay & Compare**.

![Draw tools](../images/strip-draw.png)

1. Pick a colour on the right of the tools (yellow, red, blue or white).
2. Pick a tool and draw on the video:
   - **Line** (`Q`): drag.
   - **Point** (`W`): click.
   - **Arrow** (`E`): drag from tail to head, for example to show where the boat should go.
   - **Pen** (`R`): drag to draw freehand.
   - **Circle** (`T`): drag from the centre outwards, for example round a wave or a rock.
   - **Angle** (`Y`): click one arm, then the vertex, then the other arm. The angle is written at the vertex; use it for paddle shaft, trunk lean or boat angle.
   - **Text** (`U`): type your note in the box that appears beside the tools, then click on the video where it should go.
   - **Distance** (`M`): drag between two points. Shows metres when the spot is calibrated.
3. Press `Esc` to put the pen down.

**↶ Undo** removes the last drawing and **✕ Clear** removes them all. **◉ Show** hides and shows them without deleting.

In side by side, top/bottom, grid and pairs layouts, **⧉ All clips** copies a drawing made on one run to every run in the same place, which is handy for showing the same line on each paddler. Turn it off to annotate one run only.

![Drawings copied to both runs in side by side](../images/side-by-side-telestrator.jpg)

Drawings are kept with the project and appear in every export.

## 2. Show the boat's path with ghosts

In the tool row pick **Layout** and click **⁂ Ghosts**. Faint copies of earlier frames trail behind each boat, like a strobe photo. Set how many copies (**×**) and how many frames apart (**every … frames**).

![Ghosts](../images/ghosts.jpg)

## 3. Pick what to export

Exports use what you see: the layout, layers, overlays, HUD and drawings. Set the view up first, then:

- To export only part of the comparison, move the playhead to the start and click **[ In** on the **Export** page, then to the end and click **Out ]**. The label shows the range; **✕** goes back to the whole comparison.

## 4. Export

All export buttons are on the **Export** page of the left-hand panel. Each asks where to save the file.

| Button | What you get |
|---|---|
| **Still (PNG)…** | The current frame as a picture. |
| **Video (MP4)…** | The comparison as a full-quality H.264 video with sound. Choose **1×**, **½×** or **¼×** first for normal speed or slow motion; slow motion keeps the sound, slowed to the same pitch. |
| **For phones (MP4)…** | A small 720p video for WhatsApp, Instagram or email. |
| **GIF…** | A short animated GIF. Keep the In / Out range short. Needs the `ffmpeg` program. |
| **Report (PDF)…** | A one-page report with stills, split times and speed graphs for each run. |
| **Batch: comparison + each layer…** | Pick a folder. The comparison and each layer on its own are exported as separate videos, one after another. |

While an export runs, the status bar at the bottom shows its progress and a **Cancel** button, and you can keep working. Exports always use the original full-quality video, whatever the preview quality is set to.

## 5. Show it on a TV

- **View ▾ → Pop-out viewer** opens the comparison in its own window. Drag it to the TV or projector and make it full screen; keep working in the main window. Text and line size on it are in *Settings → Pop-out viewer text and lines*.
- **Theatre mode** (`F`) fills the main window with the video.
- **View ▾ → Light theme** makes the panels easier to read on a projector in a bright room.

---

Next: [Inspect video compression →](06-compression-inspection.md)
