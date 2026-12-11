#!/usr/bin/env bash
# Build-only acquisition. Runtime binaries must never download this dependency.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
source="$root/build/miniaudio-source"
revision=f40cf03f80cdb7e741d43e53b7e706e8c1394bcf
if [[ ! -d "$source/.git" ]]; then
  mkdir -p "$source"
  git init "$source"
  git -C "$source" remote add origin https://github.com/mackron/miniaudio.git
  git -C "$source" fetch --depth 1 origin refs/tags/0.11.23
  git -C "$source" checkout --detach FETCH_HEAD
fi
[[ "$(git -C "$source" rev-parse HEAD)" == "$revision" ]] || { echo "Incorrect miniaudio revision" >&2; exit 1; }
[[ -z "$(git -C "$source" status --porcelain --untracked-files=no)" ]] || { echo "Modified miniaudio source" >&2; exit 1; }
test -f "$source/miniaudio.h"
echo "MINIAUDIO_DIR=$source"
