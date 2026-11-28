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
#
# Behaviour switches, all offline:
#   --version / -version       print a plausible version line (tool discovery)
#   a `list=` URL containing   PLtimeout      sleep instead of answering (resolve timeout)
#     PLhuge                   print more bytes than the runner accepts (stdout cap)
#     PLvideoonly              answer with a video document (not a playlist)
#     PLunavailable            answer with a mixed playlist (private/deleted/duplicate/no id)
#     RDdemoMix                answer with a two-item mix playlist (mix URL forms)
#   a `v=` URL without `list=` is answered with the same one-video document, exactly like the
#     metadata read a single-video resolve uses.
#   a `v=` URL naming          demoFail01     fail with an error that carries a URL and a title
#     demoBadMeta1             fail the metadata read
#     demoHang01               sleep without printing progress (idle timeout)
#     demoCancel1              print one progress line, sleep, print another (cancel)
#     demoGroup1               start a background child, record its pid, then hang (group kill)
#
# When the working directory contains a `.yt-dlp-stub-record` marker, the argument vector of the
# run is written to `.yt-dlp-stub-args`, one argument per line, so a test can assert it without
# setting an environment variable.

set -eu

if [ -f "$PWD/.yt-dlp-stub-record" ]; then
    printf '%s\n' "$@" > "$PWD/.yt-dlp-stub-args"
fi

case "${1:-}" in
    --version)
        printf '2026.11.23\n'
        exit 0
        ;;
    -version)
        printf 'ffmpeg version 8.0.1-stub Copyright (c) 2000-2026 the FFmpeg developers\n'
        exit 0
        ;;
esac

is_playlist=0
is_json=0
is_search=0
output=""
id="demoTrack01"

previous=""
for argument in "$@"; do
    case "$argument" in
        -J|--dump-single-json) is_json=1 ;;
        *"list="*) is_playlist=1 ;;
        *ytsearch5:*) is_search=1 ;;
        *"v="*)
            id="${argument##*v=}"
            id="${id%%&*}"
            ;;
    esac
    if [ "$previous" = "--output" ]; then
        output="$argument"
    fi
    previous="$argument"
done

# Apple Music's matcher searches YouTube instead of reading a playlist. The canned answers cover a
# high-confidence artist "Topic" result, a low-confidence cover with a shorter duration, and a
# search with nothing related.
if [ "$is_json" = "1" ] && [ "$is_search" = "1" ]; then
    case "$*" in
        *"Example Session One"*)
            cat <<'JSON'
{"_type":"playlist","id":"search-one","title":"Example Session One search","entries":[{"_type":"url","id":"demoCover01","title":"Example Session One (Cover)","duration":214,"channel":"Cover Band"},{"_type":"url","id":"demoTopic01","title":"Example Session One","duration":214,"channel":"Demo Artist - Topic"},{"_type":"url","id":"demoLong01","title":"Example Session One (Extended)","duration":301,"channel":"Demo Artist"}]}
JSON
            exit 0
            ;;
        *"Example Session Three"*)
            cat <<'JSON'
{"_type":"playlist","id":"search-three","title":"Example Session Three search","entries":[{"_type":"url","id":"demoLive03","title":"Example Session Three (Live)","duration":232,"channel":"Cover Channel"},{"_type":"url","id":"demoOther03","title":"A Different Song","duration":245,"channel":"Another Channel"}]}
JSON
            exit 0
            ;;
        *)
            cat <<'JSON'
{"_type":"playlist","id":"search-empty","title":"No related results","entries":[]}
JSON
            exit 0
            ;;
    esac
fi

