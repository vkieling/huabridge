#!/bin/sh
# Repository-wide guards: the docs index plus the greps that keep shared names in one place.
# Cheap and offline; never touches a watch.
set -eu

# The path is resolved at runtime; lib.sh is linted on its own.
# shellcheck disable=SC1091
. "$(dirname -- "$0")/lib.sh"

failed=0

# Every docs page must be reachable from docs/README.md, or from its own folder's README.md for the
# grouped folders (data/, devices/, history/). The layout is flat or one directory deep.
step "Documentation index"
for doc in docs/*.md docs/*/*.md; do
    if [ ! -f "$doc" ] || [ "$doc" = docs/README.md ]; then
        continue
    fi
    folder=$(dirname -- "$doc")
    if [ -f "$folder/README.md" ] && [ "$folder/README.md" != docs/README.md ] &&
        grep -Fq "]($(basename -- "$doc"))" "$folder/README.md"; then
        continue
    fi
    if grep -Fq "](${doc#docs/})" docs/README.md; then
        continue
    fi
    printf '%s is not linked from docs/README.md or %s/README.md\n' "$doc" "$folder" >&2
    failed=1
done

# A `HUABRIDGE_*` name lives in huabridge-config's env module, never as a literal at a call site.
# Only a quoted name counts: prose and `HUABRIDGE_X=1` examples are not variables.
step "HUABRIDGE_* names live in huabridge-config"
literals=$(git grep -n --untracked -E '"HUABRIDGE_[A-Z0-9_]+"' -- \
    '*.rs' ':(exclude)crates/huabridge-config/**' || true)
if [ -n "$literals" ]; then
    printf '%s\n' "$literals" >&2
    printf 'move each name into crates/huabridge-config/src/env.rs and import it\n' >&2
    failed=1
fi

# A hardcoded configuration path lives in huabridge-config's path helpers. Only a quoted path
# literal in Rust or Swift counts; docs, comments and UI copy may name the user-facing path.
step "Storage paths live in huabridge-config"
paths=$(git grep -n --untracked -E '["'"'"'](~/)?\.config/huabridge' -- \
    '*.rs' '*.swift' ':(exclude)crates/huabridge-config/**' |
    grep -Ev '^[^:]+:[0-9]+:[[:space:]]*(//|\*|/\*|#)' || true)
if [ -n "$paths" ]; then
    printf '%s\n' "$paths" >&2
    printf 'build the path with huabridge_config::config_directory instead\n' >&2
    failed=1
fi

# The simulator implements the watch side itself; importing the client's auth or codec module
# would let one bug make the client and the simulator agree. Comments may name the rule.
step "huabridge-sim implements the watch side independently"
pattern='huabridge_proto::(auth|codec)([^[:alnum:]_]|$)|huabridge_proto::\{([^}]*[^[:alnum:]_])?(auth|codec)([^[:alnum:]_]|$)'
imports=$(git grep -n --untracked -E "$pattern" -- 'crates/huabridge-sim/*.rs' |
    grep -Ev '^[^:]+:[0-9]+:[[:space:]]*(//|\*|/\*)' || true)
if [ -n "$imports" ]; then
    printf '%s\n' "$imports" >&2
    printf 'huabridge-sim must implement the watch side without huabridge_proto::{auth, codec}\n' >&2
    failed=1
fi

if [ "$failed" -ne 0 ]; then
    printf 'Repository guards failed.\n' >&2
    exit 1
fi
