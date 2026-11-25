# The desktop YouTube source

Music → **YouTube** takes one public playlist link, reads it with the user's own
Homebrew-installed `yt-dlp`, downloads the checked items as MP3 128 kbps with `ffmpeg`, keeps them
in an app-local library, and sends a chosen track to the watch through the existing transfer queue.
The YouTube tab only reads and downloads; the library and its send/delete actions are on the
**Transfers** tab. It is desktop-only: the CLI has no YouTube command and no new crate is added for
it.

**Status:** implemented for the desktop UI. Lanes Y1 and Y2 provide tool discovery, URL validation,
playlist reads, downloads, the app-local library and on-watch matching; lane Y3 adds the YouTube
tab and, since the tab redesign, the library, delete and send actions on Transfers. The backend is
tested offline; demo mode stays fully offline. Live behaviour on a real watch is covered by the
project's normal one-attempt rules, not by this document.

This source changes the earlier "YouTube is a placeholder" decision recorded in
[`desktop-music-sources.md`](desktop-music-sources.md). The reason is the tool: the app does not
call an official API or bundle an extractor. It runs a program the user installed, with their
consent, and stops there. The terms-of-service notice below is part of the feature, not a
formality.

## Scope

In scope:

- one **public** playlist link from `youtube.com`, `www.youtube.com`, `m.youtube.com`, `youtu.be` or
  `music.youtube.com`;
- reading its items and downloading the selected ones as **MP3 128 kbps**;
- an app-local library under the app data directory, with delete and "send to watch";
- the existing single-file watch upload, confirmation dialog and app-wide queue.

Out of scope, deliberately:

- private, unlisted-by-login, Liked, Watch Later or members-only playlists — they need cookies, and
  this build never reads or stores a YouTube session;
- channels, single videos, Shorts and "Mix" radio links; the URL validator refuses them;
- a bundled or auto-installed `yt-dlp`/`ffmpeg`, a background updater, or a Homebrew call;
- downloading on the watch or over Bluetooth; the watch only sees a finished file;
- cover art as a watch asset, playlists on the watch, subtitle or video files;
- CLI parity, scheduled downloads, or a download that survives quitting the app.

## User flow

1. **Open the tab.** Music lists On watch, Files, Pocket Casts, YouTube, Spotify and Transfers.
   YouTube is an available tab; its note says it covers YouTube Music links too.
