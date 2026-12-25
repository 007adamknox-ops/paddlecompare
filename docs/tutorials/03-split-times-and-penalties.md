# Tutorial 3: Split times, penalties and the leaderboard

[← Back to the guide](../README.md) · Previous: [Compare two runs](02-compare-two-runs.md) · Next: [Track the boat →](04-track-boat-speed-pitch.md)

**You will:** draw start, split and finish gates on the water, record when each run crossed them, add slalom penalties, simulate 2 s penalty pauses and read the results on the leaderboard.

**You need:** clips filmed from the same fixed camera spot ([tutorial 1](01-getting-started.md)).

## 1. Draw the gates

Gates belong to the camera spot, not to one clip, so you draw them once.

1. In the **Clip Editor**, select any clip from that camera.
2. Open the **Course** page on the right. At the bottom, check that **Save to** says *Global tripod setup*. (Choose *This clip only (camera moved)* only for a clip filmed from a different position.)
3. Click **‖ Split Gates** (key `3`). A **Next gate** row appears with **Gate 1 · Start** selected.
4. Drag a line across the course where the start is. Use a fixed reference you can see in every run: a gate pole, a rock, a tree on the bank.
5. The next gate is now a **Split**. Drag one line per split, in course order.
6. Click **Finish** and drag the finish line.
7. Press `Esc` or `0` to put the tool down.

Each gate appears as a row in the panel (green bar = start, yellow = split, red = finish). Click a name to rename it.

![The Course page with three gates](../images/panel-course.png)

*Number 14 is the tools, 15 the kind of gate you draw next and 17 the three gate rows.*

## 2. Enter the distances (optional)

In each split and finish row, type the distance in metres from the previous gate in the **+ … m** box. With distances the app can give an average speed for each section even without tracking the boat.

## 3. Record each run's crossings

For every clip:

1. Select the clip in **Extracted Clips**.
2. Step to the frame where the bow crosses the start gate and click **● Here** on the start gate's row.
3. Do the same for each split and the finish.

The row then shows the frame and the split time (for example *f127 · +2.11s*), and a yellow tick appears on the timeline.

> **Faster: let the boat track do it.** Once a clip has a bow & stern track ([tutorial 4](04-track-boat-speed-pitch.md)), click **⟳ Auto-detect crossings from bow track** and every gate and marker crossing is filled in.

To fix a wrong crossing, go to the right frame and press **● Here** again, or clear it with **⌫**.

## 4. Add penalties

On the **Clip** page, under **Run Metadata**:

1. Set the **Gate** number.
2. Click **+2 touch** for a touch or **+50 miss** for a missed gate. The gate number moves on by one, ready for the next gate.
3. Each penalty shows as a chip, for example **G2 +2 ✕**, with the total beside it. Click a chip to remove it.

## 5. See what a penalty costs: simulated 2 s pauses

To show a paddler how much a touch costs on the water:

1. In the Clip Editor, go to the frame where the touch happened and press **P** (**Mark 2 s Slalom Pause**). An amber bar appears on the timeline and **⏸1** on the clip.
2. In **Overlay & Compare**, keep **Slalom 2 s pauses** ticked on the **Sync** page. When the run reaches that frame it freezes for 2 seconds while the clock and the other runs keep going. The layer card and HUD show **PAUSE**.

![A run frozen in a simulated pause](../images/ghosts.jpg)

## 6. Compare section by section with gate-lock

On the **Sync** page of **Overlay & Compare**, tick **Gate-lock: re-sync at every split gate**. Each layer is lined up again at every split, so every section starts level and you see who was faster in *that* section, rather than the gap that has built up since the start.

The **HUD** shows each paddler's last split (for example **S1 11.03**) and, for the other layers, the difference to layer 1 in brackets.

## 7. Read the leaderboard

Open **Leaderboard / Summary**.

![Leaderboard](../images/leaderboard.png)

- Each timed run shows its splits, run time, total with penalties and gap to the fastest. The table starts sorted by **Total**; click any header to sort by it.
- The chart at the bottom shows the **time lost at each gate**: a line that climbs steeply between two gates is where that paddler lost time.
- **Perfect run**, beside it, adds up a paddler's best time on every part of the course from all of their runs, and shows where there is time to gain. See [Perfect run](../reference/leaderboard.md#perfect-run).
- Use the filters to show one group, discipline or class, or search for a name.
- **Ctrl+click** a row to open that clip in the Clip Editor.
- **Export CSV…** saves the table for a spreadsheet, with one column per split gate.

Was it a race? **File ▾ → Official times…** reads the results list the organisers publish and puts the official time of each run beside the one you measured. See [Official times](../reference/leaderboard.md#official-times).

## 8. Reuse the gates next time

If you film from the same spot on another day, save the camera setup: on the **Course** page, type a name in **Saved camera setups** (for example *Lee Valley cam 2*) and click **Save**. Next session, pick it from the list and click **Apply**: gates, markers, river features and calibration come back without redrawing. Put the tripod back in the same place for this to line up.

---

Next: [Track the boat and measure speed and pitch →](04-track-boat-speed-pitch.md)
