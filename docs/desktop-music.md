# Desktop music: sources, queue and verification

How the Music screen is split, how a provider connector plugs into the one upload path, which watch
limits every source respects, and how the opt-in live checks are run. The wire protocol and the
one-file upload are in [`data/music-upload.md`](data/music-upload.md); the read side is in
[`data/other.md`](data/other.md), "Music — `25`". Link drops and the other desktop behaviour notes
are in [`desktop.md`](desktop.md).

## Screen structure

`apps/desktop/ui/src/screens/Music.tsx` is the route entry. It keeps the header and the read-state
logic, and renders a header (title, `Music stored on your watch`, a summary of track count, playlists,
free space and advertised formats, and the read timestamp), the stale/unsupported/failed-read/partial
notices, and seven tabs: **On watch**, **Files**, **Pocket Casts**, **YouTube & Music**, **Spotify**,
**Apple Music** and **Transfers**.

The tab is URL state: `?tab=files`, `?tab=pocket-casts`, `?tab=youtube`, `?tab=spotify`,
`?tab=apple-music`, `?tab=transfers`; the default On watch tab has no parameter (`?tab=watch` and
`?tab=library` are aliases). An unknown value falls back to On watch. The removed Add music tab still
works through `?tab=add&source=X`, which opens tab X (`files` when missing or unknown) and rewrites the
URL with `replace: true`; `screens/music/tab-state.ts` holds the mapping.

The tabs are a real tablist (`role="tablist"`, `role="tab"`, `role="tabpanel"`) with a roving tabindex
and Arrow/Home/End movement. Every panel stays in the DOM (so `aria-controls` targets exist); a
panel's content mounts on first visit and stays mounted but hidden, so a chosen file or resolved
playlist survives a tab switch without starting another tab's queries. Each tab icon is decorative
(`aria-hidden`); `screens/music/MusicTabIcon.tsx` holds the geometry and
`components/TABLER_ICONS_LICENSE.md` the licences.

When an upload is running or waiting in the current scope, a compact line under the tabs says
`Sending 1 of 2 · 40%`, `Downloading the episode` or `2 uploads waiting`, links to Transfers, and is
an `aria-live="polite"` status. It is hidden on Transfers, which shows the queue itself.

`?mock=normal|empty|error|loading|slow` works on every tab; no tab has a separate data path.
`?mock=normal` remembers a delete in its in-memory library, so On watch can be exercised without a
watch. Per-source screenshot states are listed with each source below. The seeded
`?mock=normal&queue=active` job never finishes and the parameter is inert in a Tauri build.

### Dropping a link

