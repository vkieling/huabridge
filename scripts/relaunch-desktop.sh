#!/bin/sh
# Builds and relaunches the local macOS desktop bundle from the current checkout.
set -eu

case "${1:-}" in
    '') build_only=0 ;;
    --build-only) build_only=1 ;;
    -h|--help)
        printf 'Usage: %s [--build-only]\n' "$0"
        exit 0
        ;;
    *)
        printf 'Usage: %s [--build-only]\n' "$0" >&2
        exit 2
        ;;
esac

if [ "$#" -gt 1 ]; then
    printf 'Usage: %s [--build-only]\n' "$0" >&2
    exit 2
fi

if [ "$(uname -s)" != Darwin ]; then
    echo "This script builds the macOS desktop app." >&2
    exit 1
fi

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
UI="$ROOT/apps/desktop/ui"
TAURI="$ROOT/apps/desktop/src-tauri"
APP="${CARGO_TARGET_DIR:-"$ROOT/target"}/release/bundle/macos/HuaBridge.app"
case "$APP" in
    /*) ;;
    *) APP="$ROOT/$APP" ;;
esac

# Resolve a relative override from the repo root, not Tauri's working directory.
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    CARGO_TARGET_DIR=${APP%/release/bundle/macos/*}
    export CARGO_TARGET_DIR
fi

# An existing Tauri binary does not mean node_modules matches this checkout.
# TypeScript also checks test files, so the build needs dev dependencies.
npm --prefix "$UI" ci --include=dev
"$TAURI/scripts/stage-helper.sh"
# The dev overlay keeps this local bundle ad-hoc signed: the shipped config leaves the identity to
# the release environment and turns the hardened runtime on.
(cd "$TAURI" && "$UI/node_modules/.bin/tauri" build \
    --config tauri.bundle.conf.json \
    --config tauri.dev.conf.json \
    --bundles app)
codesign --verify --deep "$APP"
printf 'Built %s\n' "$APP"

if [ "$build_only" -eq 1 ]; then
    exit 0
fi

if pgrep -x huabridge-desktop >/dev/null; then
    osascript -e 'tell application id "io.github.vkieling.huabridge" to quit'
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        if ! pgrep -x huabridge-desktop >/dev/null; then
            break
        fi
        sleep 1
    done
    if pgrep -x huabridge-desktop >/dev/null; then
        echo "The previous app is still running. Quit it normally, then open the new bundle." >&2
        exit 1
    fi
fi

cd "$ROOT"
open "$APP"
