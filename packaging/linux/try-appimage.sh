#!/usr/bin/env bash
# Runs the AppImage and lets it update itself:
#   packaging/linux/try-appimage.sh OUTPUT NEWER_OUTPUT
# (folders made by appimage.sh, the second with a higher version). Needs a
# screen, such as xvfb-run's. For CI: it ends every running copy of the app.
set -euo pipefail
new_output="$(realpath "$2")"
home="$(mktemp -d)"
export XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" XDG_CACHE_HOME="$home/cache"
app="$home/My apps/PaddleCompare.AppImage"
install -Dm755 "$1/PaddleCompare.AppImage" "$app"
cd "$home"
version() {
  rm -rf squashfs-root
  "$app" --appimage-extract usr/bin/sq.version > /dev/null 2>&1 &&
    sed -n 's:.*<version>\(.*\)</version>.*:\1:p' squashfs-root/usr/bin/sq.version
}
running() { pgrep -xc paddlecompare || true; }
stop() { pkill -x paddlecompare || true; sleep 2; }
fail() { echo "FAILED: $1" >&2; cat "$home/log" >&2 2> /dev/null || true; stop; exit 1; }

# Not with the FFmpeg it was built with: it has to come along.
unset LD_LIBRARY_PATH FFMPEG_DIR
export PATH=/usr/bin:/bin
"$app" --version | grep "PaddleCompare" || fail "does not start"
old="$(version)"

"$app" > "$home/log" 2>&1 &
sleep 15
[ "$(running)" = 1 ] || fail "the window does not stay open"
pid="$(pgrep -x paddlecompare)"
grep -q '/\.mount_.*/usr/lib/libavcodec\.so' "/proc/$pid/maps" || fail "not the FFmpeg that comes with it"
grep -q '/\.mount_.*/usr/lib/libavfilter\.so' "/proc/$pid/maps" || fail "not the FFmpeg that comes with it"
"$(dirname "$(readlink "/proc/$pid/exe")")/ffmpeg" -hide_banner -filters | grep libvmaf > /dev/null || fail "no VMAF"
echo "Version $old runs"

mkdir -p "$home/cache/paddlecompare/updates"
cp "$new_output"/PaddleCompare-*-full.nupkg "$home/cache/paddlecompare/updates/"
"$app" >> "$home/log" 2>&1 &
sleep 15
[ "$(running)" = 2 ] || fail "a second copy does not stay open"
[ "$(version)" = "$old" ] || fail "updated although another copy was open"
echo "No update while two copies are open"

stop
"$app" >> "$home/log" 2>&1 &
for _ in $(seq 60); do
  sleep 2
  new="$(version || true)"
  [ -z "$new" ] || [ "$new" = "$old" ] || break
done
sleep 10
[ -n "$new" ] && [ "$new" != "$old" ] || fail "not updated"
[ "$(running)" = 1 ] || fail "not started again after the update"
[ ! -e /var/tmp/velopack ] || fail "something was left where everyone can write"
echo "Updated to $new and started again"
stop
rm -rf "$home"