`MusicLinkDrop` wraps the Music route only. A drop reads exactly one URI from `text/uri-list`
(comments ignored) or one whitespace-free `text/plain` value; it never parses HTML, never imports
files, and refuses more than one link. The existing provider validators route the URL to YouTube &
Music, Spotify or Apple Music, switch to that tab with `replace: true`, clear that field's stale
validation, retain any loaded result, and prefill and focus the field. No read or download starts
until the user chooses **Load**. A drop is consumed once; if that panel is busy the drop is refused.
A drop on a portaled dialog is refused. A window-level guard in the shell prevents WKWebView's
default navigation; text dropped into an editable field stays native. See
[`desktop.md`](desktop.md#link-drag-and-drop) for the native setting and smoke test.

### The automatic On watch read

Each visit to **On watch** arms exactly one automatic music read through the shell's ordinary
music-only sync as a background run (`openSync(["music"], { background: true })`): the same
one-operation guard, progress events, history and final refresh as **Sync now**, but no progress
dialog. The top bar's pill and Cancel control carry the run while the saved list stays visible with a
*Refreshing from watch…* line; the header also has a manual **Refresh** with the normal dialog.

The visit read happens when either condition holds:

- the newest successful-read evidence is **strictly older than 15 minutes** — the newer of the
  snapshot's `readAt` and the music area's `lastOkAt`; missing or unparseable timestamps are ignored
  and no evidence counts as stale. Exactly 15 minutes is fresh;
- an upload or delete marker exists that a later successful music read has not reflected yet
  (`lib/music-refresh.ts`).

It never starts when no live watch is selected and paired, the simulator/demo source is off, music is
known unsupported, any sync/upload/delete/startup check owns the watch, or the snapshot has not
loaded. A busy watch defers the visit's one attempt until the operation finishes. Leaving the tab
ends the visit; a different watch or data source resets it. A failure keeps the saved list and the
stale warning and does not retry; only another visit or the manual control asks again.
`screens/music/auto-read.ts` holds the rule and hook. The mock-only `?music=stale` switch moves its
fixed clock twenty minutes forward (combine with `?mock=slow`).

### Spotify resolve progress

A Spotify read is not silent. While `spotdl save --preload` runs, the Rust side scans stdout and
stderr line by line and emits `spotify-resolve-progress` with a phase (`starting`, `readingList`,
`matching`, `done`) and two integers: songs finished and songs in the list. The parser reads spotDL's
INFO markers (`Processing query:`, `Found N songs in …`, `Found url for …`,
`Could not find a match for …`, `Saved N song(s) to …`) and drops the rest of each line, so no song
name, artist, URL, Spotify id or path leaves the process reader. The panel shows a spinner,
*Reading the playlist from Spotify…*, then *Matching songs on YouTube Music: 23 of 80* with a
progress bar, elapsed time and the hint *Long playlists can take a few minutes.* Missing counts keep
the bar indeterminate rather than frozen. A resolve has no cancel control: spotDL runs to completion
or the 10-minute timeout.

### Modules

| Path | Role |
|---|---|
| `screens/Music.tsx` | Route entry: queries, read state, header, notices, tabs, upload wrappers, status line |
| `screens/music/MusicLinkDrop.tsx`, `link-drop.ts` | Drop surface and pure DataTransfer parser, once-per-drop consumer |
| `lib/drop-navigation.ts` | Shell-level `dragover`/`drop` default guard; leaves editable text native |
| `screens/music/auto-read.ts` | The 15-minute/upload-marker rule and the one-read-per-visit hook |
| `screens/music/MusicLibrary.tsx`, `MusicDeleteDialog.tsx` | On watch lists, states, selection and the delete flow |
| `screens/music/FilesSource.tsx` | The Files tab (pick, metadata, checks, estimate, confirmation) |
| `screens/music/PocketCastsSource.tsx` | Consent, sign-in, Up Next / New releases / Podcasts, multi-select, batch |
| `screens/music/{YoutubeSource,SpotifySource,AppleMusicSource}.tsx` | The three provider tabs |
| `screens/music/{spotify,appleMusic,youtube}/**` | Pure URL/selection logic, row components and status lines |
| `screens/music/Transfers.tsx`, `TransferQueue.tsx` | Transfers tab and the shared queue panel |
| `screens/music/{UploadStatus,UploadDialog}.tsx` | Compact status line and the one confirmation dialog |
| `screens/music/sources.tsx`, `screens/music/tab-state.ts`, `Tabs.tsx` | Source registry, URL mapping and the tablist |
| `screens/music/library-upload.ts` | YouTube's confirmed library upload wrapper |
| `lib/{music-queue,music-manage,music-sources,transfer-queue}.ts` | Queue singleton, delete busy flag, provider types, sequential queue |

## On watch management

The On watch tab can delete stored tracks and playlists. It is a write like an upload and obeys the
same one-connection rule and confirmation contract.

- **Selection.** Every track and playlist row has a checkbox, and each table has a select-all with a
  visible mixed state. Selection is disabled unless the snapshot came from a successful, complete
  music read: a partial or failed list must never be the basis of a delete. A row without a watch id
  cannot be selected.
- **Ids.** A track's `index` from `25/05` tag `04` is its music id; a playlist's `id` from `25/06`
  tag `03` is the playlist id. The DTO carries both.
- **One confirmation.** `MusicDeleteDialog` lists checked tracks by title/file and playlists by name,
  says the delete cannot be undone, and notes that deleting a playlist keeps its songs on the watch
  (the reference client's operation `1` removes only the playlist). The destructive button reads
  `Delete N items` and is the only place `confirmed: true` is set. Cancelling sends nothing.
- **Progress and result.** The bar says `Deleting N items…` while it runs. Success names the
  acknowledged counts; failure shows the watch's message and leaves the list unchanged, with
  `StalePairingNotice` when the saved pairing was rejected.
- **No second connection.** The command opens one session with `Intent::MusicManage`, sends one
  operation `4` per selected song and one operation `1` per playlist (10 s per reply), and closes.
  It never re-reads the library. The screen removes the acknowledged rows and keeps the "changed
  after the last read" marker, including the acknowledged ids, so a refetch of the unchanged cache
  cannot bring them back; the next `Sync now` is authoritative. A partial batch reports what was
  deleted and stops at the first refusal; nothing is retried.
- **One operation.** The Rust command claims the same watch-operation slot (`Manage`) as a sync or
  upload, so either refuses the delete and the delete refuses both. The webview exposes the in-flight
  delete as `manageBusy`; `Sync now` and every source tab's upload controls wait while it is set.

Live behaviour is **NOT YET VERIFIED** on the Fit 4: availability follows `25/04` like the reference client's
music-management screen, and the request echo, success code and on-watch result are unobserved
([`data/other.md`](data/other.md), "Music operations").

## Source registry and provider seam

A source is one `MusicSource` in `MUSIC_SOURCES` (`screens/music/sources.tsx`):

```ts
type MusicSourceStatus = "available" | "coming-later";
interface MusicSource { id: "files" | "pocket-casts" | "spotify" | "apple-music" | "youtube";
  label: string; status: MusicSourceStatus; badge?: string; note: string }
```

Files, Pocket Casts, YouTube & Music, Spotify and Apple Music are available top-level tabs; one
YouTube entry covers `youtube.com`, `youtu.be` and `music.youtube.com` playlist, mix and video links.
Tabs change the URL with `replace: true`, so Back does not walk through every tab click.

`lib/music-sources.ts` defines the connector shapes and performs no I/O: `ProviderAccount`,
`ProviderItem` (`id`, `title`, `artist`, optional `durationSeconds`, `sizeBytes`, `format`,
`publishedAt`), `checkTrackFit(item, library)` and `estimateTransferSeconds(bytes, bytesPerSecond?)`.
A connector should:

1. ask the Rust provider module for account state and the item list (sign-in and network work stay
   out of the webview);
2. render a checkbox list with title, show, duration, size and `checkTrackFit` reasons;
3. download the selected audio through the same Rust module to a temporary file;
4. open `UploadDialog` with the whole checked batch — one confirmation per batch;
5. build one `TransferJob` per item and call `enqueue(jobs)`.

A job's `run` must call the `uploadMusic` prop it was given, never `dataSource.uploadMusic`
directly; the wrapper keeps `withWatchWrite` and the upload marker working. The queue runs the jobs
one at a time, so a batch is a series of ordinary one-file uploads, not a new protocol. Job IDs must
be unique per queued item because the queue ignores duplicates (Pocket Casts adds a per-batch counter
to `pocket-casts-<episode>-<n>`).

`upload_music` takes the file's bytes through the Tauri IPC call, fine for a hand-picked file. Pocket
Casts adds `upload_provider_episode`: it claims the watch-operation lease **before** the download,
downloads the publisher enclosure to a temporary file under the app data directory, checks the real
size against the watch, reads the file and calls the same `perform_music_upload` body. Both paths
emit the same `MusicUploadProgress` events and return the same `MusicUploadResult`.

## Pocket Casts

Pocket Casts has no official public API. This build uses the community-documented web-player
endpoints and accepts their two field spellings. The module is `apps/desktop/src-tauri/src/providers/`
(`mod.rs`, `pocketcasts.rs`, `download.rs`, `store.rs`, `demo.rs`).

### Endpoints

| Request | Response used here | Field-name sources |
|---|---|---|
| `POST https://api.pocketcasts.com/user/login` `{email, password, scope: "webplayer"}` | `token` | `madisonrickert/pocketcasts-api`, `essoen/PocketCasts-mcp` |
| `POST /user/podcast/list` `{v: 1}` | `podcasts[]`: `uuid`, `title`, `author` | `essoen/PocketCasts-mcp`, `music-assistant/server` |
| `POST /user/new_releases` | `episodes[]`: `uuid`, `title`, `url`, `podcastUuid`/`podcast_uuid`, `podcastTitle`/`podcast_title`, `duration`, `fileType`/`file_type`, `fileSize`/`file_size`, `published`/`published_at` | `madisonrickert/pocketcasts-api`, `music-assistant/server` |
| `POST /up_next/list` | `episodes` as an array **or** a uuid-keyed object; each entry's `podcast` is a show UUID string, alongside `uuid`, `title`, `url`, `published` | `music-assistant/server`, `Automattic/pocket-casts-android` |
| `GET https://podcast-api.pocketcasts.com/podcast/full/<uuid>` (no token) | `podcast.title` and `podcast.episodes[]` in snake_case | `music-assistant/server` |

Authenticated requests send `Authorization: Bearer <token>` and `Content-Type: application/json`.
The publisher enclosure is `url`, a normal HTTP(S) file from any host; redirects are followed
with reqwest's default policy. Parsing is
tolerant: camelCase and snake_case keys are both accepted, an Up Next object is normalised to a list,
missing size/duration/date becomes `None`, and an episode without a `uuid` is skipped rather than
failing the listing. A show UUID is accepted only as a canonical UUID, so a title, slug or URL in that
slot cannot become artwork or an archive id; a row without one keeps `imageUrl: null`. A podcast id is
filtered to `[A-Za-z0-9-]` before it enters the cache path. The format comes from
`fileType`/`file_type` (`audio/mpeg` → `mp3`, `audio/mp4`/`x-m4a` → `m4a`, `audio/aac`, `audio/wav`,
`audio/flac`, `audio/ogg`, `audio/opus`, `audio/amr`); a `video/*` type is refused. The UI shows
`providerFileName`; Rust's `episode_file_name` is authoritative for `28/02` (non-ASCII letters folded,
other characters become spaces, stem capped at 120).

### Commands

| Command | What it does |
|---|---|
| `provider_status(provider)` | State and note (`available`, `demo`, `consentAccepted`, `signedIn`, `displayName`); never a token |
| `provider_accept_notice(provider)` | Stores the one-time network consent |
| `pocketcasts_sign_in(email, password)` | Signs in and stores only the token; refuses before consent and in demo mode |
| `provider_sign_out(provider)` | Clears the token, keeps the consent |
| `provider_subscriptions(provider)` | Subscribed podcasts (`artist` = author) |
| `provider_podcast_episodes(provider, podcastId)` | One show's episodes |
| `provider_new_releases(provider)` / `provider_up_next(provider)` | The two mixed episode lists |
| `provider_playlists(provider)` | Manual and smart playlists (`id`, `title`, `kind`, `episodeCount`, `ignoredRules`) |
| `provider_playlist_episodes(provider, playlistId)` | One playlist's episodes |
| `provider_archive_episodes(provider, items, archive)` | Archives or restores episodes; never touches the watch |
| `upload_provider_episode(request)` | Downloads one enclosure, validates it, runs the ordinary watch upload |

`ProviderItem` is
`{id, title, artist, url, durationSeconds, sizeBytes, format, publishedAt, imageUrl, podcastId}`.
`url` is public feed data, used only for the download and never shown or logged. `imageUrl` is a
validated public cover URL or `null`.

### Playlists and archive

- `POST /user/playlist/list` is tried as JSON first (`FilterListResponse`). When a manual playlist has
  no `episodeUuids`, the client repeats the path with `Content-Type: application/octet-stream` and a
  hand-written protobuf `UserPlaylistListRequest{1:string v, 2:string m}`; the response's
  `PlaylistSyncResponse`/`SyncPlaylistEpisode` fields are decoded with a small varint reader and no
  new dependency. Deleted playlists are skipped; the version and model values need live confirmation.
- A manual playlist uses the entry's own title and URL and fills missing metadata from the public
  feed, in `episodeOrder`.
- A smart playlist's podcasts are `allPodcasts ? subscriptions : podcastUuids`. Each is read once
  per refresh: `POST /user/podcast/episodes {uuid}` for `playingStatus` (1 unplayed, 2 in progress,
  3 played), `isDeleted` (archived) and `starred`, plus the public feed for metadata and `file_type`;
  at most four requests are in flight. Rules are the status set, `starred`, `audioVideo` (0 all,
  1 audio, 2 video), `filterHours` (0 any), `filterDuration` (`longerThan`/`shorterThan` minutes) and
  archived exclusion unless `showArchived`. Downloaded/notDownloaded/downloading are phone-local and
  ignored (`ignoredRules` makes the panel say so). Sorting is `sortType` 0 newest, 1 oldest,
  2 shortest, 3 longest.
- Archiving uses `POST /sync/update_episodes_archive` `{episodes:[{uuid, podcast}], archive}`. The
  panel asks first, then offers **Undo** (`archive:false`). Archiving needs `podcastId` on every row.
- The podcast cache route answers `302` to a gzip response even without `Accept-Encoding`; the
  workspace `reqwest` must keep the `gzip` feature enabled.

A read-only developer probe reads the saved token and prints only counts:

```sh
HUABRIDGE_TRACE=1 cargo run -p huabridge --example pocketcasts-probe
```

It needs `~/.config/huabridge/providers/pocketcasts.json` (`HUABRIDGE_PROVIDERS_DIR` overrides the
directory), never signs in, changes nothing and opens no watch connection.

### Tab lifecycle, consent and storage

The panel stays mounted after its first visit, so a checked episode, the open show and scroll position
survive a tab switch. Only the visible list (Up Next, New releases, Podcasts or the open show) has an
enabled query; a hidden tab starts no list request, polls nothing and makes no focus-triggered
request. A first visit with a saved login reads the current list; a later visit reuses it for 30 s
(`POCKET_CASTS_LIST_STALE_MS`), after which becoming active refreshes only the current list. Refresh
bypasses the window and keeps one manual refresh in flight. A failed refresh keeps the rows and
selection with a Retry action; an expired session hides rows and disables Add until sign-in. Selection
is pruned only on a successful list update. An open confirmation is cleared when the batch changes or
the tab hides, so a stale or unreviewed batch is never sent.

- Before the first request a one-time notice names `api.pocketcasts.com`,
  `podcast-api.pocketcasts.com` and the publisher servers, and says the e-mail/password go to Pocket
  Casts and a download tells the publisher this Mac's address. The Rust commands refuse every
  network operation until consent is stored, so the UI gate is not the only check.
- The consent and token live in `~/.config/huabridge/providers/pocketcasts.json` (0600 in 0700,
  atomic): `{"token":"…","consent":true}`. The e-mail, password and account name are never stored;
  the password uses uncontrolled inputs and is cleared before the request is awaited. The token is
  never returned to the webview, put in a URL or traced.
- A 401/403 clears the token (keeping consent) and returns `Sign in to Pocket Casts again.`.
  Trace output names only the endpoint path, status and top-level JSON key names.
- Google/Apple sign-in accounts have no Pocket Casts password; the panel and the refusal message say
  so.

### Download and watch limits

- The operation lease is claimed **before** the first publisher byte, so a sync cannot race the later
  Bluetooth upload.
- The size cap is `min(watch free space, 2 GiB)`. `25/04` tag `02` is megabytes and is scaled to
  bytes. A listing size above the cap is refused before the request; a stream that crosses it is
  aborted mid-download.
- The extension is checked against the cached `25/04` bitmap before the request (`music_upload_problem`
  with size 0) and the real size is checked again before upload.
- The temporary file lives under `<app data>/provider-cache/` (0700), is deleted by a drop guard on
  every return path, then read into memory and handed to the same `perform_music_upload` as Files.
- Format, free space, one connection, the shared estimate and one confirmation per batch apply as for
  every source.

### Demo and risk

Demo mode answers from `providers/demo.rs` with synthetic shows (`1111…` ids, example names) and makes
no request. A demo upload sends a generated one-second silence WAV (8,044 bytes, 8 kHz mono) to the
in-process simulator. The browser mock mirrors the fixtures; `?provider=consent|signin|in|confirm` is
ignored by a Tauri build.

The endpoints are reverse-engineered and can change without notice. An unexpected status is
`Pocket Casts answered HTTP <status> for <path>`, an unreadable body is
`This app could not read the response`, and a rejected session is the sign-in-again sentence. This
build does not scrape HTML, retry automatically, or change a subscription, played status or Up Next
queue; its only write is the archive/restore the user confirms.

## Watch limits and transfer estimate

Every source must pass these checks before it can enqueue:

- **Format**: the extension must be in the `25/04` bitmap: byte 0 `mp3, wav, aac, sbc, msbc, hwa,
  cvsd`; byte 1 `pcm, ape, m4a, flac, opus, ogg, butt`; byte 2 `amr, imy`, stopping at the first byte
  with a clear high bit. A provider that cannot name the format is refused rather than guessed.
- **Free space**: `25/04` tag `02` is **megabytes**; an item larger than
  `availableSpaceMb × 1024 × 1024` is refused.
- **Slots**: when `currentMusicCount`/the read track list reaches `maxMusicCount`, nothing more is
  queued.
- **Unknown size**: an item whose listing has no size is refused until the download reports one.
- **Unread library**: with no successful music read there are no capabilities, so the screen asks for
  **Sync now** instead of assuming the watch is empty or roomy.

### Which watches can upload

The availability gate is the reference client's `HuaweiState.supportsMusicUploading()`:
service `0x25` must advertise command `0x04`, and the `25/04` parameters must have been read.
There is no file-upload service entry to consult: `0x28` is not one of the 43 ids `01/02` asks
about (`data/capabilities.md`), so a service list can never report it, and
`HuaweiSupportProvider.onInstallApp` sends `28/02` for a music file without a `0x28` capability
check. Gadgetbridge offers its music-management screen from `0x25/04` plus that read. An Honor
MagicWatch 2 advertises `0x25` with commands `02` and `04`, so this build attempts the ordinary
upload rather than refusing it. The attempt is the reference client's behaviour, not a measured
success on that model: a live MagicWatch 2 upload has not been observed. If the watch ignores
`28/02`, the run ends at the step timeout with the bytes it managed, and nothing outside
`28/02`–`28/08` and `25/09` is sent.

The transaction envelope follows the profile, not the upload: a model with
`transactions_encrypted: false` sends `25/04`, the `28` exchange and `25/09` without the
`7c`/`7d`/`7e` envelope, while `28/06` chunks still obey the watch's `28/04` `no_encrypt` flag.
The CLI's pre-upload `25/04`/`25/05` reads and the upload therefore share the plaintext connection.

The desktop estimates use `MUSIC_UPLOAD_BYTES_PER_SECOND = 70 × 1024` (70 KiB/s, displayed as
`70 KB/s`), rounded down from the Fit 4 running rate after the macOS helper stopped polling. It is a
planning rate, not a timed benchmark: 880,266 bytes take about 13 seconds and 3.4 MB about 48 seconds
before connection setup. The live speed display uses reported progress. A dropped link restarts the
next attempt from zero, which is why the queue runs one item at a time.

Sizes use `formatBytes` in `data/format.ts` with binary units (`0 B`, `512 B`, `780 KB`, `3.3 MB`,
`1.2 GB`); KB is a rounded integer, MB/GB keep one decimal below 100. An estimate keeps its `~`
prefix, and a single size carries the exact byte count in its `title`.

## Transfer queue

`lib/transfer-queue.ts` is a small external-store class; `lib/music-queue.ts` owns the app's one
instance and the Music screen only renders it.

- `enqueue(jobs)` appends confirmed jobs and starts the first pending one; duplicate IDs are ignored.
- Jobs run strictly one at a time and each `run` is called exactly once.
- **A failure stops the batch**: the failed row stays visible and every remaining pending item is
  marked cancelled with “Stopped after a failed upload.” The queue never retries, has no timer or
  reconnect logic, and so cannot open N more connections after a stale pairing or dead link.
- `cancelPending(scope?)` marks only waiting items cancelled; the running upload finishes because the
  watch owns that connection. `cancelPendingOutsideScope(scope, reason)` drops waiting items from
  another watch after a selection change.
- `clearFinished(scope?)` removes done/failed/cancelled rows; running and pending items stay.
- `whenIdle()`/`isBusy()` support tests and the shell's sync guard.

The queue lives for the app window, not the Music screen. Each job records a scope,
`live:<Bluetooth address>` or `demo:<synthetic id>`, the same split as sync results
(`lib/sync-scope.ts`); Transfers, the status line and the tab count show only the current scope. If
the selection changes while items wait, the shell cancels them with “The selected watch changed before
this upload started, so it was cancelled.” A running item finishes on the watch it started with.

### One watch operation at a time

A sync and a music upload must not open two Bluetooth connections. On the **UI** side, `AppActions`
exposes `uploadBusy` next to `syncBusy` and `manageBusy`; `Sync now`, every refresh button and the
shell's guard are disabled while the queue runs/waits or a delete runs. The shell status says
“Uploading music”, “Music queued” or “Deleting music”. On the **backend** side, `AppState` has one
`ActiveOperation` slot (kind `Sync`, `Upload` or `Manage`); `begin_sync`, `begin_upload` and
`begin_manage` claim it and every lease releases it on every return path. The errors are
`SyncAlreadyRunning`, `UploadAlreadyRunning` and `MusicDeleteAlreadyRunning`. The demo/simulator path
takes the same claim.

Files enqueues exactly one job today; a provider may enqueue a checked batch. The confirmation dialog
lists every item, its byte count and the total estimate, and its button is the only place
`confirmed: true` is set.

## Privacy and consent

- Provider network work belongs in Rust behind a command, not in the webview. Tokens live in a 0600
  file owned by that module, are never returned to the UI, put in a URL or written to a trace. Pocket
  Casts stores the token and consent flag and nothing else.
- The first network request for a provider needs an explicit notice naming the provider and what
  leaves the Mac. For Pocket Casts the backend also checks the stored consent.
- Downloads land on this Mac; the watch sees only the finished audio through the existing upload. The
  Files promise is unchanged: a hand-picked file never leaves the machine except over Bluetooth (or
  to the simulator). A provider episode is fetched from its publisher and then follows the same rule.
- Trace output keeps tags, lengths and key names only. Example ids and addresses in docs stay fake.

## YouTube & Music

`providers/youtube/**` provides tool discovery, URL validation, playlist reads, downloads, the
app-local library and on-watch matching. The tab and the library/send/delete actions are in the UI.
The tab only reads and downloads; the library lives on **Transfers**. It is desktop-only: no CLI
command and no new crate.

**In scope:** one public link from `youtube.com`, `www.youtube.com`, `m.youtube.com`, `youtu.be` or
`music.youtube.com` (playlist, generated `RD…` mix, or single video/Short); reading it and downloading
checked items as **MP3 128 kbps**; the app-local library; the existing single-file upload,
confirmation and queue.

**Out of scope:** private/Liked/Watch Later/personal `RDMM…`/members-only lists (they need cookies and
no session is stored); channels and user pages; bundled or auto-installed tools or Homebrew calls;
downloads on the watch; cover art as a watch asset, watch playlists, subtitles/video; CLI parity,
scheduled downloads or jobs that survive quitting.

### Tools

`providers/youtube/tools.rs` discovers `yt-dlp` and `ffmpeg`: `/opt/homebrew/bin/<name>`,
`/usr/local/bin/<name>`, then each `PATH` directory. A candidate must exist, be a regular file
(symlinks followed) and be executable. `yt-dlp --version` and `ffmpeg -version` run with a 5 s
timeout; an unreadable version sets `problem` but not `found: false`. The absolute path is shown in
the panel (it contains no secret) and never traced. Detection is recomputed per
`youtube_tool_status`; resolve and download re-detect and refuse with the same install hint.
`ffmpeg` is passed with `--ffmpeg-location <its directory>`.

Missing-tool hints: *yt-dlp was not found. Install it with `brew install yt-dlp`, then check again.*
and the `ffmpeg` equivalent. "Check again" only re-reads the status.

### URL validation

`providers/youtube/url.rs`; `screens/music/youtube/logic.ts` mirrors the rules for immediate display
and the backend repeats every check. The pasted URL is the only untrusted input and never becomes a
process argument.

- Scheme `https`; host exactly one of the five above (case-insensitive, no trailing dot, userinfo or
  port).
- `/playlist?list=<id>` (also `youtu.be/playlist?list=`) is a playlist or mix; a `v=` beside an `RD…`
  list is kept as the seed. `/watch?v=<video-id>` is a single video;
  `/watch?v=<video-id>&list=<playlist-id>` is that playlist with the video preselected;
  `/watch?v=<video-id>&list=<RD…>` is the **single video**; `/watch?list=<id>` is a playlist or mix;
  `youtu.be/<video-id>` and `/shorts/<video-id>` are single videos when no `list=` is present (extra
  query parameters are dropped). `youtu.be/<video-id>?list=<playlist-id>` and the Shorts equivalent
  follow the watch rule; an `RD…` list keeps the single video and an account-only list is refused.
- Playlist ids match `[A-Za-z0-9_-]{10,64}`, video ids `[A-Za-z0-9_-]{1,64}`.
- `RD…` mixes are accepted; `RDMM…` (personal My Mix) is refused. The panel says mixes *may* change.
- `WL`, `LL`/`LM` and `RDMM…` are refused with *This list needs your YouTube sign-in, which isn't
  supported yet.*
- `music.youtube.com` sets `source = "youtubeMusic"`; every other host sets `"youtube"`.

The runner rebuilds the URL from the validated id (`/playlist?list=<id>`, `/watch?v=<id>`, or
`/watch?v=<seed>&list=<RD id>`); the pasted string is not forwarded. A single video is resolved with
the metadata invocation and becomes a one-item `YoutubePlaylist`: its `playlist_id` is the video id as
a marker, and its download carries no playlist context, so the library's `playlistTitle` is null.

### Safe invocation

Every run is `tokio::process::Command` with an argument vector — never `sh -c`, never a string with
the URL interpolated.

| Rule | Why |
|---|---|
| cwd = `<app data>/youtube-cache`, created 0700 | a child cannot write into the library or config |
| `--ignore-config` | the user's `~/.config/yt-dlp/config` cannot add `--exec`, cookies or a proxy |
| `--no-exec`, `--no-plugin-dirs` | no post-processing hook or third-party extractor |
| `--no-playlist` on video runs | a video id that is also in a playlist downloads only that video |
| output template uses only `%(id)s` | the file name is the validated id; never a YouTube title |
| temp output under `youtube-cache/<videoId>/` | the library sees only finished, renamed files |
| no `--cookies`, `--username` or netrc | no account material is read or stored |

Timeouts: playlist read 60 s; per video 30 min wall clock and 120 s with no output line. The child
starts in its own process group; a timeout or cancel kills the group (`killpg`/leader kill), then
waits so `ffmpeg` cannot outlive `yt-dlp`. `youtube_cancel_download` sets a flag checked between
output lines and before the next video. A completed or cancelled run deletes its
`youtube-cache/<videoId>/`. No automatic retry or fallback format. stderr keeps the last 8 KiB only
to produce a fixed sentence; any URL, path or title-looking fragment is dropped. The trace gets exit
status, duration and byte count only.

### Link resolve

A playlist or mix is read with
`yt-dlp --ignore-config --no-exec --no-plugin-dirs --flat-playlist -J <canonical playlist url>`
(one shot, 60 s). A mix without a seed uses `/playlist?list=RD…`; a seeded mix uses
`/watch?v=<seed>&list=RD…`. Fields read: `id` → `playlistId`; `title`; `uploader`/`channel` →
`uploader`; `_type`/`entries` for the list; `entries[].id`, `title`, `uploader`/`channel` → `artist`,
`duration` → `durationSeconds`, `thumbnails[]`/`thumbnail` → `imageUrl`, and
`availability`/`is_unavailable`/`_type == "url"` → availability. Missing values fall back to
`YouTube playlist`, `Untitled video`, the playlist uploader or `Unknown artist`, and `null` for
duration/image.

Rules: duplicate video ids collapse to the first; entries without an id are skipped and counted as
unavailable only when marked so; the list is capped at 500 entries (a longer playlist loads the first
500 and says so); `estimatedBytes = 16 000 × durationSeconds` when a duration exists; `inLibrary`
comes from the manifest; `imageUrl` is the smallest `thumbnails[]` entry at least 64 px wide, only
when `https` on a `*.ytimg.com` host. The parsed document is never written to disk, a log or the trace.
A single video uses
`yt-dlp --ignore-config --no-exec --no-plugin-dirs --no-playlist -J https://www.youtube.com/watch?v=<id>`
(30 s, 8 MiB cap) and becomes a one-item list; a refusal is a one-sentence failure, not a partial
playlist.

### Download and library

For each requested video id, in order:

1. **Metadata**: the same `-J` probe (30 s), reading title, uploader/channel and duration.
2. **Audio + conversion**:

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

   `%(id)s` is the only template field; `--embed-metadata` writes the title/channel tags the watch
   stores as title and artist.
3. **Verify**: exit 0, `<cache>/<videoId>/<videoId>.mp3` exists, is non-empty and at most 2 GiB.
4. **Install**: `manifest::add_track` creates `music-library/files/` (0700), renames the MP3 to
   `music-library/files/<videoId>.mp3` (0600), validates it again, records the real size and inserts
   or replaces the row. The cache directory is deleted on every return path.
5. **Report**: emit `done` and continue unless cancelled.

`YoutubeDownloadProgress` stages: `downloading` (`fraction = downloaded / estimate` when known, else
null), `converting` (null), `done` (1.0), `failed` (null). The callback fires at most once per output
line and at least on every stage change; the batch result repeats each id's outcome.

Test seams: `HUABRIDGE_YT_DLP_OVERRIDE` and `HUABRIDGE_FFMPEG_OVERRIDE` name one executable each
(empty means unset) and are exclusive, so tests can request missing-tool states. The candidate must
still be a regular executable file. Version
probes are cached by path, argument and mtime; an old date-based `yt-dlp` version adds an "update it"
hint but never blocks. Cancellation is a leader kill because the workspace forbids unsafe and has no
`libc`; the spawn already carries the process group, so a future platform helper can kill the group
without changing the runner. Pipe readers are bounded after a kill.

The library:

```text
<app data>/music-library/
  manifest.json
  files/<videoId>.mp3
```

Directory 0700, files 0600. `manifest.json` is `{"version":1,"tracks":[{id, title, artist,
durationSeconds, sizeBytes, format, source, playlistTitle, downloadedAt, onWatch, watchFile}]}`.
Writes serialize to a unique 0600 sibling, `sync_all`, rename over the index and remove the temporary
on failure. A missing index is an empty library; invalid JSON or an unknown version is renamed to a
`corrupt-<millis>-<n>.json` sibling and the library starts empty (a filesystem error is still an
error). Dedup is by video id; a replaced row removes the old-format file. Ids must match
`[A-Za-z0-9_-]{1,64}` before touching the filesystem, and a title never becomes a path. Files without
rows are ignored; rows without files are broken and deletable. Order is `downloadedAt` descending.
Delete removes the file, then the row, then writes the manifest; an unknown/malformed id is ignored
and a missing file tolerated. A demo row uses `format: "wav"` and the shared silence fixture.

Library API: `manifest::{add_track, load, save, insert, delete, mark_uploaded, reconcile_on_watch}`,
`upload::{prepare, prepare_for_watch, mark_uploaded}` and `library::is_valid_id`. `prepare` returns the
`PreparedUpload` (row, absolute path, ASCII watch name, real size) that the command hands to
`music_upload_problem` before taking the lease.

**On-watch matching.** The watch never hears "YouTube": it receives an ordinary `28/02` upload.
`onWatch` matches the recorded `watchFile` against the cached music list's `file` (the Fit 4 stores
its own UUID name, returned in `MusicUploadResult.watchFileName`), then title **and** artist equality
against cached `MusicTrackInfo` (trimmed, whitespace-collapsed, case-folded). A row that no longer
matches becomes off-watch but keeps its recorded name. Reconciliation uses the cached snapshot only,
persists a changed row and never opens a connection; an unsynced area leaves rows as they were.