if [ "$is_json" = "1" ] && [ "$is_playlist" = "1" ]; then
    case "$*" in
        *PLtimeout*)
            sleep 5
            exit 0
            ;;
        *PLhuge*)
            head -c 20000 /dev/zero | tr '\0' 'x'
            exit 0
            ;;
        *PLvideoonly*)
            printf '{"_type":"video","id":"demoTrack01","title":"A Single Video"}\n'
            exit 0
            ;;
        *PLunavailable*)
            cat <<'JSON'
{"_type":"playlist","id":"PLunavailable000000000000000","title":"Mixed Playlist","channel":"Demo Channel","entries":[{"_type":"url","id":"demoTrack01","title":"Example Session One","duration":214,"uploader":"Demo Channel","thumbnails":[{"url":"https://i.ytimg.com/vi/demoTrack01/default.jpg","width":120,"height":90},{"url":"https://i.ytimg.com/vi/demoTrack01/hqdefault.jpg","width":480,"height":360}]},{"_type":"url","id":"demoGone001","title":"Gone Video","duration":100,"is_unavailable":true,"thumbnail":"http://i.ytimg.com/vi/demoGone001/default.jpg"},{"_type":"url","id":"demoPriv001","title":"Private Video","availability":"private","thumbnail":"https://i.ytimg.com.evil.example/vi/demoPriv001/default.jpg"},{"_type":"url","id":"demoTrack01","title":"A Duplicate","duration":1},{"id":null,"title":"No id at all","is_unavailable":true},{"_type":"url","id":"demoNoMeta1","title":"No Duration","thumbnail":"https://i9.ytimg.com/vi/demoNoMeta1/default.jpg"}]}
JSON
            exit 0
            ;;
        *RDdemoMix*)
            cat <<'JSON'
{"_type":"playlist","id":"RDdemoMix000000000000000001","title":"Mix - Demo Channel","channel":"Demo Channel","entries":[{"_type":"url","id":"demoTrack02","title":"Example Session Two","duration":187,"uploader":"Demo Channel"},{"_type":"url","id":"demoTrack01","title":"Example Session One","duration":214,"uploader":"Demo Channel"}]}
JSON
            exit 0
            ;;
        *)
            cat <<'JSON'
{"_type":"playlist","id":"PLdemoPlaylist00000000000000000001","title":"Example Playlist","uploader":"Demo Channel","entries":[{"_type":"url","id":"demoTrack01","title":"Example Session One","duration":214,"uploader":"Demo Channel","thumbnails":[{"url":"https://i.ytimg.com/vi/demoTrack01/default.jpg","width":120,"height":90},{"url":"https://i.ytimg.com/vi/demoTrack01/hqdefault.jpg","width":480,"height":360}]},{"_type":"url","id":"demoTrack02","title":"Example Session Two","duration":187,"uploader":"Demo Channel","thumbnail":"https://i.ytimg.com/vi/demoTrack02/mqdefault.jpg"},{"_type":"url","id":"demoTrack03","title":"Example Session Three","duration":245,"uploader":"Demo Channel"}]}
JSON
            exit 0
            ;;
    esac
fi

if [ "$is_json" = "1" ]; then
    case "$id" in
        demoBadMeta1)
            printf 'ERROR: [youtube] %s: Something went wrong at https://example.invalid/watch\n' "$id" >&2
            exit 1
            ;;
        demoTrack02) title="Example Session Two"; duration=187 ;;
        demoTrack03) title="Example Session Three"; duration=245 ;;
        demoGone001) title="Gone Video"; duration=100 ;;
        demoPriv001) title="Private Video"; duration=0 ;;
        demoNoMeta1) title="No Duration"; duration=0 ;;
        demoFail01) title="Failing Item"; duration=42 ;;
        demoHang01) title="Hanging Item"; duration=42 ;;
        demoCancel1) title="Cancelled Item"; duration=42 ;;
        *) title="Example Session One"; duration=214 ;;
    esac
    printf '{"_type":"video","id":"%s","title":"%s","uploader":"Demo Channel","duration":%s,"thumbnails":[{"url":"https://i.ytimg.com/vi/%s/default.jpg","width":120,"height":90}]}\n' \
        "$id" "$title" "$duration" "$id"
    exit 0
fi

if [ -z "$output" ]; then
    printf 'yt-dlp-stub: a download run needs --output\n' >&2
    exit 2
fi

case "$id" in
    demoFail01)
        printf 'ERROR: [youtube] %s: Video unavailable: Example Title https://www.youtube.com/watch?v=%s\n' \
            "$id" "$id" >&2
        exit 1
        ;;
    demoHang01)
        sleep 5
        exit 0
        ;;
    demoCancel1)
        printf 'download:1024/4096\n'
        sleep 5
        printf 'download:4096/4096\n'
        exit 0
        ;;
    demoGroup1)
        # A stand-in for the ffmpeg yt-dlp starts: a background child in the same process group.
        # The runner's cancel must take it down with yt-dlp, not leave it sleeping.
        sleep 30 &
        printf '%s' "$!" > "$PWD/.yt-dlp-stub-child"
        printf 'download:1024/4096\n'
        sleep 30
        exit 0
        ;;
esac

# The runner's template is <cache>/<videoId>/%(id)s.%(ext)s. Fill it the way yt-dlp would.
target=$(printf '%s' "$output" | sed "s/%(id)s/$id/g; s/%(ext)s/mp3/g")
directory=$(dirname "$target")
mkdir -p "$directory"
# A small, well-formed-enough payload: 4 KiB of a silent MP3 frame pattern is not needed here.
head -c 4096 /dev/zero > "$target"
printf 'download:0/4096\ndownload:2048/4096\ndownload:4096/4096\n'
printf 'yt-dlp-stub: wrote %s\n' "$target" >&2
exit 0
