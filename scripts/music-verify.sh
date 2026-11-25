#!/bin/sh
# Offline helpers for docs/music-verification.md.
#
# `fixture` writes the synthetic, equal-payload MP3 pair the timing runs use. `summary` prints
# only the privacy-safe timing lines from captured logs, so a report never copies an address,
# account, file name or URL out of a raw log. Neither mode opens Bluetooth, starts the desktop app
# or makes a network request.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

usage() {
    cat <<'EOF'
usage: scripts/music-verify.sh fixture [OUTPUT_DIR] [SUFFIX]
       scripts/music-verify.sh summary LOG...

fixture  Generate or verify the equal-payload MP3 pair with distinct names.
         The names get SUFFIX before the extension (for example -r2).
         Set MUSIC_VERIFY_REGENERATE=1 to rebuild an existing base file.
summary  Print only the `upload timing` and `write timing` lines, without
         timestamps or log prefixes, one block per LOG.
EOF
}

fail() {
    printf '%s\n' "$1" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "$1 is required for this mode"
}

fixture() {
    out=${1:-"$ROOT/target/music-verification/fixtures"}
    suffix=${2:-}

    case "$suffix" in
        */* | *[!A-Za-z0-9._-]*)
            fail "the suffix may contain only letters, digits, dot, underscore and hyphen"
            ;;
    esac

    need ffmpeg
    need ffprobe
    need shasum
    need wc

    mkdir -p "$out"
    base="$out/fit4-time-base.mp3"
    a="$out/fit4-time-a$suffix.mp3"
    b="$out/fit4-time-b$suffix.mp3"

    if [ ! -f "$base" ] || [ "${MUSIC_VERIFY_REGENERATE:-0}" = "1" ]; then
        # 55 s of silence at 128 kbps is the historical live file's size class (~860 KiB), and is
        # unquestionably synthetic. The pair is copied from this one file, so payloads are equal.
        ffmpeg -nostdin -hide_banner -loglevel error \
            -f lavfi -i anullsrc=r=44100:cl=mono -t 55 \
            -c:a libmp3lame -b:a 128k -write_xing 0 -id3v2_version 0 \
            -fflags +bitexact -flags:a +bitexact \
            -y "$base"
    fi

    [ -s "$base" ] || fail "the base fixture is empty: $base"
    cp "$base" "$a"
    cp "$base" "$b"

    format=$(ffprobe -v error -show_entries format=format_name -of csv=p=0 "$a")
    case "$format" in
        *mp3*) ;;
        *) fail "the fixture is not MP3: $format" ;;
    esac

    duration=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$a")
    size_a=$(wc -c <"$a" | tr -d ' ')
    size_b=$(wc -c <"$b" | tr -d ' ')
    hash_a=$(shasum -a 256 "$a" | awk '{print $1}')
    hash_b=$(shasum -a 256 "$b" | awk '{print $1}')

    [ "$size_a" = "$size_b" ] || fail "the pair has different sizes"
    [ "$hash_a" = "$hash_b" ] || fail "the pair has different payloads"

    printf 'fixture bytes=%s sha256=%s duration_s=%s format=mp3\n' \
        "$size_a" "$hash_a" "$duration"
    printf 'a=%s\n' "$a"
    printf 'b=%s\n' "$b"
    printf 'equal_payloads=yes distinct_names=yes\n'
}

summary() {
    [ "$#" -gt 0 ] || {
        usage >&2
        exit 2
    }

    for log in "$@"; do
        [ -f "$log" ] || fail "not a file: $log"
    done

    found=0
    index=0
    for log in "$@"; do
        index=$((index + 1))
        lines=$(sed -n -E 's/^.*(upload timing |write timing )/\1/p' "$log")
        if [ -z "$lines" ]; then
            printf 'run %s: no timing lines\n' "$index" >&2
            continue
        fi
        found=$((found + 1))
        printf '# run %s\n%s\n' "$index" "$lines"
    done

    [ "$found" -gt 0 ] || fail "no timing lines in the supplied logs"
}

command=${1:-}
case "$command" in
    fixture)
        shift
        fixture "$@"
        ;;
    summary)
        shift
        summary "$@"
        ;;
    -h | --help | help)
        usage
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
