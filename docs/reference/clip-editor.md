# Clip Editor

[← Back to the guide](../README.md)

The Clip Editor is where raw camera files become **clips**. A clip is a run cut out of a source video (an *In* and *Out* frame) plus everything you know about it: the paddler, the sync points, penalties, strokes, gate crossings and the boat's track. Cutting a clip never changes or copies the video file.

## The whole page

![Clip Editor with numbered areas](../images/clip-editor.jpg)

| # | Area | What it does |
|---|---|---|
| 1 | **Source Videos** | The camera files in this project. Click one to show it in the video area. Each row shows a thumbnail, the size, frame rate and length. **✕** removes the video from the project (the file on disk is untouched). If clips were cut from it, the app names them and asks first, because they go too; Undo brings everything back. |
| 2 | **Import videos…** | Adds video files to the project. Dragging files onto the window does the same. |
| 3 | **Auto-split runs** | Scans the selected source for motion and makes a clip for each run it finds. Useful for long recordings with several paddlers. While it runs the button shows a percentage; click it to cancel. Check and adjust the clips afterwards. |
| 4 | **Extracted Clips** | Every clip in the project. Click one to load it for editing (title changes to *Edit Clip*). The second line shows paddler, source file and length. **✕** deletes the clip. |
| 5 | Clip badges | **⏸ n**: the clip has *n* simulated 2 s pauses. **◆**: the clip has its own camera setup (gates and markers that apply to this clip only). |
| 6 | **Video area** | The current frame with all overlays. Click and drag here with a tool from the right-hand panel. With no tool selected you can drag existing points (gate ends, markers, bow/stern points) to move them. Wheel to zoom, right-drag to pan, double-click to fit. When a tool is active a badge in the top-left corner names it (**COURSE** or **BOAT**, after the page the tool is on). |
| 7 | **Split gates** on the video | Green = start, yellow = split, red = finish. The label shows the gate name and the distance from the previous gate. |
| 8 | **River features** on the video | Mapped currents, eddies, wave trains and racing apexes. Eddies, boils and holes are filled zones; the others are lines. |
| 9 | **Alignment markers** on the video | Purple points and lines used to line runs up on a fixed spot (here *Rock*). |
| 10 | **Boat track** on the video | The red line through the middle of the boat, the bow-to-stern arrow with the boat's length in metres (once calibrated), and the hull pitch angle (against the waterline if one is drawn, otherwise against the picture's horizontal). |
| 11 | **Filmstrip** | Thumbnails across the source. Click one to jump there. |
| 12 | **Timeline** | The whole source. Click or drag to scrub. The shaded part is the clip (In to Out). Tick marks: green = In, red = Out, blue = sync points, wide amber = 2 s pauses, yellow = gate crossings, short cyan at the top = paddle strokes, faint white = bow/stern keys placed by hand, green/amber/red = keys added by auto-tracking (how sure the tracker was). Dots at the top are notes, and blue and orange bands with a white handle at each end are [slow and fast parts](overlay-compare.md#slow-and-fast-parts): drag a handle to move it. The mouse wheel, or **+** under the timeline, [zooms in](overlay-compare.md#a-closer-look-at-the-timeline), and the filmstrip with it. |
| 13 | **Transport** | **◀◀ J** play backwards (press again to go faster), **◀ −1** step back a frame, **▶ Space** play/pause, **+1 ▶** step forward, **L ▶▶** play forwards faster. The amber label beside them shows the shuttle speed. **⟲ Loop** (`B`) plays from In to Out over and over (the whole video while they are not set). **Slow part ▾** shows [a part of the clip](overlay-compare.md#slow-and-fast-parts) slower or faster. **🔊** turns the sound on or off; it plays at normal speed, forwards. |
| 14 | **Overlays** | Shows or hides everything drawn on the video. |
| 15 | **Timecode** | Current frame / last frame, time from the start of the file, and time relative to the clip's sync point. |
| 16 | **Shortcut reminder** | The most-used keys. Press `?` for all of them. |
| 17 | **Clip · Course · Boat · Zoom** | The pages of the right-hand panel. Detailed below. A dot means the clip has a zoom path. |

## The right-hand panel

The panel has four pages. Click a page name to open it. Picking a tool with its number key opens the page it belongs to.

| Page | What is on it |
|---|---|
| **Clip** | Marks, pauses, strokes and run details |
| **Course** | What belongs to the camera's view of the river: alignment points, split gates, river features, camera-shake box and saved camera setups |
| **Boat** | The bow and stern track, speed calibration and the waterline |
| **Zoom** | A close-up that follows the boat, and straight pictures from wide-angle cameras |

While a tool is in hand, a blue hint at the top of the **Course** and **Boat** pages says what to do next. **Finish [Enter]** and **Cancel [Esc]** appear there while a shape is being drawn.

### Clip page

![Clip page with numbered controls](../images/panel-clip.png)

| # | Control | What it does |
|---|---|---|
| 1 | **Clip name** | For example *Sarah – Run 2 (Cam 2)*. Shown in the clip list, layer list, HUD and leaderboard. |
| 2 | **In** · **Set [I]** · **Go** | The clip's first frame. **Set** (or `I`) marks the current frame. **Go** jumps to it. |
| 3 | **Out** · **Set [O]** · **Go** | The clip's last frame (`O`). |
| 4 | **Sync 1** · **Set [G]** · **Go** | The main sync point, called `t = 0`. In Overlay & Compare every clip is lined up on this frame. Usually the bow crossing the start line, or the start beep. Key `G`. |
| 5 | **Sync 2**, **Sync 3** · **Set** · **Go** · **✕** | Optional extra sync points, for example a mid-course gate and the finish. Overlay & Compare can line clips up on these instead, when every clip has one. **✕** clears it. |
| 6 | **Shape** | The shape of this run's picture in Overlay & Compare and in exports: *As filmed*, a common one such as 1:1 or 9:16, or one you type. See [below](#picture-shape). |
| 7 | **Mark 2 s Slalom Pause [P]** | Marks (or removes, when the playhead is on one) a simulated 2-second pause at this frame. In Overlay & Compare the clip freezes there for 2 s while the clock keeps running, so you can see what a 2 s penalty costs. The amber text counts the pauses. |
| 8 | **Mark stroke [S]** · **Find strokes** | Marks a paddle stroke (a blade entering the water, left or right) on this frame. Mark the strokes of a run to get its stroke rate. **Find strokes** finds them between In and Out automatically, from the GoPro motion sensor in original camera files, or from the boat's track. Check them afterwards. The blue text shows the count and strokes per minute. |
| 9 | **Save clip / Update clip** · **Copy to…** · **New** | **Save clip** stores the marks and run details as a new clip (needs In and Out). When editing an existing clip, changes apply live and the button reads **Update clip**. **Copy to…** copies this clip's details or marks to other clips, see [below](#copying-to-other-clips). **New** starts another clip from the same video and keeps the paddler details. |

**Notes at a Moment**

Remarks that belong to one moment of the run, such as *late on the left stroke*: written, spoken, drawn, or all of it.

| # | Control | What it does |
|---|---|---|
| 10 | **Write note here… [A]** | Opens a small field under the video for a note at the current frame. `Ctrl+Enter` or **Save note** saves it, `Enter` begins a new line, `Esc` leaves it. On a frame that has a note the button reads **Change note… [A]** and opens that one; saving it empty removes it. In the field you can also [speak the note, draw in it, add more texts, freeze the video, and set the time, the text size and how fast the drawing appears](overlay-compare.md#the-note-field). Notes must lie between In and Out. While the field is open, `A` puts the keyboard back in it. |
| 11 | The list | The notes of this clip in order, each with its time from the sync point. The one that the video shows just now is lighter. Hold the pointer over a note to see which dot on the timeline is its, or over a dot to see its note. Click one to go there. **✎** changes it, **✕** removes it. `,` and `.` go to the previous and next note. A note that is no longer in the clip because In or Out was moved says *outside In and Out*. It stays in this list, but the comparison, exports and reports leave it out until it is in the clip again. |

Only `Esc` and **Cancel** throw away what you typed. If you save the clip, open another clip or video, change the tab or close the project while the field is open, the note is written first. **Track all clips** waits with the next clip until the field is closed.

Drag a note's dot on the timeline to move it to another moment, and its text on the video to move that. The thin bar beside the dot shows how long the note stays.

While the video plays, a note shows at the bottom of the picture, or where you dragged it, for as long as it takes to read, starting at its frame, and its voice is heard. If it says **Freezes**, the video waits there meanwhile. While you drag the playhead or stand still, a note shows for as long as it lasts, with all of its drawing at once; one that freezes shows on its own frame. **Overlays** under the video hides notes too: then nothing is heard and the video does not wait. They also show in [Overlay & Compare](overlay-compare.md#notes), in exports and in the PDF report, and go along when a project is shared.

**Slow and Fast Parts**

Pick a speed to show the clip slower or faster from the playhead on, for two seconds at first. Drag the ends on the timeline, or use **Starts here** and **Ends here**. The list below has every part: click one to go there, pick another speed, or remove it with **✕**. **Slow part ▾ → Whole clip** under the video gives the whole clip one speed. The parts are used in comparisons and exports too, where all runs slow down together. [More about them](overlay-compare.md#slow-and-fast-parts).

**Run Metadata**

| # | Control | What it does |
|---|---|---|
| 12 | **Paddler** | The athlete's name. Used by the leaderboard, HUD and filters. |
| 13 | **Discipline** | *Slalom*, *Wildwater Sprint* or *Wildwater Classic*. |
| 14 | **Boat class** | *K1*, *C1*, *Kayak Cross* or *Other*. The boat length used by speed calibration comes from this (K1/C1 slalom 3.5 m, wildwater K1 4.5 m, wildwater C1 4.3 m). |
| 15 | **Gate** · **+2 touch** · **+50 miss** | Per-gate judging. Pick the gate number and click **+2 touch** or **+50 miss**; the number moves on to the next gate. Each penalty appears as a chip (for example **G2 +2 ✕**); click a chip to remove it. The total is shown beside the chips. With no per-gate penalties, a single **Run penalty** box (Clean / +2s / +50s) is shown instead. |
| 16 | **Notes** | Free text about the whole run, for example water level or wind. |

#### Picture shape

A run beside others often needs only a part of its picture. Pick a **Shape** and the clip shows the largest part of the video that has it. The video file is not changed, and tracking always looks at the whole picture.

![A 3:4 shape that follows the boat, and two runs in that shape side by side](../images/picture-shapes.jpg)

*Left: the part that is shown, as a box in the Clip Editor. Right: two runs in 3:4, side by side.*

- **As filmed** is what every clip starts with. **Type your own…** opens a field: write a shape like *5:7*, or a number like *1.85* for 1.85 times as wide as high.
- **▭ Preview** on the **Zoom** page draws the part that is shown as a blue box on the video. It goes on by itself when you pick a shape.
- **Without a track** the box stays in one place. Drag it to the run.
- **With a track** the picture follows the boat. Two sliders say where in the picture the boat is kept, for example at the left, with room in front of it. **Smoothing** on the Zoom page counts here too.
- To come closer than the shape alone does, add a [zoom path](#zoom-page). It gets the same shape.

What happens when the runs have different shapes is described in [Overlay & Compare](overlay-compare.md#picture-shapes). A project with picture shapes needs version 0.3.0 or newer.

#### Copying to other clips

**Copy to…** (while editing a saved clip) opens a window with two lists: what to copy, and which clips to copy it to. What those clips have there is replaced, and `Ctrl+Z` takes it back.

![Copying from one clip to others](../images/copy-dialog.png)

| What | When to use it |
|---|---|
| **Paddler**, **Discipline and boat class**, **Notes** | Several clips of the same paddler or the same event. |
| **Marks** | Sync 2 and 3, gate crossings, pauses and strokes, placed at the same time after Sync 1. For the same run from another camera or in another encode. Set Sync 1 on both clips first. Marks that fall outside the other clip are left out. |
| **Boat track and zoom path** | Only fits a clip that shows the same picture, such as another encode of it. |
| **Camera setup** | This clip's own gates, river features and calibration. If it uses the global setup, the other clips go back to that too. |

Notes at a moment are never copied: they are about this run.

### Course page

![Course page with numbered controls, Split Gates tool selected](../images/panel-course.png)

Points, lines, gates and river features belong to a **camera setup**: either the project's global tripod setup or a setup for this clip only.

| # | Control | What it does |
|---|---|---|
| 14 | **● Point [1]** · **/ Line [2]** · **‖ Split Gates [3]** | Pick a tool. *Point*: click a fixed spot (buoy, rock edge) to line runs up on. *Line*: drag a reference line across the water. *Split Gates*: drag timing lines across the course, in course order. Press `0` or `Esc` to put the tool down. |
| 15 | **Next gate** (Split Gates tool only) | Whether the next gate you draw is **Gate 1 · Start**, a **Split** or the **Finish**. After drawing the start it moves on to *Split* by itself. |
| 16 | **Marker rows** | One per point or line. Click the name to rename it. The right side shows this clip's bow crossing frame (**· SYNC** when it is the sync point). **● Here** records the current frame as the crossing. **⇄ Sync** makes that crossing the clip's Sync 1, so every run lines up on the same spot. **⌫** clears the crossing. **✕** deletes the marker. |
| 17 | **Split gate rows** | One per gate, in course order (coloured bar: green start, yellow split, red finish). Rename by clicking the name. **+ … m** is the distance from the previous gate, used for segment speeds. The line under the name shows this clip's crossing frame and split time. **● Here**, **⌫** and **✕** work as for markers. |
| 18 | **⟳ Auto-detect crossings from bow track** | Finds when the bow crossed every gate and marker, using the boat's bow and stern track. The crossing is worked out between two frames, so split times are finer than one frame. **● Here** always means the whole frame. |
| 19 | **≈ Current / Wave / Apex [4]** | Map river features. Pick a kind (*Main current tongue*, *Eddy / boil / hole*, *Wave train*, *Ideal racing apex*), click points along it on the video, then press `Enter` (or **Finish**). Eddies, boils and holes close into zones; the rest stay lines. **Undo last feature** removes the most recent one. |
| 20 | **□ ROI Lock [6]** | Drag a box around something that does not move (a rock, the bank) so Overlay & Compare can cancel camera shake. **Clear ROI** removes it. |
| 21 | **Save to** | Where new markers, gates and river features go. *Global tripod setup*: shared by every clip filmed from the same spot. *This clip only (camera moved)*: a separate setup for this clip, marked **◆** in the clip list. |
| 22 | **Saved camera setups** | Type a name (for example *Lee Valley cam 2*) and click **Save** to store the gates, markers, calibration, waterline, river features and stabilise area. Next time you film from the same spot, pick it from the list that appears and click **Apply** (🗑 deletes a saved setup). |
| 23 | Setup summary | Which setup is being edited and what it contains. |

### Boat page

![Boat page with numbered controls, Bow & Stern tool selected](../images/panel-boat.png)

| # | Control | What it does |
|---|---|---|
| 24 | **◂▸ Bow & Stern [5]** | Click the bow, then the stern, to place a keyframe of the boat on this frame; the playhead then steps on. |
| 25 | Tracking buttons | Shown while the tool is selected. See [below](#bow--stern-tool-options). |
| 26 | **📏 Calibrate speed…** | A two-step wizard that sets the distance scale so speeds are in m/s and km/h. See [tutorial 4](../tutorials/04-track-boat-speed-pitch.md). |
| 27 | **↔ 2-pt scale [7]** · **▱ Water plane [8]** · **— Waterline [9]** | The calibration tools themselves. *2-pt scale*: type the distance in metres, then drag between two marks that far apart. *Water plane*: type width × length, then click the four corners of a measured rectangle on the water (near-left, near-right, far-right, far-left); this corrects for perspective. *Waterline*: drag along a level line on the water so hull pitch is measured against it. Each tool shows a **Clear** button for what it sets. |
| 28 | Status lines | Under the track: number of keys, frame range and pitch on this frame. Under the references: the current calibration (for example *2-point: 3.50 m · 84.8 px/m*, or *The boat, 3.50 m long, measured in every frame*). |

### Zoom page

![Zoom page with numbered controls](../images/panel-zoom.png)

| # | Control | What it does |
|---|---|---|
| 29 | **⌕ Make zoom path** · **▭ Preview** | Makes a zoomed-in view that follows this paddler, from the bow & stern track (needs at least two keys). **Preview** draws the crop as a box on the video. In Overlay & Compare each layer with a zoom path gets a **⌕ Zoom** button. |
| 30 | Zoom options | **Keep boat size** (the crop grows and shrinks so the boat stays the same size) with **Boat fills** %, or **Fixed zoom** with a zoom factor. **Smoothing** in seconds makes the view glide. |
| 31 | **▭ Straighten** · **Lens sees** | Takes the bend of a wide-angle lens out of the whole video. See [below](#straight-pictures-from-a-gopro). |

### Straight pictures from a GoPro

A GoPro or other action camera sees very wide, and bends everything that is straight: gate poles, bridges, the horizon. **▭ Straighten** on the **Zoom** page takes that out. The middle of the picture stays as big as it is, and the edges show less.

![The same moment as the camera filmed it, and straightened](../images/straighten.jpg)

*Left: as filmed. Right: straightened.*

- **Videos straight from the camera** say how wide the lens saw. After you import them, a blue banner offers **Straighten** for all of them at once, and the page names the camera and the angle.
- **Edited videos** have usually lost that. Click **▭ Straighten** and move **Lens sees** until something straight looks straight near the edge of the picture too. Runs from the same camera and settings need the same angle.
- **Everything you marked moves along**: the boat's track, gates, points and drawings stay on what they mark. You can switch it on or off at any time. Speeds change a little, because distances near the edges are now right.
- It counts for the video everywhere: in the comparison, in tracking, in *Match backgrounds* and in exports. The video file itself is not changed. Quality measurements (PSNR, SSIM, VMAF) still compare the pictures as they were filmed.
- Videos filmed with *Linear* are straight already. *SuperView* and *HyperView* also stretch the sides, so lines there stay a little bent.

A project with straightened videos needs version 0.3.0 or newer.

### Bow & Stern tool options

When the **Bow & Stern** tool is selected, these appear under it:

| Control | What it does |
|---|---|
| **After stern, step N frames** | How far the playhead moves after each bow + stern pair. Also the spacing of auto-tracked keys. |
| **Delete key here** · **Clear track** | Remove the key on this frame, or the clip's whole track. |
| **◻ Clean view** | Hide other frames' points and the track line while you place points. |
| **▶ Auto-track boat from here** | Follows the boat forwards from this frame, adding bow & stern keys. Shows progress; click again to stop. If it loses the boat, for example behind a rock, it stops and marks the points since it last fitted well to check. If a splash hides the boat for a moment, it goes on and marks the points after that to check. If the camera turns or zooms, the app first measures how it moved. Works best with a camera that stands still. Once most of the boat is out of the picture, it stops too. |
| **◀ Track back** | Follows the boat backwards from the key at or after this frame. |
| **↻ Re-track to next key** | Tracks again from the key before this frame to the next key, replacing the keys in between. Use it after fixing a bad key. |
| **◀ To check** · **▶ To check** · **✓ It's right** | Shown when auto-tracking was unsure about some points (amber and red on the timeline). Go to the previous (`Shift+N`) or next (`N`) one, then either click the bow and stern again, or **It's right** to keep it and go on to the next. |
| **∼ Smooth** | Evens out jittery auto-tracked keys. Keys you placed by hand stay put. |
| **⇶ Track all clips** | Tracks every clip that has at least one key, one after another, up to each clip's Out mark. It stops when you open another video or cut a new clip, and leaves out a clip whose track ended with the boat lost until you put those points right. |

The bow may leave the picture: the video area gets a border while this tool is active so you can click a bow or stern just outside the frame (size set in Settings).

### Calibration wizard

![Calibration wizard, step 1](../images/calibrate-wizard-1.png) ![Calibration wizard, step 2](../images/calibrate-wizard-2.png)

Step 1 asks what to measure with: **the boat** (quickest: the boat is the ruler, in every frame or as it is on this one), **two marks a known distance apart**, or **a rectangle on the water** (most accurate). Step 2 asks for the length, distance or rectangle size and tells you what to click.

## Keyboard shortcuts in this tab

`Space` play/pause · `←` `→` step (`Shift` ×10) · `J` `K` `L` shuttle · `I` `O` In/Out · `G` sync · `P` pause · `S` stroke · `A` note · `,` `.` previous / next note · `B` loop · `N` next point to check · `0`–`9` tools · `Enter` finish shape · `Esc` cancel · `+` `−` `Ctrl+0` zoom · `F` theatre · `F11` full screen · `?` all shortcuts. See [Keyboard shortcuts](keyboard-shortcuts.md).
