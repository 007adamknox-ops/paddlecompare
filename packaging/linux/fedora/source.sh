#!/usr/bin/env bash
# Makes the list Fedora reads to find the newest version (see paddlecompare.repo):
#   source.sh THE.rpm https://where/that/file/is/ FOLDER
# The package itself is not in FOLDER: the list says where to get it.
set -euo pipefail
rpm=$1 from=$2 out=$3

release=$(rpm -E %fedora)
list="$out/$release/$(rpm -qp --qf '%{arch}' "$rpm" 2> /dev/null)"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$rpm" "$work/"
createrepo_c --quiet --no-database --baseurl "$from" "$work"
mkdir -p "$list"
rm -rf "$list/repodata"
cp -r "$work/repodata" "$list/"
echo "$list"
