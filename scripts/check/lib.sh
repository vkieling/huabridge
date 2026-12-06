#!/bin/sh
# Shared setup for the offline gates. Sourced by scripts/check.sh and every scripts/check/*.sh,
# never run on its own.
#
# Sets ROOT to the repository root, puts Homebrew's rustup on PATH and defines step(). Each gate
# keeps its own `set -eu` so sourcing this file cannot change the caller's options.

# The gates live one or two directories below the root: scripts/check.sh and scripts/check/*.sh.
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
while [ ! -f "$ROOT/Cargo.toml" ]; do
    if [ "$ROOT" = / ]; then
        printf 'lib.sh: no Cargo.toml above %s\n' "$0" >&2
        exit 1
    fi
    ROOT=$(dirname -- "$ROOT")
done
cd "$ROOT" || exit 1

# Homebrew's rustup is not on the default PATH.
if [ -d /opt/homebrew/opt/rustup/bin ]; then
    PATH="/opt/homebrew/opt/rustup/bin:$PATH"
    export PATH
fi

step() {
    printf '==> %s\n' "$1"
}
