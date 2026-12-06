#!/bin/sh
# Every offline gate in one command. Never touches a watch.
#
# The scoped gates live in scripts/check/; `scripts/check/changed.sh` runs only the ones a diff
# needs. CI calls this script.
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/check/lib.sh"

scripts/check/scripts.sh
scripts/check/rust.sh
scripts/check/bindings.sh
scripts/check/macos.sh
scripts/check/ui.sh
scripts/check/repo.sh

printf 'All gates passed.\n'
