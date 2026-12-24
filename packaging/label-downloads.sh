#!/usr/bin/env bash
# Says in plain words what each file of a release is for:
#   packaging/label-downloads.sh v0.2.0
# GitHub then shows these words in place of the file name. The names stay: the
# app's updates and the links to the downloads go by them. GitHub sorts by name
# too, so the order of the list does not change. Needs `gh`, and GH_REPO outside
# a clone.
set -euo pipefail

label() {
  case "$1" in
    PaddleCompare-win-Setup.exe) echo "Windows: installer" ;;
    PaddleCompare-win-Portable.zip) echo "Windows: without installing (ZIP)" ;;
    PaddleCompare-osx-arm64-Setup.pkg) echo "Mac with Apple chip (M1 or newer): installer" ;;
    PaddleCompare-osx-x64-Setup.pkg) echo "Mac with Intel processor: installer" ;;
    PaddleCompare.AppImage) echo "Linux: AppImage, for most systems" ;;
    paddlecompare-*.x86_64.rpm) echo "Linux: RPM, for Fedora 45 only" ;;
    paddlecompare-*-linux.tar.gz) echo "Linux: program file only, for experts" ;;
    *.nupkg | releases.*.json | RELEASES) echo "For the app's own updates, not needed" ;;
  esac
}

gh release view "$1" --json assets --jq '.assets[] | [.apiUrl, .name] | @tsv' |
  while IFS=$'\t' read -r url name; do
    text=$(label "$name")
    if [ -z "$text" ]; then
      echo "$name: no words for it, it keeps its name"
      continue
    fi
    gh api --method PATCH "$url" -f name="$name" -f label="$text" --jq '.name + ": " + .label' < /dev/null
  done
