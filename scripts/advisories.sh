#!/bin/sh
# Opt-in dependency checks that need the network. Not part of `scripts/check.sh`.
#
# Runs the RustSec advisory database against Cargo.lock and npm's production audit against the
# desktop UI lockfile. The weekly `Advisories` workflow runs the same commands.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

command -v cargo-deny >/dev/null 2>&1 || {
    printf 'cargo-deny is required: brew install cargo-deny\n' >&2
    exit 1
}
command -v npm >/dev/null 2>&1 || {
    printf 'npm is required: install the Node version from .nvmrc\n' >&2
    exit 1
}

printf '==> cargo deny check advisories\n'
cargo deny check advisories

printf '==> npm audit --omit=dev (apps/desktop/ui)\n'
( cd apps/desktop/ui && npm audit --omit=dev )

printf 'Advisory checks finished.\n'
