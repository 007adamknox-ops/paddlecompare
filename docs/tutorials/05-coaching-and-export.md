# Tutorial 5: Coach with drawings, notes and your voice, then export

[← Back to the guide](../README.md) · Previous: [Track the boat](04-track-boat-speed-pitch.md) · Next: [Compression inspection →](06-compression-inspection.md)

**You will:** draw lines, arrows, circles, angles and text on the video, write notes at the moments they are about, slow down the part that matters, talk a paddler through the runs, show the boat's path with ghosts, and export stills, videos, a GIF and a PDF report to send to paddlers.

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
   - **Text** (`U`): type your text in the box that appears beside the tools, then click on the video where it should go.
   - **Arc** (`I`): click where it starts, click where it ends, then move the pointer to bend it and click again. It has an arrow at its end, for example for the line round a gate.
   - **Distance** (`M`): drag between two points. Shows metres when the spot is calibrated.
3. Press `Esc` to put the pen down.

**↶ Undo** removes the last drawing and **✕ Clear** removes them all. **◉ Show** hides and shows them without deleting.

In side by side, top/bottom, grid and pairs layouts, **⧉ All clips** copies a drawing made on one run to every run in the same place, which is handy for showing the same line on each paddler. Turn it off to annotate one run only.

![Drawings copied to both runs in side by side](../images/side-by-side-telestrator.jpg)

Drawings are kept with the project and appear in every export.

## 2. Write notes at the moments that matter

A drawing stays on the picture. A **note** belongs to one moment of one run and shows for a few seconds when the run gets there. You can write it, speak it, draw in it, or do all of that.

![Writing a note about one of three runs](../images/note-writing.jpg)

1. Go to the moment, for example a late stroke before gate 3, and press `A`.
2. With more than one run on screen, click the paddler the note is about.
3. Type what you see, such as *late on the left stroke*, and click **Save note** or press `Ctrl+Enter`. `Enter` begins a new line.

To write in more than one place, click **+ Text**. Every text has a size and a place of its own.

To say it instead, click **● Record voice** in the same field, speak, and click **■ Stop**.

To draw in the note, pick an arrow, circle or another shape in the same field and draw on the video. It shows only with this note, and is drawn again before the paddler's eyes. **Drawing** in the field makes that slower or faster, or shows all of it **At once**. Drawings you make while no note is open stay on the picture, as in step 1.

Does the text cover the boat? Drag it somewhere else on the video. **Text** in the field makes it larger or smaller for this note, and **Text size of notes** on the **Coach** page for all.

**Video: Freezes** makes the video wait at that picture while the note shows or your voice is heard, and then go on by itself. With **Keeps playing** the run goes on meanwhile. The app works out how long a note needs; type your own seconds in **Shows for** if you want more time to talk about it.

All notes are listed on the **Coach** page. Click one to go there, or step through them with `,` and `.`. To move one to another moment, drag its dot on the timeline. The dot has the colour of its note in the list. While you drag the playhead, each note shows for as long as it lasts. They also show in videos you export, in the PDF report, and in a project you share.

## 3. Slow down the part that matters

1. Go to where it gets interesting, for example just before the gate.
2. Pick a speed in **Slow part ▾** under the video, such as *½×* or *1/10×*.
3. Drag the ends of the blue band on the timeline to where the part begins and ends.

Is it hard to grab? Turn the mouse wheel over the timeline, or click **+** under it, to zoom in. **All** shows the whole timeline again.

All runs slow down together there, while the clock keeps the real race time. With *2×* or *4×* you hurry through a part instead. Exports have the parts in them too. For a whole video in slow motion, pick the speed under **Slow part ▾ → All of the runs**. More about it: [Slow and fast parts](../reference/overlay-compare.md#slow-and-fast-parts).

## 4. Talk a paddler through it

A **voice-over** keeps your voice together with everything the picture does while you speak.

![Notes and voice-overs on the Coach page](../images/panel-coach.png)

1. On the **Coach** page, click **Record**. Wait until the time starts to run.
2. Speak, and use the comparison as you would with the paddler beside you: play, pause, go back, play slowly, draw a line. The bar beside the time shows how loud you are.
3. Click **Stop**.
4. Click **▶ Play** to hear it. The picture, the drawings and your voice come back just as they were.
5. Click **Export video…** for a video to send, or **For phones…** for a small one.

Drawings made while you record belong to the recording: they appear stroke by stroke when it is played, and do not stay on the comparison. More about it: [Voice-over](../reference/overlay-compare.md#voice-over).

## 5. Show the boat's path with ghosts

In the tool row pick **Layout** and click **⁂ Ghosts**. Faint copies of earlier frames trail behind each boat, like a strobe photo. Set how many copies (**×**) and how many frames apart (**every … frames**).

![Ghosts](../images/ghosts.jpg)

## 6. Pick what to export

Exports use what you see: the layout, layers, overlays, HUD, notes and drawings. Set the view up first, then:

- To export only part of the comparison, move the playhead to the start and click **[ In** on the **Export** page, then to the end and click **Out ]**. The label shows the range; **✕** goes back to the whole comparison.

- For a phone or a social network, pick a **Shape** on the **Export** page, such as *9:16 (phone)*. What does not fit gets black bars. To fill it, give the runs an upright shape too: the list in the tool row's **Layout** group does it for all of them.

## 7. Export

All export buttons are on the **Export** page of the left-hand panel. Each asks where to save the file.

| Button | What you get |
|---|---|
| **Still (PNG)…** | The current frame as a picture. |
| **Video (MP4)…** | The comparison as a full-quality H.264 video with sound. Slow parts are in it; there the video itself is silent, and voice notes are still heard. |
| **For phones (MP4)…** | A small 720p video for WhatsApp, Instagram or email. |
| **GIF…** | A short animated GIF. Keep the In / Out range short. Needs the `ffmpeg` program. |
| **Report (PDF)…** | A report with a still, split times and speed graphs, and the notes of each run. |
| **Batch: comparison + each layer…** | Pick a folder. The comparison and each layer on its own are exported as separate videos, one after another. |

**Sound in exported videos** on the same page follows the sound button **🔊** under the video. Switch it off and your videos have no sound at all. Below it you set how loud the videos and the voices are: drag **Video sound** all the way to the left to hear only yourself.

While an export runs, the status bar at the bottom shows its progress and a **Cancel** button, and you can keep working. Exports always use the original full-quality video, whatever the preview quality is set to.

## 8. Show it on a TV

- **View ▾ → Pop-out viewer** opens the comparison in its own window. Drag it to the TV or projector and make it full screen; keep working in the main window. Text and line size on it are in *Settings → Pop-out viewer text and lines*.
- **Theatre mode** (`F`) fills the main window with the video. Move the pointer to the bottom edge and click **Draw** for the drawing tools.
- **View ▾ → Light theme** makes the panels easier to read on a projector in a bright room.

---

Next: [Inspect video compression →](06-compression-inspection.md)
