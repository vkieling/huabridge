#!/bin/sh
# Every offline gate in one command. Never touches a watch.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

# Homebrew's rustup is not on the default PATH.
if [ -d /opt/homebrew/opt/rustup/bin ]; then
    PATH="/opt/homebrew/opt/rustup/bin:$PATH"
    export PATH
fi

step() {
    printf '==> %s\n' "$1"
}

step "ShellCheck and actionlint"
scripts/lint-scripts.sh

step "cargo fmt --all --check"
cargo fmt --all --check

step "cargo clippy --workspace --all-targets"
cargo clippy --workspace --all-targets -- -D warnings

step "cargo test --workspace"
cargo test --workspace

step "TypeScript bindings are up to date"
cargo run --quiet -p huabridge-desktop --example export-bindings
if ! git diff --exit-code -- apps/desktop/ui/src/bindings.ts; then
    printf 'apps/desktop/ui/src/bindings.ts is stale; commit the regenerated file\n' >&2
    exit 1
fi

if [ -f macos/Package.swift ]; then
    step "swift test (macos/, Bluetooth helper)"
    ( cd macos && swift test )
fi

if [ -f apps/desktop/ui/package.json ]; then
    step "npm ci (apps/desktop/ui)"
    ( cd apps/desktop/ui && npm ci )

    step "npm run build (apps/desktop/ui)"
    ( cd apps/desktop/ui && npm run build )

    step "npm run lint (apps/desktop/ui)"
    ( cd apps/desktop/ui && npm run lint )

    step "npm test (apps/desktop/ui)"
    ( cd apps/desktop/ui && npm test )
fi

printf 'All gates passed.\n'