2. **One-time notice.** The first time the panel opens it shows the notice in
   [ToS notice text](#tos-notice-text) and an accept button. The backend refuses every playlist
   read and download until the flag is stored, so the UI gate is not the only check. The flag lives
   in `~/.config/huawei-fit/providers/youtube.json` (mode 0600, directory 0700) as
   `{"consent":true}`. No account or cookie is written.
3. **Tools.** The panel asks `youtube_tool_status`. When both tools are ready they collapse into one
   line (`yt-dlp 2026.11.23 and ffmpeg 8.0.1 ready`) with a disclosure for the paths; a missing tool
   is a first-class state with the full card, not an error banner:
   - *yt-dlp was not found. Install it with `brew install yt-dlp`, then check again.*
   - *ffmpeg was not found. Install it with `brew install ffmpeg`, then check again.*
   "Check again" re-reads the status; nothing is fetched to fix it.
4. **Paste a playlist link.** The user pastes a URL and presses Load. `youtube_resolve_playlist`
   validates it, then reads it with `yt-dlp`. A refusal says *Paste a public YouTube or YouTube
   Music playlist link.* and starts no process.
5. **Pick items.** The panel lists each item with title, channel, duration, estimated size and an
   `inLibrary` marker. Unavailable entries are counted and not offered. Each row is checked against
   the watch's `25/04` limits (MP3 format, free space, track slots) through the existing
   `checkTrackFit`; a row that cannot fit says why and cannot be selected. One confirmation button
   starts the download; one separate confirmation later sends a track to the watch.
6. **Download.** `youtube_download` runs one video at a time and emits
   `youtube-download-progress`. The panel shows the running item, its stage and a Cancel button.
   A failed item is reported on its own row; a failed batch is not retried. A finished item becomes
   a library row immediately, on the Transfers tab.
7. **Library (Transfers).** *On this Mac* lists local tracks with artist, size, playlist title and
   the on-watch marker. Each row has *Send to watch* and *Delete from this Mac*. Deletion never
   touches the watch. The empty state points back at the YouTube tab.
8. **Send (Transfers).** *Send to watch* opens `UploadDialog` for the checked tracks, exactly like
   Files. The queue runs them on its own Bluetooth connection; progress uses the existing
   `MusicUploadProgress` event. The library row records the watch file name on success and
   `On watch` becomes true.
9. **On watch tab.** The uploaded track is the watch's ordinary music row. The app does not re-read
   the watch after the upload; the On watch tab keeps its "changed after the last read" marker and
   the next Sync now is authoritative. While anything runs or waits, the other Music tabs show the
   compact `Sending 1 of 2 · 40%` status that links to Transfers; Transfers itself shows the queue
   progress instead, without a second copy of the line.

The Spotify tab is a separate available source: it resolves a public Spotify link with the user's
own spotDL and downloads the matched YouTube audio through this same runner
([`desktop-spotify-source.md`](desktop-spotify-source.md)).

## Tool discovery

`providers/youtube/tools.rs` (lane Y1) discovers two executables. No network, no shell.

| Step | Rule |
|---|---|
| 1 | `/opt/homebrew/bin/<name>` — Apple Silicon Homebrew |
| 2 | `/usr/local/bin/<name>` — Intel Homebrew |
| 3 | each directory in `PATH`, in order |
| 4 | optional user-set path (later feature) is tried first and validated the same way |

A candidate is usable when it exists, is a regular file (a symlink is followed) and is executable.
Directories, broken symlinks and non-executables are skipped, not reported as found.

Versions: `yt-dlp --version` (one line) and `ffmpeg -version` (first line, before the build flags),
each with a 5 s timeout and an empty environment read of the version only. The version is display
data; a version that cannot be read sets `problem` but not `found: false`.

`ToolInfo.path` is the absolute path that was found. It is shown in the panel because the common
failure is "installed in a prefix this app did not check"; it is a local machine path and contains
no secret. The diagnostic trace never logs it.

The result is recomputed on every `youtube_tool_status` call (a cheap `stat`), so the panel's
"Check again" works without restarting the app. `youtube_resolve_playlist` and `youtube_download`
re-detect before starting and refuse with the same install hint, so a stale UI cannot start a
missing tool.

`ffmpeg` is passed to `yt-dlp` with `--ffmpeg-location <directory>`, using the directory of the
binary that was found. The app never relies on `yt-dlp` finding `ffmpeg` by itself.

## URL validation

`providers/youtube/url.rs` (lane Y1). The pasted URL is the only untrusted input, and it never
becomes a process argument.

- scheme must be `https`;
- host must be exactly one of `youtube.com`, `www.youtube.com`, `m.youtube.com`,
  `music.youtube.com`, `youtu.be` (case-insensitive, no trailing dot, no userinfo);
- the link must carry a `list=` query parameter; a bare video, channel, Shorts or `/playlist`
  without `list=` is refused;
- the playlist id must match `[A-Za-z0-9_-]{10,64}`;
- `RD…` (Mix/radio), `WL` (Watch Later) and `LL` (Liked) ids are refused: they are not public,
  cookie-free playlists;
- `music.youtube.com` sets `source = "youtubeMusic"`; every other allowed host sets
  `source = "youtube"`;
- a video id is a single `[A-Za-z0-9_-]{1,64}` token, validated again before it becomes a file name
  or an argument.

The runner rebuilds the URL from the validated id (`https://www.youtube.com/playlist?list=<id>` or
`https://www.youtube.com/watch?v=<id>`); the pasted string is not forwarded.

## Safe invocation

Every run is `tokio::process::Command` with an argument vector — never `sh -c` and never a string
with the URL interpolated. The fixed rules:

| Rule | Why |
|---|---|
| cwd = `<app data>/youtube-cache`, created 0700 | a child cannot write into the library or the config; relative output paths are predictable |
| `--ignore-config` | the user's `~/.config/yt-dlp/config` cannot add `--exec`, cookies, a proxy or a different output path |
| `--no-exec`, `--no-plugin-dirs` | no post-processing hook and no third-party extractor loaded into this run |
| `--no-playlist` on video runs | a video id that is also in a playlist downloads only that video |
| output template uses only `%(id)s` | the file name is the validated video id plus `.%(ext)s`; never a title from YouTube |
| temp output under `youtube-cache/<videoId>/` | the library sees only finished, renamed files |
| no `--cookies`, no `--username`, no netrc | no account material is read or stored |

Timeouts and cancellation:

- playlist read: 60 s wall clock;
- per video: 30 min wall clock and 120 s with no output line;
- the child is started in its own process group; a timeout or a cancel kills the group
  (`killpg`/`Child::kill` on the leader), then waits for it, so `ffmpeg` cannot outlive `yt-dlp`;
- `youtube_cancel_download` sets an atomic flag the runner checks between output lines and before
  starting the next video. It does not kill a watch upload; there is none in progress;
- a completed or cancelled run deletes its `youtube-cache/<videoId>/` directory;
- no automatic retry and no fallback format. A failure is one item's failure, with a short message.

stderr is read only to produce that message: the last 8 KiB are kept, then any URL, file path and
title-looking fragment is dropped, and only a one-line sentence survives. The trace gets the exit
status, the duration and the downloaded byte count — never the raw line.

## Playlist resolve

`yt-dlp --ignore-config --no-exec --no-plugin-dirs --flat-playlist -J <canonical playlist url>`,
one shot, 60 s. Fields read (and nothing else):

| Source field | Used as | When absent |
|---|---|---|
| `id` | `playlistId` | the command fails: not a playlist |
| `title` | `title` | `YouTube playlist` |
| `uploader` or `channel` | `uploader` | `null` |
| `_type` / `entries` | the item list | the command fails: a video, not a playlist |
| `entries[].id` | `videoId` | the entry is skipped |
| `entries[].title` | `title` | `Untitled video` |
| `entries[].uploader` / `channel` | `artist` | the playlist uploader or `Unknown artist` |
| `entries[].duration` | `durationSeconds` | `null`, so the estimate is unknown |
| `entries[].availability` / `is_unavailable` / `_type == "url"` | `available`, `unavailableCount` | available |

Rules:

- duplicate video ids collapse to the first occurrence;
- entries without an id are skipped and counted in `unavailableCount` only when the listing marked
  them unavailable;
- the list is capped at 500 entries; a longer playlist loads the first 500 and says so in the panel;
- `estimatedBytes = 16 000 × durationSeconds` (128 kbps) when a duration exists, otherwise `null`
  and the row cannot claim to fit the watch until the real file exists;
- `inLibrary` is computed from the manifest before the response is returned;
- the parsed document is never written to disk, a log or the trace.

## Download

For each requested video id, in request order:

1. **Metadata.** `yt-dlp --ignore-config --no-exec --no-plugin-dirs --no-playlist -J
   https://www.youtube.com/watch?v=<id>` (30 s), reading `title`, `uploader`/`channel` and
   `duration`. A video the process refuses is one failed item.
2. **Audio + conversion.**

   ```text
   <yt-dlp> --ignore-config --no-exec --no-plugin-dirs --no-playlist
            -f bestaudio -x --audio-format mp3 --audio-quality 128K
            --embed-metadata --newline --no-part
            --progress-template "download:%(progress.downloaded_bytes)s/%(progress.total_bytes_estimate)s"
            --ffmpeg-location <directory of the found ffmpeg>
            --paths <app data>/youtube-cache/<videoId>
            --output <app data>/youtube-cache/<videoId>/%(id)s.%(ext)s
            https://www.youtube.com/watch?v=<videoId>
   ```

   `%(id)s` is the only template field: YouTube's title never becomes a path. `--embed-metadata`
   writes title/channel tags from the same metadata, which is what the watch stores as title and
   artist. `-x` calls `ffmpeg`; the explicit `--ffmpeg-location` is the discovered directory.

3. **Verify.** The process exits 0, `<cache>/<videoId>/<videoId>.mp3` exists, is non-empty and is
   at most 128 MiB. Anything else is a failed item.
4. **Install.** Hand the verified cache file to `manifest::add_track`, which creates
   `music-library/files/` (0700), renames the MP3 to `music-library/files/<videoId>.mp3` (0600),
   validates it again, records the real size and inserts or replaces the row. The cache directory
   is deleted on every return path.
5. **Report.** Emit `done` for the item and continue with the next id unless cancelled.

Progress mapping (`YoutubeDownloadProgress`):

| Stage | When | `fraction` | `bytes` |
|---|---|---|---|
| `downloading` | each progress line | `downloaded / estimate` when both are known, else `null` | downloaded bytes |
| `converting` | after the download line, until exit 0 | `null` | downloaded bytes |
| `done` | after the file is installed | `1.0` | file size |
| `failed` | on refusal, timeout, cancel or a bad file | `null` | whatever arrived |

The callback is invoked at most once per output line, and at least on every stage change. The batch
result repeats the outcome per id, so a panel that missed an event still learns the final state.

## Y1 implementation notes

What lane Y1 actually does, where the prose above leaves a choice. These are the places a later
lane or a reviewer should look first.

- **Test seams.** `HUAWEI_FIT_YT_DLP_OVERRIDE` and `HUAWEI_FIT_FFMPEG_OVERRIDE` name one
  executable each (test-only, empty means unset). A set override is exclusive: the Homebrew
  prefixes and `PATH` are not searched, so a test can also ask for the missing-tool state. The
  app's unit tests call `tools::detect_with` with explicit candidates instead of changing the
  process environment, which keeps them independent of what is installed on the machine. The
  committed fixture also records its argument vector into `<cwd>/.yt-dlp-stub-args` when the
  working directory holds a `.yt-dlp-stub-record` marker.
- **Version probes are cached.** The 5 s probe is a direct `std::process::Command` with a reader
  thread, so a found tool whose version cannot be read still reports `found: true` with a
  `problem`. The result is cached by path, version argument and modification time, so a Homebrew
  upgrade invalidates it and `youtube_tool_status` stays a cheap re-read. A date-based `yt-dlp`
  version older than roughly a year adds the "update it" hint; it never blocks a command.
- **Canonical URLs.** `url::playlist_url` always builds `https://www.youtube.com/playlist?list=…`
  and `url::video_url` `https://www.youtube.com/watch?v=…`. `youtu.be` and `music.youtube.com`
  links differ only in the `source` badge. The pasted string is dropped after validation.
- **Canonical id in the response.** A playlist `id` that `yt-dlp` reports is used only when it
  matches the public charset; otherwise the validated `list=` id from the link is kept. Unavailable
  entries stay in `items` with `available: false` and are counted in `unavailableCount`; an entry
  without an id is skipped and counted only when the listing marked it unavailable.
- **`inLibrary`.** `Youtube::resolve_playlist` marks rows after the read with
  `library::manifest::load`. A manifest that cannot be read leaves every row `false`; a missing
  marker must never fail a network read. The resolve → download → resolve path is tested through
  the stub and the real manifest.
- **Cancellation is a leader kill.** Child processes are spawned with `process_group(0)`, but the
  workspace has no `libc` and forbids unsafe code, so `killpg` is not available. A cancel or
  timeout sends `SIGKILL` to the `yt-dlp` leader and documents that a child `ffmpeg` may outlive it
  by the seconds it needs to notice. The spawn already carries the process group, so a future
  platform helper can kill the whole group without changing the runner. Pipe readers are bounded
  after a kill, so a grandchild holding the pipes cannot stall the command.
- **Failure prose.** `stderr` is reduced to a fixed sentence by matching a short list of known
  failure classes; the raw line, URL, path and title are discarded. Only counts, bytes, exit
  outcomes and durations reach the trace.
- **Install order.** The runner verifies `<cache>/<videoId>/<videoId>.mp3`, then hands it to
  `library::manifest::add_track`, which owns the move, the 0600 mode, the real size and the row.
  The `youtube-cache/<videoId>/` directory is removed by a guard on every return path. The runner
  does not install files or write the manifest itself.
- **Demo download.** Demo mode never starts a process: `demo::write_download` writes the shared
  one-second silence WAV into `youtube-cache/<videoId>.wav`, and the batch installs it through the
  same `add_track`, after seeding the fixture library once. Seeded rows and downloaded demo ids
  coexist; a downloaded id replaces its same-id row. The batch reports the same four progress
  stages.

## Library

```text
<app data>/music-library/
  manifest.json
  files/<videoId>.mp3
```

Directory 0700, files 0600. `manifest.json` is the index:

```json
{
  "version": 1,
  "tracks": [
    {
      "id": "demoTrack01",
      "title": "Example Session One",
      "artist": "Demo Channel",
      "durationSeconds": 214,
      "sizeBytes": 3424000,
      "format": "mp3",
      "source": "youtube",
      "playlistTitle": "Example Playlist",
      "downloadedAt": "2026-11-22T16:38:00+01:00",
      "onWatch": false,
      "watchFile": null
    }
  ]
}
```

- **Atomic writes.** Serialize to a unique sibling `manifest.json.<pid>-<n>.tmp` (0600), `sync_all`,
  `rename` over `manifest.json`, remove the temporary on failure. A reader never sees half a file;
  a failed write leaves the previous index in place.
- **Tolerant read.** A missing index is an empty library. A document that is not JSON, or names a
  version this build does not know, is renamed to a `manifest.json.corrupt-<millis>-<n>.json`
  sibling and the library starts empty; one warning records the reason, never a path. A read error
  from the filesystem (for example, a permission problem) is still an error, not an empty library.
- **Dedup by video id.** `youtube_download` replaces an existing row (and file) instead of adding a
  second one; the playlist's `inLibrary` uses the same id. Replacing a row whose format changed
  removes the old-format file, so one id keeps one file.
- **Ids only become paths.** An id must match `[A-Za-z0-9_-]{1,64}` before it touches the
  filesystem. The download path validates it again; `library_delete`, `prepare_upload` and
  `mark_uploaded` read ids from the webview and repeat the same check. An invalid delete id is
  ignored; an invalid upload id is refused. A title never becomes a path.
- **Install.** The runner hands a finished file to `manifest::add_track(paths, finished, track)`,
  which checks it is a regular, non-empty file of at most 128 MiB, renames it to
  `files/<videoId>.<format>` on the same volume, sets 0600 and reads the real size. `insert` records
  metadata only and is kept for callers that already installed the file.
- **Files without rows** are orphans and are ignored; **rows without files** are shown as broken
  and can be deleted. `library_tracks` never invents a size: it reads the row.
- **Order.** `downloadedAt` descending.
- **Delete.** `library_delete` removes the file first, then the row, then writes the manifest. An
  unknown or malformed id is ignored, and an already-missing file is tolerated. A file that cannot
  be removed fails the whole command and leaves the index unchanged.
- **Demo format.** A demo row uses `format: "wav"` and the shared one-second silence fixture; no MP3
  encoder is pretended to have run. The demo library lives in the demo workspace's own data
  directory and is seeded with that two-track fixture once, when `manifest.json` does not exist
  yet; deleting a demo row sticks, and a demo upload sends the WAV to the simulator.

### Library API (lane seams)

Lane Y1 installs a finished download with
`manifest::add_track(paths: &LibraryPaths, finished: &Path, track: LibraryTrack) -> Result<LibrarySummary, YoutubeError>`
(validate, move into `files/`, record the real size, replace a same-id row). The other entry points
are `manifest::{load, save, insert, delete, mark_uploaded, reconcile_on_watch}` and
`upload::{prepare, prepare_for_watch, mark_uploaded}`; `library::is_valid_id` is the shared id check.
`prepare` returns the `PreparedUpload` (row, absolute path, ASCII watch name, real size) that the
command hands to `music_upload_problem` with the cached `25/04` snapshot before it takes the lease.

### On-watch matching

The watch never hears the words "YouTube": it receives an ordinary `28/02` upload. The library's
`onWatch` is a convenience, matching:

1. the recorded `watchFile` against the cached music list's `file` (the Fit 4 stores its own UUID
   name, returned in `MusicUploadResult.watchFileName`), then
