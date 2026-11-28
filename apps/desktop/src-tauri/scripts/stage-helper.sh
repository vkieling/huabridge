#!/bin/sh
# Stages the Swift Bluetooth helper as a Tauri sidecar for this host triple.
#
# `tauri build` looks for `binaries/huabridge-bt-helper-<target-triple>` and copies it into
# `Contents/MacOS/`. The build itself is lane E's script; this one only names the file Tauri wants.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
REPO=$(CDPATH='' cd -- "$ROOT/../../.." && pwd)

if [ ! -x "$REPO/macos/scripts/build-helper.sh" ]; then
    echo "macos/scripts/build-helper.sh is missing" >&2
    exit 1
fi

HELPER=$("$REPO/macos/scripts/build-helper.sh" | tail -n 1)
TARGET=$(rustc -vV | awk '/^host: / { print $2 }')
mkdir -p "$ROOT/binaries"
cp "$HELPER" "$ROOT/binaries/huabridge-bt-helper-$TARGET"
chmod 755 "$ROOT/binaries/huabridge-bt-helper-$TARGET"
printf '%s\n' "$ROOT/binaries/huabridge-bt-helper-$TARGET"
