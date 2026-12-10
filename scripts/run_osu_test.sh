#!/usr/bin/env bash
set -euo pipefail

project=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
profile="$project/test-results/isolated-osu"
host_home=$(cd -- "$HOME" && pwd -P)
client="$profile/bin/osu-test.AppImage"
appdir="$profile/bin/app"
# Keep desktop socket paths short inside the sandbox.
runtime=/tmp/osu-runtime

if ! command -v bwrap >/dev/null; then
    echo '启动独立 osu! 测试客户端需要 bubblewrap（bwrap）。' >&2
    exit 1
fi

mkdir -p -- "$profile"/{bin,config,cache,data,home,imports,runtime,tmp}
chmod 700 -- "$profile/home" "$profile/runtime"
if [[ ! -x "$appdir/AppRun" ]]; then
    (
        flock 9
        if [[ -x "$appdir/AppRun" ]]; then
            exit 0
        fi
        staging=$(mktemp -d -- "$profile/bin/setup.XXXXXX")
        trap 'rm -rf -- "$staging"' EXIT
        if [[ ! -x "$client" ]]; then
            original=${RESPECT2MANIA_OSU_APPIMAGE:-}
            if [[ ! -f "$original" || ! -r "$original" ]]; then
                echo '首次启动请将 RESPECT2MANIA_OSU_APPIMAGE 指向单独下载的 osu!lazer AppImage。' >&2
                exit 1
            fi
            cp --reflink=auto -- "$original" "$staging/osu.AppImage"
            chmod 755 -- "$staging/osu.AppImage"
            mv -- "$staging/osu.AppImage" "$client"
        fi
        # Re-importing via a second AppImage process must not remove shared runtime files.
        cd -- "$staging"
        "$client" --appimage-extract >/dev/null
        test -x squashfs-root/AppRun
        mv -T -- squashfs-root "$appdir"
    ) 9>"$profile/bin/setup.lock"
fi

imports=()
for file in "$@"; do
    if [[ ! -f "$file" ]]; then
        echo "找不到导入文件 $file" >&2
        exit 1
    fi
    # The client consumes the input archive after import.
    batch=$(mktemp -d -- "$profile/imports/import.XXXXXX")
    staged="$batch/${file##*/}"
    cp --reflink=auto -- "$file" "$staged"
    imports+=("$staged")
done

display_args=()
xauthority=${XAUTHORITY:-"$host_home/.Xauthority"}
if [[ -r "$xauthority" ]]; then
    display_args=(--ro-bind "$xauthority" "$profile/xauthority" --setenv XAUTHORITY "$profile/xauthority")
fi

desktop_runtime=${XDG_RUNTIME_DIR:-}
desktop_wayland=${WAYLAND_DISPLAY:-}
if [[ -n "$desktop_wayland" ]]; then
    if [[ "$desktop_wayland" != /* ]]; then
        desktop_wayland="$desktop_runtime/$desktop_wayland"
    fi
    if [[ -S "$desktop_wayland" ]]; then
        display_args+=(--ro-bind "$desktop_wayland" "$runtime/wayland-osu" --setenv WAYLAND_DISPLAY wayland-osu)
    fi
fi
if [[ -n "$desktop_runtime" ]]; then
    for socket in pipewire-0 pulse/native; do
        if [[ -S "$desktop_runtime/$socket" ]]; then
            display_args+=(--ro-bind "$desktop_runtime/$socket" "$runtime/$socket")
        fi
    done
fi

# Hide the regular home directory, including any installs discovered by osu!.
# The named pipe lives in /tmp and the legacy TCP listener uses a fixed port.
exec bwrap --die-with-parent --unshare-net --ro-bind / / --tmpfs "$host_home" \
    --bind "$profile" "$profile" --ro-bind "$profile/bin" "$profile/bin" \
    --dev-bind /dev /dev --proc /proc --bind "$profile/tmp" /tmp --bind "$profile/runtime" "$runtime" \
    --ro-bind-try /tmp/.X11-unix /tmp/.X11-unix --unsetenv XAUTHORITY "${display_args[@]}" \
    --setenv HOME "$profile/home" --setenv TMPDIR /tmp --setenv XDG_DATA_HOME "$profile/data" \
    --setenv XDG_CONFIG_HOME "$profile/config" --setenv XDG_CACHE_HOME "$profile/cache" \
    --setenv XDG_RUNTIME_DIR "$runtime" \
    --setenv OSU_EXTERNAL_UPDATE_PROVIDER Respect2Mania --setenv OSU_DISABLE_ERROR_REPORTING 1 \
    --setenv APPDIR "$appdir" --setenv APPIMAGE "$client" \
    --chdir "$profile" -- "$appdir/AppRun" "${imports[@]}"
