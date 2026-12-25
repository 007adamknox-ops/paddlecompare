#!/bin/sh
# Adds the release build to your own applications, with its icon; no
# administrator rights needed. Run it again after a new build.
#   packaging/install.sh            install or update
#   packaging/install.sh --remove   take it out again (settings stay)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin/paddlecompare"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
entry="$share/applications/paddlecompare.desktop"
icons="$share/icons/hicolor"
types="$share/mime/packages/paddlecompare.xml"
info="$share/metainfo/paddlecompare.metainfo.xml"

if [ "${1:-}" = --remove ]; then
    rm -f "$bin" "$entry" "$types" "$info" "$icons/scalable/apps/paddlecompare.svg" "$icons/256x256/apps/paddlecompare.png"
else
    built="$here/../target/release/paddlecompare"
    [ -x "$built" ] || { echo "Build it first: cargo build --release" >&2; exit 1; }
    install -Dm755 "$built" "$bin"
    install -Dm644 "$here/paddlecompare.svg" "$icons/scalable/apps/paddlecompare.svg"
    install -Dm644 "$here/paddlecompare-256.png" "$icons/256x256/apps/paddlecompare.png"
    install -Dm644 "$here/paddlecompare.xml" "$types"
    install -Dm644 "$here/paddlecompare.metainfo.xml" "$info"
    mkdir -p "$share/applications"
    # Only projects, not videos: an entry in the home folder comes before the
    # system's, and would take videos over from the usual player.
    sed -e "s|^Exec=paddlecompare|Exec=\"$bin\"|" -e 's|^MimeType=.*|MimeType=application/x-paddlecompare-project;application/x-paddlecompare-shared;|' \
        "$here/paddlecompare.desktop" >"$entry"
fi
# Tell the desktop, where these tools exist.
update-mime-database "$share/mime" 2>/dev/null || true
update-desktop-database "$share/applications" 2>/dev/null || true
gtk-update-icon-cache -q -t -f "$icons" 2>/dev/null || true
