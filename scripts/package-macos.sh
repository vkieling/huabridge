#!/bin/sh
# Packages the macOS release: one DMG for the desktop app and one zip for the CLI bundle.
#
#   scripts/package-macos.sh <version>
#
# <version> is the tag without its leading `v`: `0.1.0`, `0.2.0-rc.1`. It names the files. The
# script builds both bundles itself, the same way CI and the local launcher do, so one command on a
# macOS host makes the release: `scripts/relaunch-desktop.sh --build-only` and
# `scripts/build-cli-app.sh`. It runs `npm ci`; it never touches a watch.
#
# Products, both under dist/ at the repository root:
#   dist/huabridge-macos_<version>.dmg
#   dist/huabridge-cli-macos_<version>.zip
# The DMG is HFS+ and compressed (UDZO), its volume is named HuaBridge, and it holds HuaBridge.app
# plus an Applications symlink to /Applications, so the user drags the app into place. It is built
# with hdiutil, not Tauri's dmg bundler, and verified with `hdiutil verify`. The zip holds
# HuaBridge.app, the CLI bundle with the Bluetooth helper, zipped with ditto so modes and symlinks
# survive.
#
# Both bundles are unsigned and not notarized; a downloaded copy needs right-click -> Open.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

usage() {
    printf 'Usage: %s <version>\n' "${0##*/}" >&2
    exit "${1:-2}"
}

if [ "$#" -ne 1 ]; then
    usage
fi

VERSION=$1
if ! printf '%s' "$VERSION" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z][0-9A-Za-z.]*)?$'; then
    printf '%s is not a release version; expected 0.1.0 or 0.2.0-rc.1 (the tag without its v)\n' \
        "$VERSION" >&2
    exit 2
fi

if [ "$(uname -s)" != Darwin ]; then
    printf 'package-macos.sh builds macOS artifacts and needs a macOS host.\n' >&2
    exit 1
fi

# Resolve a relative CARGO_TARGET_DIR from the repository root, as the build scripts do.
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
case "$TARGET" in
    /*) ;;
    *) TARGET="$ROOT/$TARGET" ;;
esac

DIST="$ROOT/dist"
DESKTOP_APP="$TARGET/release/bundle/macos/HuaBridge.app"
CLI_APP="$TARGET/HuaBridge.app"
DMG="$DIST/huabridge-macos_${VERSION}.dmg"
CLI_ZIP="$DIST/huabridge-cli-macos_${VERSION}.zip"

step() {
    printf '==> %s\n' "$1"
}

step "build the desktop bundle"
scripts/relaunch-desktop.sh --build-only

step "build the CLI bundle"
scripts/build-cli-app.sh

for app in "$DESKTOP_APP" "$CLI_APP"; do
    if [ ! -d "$app" ]; then
        printf 'the build produced no %s\n' "$app" >&2
        exit 1
    fi
done

mkdir -p "$DIST"

# Stage the app beside the Applications symlink; ditto keeps the bundle's modes and symlinks.
STAGE="$TARGET/package/macos-dmg"
rm -rf "$STAGE"
mkdir -p "$STAGE"
ditto "$DESKTOP_APP" "$STAGE/HuaBridge.app"
ln -s /Applications "$STAGE/Applications"

step "create the DMG"
rm -f "$DMG"
hdiutil create -quiet -volname HuaBridge -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$DMG"
hdiutil verify "$DMG"

step "zip the CLI bundle"
rm -f "$CLI_ZIP"
ditto -c -k --keepParent "$CLI_APP" "$CLI_ZIP"

printf 'Packaged %s\n' "$DMG"
printf 'Packaged %s\n' "$CLI_ZIP"
