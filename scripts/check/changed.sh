#!/bin/sh
# Runs only the offline gates a diff needs. A convenience while working; scripts/check.sh stays
# the gate before a push.
#
#   scripts/check/changed.sh          # against main
#   scripts/check/changed.sh <base>   # against another ref
#
# A changed crate runs its own gates and every package that depends on it, so a contract change
# also checks the crates that consume it. The table below is the reverse of the [dependencies] and
# [dev-dependencies] tables in the crates' Cargo.toml files; a dev-dependency changes its
# dependent's tests, so it counts. Update it when a Cargo.toml edge changes.
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/lib.sh"

dependents_of() {
    case "$1" in
        huabridge-config)
            printf '%s\n' 'huabridge-proto huabridge-session huabridge-transport huabridge-store huabridge'
            ;;
        huabridge-devices)
            printf '%s\n' 'huabridge-session huabridge-cli huabridge'
            ;;
        huabridge-proto)
            printf '%s\n' 'huabridge-devices huabridge-session huabridge-sim huabridge-store huabridge-cli huabridge'
            ;;
        huabridge-session)
            printf '%s\n' 'huabridge-store huabridge-cli huabridge'
            ;;
        huabridge-sim)
            printf '%s\n' 'huabridge-session huabridge-cli huabridge'
            ;;
        huabridge-store)
            printf '%s\n' 'huabridge-cli huabridge'
            ;;
        huabridge-test-fixtures)
            printf '%s\n' 'huabridge-proto huabridge-session huabridge-sim huabridge-store huabridge-transport'
            ;;
        huabridge-transport)
            printf '%s\n' 'huabridge-session huabridge-sim huabridge-cli huabridge'
            ;;
        *) : ;;
    esac
}

# The closure is accumulated in _closure: the package, then every dependent reachable from it.
_closure=''

_closure_of() {
    case " $_closure " in
        *" $1 "*) return 0 ;;
    esac
    _closure="$_closure $1"
    # Package names are lowercase and hyphenated; word splitting the list is intended.
    # shellcheck disable=SC2046
    set -- $(dependents_of "$1")
    for dependent in "$@"; do
        _closure_of "$dependent"
    done
}

closure_of() {
    _closure=''
    _closure_of "$1"
}

rust_packages=''

add_rust_package() {
    case " $rust_packages " in
        *" $1 "*) ;;
        *) rust_packages="$rust_packages $1" ;;
    esac
}

base=${1:-main}
if ! merge_base=$(git merge-base HEAD "$base" 2>/dev/null); then
    printf 'changed.sh: no merge base with %s; pass a ref that shares history with HEAD\n' "$base" >&2
    exit 1
fi

# Everything committed since the merge base, plus the working tree and untracked files.
files=$( {
    git diff --name-only "$merge_base"
    git ls-files --others --exclude-standard
} | sort -u)

full=0
run_scripts=0
run_bindings=0
run_macos=0
run_ui=0

while IFS= read -r file; do
    [ -n "$file" ] || continue
    case "$file" in
        Cargo.toml | Cargo.lock | rust-toolchain.toml | clippy.toml | deny.toml)
            full=1
            ;;
        crates/*)
            crate=${file#crates/}
            crate=${crate%%/*}
            closure_of "$crate"
            case " $_closure " in
                *' huabridge '*) run_bindings=1 ;;
            esac
            # shellcheck disable=SC2086
            for package in $_closure; do
                add_rust_package "$package"
            done
            ;;
        apps/cli/*)
            add_rust_package huabridge-cli
            ;;
        apps/desktop/src-tauri/*)
            add_rust_package huabridge
            run_bindings=1
            ;;
        apps/desktop/ui/*)
            run_ui=1
            ;;
        macos/*)
            run_macos=1
            ;;
        scripts/* | .github/*)
            run_scripts=1
            ;;
        docs/* | *.md)
            # Docs are covered by repo.sh, which runs unconditionally.
            ;;
        *)
            ;;
    esac
done <<EOF
$files
EOF

if [ "$full" -eq 1 ]; then
    printf 'A shared workspace manifest changed; running the full gate.\n'
    exec "$ROOT/scripts/check.sh"
fi

if [ "$run_scripts" -eq 1 ]; then
    "$ROOT/scripts/check/scripts.sh"
fi

if [ -n "$rust_packages" ]; then
    # shellcheck disable=SC2086 # package names contain no whitespace
    "$ROOT/scripts/check/rust.sh" $rust_packages
fi

if [ "$run_bindings" -eq 1 ]; then
    "$ROOT/scripts/check/bindings.sh"
fi

if [ "$run_macos" -eq 1 ]; then
    "$ROOT/scripts/check/macos.sh"
fi

if [ "$run_ui" -eq 1 ]; then
    "$ROOT/scripts/check/ui.sh"
fi

# Cheap and always relevant: the docs index and the repository-wide greps.
"$ROOT/scripts/check/repo.sh"
