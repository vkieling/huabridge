# The desktop Spotify source

Music → **Spotify** takes one public `open.spotify.com` playlist, album or track link, reads it with
the user's own `spotDL`, and resolves every song to a YouTube match. The audio is **never**
downloaded by spotDL: the existing YouTube runner downloads the matched YouTube video id with
`yt-dlp`, stores it in the same app-local library, and the ordinary Transfers upload sends it to the
watch. It is desktop-only: the CLI has no Spotify command and no new crate is added for it.

**Status:** implemented for the desktop UI and tested offline. After the isolated runner landed, one
bounded metadata-only smoke test was made with the installed spotDL **4.6.0** (pipx in
`~/.local/bin`) against a known public sample track: the app discovered it, the private environment
and exact argument vector were accepted, and `spotdl save --preload` returned **1 song with 1
YouTube Music match**, a duration and an album. No audio was downloaded and no title, URL or id was
printed. The committed tests still use a stub `spotdl` and a stub `yt-dlp`; the CLI contract below
was read from spotDL's source (commit on `master`, consulted 2026-11-24 and 2026-11-25). The live
public-playlist smoke checklist, including the lawful-sample and watch-stage evidence, is in
[`music-verification.md`](music-verification.md).

This source changes the earlier "Spotify is a placeholder" decision recorded in
[`desktop-music-sources.md`](desktop-music-sources.md). The reason is the same as for YouTube: the
app does not call Spotify's playback API or bundle a downloader. It runs a program the user
installed, only to resolve metadata, and the audio path is the existing YouTube path with its own
notice. It does not bypass DRM or read a Spotify account.

## Scope

In scope:

- one **public** Spotify playlist, album or single track link;
- spotDL metadata only (`spotdl save --preload`), with a fixed flag set and no audio output;
- the matched YouTube video downloaded as **MP3 128 kbps** by the existing `yt-dlp`/`ffmpeg` runner;
- the shared app-local library under the app data directory, with delete and "send to watch" on
  **Transfers**;
- the existing single-file watch upload, confirmation dialog and app-wide queue.

Out of scope, deliberately:

- a Spotify account, sign-in, OAuth token, cookie or Web API call from this app;
- Spotify playback control, the user's Saved Songs / collection, private playlists, podcasts or
  DRM-protected audio;
- `spotify.link` short links, because resolving one needs a network round trip this app does not
  make without a pasted, inspectable link;
- a bundled or auto-installed spotDL, `yt-dlp` or `ffmpeg`, a background updater, or a Homebrew call;
- downloading on the watch or over Bluetooth; the watch only sees a finished MP3;
- cover art as a watch asset, subtitles, video files, CLI parity, scheduled jobs or a download that
  survives quitting the app.

## User flow

1. **Open the tab.** Music lists On watch, Files, Pocket Casts, YouTube, Spotify and Transfers.
   Spotify is an available tab with its own brand icon.