### Commands, notice and limits

All eight commands are in `specta_builder`, exported to `apps/desktop/ui/src/bindings.ts` by
`cargo run -p huabridge --example export-bindings`; DTOs live in
`providers/youtube/types.rs`.

| Command | Arguments | Returns | Notes |
|---|---|---|---|
| `youtube_tool_status` | — | `YoutubeToolStatus` | no request, no process |
| `youtube_accept_notice` | — | `YoutubeToolStatus` | stores the flag forever |
| `youtube_resolve_playlist` | `url` | `YoutubePlaylist` | validates a playlist, mix or video; needs notice + tools |
| `youtube_download` | `YoutubeDownloadRequest` | `YoutubeDownloadResult` | one batch at a time; emits progress |
| `youtube_cancel_download` | — | `null` | sets the cancel flag; no-op when idle |
| `library_tracks` | — | `LibrarySummary` | reconciles `onWatch` against the cache |
| `library_delete` | `ids` | `LibrarySummary` | local files only |
| `upload_library_track` | `id, confirmed` | `MusicUploadResult` | Files upload semantics |

`YoutubeDownloadRequest` is `{videoIds, playlist: {playlistId, title, source} | null}`; playlist
context is display metadata, not a URL. New `CommandError` variants are `YoutubeToolMissing(String)`,
`YoutubeInvalidUrl`, `YoutubeNoticeRequired` and `Youtube(String)`, reaching the webview as their
message.

