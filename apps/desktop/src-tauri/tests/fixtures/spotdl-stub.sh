#!/bin/sh
# Test fixture: a fake `spotdl` for the Spotify source's offline tests.
#
# It never touches the network. `--version` prints a plausible version; a `save` run writes the
# canned `.spotdl` JSON array to the path after `--save-file`. A URL containing `slow` sleeps so the
# runner's timeout can be exercised.
#
# When the working directory contains a `.spotdl-stub-record` marker, the argument vector of the run
# is written to `.spotdl-stub-args`, one argument per line, so a test can assert it.
#
# The app never invokes this script; only tests point the spotDL override at it.

set -eu

if [ -f "$PWD/.spotdl-stub-record" ]; then
    printf '%s\n' "$@" > "$PWD/.spotdl-stub-args"
fi

if [ "${1:-}" = "--version" ]; then
    printf '4.2.11\n'
    exit 0
fi

save_file=""
url=""
previous=""
for argument in "$@"; do
    if [ "$previous" = "--save-file" ]; then
        save_file="$argument"
    fi
    case "$argument" in
        https://open.spotify.com/*) url="$argument" ;;
    esac
    previous="$argument"
done

if [ -z "$save_file" ]; then
    printf 'spotdl-stub: a save run needs --save-file\n' >&2
    exit 2
fi

case "$url" in
    *slow*)
        sleep 5
        exit 0
        ;;
esac

cat > "$save_file" <<'JSON'
[
    {
        "name": "Example Session One",
        "artists": ["Demo Artist"],
        "artist": "Demo Artist",
        "album_name": "Example Album",
        "duration": 214,
        "song_id": "0000000000000000000001",
        "url": "https://open.spotify.com/track/0000000000000000000001",
        "list_name": "Example Spotify Playlist",
        "download_url": "https://music.youtube.com/watch?v=demoTrack01"
    },
    {
        "name": "Example Session Three (Live)",
        "artists": ["Demo Artist", "Guest Artist"],
        "artist": "Demo Artist",
        "album_name": "Example Live Album",
        "duration": 232,
        "song_id": "0000000000000000000002",
        "url": "https://open.spotify.com/track/0000000000000000000002",
        "list_name": "Example Spotify Playlist",
        "download_url": "https://www.youtube.com/watch?v=demoTrack03&list=RDdemo"
    },
    {
        "name": "Example Session Nine",
        "artists": ["Demo Artist"],
        "artist": "Demo Artist",
        "album_name": null,
        "duration": 201,
        "song_id": "0000000000000000000003",
        "url": "https://open.spotify.com/track/0000000000000000000003",
        "list_name": "Example Spotify Playlist",
        "download_url": "https://soundcloud.com/demo/example"
    },
    {
        "name": "A Duplicate That Collapses",
        "artists": ["Demo Artist"],
        "artist": "Demo Artist",
        "album_name": null,
        "duration": 10,
        "song_id": "0000000000000000000001",
        "url": "https://open.spotify.com/track/0000000000000000000001",
        "list_name": "Example Spotify Playlist",
        "download_url": null
    },
    {
        "name": "No Usable Id",
        "artists": ["Demo Artist"],
        "artist": "Demo Artist",
        "album_name": null,
        "duration": 10,
        "song_id": "not-a-spotify-id",
        "url": "https://open.spotify.com/track/not-a-spotify-id",
        "list_name": "Example Spotify Playlist",
        "download_url": null
    }
]
JSON
exit 0