2. `title` **and** `artist` equality against the cached `MusicTrackInfo` rows.

A match sets `onWatch` and records the watch file name (exact title and artist are compared
after trimming, collapsing whitespace and case-folding). A row that no longer matches becomes
off-watch but keeps its recorded name, so a later exact match still works. `library_tracks`
reconciles against the cached snapshot only, persists a changed row and never opens a connection.
An unsynced music area leaves the rows as they were.

## Watch limits

The same four limits every source follows (`desktop-music-sources.md`, "Watch limits"):

- **Format.** The file is MP3, and the `25/04` bitmap must advertise `mp3`. Other audio formats are
  not offered by this source.
- **Free space.** `25/04` tag `02` is megabytes. A track larger than the reported free space is
  refused before the download (using the estimate) and again before the upload (using the real
  size).
- **Slots.** At `maxMusicCount` nothing more is queued.
- **Unread library.** With no successful music read there are no capabilities, so the panel asks
  for Sync now instead of guessing.
- **Rate.** The queue estimate uses `MUSIC_UPLOAD_BYTES_PER_SECOND = 70 × 1024`; a 3.4 MB track
  takes about 48 seconds to transfer to the watch, before connection setup. The download itself
  is local network work and does not use that estimate.
- **One at a time.** Downloads never touch Bluetooth. The upload claims the single watch-operation
  lease, so a sync and a YouTube upload cannot run together; the queue serialises a batch.