The one-time notice names YouTube, says the app runs the user's `yt-dlp`/`ffmpeg`, that YouTube and
the servers it names see this Mac's IP address and what is requested, that downloading audio may be
against YouTube's Terms of Service, and that the user is responsible for content they have the right
to keep. It says private/Liked/members-only lists need a sign-in this app does not do, and that only
`{"consent":true}` is stored in a 0600 file. The panel repeats: *Downloads use your own yt-dlp and may
be against YouTube's terms. Only download what you have the right to.*

**Privacy:** the manifest stores title, artist, playlist title, duration, size and times locally and
sends them nowhere except to the watch as ordinary music metadata. No playlist or video URL is
stored, logged or traced; trace lines give counts, bytes, durations and exit statuses. The notice file
has no cookie jar, OAuth token or account. Temporary files are deleted on success, failure, timeout
and cancel; error messages never include the URL.

**Demo:** demo mode never starts `yt-dlp`. It answers with tools found, notice accepted, a three-item
playlist (`demoTrack01`–`demoTrack03`) and a two-track WAV library; a download writes the shared WAV
and installs it through the same `add_track`. Screenshot states: `?youtube=notice`, `missing-yt-dlp`,
`missing-ffmpeg`, `playlist`, `downloading`, `single`, `mix`, `send` (`send` selects Transfers).

