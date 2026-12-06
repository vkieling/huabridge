#!/bin/sh
# The desktop UI: install, build, lint and test. Skipped when the UI is not present.
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/lib.sh"

if [ ! -f apps/desktop/ui/package.json ]; then
    printf 'no apps/desktop/ui/package.json; skipping the UI gates\n'
    exit 0
fi

step "npm ci (apps/desktop/ui)"
( cd apps/desktop/ui && npm ci )

step "npm run build (apps/desktop/ui)"
( cd apps/desktop/ui && npm run build )

step "npm run lint (apps/desktop/ui)"
( cd apps/desktop/ui && npm run lint )

step "npm test (apps/desktop/ui)"
( cd apps/desktop/ui && npm test )
