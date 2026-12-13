#!/bin/sh
# Packages the Linux release: one AppImage for the desktop app and one zip for the CLI.
#
#   scripts/package-linux.sh <version>
#
# <version> is the tag without its leading `v`: `0.1.0`, `0.2.0-rc.1`. It names the files and is
# written into the bundled desktop app, so an AppImage built from a tag reports the tag's version.
#
# Run on the oldest base system the release must support: Ubuntu 22.04 x86_64. The AppImage bundles
# WebKitGTK, so the host's glibc becomes the floor every user needs (`docs/releasing.md`). The host
# needs the Rust toolchain from `rust-toolchain.toml`, the Node version from `.nvmrc`, and
# `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libdbus-1-dev pkg-config`
# (the CI install list). This script runs `npm ci` itself; it never touches a watch.
#
# Products, both under dist/ at the repository root:
#   dist/huabridge-linux_<version>.AppImage
#   dist/huabridge-cli-linux_<version>.zip
# The zip holds huabridge-cli-linux_<version>/{huabridge-cli, LICENSE, NOTICE.md,
# THIRD_PARTY_NOTICES.md, LICENSES/} and keeps the binary's executable bit.
#
# Linux releases are x86_64 only. Local packaging on another architecture is allowed for testing
# with HUABRIDGE_PACKAGE_ANY_ARCH=1; the files then carry the real architecture in their names
# (huabridge-linux_<version>_aarch64.AppImage, huabridge-cli-linux_<version>_aarch64.zip) so they
# cannot be mistaken for a release and must not be published. Containers without FUSE need nothing
# extra: the script sets APPIMAGE_EXTRACT_AND_RUN unless the caller already did.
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

if [ "$(uname -s)" != Linux ]; then
    printf 'package-linux.sh builds Linux artifacts and needs a Linux host; run it in the\n'
    printf 'Ubuntu 22.04 container described in docs/releasing.md.\n' >&2
    exit 1
fi

# tauri-bundler names an AppImage `amd64` on x86_64 and `aarch64` on arm64; the script requires
# that exact name below. Release filenames drop the architecture, and a local any-architecture build
# adds it.
MACHINE=$(uname -m)
case "$MACHINE" in
    x86_64 | amd64)
        APPIMAGE_ARCH=amd64
        RUST_ARCH=x86_64
        ;;
    aarch64 | arm64)
        APPIMAGE_ARCH=aarch64
        RUST_ARCH=aarch64
        ;;
    *)
        printf 'Linux releases are x86_64 only; uname -m reports %s\n' "$MACHINE" >&2
        exit 1
        ;;
esac

if [ "$MACHINE" != x86_64 ]; then
    if [ "${HUABRIDGE_PACKAGE_ANY_ARCH:-0}" != 1 ]; then
        printf 'Linux releases are x86_64 only; this host is %s.\n' "$MACHINE" >&2
        printf 'Set HUABRIDGE_PACKAGE_ANY_ARCH=1 to package for local testing; the files are\n'
        printf 'named for the real architecture and must not be published.\n' >&2
        exit 1
    fi
    printf 'WARNING: packaging %s for local testing; these files must not be published.\n' \
        "$MACHINE" >&2
fi

# Linux releases are x86_64 only, so release filenames carry no architecture. A local
# any-architecture build adds the real one, so it can never be mistaken for a release.
APPIMAGE_NAME="huabridge-linux_${VERSION}.AppImage"
ARCHIVE_NAME="huabridge-cli-linux_${VERSION}"
if [ "$RUST_ARCH" != x86_64 ]; then
    APPIMAGE_NAME="huabridge-linux_${VERSION}_${RUST_ARCH}.AppImage"
    ARCHIVE_NAME="huabridge-cli-linux_${VERSION}_${RUST_ARCH}"
fi

# Resolve a relative CARGO_TARGET_DIR from the repository root, as tauri build does.
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
case "$TARGET" in
    /*) ;;
    *) TARGET="$ROOT/$TARGET" ;;
esac

UI="$ROOT/apps/desktop/ui"
TAURI="$ROOT/apps/desktop/src-tauri"
DIST="$ROOT/dist"
BUNDLE="$TARGET/release/bundle/appimage"

# linuxdeploy and appimagetool ship as AppImages and are fetched by the bundler; extracting them
# costs a little time but works in containers and on hosts without FUSE.
if [ -z "${APPIMAGE_EXTRACT_AND_RUN:-}" ]; then
    APPIMAGE_EXTRACT_AND_RUN=1
    export APPIMAGE_EXTRACT_AND_RUN
fi

step() {
    printf '==> %s\n' "$1"
}

step "npm ci (apps/desktop/ui)"
npm --prefix "$UI" ci --include=dev

# tauri.linux.conf.json merges automatically; tauri.bundle.conf.json carries the macOS Swift helper
# and tauri.dev.conf.json the ad-hoc macOS signing, so neither belongs in a Linux release build.
step "tauri build --bundles appimage"
(cd "$TAURI" && "$UI/node_modules/.bin/tauri" build \
    --bundles appimage \
    --config "{\"version\": \"$VERSION\"}")

# The bundler names the file HuaBridge_<version>_<arch>.AppImage; require that exact name so an
# AppImage left over from another build can never be shipped under this version.
APPIMAGE="$BUNDLE/HuaBridge_${VERSION}_${APPIMAGE_ARCH}.AppImage"
if [ ! -f "$APPIMAGE" ]; then
    printf 'tauri build produced no %s\n' "${APPIMAGE##*/}" >&2
    for candidate in "$BUNDLE"/*.AppImage; do
        if [ -f "$candidate" ]; then
            printf '  found %s\n' "${candidate##*/}" >&2
        fi
    done
    exit 1
fi

step "cargo build --release -p huabridge-cli"
cargo build --release -p huabridge-cli --locked

mkdir -p "$DIST"
cp "$APPIMAGE" "$DIST/$APPIMAGE_NAME"
chmod 755 "$DIST/$APPIMAGE_NAME"

# Stage the CLI payload under its archive directory, then zip it from there so the members are
# prefixed with that directory and keep their modes.
STAGE="$TARGET/package/linux-cli"
rm -rf "$STAGE"
mkdir -p "$STAGE/$ARCHIVE_NAME"
cp "$TARGET/release/huabridge-cli" "$STAGE/$ARCHIVE_NAME/huabridge-cli"
chmod 755 "$STAGE/$ARCHIVE_NAME/huabridge-cli"
cp "$ROOT/LICENSE" "$ROOT/NOTICE.md" "$ROOT/THIRD_PARTY_NOTICES.md" "$STAGE/$ARCHIVE_NAME/"
cp -R "$ROOT/LICENSES" "$STAGE/$ARCHIVE_NAME/LICENSES"

step "zip the CLI"
rm -f "$DIST/$ARCHIVE_NAME.zip"
(cd "$STAGE" && zip -X -q -r "$DIST/$ARCHIVE_NAME.zip" "$ARCHIVE_NAME")

printf 'Packaged %s\n' "$DIST/$APPIMAGE_NAME"
printf 'Packaged %s\n' "$DIST/$ARCHIVE_NAME.zip"
