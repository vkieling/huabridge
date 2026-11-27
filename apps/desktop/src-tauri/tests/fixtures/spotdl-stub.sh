#!/bin/sh
# Test fixture: a fake `spotdl` for the Spotify source's offline tests.
#
# It never touches the network. `--version` prints a plausible version; a `save` run writes the
# canned `.spotdl` JSON array to the path after `--save-file` and prints the INFO progress lines
# spotDL 4.6.0 emits, so the runner's phase/count parser can be exercised. A URL containing `slow`
# sleeps so the runner's timeout can be exercised.
#
# When the working directory contains a `.spotdl-stub-record` marker, the argument vector of the run
# is written to `.spotdl-stub-args`, one argument per line, so a test can assert it.
#
# The app never invokes this script; only tests point the spotDL override at it.

set -eu

if [ -f "$PWD/.spotdl-stub-record" ]; then
    printf '%s\n' "$@" > "$PWD/.spotdl-stub-args"
    # Simulate spotDL's generate_initial_config(), which runs even for --version.
    mkdir -p "$HOME/.spotdl"
    printf '{"load_config":true}\n' > "$HOME/.spotdl/config.json"
    {
        printf 'HOME=%s\n' "${HOME:-<unset>}"
        printf 'XDG_CONFIG_HOME=%s\n' "${XDG_CONFIG_HOME:-<unset>}"
        printf 'XDG_CACHE_HOME=%s\n' "${XDG_CACHE_HOME:-<unset>}"
        printf 'XDG_DATA_HOME=%s\n' "${XDG_DATA_HOME:-<unset>}"
        printf 'TMPDIR=%s\n' "${TMPDIR:-<unset>}"
        printf 'PYTHONPATH=%s\n' "${PYTHONPATH:-<unset>}"
        printf 'PYTHONHOME=%s\n' "${PYTHONHOME:-<unset>}"
        printf 'SPOTIPY_CLIENT_ID=%s\n' "${SPOTIPY_CLIENT_ID:-<unset>}"
        printf 'SPOTIPY_CACHE_PATH=%s\n' "${SPOTIPY_CACHE_PATH:-<unset>}"
        if [ -f "$HOME/.spotdl/config.json" ]; then
            printf 'PRIVATE_CONFIG=yes\n'
        else
            printf 'PRIVATE_CONFIG=no\n'
        fi
    } > "$PWD/.spotdl-stub-env"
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
    *cancelgrp*)
        # A long read with its own child, so a test can prove cancellation kills the whole process
        # group, not only this shell.
        sleep 30 &
        printf '%s\n' "$!" > "$PWD/.spotdl-stub-child.pid"
        printf 'Processing query: %s\n' "$url"
        sleep 30
        exit 0
        ;;
    *slow*)
        sleep 5
        exit 0
        ;;
esac

# The progress lines spotDL 4.6.0 writes at --log-level INFO, in its real shapes. The names are
# fixtures; the app parses only the integers and the phase, never the text.
printf 'Processing query: %s\n' "$url"
printf 'Found 3 songs in Example Spotify Playlist (Playlist)\n'
printf 'Found url for Demo Artist - Example Session One: https://music.youtube.com/watch?v=demoTrack01\n'
printf 'Could not find a match for Demo Artist - Example Session 2 of 3\n'
printf 'Found url for Demo Artist - Example Session Three: https://www.youtube.com/watch?v=demoTrack03\n'
printf 'Saved 3 songs to %s\n' "$save_file"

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
        "download_url": "https://music.youtube.com/watch?v=demoTrack01",
        "cover_url": "https://i.scdn.co/image/example0000000000000000000000000000000001"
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
        "download_url": "https://www.youtube.com/watch?v=demoTrack03&list=RDdemo",
        "cover_url": "https://mosaic.scdn.co/640/example0000000000000000000000000000000002"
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
        "download_url": "https://soundcloud.com/demo/example",
        "cover_url": "https://images.example.com/cover.jpg"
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
