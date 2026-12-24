# Tutorial 6: Inspect video compression

[← Back to the guide](../README.md) · Previous: [Coaching and export](05-coaching-and-export.md)

**You will:** lay two encodes of the same footage over each other, find where they differ with the wipe, loupe and difference blending, and measure quality with PSNR, SSIM and VMAF.

**You need:** the original video and one or more encodes of it (for example the same clip exported at different bitrates or with different codecs).

The screenshots compare a run filmed at 24.8 Mbit/s with a deliberately poor H.264 encode of it (CRF 38, 3.6 Mbit/s). Two short stretches of the encode were made worse still, so that its worst frames stand out.

## 1. Make one clip per encode

1. In the **Clip Editor**, **Import videos…** and choose the original and the encodes.
2. For each video: select it, press **I** on the first frame, **O** on the last and **G** on the same frame in each (for example the first frame), name it (*Original*, *CRF 38*, …) and **Save clip**.

If the encodes start on different frames, set **G** on the same picture in each one, so they line up.

## 2. Stack them

1. In **Overlay & Compare**, add the original as the first layer (it becomes the base) and the encode as the second.
2. Set the encode's **Opacity** to 100 %, so you see only the encode where it is on top.
3. In the tool row's **Show** group, turn off the overlays you don't need (**Split-time HUD**, **Track line**, and so on).

## 3. Wipe between them

In the tool row pick **Inspect** and click **◧ Wipe**. The original is on the left of the divider and the encode on the right. Drag the round handle across the picture to compare the same area. **↔ / ↕** switches to a horizontal divider.

![Wipe between the original (left) and a CRF 38 encode (right)](../images/codec-wipe.jpg)

Step frame by frame with **← / →**: compression problems often show only on some frames, such as just before a keyframe.

## 4. Look closely with the loupe

Click **⌕ Loupe** and move the pointer over the video. A magnifier shows single pixels. Click the zoom button next to it (**4×**) to cycle 2×, 4×, 6× and 8×. You can also zoom the whole view with the mouse wheel.

## 5. Show only the differences

On the encode's layer card, change the blend mode from **Normal** to:

- **Difference**: black where the two match, bright where they differ. Blocking and smeared detail stand out.
- **Heatmap**: the same difference in heat colours, so small and large errors are easy to tell apart.

![Difference blend](../images/codec-difference.jpg)

![Heatmap blend: at CRF 38 the fast water loses detail almost everywhere](../images/codec-heatmap.jpg)

## 6. Measure quality

On the **Quality** page:

1. Set **A** to the original and **B** to the encode.
2. Click **Compute**. PSNR and SSIM are worked out for every frame in the background, with progress in the status bar.
3. When it finishes, the page shows the averages and the worst frame (for example *PSNR avg 22.63 dB · SSIM avg 0.7296*), and the timeline shows a sparkline of the metric with red ticks where quality drops.

![Metrics panel with frame-size strips](../images/codec-metrics.png)

![Quality sparkline on the timeline](../images/codec-sparkline.png)

- Choose **Sparkline: PSNR**, **SSIM** or **VMAF** to change which metric the timeline shows.
- **Next worst frame ▶** jumps through the 10 worst frames for that metric. Combine it with the wipe or the heatmap to see what went wrong.
- **Run VMAF** gives the score streaming services use (0–100, higher is better). It is slow and needs the `ffmpeg` program installed.

**What the numbers mean, roughly:** PSNR above about 40 dB and SSIM above about 0.95 usually look the same as the original; below about 30 dB or 0.85, differences are easy to see. VMAF above about 90 is very good.

## 7. Read the frame strips

Under the metric buttons, one strip per layer shows every frame's size as a bar: **red** = I (key) frames, **blue** = P frames, **green** = B frames. The label gives the codec, the bitrate and how often a keyframe comes (*I frame every 29*). **Here:** gives the type and size of the frames under the playhead in A and B.

Large red bars followed by a drop in quality before the next one is a sign the keyframe interval or bitrate is too low for the motion.

## 8. More than two encodes

Add a layer per encode. Compare any two by setting **A** and **B**. Use **Layout → ⊞ Grid** or **◫ Side by side** to see them all at once, and **☑** on each card to switch layers on and off in the overlay.
