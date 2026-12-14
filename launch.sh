#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cd "$root"

if [[ -z "${MINIAUDIO_DIR:-}" ]]; then
    MINIAUDIO_DIR="$root/build/miniaudio-source"
    if [[ ! -f "$MINIAUDIO_DIR/miniaudio.h" ]]; then
        bash packaging/rust/prepare-miniaudio.sh
    fi
fi
if [[ -z "${FFMPEG_DIR:-}" ]]; then
    FFMPEG_DIR="$root/build/ffmpeg-probe/install"
    if [[ ! -f "$FFMPEG_DIR/lib/libavcodec.so" ]]; then
        bash packaging/rust/ffmpeg-minimal-linux.sh
    fi
fi

export MINIAUDIO_DIR FFMPEG_DIR
export LD_LIBRARY_PATH="$FFMPEG_DIR/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-1.99.0}"
exec cargo run --release --locked --features video --manifest-path rust-gui/Cargo.toml -- "$@"
