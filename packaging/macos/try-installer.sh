#!/usr/bin/env bash
# Installs the app for this user, opens it as the Finder does and lets it update
# itself:
#   packaging/macos/try-installer.sh OUTPUT NEWER_OUTPUT PICTURE.png
# (folders made by installer.sh, the second with a higher version). Leaves a
# picture of the screen with the app on it. For CI: it ends every running copy
# of the app.
set -euo pipefail
picture="$3"
app="$HOME/Applications/PaddleCompare.app"
programs="$app/Contents/MacOS"
data="$HOME/Library/Application Support/paddlecompare"
updates="$HOME/Library/Caches/velopack/PaddleCompare/packages"
version() { sed -n 's:.*<version>\(.*\)</version>.*:\1:p' "$app/Contents/Resources/sq.version"; }
running() { { pgrep -x paddlecompare || true; } | wc -l | tr -d ' '; }
stop() { pkill -x paddlecompare || true; sleep 2; }
# Without it macOS gives the app only silence, whatever the user allows.
may_listen() { codesign -d --entitlements - --xml "$app" 2> /dev/null | grep com.apple.security.device.audio-input > /dev/null; }
fail() { echo "FAILED: $1" >&2; screencapture -x "$picture" || true; stop; exit 1; }

installer -pkg "$(echo "$1"/PaddleCompare-*-Setup.pkg)" -target CurrentUserHomeDirectory
[ -d "$app" ] || fail "not installed"
codesign --verify --deep --strict "$app" || fail "the signature is broken: macOS would call the app damaged"
may_listen || fail "signed without the right to use the microphone"
"$programs/paddlecompare" --version | grep "PaddleCompare" || fail "does not start"
"$programs/ffmpeg" -hide_banner -filters 2> /dev/null | grep libvmaf > /dev/null || fail "no VMAF"
"$programs/ffmpeg" -hide_banner -encoders 2> /dev/null | grep libx264 > /dev/null || fail "no x264"
old="$(version)"
echo "Installed $old"

# With a project, as from "Open With" in the Finder.
stop
project="$HOME/Applications/try.vcproj.json"
echo '{"version": 1, "sources": [], "clips": [], "next_id": 1}' > "$project"
open -a "$app" "$project"
sleep 15
[ "$(running)" = 1 ] || fail "the window does not stay open"
lsof -p "$(pgrep -x paddlecompare)" | grep "$app/Contents/Frameworks/libavcodec" > /dev/null || fail "not the FFmpeg that comes with it"
grep -q try.vcproj.json "$data/recent.json" || fail "the project was not opened"
screencapture -x "$picture" || true
echo "The app runs and opened the project"

# A double-click on a shared project unpacks and opens it.
shared="$HOME/Applications/shared-try"
cp "$project" "$HOME/Applications/project.json"
(cd "$HOME/Applications" && zip -q "$shared.paddlecompare" project.json)
open "$shared.paddlecompare"
sleep 5
[ -f "$shared/shared-try.vcproj.json" ] || fail "a shared project does not open with it"
[ "$(running)" = 1 ] || fail "a shared project opened another copy"
echo "Shared projects open with it"
open -a "$app" "$project"
sleep 3

# Quit with Command+Q, or as from the Dock. The app notes where the user was.
ask() { perl -e 'alarm shift; exec @ARGV' 20 osascript -e "$1"; }
rm -f "$data/positions.json"
open "$app"
sleep 2
if ask 'tell application "System Events" to keystroke "q" using command down' || ask 'quit app "PaddleCompare"'; then
  sleep 5
  [ "$(running)" = 0 ] || fail "does not quit"
  grep -q try.vcproj.json "$data/positions.json" || fail "ended without tidying up"
  echo "Quits by itself"
else
  echo "Quitting was NOT tried: this Mac does not let scripts ask for it"
fi

stop
open "$app"
sleep 10
mkdir -p "$updates"
cp "$2"/PaddleCompare-*-full.nupkg "$updates/"
open -n "$app"
sleep 15
[ "$(running)" = 2 ] || fail "a second copy does not stay open"
[ "$(version)" = "$old" ] || fail "updated although another copy was open"
echo "No update while two copies are open"

stop
open "$app"
new=""
for _ in $(seq 60); do
  sleep 2
  # Empty while the app is being replaced.
  new="$(version 2> /dev/null || true)"
  [ -z "$new" ] || [ "$new" = "$old" ] || break
done
sleep 10
[ -n "$new" ] && [ "$new" != "$old" ] || fail "not updated"
[ "$(running)" = 1 ] || fail "not started again after the update"
codesign --verify --deep --strict "$app" || fail "the update broke the signature"
may_listen || fail "the update took away the right to use the microphone"
echo "Updated to $new and started again"
stop
rm -rf "$app" "$project"
