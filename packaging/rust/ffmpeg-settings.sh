#!/usr/bin/env bash

ffmpeg_version=8.1.4
ffmpeg_revision=b591b1fc0f69af869a2462963b96ef8aeeb456b6
ffmpeg_flags=(
    --disable-all --disable-autodetect --disable-network
    --disable-programs --disable-doc --disable-debug
    --disable-static --enable-shared --enable-pic --enable-small
    --disable-gpl --disable-nonfree
    --enable-avutil --enable-avcodec --enable-avformat --enable-swscale
    --enable-demuxer=mov,matroska --enable-decoder=h264,vp8
    --enable-parser=h264,vp8 --enable-protocol=file
)

prepare_ffmpeg_source() {
    local source="$1" actual
    if [[ ! -d "$source/.git" ]]; then
        git init "$source"
        git -C "$source" remote add origin https://github.com/FFmpeg/FFmpeg.git
        git -C "$source" fetch --depth 1 origin "refs/tags/n$ffmpeg_version"
        git -C "$source" checkout --detach FETCH_HEAD
    fi
    actual=$(git -C "$source" rev-parse HEAD)
    [[ "$actual" == "$ffmpeg_revision" ]] || { echo "Unexpected FFmpeg revision: $actual" >&2; return 1; }
    [[ -z "$(git -C "$source" status --porcelain --untracked-files=no)" ]] || { echo 'Modified FFmpeg source' >&2; return 1; }
}
