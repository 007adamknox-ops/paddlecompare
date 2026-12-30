![Two wildwater kayaks, Adam and Fraser, from two runs laid over each other in PaddleCompare](docs/images/readme-banner.jpg)

# PaddleCompare

Compare kayak runs on video, frame by frame: lay them over each other or side by
side, time the splits, track the boat, measure its speed, draw on the picture,
write notes, talk a paddler through it and export the result. It can also compare encodes of the same video, to check
compression. Free, for Windows, macOS and Linux.

Your video files are never changed.

## Download

| Your computer | Click to download |
|---|---|
| **Windows** | [Installer for Windows](https://github.com/007adamknox-ops/paddlecompare/releases/latest/download/PaddleCompare-win-Setup.exe) |
| **Mac with an Apple chip** (M1 or newer) | [Installer for Apple chip](https://github.com/007adamknox-ops/paddlecompare/releases/latest/download/PaddleCompare-osx-arm64-Setup.pkg) |
| **Mac with an Intel processor** | [Installer for Intel](https://github.com/007adamknox-ops/paddlecompare/releases/latest/download/PaddleCompare-osx-x64-Setup.pkg) |
| **Linux** | [AppImage](https://github.com/007adamknox-ops/paddlecompare/releases/latest/download/PaddleCompare.AppImage) |
| **Fedora 45** | [the `.rpm` file of the newest release](https://github.com/007adamknox-ops/paddlecompare/releases/latest) |

Not sure which Mac you have? Open the Apple menu and choose *About This Mac*.

Windows and macOS show a warning the first time. [Install](#install) says what to
click. Then the [user guide](docs/README.md) takes you through your first
comparison.

![The Clip Editor with gates, river features and a tracked boat](docs/images/clip-editor.jpg)

## Features

**Smooth playback, also on weaker laptops**
- Low-resolution preview: watch in 540p, 720p or 1080p while you work. Exports still use the full quality.
- Small preview copies of your videos, made in the background, for quick loading and scrubbing
- Drops to 720p by itself when the computer can't keep up
- Uses the graphics card to decode video where it can

**Playback**
- Frame by frame, forwards and backwards
- Slow motion in the comparison: 0.1×, 0.25× and 0.5×
- Slow or fast parts, from 1/10 to 4 times the speed: slow down for the gate, hurry through the rest
- Loop a whole run, or just one section or gate
- Zoom and pan, full-window theatre mode, and a second window for a TV or projector

**Videos and clips**
- Several videos in one project
- Cut runs into clips without changing the original video
- Auto-split: finds the runs in a long recording for you
- Save clips in groups, such as *K1 Men* or *Morning session*, and load a group in one click
- Paddler, discipline, boat class and notes for each run

**Compare runs**
- Overlay, side by side, top and bottom, grid or pairs
- Line runs up on a start line, a gate or a sound such as the start beep
- Adjust how see-through each run is, or use *Solid boats* to keep every boat clear and blend only the river
- Use *Match backgrounds* to lay runs over each other when the camera turned or zoomed to follow the boat
- Split-screen wipe, magnifier, ghost trail and camera-shake correction
- Close-up that follows the boat
- Square, 4:3, 9:16 or any other picture shape, for each run, the comparison and exports
- Straight pictures from GoPros and other wide-angle cameras

**Times and penalties**
- Start, split and finish gates drawn on the video
- Live race clock with splits and the gap between runs
- Slalom penalties, and simulated 2-second pauses that show what a touch costs
- Leaderboard, time lost at each gate, and each paddler's *perfect run*
- Read official times from a results list (PDF or CSV)

**Boat and technique**
- Automatic boat tracking, with the line each boat took
- Speed in m/s or km/h, from the track or a GoPro's GPS
- Graphs of speed, gap and stroke rate
- Hull pitch, and paddle and body angles
- Map currents, eddies, waves and the ideal line

**Coaching**
- Draw lines, arrows, circles, angles, distances and text on the video
- Notes at any moment, written, spoken or drawn, which can freeze the video
- Notes in the size you like, with one or several texts: drag each text on the video, and the note along the timeline
- Voice-over: talk and draw while the video plays, then send it as a video

**Export and share**
- Video (MP4) with sound, also in slow motion or as a small file for phones
- Separate volumes for the videos and your voice
- Pictures, GIFs, PDF reports and spreadsheets (CSV)
- Share a project and its videos as one file

**Also**
- Undo and redo, crash recovery, light and dark theme, keyboard shortcuts
- Compare video quality: PSNR, SSIM and VMAF
- Free and open source, for Windows, macOS and Linux

## Headcam and GoPro footage

Runs filmed from the boat can be compared too. Show each run in its own tile, in
a grid or side by side, and line them up at the same moment to see where the
line, the boat angle or the strokes differ. Drawings help: here an arrow is
drawn along the boat in each of three runs.

![Three headcam runs in a grid, with a yellow arrow drawn along the boat in each](docs/images/headcam-grid-arrows.jpg)

| The same moment without the arrows | A moment later, with the layouts to choose from above the video |
|---|---|
| ![The three headcam runs in a grid, without drawings](docs/images/headcam-grid-plain.jpg) | ![The three headcam runs in a grid, with the Layout buttons: Overlay, Side by side, Top / bottom, Grid and Pairs](docs/images/headcam-grid-later.jpg) |

All three pictures show the grid. *Side by side* puts the runs next to each other
in one row.

A GoPro's wide lens bends straight lines. The app can take that out: it offers it
when you import videos straight from the camera, and for edited videos there is a
switch and a slider on the *Zoom* page.

## User guide

The [user guide](docs/README.md) has a quick start, step-by-step tutorials and
a page for every screen. The same guide is in `docs/word` as Word documents.

## Install

The Windows and Mac versions are new. Every release is installed, opened and
updated on test computers first, but few people have used them yet: please
[say so](https://github.com/007adamknox-ops/paddlecompare/issues) if something
does not work.

### Windows

Windows does not know who made it and
says it protected your PC: click *More info*, then *Run anyway*. It installs for
you only and needs no administrator.

### Mac (macOS 12 or newer)

macOS does not know who made it either, and refuses to open it at first:

1. Double-click the file, and close the message with *Done*.
2. Open *System Settings → Privacy & Security*, scroll down to the message about
   PaddleCompare and click *Open Anyway*. Before macOS 13 this is in *System
   Preferences → Security & Privacy → General*.
3. In the installer, *Change Install Location… → Install for me only* puts the app
   where it can update itself without an administrator's password.

### Linux: the AppImage

For any recent system (Ubuntu 22.04, Debian 12, Fedora 36 or newer). It is one
file with everything in it. Put it in a folder of your own, for example
`~/Applications`, allow it to run (in the file manager under *Properties*, or as
below) and double-click it:

```bash
chmod +x PaddleCompare.AppImage
```

Sound during playback uses `pw-cat`, which most desktops have: the package is
`pipewire-bin` on Debian and Ubuntu, `pipewire-utils` on Fedora. On AMD and Intel
graphics, decoding video on the card needs libva 2.21 or newer; otherwise the
processor does it.

### Fedora 45: the RPM

```bash
sudo dnf install ./paddlecompare-*.x86_64.rpm
```

It uses the FFmpeg libraries and the `ffmpeg` program. Either
[RPM Fusion](https://rpmfusion.org)'s `ffmpeg` or Fedora's own `ffmpeg-free`
provides them. With `ffmpeg-free` some formats cannot be read or written.

From 0.3.0 on, new versions come with your system's other updates (`sudo dnf
upgrade`, or the *Software* app). The first time, `dnf` asks whether to trust the
key of "PaddleCompare releases". Its fingerprint is
`1CD1 80A3 AD33 E7B9 3BA9 9033 E901 592E EAE2 EA06`.
If you have an older version, install the new one by hand once. To keep a version,
write `enabled=0` in `/etc/yum.repos.d/paddlecompare.repo`.

### New versions

`paddlecompare --version` tells which version you have; the
[changelog](CHANGELOG.md) says what is new in it. The app asks GitHub for a newer
version when it starts and tells you if there is one; *Settings → General → New
versions* turns that off. The RPM is updated by Fedora. All others have FFmpeg in
them and update themselves.

## Author

PaddleCompare is made by Adam Knox. Its window is drawn with
[Slint](https://slint.dev).

## Licence

Either the [MIT licence](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), whichever you prefer.

The AppImage and the installers for Windows and macOS also contain FFmpeg built
with x264, so those downloads as a whole are under the [GNU GPL, version 3](https://www.gnu.org/licenses/gpl-3.0.html).

The symbols on the buttons come from Google's Noto fonts, under the
[SIL Open Font License](ui/fonts/OFL.txt).

## For developers: build from source

You only need this to change the app. It is written in Rust with
[Slint](https://slint.dev).

Install a [Rust toolchain](https://rustup.rs) (1.95 or newer) and the
libraries the app is built with. `ffmpeg-devel` comes from
[RPM Fusion](https://rpmfusion.org); Fedora's own `ffmpeg-free-devel` also works.

```bash
sudo dnf install gcc gcc-c++ clang-devel pkgconf-pkg-config ffmpeg-devel fontconfig-devel freetype-devel libxkbcommon-devel wayland-devel libX11-devel
```

```bash
cargo run --release
```

You can give it a project or videos to open: `cargo run --release -- run1.mp4 run2.mp4`.

To have it among your applications with its icon, without the RPM, run this
after a release build, and again after each new one (`--remove` takes it out):

```bash
packaging/install.sh
```

While the app runs it uses two programs, both part of a normal Fedora desktop
or installed with the RPM: `ffmpeg` (GIF export and VMAF) and `pw-cat` from
`pipewire-utils` (sound during playback, and recording a voice-over as
`pw-record`).

### Check a change

```bash
cargo clippy --all-targets -- -D warnings
```

```bash
cargo test
```

Both also have to pass with `--no-default-features`, which leaves FFmpeg out.
[CLAUDE.md](CLAUDE.md) describes how the code is laid out.