**Risks:** `yt-dlp` is unofficial and changes often, so extraction can break until the user updates
it; age-restricted, members-only, region-locked and DRM content fails per item; the MP3 is a lossy
re-encode, not an archive; a long playlist is capped at 500 entries; there is no retry, resume or
background download; custom tool paths are a later addition.

## Spotify

`providers/spotify/**` reads one public `open.spotify.com` playlist, album or track link with the
user's own spotDL and resolves each song to a YouTube match. The audio is **never** downloaded by
spotDL: the existing YouTube runner downloads the matched video with `yt-dlp`, stores it in the same
library, and the ordinary Transfers upload sends it. Desktop-only: no CLI command and no new crate.

**In scope:** one public Spotify playlist, album or single track; spotDL metadata only
(`spotdl save --preload`) with a fixed flag set and no audio output; the matched YouTube video as
MP3 128 kbps; the shared library with delete and send on Transfers; the existing upload, confirmation
and queue.

**Out of scope:** a Spotify account, sign-in, OAuth token, cookie or Web API call; playback control,
Saved Songs, private playlists, podcasts or DRM audio; `spotify.link` short links (they need a network
round trip before naming a list); bundled or auto-installed tools; downloads on the watch; cover art
as a watch asset, subtitles, CLI parity or scheduled/background jobs.

### Tools and spotDL contract

The panel asks `spotify_tool_status` and needs spotDL 4.x, `yt-dlp` and `ffmpeg`, with the same
discovery as YouTube. spotDL is normally installed with `brew install pipx` then
`pipx install spotdl`; the app finds `~/.local/bin/spotdl` itself.

The implementation was read from spotDL on `master` (2026-11-24/25) and one bounded metadata-only
smoke with spotDL 4.6.0 returned one song with one YouTube Music match, a duration and an album. The
4.x contract is `save` + `--preload` + `--save-file`; `save` searches and reads lyrics but never
downloads audio. `--lyrics` with no value disables the three third-party lyric requests;
`--yt-dlp-args ""` overrides any config-provided argument string. spotDL auto-loads
`~/.spotdl/config.json` when it exists and has no ignore-config flag, so a private `HOME`/XDG tree is
the isolation mechanism. spotDL ships its own Spotify client id/secret for public metadata; if
Spotify rejects it the panel asks the user to update spotDL.

### Link validation

`providers/spotify/url.rs`; the pasted URL is the only untrusted input and never becomes an argument.

- `https`, no userinfo or port; host exactly `open.spotify.com`;
- an optional `/intl-xx` locale segment is dropped;
- next segment `playlist`, `album` or `track`, followed by exactly one id matching `[A-Za-z0-9]{22}`;
- query parameters such as `?si=` and the fragment are ignored;
- `spotify.link` short links and `/collection`, `/user/...`, `/saved`, `/liked` links have their own
  refusal sentences; every other page gets the generic refusal.

The runner rebuilds `https://open.spotify.com/<kind>/<id>`; the pasted string is not forwarded.

### Safe invocation and isolation

Every run is an argument vector. The exact vector:

```text
<spotdl> save <canonical spotify url>
         --save-file <app data>/spotify-cache/spotify-<pid>-<n>.spotdl
         --preload --audio youtube-music --lyrics --threads 4 --max-retries 1
         --headless --no-cache
         --cache-path <private spotdl-env>/cache/spotipy-cache
         --log-level INFO --yt-dlp-args "" --ffmpeg <path of the discovered ffmpeg>
```

| Rule | Why |
|---|---|
| `save`, never `download` | metadata and a match only; no audio |
| `--preload` | fills `download_url` with the YouTube match |
| `--audio youtube-music` | a provider this app can download, even if a config names another |
| `--lyrics` with no value | disables third-party lyric lookups |
| cwd = `<app data>/spotify-cache` (0700); save file pre-created 0600 | no writes into the library/config; titles are not world-readable |
| `--no-cache`, `--headless`, private `--cache-path` | no interactive OAuth browser or token cache outside the private tree |
| `--log-level INFO` | reports progress markers; the parser keeps integers and drops names/URLs |
| no `--config` **and** a private `HOME` | the private tree is what keeps the user's config out |
| removed `PYTHONPATH`, `PYTHONHOME`, `PYTHONSTARTUP`, `SPOTIPY_*`, `SPOTDL_*`, `DYLD_INSERT_LIBRARIES`, `LD_PRELOAD` | the Python child cannot be redirected to another module tree, loader or credential variable |
| no `--cookie-file`, `--proxy`, `--user-auth`, `--auth-token` | no account material is read or forwarded |
| matches only on the five YouTube hosts | a SoundCloud/Bandcamp/Piped match becomes "no match" |

Each spotDL subprocess, the version probe included, gets a fresh 0700 tree under the Spotify cache or
the system temp directory: `home/` (HOME), `config/` (XDG_CONFIG_HOME), `cache/` (XDG_CACHE_HOME and
`--cache-path`), `data/` (XDG_DATA_HOME) and `tmp/` (TMPDIR/TMP/TEMP). A drop guard removes it on
success, failure, timeout and panic. `PATH` is preserved; the executable and `--ffmpeg` are absolute;
`PYTHONUSERBASE` is preserved so a `pip install --user` spotDL keeps its code.

Timeouts and control: `spotdl save` 10 min wall clock, 2 MiB stdout cap, 8 KiB stderr tail; the save
file is read with an 8 MiB cap and deleted on every path. The child runs in its own process group;
timeout or `spotify_cancel_resolve` kills the whole group (the system `kill`, never a shell) and
waits. The resolve returns `SpotifyCancelled`; only one resolve runs at a time. stderr is reduced to a
fixed sentence. The audio download is the **existing YouTube runner** with the same vector, timeouts,
2 GiB cap and install; only title, artist and duration come from Spotify.

### Resolve and download

