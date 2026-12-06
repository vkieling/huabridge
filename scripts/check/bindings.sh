#!/bin/sh
# The desktop's TypeScript bindings must match the Rust commands and DTOs.
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/lib.sh"

step "TypeScript bindings are up to date"
cargo run --quiet -p huabridge --example export-bindings
if ! git diff --exit-code -- apps/desktop/ui/src/bindings.ts; then
    printf 'apps/desktop/ui/src/bindings.ts is stale; commit the regenerated file\n' >&2
    exit 1
fi
