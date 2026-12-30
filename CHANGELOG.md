# Changelog

What changed for people who use PaddleCompare, newest first.

## 0.5.0 (not published yet)

What coaches asked for after trying 0.4.0.

### New

- **Several texts in one note.** **+ Text** adds another one, with a size and a place of
  its own. `Enter` begins a new line; `Ctrl+Enter` or **Save note** saves the note.
- **Arc.** A bent arrow, for example for the line round a gate: click where it starts,
  click where it ends, bend it, and click again. For notes and for drawings (key `I`).
- **Sound in exported videos** can be switched off on the *Export* page. It follows the
  sound button under the video.
- **One speed for the whole clip**, or for all runs, in **Slow part ▾**.

### Changed

- While you drag the playhead or stand still, a note shows for as long as it lasts, and
  not only on its first frame. A thin bar on the timeline shows how long that is.
- The dots of notes on the timeline have the same colours as the list. Hold the pointer
  over a note to see its dot, or over a dot to see its note.
- In theatre mode, notes stay above the bar at the bottom while it shows.
- The speeds 1×, ½× and ¼× are gone from the *Export* page: **Slow part ▾ → All of the
  runs** does the same, and you see it before you export.

### Fixed

- Videos were exported with sound although the sound was switched off.

Projects with an arc, or with several texts in a note, need this version. All others open
as before.

## 0.4.0 (28 December 2026)

Seven things a coach asked for after trying 0.3.0.

### New

- **Slow and fast parts.** Show a part of a clip at 1/10, ¼, ½, 2 or 4 times the speed:
  **Slow part ▾** under the video, in the Clip Editor and in Overlay & Compare. Drag its
  ends on the timeline. In a comparison all runs slow down together, split times stay
  those of the race, and exported videos have the parts in them.
- **Draw in a note.** The field of a note has an arrow, line, pen, circle, point and
  angle. What you draw shows only with that note, while the video waits or plays on, and
  is drawn again shape by shape, slower or faster if you like, or is there at once.
  Other drawings stay on the picture as before.
- **Move the text of a note.** Drag it anywhere on the video. Exports have it there too.
- **Text size of notes.** Small, medium, large or very large: one size for all notes on
  the *Coach* page, and another for a single note if you like.
- **Drag notes along the timeline** to another moment.
- **Zoom in on the timeline** with the mouse wheel or **+** under it, to see and drag
  what lies close together. The filmstrip and the speed graph follow.
- **All drawing tools in theatre mode and full screen.** The new **Draw** button in the
  bar at the bottom brings them up at the right edge of the video.
- **Two volumes**, for the sound of the videos and for your voice, while playing and in
  exports. All the way down is mute. They are on the *Coach* and *Export* pages and in
  Settings.

### Changed

- A video that is slowed down is silent now, while playing and in exports: it only
  buzzed. Voice notes are still heard.
- The *Export* page comes last, after *Coach*.
- *About* is at the top of Settings, and in the new **Help ▾** menu of the toolbar.
- The field of a note is under the video now, so that you can draw on all of it.

### Fixed

- The bar at the bottom of theatre mode flickered, and went away while the mouse was on
  its buttons or its **Loop** menu was open.

Projects with slow or fast parts, or with notes that are drawn in, moved or have a size
of their own, need this version. All others open as before.

## 0.3.0 (27 December 2026)

### New

- **Match backgrounds.** Overlay runs filmed by a camera that turned and zoomed to
  follow the boat: every run is shown with the bank, trees and rocks in the same place.
  Where the app is not sure, you click a few fixed things in both runs.
- **Tracking with a moving camera.** *Auto-track* now allows for a camera that turns or
  zooms. The points are less exact than with a camera that stands still.
- **Straight pictures from a GoPro.** Takes out the bend of a wide-angle lens. The app
  offers it for videos straight from the camera; edited videos have a switch and a
  slider on the *Zoom* page. Everything you marked moves along.
