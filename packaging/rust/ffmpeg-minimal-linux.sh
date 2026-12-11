#!/usr/bin/env bash
# Experimental dependency probe only. Never publish the built libraries from here.
set -euo pipefail
root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
work="$root/build/ffmpeg-probe"
source="$work/source"
prefix="$work/install"
audit="$work/audit"
version=8.1.4
revision=b591b1fc0f69af869a2462963b96ef8aeeb456b6
mkdir -p "$work" "$audit"
if [[ ! -d "$source/.git" ]]; then
  git init "$source"
  git -C "$source" remote add origin https://github.com/FFmpeg/FFmpeg.git
  git -C "$source" fetch --depth 1 origin "refs/tags/n$version"
  git -C "$source" checkout --detach FETCH_HEAD
fi
actual="$(git -C "$source" rev-parse HEAD)"
[[ "$actual" == "$revision" ]] || { echo "Unexpected FFmpeg revision: $actual" >&2; exit 1; }
[[ -z "$(git -C "$source" status --porcelain --untracked-files=no)" ]] || { echo 'Modified FFmpeg source' >&2; exit 1; }
printf '%s %s\n' "$version" "$revision" > "$audit/source.txt"

mkdir -p "$work/build"
cd "$work/build"
set -- "--prefix=$prefix" \
  --disable-all --disable-autodetect --disable-network \
  --disable-programs --disable-doc --disable-debug \
  --disable-static --enable-shared --enable-pic --enable-small \
  --disable-gpl --disable-nonfree \
  --enable-avutil --enable-avcodec --enable-avformat --enable-swscale \
  --enable-demuxer=mov,matroska --enable-decoder=h264,vp8 \
  --enable-parser=h264,vp8 --enable-protocol=file
printf '%s\n' "$@" > "$audit/configure-options.txt"
"$source/configure" "$@" | tee "$audit/configure-summary.txt"
make -j"$(nproc)" > "$audit/build.log" 2>&1 || { tail -100 "$audit/build.log"; exit 1; }
make install > "$audit/install.log" 2>&1

# Keep the compiler/headers/test encoder outside the candidate runtime.
export PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig"
export LD_LIBRARY_PATH="$prefix/lib"
cc -Os -Wall -Wextra "$root/packaging/rust/ffmpeg-probe.c" \
  $(pkg-config --cflags --libs libavformat libavcodec libswscale libavutil) \
  -o "$work/decode-probe"
ldd "$work/decode-probe" | tee "$audit/linked-libraries.txt"
for library in libavformat libavcodec libswscale libavutil; do
  grep -F "$library" "$audit/linked-libraries.txt" | grep -F "$prefix/lib/" >/dev/null ||
    { echo "Probe did not link custom $library" >&2; exit 1; }
done

# Test-only system FFmpeg; never ship it or use it to decode the probe inputs.
env -u LD_LIBRARY_PATH /usr/bin/ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i testsrc2=size=64x48:rate=12 -t 2 -an -c:v libx264 \
  -pix_fmt yuv420p -g 12 "$work/sample.mp4"
env -u LD_LIBRARY_PATH /usr/bin/ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i testsrc2=size=64x48:rate=12 -t 2 -an -c:v libvpx \
  -pix_fmt yuv420p -g 12 "$work/sample.webm"
"$work/decode-probe" "$work/sample.mp4" "$work/sample.webm" | tee "$audit/decode.txt"

# Count stripped real shared-library files; compression also counts symlinks.
find "$prefix/lib" -maxdepth 1 -type f -name '*.so.*' -exec strip --strip-unneeded {} +
find "$prefix/lib" -maxdepth 1 -type f -name '*.so.*' -printf '%s %f\n' \
  | sort -nr | tee "$audit/shared-library-size.txt"
awk '{total+=$1} END {printf "Shared library bytes: %.0f\n",total}' \
  "$audit/shared-library-size.txt" | tee "$audit/shared-library-total.txt"
(
  cd "$prefix/lib"
  tar -cf - -- *.so.* | xz -9 | wc -c
) | tee "$audit/compressed-library-bytes.txt"
"$work/decode-probe" "$work/sample.mp4" "$work/sample.webm" > "$audit/post-strip-decode.txt"
printf '%s\n' 'Synthetic Linux probe only. Not full app size, not Windows, not actual DJMAX videos.' > "$audit/scope.txt"
