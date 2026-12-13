#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 ]]; then
    echo 'Usage: bash packaging/rust/linux-appimage.sh <Rust GUI binary> <output.AppImage>' >&2
    exit 2
fi

binary=$(realpath -- "$1")
output=$(realpath -m -- "$2")
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
ffmpeg=$(realpath -- "${FFMPEG_DIR:?Set FFMPEG_DIR to the minimal Linux FFmpeg installation}")
ffmpeg_source=$(realpath -- "${FFMPEG_SOURCE_DIR:?Set FFMPEG_SOURCE_DIR to the corresponding FFmpeg checkout}")
miniaudio=$(realpath -- "${MINIAUDIO_DIR:?Set MINIAUDIO_DIR to the pinned miniaudio source}")
tools=$(realpath -- "${APPIMAGE_TOOLS_DIR:?Set APPIMAGE_TOOLS_DIR to the verified tool, runtime and runtime license}")
cd "$root"

(
    cd "$tools"
    sha256sum -c <<'SUMS'
ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  appimagetool
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime
SUMS
)
test -x "$binary"
test -s "$tools/runtime-license.txt"
mkdir -p -- "$(dirname -- "$output")"
staging=$(mktemp -d -- "$(dirname -- "$output")/.respect2mania-appimage.XXXXXX")
trap 'rm -rf -- "$staging"' EXIT
app="$staging/Respect2Mania.AppDir"
licenses="$app/usr/share/licenses/Respect2Mania"
mkdir -p "$app/usr/bin" "$app/usr/lib" "$licenses/FFmpeg" "$staging/runtime"
install -m 755 "$binary" "$app/usr/bin/Respect2Mania"
install -m 644 packaging/respect2mania.desktop packaging/respect2mania.png "$app/"
ln -s respect2mania.png "$app/.DirIcon"
cp LICENSE "$licenses/Respect2Mania.txt"
cp "$miniaudio/LICENSE" "$licenses/MiniAudio.txt"
cp "$tools/runtime-license.txt" "$licenses/AppImage-runtime.txt"
cp "$ffmpeg_source/COPYING.LGPLv2.1" "$ffmpeg_source/LICENSE.md" "$licenses/FFmpeg/"

# The requested SONAMEs determine which files the dynamic loader will need.
while read -r library; do
    install -m 755 "$ffmpeg/lib/$library" "$app/usr/lib/$library"
done < <(objdump -p "$binary" | awk '$1=="NEEDED" && $2~/^lib(avformat|avcodec|swscale|avutil)\.so\.[0-9]+$/ {print $2}')
test "$(find "$app/usr/lib" -maxdepth 1 -type f | wc -l)" -eq 4

cargo metadata --manifest-path rust-gui/Cargo.toml --locked --features video \
    --filter-platform x86_64-unknown-linux-gnu --format-version 1 \
    | python3 packaging/rust/collect-notices.py "$licenses"
cat > "$app/AppRun" <<'SH'
#!/bin/sh
set -eu
appdir=$(dirname "$(readlink -f "$0")")
export LD_LIBRARY_PATH="$appdir/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$appdir/usr/bin/Respect2Mania" "$@"
SH
chmod 755 "$app/AppRun"

audit="$staging/audit"
mkdir "$audit"
(cd "$app" && find . -type f -printf '%s %p\n' | sort -nr) > "$audit/files.txt"
cargo tree --manifest-path rust-gui/Cargo.toml --locked --features video \
    --target x86_64-unknown-linux-gnu -e features > "$audit/features.txt"
objdump -T "$app/usr/bin/Respect2Mania" "$app/usr/lib/"*.so.* \
    | awk '{for(i=1;i<=NF;i++) if($i~/^\(GLIBC_[0-9.]+\)$/) print substr($i,2,length($i)-2)}' \
    | sort -Vu > "$audit/glibc.txt"

ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 TMPDIR="$staging/runtime" "$tools/appimagetool" \
    --no-appstream --comp zstd --mksquashfs-opt=-Xcompression-level --mksquashfs-opt=19 \
    --runtime-file "$tools/runtime" "$app" "$staging/Respect2Mania.AppImage"
bytes=$(stat -c %s "$staging/Respect2Mania.AppImage")
printf '%s bytes\n' "$bytes" | tee "$audit/appimage-size.txt"
mkdir -p -- "$output.audit"
cp "$audit/"*.txt "$output.audit/"
if (( bytes > 10000000 )); then
    echo 'Linux AppImage exceeds the 10,000,000-byte release target' >&2
    exit 1
fi
mv -f -- "$staging/Respect2Mania.AppImage" "$output"
