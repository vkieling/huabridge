#!/bin/sh
# Rust gates: formatting for the whole workspace, then clippy and tests for each named package,
# or for the whole workspace when no package is named.
#
#   scripts/check/rust.sh                 # workspace
#   scripts/check/rust.sh huabridge-proto # one package
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/lib.sh"

step "cargo fmt --all --check"
cargo fmt --all --check

if [ "$#" -eq 0 ]; then
    step "cargo clippy --workspace --all-targets"
    cargo clippy --workspace --all-targets -- -D warnings

    step "cargo test --workspace"
    cargo test --workspace
else
    for package in "$@"; do
        step "cargo clippy -p $package --all-targets"
        cargo clippy -p "$package" --all-targets -- -D warnings

        step "cargo test -p $package"
        cargo test -p "$package"
    done
fi