- **Picture shapes.** Give a run a square, 4:3, 3:4, 9:16 or any other shape on the
  *Clip* page. The picture follows the tracked boat, or you drag it to its place. In
  Overlay & Compare one shape can count for all runs, and an exported video can have a
  shape and size of its own, for example 9:16 for phones.
- **Updates on Fedora.** The RPM now adds its own update source, so later versions come
  with your system's other updates. This version has to be installed by hand once more.

Projects with picture shapes, straightened videos, clicked points, or voice-overs that
show matched backgrounds need this version. All others open as before.

### Fixed

Found by going through the whole app:

- After opening another project, a run could show the video of the project that was open
  before.
- *Undo* after going to another run could make the run a part of the wrong video. It also
  lost videos again that you had found with *Locate…*.
- Two gates with the same name mixed up their times in the leaderboard and the report,
  and a new gate could get a name that was taken.
- The leaderboard sorts penalties by their seconds, and runs without a value come last.
- The chart of time lost at each gate, and the split times in the report, left out runs
  if the first run had no time at some gate.
- The PDF report cut off long notes on a run. They get a page of their own now.
- In side-by-side layouts a run could have the name and times of another one with the
  same colour, for example with seven or more runs.
- The picture quality check compared pictures that do not belong together if one run
  starts or ends before the other. It also went on after another group was loaded.
- **Sync by sound** gave a wrong result while the runs were lined up on sync 2 or 3.
- A bow or stern point that you moved by hand stayed on the list of points to check,
  and *Smooth track* moved it again.
- A name with a dot in it, such as "Run 1.2", lost its ending when exporting.
- Videos that you add while small preview files are being made get theirs too.
- On Windows a project could fail to save while a virus scanner was looking at it. Saving
  through a link no longer replaces the link.

## 0.2.1 (25 December 2026)

### New

- **Freeze the video at a note.** Each note has the choice between *Keeps playing* and
  *Freezes*. Frozen, the video waits at that picture while the note shows and then
  goes on by itself, with all runs in step. Exported videos do the same.
- **Speak a note.** *Record voice* in the note field: a short voice note at one moment
  of a run, instead of the written one or with it. It is heard while the video plays
  on, or the video freezes until you have finished.
- **How long a note shows** now depends on how much there is to read, and you can set
  the seconds yourself.

### Fixed

- The buttons of popups did not react to the mouse, for example *Save* and *Don't
  save* when closing the app, or *Remove* for a voice-over. Only the keyboard worked.

Projects with frozen, spoken or timed notes need 0.2.1. All others open as before.

## 0.2.0 (25 December 2026)

For coaches: write and say what you see, at the moment it happens, and put the
official times beside your own.

### New

- **Notes at a moment.** Write "late on the left stroke" at the picture where it
  happens (`A`). Notes stand on the timeline and in a list to jump from, show over
  the video when their moment comes, and are in the PDF report and in videos you
  export.
- **Voice-over with drawing.** *Overlay & Compare → Coach → Record*: speak while
  you play, pause, go back and draw. PaddleCompare plays it back just like that,
  with every line drawn as you drew it, and makes a video of it to send.
- **Official times.** *File → Official times…* reads the results list of a slalom or
  wildwater race, a PDF or CSV file, and finds your runs in it. The leaderboard and
  the PDF report show the official time and its penalties beside the time you
  measured. Where the app is not sure it says what to check. Other people's names
  and times are not kept.

### Fixed

- Sound recorded at less than 48 kHz could lose its end in exported videos, during
  playback and in shared projects.
- The sound of some camera files (`.ts`, `.mts`, `.m2ts`) came more than a second
  late. If you lined such a video up with **Sync by sound**, please do that once more.
- Videos that say they are longer than they are, for example after cutting them
  without encoding again, can be exported and shared to their end.
- The PDF report shows names such as *Šárka* or *Łukasz* readably, no longer with a
  question mark.