Resolve: validate, require notice and tools, run `spotdl save`, then read the JSON array using only
`song_id` → `spotifyId` (22 ASCII letters/digits, else the row is skipped), `name` → title,
`artists[]` (fallback `artist`, then `Unknown artist`), `duration`, `album_name`, `list_name` →
collection title, `download_url` → the YouTube match, and `cover_url` → `imageUrl` (only `https` on
`i.scdn.co`, `*.scdn.co`, `*.spotifycdn.com`). Duplicate ids collapse to the first; the list is capped
at 500. Every distinct matched video id gets a `yt-dlp -J` probe (30 s each, four at a time, 3-minute
budget) for YouTube title and duration; a failed probe leaves title/duration null and the row is still
downloadable. `durationMismatch` is true when both exist and differ by more than 10 seconds or 10 %.
`inLibrary` comes from the manifest by video id; an unreadable manifest marks nothing.

`spotify_download` takes `{items: [{spotifyId, videoId, title, artist, durationSeconds}],
collection: {kind, spotifyId, title} | null}`. It must be non-empty, every `spotifyId` valid, every
`videoId` valid and unique. It holds the same process-wide download slot as `youtube_download`, and
`youtube_cancel_download` cancels either batch. The live path needs the notice and `yt-dlp` +
`ffmpeg`; spotDL is not invoked here, so a removed spotDL does not block the audio step. A failed row
does not stop the batch; a cancel reports remaining rows cancelled. The library id is the YouTube
video id, so replacing the same video replaces that row and its `source` becomes `spotify`. Progress
is the existing `youtube-download-progress`, keyed by the matched video id.

Library rows use Spotify's title and artist (artists joined with `, `) and the Spotify list name; the
rest is the shared library.

### Commands, notice, demo and limits

Five commands: `spotify_tool_status`, `spotify_accept_notice`, `spotify_resolve` (emits
`spotify-resolve-progress`, one at a time), `spotify_cancel_resolve` and `spotify_download` (emits
`youtube-download-progress`). There is no `spotify_cancel_download`; the shared runner's
`youtube_cancel_download` is used.

`spotify-resolve-progress` carries `{stage, completed, total}`: `starting`, `readingList`
(`Processing query:`), `matching` (`Found N songs in…` sets total; `Found url for…` and
`Could not find a match for…` count songs) and `done` (`Saved N song(s) to…` or process exit; the
panel then says *Checking the YouTube matches…* while probes run). Only the four integer-bearing
shapes are parsed; missing markers leave counts null and the bar indeterminate.

Result types: `SpotifyResolveResult {kind, spotifyId, title, items: SpotifyTrack[],
unmatchedCount}`; `SpotifyTrack {spotifyId, title, artists[], durationSeconds, album, match: {videoId,
title, durationSeconds} | null, durationMismatch, inLibrary, imageUrl}`;
`SpotifyDownloadRequest`/`SpotifyDownloadResult` as described above, the result adding `cancelled`.
Errors: `SpotifyToolMissing(String)`, `SpotifyInvalidUrl`, `SpotifyNoticeRequired`, `Spotify(String)`.

The notice says the app runs the user's spotDL to read the list and find each song on YouTube; the
audio comes from YouTube, not Spotify; both requests see this Mac's IP; matches can be wrong; and
downloading audio may break YouTube's Terms of Service. It says no Spotify account is used, spotDL
runs in a private throw-away home, only public links are supported, and only
`{"consent":true}` is stored. The panel repeats: *spotDL reads the Spotify list and finds each song on
YouTube; the audio comes from YouTube, not Spotify, and matches can be wrong.*

Demo mode answers with all tools found, the notice accepted, and three rows: one clean match, one
duration mismatch (232 s vs 245 s) and one with no match; a demo download writes the shared WAV with
Spotify metadata. Screenshot states: `?spotify=notice`, `missing`, `resolved`, `reading`,
`downloading`, `library`.

**Privacy:** the manifest stores local metadata only; neither the Spotify link nor the matched
YouTube URL is stored, logged or traced. The trace gets counts, bytes, durations and statuses. The
notice file has no token, cookie jar or account, and the 0600 `.spotdl` save file is deleted on every
path.

**Limits:** spotDL is unofficial and can change its fields or flags; a match is a search result and
may be a cover or live take (the duration warning is a hint, not proof); region restrictions, removed
tracks and API changes fail the resolve or one row; the MP3 is a lossy re-encode, not an archive; a
list is capped at 500 rows and the metadata probes are bounded as above; there is no retry, resume or
background download.

## Apple Music

`providers/apple_music/**` reads one public `music.apple.com` playlist or album page, matches every
track on YouTube with the user's own `yt-dlp`, and downloads the chosen match as MP3 128 kbps through
the YouTube runner. The review → watch-fit → library → Transfers path is the same as Spotify and
YouTube. Apple Music subscription audio is DRM-protected: the app never downloads from Apple Music,
never uses an Apple account, cookie or token, and never calls the private web-player API. Desktop-only.

**In scope:** one public playlist or album; the schema.org track list with the web player's
serialized data as fallback; `yt-dlp "ytsearch5:<artist> - <title>"` metadata only; the chosen video
as MP3 128 kbps; the shared library; the existing upload, confirmation and queue. **Out of scope:**
an Apple account, MusicKit/Web Player token, cookie or DRM key; the private web-player API, HLS audio
or subscription streams; cloud library, saved songs, artist/song/curator pages and radio; short links
that need a round trip; bundled/auto-installed tools; downloads on the watch; cover art, subtitles,
CLI parity or background jobs.

### Public page format

The reader requests `GET https://music.apple.com/<cc>/(playlist|album)/<slug>/<id>` with a
browser-like User-Agent and a 30 s timeout, accepting UTF-8 HTML up to 16 MiB. It parses twice:

1. **Schema.org document (preferred).** A `<script id=schema:music-playlist
   type="application/ld+json">` (or `schema:music-album`) with `@type` `MusicPlaylist`/`MusicAlbum`,
   top-level `name`/`numTracks` and `track[]`/`tracks[]`. Each entry's `name`, optional `byArtist` (a
   string, object or array), ISO 8601 `duration` (`PT3M44S`) and `url` (its trailing numeric segment
   is the catalog song id) are read. Apple writes the id unquoted on playlist pages and quoted on some
   album pages; both work. Playlist tracks often omit `byArtist`, which the server document fills.
2. **Serialized server data (fallback and artist source).**
   `<script id="serialized-server-data" type="application/json">` track lockups carry `artistName`,
   `title` and `duration` in milliseconds (or `durationInMillis`). The parser walks in page order,
   keeps objects with all three fields and a duration over five seconds, and drops duplicate
   title/artist/duration rows, which filters album headers and navigation entries. If the schema
   document is unusable, these lockups are the whole list and the title comes from the page `<title>`
   with ` - Playlist - Apple Music` / ` - Album - Apple Music` removed. If the schema document exists,
   its order and titles win and a matching lockup (by id, then normalised title) supplies a missing
   artist or duration.

A page with neither document or no tracks fails with *Apple Music did not list any songs on that
page.* Two public pages (100 and 200 tracks) were checked during development: both documents carried
every track, so there is no truncation notice today. The reader still compares `numTracks` with the
parsed rows and sets `truncated`, showing *Apple Music lists only the first N tracks on its public
page.* as a defensive path. An import keeps the first 500 rows: a page or a reported total above
that is truncated and shows the same notice instead of being refused.

### Link validation and matching

`providers/apple_music/url.rs`: `https`, no userinfo or port, host exactly `music.apple.com`
(`www.`, `itunes.apple.com` and look-alikes refused). The path is exactly
`/<cc>/(playlist|album)/<slug>/<id>`: `<cc>` two ASCII letters; `<slug>` 1–200 characters of
`[A-Za-z0-9-_.~%]`, not `.`/`..`; a playlist id starts with `pl.` and is 2–120 characters of
`[A-Za-z0-9-._]`; an album id is 1–20 decimal digits. An album's `?i=<song id>` is accepted and
ignored; other query parameters and the fragment are ignored. `/library/...` is refused with *Apple
Music library links need your account. Paste a public playlist or album link.*; `/song`, `/artist`,
`/curator` and other pages get the generic refusal. The request is rebuilt from the validated parts.

`providers/apple_music/matcher.rs` runs, per track,
`<yt-dlp> --ignore-config --no-exec --no-plugin-dirs --flat-playlist -J "ytsearch5:<artist> - <title>"`
— no shell, config, plugin directory, exec hook or audio download. It has a 30 s timeout and a 4 MiB
stdout cap; a whole resolve matches four tracks at a time with a 10-minute budget, and a failed or
out-of-budget search leaves that row unmatched. Only `entries[].id`, `title`, `duration` and
`channel`/`uploader` are read; an id must pass the YouTube rule before becoming an argument or path;
duplicate ids collapse.

Score, after folding text to lowercase ASCII letters/digits and splitting on everything else:

```text
title  = 1.0 exact, 0.85 containment, else 0.9 × token Jaccard
artist = max(channel similarity, 0.9 × artist-in-title similarity)
time   = 1.0 within 10 s, 0.6 within 20 s, 0.3 within 45 s, else 0
bonus  = 0.08 for a "Topic"/"official"/"VEVO" channel or "official audio" in the title
score  = 0.50 × title + 0.25 × artist + 0.20 × time + bonus
```

