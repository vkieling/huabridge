#!/bin/sh
# Builds the release `huabridge-bt-helper` binary and prints its absolute path.
# Bundling the helper into an .app is done by the desktop lanes, not here.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

swift build -c release --product huabridge-bt-helper

BIN_DIR=$(swift build -c release --show-bin-path)
BIN="$BIN_DIR/huabridge-bt-helper"
if [ ! -x "$BIN" ]; then
    echo "huabridge-bt-helper was not built at $BIN" >&2
    exit 1
fi

printf '%s\n' "$BIN"