## Commands and types

All eight commands are registered in `specta_builder` and exported to
`apps/desktop/ui/src/bindings.ts` by `cargo run -p huawei-desktop --example export-bindings`.
The DTOs live in `providers/youtube/types.rs`.

| Command | Arguments | Returns | Notes |
|---|---|---|---|
| `youtube_tool_status` | — | `YoutubeToolStatus` | no request, no process |
| `youtube_accept_notice` | — | `YoutubeToolStatus` | stores the flag, keeps it forever |
| `youtube_resolve_playlist` | `url: string` | `YoutubePlaylist` | validates, requires notice + tools |
| `youtube_download` | `request: YoutubeDownloadRequest` | `YoutubeDownloadResult` | one batch at a time; emits progress |
| `youtube_cancel_download` | — | `null` | sets the cancel flag; no-op when idle |
| `library_tracks` | — | `LibrarySummary` | reconciles `onWatch` against the cache |
| `library_delete` | `ids: string[]` | `LibrarySummary` | local files only |
| `upload_library_track` | `id: string, confirmed: boolean` | `MusicUploadResult` | the Files upload semantics |

`YoutubeDownloadRequest` is `{ videoIds: string[], playlist: { playlistId, title, source } | null }`.
The playlist context is display metadata; the URL is not part of it.