- An export takes the comparison as it is when you click, also if something changes
  while you choose where to save it.
- A new name of a marker or gate is kept when you click somewhere else, not only
  after Enter.
- *Share project* with only the runs in the comparison leaves out drawings on the
  other runs.

Projects that use none of this can still be opened with 0.1.x. Those that do need
0.2.0.

## 0.1.2 (25 December 2026)

Send a whole project to somebody else, see what your best run could have been,
and smoother playback on computers with little to spare.

### New

- **Share a project as one file.** *File → Share* puts the project and its
  videos into one `.paddlecompare` file: only the runs, cut out and made smaller,
  or the whole original videos. Whoever gets it opens it with a double-click.
- **Perfect run.** The leaderboard adds up the best time on every part of the
  course from all of a paddler's runs, and shows where there is time to gain.
- **An example project** to try things out on: three drawn runs, already cut,
  tracked and timed. *File → Open the example project*.
- **Report a problem.** *Settings → About* and every error message put together a
  text about the app and your computer that you can read, change and send. Names
  of people, videos and folders are left out, and nothing is sent by itself.

### Fixed on Windows

- Signing out or shutting down with unsaved work now stops and asks.
- An export over a file that is open in a player is no longer lost: it is saved
  beside it under a free name, and the app says so.

### Smoother playback

- When playback cannot keep up at the 1080p preview, the app goes over to the
  small copies of the videos (720p) by itself and says so. They were made all
  along, but only used if you chose 720p or 540p. *Preview ▾* goes back to the
  larger picture and has a switch for it.
- The small copies are made with the help of the graphics card where it can
  decode the video.

## 0.1.1 (24 December 2026)

Better tracking and speed, measured on real runs; what a second review of the app
found; and small problems left from the check before 0.1.0.

### Tracking, speed and GPS

- Auto-tracking follows the boat much better when the camera stands still. It now
  learns what the river looks like without the boat. It used to stick to the bank
  behind the boat, most of all when the boat came towards the camera.
- When a splash or a wave hides the boat for a moment, tracking goes on and marks
  the points after it to check. It also marks points whose bow or stern lies in
  spray instead of on the boat.
- *Calibrate speed → Use the boat* can measure with the boat in every frame, so
  the speed no longer grows just because the boat comes nearer.
- Speed from the GPS of the GoPro HERO13 is read.

### Your files are safer

- A clip you are still cutting counts as unsaved work. Closing the app, opening
  another project and installing an update ask about it, and it is in the
  crash-recovery copy.
- After *Don't save* your work stays until the other project is really open. If
  you cancel the file window, or the file cannot be read, nothing is lost.
- Changes made while the file window is on screen are asked about too.
- Saving asks first if the project file was changed since you opened it, in a
  second window or on another computer. It used to replace those changes without
  a word.
- Opening another project while the save dialog is still on screen no longer
  saves that project under the name you chose for the first one. Nothing is
  saved, and the app says so.
- A saved project is on the disk, not only in the computer's memory, when the
  app says it is saved. A power cut right after can no longer lose it.
- If a video was replaced by a shorter one, the app says so when you open the
  project and asks you to check the clips cut from it. In, Out and Sync move to
  the new end; other marks after the end are removed.
- In the leaderboard's CSV file a name that starts with `=`, `+`, `-` or `@`
  gets an apostrophe in front, so a spreadsheet does not run it as a formula.

### Fixed

- The sound goes on when headphones are plugged in or taken out while a video
  plays (Windows). If the sound output keeps stopping, the app says so.
- A long sleep while a clip loops with sound no longer fills the computer's
  memory afterwards (Windows).
- Looking for or downloading a new version gives up after a minute without an
  answer, and the download can be cancelled.
- A project folder from Windows finds its videos in subfolders on a Mac and on
  Linux. *Locate…* finds the others in the same folder there too.
