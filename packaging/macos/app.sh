#!/usr/bin/env bash
# Builds the app and puts it into one bundle with everything it needs:
#   packaging/macos/app.sh FOLDER.app
# With FFMPEG_DIR set to a folder made by ffmpeg.sh. For this Mac's kind of
# processor, and for macOS 12 and newer.
set -euo pipefail
to="$1"
[ ! -e "$to" ] || { echo "$to is there already" >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=12.0
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"

# The sound library can also record what other apps play, which needs macOS
# 14.2. The app does not, so it must start without those functions (weak).
# RUSTFLAGS: without where the tests find FFmpeg.
RUSTFLAGS="" cargo rustc --locked --release --bin paddlecompare -- \
  -C link-arg=-Wl,-rpath,@executable_path/../Frameworks \
  -C link-arg=-Wl,-weak_framework,CoreAudio

programs="$to/Contents/MacOS" libraries="$to/Contents/Frameworks" rest="$to/Contents/Resources"
mkdir -p "$programs" "$libraries" "$rest"
install -m755 "${CARGO_TARGET_DIR:-target}/release/paddlecompare" "$FFMPEG_DIR/bin/ffmpeg" "$programs/"
for library in "$FFMPEG_DIR"/lib/lib*.dylib; do
  # Only under the name programs ask for: libavcodec.63.dylib, not
  # libavcodec.dylib or libavcodec.63.1.100.dylib.
  case "$(basename "$library")" in
    lib*.*.*.dylib) ;;
    lib*.*.dylib) install -m644 "$library" "$libraries/" ;;
  esac
done
install -m644 packaging/paddlecompare.icns README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE packaging/THIRD-PARTY.txt "$rest/"
install -m644 "$FFMPEG_DIR/LICENSE.txt" "$rest/LICENSE-FFmpeg.txt"
install -m644 ui/fonts/OFL.txt "$rest/LICENSE-symbols.txt"
install -m644 packaging/macos/Info.plist "$to/Contents/Info.plist"
for key in CFBundleShortVersionString CFBundleVersion; do
  plutil -replace "$key" -string "$version" "$to/Contents/Info.plist"
done

for file in "$programs"/* "$libraries"/*; do
  if otool -L "$file" | tail -n +2 | grep -vE '^[[:space:]]+(@rpath/|/usr/lib/|/System/Library/)'; then
    echo "$file needs the above, which other Macs do not have" >&2
    exit 1
  fi
done
if nm -m "$programs/paddlecompare" | grep 'ProcessTap' | grep -v ' weak '; then
  echo "The app would not start before macOS 14.2" >&2
  exit 1
fi
