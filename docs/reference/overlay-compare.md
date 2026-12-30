# Overlay & Compare

[← Back to the guide](../README.md)

This tab plays several clips together as **layers**. By default they are stacked on top of each other with see-through opacity, lined up so every clip's sync point happens at the same moment (`t = 0`). You can also show them side by side, in rows, in a grid or in pairs.

## The whole page

![Overlay & Compare with numbered areas](../images/overlay-compare.jpg)

| # | Area | What it does |
|---|---|---|
| 1 | **Draw · Layout · Inspect · Show** | The tool row. Pick a group on the left and its tools appear beside it. A dot marks a group with something switched on. Pressing a drawing key opens **Draw** by itself. See [The tool row](#the-tool-row). |
| 2 | **Layers · Sync · Quality · Coach · Export** | The pages of the left-hand panel. Detailed below. |
| 3 | **Layers** | The clips being compared, top of the list = base (backdrop). Detailed below. |
| 4 | **Groups** | Save sets of clips (for example *K1 Men*, *Morning session*) and load them as layers in one click. Detailed below. |
| 5 | **Comparison video** | The combined picture. Draw on it with a drawing tool. Wheel to zoom, right-drag to pan, double-click to fit. |
| 6 | **Split-time HUD** | A live race clock (overlay layout). First line: `t` relative to sync. Then one line per layer, in its colour: time since the start gate (or *ready* before it), the last split (**S1 11.03**) and, for other layers, the difference to layer 1 in brackets, the live **gap** to layer 1 in seconds and metres, stroke rate (**150/min**) and **PAUSE +1.7s** while a simulated pause holds. |
| 7 | **Track lines and pitch meters** | Each tracked boat's path in its layer colour, its bow-to-stern arrow and the hull pitch angle. |
| 8 | **Timeline** | The whole comparison. Click or drag to scrub. Yellow ticks: gate crossings. Amber: simulated pauses. Dots at the top: [notes](#notes), in the layer's colour. Blue and orange bands with a white handle at each end: [slow and fast parts](#slow-and-fast-parts). Drag a handle to move it; the video shows where it goes. [Zoom in](#a-closer-look-at-the-timeline) with the mouse wheel. After **Compute** a green quality sparkline is drawn here with red ticks at quality drops. |
| 9 | **Transport** | **◀◀ J** backwards, **◀ −1** frame back, **▶ Play** / **⏸ Pause** (`Space`), **+1 ▶** frame forward, **t = 0** jump to the sync point. **Loop ▾** plays the comparison, or one section of it, over and over, see [below](#looping-a-section). **🔊** turns the sound of layer 1 on or off. |
| 10 | **Playback speed** · **Slow part ▾** | 0.1×, 0.25×, 0.5× or 1.0× for everything. **Slow part ▾** shows only one [part](#slow-and-fast-parts), or all of it, slower or faster, in exports too. The videos are heard only where they play at normal speed. |
| 11 | **Graph ▾** | Hides or shows the graph, to give the video more room. It also makes room while you write a note. |
| 12 | **Timecode** | Time relative to sync and the comparison frame number. |
| 13 | **Graph** | Plots every layer in its colour, with a line at the playhead. |
| 14 | **Graph mode** | **Speed** (boat speed from the track and calibration, or GoPro GPS; choose **m/s** or **km/h**), **Gap** (how far each layer is ahead of or behind layer 1, in seconds) or **Stroke rate** (strokes per minute from the strokes marked in the Clip Editor). |

### A closer look at the timeline

In a long comparison, or with many marks close together, zoom in on the timeline. It works the same in the Clip Editor and in theatre mode.

- **Mouse wheel** over the timeline: zoom in or out where the pointer is, until you see single frames. **+** and **−** under the timeline do the same around the playhead.
- **Shift + wheel**, or sideways on a touchpad: move along. Or drag the bar between the two buttons; the line in it is the playhead.
- **All**, or a double-click on the bar: the whole timeline again.

The timeline follows the playhead, and the filmstrip and the graph show the same part. Handles can be dragged as far as you see; let go at the edge, and the timeline moves on for the next pull.

### Looping a section

**Loop ▾** beside the playback speed has these choices. The section shows as a blue band on the timeline.

| Choice | What it does |
|---|---|
| **Loop playback** (`B`) | Switches looping on or off. |
| **Section starts here** (`[`) · **Section ends here** (`]`) | Loop only the part between two places of the playhead. |
| **Section between the gates around here** | Loop from the last gate layer 1 crossed to the next one: handy for studying a single gate. |
| **Whole comparison** | Forget the section. |

The section is only for playback. Exports have their own range on the [Export page](#export-page).

### Slow and fast parts

Show the part that matters slowly, and hurry through the rest. A part has a start, an end and a speed: 1/10, ¼, ½, 1, 2 or 4 times.

1. Go to where the part begins and pick a speed in **Slow part ▾** beside the playback speed, or under **Slow and Fast Parts** on the [Coach page](#coach-page). The new part is two seconds long.
2. Drag its ends on the timeline, or go somewhere and click **Starts here** or **Ends here**.
3. Pick another speed while the playhead is in the part to change it. **✕** or **Remove this part** shows it at normal speed again.

- **Slow part ▾ → All of the runs** (in the Clip Editor **Whole clip**) gives everything one speed, for example for a video in slow motion. It takes the place of the parts there were; *1× (as filmed)* takes it away again.
- A part belongs to its clip. It is the same one in the [Clip Editor](clip-editor.md), and it comes along to every comparison with that clip.
- When runs are compared, all of them slow down together and stay in step. If parts of several runs lie over each other, the slowest counts. A new part belongs to the first visible run that is on the river at that moment.
- The clock, split times and graphs keep the real time of the race.
- A slow or fast part has no sound of its own. Voice notes are still heard.
- The playback speed counts on top: at 0.5×, a ½× part runs at a quarter.
- Videos and GIFs you export have the parts in them. Switch **Use them here and in exports** off to see everything as it was filmed.

## Left-hand panel

### Layers page

![Layers page with numbered controls](../images/panel-layers.png)

| # | Control | What it does |
|---|---|---|
| 1 | Clip picker · **Add** | Choose a clip and click **Add** to stack it as a new layer. With a group selected, **Ungroup** takes the chosen clip out of the group. |
| S | **Solid boats** · **Sensitivity** | Shows every boat at full strength and blends only the river. Appears with two or more layers. See [Solid boats](#solid-boats). |
| M | **Match backgrounds** · **Click points…** | Lines the runs up by the bank, trees and rocks, whatever each camera did. Appears with two or more layers. See [Match backgrounds](#match-backgrounds). |
| E | **Even opacity** | Gives every visible layer the same share of the picture: 100 %, 50 %, 33 %, 25 %… A new stack keeps itself even as you add, hide, move or remove layers. Once you set an opacity yourself, yours is kept; press the button to go back to even. |
| 2 | Layer header | **⠿** drag up or down to move the layer in the stack. **●** pick the layer's colour (used for its track line, HUD text and graph line; *Automatic colour* resets it). **☑** show or hide the layer. **▣** marks the base layer. **⌕ Zoom** (only for clips with a zoom path) shows that paddler zoomed in. **▲ ▼** move the layer. **✕** removes it from the comparison. |
| 3 | **Opacity** | How see-through the layer is. The lowest visible layer (▣) is the backdrop and stays at 100 %. New layers start at the opacity set in Settings (50 % by default); from the third layer on an even stack stays even by itself. |
| 4 | **−1 · offset · +1** · blend mode | Nudge the layer one frame earlier or later than its sync point (fine alignment). Blend mode: **Normal**, **Difference** (shows only what changed between this layer and the ones below) or **Heatmap** (difference shown as heat colours). |
| 5 | Frame label · **PAUSE** | The source frame shown now. **PAUSE** lights while a simulated 2 s pause holds this layer. |
| 6 | Group list · **Load** · **✕** | Pick a group to list only its clips in the layer picker above (*All clips* lists everything). **Load** replaces the current layers with the group's clips. **✕** deletes the group (its clips are kept). When a group is selected an extra row lets you **Add** other clips to it. A clip can be in any number of groups. |
| 7 | Group name · **New** · **Rename** | Type a name, then **New** makes a group from the clips currently in the layers. **Rename** renames the selected group. |

#### Solid boats

The more runs you stack, the fainter each boat gets. Tick **Solid boats** and every boat is shown at full strength, with only the river blended. Nothing has to be drawn, tracked or marked.

![Three runs blended (top) and with solid boats (bottom)](../images/solid-boats.jpg)

*The same moment of three runs: blended as usual (top) and with **Solid boats** (bottom).*

- The first time, the app looks through each clip to learn what the river looks like without a boat. The status bar shows **Solid boats: learning the river**; each boat turns solid as soon as its clip is done. **Cancel** there switches Solid boats off.
- **Sensitivity**: move it right if parts of a boat are missing, left if patches of water show up as solid.
- Where two boats cover each other they still blend, so you can see both.
- **Opacity** still sets how the river is mixed.
- Still pictures, videos, GIFs and the PDF report show the boats solid too.

It works best when:

- the camera stood still, and the runs were filmed from the same spot;
- the boat keeps moving. One that waits in the same place for half of the clip or more is taken for part of the river;
- the clip shows the river before or after the boat has passed.

It is for the **Overlay** layout with the wipe off, or the **Pairs** layout, and every layer on **Normal** blending. If something is in the way, a yellow line under the switch says what to change. Solid boats is off again when you next start the app.

#### Match backgrounds

When the camera turns and zooms to follow the boat, two runs never show the river the same way, and an overlay of them is hard to read. Tick **Match backgrounds** and every run is shown as the camera of the lowest layer saw it: the same bank, trees and rocks in the same place, with both boats where they really were.

![Two runs filmed by turning cameras (left) and with matched backgrounds (right)](../images/match-backgrounds.jpg)

*The same moment of two runs: as filmed (left) and with **Match backgrounds** (right).*

Set the sync point first, as for any comparison: the app lines up the pictures, not the times.

- The first time, the app measures how each camera moved. The status bar shows **Match backgrounds: measuring how the cameras moved**. This can take from a few seconds to a minute or so, depending on the videos and the computer. **Cancel** there switches it off.
- The lowest visible layer (▣) stays as it was filmed. The others are turned and resized to fit, so you see their edges where they do not reach across the picture. Nothing is cut off: if you want only the part that both show, zoom in.
- Track lines, bow and stern points move with their run.
- Still pictures, videos, GIFs and the PDF report show the runs matched too.

**If the app is not sure**, a yellow line under the switch says so. You can then help it:

1. Go to a moment where both runs show the same fixed things.
2. Click **Click points…**. The runs are now side by side.
3. Click something that stands still in the first picture, such as a rock, a tree or a gate pole, and then the same thing in the other picture. Do this for at least three things, spread out over the picture. Four or five are better. **Undo click** takes the last one back.
4. Click **Use points**.

The app works from there to the frames before and after. If it is not sure again further on, click points there too. The points are saved with the project; **Forget points** removes them.

It works best when:

- both runs were filmed from about the same spot. Cameras may turn, tilt and zoom, but not walk along or fly;
- there is a bank, or something else that stands still, in the picture. Water alone does not help.

It is for the **Overlay** layout and the **Pairs** layout. **Stabilise** rests while it is on. It is off again when you next start the app.

### Sync page

![Sync page with numbered controls](../images/panel-sync.png)

A dot on the page name means the 2 s pauses or gate-lock are on.

| # | Control | What it does |
|---|---|---|
| 8 | **Align on Sync 1 / 2 / 3** | Which sync point is `t = 0`. Sync 2 and 3 are only available when every layer has one (set in the Clip Editor). Aligning on a mid-course gate shows how runs compare from that point on. |
| 9 | **♪ Sync by sound** | For cameras at different spots: lines every layer up with layer 1 on a sound both recorded (start beep, clap, whistle) and sets each layer's frame offset, counted from Sync 1 (the view goes back to it). A report appears with an **Undo** button. |
| 10 | **Slalom 2 s pauses** | Applies the simulated pauses marked in the Clip Editor. Untick to play the runs straight through. |
| 11 | **Gate-lock** | Re-syncs every layer at each split gate, so each section of the course starts level. Shows section-by-section differences instead of the gap building up. |

### Quality page (PSNR / SSIM / VMAF)

![Quality page with numbered controls](../images/panel-quality.png)

| # | Control | What it does |
|---|---|---|
| 12 | **A** · **B** | The two layers to compare. A is the reference (the original), B is the encode. |
| 13 | **Compute** · sparkline choice | **Compute** measures PSNR and SSIM for every frame in the background (needs two layers). If B has another resolution it is resized to A's with the same bicubic method VMAF uses. The sparkline on the timeline shows **PSNR**, **SSIM** or **VMAF**. |
| 14 | **Run VMAF** · **Next worst frame ▶** | **Run VMAF** scores the encode the way streaming services do; it is slow and needs the `ffmpeg` program. **Next worst frame** jumps through the 10 worst frames for the metric the sparkline shows. |

After a scan, frame-size strips appear for A and B (red I frames, blue P frames, green B frames), with the bitrate, the keyframe interval and the type and size of the frames under the playhead. See [tutorial 6](../tutorials/06-compression-inspection.md).

### Export page

![Export page with numbered controls](../images/panel-export.png)

| # | Control | What it does |
|---|---|---|
| 15 | **Still (PNG)…** · **Report (PDF)…** | Save the current frame as a picture, with overlays and drawings. Or save a PDF report with a still, split times, speed graphs and the notes of each run. The report has no emojis and writes some letters without their accents (*ř* as *r*, *ł* as *l*). |
| 16 | **Video (MP4)…** · **For phones (MP4)…** | Export the comparison as an H.264 video: in full quality, or a small 720p one for WhatsApp, Instagram or email. For slow motion use [**Slow part ▾**](#slow-and-fast-parts) under the video. Where the video is slower or faster than it was filmed, its own sound is silent; voice notes are still heard. |
| 17 | **GIF…** | A short animated GIF without sound. It needs the `ffmpeg` program; keep the In / Out range short. |
| 18 | **Shape** · **Size** | The shape and size of the whole picture in exports. See [below](#shape-and-size-of-exports). |
| 19 | **[ In** · **Out ]** · **✕** | Limit video exports to part of the comparison: move the playhead and click **[ In**, then **Out ]**. The label shows the range (*Whole comparison* when none is set). **✕** clears it. |
| 20 | **Batch: comparison + each layer…** | Pick a folder; the comparison and each layer on its own are exported as separate videos, one after another. |

Exports run in the background, with progress and **Cancel** in the status bar at the bottom of the window. They always use full-resolution video, whatever the preview quality.

**Sound in exported videos** switches all sound of the videos you export on or off, that of the videos and the voices. It follows the sound button **🔊** under the video, and you can set it differently here. To keep only your voice, leave it on and drag **Video sound** to the left.

Below it are the two volumes: **Video sound** and **Voice** (notes and voice-overs). All the way to the left is *mute*. They are the same as on the Coach page and in [Settings](settings.md#sound), and count while playing too.

#### Shape and size of exports

- **Shape** is *Same as on screen* at first. With another one, the comparison is made as large as fits, and the rest of the picture is black. Two wide runs above each other fit well into 9:16 for a phone.
- **Size** is how many pixels the short side has: 720, 1080, 1440 or 2160. *As big as the picture is* enlarges nothing. Videos for phones and GIFs stay small.
- The line under the lists says how many pixels the export gets, and when it is **softer than filmed** because the picture is enlarged.

### Coach page

What you want to tell the paddlers: notes at moments of their runs, [slow and fast parts](#slow-and-fast-parts), and your own voice. At the bottom are the volumes of the videos and of the voices.

![Coach page with notes and voice-overs](../images/panel-coach.png)

#### Notes

Remarks that belong to one moment of a run, such as *late on the left stroke*: written, spoken, drawn, or all of it. They are the same notes as in the [Clip Editor](clip-editor.md#clip-page).

| Control | What it does |
|---|---|
| **Write note here… [A]** | Opens a small field under the video for a note at this moment. With more than one layer, first choose which run it is about; a run that has not started yet or is already over cannot be chosen. Hold the pointer over a name to see all of it. `Ctrl+Enter` or **Save note** saves it, `Enter` begins a new line, `Esc` leaves it. It is also saved if you change the tab, play a voice-over or close the project. If the run has a note here already, that one opens; saving it empty removes it. |
| The list | The notes of all compared clips in the order in which they come, with the time in the comparison. Each has the colour of its dot on the timeline, which is that of the layer. The note that the video shows just now is lighter. Hold the pointer over a note and its dot gets a border, or over a dot and its note gets one. Below a note stands how long its voice is, whether something is drawn in it, and whether it freezes the video. Click one to go there. **✎** changes it, **✕** removes it. `,` and `.` go to the previous and next note. |
| **Text size of notes** | Small, medium, large or very large, for all notes that have no size of their own. |

To move a note to another moment, drag its dot on the timeline. The thin bar beside a dot shows how long the note stays.

##### The note field

![The field of a note](../images/note-field.png)

| Control | What it does |
|---|---|
| **● Record voice** | Records you with the microphone. **■ Stop** ends it. After that you can hear it with **▶ Listen**, or take it away with **✕ Remove voice** and record it again. A voice note can be five minutes long. Not shown in builds without FFmpeg. |
| **+ Text** | Another text in the same note, up to ten. Each has a place and a size of its own: drag it on the video. With more than one, a button for each stands above the field: click it to change that text, or **✕** to remove the one in the field. Only the first has the paddler's name. |
| **Draw:** arrow, line, arc, pen, circle, point, angle | Pick one and draw on the video, on the run the note is about. Whatever you draw while the field is open belongs to the note: it shows only with it, and is drawn again before the viewer's eyes, one shape after the other (see **Drawing**). The dots pick the colour. **↶** takes the last shape back, **✕** all of them. |
| **Text** size | *As usual* is the size of all notes. Or choose one for this text. |
| **⤓** | Shown when the text was moved: puts it back at the bottom. |
| **Video: Keeps playing** or **Freezes** | **Keeps playing**: the video goes on while the note shows or is heard. **Freezes**: the video waits at this frame, all runs together, and goes on by itself when the time is over and you have finished speaking. |
| **Drawing** | How the drawing comes up with the note. *Normal* draws it again about as fast as by hand, *¼×* and *½× speed* slower, *2×* and *4× speed* faster. *At once* shows all of it together with the note. The next note begins with what you chose last. If the note is too short for it, the drawing goes faster. |
| **Shows for … s** | How long the note stays, in seconds. Empty is automatic: as long as it takes to read, 3 seconds at least, as long as your voice speaks, or long enough to draw everything and look at it. *auto 4.5* tells how long that is. Type a number from 0.5 to 60 for a time of your own. A voice is never cut short. |

**Move the text:** drag it on the video to where it does not cover the boat, while the video is paused. That works while you write and later, and exports have it in the same place.

You can change all of this later with **✎**. Drawings made with the tools in the **Draw** row while no note is open stay on the picture all the time, as before.

Pausing while the video is frozen and then playing goes on with the run, or first with the words that are left. To leave a voice out, step or click past it. The video's own sound is silent while a voice note speaks. Playing backwards or fast, and recording a voice-over, takes no notice of voices and freezes. **Show → Notes** switches them off with the notes.

##### Where notes show

While the comparison plays, a note shows at the bottom of the picture, or where you dragged it, starting at its moment, with the paddler's name in the layer's colour. In side by side, top/bottom, grid and pairs it shows on that run's own picture. While you drag the playhead or stand still, a note shows for as long as it lasts, with all of its drawing at once. A note that freezes the video shows on its own frame. **Show → Notes** turns them off, here, in theatre mode, in the pop-out viewer and in exports.

Videos you export freeze at the same notes and have the voices in them, with the sound of the video quietly below. A GIF has no sound: it shows only what is written.

In pictures and videos you export, the letters of a note are larger where the picture itself becomes small, for example with several runs side by side, so that it can be read on a phone. Emojis are left out there.

#### Voice-over

Talk a paddler through the comparison, and send it as a video. PaddleCompare keeps your voice, everything the picture does while you speak, and what you draw.

**Record**

1. Add the runs as layers and go to where you want to begin.
2. Click **Record**. macOS asks once whether the app may use the microphone. The recording starts with the first sound that arrives; until then it says *Waiting for the microphone…*.
3. Speak, and use the comparison as always: play at any speed, pause, step, drag the playhead, draw, show and hide layers, change the layout.
4. Click **Stop**, here or in the bar under the video.

- The bar beside the time shows how loud you are. If the microphone stays silent, the app says so. On a Mac, check then that PaddleCompare may use it: *System Settings → Privacy & Security → Microphone*.
- The videos make no sound while you record. You hear them again afterwards, and quietly in an exported video.
- Drawings appear later the way you drew them, stroke by stroke. **Undo** and **Clear** wipe them away from that moment on. Drawings that were there before you began are part of the recording too. What you draw while you record belongs to the recording and does not stay on the comparison.
- Going to another tab or to **Settings**, opening another project or closing the window ends the recording and keeps it.
- If the microphone is unplugged, or another one becomes the computer's own choice, the recording goes on with the one that is chosen now. If there is none, it ends, and what you said up to then is kept.

**The list of recordings**

| Control | What it does |
|---|---|
| Name | Click it to give the recording another name. |
| **▶ Play** · **■ Stop** | Plays the recording with the runs, layout and drawings it was made with, whatever the comparison shows now. You see the same pictures you spoke about, also after you moved In, Out, a sync point, a pause or a gate crossing of a clip. **Stop**, or any use of the playback controls, brings the comparison back as it was. |
| **Export video…** | Saves an MP4 at full size with your voice. Where the picture runs at normal speed, the sound of layer 1 is heard quietly under it. Videos with more than 60 pictures a second are saved with half as many, or a quarter. |
| **For phones…** | The same as a small 720p video for WhatsApp, Instagram or email. |
| **✕** | Removes the recording, after asking. *Undo* brings it back. |

If a clip in a recording is deleted from the project, the recording plays without it and says so. When the last of its clips is deleted, the recording goes too.

**Where the sound is.** The recordings are `.m4a` files in a folder beside the project, named after it: `Sunday voice-overs` for `Sunday.vcproj.json`. If you move the project yourself, move this folder with it. **Save as…** gives the new project its own copy. Until you save for the first time, the sound is in the app's own data folder. The app never deletes a file from the folder beside your project, not even when you remove a recording.

*File → Share project…* puts the recordings into the shared file. If you share only the runs in Overlay & Compare, recordings that also show other runs stay behind. A recording made before you shortened a run still shows the longer one, so the shared video has that part too.

Voice-overs need a version of the app with FFmpeg, as every download has. On Linux they also need PipeWire's `pw-record` program (package `pipewire-utils` on Fedora, `pipewire-bin` on Debian and Ubuntu).

## The tool row

### Draw

![Draw tools](../images/strip-draw.png)

| # | Tool | Key | How to use it |
|---|---|---|---|
| 1 | **Line** | `Q` | Drag a straight line. |
| 2 | **Point** | `W` | Click to drop a dot. |
| 3 | **Arrow** | `E` | Drag from tail to head. |
| 4 | **Pen** | `R` | Draw freehand. |
| 5 | **Circle** | `T` | Drag from the centre to the edge. |
| 6 | **Angle** | `Y` | Click one arm, the vertex, then the other arm. The angle is written at the vertex (for example paddle or body angle). |
| 7 | **Text** | `U` | Type the note in the box that appears, then click where it goes. |
| 8 | **Arc** | `I` | A bent arrow, for example for the line round a gate. Click where it starts, click where it ends, move the pointer to bend it, and click again. |
| 9 | **Distance** | `M` | Drag between two points. Shows metres when the camera spot has a speed calibration. |
| 10 | Colours | | Yellow, red, blue or white for the next drawing. |
| 11 | **◉ Show** | | Show or hide all drawings. |
| 12 | **⧉ All clips** | | In side by side, top/bottom, grid and pairs: a drawing made on one clip shows on every clip in the same spot. Off: it stays on the clip it was drawn on. |
| 13 | **↶ Undo** | | Remove the last drawing. |
| 14 | **✕ Clear** | | Remove every drawing. |

Press `Esc` to put the pen down. Drawings are saved with the project. In a narrow window the tools show only their icon and key; hover over one for its name.

### Layout

![Layout tools with ghosts on](../images/strip-layout.png)

| # | Control | What it does |
|---|---|---|
| 1 | **▣ Overlay** | Clips stacked on top of each other, with opacity and blend modes. Only this layout has the wipe and the HUD box. |
| 2 | **◫ Side by side** | Each clip in its own column. |
| 3 | **⬓ Top / bottom** | Each clip in its own row. |
| 4 | **⊞ Grid** | Clips in a grid, for three or more. |
| 5 | **⧉⧉ Pairs** | The base clip overlaid with each of the others in turn: A with B next to A with C. See [Pairs](#pairs). |
| 6 | Shape | The picture shape of all runs in this comparison. *Each clip's own* at first. See [Picture shapes](#picture-shapes). |
| 7 | **⁂ Ghosts** | Strobe effect: faint copies of earlier frames show the boat's path. |
| 8 | Ghost count | How many ghost copies (1–12). |
| 9 | Ghost spacing | How many frames apart the copies are (1–30). |
| 10 | **⧉ Zoom in corner** | Shows a zoomed layer in a corner window (picture-in-picture) and keeps the main view whole. Needs a layer with **⌕ Zoom** on. |

#### Picture shapes

Each clip can have a [picture shape](clip-editor.md#picture-shape) of its own. The list in the tool row gives all of them one shape for this comparison: *As filmed*, a common one, or one you type. The clips keep theirs, and **Each clip's own** brings them back.

- **Side by side, top/bottom and grid:** a run whose shape is different from the others' gets dark bars beside it. If you would rather have no bars, choose *All get the lowest layer's shape* in [Settings](settings.md#overlay--compare-display).
- **Overlay and pairs:** the lowest layer decides. The others show the same part of the river, so that the runs stay lined up.
- Each run follows its own boat, or stays where its box was put in the Clip Editor.

#### Pairs

With three runs on top of each other it can be hard to tell who is who. **Pairs** keeps it to two boats at a time: the base clip (top of the list) with the second one, and beside it the base clip with the third. More clips give more pairs, in a grid.

![Two pairs: the base run with each of the others](../images/pairs.jpg)

*Three runs in pairs, with **Solid boats** on. The red boat is the same run in both pictures.*

- To compare everyone with another run, move that clip to the top of the list.
- An even stack (100, 50, 33 %) shows each pair half and half. The **Opacity** sliders still work: right for more of that clip, left for more of the base clip.
- Blend modes and **Solid boats** work as in the overlay. The wipe is not used.
- Every pair shows the gates, the times and the drawings of its own two runs. A drawing made on a pair belongs to the second clip of that pair, unless **⧉ All clips** is on.

### Inspect

![Inspect tools](../images/strip-inspect.png)

| # | Control | What it does |
|---|---|---|
| 1 | **◧ Wipe** | Split screen (overlay layout only): the base layer on one side of a divider, the other layers on the other. Drag the divider's handle. |
| 2 | **↔ / ↕** | Switch the wipe between a vertical and a horizontal divider. |
| 3 | **⌕ Loupe** | A magnifier that follows the pointer, showing single pixels, for checking fine detail. |
| 4 | Loupe zoom | Click to cycle 2×, 4×, 6× and 8×. |
| 5 | **□ Stabilise** | Cancels camera shake using the ROI Lock box set in the Clip Editor. |

### Show

![Show switches](../images/strip-show.png)

What is drawn over the video, here and in exports.

| # | Control | What it does |
|---|---|---|
| 1 | **∿ Track line** | The path each tracked boat has travelled so far. |
| 2 | **⫽ Line difference** | Racing lines: colours each run's line green where it follows layer 1's line and red where it runs wide. Same camera spot only. |
| 3 | **≈ River features** | Show the mapped currents, eddies, wave trains and apexes. |
| 4 | **∡ Hull pitch meter** | The bow-to-stern arrow and hull pitch angle. |
| 5 | **┃ Sync markers** | The purple sync and alignment lines. Hiding them keeps the runs synced. |
| 6 | **‖ Split gates** | The start, split and finish gates drawn in the Clip Editor. |
| 7 | **⏱ Split-time HUD** | The race clock box. In side by side, top/bottom, grid and pairs it is each clip's time line. |
| 8 | **✎ Notes** | The [notes](#notes) at moments of the runs, with their voices and freezes. |

The defaults for most of these toggles are set in [Settings](settings.md).

## Other layouts

![Side by side with drawings copied to both clips](../images/side-by-side-telestrator.jpg)

*Side by side, with an arrow, an angle (60.4°) and a circle. **All clips** is on, so each drawing shows on both runs.*

![Overlay with ghosts and speed graph](../images/ghosts.jpg)

*Overlay with **Ghosts** (6 copies, 5 frames apart) and the **Speed** graph. Layer 1 is in a simulated pause (**PAUSE** on its layer card and in the HUD).*

![Wipe between two runs](../images/wipe.jpg)

*The **Wipe** divider: layer 1 (Adam) on the left, layer 2 (Fraser) on the right.*

## Keyboard shortcuts in this tab

`Space` play/pause · `←` `→` step (`Shift` ×10) · `J` `K` `L` shuttle · `B` loop · `[` `]` loop from / to here · `A` note · `,` `.` previous / next note · `Q W E R T Y U M` drawing tools · `Esc` put the pen down · `+` `−` `Ctrl+0` zoom · `F` theatre · `F11` full screen · `Ctrl+Z` / `Ctrl+Y` undo/redo.