- Uninstalling on Windows also deletes the preview files, up to 20 GB.
- The title shows the "•" for unsaved changes at once after every change to a
  clip, such as a penalty.
- An error about saving or opening a project goes away by itself once the next
  save or open works.
- In the PDF report every run has its own colour, also without a comparison.
- When a project has both corrections and missing videos, the notice at the top
  names both.

### Easier to use

- The list of playback speeds in *Overlay & Compare* works from the keyboard:
  the arrow keys choose, and Enter or Esc closes it. The same goes for the lists
  of quality measurements, clip groups and *Save new marks to*.
- Small grey, amber and green text is easier to read, in both themes.
- In the narrowest window the panel on the right of the Clip Editor no longer
  reaches past the edge. To make room, *Loop* shows only its symbol in a window
  less than 1300 pixels wide.
- The line of keys under the video starts with "? all shortcuts", which used to
  be cut off.

## 0.1.0 (24 December 2026)

The first release. The points below were put right in the release audit
([docs/release/audit.md](docs/release/audit.md)).

### Your files are safer

- Exports (MP4, GIF, PNG, PDF, CSV) are written to a temporary file and only
  take the chosen name once complete. Cancelling or failing keeps the old file.
- An export or a saved project can no longer replace one of the project's own
  videos, and a project always gets a name ending in `.json`.
- Two copies of the app running at once each keep their own crash-recovery
  copy, instead of overwriting each other's.
- Closing the window while a video is being exported asks first.
- A settings file that cannot be read is kept under another name and reported,
  instead of being replaced without a word.
- Camera setups whose names differ only in symbols no longer replace each
  other, and names made only of symbols show up in the list.

### Fixed

- Auto-split, sync by sound, tracking, imports and quality measurements that
  were started in one project no longer change the next one you open.
- Tracking keeps adding points to its own clip while you look at another.
- *Track all clips* stops when you open another video or cut a new clip. It
  used to jump to its next clip and lose the one you were cutting.
- Tracking stays on the boat on moving water. It used to look at the water below
  the boat instead of the paddler, slide off, and call those points sure.
- When tracking loses the boat, for example behind a rock, it stops and marks the
  points since then to check. *Track all clips* leaves such a clip out until the
  points are put right.
- Videos with exactly 24, 30, 60, 120 or 240 frames per second keep that rate.
  They were taken for 23.976, 29.97 and so on: times were 0.1 % off, and the last
  frames of videos with more than about 500 frames could not be shown.
  Older projects are corrected when you open them, and saved previews are made
  again once.
- Calibrating from a boat whose bow and stern are at the same spot says so,
  instead of "Calibrated".
- Stopping the tracker and starting it again at once works.
- *Sync by sound* finds the right offset when the second camera started later.
- The Boat page shows at once that you calibrated from the boat, or removed the
  calibration.
- A video that is missing or cannot be read no longer keeps the others from
  getting their preview files.
- Closing the main window also closes the pop-out viewer and ends the app.
- A project file with In after Out no longer stops the app: the marks are put
  right and a notice asks you to check them.
- The `ffmpeg` program measuring VMAF ends when you cancel or close the app.

### Easier to use

- Buttons, tabs, lists and dialogs work from the keyboard: Tab moves, Space or
  Enter presses, and a ring shows where you are. In a dialog Enter is the main
  button and Esc cancels.
- The calibration wizard is readable in the light theme, and its number boxes
  fit.
- Long messages wrap instead of being cut off.

### Added

- Versions for Windows and for macOS 12 or newer, with an installer each. They
  are new and have hardly been used yet.
- An AppImage: one file that runs on any recent Linux.
- All three have FFmpeg in them and update themselves.
- The app tells you when there is a new version. It asks GitHub once at each
  start; *Settings → General → New versions* turns that off.
- `paddlecompare --version` and `--help`.
- The author, and the credit for the Slint toolkit, under *Settings → About*.
- An entry for software centres.
