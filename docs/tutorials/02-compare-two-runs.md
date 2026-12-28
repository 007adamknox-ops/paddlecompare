# Tutorial 2: Compare two runs

[← Back to the guide](../README.md) · Previous: [Getting started](01-getting-started.md) · Next: [Split times and penalties →](03-split-times-and-penalties.md)

**You will:** put two runs on top of each other, line them up, play them together and switch between overlay and side-by-side views.

**You need:** at least two clips with a Sync 1 point ([tutorial 1](01-getting-started.md)).

![Overlay & Compare with two runs overlaid](../images/overlay-compare.jpg)

## 1. Add the clips as layers

1. Open the **Overlay & Compare** tab.
2. On the **Layers** page, choose a clip in the drop-down and click **Add**. It becomes the base layer (marked **▣**), shown at full opacity.
3. Choose a second clip and click **Add**. It is drawn on top at 50 % opacity, so you see both boats.

The top of the list is the backdrop. To change the order, drag a layer by its **⠿** handle, or use **▲ ▼**.

## 2. Line them up

Both clips are lined up on **Sync 1**: at `t = 0` both are at their sync frame. Click **t = 0** under the video to jump there.

If the line-up is a frame or two out, nudge the top layer with **−1** / **+1** on its card. The card shows the offset.

Other ways to line runs up, on the **Sync** page:

- **Align on Sync 2 / Sync 3**: line up on a mid-course gate or the finish instead, to compare the second half of the runs. Every layer needs that sync point.
- **♪ Sync by sound**: when the runs were filmed by different cameras, the app finds a sound both recorded (a start beep, clap or whistle) and sets the offsets. **Undo** puts them back.

## 3. Play and step

- **Space** plays and pauses, **← / →** step one frame, **J / K / L** shuttle.
- The speed box next to **t = 0** slows playback to 0.5×, 0.25× or 0.1×. The videos are silent then. **🔊** mutes them at normal speed too. To slow down only one part, use [**Slow part ▾**](05-coaching-and-export.md#3-slow-down-the-part-that-matters).
- To study one gate, move there and choose **Loop ▾ → Section between the gates around here**. The two runs play that part over and over until you press **B**.
- Drag on the timeline to scrub.

The **HUD** in the top-left corner shows the race clock and one line per paddler in their colour: time since the start gate, the last split, the gap to the first layer and the stroke rate (once gates and strokes are marked; see the next tutorials).

## 4. Adjust what you see

- **Opacity** slider on each layer card: make a layer more or less see-through. With three or more layers the app shares the picture evenly (100, 50, 33 %) until you move a slider; **Even opacity** brings that back.
- **Solid boats** above the cards shows every boat at full strength and blends only the river (it is on in the picture at the top of this page). Best for three or more runs from the same camera spot; see [Solid boats](../reference/overlay-compare.md#solid-boats).
- **Match backgrounds** lines the runs up by the bank, trees and rocks when the camera turned or zoomed to follow the boat; see [Match backgrounds](../reference/overlay-compare.md#match-backgrounds).
- **☑** on the card hides a layer without removing it.
- The coloured **●** picks the layer's colour for its HUD line, track line and graph.
- Blend mode **Difference** shows only what differs between the layers; useful to see exactly where two boats diverge.

## 5. Try the other layouts

In the tool row above the video, pick **Layout**:

- **◫ Side by side** puts each run in its own column, still in sync.
- **⬓ Top / bottom** stacks them in rows.
- **⊞ Grid** fits three or more runs.
- **⧉⧉ Pairs** overlays the first run with each of the others in turn, two boats per picture. Good for three runs; see [Pairs](../reference/overlay-compare.md#pairs).

![Side by side](../images/side-by-side-telestrator.jpg)

The list beside the layouts gives all runs one picture shape, such as a square or 3:4, so that more of each boat fits beside the others. Each run follows its own boat once it is [tracked](04-track-boat-speed-pitch.md); see [Picture shapes](../reference/overlay-compare.md#picture-shapes).

Go back with **▣ Overlay**.

## 6. Watch it big

- **F** (or **Theatre** on the toolbar) fills the window with the video. Move the pointer to the bottom edge for the controls. **Draw** among them brings up the drawing tools; **Esc** goes back.
- **View ▾ → Pop-out viewer** opens the comparison in its own window for a TV or second screen, while you keep the controls on your laptop.

![Theatre mode](../images/theatre.jpg)

## 7. Save the line-up as a group

To come back to the same set of runs later, type a name in **Groups** at the bottom of the **Layers** page (for example *Morning session*) and click **New**. Later, pick the group and click **Load** to bring back its clips as layers. A group can also filter the [leaderboard](../reference/leaderboard.md).

---

Next: [Split times, penalties and the leaderboard →](03-split-times-and-penalties.md)
