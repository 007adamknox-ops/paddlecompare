#!/usr/bin/env bash
# Makes the installer and the update files:
#   packaging/macos/installer.sh FOLDER.app VERSION OUTPUT
# The folder comes from app.sh. Needs the `vpk` program, the same version as the
# velopack library in Cargo.lock.
set -euo pipefail
# Apple and Intel processors get their updates apart.
case "$(uname -m)" in arm64) channel=osx-arm64 ;; *) channel=osx-x64 ;; esac
# Signed by nobody ("-"): without a paid Apple account macOS asks before the
# installer runs, but an app with no signature at all it calls damaged. The
# entitlements let it use the microphone.
vpk pack --packId PaddleCompare --packVersion "$2" --packDir "$1" --mainExe paddlecompare \
  --packTitle PaddleCompare --packAuthors "Adam Knox" --channel "$channel" --runtime "$channel" \
  --noPortable --signAppIdentity=- \
  --signEntitlements "$(dirname "$0")/paddlecompare.entitlements" --outputDir "$3"