`YoutubeDownloadProgress` (event name `youtube-download-progress`):

```ts
{ videoId: string, stage: "downloading" | "converting" | "done" | "failed",
  fraction: number | null, bytes: number | null, message: string | null }
```

The upload event is the existing `MusicUploadProgress`; there is no second upload event.

New `CommandError` variants: `YoutubeToolMissing(String)`, `YoutubeInvalidUrl`,
`YoutubeNoticeRequired`, `Youtube(String)`. They reach the webview as their message string.

## TOS notice text

Shown once, before any request; the accept button is the only place the flag is set back to true.

> **YouTube needs network access.**
>
> This app runs your own `yt-dlp` (and `ffmpeg`): it sends the playlist and video requests to
> YouTube and to the servers YouTube names, which can see this Mac's IP address and what is
> requested. Downloading audio may be against YouTube's Terms of Service. You are responsible for
> downloading only content you have the right to keep and use. Nothing is requested until you
> accept this notice.
>
> Private, Liked and members-only playlists need a YouTube sign-in. This app does not read cookies
> or sign in, so those playlists are not supported.
>
> Only the accepted flag is stored, in a mode-0600 file. No account, cookie or playlist URL is
> stored. You can keep using Files without this.

The panel repeats the short version beside the URL field: *Downloads use your own yt-dlp and may be
against YouTube's terms. Only download what you have the right to.*

