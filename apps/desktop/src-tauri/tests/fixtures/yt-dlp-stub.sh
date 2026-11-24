#!/bin/sh
# Test fixture: a fake `yt-dlp` for the YouTube runner's offline tests (lane Y1).
#
# It never touches the network. `-J` prints a canned playlist (or video) document; a download run
# writes a tiny file at the `--output` template so the runner's rename, size and cleanup paths can
# be exercised. The app never invokes this script; it is only copied or pointed at by tests.
#
# Usage from a test:
#   HUAWEI_FIT_YT_DLP_OVERRIDE="$PWD/tests/fixtures/yt-dlp-stub.sh" cargo test ...
# (the override is a Y1 implementation detail; the contract only fixes the fixture's behaviour).

set -eu

is_playlist=0
is_json=0
output=""
id="demoTrack01"

previous=""
for argument in "$@"; do
    case "$argument" in
        -J|--dump-single-json) is_json=1 ;;
        *"list="*) is_playlist=1 ;;
        *"v=demoTrack02"*) id="demoTrack02" ;;
        *"v=demoTrack03"*) id="demoTrack03" ;;
    esac
    if [ "$previous" = "--output" ]; then
        output="$argument"
    fi
    previous="$argument"
done

if [ "$is_json" = "1" ]; then
    if [ "$is_playlist" = "1" ]; then
        cat <<'JSON'
{"_type":"playlist","id":"PLdemoPlaylist00000000000000000001","title":"Example Playlist","uploader":"Demo Channel","entries":[{"_type":"url","id":"demoTrack01","title":"Example Session One","duration":214,"uploader":"Demo Channel"},{"_type":"url","id":"demoTrack02","title":"Example Session Two","duration":187,"uploader":"Demo Channel"},{"_type":"url","id":"demoTrack03","title":"Example Session Three","duration":245,"uploader":"Demo Channel"}]}
JSON
    else
        case "$id" in
            demoTrack02) title="Example Session Two"; duration=187 ;;
            demoTrack03) title="Example Session Three"; duration=245 ;;
            *) title="Example Session One"; duration=214 ;;
        esac
        printf '{"_type":"video","id":"%s","title":"%s","uploader":"Demo Channel","duration":%s}\n' \
            "$id" "$title" "$duration"
    fi
    exit 0
fi

if [ -z "$output" ]; then
    printf 'yt-dlp-stub: a download run needs --output\n' >&2
    exit 2
fi

# The runner's template is <cache>/<videoId>/%(id)s.%(ext)s. Fill it the way yt-dlp would.
target=$(printf '%s' "$output" | sed "s/%(id)s/$id/g; s/%(ext)s/mp3/g")
directory=$(dirname "$target")
mkdir -p "$directory"
# A small, well-formed-enough payload: 4 KiB of a silent MP3 frame pattern is not needed here.
head -c 4096 /dev/zero > "$target"
printf 'download:4096/4096\n'
printf 'yt-dlp-stub: wrote %s\n' "$target" >&2
exit 0
