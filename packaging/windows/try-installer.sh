#!/usr/bin/env bash
# Installs the app on this computer, lets it update itself and removes it again:
#   packaging/windows/try-installer.sh OUTPUT NEWER_OUTPUT PICTURE
# (folders made by installer.sh, the second with a higher version). PICTURE.png
# becomes a picture of the screen with the app on it. For CI: it ends every
# running copy of the app.
set -euo pipefail
picture="$(cygpath -aw "$3")"
home="$(cygpath -u "$LOCALAPPDATA")/PaddleCompare"
app="$home/current/paddlecompare.exe"
version() { sed -n 's:.*<version>\(.*\)</version>.*:\1:p' "$home/current/sq.version"; }
running() { tasklist //FI "IMAGENAME eq paddlecompare.exe" //NH | grep -c paddlecompare.exe || true; }
stop() { taskkill //F //IM paddlecompare.exe > /dev/null 2>&1 || true; sleep 2; }
take_picture() {
  powershell -NoProfile -Command "
    Add-Type -AssemblyName System.Drawing, System.Windows.Forms
    \$screen = [System.Windows.Forms.SystemInformation]::VirtualScreen
    \$picture = New-Object System.Drawing.Bitmap \$screen.Width, \$screen.Height
    [System.Drawing.Graphics]::FromImage(\$picture).CopyFromScreen(\$screen.Location, [System.Drawing.Point]::Empty, \$screen.Size)
    \$picture.Save('$picture')" || echo "No picture of the screen"
}
fail() { echo "FAILED: $1" >&2; take_picture; stop; exit 1; }

"$1"/PaddleCompare-win-Setup.exe --silent
test -f "$app" || fail "not installed"
old="$(version)"
# Without FFmpeg's own folder on the PATH: it has to come with the app.
PATH="/usr/bin:$(cygpath -u "$SYSTEMROOT")/system32" "$app" --version | grep "PaddleCompare" || fail "does not start"
opens() { MSYS2_ARG_CONV_EXCL='*' reg query 'HKCU\Software\Classes\PaddleCompare.Shared\shell\open\command' /ve 2> /dev/null; }
opens | grep -i 'paddlecompare.exe" "%1"' > /dev/null || fail "shared projects do not open with it"
echo "Installed $old"

stop
"$app" & sleep 15
[ "$(running)" = 1 ] || fail "the window does not stay open"
echo "The app runs"
take_picture

cp "$2"/PaddleCompare-*-full.nupkg "$home/packages/"
"$app" & sleep 25
[ "$(version)" = "$old" ] || fail "updated although another copy was open"
[ "$(running)" = 2 ] || fail "another copy was closed"
echo "No update while two copies are open"

stop
"$app" &
for _ in $(seq 60); do
  sleep 2
  # Empty while the folder is being replaced.
  new="$(version 2> /dev/null || true)"
  [ -z "$new" ] || [ "$new" = "$old" ] || break
done
sleep 10
[ -n "$new" ] && [ "$new" != "$old" ] || fail "not updated"
[ "$(running)" = 1 ] || fail "not started again after the update"
echo "Updated to $new and started again"

stop
"$home/Update.exe" uninstall --silent
sleep 5
test ! -f "$app" || fail "not removed"
! opens || fail "shared projects still open with it"
echo "Removed"
