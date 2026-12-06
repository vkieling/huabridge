#!/bin/sh
# Lints every tracked shell script and every GitHub workflow. Offline; never touches a watch.
#
# The linters are host tooling, not repo dependencies: `brew install shellcheck actionlint`.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

for tool in shellcheck actionlint; do
    command -v "$tool" >/dev/null 2>&1 || {
        printf '%s is required: brew install %s\n' "$tool" "$tool" >&2
        exit 1
    }
done

# Only tracked scripts, so a stray local file cannot fail the gate. `scripts/cargo` has no `.sh`
# suffix, so it is listed by path. The list is NUL-separated so paths with spaces survive.
if [ -z "$(git ls-files '*.sh')" ]; then
    printf 'no tracked shell scripts found\n' >&2
    exit 1
fi
{
    git ls-files -z '*.sh'
    printf 'scripts/cargo\0'
} | xargs -0 shellcheck --format=gcc

# actionlint finds the workflow files from the repository root and uses the ShellCheck on PATH for
# the inline `run:` snippets.
actionlint

printf 'Shell and workflow lint passed.\n'
