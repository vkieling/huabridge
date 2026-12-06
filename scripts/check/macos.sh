#!/bin/sh
# The macOS Bluetooth helper's Swift tests. Skipped off macOS or when the package is absent.
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/lib.sh"

if [ ! -f macos/Package.swift ]; then
    printf 'no macos/Package.swift; skipping swift test\n'
    exit 0
fi

if [ "$(uname -s)" != Darwin ]; then
    printf 'swift test needs macOS; skipping the helper tests\n'
    exit 0
fi

step "swift test (macos/, Bluetooth helper)"
( cd macos && swift test )