## Privacy

- The manifest stores title, artist, playlist title, duration, size and times on this Mac, because
  the library shows them. They are sent nowhere except to the watch as its ordinary music metadata.
- Neither the playlist URL nor the video URL is stored, logged or traced. The trace gets counts,
  byte totals, durations and exit statuses only.
- `HUAWEI_FIT_TRACE=1` lines for this source look like
  `music youtube playlist read: 3 items, 1 unavailable, 412 ms` and
  `music youtube download: 2 ok, 1 failed, 5120000 bytes, 93000 ms` — no id, title or path.
- The notice file contains only `{"consent":true}`. There is no cookie jar, no OAuth token and no
  account switch.
- Temporary files live under `youtube-cache/` and are deleted on success, failure, timeout and
  cancel.
- Error messages shown to the user never include the URL. A process failure is reduced to a stage
  and a safe sentence; the diagnostic detail stays in the child's discarded stderr.

## Demo mode

Demo mode (`HUAWEI_DESKTOP_DEMO=1`, or `?mock=...` in the browser) never starts `yt-dlp`:

- `providers/youtube/demo.rs` answers with both tools "found", the notice accepted, a three-item
  playlist (`demoTrack01`–`demoTrack03`) and a two-track library of the shared one-second silence
  WAV (`format: "wav"`).
