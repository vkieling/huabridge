#!/bin/sh
# Smokes the Linux release on a clean Ubuntu 22.04 container with runtime libraries only. No watch
# is involved; the CLI half uses the simulator.
#
#   scripts/smoke-appimage.sh dist/HuaBridge_0.1.0_amd64.AppImage \
#       dist/huabridge-fit_0.1.0_linux-x86_64.zip
#
# Needs Docker and network access (the container apt-installs its runtime libraries). The container
# architecture must match the AppImage; an x86_64 release smoked on an arm64 machine needs
# HUABRIDGE_SMOKE_PLATFORM=linux/amd64 (emulated, slow).
#
# What it checks:
#   1. the AppImage starts under Xvfb, is still alive after HUABRIDGE_SMOKE_SECONDS (default 15)
#      and logged no panic;
#   2. a screenshot of its window is saved, when the X tools can capture one;
#   3. the CLI zip keeps `huabridge-fit` executable and `--sim default --json probe` exits zero.
#
# Artifacts land in HUABRIDGE_SMOKE_OUTPUT (default target/smoke-appimage): appimage.log,
# appimage.png, cli-probe.json and cli-probe.log. The image is HUABRIDGE_SMOKE_IMAGE
# (default ubuntu:22.04). The container is removed on exit.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

usage() {
    printf 'Usage: %s <AppImage> <cli-zip>\n' "${0##*/}" >&2
    exit "${1:-2}"
}

case "${1:-}" in
    -h | --help)
        usage 0
        ;;
esac
if [ "$#" -ne 2 ]; then
    usage
fi

APPIMAGE=$1
CLI_ZIP=$2
if [ ! -f "$APPIMAGE" ]; then
    printf '%s does not exist\n' "$APPIMAGE" >&2
    exit 1
fi
if [ ! -f "$CLI_ZIP" ]; then
    printf '%s does not exist\n' "$CLI_ZIP" >&2
    exit 1
fi

command -v docker >/dev/null 2>&1 || {
    printf 'smoke-appimage.sh needs docker\n' >&2
    exit 1
}

# docker wants absolute paths for bind mounts.
abs() {
    case "$1" in
        /*) printf '%s\n' "$1" ;;
        *) printf '%s/%s\n' "$(pwd)" "$1" ;;
    esac
}

APPIMAGE=$(abs "$APPIMAGE")
CLI_ZIP=$(abs "$CLI_ZIP")
OUT="${HUABRIDGE_SMOKE_OUTPUT:-$ROOT/target/smoke-appimage}"
case "$OUT" in
    /*) ;;
    *) OUT="$(pwd)/$OUT" ;;
esac
IMAGE="${HUABRIDGE_SMOKE_IMAGE:-ubuntu:22.04}"
SECONDS_ALIVE="${HUABRIDGE_SMOKE_SECONDS:-15}"

rm -rf "$OUT"
mkdir -p "$OUT"

printf '==> %s on %s\n' "${APPIMAGE##*/}" "$IMAGE"

# --platform is only passed when asked, so the default stays the host architecture.
if [ -n "${HUABRIDGE_SMOKE_PLATFORM:-}" ]; then
    set -- --platform "$HUABRIDGE_SMOKE_PLATFORM"
else
    set --
fi

# -i lets `sh -s` read the script below from this shell's stdin.
docker run --rm -i "$@" \
    -e SMOKE_SECONDS="$SECONDS_ALIVE" \
    -v "$APPIMAGE:/smoke/HuaBridge.AppImage:ro" \
    -v "$CLI_ZIP:/smoke/cli.zip:ro" \
    -v "$OUT:/out" \
    "$IMAGE" sh -s <<'CONTAINER'
set -eu
export DEBIAN_FRONTEND=noninteractive
export HOME=/root

# Runtime libraries only: what an AppImage user has after installing their desktop, never a Rust or
# Node toolchain. libfuse2 is what mounting normally needs; the run below extracts instead, which
# also works where Docker has no /dev/fuse.
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
    ca-certificates unzip libfuse2 \
    libwebkit2gtk-4.1-0 libgtk-3-0 libayatana-appindicator3-1 librsvg2-2 \
    xvfb xauth dbus-x11 x11-apps imagemagick >/tmp/apt.log 2>&1 || {
    tail -n 40 /tmp/apt.log >&2
    exit 1
}

fail() {
    printf 'FAIL: %s\n' "$1" >&2
    exit 1
}

# A session bus and a virtual X server are what a desktop would provide; WebKitGTK refuses to start
# without a bus, and there is no GPU, so rendering stays in software.
eval "$(dbus-launch --sh-syntax)"
Xvfb :99 -screen 0 1280x800x24 >/tmp/xvfb.log 2>&1 &
XVFB_PID=$!
export DISPLAY=:99
sleep 1
kill -0 "$XVFB_PID" || fail "Xvfb did not start"

# AppImages in a container cannot mount through FUSE; extracting runs the same payload.
export APPIMAGE_EXTRACT_AND_RUN=1
export LIBGL_ALWAYS_SOFTWARE=1
export WEBKIT_DISABLE_COMPOSITING_MODE=1
export WEBKIT_DISABLE_DMABUF_RENDERER=1

printf '==> starting the AppImage for %s s\n' "$SMOKE_SECONDS"
# The bind mount is read-only; the host copy is executable already. Fail early when it is not.
[ -x /smoke/HuaBridge.AppImage ] || fail "the AppImage is not executable"
/smoke/HuaBridge.AppImage >/out/appimage.log 2>&1 &
APP_PID=$!
sleep "$SMOKE_SECONDS"

if ! kill -0 "$APP_PID" 2>/dev/null; then
    tail -n 40 /out/appimage.log >&2
    fail "the AppImage exited within ${SMOKE_SECONDS}s"
fi

if xwd -root -display :99 >/tmp/root.xwd 2>/tmp/xwd.log; then
    convert /tmp/root.xwd /out/appimage.png || printf 'screenshot conversion failed\n' >&2
else
    printf 'screenshot capture failed (see xwd log above)\n' >&2
    cat /tmp/xwd.log >&2
fi

kill "$APP_PID" 2>/dev/null || true
wait "$APP_PID" 2>/dev/null || true
kill "$XVFB_PID" 2>/dev/null || true

if grep -Eiq 'panicked at|thread .* panicked|SIGSEGV|Segmentation fault' /out/appimage.log; then
    tail -n 40 /out/appimage.log >&2
    fail "the AppImage log contains a panic or a crash"
fi
printf '==> AppImage alive after %s s, no panic\n' "$SMOKE_SECONDS"

printf '==> unpacking the CLI zip\n'
mkdir -p /tmp/cli
unzip -q /smoke/cli.zip -d /tmp/cli
CLI=$(find /tmp/cli -type f -name huabridge-fit | head -n 1)
[ -n "$CLI" ] || fail "the CLI zip has no huabridge-fit"
[ -x "$CLI" ] || fail "huabridge-fit lost its executable bit in the zip"

# --sim needs no Bluetooth, adapter or credentials, and no watch is involved.
"$CLI" --sim default --json probe >/out/cli-probe.json 2>/out/cli-probe.log \
    || {
        cat /out/cli-probe.log >&2
        fail "huabridge-fit --sim default --json probe failed"
    }
printf '==> CLI probe succeeded: %s\n' "$(head -c 120 /out/cli-probe.json)"
CONTAINER

printf 'Artifacts in %s\n' "$OUT"
ls -l "$OUT"
