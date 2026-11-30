#!/bin/sh
# Builds the Rust CLI and the Swift Bluetooth helper (both release) and assembles
# target/HuaBridge.app/Contents/MacOS/{huabridge-fit,huabridge-bt-helper} with an Info.plist that
# carries NSBluetoothAlwaysUsageDescription, the licence and notice resources the desktop bundle
# also ships, and an ad-hoc signature.
#
# Building is offline. Running the bundle talks to macOS Bluetooth and is left to the live
# validation; the offline tests use --sim only.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

if [ "$(uname -s)" != "Darwin" ]; then
    echo "build-cli-app.sh builds a macOS app bundle; the Swift helper and codesign are macOS-only." >&2
    exit 1
fi

# Homebrew's rustup is not on the default PATH.
if [ -d /opt/homebrew/opt/rustup/bin ]; then
    PATH="/opt/homebrew/opt/rustup/bin:$PATH"
    export PATH
fi

cargo build -p huabridge-fit --release

# The helper lane builds the Swift binary; the script prints its absolute path last.
HELPER=$(macos/scripts/build-helper.sh | tail -n 1)
if [ ! -x "$HELPER" ]; then
    echo "huabridge-bt-helper was not built at $HELPER" >&2
    exit 1
fi

TARGET="${CARGO_TARGET_DIR:-"$ROOT/target"}"
case "$TARGET" in
    /*) ;;
    *) TARGET="$ROOT/$TARGET" ;;
esac

APP="$TARGET/HuaBridge.app"
CONTENTS="$APP/Contents"
MACOS="$CONTENTS/MacOS"
RESOURCES="$CONTENTS/Resources"

rm -rf "$APP"
mkdir -p "$MACOS" "$RESOURCES"
cp "$TARGET/release/huabridge-fit" "$MACOS/huabridge-fit"
cp "$HELPER" "$MACOS/huabridge-bt-helper"
cp "$ROOT/apps/cli/Info.plist" "$CONTENTS/Info.plist"

# Ship the same licence and notice files as the desktop bundle, so the app and the CLI are covered
# by the copy the AGPL and the third-party licences require to travel with them.
cp "$ROOT/LICENSE" "$RESOURCES/LICENSE"
cp "$ROOT/NOTICE.md" "$RESOURCES/NOTICE.md"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$RESOURCES/THIRD_PARTY_NOTICES.md"
cp -R "$ROOT/LICENSES" "$RESOURCES/LICENSES"

codesign --force --sign - "$APP" >/dev/null

cat <<EOF
Built $APP
The bundle carries NSBluetoothAlwaysUsageDescription, which macOS requires for Bluetooth access.
Run its CLI directly to keep output in this terminal:
  "$MACOS/huabridge-fit" doctor
Offline commands need no bundle:
  cargo run -p huabridge-fit -- fetch capabilities --sim default
EOF
