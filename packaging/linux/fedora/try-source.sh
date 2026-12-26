#!/usr/bin/env bash
# Installs THE.rpm, then lets `dnf upgrade` bring NEWER.rpm the way it comes to
# everybody, and checks that a package that is not ours is refused:
#   try-source.sh THE.rpm NEWER.rpm NOT-SIGNED.rpm
# Changes the system it runs on: for a container only. The third has to be
# newer than the second.
set -euo pipefail
here=$(dirname "$0")
the=$(realpath "$1") newer=$(realpath "$2") foreign=$(realpath "$3")

version() { rpm -q --qf '%{version}' "$@"; }
upgrade() {
  "$here/source.sh" "$1" "file://$(dirname "$1")/" "$2" > /dev/null
  dnf -y upgrade paddlecompare --refresh \
    --setopt="paddlecompare.baseurl=file://$(realpath "$2")/\$releasever/\$basearch/"
}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

dnf -y install "$the"
[ "$(version paddlecompare)" = "$(version -p "$the")" ]
echo "# kept" >> /etc/yum.repos.d/paddlecompare.repo

upgrade "$newer" "$work/ours"
[ "$(version paddlecompare)" = "$(version -p "$newer")" ] || { echo "The update did not come" >&2; exit 1; }
grep -q "# kept" /etc/yum.repos.d/paddlecompare.repo || { echo "The update undid what was set" >&2; exit 1; }

if upgrade "$foreign" "$work/foreign"; then
  echo "dnf took a package that is not signed" >&2
  exit 1
fi
[ "$(version paddlecompare)" = "$(version -p "$newer")" ] || { echo "A package that is not signed was installed" >&2; exit 1; }
echo "Updates come with dnf, and only ours"
