# Changelog

What changed for people who use PaddleCompare, newest first.

## Not released yet

### Tracking, speed and GPS

- Auto-tracking follows the boat much better when the camera stands still. It now
  learns what the river looks like without the boat. It used to stick to the bank
  behind the boat, most of all when the boat came towards the camera.
- When a splash or a wave hides the boat for a moment, tracking goes on and marks
  the points after it to check. It also marks points whose bow or stern lies in
  spray instead of on the boat.
- *Calibrate speed → Use the boat* can measure with the boat in every frame, so
  speeds are right for a boat that comes nearer or goes away.
- Speed from the GPS of the GoPro HERO13 is read.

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