- A demo download writes that WAV into the download cache and installs it through the same
  `add_track` as a live download, so a simulator upload has real bytes to send. The fixture rows
  and downloaded demo ids coexist; a downloaded id replaces its same-id fixture row.
- The browser mock mirrors the fixtures and adds screenshot states: `?youtube=notice`,
  `?youtube=missing-yt-dlp`, `?youtube=missing-ffmpeg`, `?youtube=playlist`, `?youtube=downloading`
  and `?youtube=send`. The first five select the YouTube tab; `send` selects Transfers because the
  library and its confirmation dialog live there. `?mock=empty` empties the library and
  `?mock=error` fails the reads. `?mock=normal&queue=active` seeds one running and one waiting mock
  transfer for the Transfers screenshots (the running job never finishes); it is inert in a Tauri
  build. Progress is simulated with short timers.
- For lane Y1's tests, `apps/desktop/src-tauri/tests/fixtures/yt-dlp-stub.sh` answers `-J` with a
  canned playlist and writes a tiny file for a download run, so the runner's argument parsing,
  progress and cancel paths are tested without a network or the real tool. The script is a test
  fixture; it is never shipped or invoked by the app.

## Lane ownership

| Lane | Files | Work |
|---|---|---|
| **Y0** (done) | `providers/youtube/{mod.rs,types.rs}`, `providers/youtube/library/mod.rs`, commands in `src-tauri/src/lib.rs`, `error.rs` variants, `providers/store.rs` notice file, `data/{types,source,tauri,mock}.ts`, `screens/music/{sources.tsx,YoutubeSource.tsx}`, `lib/keys.ts`, this doc, bindings, the bindings test | contract, stubs, mock |
| **Y1** (done) | `providers/youtube/tools.rs`, `url.rs`, `runner.rs`, `demo.rs`; in `mod.rs`: `status`, `accept_notice`, `resolve_playlist`, `download`, `require_notice`/`require_tools`; `tests/fixtures/yt-dlp-stub.sh` | discovery, versions, URL rules, playlist JSON, download, progress, cancel |
| **Y2** (done) | `providers/youtube/library/{mod,manifest,upload}.rs`; in `mod.rs`: `library`, `delete`, `prepare_upload`, `mark_uploaded` | manifest and atomic write, files, dedup, delete, on-watch matching, upload preparation |
| **Y3** (done) | `screens/music/YoutubeSource.tsx` and its test; `screens/music/Transfers.tsx` for the library, delete dialog and send-to-watch job | notice, tools, URL, playlist rows, selection, download progress + cancel; library rows, delete and send now on Transfers |
| **Spotify** | `providers/spotify/**`, the four commands, `screens/music/SpotifySource.tsx`, `screens/music/spotify/**`, library `source` variant | spotDL metadata resolve, duration warning, Spotify metadata into the shared YouTube runner |