2. **One-time notice.** The first time the panel opens it shows the notice in
   [ToS notice text](#tos-notice-text) and an accept button. The backend refuses every resolve and
   download until the flag is stored. The flag lives in
   `~/.config/huabridge/providers/spotify.json` (mode 0600, directory 0700) as
   `{"consent":true}`. No account, token or link is written.
3. **Tools.** The panel asks `spotify_tool_status`. When all three tools work they collapse into one
   line (`spotDL 4.2.11, yt-dlp 2026.11.23 and ffmpeg 8.0.1 ready`) with a disclosure for the paths.
   A missing tool is a first-class state with the full card, not an error banner:
   - *spotDL was not found. Install it with `brew install pipx`, then `pipx install spotdl`, then
     check again.* `pipx ensurepath` makes the command available in a terminal; the app finds the
     usual `~/.local/bin/spotdl` itself.
   - *yt-dlp was not found. Install it with `brew install yt-dlp`, then check again.*
   - *ffmpeg was not found. Install it with `brew install ffmpeg`, then check again.*
   "Check again" re-reads discovery; nothing is installed for the user.
4. **Paste a link.** The user pastes a URL and presses Load. `spotify_resolve` validates it, then
   runs spotDL (and the `yt-dlp` metadata probes). While it reads, a Cancel button sits beside the
   progress; it calls `spotify_cancel_resolve` and the panel returns to idle with a quiet *Cancelled*
   note. A refusal says *Paste a public Spotify playlist, album or track link.* and starts no
   process. Short links and user-library links have their own sentence (see
   [Link validation](#link-validation)).
5. **Pick songs.** Each row shows Spotify's title, artists, duration and album beside the matched
   YouTube title and duration. A duration mismatch or no match gets a warning badge. Rows with a
   warning are **not checked by default**; a no-match row cannot be checked at all. "Select all
   matched" checks every matched row that fits the watch, including mismatch rows after that
   deliberate click. Rows already on this Mac are marked and cannot be checked. The selected total
   is shown at 128 kbps (`16,000 × durationSeconds`).
6. **Download.** `spotify_download` runs one matched video at a time through the existing YouTube
   runner and emits the existing `youtube-download-progress` event, keyed by the matched video id.
   The panel shows the running row, its stage and a Cancel button. A failed row is reported on its
   own row; a failed batch is not retried. A finished row becomes a library row on Transfers.
7. **Library (Transfers).** *On this Mac* lists local tracks from both YouTube and Spotify. A
   Spotify row keeps Spotify's title and artist (`Spotify → YouTube` badge), its real MP3 size and
   the playlist title. *Send to watch* and *Delete from this Mac* are the same actions as for a
   YouTube row.
8. **Send (Transfers).** *Send to watch* opens `UploadDialog` and enqueues through the same queue,
   progress event and watch-operation lease as Files and YouTube. The watch receives an ordinary
   `28/02` upload; it never hears the word Spotify.
9. **On watch tab.** The uploaded track is the watch's ordinary music row. The next **Sync now** is
   the authoritative read; the app does not re-read the watch after the upload.

## What was relied on (spotDL research)

At review time spotDL was not installed; after the isolation work it was installed with pipx and one
bounded metadata-only smoke test was made with version 4.6.0 (see **Status**). The contract was read
from the spotDL source on `master` on 2026-11-24/25:

| File | What it establishes |
|---|---|
| `spotdl/console/save.py` | `save` parses the query, then writes a JSON array; `download_url` is only filled when `preload` is set; it searches lyrics unless lyric providers are empty |
| `spotdl/utils/arguments.py` | `save` operation and required `--save-file`; `--preload`, `--audio`, `--lyrics` (empty list allowed), `--config` is an opt-in flag, `--no-cache`, `--headless`, `--ffmpeg`, `--yt-dlp-args` |
| `spotdl/utils/config.py` | defaults: `audio_providers: ["youtube-music"]`, `lyrics_providers: ["genius","azlyrics","musixmatch"]`, `load_config: true`; a config file is auto-loaded when it exists and sets `load_config` |
| `spotdl/types/song.py` | save-file fields: `name`, `artists`, `artist`, `album_name`, `duration`, `song_id`, `url`, `download_url`, `list_name` |
| `spotdl/download/downloader.py` | `save` never calls the download path; it only searches (`preload`) and reads lyrics |
| `spotdl/providers/audio/base.py` | `yt_dlp_args` is parsed with `shlex` into the search client; no audio download in `save` |
| `spotdl/providers/audio/ytmusic.py` | the default provider returns `https://music.youtube.com/watch?v=<id>` (or `www.youtube.com` for a video result) |

Assumptions and uncertainty:

- **spotDL 4.x.** `save`, `--preload` and `--save-file` are the 4.x contract. A 3.x spotDL would
  fail the invocation and the panel reports *spotDL could not read that Spotify link.*; the install
  hint asks for a current version.
- **`--lyrics` with no value.** `nargs="*"` accepts an empty list, which disables the three
  third-party lyric requests `save` otherwise makes. If a spotDL release rejects the empty value,
  the command fails cleanly instead of downloading anything.
- **`--yt-dlp-args ""`.** An empty string overrides a config-provided argument string and parses to
  no options. `save` searches only; it never downloads.
- **Config isolation is by HOME, not by a flag.** `--config` is not passed, but `load_config`
  defaults to true and spotDL has no ignore-config flag. A private `HOME`/XDG tree is therefore the
  isolation mechanism: spotDL's own generated default config lives there and the user's
  `~/.spotdl/config.json` is never opened. Nothing in the app reads, prints or copies that file.
  The `--cache-path` flag and the private `HOME` also keep token state out of `~/.spotdl`.
- **Built-in Spotify API client.** spotDL ships its own client id/secret for reading public
  metadata. If Spotify rejects it, the panel says *Spotify did not accept spotDL's API credentials.
  Update spotDL and try again.*; this app has no account or token to offer.
- **One bounded live check.** spotDL 4.6.0 accepted the exact vector above for one public sample
  track and returned one metadata row with one YouTube match. That is a one-attempt smoke result,
  not a guarantee for every playlist, region or future spotDL version; no audio or watch path was
  exercised.

## Link validation

`providers/spotify/url.rs`. The pasted URL is the only untrusted input, and it never becomes a
process argument.

- scheme must be `https`; no user information and no port;
- host must be exactly `open.spotify.com` (case-insensitive);
- an optional `/intl-xx` locale segment is dropped;
- the next segment must be `playlist`, `album` or `track` and be followed by exactly one id;
- the id must match `[A-Za-z0-9]{22}`;
- query parameters such as `?si=` and the fragment are ignored;
- `spotify.link` short links are refused with their own sentence (resolving one needs a request);
- `/collection`, `/user/...`, `/saved` and `/liked` links are refused with their own sentence (they
  need a Spotify account);
- every other Spotify page (`/artist`, `/show`, `/episode`, `/search`, …) is the generic refusal.

The runner rebuilds `https://open.spotify.com/<kind>/<id>` from the validated id; the pasted string
is not forwarded.

## Safe invocation

Every run is `tokio::process::Command` with an argument vector — never `sh -c` and never a string
with the URL interpolated. The exact `spotdl save` vector:

```text
<spotdl> save <canonical spotify url>
         --save-file <app data>/spotify-cache/spotify-<pid>-<n>.spotdl
         --preload
         --audio youtube-music
         --lyrics
         --threads 4
         --max-retries 1
         --headless
         --no-cache
         --cache-path <private spotdl-env>/cache/spotipy-cache
         --log-level INFO
         --yt-dlp-args ""
         --ffmpeg <path of the discovered ffmpeg>
```

| Rule | Why |
|---|---|
| `save`, never `download` | spotDL reads metadata and resolves a match; it writes no audio |
| `--preload` | fills each song's `download_url` with the YouTube match; without it the field is `null` |
| `--audio youtube-music` | forces a provider whose match this app can download, even if a config names another |
| `--lyrics` with no value | disables spotDL's third-party lyric lookups during `save` |
| fixed cwd = `<app data>/spotify-cache`, created 0700 | a child cannot write into the library or the config |
| save file pre-created 0600 | a list of titles and matches is never world-readable, even briefly |
| `--no-cache`, `--headless`, `--cache-path <private>` | no interactive OAuth browser and no token cache outside the private tree |
| `--log-level INFO` | the lowest level that reports spotDL's progress markers; the parser keeps their integers and drops every song name and URL (see below) |
| no `--config` **and** a private `HOME` | spotDL auto-loads `~/.spotdl/config.json` when it exists and has no ignore-config flag, so the private `HOME` is what actually keeps the user's file out of the run |
| `--yt-dlp-args ""` | even the app-generated private config cannot contribute a yt-dlp post-processing argument string |
| `PYTHONPATH`, `PYTHONHOME`, `PYTHONSTARTUP`, `SPOTIPY_*`, `SPOTDL_*`, `DYLD_INSERT_LIBRARIES`, `LD_PRELOAD` removed | the Python child cannot be redirected to another module tree, loader or user credential/cache variable |
| no `--cookie-file`, `--proxy`, `--user-auth`, `--auth-token` | no account material is read, stored or forwarded |
| only `download_url` hosts `youtube.com`, `www.youtube.com`, `m.youtube.com`, `music.youtube.com`, `youtu.be` are matches | a SoundCloud/Bandcamp/Piped match becomes "no match" and is never downloaded |

### Per-invocation isolation

spotDL 4.x resolves its config, generated config, temp directory and token cache through
`pathlib.Path.home()` (`spotdl/utils/config.py`), and `console_entry_point` calls
`generate_initial_config()` before the argument parser — including for `spotdl --version`. Omitting
`--config` is therefore **not** an isolation guarantee. Every spotDL subprocess, the version probe
included, gets a fresh tree under the Spotify cache or the system temp directory:

```text
spotdl-env-<pid>-<n>/
  home/    HOME
  config/  XDG_CONFIG_HOME
  cache/   XDG_CACHE_HOME (and the explicit --cache-path)
  data/    XDG_DATA_HOME
  tmp/     TMPDIR, TMP, TEMP
```

The tree is 0700, unique per invocation, and removed by a drop guard on success, failure, timeout
and panic. `HOME` makes spotDL's generated config land inside it; because the generated config is
spotDL's own default, a user's `~/.spotdl/config.json` is never read. `--cache-path` points at the
private tree as a second lock on the token cache. `PATH` is preserved so the shebang interpreter and
spotDL's own checks still work; the executable is an absolute path from discovery and `--ffmpeg` is
absolute. `PYTHONUSERBASE` is preserved (or pinned to the original `~/.local`) so a `pip install
--user` spotDL keeps its site-packages; that is code, not config or token state.

This was confirmed from upstream: `spotdl/utils/config.py` (`get_spotdl_path`, `get_config_file`,
`get_cache_path`, `create_settings`), `spotdl/utils/console.py` (`generate_initial_config`),
`spotdl/console/entry_point.py` (the probe runs before argument parsing) and
`spotdl/utils/spotify.py` (`get_cache_path`, `CacheFileHandler`). The stub tests record the child's
actual `HOME`, `XDG_*`, `TMPDIR` and removed variables and assert the private tree is deleted; the
version probe is tested the same way.

Timeouts and process control:

- `spotdl save`: 10 min wall clock, 2 MiB stdout cap, 8 KiB stderr tail;
- the save file is read with an 8 MiB cap and deleted on success, failure, timeout and panic;
- the child is started in its own process group; a timeout or a cancel kills the whole group with
  the system `kill` (an argument vector, never a shell) and waits for the leader. The workspace has
  no `libc` and forbids unsafe code, so `killpg` is not called directly;
- a resolve can be cancelled with `spotify_cancel_resolve`. The panel shows a Cancel button beside
  the progress; the command sets the resolve's flag and kills spotDL's process group (its own
  `yt-dlp` searches included). The resolve returns the distinct `SpotifyCancelled` error, and its
  save file and private environment are removed on that path too. Only one resolve runs at a time;
  a second link is refused until the first finishes or is cancelled.

stderr is reduced to a fixed sentence by matching a short list of known failure classes. The raw
line, URL, title and path are discarded. The trace gets counts and an elapsed time only.

The matched audio download is the **existing YouTube runner**
(`providers/youtube/runner.rs`, `download_track_with_metadata`): the same `--ignore-config
--no-exec --no-plugin-dirs --no-playlist -f bestaudio -x --audio-format mp3 --audio-quality 128K
--embed-metadata` vector, the same 30 min/120 s timeouts, the same 128 MiB cap and the same library
install. The only difference is the title, artist and duration stored: they come from Spotify. The
runner validates the video id again with `youtube::url::validate_video_id`.

## Resolve

1. Validate the link.
2. Require the stored notice and all three tools.
3. Run `spotdl save` with the vector above.
4. Read the JSON array. Only these fields are used:

   | spotDL field | Used as | When absent |
   |---|---|---|
   | `song_id` | `spotifyId` | the row is skipped (the id must be 22 ASCII letters/digits) |
   | `name` | Spotify `title` | `Untitled track` |
   | `artists[]` | `artists` | the `artist` field, then `Unknown artist` |
   | `duration` | Spotify `durationSeconds` | `null`, so the row cannot be checked for fit |
   | `album_name` | `album` | `null` |
   | `list_name` | the collection `title` | `null` |
   | `download_url` | the YouTube match | `null` = no match |
   | `cover_url` | `imageUrl` | `null`; only `https` on `i.scdn.co`, `*.scdn.co` or `*.spotifycdn.com` |

5. Duplicate `song_id`s collapse to the first row; the list is capped at 500 songs.
6. For every distinct matched video id, run `yt-dlp --ignore-config --no-exec --no-plugin-dirs
   --no-playlist -J https://www.youtube.com/watch?v=<id>` (30 s each, four at a time, a 3 minute
   budget for the whole probe phase). The result supplies the YouTube title and duration. A probe
   that fails leaves the match with its video id but `title: null` and `durationSeconds: null`; the
   row is still downloadable and the download reports its own failure.
7. `durationMismatch` is true when both durations exist and the difference is **more than 10
   seconds or more than 10 %** of the Spotify duration.
8. `inLibrary` is computed from the manifest by matched video id. A missing or unreadable manifest
   marks nothing rather than failing the resolve.

## Download

`spotify_download` takes `{ items: [{ spotifyId, videoId, title, artist, durationSeconds }],
collection: { kind, spotifyId, title } | null }`.

- The request must be non-empty; every `spotifyId` must be 22 ASCII letters/digits, every `videoId`
  must pass the YouTube id rule, and no two rows may name the same video id.
- The command holds the same process-wide download slot as `youtube_download`; the existing
  `youtube_cancel_download` cancels either batch.
- The live path needs the notice and `yt-dlp` + `ffmpeg`. spotDL is not invoked here: a spotDL
  removed between resolve and download does not block the audio step, and the UI's tool gate is not
  the only check.
- For each row, in order: check cancellation, call the YouTube runner with the Spotify metadata,
  record the library row, emit `done`. A failed row does not stop the batch; a cancel reports every
  remaining row as cancelled.
- The library id is the YouTube video id, so a Spotify download replacing the same YouTube video
  replaces that row (one id, one file). The row's `source` becomes `spotify`.
- The progress event is the existing `youtube-download-progress`, so the panel can reuse the
  YouTube progress component. The batch result repeats the outcome per Spotify id, so a panel that
  missed an event still learns the final state.

## Library

The Spotify source shares `<app data>/music-library/` with YouTube (schema in
[`desktop-youtube-source.md`](desktop-youtube-source.md#library)):

- `source: "spotify"` marks a row whose audio came from a matched YouTube video and whose metadata
  came from Spotify;
- dedup is by YouTube video id;
- `title` and `artist` are Spotify's (artists joined with `, `), not YouTube's title/channel;
- `playlistTitle` is the Spotify list name;
- delete, on-watch matching and the send path are the existing library code and are unchanged.

## Commands and types

All five commands are registered in `specta_builder` and exported to
`apps/desktop/ui/src/bindings.ts` by `cargo run -p huabridge-desktop --example export-bindings`.
The DTOs live in `providers/spotify/types.rs`.

| Command | Arguments | Returns | Notes |
|---|---|---|---|
| `spotify_tool_status` | — | `SpotifyToolStatus` | no request, no process |
| `spotify_accept_notice` | — | `SpotifyToolStatus` | stores the flag, keeps it forever |
| `spotify_resolve` | `url: string` | `SpotifyResolveResult` | validates, requires notice + tools; emits `spotify-resolve-progress`; one at a time |
| `spotify_cancel_resolve` | — | `()` | kills the running spotDL group; a finished resolve is a no-op |
| `spotify_download` | `request: SpotifyDownloadRequest` | `SpotifyDownloadResult` | one batch across both sources; emits `youtube-download-progress` |

There is no `spotify_cancel_download`: the shared runner's cancel is `youtube_cancel_download`, and
the UI calls that.

### Read progress

`spotify-resolve-progress` carries `{ stage, completed, total }` only:

| `stage` | When spotDL's log says | Panel |
|---|---|---|
| `starting` | the child just started | spinner, *Reading the playlist from Spotify…* |
| `readingList` | `Processing query: …` (utils/search.py) | same sentence, indeterminate bar |
| `matching` | `Found N songs in …` sets `total`; `Found url for …` and `Could not find a match for …` (console/save.py) count one song each | *Matching songs on YouTube Music: 23 of 80* with a determinate bar |
| `done` | `Saved N song(s) to …` (console/save.py), or the process exits after any earlier phase | *Checking the YouTube matches…*, indeterminate while `yt-dlp -J` probes run |

spotDL 4.6.0 prints those markers at INFO; DEBUG adds `Found N songs in M lists` (also accepted) and
thread prefixes but no extra count, and ERROR would hide the markers entirely. The reader splits
stdout and stderr into lines, parses only the four integer-bearing shapes, and never logs, traces or
copies a line into an error. The 2 MiB stdout cap and 8 KiB stderr tail are unchanged; failure
classification still reads only the tail. When a marker changes shape in a future spotDL, `completed`
and `total` stay `null` and the panel shows the indeterminate message rather than a frozen screen.

```ts
SpotifyResolveResult = {
  kind: "playlist" | "album" | "track",
  spotifyId: string,
  title: string | null,
  items: SpotifyTrack[],
  unmatchedCount: number,
}

SpotifyTrack = {
  spotifyId: string, title: string, artists: string[], durationSeconds: number | null,
  album: string | null,
  match: { videoId: string, title: string | null, durationSeconds: number | null } | null,
  durationMismatch: boolean, inLibrary: boolean, imageUrl: string | null,
}

SpotifyDownloadRequest = {
  items: { spotifyId, videoId, title, artist, durationSeconds }[],
  collection: { kind, spotifyId, title } | null,
}

SpotifyDownloadResult = {
  items: { spotifyId, videoId, ok, track: LibraryTrack | null, error: string | null }[],
  cancelled: boolean,
}
```

New `CommandError` variants: `SpotifyToolMissing(String)`, `SpotifyInvalidUrl`,
`SpotifyNoticeRequired`, `Spotify(String)`. They reach the webview as their message string.

## TOS notice text

Shown once, before any request; the accept button is the only place the flag is set back to true.

> **Spotify needs network access.**
>
> This app runs your own spotDL to read the Spotify list and find each song on YouTube. The audio
> comes from YouTube, not Spotify, and both requests can see this Mac's IP address. Matches can be
> wrong: check the YouTube title and duration before you download. Downloading audio may break
> YouTube's Terms of Service. You are responsible for downloading only content you have the right
> to keep and use. Nothing is requested until you accept this notice.
>
> No Spotify account is used. spotDL runs in a private throw-away home with its own default
> configuration, and this app only supports public links. If spotDL asks for a sign-in, the panel
> reports it as an error; there is no account to add.
>
> Only the accepted flag is stored, in a mode-0600 file. No Spotify account, token or link is
> stored. Files stay in the library on this Mac until you send them to the watch from Transfers.
> You can keep using Files without this.

The panel repeats the short version beside the link field: *spotDL reads the Spotify list and finds
each song on YouTube; the audio comes from YouTube, not Spotify, and matches can be wrong. Download
only what you have the right to keep.*

## Privacy

- The manifest stores title, artist, playlist title, duration, size and times on this Mac, because
  the library shows them. They are sent nowhere except to the watch as its ordinary music metadata.
- Neither the Spotify link nor the matched YouTube URL is stored, logged or traced. The trace gets
  counts, matched counts, byte totals, durations and exit statuses only.
- `HUABRIDGE_TRACE=1` lines for this source look like
  `music spotify resolve: 3 songs, 2 matched, 820 ms` and
  `music spotify download: 2 ok, 1 failed, 5120000 bytes, 93000 ms` — no id, title or path.
- The notice file contains only `{"consent":true}`. There is no Spotify token, cookie jar or
  account switch, and no OAuth browser.
- The `.spotdl` save file is mode 0600 in a 0700 directory and deleted on every return path.
- Error messages shown to the user never include the link. A process failure is reduced to a stage
  and a safe sentence; the diagnostic detail stays in the child's discarded stderr.

## Demo mode

Demo mode (`HUABRIDGE_DESKTOP_DEMO=1`, or `?mock=...` in the browser) never starts spotDL or yt-dlp:

- `providers/spotify/demo.rs` answers with all three tools "found", the notice accepted, and a
  three-row list: one clean match, one duration mismatch (232 s vs 245 s), and one row with no
  match. The first row becomes `inLibrary` after a demo download.
- A demo download writes the shared one-second silence WAV into the Spotify cache and installs it
  through the same `add_track` as a live download, with Spotify metadata and `source: "spotify"`.
  The row says `wav` rather than pretending an MP3 encoder ran. A simulator upload has real bytes.
- The browser mock mirrors the fixtures and adds screenshot states: `?spotify=notice`,
  `?spotify=missing`, `?spotify=resolved`, `?spotify=reading`, `?spotify=downloading` and
  `?spotify=library`. `reading` selects the Spotify tab and holds *Matching songs on YouTube Music:
  23 of 80* for the read-progress screenshot; the other tab states load the list, with `downloading`
  holding the first row mid-download, and `library` seeds one Spotify-sourced row and selects
  Transfers. Progress is simulated with short timers.
- For tests, `apps/desktop/src-tauri/tests/fixtures/spotdl-stub.sh` writes a canned `.spotdl` array
  (including a duplicate row, a non-YouTube match and an invalid id), prints spotDL's INFO progress
  lines and records its argument vector. It is a test fixture; it is never shipped or invoked by the
  app.

## Lane ownership

| Lane | Files | Work |
|---|---|---|
| **B** | `providers/spotify/{mod,types,url,tools,spotdl,demo}.rs`; commands in `src-tauri/src/lib.rs`; `error.rs` variants; `providers/store.rs` Spotify notice file; library `source` variant; `data/{types,source,tauri,mock,keys}.ts`; `screens/music/{SpotifySource.tsx,spotify/**}`, `sources.tsx`, `tab-state.ts`; this doc; bindings | contract, resolver, download hand-off, UI, tests |

Shared, coordinator-owned: `lib.rs` command bodies, `types.rs` and every command signature. The
YouTube runner gained only two additive entry points (`probe_video`,
`download_track_with_metadata`) and a `TrackMetadata` type; `download_track` is unchanged.
`YoutubeSourceKind` gained the `Spotify` library-origin variant.

## Tests

| Gate | Covers |
|---|---|
| `src-tauri/tests/spotify_bindings.rs` | the four commands, calls and DTOs are in the generated bindings |
| `providers/spotify/url.rs` tests | every accepted kind, locale, query/fragment, scheme/host/port/userinfo refusals, id charset, short and library refusals, canonical URL |
| `providers/spotify/tools.rs` tests | missing hint, stub discovery and version, non-executable/directory/broken-symlink skip, first directory wins, and the version probe's actual private `HOME`/`XDG_*`/`TMPDIR` with removed variables |
| `providers/spotify/spotdl.rs` tests | exact argv (no download/output/config flags, explicit private cache path), stub save-file parse, duplicate and invalid rows, non-YouTube match rejection, timeout, save-file cleanup, and the child's actual private `HOME`/`XDG_*`/cache with the tree removed afterwards |
| `providers/spotify/mod.rs` tests | error messages, duration rule, demo fixtures and library marking, duplicate video ids, repeated-download dedup, stub resolve (match/mismatch/no match), stub download with Spotify metadata and the runner's `-J`-free argument vector, cancel |
| `data/mock.spotify.test.ts` | tool status, three-row list, refusal, Spotify metadata into the library |
| `screens/music/SpotifySource.test.tsx` | notice gate, three-tool line, missing spotDL with the pipx hint, link rules, default selection, request shape, binary size labels, mismatch unchecked, no-match disabled and the shared-library Spotify badge |
| `screens/music/sources.test.ts` | Spotify is available and described as a spotDL-resolved YouTube download |
| `screens/Music.test.tsx` | the Spotify tab is selectable and renders its link field |

No test starts spotDL or yt-dlp for real, contacts Spotify or YouTube, or reads a user's library.

## Limits and risks

- spotDL is unofficial and changes. A spotDL update can change its save-file fields or flags; the
  app reports the tool's own failure and never patches around it.
- The match is a search result. It can be the wrong version, a live take or a cover. The panel
  shows YouTube's title and duration next to Spotify's so the user can notice; a duration warning
  is a hint, not proof.
- Spotify region restrictions, removed tracks and API changes fail the resolve or one row. There is
  no account, cookie or retry path.
- spotDL may still read `~/.spotdl/config.json` (no ignore-config flag exists); the app overrides
  the settings that decide what runs and documents the remaining `proxy`/config surface.
- The MP3 is a lossy re-encode at 128 kbps: fine for the watch, not an archive copy.
- A long list is capped at 500 rows. A 500-row resolve makes one YouTube metadata probe per distinct
  match, four at a time with a 3 minute budget; unresolved probes leave the row downloadable but
  without a duration warning.
- No retry, no resume and no background download. Cancelling or quitting stops the batch; the next
  attempt starts from zero for that row.
- The save file and the notice are local files; there is no Spotify session to expire and no token
  to rotate.
