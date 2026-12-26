# Tutorial 4: Track the boat and measure speed and pitch

[← Back to the guide](../README.md) · Previous: [Split times and penalties](03-split-times-and-penalties.md) · Next: [Coaching and export →](05-coaching-and-export.md)

**You will:** mark the boat's bow and stern, let the tracker follow it, set the distance scale, and read speed, gap and hull pitch. You will also map the river and make a zoomed view that follows the paddler.

**You need:** a clip where the boat is visible for most of the run ([tutorial 1](01-getting-started.md)).

![A tracked boat with its length (4.5 m) and pitch (−1.7°) shown](../images/clip-editor.jpg)

## 1. Place the first bow and stern

1. Select the clip in the Clip Editor and go to a frame where the whole boat is clearly visible.
2. Press `5`, or open the **Boat** page on the right and click **◂▸ Bow & Stern**.
3. Click the **bow** (the front tip of the boat), then the **stern** (the back tip). A keyframe is stored and the playhead steps on by the number of frames set in **After stern, step**.
4. If the bow or stern is just outside the picture, click in the dark border round the video; it is there for that.

Place a few keys like this along the run, or go straight to auto-tracking.

## 2. Auto-track

1. Go back to a frame with a key.
2. Click **▶ Auto-track boat from here**. The tracker follows the boat forwards, adding keys. Click again to stop it.
3. Click **◀ Track back** to follow the boat backwards from the key at or after the playhead.
4. **⇶ Track all clips** does this for every clip that has at least one key, one after another.

The timeline shows every key: **white** = placed by hand, **green / amber / red** = added by the tracker, by how sure it was. Check the amber and red ones: press **N** to jump to the next one, then click the bow and stern again, or **✓ It's right** if the point is good.

Tracking works best when the camera stands still on a tripod or a rock: the app then learns what the river looks like without the boat, and is not misled by the bank behind it. If the camera turns or zooms to follow the boat, the app measures that first and allows for it. Such a track is less exact and drifts a little, so place bow and stern by hand about every second and a half, and check the points marked amber or red. Start on a frame where the boat is not tiny. If a splash hides the boat for a moment, the tracker goes on, but marks the points after it to check, and says from which frame.

**Fixing a bad stretch:** go to a frame where the tracker went wrong, place a correct bow and stern by hand, then click **↻ Re-track to next key**. Use **∼ Smooth** to even out jitter (keys you placed by hand stay put). With no tool selected you can also drag any existing bow or stern point to move it.

**Seeing your points:** **◻ Clean view** hides other frames' points and the track line while you work. Point size, opacity and the border size are in [Settings](../reference/settings.md).

## 3. Calibrate distance, so speeds are in km/h

On the **Boat** page, click **📏 Calibrate speed…**. A small wizard opens over the video.

![Calibration wizard step 1](../images/calibrate-wizard-1.png)

Pick one of the three methods:

| Method | When to use it | What to do |
|---|---|---|
| **Use the boat (quickest)** | You have not measured anything on the river. | Go to a frame that shows the whole boat (bow and stern must be marked or tracked). Check the **Boat length** (filled in from the boat class: K1/C1 slalom 3.5 m, wildwater K1 4.5 m, wildwater C1 4.3 m). Then choose one of the two ways below. |
| **Two marks a known distance apart** | You have measured two gate poles or bank markers. | Type the **Distance m**, then drag on the video from one mark to the other. |
| **Rectangle on the water (most accurate)** | You have measured a rectangle on the water, for example between four poles. Corrects for perspective, so speeds stay right across the picture. | Type **Width × length** in metres, then click the corners in this order: near-left, near-right, far-right, far-left. |

**Use the boat** has two ways to measure:

- **Measure with the boat in every frame**: for a boat that comes nearer, goes away or passes the camera. Each frame is measured with the boat as big as it is there, so speeds stay right near and far. The boat must go where it points; while it drifts sideways or spins, the speed is wrong.
- **Measure with the boat as it is on this frame**: for a boat that crosses the picture side-on, always about as far away as on this frame. It may turn and drift.

![Calibration wizard step 2, using the boat](../images/calibrate-wizard-2.png)

The result is shown under the tools, for example *2-point: 3.50 m · 84.8 px/m*. The calibration belongs to the camera spot, so every clip from that spot uses it. With **the boat in every frame**, that goes for the boat's length too: give a clip with a longer or shorter boat its own setup (**Save to** on the **Course** page).

> **GoPro GPS.** Clips from original GoPro files with GPS can use GPS speed when there is no calibration. It is the speed of the camera, so the camera must be on the boat. The HERO12 has no GPS, and copies saved again by a phone or another program usually lose it.

## 4. Draw the waterline for pitch

Hull pitch (bow up or down) is shown beside each tracked boat (for example **−1.7°**). Without a waterline it is measured against the picture's horizontal, which is only right if the camera is level. To correct for a tilted camera, click **— Waterline** (key `9`) and drag along something level on the water, such as the far bank's waterline.

## 5. Read speed, gap and pitch in Overlay & Compare

Add the tracked clips as layers ([tutorial 2](02-compare-two-runs.md)). Then:

- The graph under the video shows **Speed** for every layer. Switch between **m/s** and **km/h**.
- **Gap** shows how far each layer is ahead of or behind layer 1, in seconds, over the whole run.
- **Stroke rate** shows strokes per minute, once strokes are marked (press **S** on each stroke in the Clip Editor, or use **Find strokes**).
- In the tool row's **Show** group, **∿ Track line** draws each boat's path in its colour. **⫽ Line difference** colours it green where it follows layer 1's line and red where it runs wide.
- **∡ Hull pitch meter** shows each boat's bow-to-stern arrow and pitch angle.
- The HUD's **gap** also gives the distance in metres.

![Track lines and pitch meters on two overlaid runs](../images/overlay-compare.jpg)

The leaderboard's **Peak km/h** and **Avg km/h** come from the same track.

## 6. Map the river (optional)

On the **Course** page, click **≈ Current / Wave / Apex** (key `4`), choose a kind, click points along the feature and press **Enter**:

- **Main current tongue**: the line of the fastest water.
- **Eddy / boil / hole**: closes into a shaded zone.
- **Wave train**: a dashed line along the waves.
- **Ideal racing apex**: where the line should turn.

![River feature tool](../images/tool-river-features.png)

**Undo last feature** removes the most recent one. Features show in the Clip Editor and in Overlay & Compare (**≈ River features**).

## 7. Steady a shaky camera (optional)

On the **Course** page, click **□ ROI Lock** (key `6`) and drag a box round something that never moves, such as a rock or the bank. In Overlay & Compare, turn on **Inspect → □ Stabilise** to cancel the camera shake.

## 8. Make a zoomed view that follows the paddler (optional)

With a track in place:

1. On the **Zoom** page, click **⌕ Make zoom path**. **▭ Preview** shows the crop as a box on the video.
2. Choose **Keep boat size** (the crop grows and shrinks so the boat stays the same size) and set **Boat fills**, or **Fixed zoom** and set the zoom.
3. Raise **Smoothing** if the view shakes with every stroke.
4. In Overlay & Compare, click **⌕ Zoom** on that layer's card, or turn on **Layout → ⧉ Zoom in corner** for a picture-in-picture.

---

Next: [Coach with drawings, notes and your voice →](05-coaching-and-export.md)
