#!/bin/sh
# Regenerates THIRD_PARTY_NOTICES.md and LICENSES/npm from the installed dependencies.
#
# Offline: it runs `cargo metadata` (with --locked), reads apps/desktop/ui/package-lock.json, the
# installed node_modules tree and ~/.cargo/registry/src. It does not use the network.
#
# Usage:
#   scripts/third-party-notices.sh [NODE_MODULES_DIR]
#
# NODE_MODULES_DIR defaults to apps/desktop/ui/node_modules in this worktree. From a worktree
# without node_modules, pass the installed tree explicitly, for example:
#   scripts/third-party-notices.sh /path/to/HuaweiFitCLI/apps/desktop/ui/node_modules
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

for tool in cargo node; do
    command -v "$tool" >/dev/null 2>&1 || {
        printf '%s is required to regenerate THIRD_PARTY_NOTICES.md\n' "$tool" >&2
        exit 1
    }
done

NODE_MODULES=${1:-"$ROOT/apps/desktop/ui/node_modules"}
if [ ! -d "$NODE_MODULES" ]; then
    printf 'node_modules not found: %s\n' "$NODE_MODULES" >&2
    printf 'usage: %s [NODE_MODULES_DIR]\n' "$0" >&2
    exit 1
fi

TMPDIR_NOTICES=$(mktemp -d)
trap 'rm -rf "$TMPDIR_NOTICES"' EXIT HUP INT TERM

cargo metadata --format-version 1 --locked >"$TMPDIR_NOTICES/metadata.json"

node "$ROOT/scripts/third-party-notices.mjs" \
    "$TMPDIR_NOTICES/metadata.json" \
    "$ROOT/apps/desktop/ui/package-lock.json" \
    "$ROOT" \
    "$NODE_MODULES" \
    >"$ROOT/THIRD_PARTY_NOTICES.md"

printf 'Wrote THIRD_PARTY_NOTICES.md and LICENSES/npm\n'