Shared, coordinator-owned: `lib.rs` command bodies, `types.rs`, the DTOs and every command
signature. A lane that needs a field or a signature change asks instead of editing them.

Merge order: Y0 is the base. Y1 and Y2 can run in parallel (different files, different methods of
`mod.rs`). Y3 runs against the mock and does not need either backend lane to finish.

## Tests

| Gate | Covers |
|---|---|
| `src-tauri/tests/youtube_bindings.rs` | every command, call, event and DTO is in the generated bindings |
| `providers/youtube/mod.rs` unit tests | error messages, one-download slot, cancel flag, demo fixtures, library paths |
| `data/mock.youtube.test.ts` | tool status, three-item playlist with `inLibrary`, two-track library, per-item failure, delete |
| `screens/music/sources.test.ts` | the one YouTube entry, availability, Spotify still coming later, fallback |
| `screens/Music.test.tsx` | the six-tab bar and its icons, the YouTube screenshot tab mapping, the disabled Spotify tab |
| Y1 tests | host/URL refusals, version parsing, stub-script playlist parse, unavailable entries, progress mapping, timeout, stdout cap, cancel, argument vectors, demo download, resolve → download → resolve `inLibrary` |
| `providers/youtube/library/{manifest,upload}.rs` unit tests | round-trip and dedup, atomic write leaves the old index, no temporary after a failed rename, corrupt/unknown-version backup, 0700/0600 modes, id validation and traversal refusal, oversized/empty/unsupported install refusal, delete with a missing file and an unknown id, recorded-name then normalized title/artist matching, unsynced snapshot unchanged, prepare refusals (format, free space, missing file) |
| `tests/youtube_library.rs` | the pipeline: install a synthetic track, the cached watch check, the operation lease, upload through the simulator, recorded watch file name, and on-watch after a simulated music read (and off-watch after the track disappears) |
| `screens/music/YoutubeSource.test.tsx` | notice gate, collapsed ready-tools line with paths, missing-tool cards, URL rules, playlist rows + fit reasons, download progress, no library on the tab |
| `screens/music/Transfers.test.tsx` | library on Transfers, send job building and the send/delete actions, the on-watch hint, the delete confirmation copy |

No test starts `yt-dlp` for real, contacts YouTube or the watch, or reads a user's library.

## Limits and risks

- `yt-dlp` is unofficial and changes often. A YouTube change can break extraction until the user
  updates the tool; the app reports the tool's own failure and never patches around it.
- Age-restricted, members-only, region-locked and DRM-protected content fails for that item. There
  is no cookie or sign-in path.
- The MP3 is a lossy re-encode at 128 kbps: fine for the watch, not an archive copy.
- A long playlist is read up to 500 entries. A very large download batch can fill the Mac's disk;
  the panel shows the estimated total and the library shows its real total.
- No retry, no resume and no background download: cancelling or quitting stops the batch, and the
  next attempt starts from zero for that item.
- Optional custom tool paths are a later addition; the discovery contract leaves the slot.
