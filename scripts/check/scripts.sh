#!/bin/sh
# ShellCheck and actionlint: every tracked shell script and every GitHub workflow.
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/lib.sh"

step "ShellCheck and actionlint"
scripts/lint-scripts.sh
