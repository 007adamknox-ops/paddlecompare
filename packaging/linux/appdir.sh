#!/usr/bin/env bash
# Builds the app and puts it into one folder with everything it needs:
#   packaging/linux/appdir.sh FOLDER.AppDir
# With FFMPEG_DIR set to an FFmpeg with bin, include and lib in it (see
# .github/actions/ffmpeg). It runs on systems as old as the one it is built on.
set -euo pipefail
to="$1"
[ ! -e "$to" ] || { echo "$to is there already" >&2; exit 1; }

# The app looks for FFmpeg beside itself, as the ffmpeg program does. The old
# kind of entry (no new-dtags) also counts for libraries that need another.
cargo rustc --locked --release --bin paddlecompare -- \
  -C 'link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib'

install -Dm755 -t "$to/usr/bin" "${CARGO_TARGET_DIR:-target}/release/paddlecompare" "$FFMPEG_DIR/bin/ffmpeg"
mkdir -p "$to/usr/lib"
for library in "$FFMPEG_DIR"/lib/lib*.so.*; do
  # Only under the name programs ask for: libavcodec.so.63, not .63.1.100.
  case "${library##*.so.}" in *.*) continue ;; esac
  install -m644 "$library" "$to/usr/lib/"
done

share="$to/usr/share"
install -Dm644 packaging/paddlecompare.desktop "$share/applications/paddlecompare.desktop"
install -Dm644 packaging/paddlecompare.xml "$share/mime/packages/paddlecompare.xml"
install -Dm644 packaging/paddlecompare.metainfo.xml "$share/metainfo/paddlecompare.metainfo.xml"
install -Dm644 packaging/paddlecompare.svg "$share/icons/hicolor/scalable/apps/paddlecompare.svg"
install -Dm644 packaging/paddlecompare-256.png "$share/icons/hicolor/256x256/apps/paddlecompare.png"
install -Dm644 -t "$share/doc/paddlecompare" README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE packaging/THIRD-PARTY.txt
install -Dm644 "$FFMPEG_DIR/LICENSE.txt" "$share/doc/paddlecompare/LICENSE-FFmpeg.txt"
install -Dm644 ui/fonts/OFL.txt "$share/doc/paddlecompare/LICENSE-symbols.txt"

# What an AppImage has at the top.
install -m755 packaging/linux/AppRun "$to/AppRun"
install -m644 packaging/paddlecompare.desktop packaging/paddlecompare.svg "$to/"
install -m644 packaging/paddlecompare-256.png "$to/.DirIcon"
