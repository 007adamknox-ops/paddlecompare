#!/usr/bin/env bash
# Makes the installer and the update files: packaging/windows/installer.sh FOLDER VERSION OUTPUT
# FOLDER comes from stage.sh. Needs the `vpk` program, the same version as the
# velopack library in Cargo.lock.
set -euo pipefail
# The name is also that of the folder it is installed to, in %LOCALAPPDATA%.
vpk pack --packId PaddleCompare --packVersion "$2" --packDir "$1" --mainExe paddlecompare.exe \
  --packTitle PaddleCompare --packAuthors "Adam Knox" --icon packaging/paddlecompare.ico \
  --shortcuts Desktop,StartMenuRoot --noPortable --outputDir "$3"
