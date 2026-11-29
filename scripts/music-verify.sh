#!/bin/sh
# Offline helpers for docs/desktop-music.md.
#
# `fixture` writes the synthetic, equal-payload MP3 pair the timing runs use. `summary` parses the
# timing lines with an allowlist and strict value rules, so a report never copies an address,
# account, token, file name or URL out of a raw log. `selftest` proves that with an adversarial log.
# No mode opens Bluetooth, starts the desktop app or makes a network request.
set -eu

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

usage() {
    cat <<'EOF'
usage: scripts/music-verify.sh fixture [OUTPUT_DIR] [SUFFIX]
       scripts/music-verify.sh summary LOG...
       scripts/music-verify.sh ab [OUTPUT_DIR] [ADDRESS]
       scripts/music-verify.sh selftest

fixture   Generate or verify the equal-payload MP3 pair with distinct names.
          The names get SUFFIX before the extension (for example -r2).
          Set MUSIC_VERIFY_REGENERATE=1 to rebuild an existing base file.
summary   Print normalized `upload timing` / `write timing` lines. Only
          allowlisted metric keys with numeric or known enum values are
          emitted; other fields are omitted and malformed lines are rejected.
ab        Print the four-arm live measurement commands (baseline, batched,
          window 2, window 4). This mode only prints: it never runs a command,
          opens Bluetooth or touches a watch. ADDRESS is required by the CLI.
selftest  Run the offline adversarial log test for `summary` with fake
          address and token values.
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

# Parses one log. The awk program recognizes a timing line by its two-token marker, then keeps
# only exact allowlisted keys. Every value must match the field's type; a malformed known field
# rejects the whole line. Unknown fields are counted, never printed. The output is rebuilt from the
# allowlist, so arbitrary trailing text cannot reach stdout.
summary_log() {
    run=$1
    log=$2
    awk -v run="$run" '
        function is_num(value) {
            return value ~ /^[0-9]+([.][0-9]+)?$/
        }
        function is_uint(value) {
            return value ~ /^[0-9]+$/
        }
        function is_dash_uint(value) {
            return value == "-" || value ~ /^[0-9]+$/
        }
        function valid(key, value) {
            if (key == "outcome") {
                return value ~ /^(complete|cut|budget|stopped)$/
            }
            if (key == "final_wait_ms") {
                return value == "none" || is_num(value)
            }
            if (key == "metadata_ms") {
                return value == "before" || value == "absent" || is_num(value)
            }
            if (key == "metadata_wait_budget_ms" || key == "metadata_waited_ms") {
                return value == "absent" || is_num(value)
            }
            if (key == "unit_size" || key == "req_bytes_min" || key == "req_bytes_max") {
                return is_dash_uint(value)
            }
            if (key == "conn" || key == "rounds" || key == "frames" || key == "bytes" ||
                key == "gaps" || key == "writes" || key == "helper_samples" ||
                key == "helper_fragments" || key == "rust_writes" || key == "rust_ok" ||
                key == "rust_failed") {
                return is_uint(value)
            }
            return is_num(value)
        }
        function warn(message) {
            printf "run %s: %s\n", run, message > "/dev/stderr"
        }
        BEGIN {
            upload_n = split("conn outcome data_ms rounds frames bytes rate_kib_s chunk_send_total_ms chunk_send_max_ms gap_total_ms gap_max_ms gaps final_wait_ms local_residual_ms unit_size req_bytes_min req_bytes_max writes metadata_ms metadata_wait_budget_ms metadata_waited_ms", upload_keys, " ")
            write_n = split("helper_samples helper_command_total_ms helper_command_max_ms helper_fragment_total_ms helper_fragments rust_writes rust_ok rust_failed rust_ok_await_total_ms rust_ok_await_max_ms", write_keys, " ")
        }
        {
            kind = ""
            start = 0
            for (i = 1; i < NF; i++) {
                if ($i == "upload" && $(i + 1) == "timing") {
                    kind = "upload"
                    start = i + 2
                    break
                }
                if ($i == "write" && $(i + 1) == "timing") {
                    kind = "write"
                    start = i + 2
                    break
                }
            }
            if (kind == "") {
                next
            }

            if (kind == "upload") {
                key_count = upload_n
                for (i = 1; i <= key_count; i++) {
                    keys[i] = upload_keys[i]
                }
            } else {
                key_count = write_n
                for (i = 1; i <= key_count; i++) {
                    keys[i] = write_keys[i]
                }
            }

            delete allowed
            delete seen
            delete value
            for (i = 1; i <= key_count; i++) {
                allowed[keys[i]] = 1
            }

            unknown = 0
            have = 0
            bad = 0
            for (j = start; j <= NF; j++) {
                token = $j
                equals = index(token, "=")
                if (equals == 0) {
                    unknown++
                    continue
                }
                key = substr(token, 1, equals - 1)
                field_value = substr(token, equals + 1)
                if (!(key in allowed)) {
                    unknown++
                    continue
                }
                if (!valid(key, field_value)) {
                    bad = 1
                    break
                }
                value[key] = field_value
                seen[key] = 1
                have = 1
            }

            if (bad || !have) {
                warn("rejected malformed " kind " timing line")
                next
            }
            for (i = 1; i <= key_count; i++) {
                if (!(keys[i] in seen)) {
                    warn("rejected incomplete " kind " timing line")
                    next
                }
            }

            if (!printed) {
                printf "# run %s\n", run
                printed = 1
            }
            line = kind " timing"
            for (i = 1; i <= key_count; i++) {
                key = keys[i]
                line = line " " key "=" value[key]
            }
            print line
            if (unknown > 0) {
                warn("ignored " unknown " unknown field(s) in " kind " timing")
            }
        }
    ' "$log"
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
        lines=$(summary_log "$index" "$log")
        if [ -z "$lines" ]; then
            printf 'run %s: no valid timing lines\n' "$index" >&2
            continue
        fi
        found=$((found + 1))
        printf '%s\n' "$lines"
    done

    [ "$found" -gt 0 ] || fail "no valid timing lines in the supplied logs"
}

# Prints the four-arm live procedure. Nothing here runs a command or opens Bluetooth: the owner
# approves each arm, and each arm is one attempt with a distinct synthetic file name.
ab() {
    out=${1:-"$ROOT/target/music-verification/fixtures"}
    address=${2:-"AA:BB:CC:DD:EE:FF"}
    cli="target/HuaBridge.app/Contents/MacOS/huabridge-fit"

    cat <<EOF
# One-connection A/B measurement. Nothing below runs from this script.
# Prepare (offline; two fixture runs give four distinct file names):
scripts/music-verify.sh fixture "$out"
scripts/music-verify.sh fixture "$out" -r2
scripts/build-cli-app.sh

# One attempt per arm, in this order, with the owner present. Rebuild once, then run each line.
# Arm 1 - baseline: one write per 28/06 message.
HUABRIDGE_UPLOAD_TIMING=1 HUABRIDGE_UPLOAD_BATCH=0 \\
  $cli music upload "$out/fit4-time-a.mp3" --device $address --confirm-upload \\
  > "$out/arm1-baseline.json" 2> "$out/arm1-baseline.log"
# Arm 2 - batched: one write per 28/05 round (8 frames on the Fit 4).
HUABRIDGE_UPLOAD_TIMING=1 \\
  $cli music upload "$out/fit4-time-b.mp3" --device $address --confirm-upload \\
  > "$out/arm2-batched.json" 2> "$out/arm2-batched.log"
# Arm 3 - batched with two RFCOMM fragments in flight.
HUABRIDGE_UPLOAD_TIMING=1 HUABRIDGE_HELPER_WRITE_WINDOW=2 \\
  $cli music upload "$out/fit4-time-a-r2.mp3" --device $address --confirm-upload \\
  > "$out/arm3-window2.json" 2> "$out/arm3-window2.log"
# Arm 4 - batched with four RFCOMM fragments in flight.
HUABRIDGE_UPLOAD_TIMING=1 HUABRIDGE_HELPER_WRITE_WINDOW=4 \\
  $cli music upload "$out/fit4-time-b-r2.mp3" --device $address --confirm-upload \\
  > "$out/arm4-window4.json" 2> "$out/arm4-window4.log"

# Sanitized metric sheet (addresses, account ids and names never reach stdout):
scripts/music-verify.sh summary "$out"/arm*-*.log
EOF
}

selftest() {
    need mktemp
    need grep
    dir=$(mktemp -d "${TMPDIR:-/tmp}/music-verify.XXXXXX")
    trap 'rm -rf "$dir"' EXIT HUP INT TERM

    fake_address="AA:BB:CC:DD:EE:FF"
    fake_token="FAKE_TOKEN_DO_NOT_USE"
    fake_account="FAKE_ACCOUNT_DO_NOT_USE"

    upload_fields="conn=1 outcome=complete data_ms=1.0 rounds=1 frames=1 bytes=1 rate_kib_s=1.0 chunk_send_total_ms=1.0 chunk_send_max_ms=1.0 gap_total_ms=0.0 gap_max_ms=0.0 gaps=0 final_wait_ms=0.0 local_residual_ms=0.0 unit_size=1 req_bytes_min=1 req_bytes_max=1 writes=1 metadata_ms=before metadata_wait_budget_ms=0.0 metadata_waited_ms=0.0"
    write_fields="helper_samples=1 helper_command_total_ms=1.0 helper_command_max_ms=1.0 helper_fragment_total_ms=1.0 helper_fragments=1 rust_writes=1 rust_ok=1 rust_failed=0 rust_ok_await_total_ms=1.0 rust_ok_await_max_ms=1.0"

    {
        printf '2026-01-01T00:00:00Z DEBUG upload timing %s address=%s token=%s\n' \
            "$upload_fields" "$fake_address" "$fake_token"
        printf '2026-01-01T00:00:01Z DEBUG write timing %s account=%s\n' \
            "$write_fields" "$fake_account"
        printf '2026-01-01T00:00:02Z DEBUG upload timing conn=1 outcome=%s data_ms=oops\n' \
            "$fake_token"
        printf '2026-01-01T00:00:03Z DEBUG unrelated address=%s token=%s\n' \
            "$fake_address" "$fake_token"
    } >"$dir/adversarial.log"

    out=$(summary "$dir/adversarial.log" 2>"$dir/adversarial.err")

    printf '%s\n' "$out" | grep -F 'upload timing conn=1 outcome=complete' >/dev/null ||
        fail "selftest: the valid upload summary was not emitted"
    printf '%s\n' "$out" | grep -F 'write timing helper_samples=1' >/dev/null ||
        fail "selftest: the valid write summary was not emitted"
    [ "$(printf '%s\n' "$out" | grep -c '^upload timing ')" -eq 1 ] ||
        fail "selftest: the malformed upload line was not rejected"
    [ "$(printf '%s\n' "$out" | grep -c '^write timing ')" -eq 1 ] ||
        fail "selftest: the write line count is wrong"
    grep -F 'rejected malformed upload timing line' "$dir/adversarial.err" >/dev/null ||
        fail "selftest: the rejection was not reported"
    grep -F 'ignored 2 unknown field(s) in upload timing' "$dir/adversarial.err" >/dev/null ||
        fail "selftest: unknown upload fields were not counted"
    grep -F 'ignored 1 unknown field(s) in write timing' "$dir/adversarial.err" >/dev/null ||
        fail "selftest: unknown write fields were not counted"

    for leak in "$fake_address" "$fake_token" "$fake_account" 'address=' 'token=' 'account=' 'oops'; do
        if printf '%s\n%s\n' "$out" "$(cat "$dir/adversarial.err")" | grep -F -- "$leak" >/dev/null; then
            fail "selftest: leaked $leak"
        fi
    done

    printf '2026-01-01T00:00:04Z DEBUG upload timing conn=1 outcome=%s token=%s\n' \
        "$fake_token" "$fake_token" >"$dir/malformed.log"
    if (summary "$dir/malformed.log") >"$dir/malformed.out" 2>"$dir/malformed.err"; then
        fail "selftest: a log with no valid line must fail"
    fi
    [ ! -s "$dir/malformed.out" ] ||
        fail "selftest: a rejected log wrote stdout"
    if grep -F -- "$fake_token" "$dir/malformed.err" >/dev/null; then
        fail "selftest: a rejected log leaked its input"
    fi

    printf 'selftest: ok (allowlisted metrics only; fake address/token omitted)\n'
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
    ab)
        shift
        ab "$@"
        ;;
    selftest)
        selftest
        ;;
    -h | --help | help)
        usage
        ;;
    *)
        usage >&2
        exit 2
        ;;
esac