The best score above 0.35 wins. **High confidence** needs title similarity ≥ 0.80, artist similarity
≥ 0.50 (or an official channel) and both durations within ten seconds; everything else is **Low
confidence** and is not selected by default. A result below the threshold is *No match* and cannot be
downloaded. `durationMismatch` means both durations exist and differ by more than ten seconds.

### Download, commands and limits

`apple_music_download` takes `{items: [{appleMusicId, videoId, title, artist, durationSeconds}],
collection: {kind, appleMusicId, title} | null}`: non-empty, at most 500 rows, safe non-empty ids, a
valid YouTube id per row and no video id twice. It holds the same download slot as YouTube and
Spotify; `youtube_cancel_download` cancels any of them. The live path needs the notice and `yt-dlp` +
`ffmpeg`; no Apple request is made. Each row calls the runner with Apple Music's metadata, so the
library and watch get Apple's title/artist while the MP3 comes from YouTube. The library id is the
video id, `playlistTitle` is Apple's list name, and the source stays the ordinary YouTube source.
Delete, on-watch matching and Send are unchanged.

Four commands: `apple_music_tool_status` (reuses `YoutubeToolStatus`), `apple_music_accept_notice`,
`apple_music_resolve` (emits `apple-music-resolve-progress`) and `apple_music_download`. There is no
Apple cancel; the shared `youtube_cancel_download` stops the batch. Progress stages are `starting`
(page request), `readingList` (page arrived/parsing), `matching` (count known, one per search answer)
and `done` (all searches answered or budget expired; *Checking the YouTube matches…*). Missing counts
keep the bar indeterminate.

Types: `AppleMusicResolveResult {kind, appleMusicId, title, items, unmatchedCount, truncated,
reportedTotal}`; `AppleMusicTrack {appleMusicId, title, artist, durationSeconds, match: {videoId,
title, channel, durationSeconds, confidence: "high" | "low"} | null, durationMismatch, inLibrary}`;
the download request/result mirror Spotify's with `appleMusicId`. Failures use
`CommandError::Provider` and a safe sentence (invalid link, notice, install hint, HTTP status,
*Apple Music did not find that playlist or album.*, *Apple Music could not be reached; check this
Mac's network connection.*, or the runner's sentence).

The notice says the app reads the public Apple Music page, runs the user's `yt-dlp` to search YouTube
for every track and download the best match; the audio comes from YouTube; both requests see this
Mac's IP; matches can be wrong; downloading may break YouTube's Terms of Service. It says Apple Music
subscription downloads are DRM-protected and unsupported, no Apple account/token/private API is used,
only public links are supported, and only `{"consent":true}` is stored. The link help keeps: *yt-dlp
searches YouTube for each track; low-confidence matches are unchecked and tracks without a match
cannot be downloaded.*

Demo mode answers with both tools found, the notice accepted and three rows: a high-confidence "Topic"
match, a low-confidence cover with a duration difference (245 s vs 232 s) and no match; the demo link
is a valid public playlist URL with a fake `pl.demoAppleMusic…` id. A demo download writes the shared
WAV with Apple metadata. Screenshot states: `?apple=notice`, `missing`, `resolved`, `reading`,
`downloading`, `library`.

**Privacy:** local metadata only; neither the Apple link nor the matched YouTube URL is stored,
logged or traced. The trace gets statuses, counts, bytes, durations and elapsed times. No Apple
account, MusicKit token, cookie jar or DRM key exists; search working directories live under
`<app data>/apple-music-cache/search-<n>/` (0700, removed after each search); no page HTML or search
answer is written to disk.

**Limits:** the page is Apple's public HTML, not an API guarantee; a sign-in wall or regionalisation
is reported, never scraped around; a match is a search result and may be a cover or live take; a
duration warning is a hint, not proof; subscription audio stays out of scope; the MP3 is a lossy
re-encode; a list is capped at 500 rows with the bounded matching budget; no retry, resume or
background download.

## Tests

No test starts `yt-dlp`, `spotDL` or `ffmpeg` for real, contacts a provider or the watch, reads a real
token, or opens a GUI. The Rust providers use `tests/fixtures/{yt-dlp,spotdl}-stub.sh`, a hand-rolled
`tokio::TcpListener` mock for Pocket Casts, and demo fixtures; the UI uses the browser mock. Key
gates:

- `src-tauri/tests/*_bindings.rs` — every provider command, event and DTO in the generated bindings.
- `providers/youtube/**` — tool discovery and versions, URL rules, stub playlist/mix/video parsing,
  progress, timeouts, cancel, argument vectors, demo download, resolve → download → resolve
  `inLibrary`; library manifest atomicity, modes, id validation, dedup, delete and on-watch matching;
  `tests/youtube_library.rs` runs the install → cached check → lease → simulated upload pipeline.
- `providers/spotify/**` — URL rules, the exact argv, private `HOME`/XDG/cache and cleanup, stub
  save-file parsing, duplicate/invalid/non-YouTube rows, duration rule, demo and metadata-preserving
  download.
- `providers/apple_music/**` — URL rules, both page parsers, ISO 8601, the match score and confidence
  thresholds, demo fixtures and metadata-preserving download.
- `providers/tests.rs` — Pocket Casts login/token handling, tolerant parsing, consent refusal, the
  download cap and temporary-file cleanup, and the lease held across a slow download.
- UI: `screens/Music.test.tsx` (tabs, states, delete selection), `Music.lifecycle.test.tsx`,
  `screens/music/{YoutubeSource,SpotifySource,AppleMusicSource,PocketCastsSource,Transfers,
  TransferQueue}.test.tsx`, `lib/{music-sources,transfer-queue,music-refresh}.test.ts`, and the
  per-source mock tests.
- `src-tauri/src/{state,sync}.rs` test both orders of the operation slot; `screens/Music` tests cover
  the busy-sync notice, and `components/AppShell.test.tsx` the “Uploading music” status.

## Live verification

