#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 ]]; then
    echo 'Usage: bash packaging/rust/windows-exe.sh <Rust GUI executable> <output.exe>' >&2
    exit 2
fi

binary=$(realpath -- "$1")
output=$(realpath -m -- "$2")
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
ffmpeg=$(realpath -- "${FFMPEG_DIR:?Set FFMPEG_DIR to the minimal Windows FFmpeg installation}")
ffmpeg_source=$(realpath -- "${FFMPEG_SOURCE_DIR:?Set FFMPEG_SOURCE_DIR to the corresponding FFmpeg checkout}")
miniaudio=$(realpath -- "${MINIAUDIO_DIR:?Set MINIAUDIO_DIR to the pinned miniaudio source}")
cd "$root"

mkdir -p -- "$(dirname -- "$output")"
staging=$(mktemp -d -- "$(dirname -- "$output")/.respect2mania-exe.XXXXXX")
trap 'rm -rf -- "$staging"' EXIT
payload="$staging/payload"
licenses="$payload/licenses"
mkdir -p "$licenses/FFmpeg"
install -m755 "$binary" "$payload/Respect2Mania-workbench.exe"
cp LICENSE "$licenses/Respect2Mania.txt"
cp "$miniaudio/LICENSE" "$licenses/MiniAudio.txt"
cp "$ffmpeg_source/COPYING.LGPLv2.1" "$ffmpeg_source/LICENSE.md" "$licenses/FFmpeg/"

while read -r library; do
    install -m755 "$ffmpeg/bin/$library" "$payload/$library"
done < <(x86_64-w64-mingw32-objdump -p "$binary" | awk '$1=="DLL" && $3~/^(avformat|avcodec|swscale|avutil)-[0-9]+\.dll$/ {print $3}')
test "$(find "$payload" -maxdepth 1 -name '*.dll' | wc -l)" -eq 4

target=x86_64-pc-windows-gnu
launcher=packaging/rust/windows-launcher/Cargo.toml
for manifest in rust-gui/Cargo.toml "$launcher"; do
    flags=()
    if [[ "$manifest" == rust-gui/Cargo.toml ]]; then flags=(--features video); fi
    cargo metadata --manifest-path "$manifest" --locked "${flags[@]}" \
        --filter-platform "$target" --format-version 1 \
        | python3 packaging/rust/collect-notices.py "$licenses/$(basename -- "$(dirname -- "$manifest")")"
done
python3 - "$payload" "$staging/payload.zip" <<'PY'
from pathlib import Path
import sys
from zipfile import ZIP_STORED, ZipFile, ZipInfo

root = Path(sys.argv[1])
with ZipFile(sys.argv[2], 'w', compression=ZIP_STORED) as archive:
    for source in sorted(root.rglob('*')):
        if source.is_file():
            name = source.relative_to(root).as_posix()
            archive.writestr(ZipInfo(name), source.read_bytes())
PY
xz --format=lzma --lzma1=preset=9,dict=16MiB --stdout "$staging/payload.zip" > "$staging/payload.lzma"
export R2M_WINDOWS_PAYLOAD="$staging/payload.lzma"
read -r R2M_WINDOWS_PAYLOAD_HASH _ < <(sha256sum "$R2M_WINDOWS_PAYLOAD")
export R2M_WINDOWS_PAYLOAD_HASH
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc

cargo build --release --locked --target "$target" --manifest-path "$launcher" --target-dir "$staging/launcher-target"
exe="$staging/launcher-target/$target/release/respect2mania-windows-launcher.exe"
python3 packaging/verify_windows_manifest.py "$exe"

audit="$staging/audit"
mkdir "$audit"
(cd "$payload" && find . -type f -printf '%s %p\n' | sort -nr) > "$audit/files.txt"
for file in "$exe" "$payload/Respect2Mania-workbench.exe" "$payload/"*.dll; do
    printf '\n%s\n' "$(basename -- "$file")"
    x86_64-w64-mingw32-objdump -p "$file" | awk '$1=="DLL" {print $3}'
done > "$audit/imports.txt"
cargo tree --manifest-path rust-gui/Cargo.toml --locked --features video --target "$target" -e features > "$audit/features.txt"
cargo tree --manifest-path "$launcher" --locked --target "$target" -e features > "$audit/launcher-features.txt"
bytes=$(stat -c %s "$exe")
printf '%s bytes\n' "$bytes" | tee "$audit/exe-size.txt"
mkdir -p -- "$output.audit"
cp "$audit/"*.txt "$output.audit/"
if (( bytes > 10000000 )); then
    echo 'Windows EXE exceeds the 10,000,000-byte release target' >&2
    exit 1
fi
install -m755 "$exe" "$output"
