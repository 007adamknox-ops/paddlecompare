#!/usr/bin/env bash
# Puts everything the Windows app needs into one folder: packaging/windows/stage.sh FOLDER
# After `cargo build --release`, with FFMPEG_DIR set (see .github/actions/ffmpeg).
set -euo pipefail
to="$1"
ffmpeg="$(cygpath -u "$FFMPEG_DIR")"
mkdir -p "$to"
cp target/release/paddlecompare.exe README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE packaging/THIRD-PARTY.txt "$to/"
cp "$ffmpeg"/bin/*.dll "$ffmpeg"/bin/ffmpeg.exe "$to/"
cp "$ffmpeg"/LICENSE.txt "$to/LICENSE-FFmpeg.txt"
cp ui/fonts/OFL.txt "$to/LICENSE-symbols.txt"
