#!/usr/bin/env bash
# Makes the AppImage and its update files:
#   packaging/linux/appimage.sh FOLDER.AppDir VERSION OUTPUT
# The folder comes from appdir.sh. Needs mksquashfs and the `vpk` program, the
# same version as the velopack library in Cargo.lock.
set -euo pipefail
vpk pack --packId PaddleCompare --packVersion "$2" --packDir "$1" --mainExe paddlecompare \
  --packTitle PaddleCompare --packAuthors "Adam Knox" --outputDir "$3"
