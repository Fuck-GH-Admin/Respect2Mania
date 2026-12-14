#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
source "$root/packaging/rust/ffmpeg-settings.sh"
source="$root/build/ffmpeg-probe/source"
work="$root/build/ffmpeg-windows"
prefix="$work/install"
audit="$work/audit"
mkdir -p "$(dirname -- "$source")" "$work/build" "$audit"
prepare_ffmpeg_source "$source"
printf '%s %s\n' "$ffmpeg_version" "$ffmpeg_revision" > "$audit/source.txt"

cd "$work/build"
set -- "--prefix=$prefix" "${ffmpeg_flags[@]}" --enable-cross-compile --target-os=mingw32 \
    --arch=x86_64 --cross-prefix=x86_64-w64-mingw32- --extra-ldflags=-static-libgcc
printf '%s\n' "$@" > "$audit/configure-options.txt"
"$source/configure" "$@" | tee "$audit/configure-summary.txt"
make -j"$(nproc)" > "$audit/build.log" 2>&1 || { tail -100 "$audit/build.log"; exit 1; }
make install > "$audit/install.log" 2>&1
find "$prefix/bin" -maxdepth 1 -type f -name '*.dll' -exec x86_64-w64-mingw32-strip --strip-unneeded {} +
find "$prefix/bin" -maxdepth 1 -type f -name '*.dll' -printf '%s %f\n' \
    | sort -nr | tee "$audit/shared-library-size.txt"