These checks are coordinator-owned and kept out of `scripts/check.sh`; they prepare builds, fixtures,
commands, interpretation and evidence rules but do not themselves authorize a watch connection,
provider request or cleanup. Read [`data/music-upload.md`](data/music-upload.md) ("Timing the
remaining bottleneck"), [`helper-protocol.md`](helper-protocol.md) and this page's source sections
first.

### Upload speed A/B: round batching and the RFCOMM window

This measures the two changes that touch how one `28/05` round reaches the radio. It is a separate
approved run from the helper-boundary pair below and uses the same rules: one build, one fixture
family, one attempt per arm, `HUABRIDGE_UPLOAD_TIMING=1` only, no trace and no stall switch.

| Arm | Command switch | What changes |
|---|---|---|
| 1 baseline | `HUABRIDGE_UPLOAD_BATCH=0` | one transport write per `28/06` message (the old path) |
| 2 batched | *(batching is the default)* | the round's messages in one write; same frames, order and bytes |
| 3 window 2 | `HUABRIDGE_HELPER_WRITE_WINDOW=2` | batched, two RFCOMM fragments in flight |
| 4 window 4 | `HUABRIDGE_HELPER_WRITE_WINDOW=4` | batched, four RFCOMM fragments in flight |

The helper window ships at **1** (`RFCOMMWriteWindow.default`): arm 3/4 alone change the helper, and
an out-of-range or non-numeric value stays at 1. `HUABRIDGE_UPLOAD_METADATA_WAIT_MS=10000` reproduces
the old post-completion wait when a comparison against an earlier log is needed.

Prepare offline (two fixture runs, four distinct names), build once, then run the four printed lines.
`scripts/music-verify.sh ab` prints exactly these commands and runs nothing:

```sh
scripts/music-verify.sh fixture
scripts/music-verify.sh fixture "$FIXTURES" -r2
scripts/build-cli-app.sh
scripts/music-verify.sh ab "$FIXTURES" AA:BB:CC:DD:EE:FF
# arms write arm1-baseline.log … arm4-window4.log next to the fixtures
scripts/music-verify.sh summary "$FIXTURES"/arm*-*.log
```

Each arm is a different file name on the watch, so no `140008` refusal is expected; never reuse a name
within the run. Run the arms in the order printed (baseline first), then the same order reversed only
in a second, separately approved pair. A failed arm contributes no phase metric: record the last safe
stage and stop; do not retry.

Read `data_ms` and `rate_kib_s` first. Batching should move time from `chunk_send_total_ms` into
`gap_total_ms`/`local_residual_ms` if the helper's per-write overhead was the limit, or into
`helper_command_total_ms`/`helper_fragment_total_ms` if IPC was; `writes` must read one per round when
batched (eight frames on the Fit 4) and one per message in the baseline. The window arms are only
meaningful when `helper_samples == rust_ok`; a window of 2–4 that raises `rust_failed`, cuts the
upload, or leaves `data_ms` unchanged is a failed experiment, so keep the default at 1. `metadata_ms`
must stay below `metadata_wait_budget_ms`; `metadata_waited_ms` is the time actually spent waiting
(zero when an early `25/09` answered during the transfer, about the budget on a timeout).
A difference under about 10 %, or a single repetition, is inconclusive.

Sanitized row per arm (raw logs stay local): `utc_date commit arm order fixture_bytes
fixture_sha256_12 data_ms rate_kib_s rounds frames bytes writes chunk_send_total_ms gap_total_ms
final_wait_ms local_residual_ms unit_size req_bytes_min req_bytes_max connections outcome metadata_ms
metadata_wait_budget_ms metadata_waited_ms metadata_sent json_elapsed_ms helper_samples
helper_command_total_ms helper_fragment_total_ms helper_fragments rust_ok rust_ok_await_total_ms`. Keep
addresses, account ids, titles, file names and raw logs out of the report.

### Helper-boundary timing A/B

Compare the same upload through the event-driven helper and the last polling helper (`3ba9029`, parent
of `e334f79`), holding the CLI, timing code, fixture and command constant:

| Arm | Rust CLI | Bluetooth helper |
|---|---|---|
| event-driven | current commit (contains `38f1f91`) | current `macos/` |
| polling | current commit, unchanged | `3ba9029` |

The current helper also has later write-deadline hardening (`9c12414`) and instrumentation
(`e1c6f7c`, `38f1f91`), so this measures the cumulative improvement. Build both bundles and swap the
old helper in, signing the nested binary and then the bundle; the equal unsigned CLI payload is the
comparison, not a bundle hash. A timing attempt that fails before a valid `upload timing` line
contributes no phase metric: stop, do not retry, and record only the last safe progress stage, a
failure category (`helper`, `device`, `open`, `auth`, `capabilities`, `setup`, `data`, `completion`),
whether a JSON result and any timing line exist. Never copy raw stderr, the error sentence, an address,
a credential path or a log into a report.

```sh
scripts/music-verify.sh fixture
HUABRIDGE_UPLOAD_TIMING=1 \
  "$BENCH/HuaBridge-event-driven.app/Contents/MacOS/huabridge-cli" music upload \
  "$BENCH/fixtures/fit4-time-a.mp3" --title "Timing sample" --artist "Synthetic" \
  --device AA:BB:CC:DD:EE:FF --confirm-upload --json > "$RUNS/event-driven.json"
# repeat with the polling bundle and fit4-time-b.mp3
scripts/music-verify.sh summary "$RUNS"/*.log
```

The fixture is two byte-identical 55 s mono MP3s at 128 kbps (about 860 KiB) with distinct equal-length
names, so rounds, frames, bytes and hashes stay equal and the watch does not refuse a duplicate name.
Use only `HUABRIDGE_UPLOAD_TIMING=1` (a trace or stall switch changes the measurement), the same
fixture, title/artist, CLI and device, default account submission, and one attempt per arm. Run the
event-driven arm first; reverse the order for an approved second pair.

`summary` keeps only the allowlisted fields, rebuilt in a fixed order: upload `conn outcome data_ms
rounds frames bytes rate_kib_s chunk_send_total_ms chunk_send_max_ms gap_total_ms gap_max_ms gaps
final_wait_ms local_residual_ms unit_size req_bytes_min req_bytes_max writes metadata_ms
metadata_wait_budget_ms metadata_waited_ms`; write `helper_samples
helper_command_total_ms helper_command_max_ms helper_fragment_total_ms helper_fragments rust_writes
rust_ok rust_failed rust_ok_await_total_ms rust_ok_await_max_ms`. Unknown fields are counted on stderr
only. `scripts/music-verify.sh selftest` proves the parser. Expect one upload line per arm and one
write line only for the event-driven helper.

Read the fields as: `data_ms` first `28/05` to the watch's `28/07` (setup, ack and `25/09` wait are
outside); `rounds`/`frames`/`bytes` for `28/05` requests, `28/06` messages and file bytes;
`rate_kib_s = bytes / data_ms` (binary KiB/s); `chunk_send_*` for Rust `channel.send` awaits (seal,
framing, helper result and stdio, not radio time); `gap_*` for the wait between the last `28/06` and
the next `28/05`; `final_wait_ms` for the last `28/06` to `28/07`; `local_residual_ms` for the
unattributed remainder; `unit_size`/`req_bytes_*` for the watch's request unit. Compare `data_ms` and
`rate` first, then the `chunk_send_total` share, then `gap_total`, then residual. Use the helper line
only when `helper_samples == rust_ok`. Do not infer radio throughput or compare with historical
running averages; simulator numbers validate accounting only. If the arms differ by under about 10 %
or only one repetition was run, report inconclusive.

One sanitized row per run (raw logs stay local): `utc_date commit arm helper_sha256_12 order
conditions fixture_bytes fixture_sha256_12 data_ms rate_kib_s chunk_send_total_ms gap_total_ms
final_wait_ms local_residual_ms rounds frames unit_size req_bytes_min req_bytes_max connections
outcome metadata_sent json_elapsed_ms helper_samples helper_command_total_ms helper_fragment_total_ms
rust_ok rust_ok_await_total_ms`. Use `-` for helper fields on polling. `json_elapsed_ms` is end-to-end
and not comparable with `data_ms`; `metadata_sent=false` includes the post-completion wait (3 s
unless `HUABRIDGE_UPLOAD_METADATA_WAIT_MS` overrides it). Never include an
address, account, PIN, token, session key, credential path, raw log, real file name, provider link,
video id, track title, serial or health value.

### Provider smokes

Both are UI/backend smokes, not benchmarks: spotDL (or the Apple page) reads public metadata, the
YouTube runner downloads the match, the library stores it, and the ordinary upload sends it. They need
the coordinator and user present, provider-network and watch-upload authorization, a live build
(`HUABRIDGE_DESKTOP_DEMO` unset, no `?mock=`), the notice accepted (only `{"consent":true}` stored),
the user's tools shown by the panel, one public link, one **lawful sample** (public domain or a
suitable CC licence; a listing grants no download rights), music capabilities read with MP3 advertised
and room for one short track, and no running sync/upload/delete. Type the link into the UI only; keep
it out of terminals, logs, screenshots, commits and issues.

| Stage | Action and pass evidence |
|---|---|
| 0 Build | Start live; confirm the real watch, not `SIM Fit 4`. |
| 1 Notice | Music → source tab; read/accept; reopen. Notice appears before any request and stays accepted. |
| 2 Tools | Read the tools; install manually if missing; Check again. Missing tool starts no process. |
| 3 Read/resolve | Paste the canonical public link; Load. Public list returns; invalid/private/short links refused. |
| 4 Review/match | Compare source title/duration with YouTube. Intended recording, mismatches unchecked, no-match disabled. |
| 5 Download | Select one, confirm, watch progress/cancel. The row completes; per-row failure is not retried; no source audio. |
| 6 Library | Transfers → On this Mac. Source metadata, playlist title, real MP3 size; for Spotify a `Spotify → YouTube` badge. |
| 7 Send | Send to watch, read the confirmation, confirm. One connection; progress; result; `metadataSent` recorded. |
| 8 Watch | Open Music on the watch; Sync now; On watch. The track is listed and the count increased. |
| 9 Dedup (optional) | Resolve the link again. The existing row is marked; no second download. |
| 10 Privacy | Inspect diagnostics/trace. Counts, durations, sizes, stages and booleans only. |

Apple Music adds: accept its own notice; step 3 also checks `/library/` and other pages are refused
and that page/match counts progress; step 4 checks high/low badges and that low-confidence rows are
unchecked by default; a truncation notice means record reported/parsed counts rather than assuming
truncation. Failure triage for both: notice → accept and retry once; missing tool → install manually,
Check again; invalid/link kind → use one canonical public link; spotDL credentials rejected → update
spotDL outside the app; sign-in wall, no match or duration warning → stop and choose another lawful
sample; download/upload failure → record the stage and stop, no retry loop and no URL in the report;
`metadataSent=false` means the upload succeeded under the watch's own name, so do not claim
title/artist.

A duration difference over 10 s or 10 % is a warning, not proof. The download is a lossy MP3
re-encode from YouTube. Library metadata stays local; do not paste it into a report. On watch is
stale until Sync now. Cleanup belongs to the person running the check: decide with the device owner
whether to delete the watch track (live `music delete` is **NOT YET VERIFIED** and is another approved
write), delete the local row if the sample should not stay, and keep the consent flag unless asked.
Do not unpair, reset, switch accounts or change Bluetooth permissions; if phone Bluetooth was
disabled for timing, re-enable it and ask the user to confirm Huawei Health reconnects.

Offline validation performed: `scripts/music-verify.sh selftest` passes (fake address/token/account
fields omitted, malformed values rejected, unknown fields counted only); the fixture pair is 880,640
bytes with one SHA-256; simulator uploads of both names produced one complete timing line each and
validated plumbing only; `cargo test -p huabridge-cli --test cli_sim
music_upload_prints_a_bounded_timing_summary` passes; helper `3ba9029` builds and both bundles pass
`codesign --verify --deep --strict` and answer `hello` with protocol version 1. No successful live
timing pair or provider smoke is recorded here; outcomes belong in the coordinator's report.
