#!/bin/sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

swift build -c release
BIN_DIR=$(swift build -c release --show-bin-path)
APP="$ROOT/.build/HuaweiFitCLI.app"
CONTENTS="$APP/Contents"
mkdir -p "$CONTENTS/MacOS"
cp "$BIN_DIR/huawei-fit" "$CONTENTS/MacOS/huawei-fit"
cp "$ROOT/Info.plist" "$CONTENTS/Info.plist"
codesign --force --sign - "$APP" >/dev/null

cat <<EOF
Built $APP
Run its CLI directly to keep output in this terminal:
  "$CONTENTS/MacOS/huawei-fit" doctor
EOF
