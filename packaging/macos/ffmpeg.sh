#!/usr/bin/env bash
# Builds the FFmpeg that the Mac app is made with, and shipped with:
#   packaging/macos/ffmpeg.sh FOLDER
# For this Mac's kind of processor. The same version as the ready-made builds
# for Windows and Linux (see .github/actions/ffmpeg), whose makers have none for
# Macs. Needs Xcode's tools, meson, ninja and pkg-config, and nasm on Intel.
set -euo pipefail
to="$1"
export MACOSX_DEPLOYMENT_TARGET=12.0
work="$(mktemp -d)"
parts="$work/parts"
cores="$(sysctl -n hw.ncpu)"
# Only what is built here: not what happens to be installed on this Mac.
export PKG_CONFIG_LIBDIR="$parts/lib/pkgconfig"

source_of() { # NAME ADDRESS COMMIT
  git init -q "$work/$1"
  git -C "$work/$1" fetch -q --depth 1 "$2" "$3"
  git -C "$work/$1" checkout -q FETCH_HEAD
  cd "$work/$1"
}

source_of x264 https://code.videolan.org/videolan/x264.git 0480cb05fa188d37ae87e8f4fd8f1aea3711f7ee
./configure --prefix="$parts" --disable-cli --enable-static --enable-pic --disable-lavf --disable-swscale
make -j"$cores"
make install

# AV1 video.
source_of dav1d https://code.videolan.org/videolan/dav1d.git 6c7bee685677fd997a431302be4fea8ea4017606
meson setup build --prefix="$parts" --libdir=lib --buildtype=release --default-library=static \
  -Denable_tools=false -Denable_tests=false
ninja -C build install

# The VMAF score.
source_of vmaf https://github.com/Netflix/vmaf.git cf677baaa039723876fff8c2677164f25102e684
echo > libvmaf/tools/meson.build
meson setup build libvmaf --prefix="$parts" --libdir=lib --buildtype=release --default-library=static \
  -Dbuilt_in_models=true -Denable_tests=false -Denable_docs=false -Denable_float=true
ninja -C build install
# Part of it is C++, which it does not say.
sed -i '' 's/^Libs: .*/& -lc++/' "$parts/lib/pkgconfig/libvmaf.pc"

# The libraries are found through whoever uses them: in the app from
# Contents/MacOS, and here from bin.
source_of ffmpeg https://github.com/FFmpeg/FFmpeg.git b19b76de5528db185d0887a931957afbb16d3194
./configure --prefix="$to" --install-name-dir=@rpath --enable-shared --disable-static \
  --enable-gpl --enable-version3 --disable-debug --disable-doc --disable-ffplay \
  --disable-autodetect --enable-videotoolbox --enable-audiotoolbox --enable-zlib \
  --enable-libx264 --enable-libdav1d --enable-libvmaf --pkg-config-flags=--static \
  --extra-ldexeflags="-Wl,-rpath,@executable_path/../Frameworks -Wl,-rpath,@executable_path/../lib" ||
  { tail -n 60 ffbuild/config.log >&2; exit 1; }
make -j"$cores"
make install
{
  cat COPYING.GPLv3
  for part in dav1d/COPYING vmaf/LICENSE; do
    printf '\n\n==== %s, which is built in ====\n\n' "${part%/*}"
    cat "$work/$part"
  done
} > "$to/LICENSE.txt"
cd /
rm -rf "$work"
"$to/bin/ffmpeg" -hide_banner -version
