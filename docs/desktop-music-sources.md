# Desktop music sources and the transfer queue

How the Music screen is split, how a provider connector plugs in without inventing a second upload
path, and which watch limits every source has to respect. The wire protocol and the one-file upload
are in [`data/music-upload.md`](data/music-upload.md); the read side is in
[`data/other.md`](data/other.md), "Music — `25`".

## Screen structure

`apps/desktop/ui/src/screens/Music.tsx` is the route entry. It keeps the header and the read-state
logic from the old one-panel screen, and renders:

- a header with the title, `Music stored on your watch`, a summary built from the snapshot (track
  count of the maximum, playlists, free space, advertised formats) and the existing read timestamp;
- the existing stale, unsupported, failed-read and partial-library notices above the tabs;
- seven tabs: **On watch**, **Files**, **Pocket Casts**, **YouTube & Music**, **Spotify**, **Apple
  Music** and **Transfers**.

The tab is URL state: `?tab=files`, `?tab=pocket-casts`, `?tab=youtube`, `?tab=spotify`,
`?tab=apple-music` and `?tab=transfers`; the default On watch tab carries no parameter (`?tab=watch`
and `?tab=library` are accepted aliases). An unknown value falls back to On watch rather than an
empty screen.

The Add music tab and its left source rail were removed. Every source is a top-level tab, and the
registry's one-line note is the subtitle of its panel. Old links still work: `?tab=add&source=X`
opens tab X (`files` when X is missing or unknown) and the screen immediately rewrites the URL with
`replace: true` so the removed parameters do not stay in history. `screens/music/tab-state.ts` holds
that mapping.

The tabs are a real tablist (`role="tablist"`, `role="tab"`, `role="tabpanel"`), with a roving
tabindex and Arrow/Home/End movement. The movement helpers still skip a `disabled` option, but no
Music tab is disabled today. `screens/music/Tabs.tsx` holds the control;
`screens/music/tab-state.ts` holds the URL mapping and the keyboard movement as pure functions.
Every panel element stays in the DOM so each tab's `aria-controls` target exists; a panel's content
mounts on first visit and stays mounted but hidden, so a chosen file or a resolved playlist survives
a tab switch without starting another tab's queries on first open.

### Dropping a link

`MusicLinkDrop` wraps the Music route only. A drag shows one neutral hint. A drop reads exactly one
URI from `text/uri-list` (comment lines ignored) or one whitespace-free `text/plain` value; it never
parses HTML, never imports files, and refuses more than one link. The existing provider validators
route the URL to YouTube & Music, Spotify or Apple Music, switch to that tab with `replace: true`
(other query parameters and every panel's draft stay put), clear that field's stale validation,
retain any already loaded result, and prefill and focus the field. No playlist read or download
starts until the user chooses **Load**.

A drop is consumed once. If that panel is already reading or downloading, the drop is refused and
never replayed, so an old async result cannot appear beside a new URL. Portaled dialogs sit outside
the wrapper's DOM, so a drop on an overlay is refused instead of bypassing the dialog. A window-level
guard in the shell prevents WKWebView's default navigation for an unhandled external drop without
stopping propagation; text dropped into an ordinary editable field is left native. Every other
screen keeps its route. See [`desktop-drag-drop.md`](desktop-drag-drop.md) for the native setting
and the packaged Safari, Chrome and Files picker smoke test.

### The automatic On watch read

Each visit to **On watch** arms exactly one automatic music read. It runs through the shell's
ordinary music-only sync as a background run (`openSync(["music"], { background: true })`): the
same one-operation guard, progress events, history and final refresh as **Sync now**, but no
progress dialog. The top bar's pill and Cancel control carry the run while the saved list stays
visible with a small *Refreshing from watch…* line. The header also keeps a manual **Refresh**
control that starts the same music-only read with the normal dialog.

The visit read happens when either condition holds:

- the newest successful-read evidence is **strictly older than 15 minutes**. The evidence is the
  newer of the snapshot's `readAt` and the music area's `lastOkAt`; missing, empty or unparseable
  timestamps are ignored, and no evidence at all counts as stale. Exactly 15 minutes is still
  fresh; one millisecond more is stale.
- an upload or delete marker exists that a later successful music read has not reflected yet
  (`lib/music-refresh.ts`), whatever the timestamps say.

It never starts when no live watch is selected and paired, the simulator/demo source is off, the
music area is known to be unsupported, any sync, upload, delete or startup check owns the watch, or
the saved snapshot has not loaded. Pairing is not in that list because it runs on Connect, where the
Music screen is unmounted. A busy watch defers the visit's one attempt; it is made once when
the operation finishes, and if that operation was the music read the deferral is simply satisfied.
Leaving the tab ends the visit, and a different watch or data source resets it, so a return is a new
visit with one fresh attempt.

While the automatic read runs, the saved list stays on screen with a small *Refreshing from watch…*
status. A failure keeps that list and the existing stale warning (`The last music read failed…`)
and does not retry; only another visit or the manual control asks again. `screens/music/auto-read.ts`
holds the rule and the visit hook. The mock-only `?music=stale` switch moves its fixed clock twenty
minutes forward (combine with `?mock=slow`) so the inline status can be screenshotted.

Spotify is an available tab. It resolves a public Spotify link with the user's own spotDL and
downloads the matched YouTube audio through the existing runner; its design, notice and limits are
in [`desktop-spotify-source.md`](desktop-spotify-source.md). `?tab=spotify` opens it, and the mock's
`?spotify=` screenshot states select it (`library` selects Transfers instead).

Apple Music is an available tab. It reads a public `music.apple.com` playlist or album page, matches
each track on YouTube with the user's own `yt-dlp`, and downloads the chosen match through the same
runner. Apple Music subscription audio is DRM-protected and out of scope; its design, notice,
truncation finding and limits are in
[`desktop-apple-music-source.md`](desktop-apple-music-source.md). `?tab=apple-music` opens it, and
the mock's `?apple=` screenshot states select it (`library` selects Transfers instead).

A Spotify read is not silent. While `spotdl save --preload` runs, the Rust side scans its stdout and
stderr line by line and emits `spotify-resolve-progress` with a phase (`starting`, `readingList`,
`matching`, `done`) and two integers: songs finished and songs in the list. The parser reads
spotDL's INFO markers (`Processing query:`, `Found N songs in …`, `Found url for …`,
`Could not find a match for …`, `Saved N song(s) to …`) and drops the rest of each line, so no song
name, artist, URL, Spotify id or path leaves the process reader. The panel shows a spinner,
*Reading the playlist from Spotify…* and then *Matching songs on YouTube Music: 23 of 80* with a
progress bar, the elapsed time, and the always-visible hint *Long playlists can take a few minutes.*
If those counts never arrive (a spotDL version change, a wrapped line), the message stays
indeterminate with the same elapsed time; the panel never looks frozen. The mock's
`?spotify=reading` state holds *Matching 23 of 80* for a deterministic screenshot. A resolve has no
cancel control: spotDL runs to completion or the 10-minute timeout.

Each tab icon is decorative (`aria-hidden`) and the label stays text. Files uses the Tabler folder
outline, On watch `device-watch`, Transfers `arrows-exchange`; YouTube & Music and Spotify use the
Tabler brand outlines, Apple Music the Simple Icons mark and Pocket Casts the Simple Icons mark. The
YouTube tab keeps the id `youtube` and every URL (`?tab=youtube`); only its visible label changed.
`screens/music/MusicTabIcon.tsx` holds the geometry and `components/TABLER_ICONS_LICENSE.md` the
licences.

When an upload is running or waiting in the current scope, a compact one-line status under the tabs
says `Sending 1 of 2 · 40%`, `Downloading the episode` or `2 uploads waiting`, links to Transfers,
and is an `aria-live="polite"` status. It is hidden on the Transfers tab itself, where the queue
already shows the same progress. The Transfers tab label still adds the running-plus-waiting count
(`Transfers · 2`).

`?mock=normal|empty|error|loading|slow` continues to work for every tab: the mock data source is
selected before the screen renders, and no tab introduces a separate data path. `?mock=normal`
also remembers a delete in its in-memory library, so On watch can be exercised end to end without
a watch. The YouTube screenshot states (`?youtube=notice|missing-yt-dlp|missing-ffmpeg|playlist|
downloading|single|mix|send`) select the YouTube & Music tab, except `send`, whose dialog now lives
on Transfers and therefore selects that tab. `single` shows a one-item video result and `mix` a
generated list with its note. `?mock=normal&queue=active` seeds a running and a waiting mock job for
the Transfers screenshots; the seeded job never finishes and the parameter is inert in a Tauri
build.

### Modules

| Path | Role |
|---|---|
| `screens/Music.tsx` | Route entry: queries, read-state computation, header, notices, tabs, upload wrappers, status line |
| `screens/music/MusicLinkDrop.tsx` | Drop-anywhere surface: hint, feedback, tab routing and dialog-portal refusal |
| `screens/music/link-drop.ts` | Pure DataTransfer parser plus the once-per-drop panel consumer and deferred focus |
| `lib/drop-navigation.ts` | Shell-level `dragover`/`drop` default guard; leaves editable text drops native |
| `screens/music/auto-read.ts` | The 15-minute/upload-marker rule and the one-read-per-visit hook |
| `screens/music/MusicLibrary.tsx` | On watch: Storage and formats, Playlists, Tracks, every empty/stale state, row selection and the delete flow; exports `formatSpace` |
| `screens/music/MusicDeleteDialog.tsx` | The delete confirmation: what will be removed, the undo warning and the destructive action |
| `screens/music/FilesSource.tsx` | The Files tab (pick, metadata, checks, estimate, confirmation) |
| `screens/music/PocketCastsSource.tsx` | Consent, sign-in, Up Next / New releases / Podcasts, multi-select and the confirmed batch |
| `screens/music/YoutubeSource.tsx` | The YouTube & Music tab: notice, tools, playlist/mix/video, download (design: [`desktop-youtube-source.md`](desktop-youtube-source.md)) |
| `screens/music/SpotifySource.tsx` | The Spotify tab: notice, tools, link, matches, download (design: [`desktop-spotify-source.md`](desktop-spotify-source.md)) |
| `screens/music/spotify/logic.ts` | Spotify URL rules, selection math, request shape (pure) |
| `screens/music/spotify/TrackSection.tsx` | The resolved Spotify rows, match/duration warnings and download bar |
| `screens/music/spotify/ToolStatusCard.tsx` | spotDL, yt-dlp and ffmpeg status card |
| `screens/music/AppleMusicSource.tsx` | The Apple Music tab: notice, tools, link, matches, download (design: [`desktop-apple-music-source.md`](desktop-apple-music-source.md)) |
| `screens/music/appleMusic/logic.ts` | Apple Music URL rules, confidence selection, read status, request shape (pure) |
| `screens/music/appleMusic/TrackSection.tsx` | The resolved Apple Music rows, match/channel/confidence warnings and download bar |
| `screens/music/appleMusic/ResolveStatus.tsx` | The Apple Music page/matching progress line |
| `screens/music/Transfers.tsx` | The Transfers tab: the shared queue, then the YouTube library on this Mac |
| `screens/music/TransferQueue.tsx` | The queue panel: waiting estimate, running progress, result, failure, cancellation |
| `screens/music/UploadStatus.tsx` | The compact one-line upload status under the tabs |
| `screens/music/UploadDialog.tsx` | The one confirmation dialog, for one file or a provider batch |
| `screens/music/sources.tsx` | `MusicSource` registry (labels, states, one-line notes) |
| `screens/music/tab-state.ts` | Tab type, URL mapping, legacy `?tab=add` rewrite, roving-tabindex movement |
| `screens/music/Tabs.tsx` | The accessible tablist and panel shells |
| `screens/music/MusicTabIcon.tsx` | Decorative per-tab icons and their attribution |
| `screens/music/library-upload.ts` | YouTube's confirmed library upload wrapper |
| `lib/music-queue.ts` | The app-wide queue singleton, its scope key and the React binding |
| `lib/music-manage.ts` | The in-flight delete flag the shell and the source tabs use as a watch-write busy signal |
| `lib/music-sources.ts` | Provider types, `checkTrackFit`, `estimateTransferSeconds`, `extensionOf` |
| `lib/transfer-queue.ts` | The sequential queue class, independent of React and the DOM |

## On watch management

The On watch tab can delete stored tracks and playlists. It is a write like an upload, so it obeys
the same one-connection rule and the same confirmation contract.

- **Selection.** Every track row and playlist row has a checkbox, and each table has a select-all
  whose mixed state is visible. Selection is disabled unless the snapshot came from a successful
  music read and is complete (`incomplete`/`showing part of the library` is false): a partial or
  failed list must never be the basis of a delete. A row without a watch id cannot be selected,
  because the command has nothing to send for it.
- **What the ids are.** A track's `index` from `25/05` tag `04` is its music id; a playlist's `id`
  from `25/06` tag `03` is the playlist id. The DTO carries both.
- **One confirmation.** `MusicDeleteDialog` lists the checked tracks by title/file and the checked
  playlists by name, says the delete cannot be undone and that the watch connection takes a moment,
  and notes that deleting a playlist keeps its songs on the watch (Gadgetbridge's operation `1`
  removes only the playlist). Its destructive button reads `Delete N items` and is the only place
  `confirmed: true` is set. Cancelling sends nothing.
- **Progress and result.** While the command runs the bar says `Deleting N items…` and the button is
  disabled. A success notice names the acknowledged counts; a failure shows the watch's message and
  leaves the list unchanged, with `StalePairingNotice` when the saved pairing was rejected.
- **No second connection.** The command opens one session with `Intent::MusicManage`, sends one
  operation `4` for every selected song and one operation `1` per playlist, for at most 10 s per
  reply, and closes the link. It never re-reads the library. The screen removes the acknowledged
  rows from its cached snapshot and keeps the "changed after the last read" marker, including the
  acknowledged ids, so a refetch of the unchanged cache cannot bring the rows back and the next
  `Sync now` is the authoritative read. A partial batch reports what was already deleted and stops
  at the first refusal; nothing is retried.
- **One operation at a time.** The Rust command claims the same watch-operation slot as a sync or
  an upload (kind `Manage`), so a sync or upload running already refuses the delete and the delete
  refuses both. The webview exposes the in-flight delete as `manageBusy` in `AppActions`; `Sync now`
  is disabled and every source tab's upload controls wait while it is set.

`?mock=normal` supports the whole flow against its in-memory library. Live behaviour is **NOT YET
VERIFIED** on the Fit 4: availability follows `25/04` like Gadgetbridge's music-management screen,
and the request echo, success code and on-watch result are unobserved (`docs/data/other.md`,
"Music operations").

## Source registry and states

A source is one `MusicSource` in `MUSIC_SOURCES`:

```ts
type MusicSourceStatus = "available" | "coming-later";

interface MusicSource {
  id: "files" | "pocket-casts" | "spotify" | "apple-music" | "youtube";
  label: string;
  status: MusicSourceStatus;
  badge?: string;          // "Coming later"
  note: string;            // the panel subtitle
}

interface MusicSourceProps {
  library: MusicLibrary;
  unsupported: boolean;    // the last sync skipped music
  syncBusy: boolean;       // the shell's sync or a music delete owns the connection
  note: string;            // the panel subtitle from the registry
  uploadMusic: UploadMusicFn;      // the existing single-file command
  enqueue: (jobs: TransferJob[]) => void;
}
```

Files, Pocket Casts, YouTube & Music, Spotify and Apple Music are `available` top-level tabs. One
YouTube entry covers `youtube.com`, `youtu.be` and `music.youtube.com` playlist, mix and video
links: the app runs the user's own `yt-dlp`, so the "no official download API" objection does not
apply. Its design, notice and limits are in
[`desktop-youtube-source.md`](desktop-youtube-source.md). Spotify has its own entry: the app runs
the user's own spotDL to resolve a public link to YouTube matches and downloads the audio through
that same `yt-dlp` runner. Its design, notice and limits are in
[`desktop-spotify-source.md`](desktop-spotify-source.md). Apple Music has its own entry: the app
reads the public Apple Music page and searches YouTube for each track with the same runner; Apple
Music subscription audio is DRM-protected and never downloaded. Its design is in
[`desktop-apple-music-source.md`](desktop-apple-music-source.md). Tabs change the URL with
`replace: true`, so Back does not walk through every tab click.

## Provider seam (Pocket Casts)

`lib/music-sources.ts` defines the shapes a connector fills. Nothing here performs I/O.

```ts
interface ProviderAccount { signedIn: boolean; displayName?: string }

interface ProviderItem {
  id: string;              // stable provider ID; also the transfer job ID
  title: string;
  artist: string;          // artist, show or channel; the watch stores this as the artist
  durationSeconds?: number;
  sizeBytes?: number;      // missing until the audio is fetched
  format?: string;         // lower-case extension, e.g. "mp3"
  publishedAt?: string;
}

checkTrackFit(item, library): { ok: boolean; reasons: TrackFitReason[] }
estimateTransferSeconds(bytes, bytesPerSecond?): number
```

A connector should:

1. ask the Rust provider module for the account state and the item list (sign-in and network work
   stay out of the webview);
2. render a checkbox list of items with title, show, duration, size and `checkTrackFit` reasons;
3. download the selected audio through the same Rust module to a temporary file;
4. open `UploadDialog` with the whole checked batch — one confirmation per batch is the contract;
5. build one `TransferJob` per item and call `enqueue(jobs)`.

A job's `run` must call the `uploadMusic` prop it was given, never `dataSource.uploadMusic`
directly. That wrapper is what keeps `withWatchWrite` and the upload marker working. The queue then
runs the jobs one at a time, so a batch is a series of ordinary one-file uploads, not a new protocol.
Add music used to stamp every job with the current watch/data-source scope. The Music screen keeps
that rule: the source tabs and Transfers share one `enqueue` wrapper, so a connector must not build
its own upload loop around the queue.

The job ID must be unique per queued item: the queue ignores a duplicate ID, which is what makes a
double click harmless. Pocket Casts adds a per-batch counter to `pocket-casts-<episode>-<n>`, so
selecting the same episode again after a finished batch is not silently ignored.

### Backend seam

`upload_music` takes the file's bytes through the Tauri IPC call, which is fine for a hand-picked
file. Pocket Casts adds `upload_provider_episode`: it claims the watch-operation lease **before** the
download, downloads the publisher enclosure to a temporary file under the app data directory, checks
the real size against the watch, reads the file and calls the same Rust upload body as `upload_music`
(`perform_music_upload` in `src-tauri/src/lib.rs`). The UI only chooses the source; both paths emit
the same `MusicUploadProgress` events and return the same `MusicUploadResult`.

## Pocket Casts (proof of concept)

Pocket Casts has no official public API. This build uses the community-documented web-player
endpoints and accepts their two field spellings. The module is
`apps/desktop/src-tauri/src/providers/` (`mod.rs`, `pocketcasts.rs`, `download.rs`, `store.rs`,
`demo.rs`).

### Endpoints and field sources

| Request | Response used here | Source of the field names |
|---|---|---|
| `POST https://api.pocketcasts.com/user/login` with `{email, password, scope: "webplayer"}` | `token` (only field read) | `madisonrickert/pocketcasts-api` (`src/client.ts`, `src/types.ts`), `essoen/PocketCasts-mcp` (`src/api-client.ts`) |
| `POST https://api.pocketcasts.com/user/podcast/list` with `{v: 1}` | `podcasts[]`: `uuid`, `title`, `author` | `essoen/PocketCasts-mcp`, `music-assistant/server` (`pocketcasts/api_client.py`) |
| `POST https://api.pocketcasts.com/user/new_releases` | `episodes[]`: `uuid`, `title`, `url`, `podcastUuid`/`podcast_uuid`, `podcastTitle`/`podcast_title`, `duration`, `fileType`/`file_type`, `fileSize`/`file_size`, `published`/`published_at` | `madisonrickert/pocketcasts-api` (accepts both spellings), `music-assistant/server` |
| `POST https://api.pocketcasts.com/up_next/list` | `episodes` as an array **or** a uuid-keyed object; each entry's `podcast` is a show UUID string, alongside `uuid`, `title`, `url`, `published` | `music-assistant/server` (`get_up_next_episodes`, `_get_special_folder_episodes`), `Automattic/pocket-casts-android` (`UpNextSyncResponse.Episode`) |
| `GET https://podcast-api.pocketcasts.com/podcast/full/<uuid>` (no token) | `podcast.title` and `podcast.episodes[]` in snake_case (`file_type`, `file_size`, `published`, `url`, `duration`) | `music-assistant/server` (`get_podcast`, `get_podcast_episodes`) |

Authenticated requests send `Authorization: Bearer <token>` and `Content-Type: application/json`.
The publisher enclosure is `url`; it is a normal public HTTP(S) file and redirects are followed.

Parsing is deliberately tolerant: the camelCase and snake_case episode keys are both accepted, an
Up Next object is normalised to a list, a missing size/duration/date becomes `None`, and an episode
without a `uuid` is skipped rather than failing the whole listing. New releases reports the show as
`podcastUuid`/`podcast_uuid` (or a nested `podcast` object); Up Next uses a bare `podcast` string
holding the same UUID. That string is accepted only when it is a canonical UUID, so a title, slug or
URL in that slot cannot become artwork or an archive id. A row with no usable show UUID keeps
`imageUrl: null` and the tab-icon fallback; no best-effort per-row lookup is made. A podcast id is
filtered to `[A-Za-z0-9-]` before it is put in the cache path. Every field the reader depends on is
listed above; a response that disagrees with this table is an API change, not a parser bug to paper
over.

The format comes from `fileType`/`file_type` (`audio/mpeg` → `mp3`, `audio/mp4`/`x-m4a` → `m4a`,
`audio/aac` → `aac`, `audio/wav` → `wav`, `audio/flac` → `flac`, `audio/ogg` → `ogg`,
`audio/opus` → `opus`, `audio/amr` → `amr`). A `video/*` type yields no audio format and is refused.
When the MIME type is absent the URL's extension is used, limited to the watch's known audio
extensions. The UI shows the same name in the dialog (`providerFileName`); the Rust
`episode_file_name` is authoritative for `28/02`: non-ASCII letters are folded, other characters
become spaces, and the stem is capped at 120 characters.

### Commands

| Command | What it does |
|---|---|
| `provider_status(provider)` | `{provider, label, available, demo, consentAccepted, signedIn, displayName, note}`. No request, never a token. |
| `provider_accept_notice(provider)` | Stores the one-time network consent. |
| `pocketcasts_sign_in(email, password)` | Signs in and stores only the token. Refuses before consent and in demo mode. |
| `provider_sign_out(provider)` | Clears the token, keeps the consent. |
| `provider_subscriptions(provider)` | Subscribed podcasts as provider rows (`artist` = author). |
| `provider_podcast_episodes(provider, podcastId)` | One show's episodes from the cache host. |
| `provider_new_releases(provider)` / `provider_up_next(provider)` | The two mixed episode lists. |
| `provider_playlists(provider)` | Manual and smart playlists as `{id, title, kind, episodeCount, ignoredRules}`. |
| `provider_playlist_episodes(provider, playlistId)` | One playlist's episodes; a smart playlist's rules are evaluated at read time. |
| `provider_archive_episodes(provider, items, archive)` | Archives (`true`) or restores (`false`) episodes in the account. Never touches the watch. |
| `upload_provider_episode(request)` | Downloads one enclosure, validates it, and runs the ordinary watch upload. |

`ProviderItem` is
`{id, title, artist, url, durationSeconds, sizeBytes, format, publishedAt, imageUrl, podcastId}`.
`url` is public feed data, used only for the download and never shown or logged. `podcastId` is the
show the episode belongs to and is what the archive command needs. `imageUrl` is a validated public
cover URL on the provider's image host, or `null`; the UI renders it at 40 px and falls back to the
source's tab icon.

### Playlists and archive

The panel's fourth list view, **Playlists**, shows a manual or smart playlist and then its episodes
with the same checkbox, fit and confirmation flow as every other list.

- `POST /user/playlist/list` is tried as JSON first. The JSON shape is the account's
  `FilterListResponse` (`automattic/pocket-casts-android`, `SyncService.kt`). A manual playlist's
  episodes are not in that shape, so when a manual playlist has no `episodeUuids` the client repeats
  the same path with `Content-Type: application/octet-stream` and a hand-written protobuf
  `UserPlaylistListRequest{1:string v, 2:string m}` (constants `SYNC_API_VERSION`/`SYNC_API_MODEL`).
  The response is `UserPlaylistListResponse`; `PlaylistSyncResponse` fields and the nested
  `SyncPlaylistEpisode` are decoded by a small varint/length-delimited reader with no new
  dependency. Deleted playlists are skipped. The version and model values need live confirmation.
- A manual playlist uses the entry's own title and URL and fills missing duration, size, format and
  artwork from the public feed of the same podcast. Its order follows `episodeOrder` (the account's
  drag order).
- A smart playlist's podcasts are `allPodcasts ? subscriptions : podcastUuids`. Each podcast is read
  once per refresh: `POST /user/podcast/episodes {uuid}` for `playingStatus` (1 unplayed, 2 in
  progress, 3 played), `isDeleted` (archived) and `starred`, and the public feed for metadata and
  `file_type`. At most four requests are in flight. The rules are the status set, `starred`,
  `audioVideo` (0 all, 1 audio, 2 video), `filterHours` (release window; 0 any),
  `filterDuration` with `longerThan`/`shorterThan` minutes, and archived exclusion unless
  `showArchived`. `downloaded`/`notDownloaded`/`downloading` are phone-local and are ignored; the
  row's `ignoredRules` flag makes the panel say "Download rules are ignored". Sorting follows
  `sortType` 0 newest, 1 oldest, 2 shortest, 3 longest.
- Archiving uses `POST /sync/update_episodes_archive` with
  `{episodes:[{uuid, podcast}], archive}` (the shape from `music-assistant/server`'s
  `archive_episode`). The panel asks first, then shows a notice with **Undo**, which calls the same
  command with `archive:false` and invalidates the Pocket Casts list queries. Archiving needs
  `podcastId` on every row; a row without one is refused instead of guessed.
- The podcast cache route `GET /podcast/full/<uuid>` now answers `302` to
  `podcasts.pocketcasts.com/<uuid>/episodes_full_<n>.json`, which sends `content-encoding: gzip`
  even without `Accept-Encoding`. The workspace `reqwest` enables `gzip`; without that feature every
  show's episode list looked like unreadable JSON.

A read-only developer probe of the live playlist endpoints reads the app's saved token and prints
only counts (no titles, ids, e-mail or token):

```sh
HUABRIDGE_TRACE=1 cargo run -p huabridge-desktop --example pocketcasts-probe
```

It needs an existing `~/.config/huabridge/providers/pocketcasts.json`; `HUABRIDGE_PROVIDERS_DIR`
selects a different directory. It never signs in, changes a playlist, archives an episode, or opens
a watch connection.

### Tab lifecycle and refresh

The Pocket Casts panel stays mounted after its first visit, like every Music tab, so a checked
episode, the open show and the scroll position survive a look at another tab. `Music.tsx` passes the
tab's active state to `PocketCastsSource`; only the list the visible panel is showing (Up Next, New
releases, Podcasts, or the open show's episodes) has an enabled query. The account-status query is
gated the same way, so a hidden tab answers no broad invalidation, starts no list request, polls
nothing and makes no focus-triggered request.

The first visit with a saved login reads the current list. A later visit reuses the cached list while
it is younger than `POCKET_CASTS_LIST_STALE_MS` (30 seconds), so quickly switching tabs is free; after
that window, becoming active refreshes only the current list. The visible **Refresh** button has the
accessible name `Refresh this Pocket Casts list` and calls `refetch({cancelRefetch: false})`, which
bypasses the stale window and keeps one manual refresh in flight across a list switch instead of
restarting it.

A failed refresh keeps the rows already on screen, keeps the checked ids and shows `The Pocket Casts
list could not be refreshed` with a Retry action. The one exception is an expired session (`Sign in to
Pocket Casts again.`): the panel follows the existing sign-in flow, hides the rows and disables Add
until the account is restored. Selection is pruned only when a list update succeeds: an episode that
disappears is forgotten, so if it later returns it is not silently checked again. A transient error
does not prune the old data or selection.

If a successful update changes the batch under an open confirmation, or the tab is hidden, the
confirmation is cleared. The dialog shows only a batch whose signature matches the rows currently
checked, so returning to the tab cannot pop the old dialog back open and confirmation can never send
an unreviewed or stale batch.

### Consent, account and storage

- Before the first request the panel shows a one-time notice naming `api.pocketcasts.com`,
  `podcast-api.pocketcasts.com` and the publisher servers, and stating that the e-mail and password
  are sent to Pocket Casts and that a download tells the publisher this Mac's address. The Rust
  commands refuse every network operation until the consent is stored, so the UI gate is not the
  only check.
- The consent and the session token live in `~/.config/huabridge/providers/pocketcasts.json`
  (mode 0600 in a 0700 directory), written atomically like `credentials.json`:
  `{"token":"…","consent":true}`. `HUABRIDGE_PROVIDERS_DIR` overrides the directory for tests.
- The e-mail, password and any account name are never stored. The password uses uncontrolled inputs
  and is cleared before the request is awaited. The token is never returned to the webview, put in
  a URL or written to a trace.
- A 401/403 on any request clears the token (keeping consent) and returns exactly
  `Sign in to Pocket Casts again.`; the panel then shows the sign-in form again.
- Trace output (`HUABRIDGE_TRACE=1`) names only the endpoint path, the HTTP status and top-level
  JSON key names. Publisher URLs, credentials and response values are not logged.
- Accounts created with Google or Apple sign-in have no Pocket Casts password. The panel says so in
  its help text, and the provider's refusal message repeats it; there is no password to try.

### Download and watch limits

- The operation lease is claimed **before** the first publisher byte. While the file is arriving a
  sync is refused with `UploadAlreadyRunning`, so the later Bluetooth upload can never race a sync
  for the watch.
- The size cap is `min(watch free space, 128 MiB)`. The watch's `25/04` tag `02` is megabytes, so it
  is scaled to bytes. A listing size above the cap is refused before the request; a stream that
  crosses it is aborted mid-download.
- The extension is checked against the cached `25/04` bitmap before the request (via
  `music_upload_problem` with size 0, which also catches an unread music area and a full track list),
  and the real downloaded size is checked again before the upload.
- The temporary file lives under `<app data>/provider-cache/`, is created in a 0700 directory and is
  deleted by a drop guard on success, refusal, HTTP failure and a partial download. The bytes are
  then read into memory and handed to the same `perform_music_upload` as Files; there is no second
  upload path and no retry.
- The upload keeps the watch rules above: format, free space, one connection, the shared transfer estimate and
  one confirmation for the whole checked batch.

### Demo mode

The provider commands answer from `providers/demo.rs` with obviously synthetic shows and episodes
(`1111…` IDs, example show names) and make no request. A demo upload sends a generated one-second
silence WAV (8,044 bytes, 8 kHz mono) to the in-process simulator and labels the panel "Demo mode".
The browser mock (`?mock=normal`) mirrors the same fixtures for the visual check; its
`?provider=consent|signin|in|confirm` state is ignored by a Tauri build.

### Unofficial API risk

The endpoints are reverse-engineered and can change without notice. The failure modes are explicit:
an unexpected status is `Pocket Casts answered HTTP <status> for <path>`, an unreadable body is `This
app could not read the response`, and a rejected session is the sign-in-again sentence. This build
does not scrape HTML, does not retry automatically, and the only Pocket Casts write it sends is an
archive/restore the user confirmed in the Playlists view. It never changes a subscription, played
status or the Up Next queue.

## Watch limits

Every source must pass these checks before it can enqueue:

- **Format**: the extension must be in the `25/04` bitmap: byte 0 `mp3, wav, aac, sbc, msbc, hwa,
  cvsd`; byte 1 `pcm, ape, m4a, flac, opus, ogg, butt`; byte 2 `amr, imy`, stopping at the first
  byte with a clear high bit. A provider that cannot name the format is refused rather than guessed.
- **Free space**: `25/04` tag `02` is **megabytes**, not bytes. An item larger than
  `availableSpaceMb × 1024 × 1024` is refused.
- **Library slots**: when `currentMusicCount`/the read track list reaches `maxMusicCount`, nothing
  more is queued.
- **Unknown size**: if the provider lists metadata before downloading and cannot state a size, the
  item is refused until the download reports one.
- **Unread library**: with no successful music read there are no capabilities, so the screen asks
  for the standard **Sync now** instead of assuming the watch is empty or roomy.

### Transfer time

The desktop estimates use `MUSIC_UPLOAD_BYTES_PER_SECOND = 70 × 1024`: **70 KiB/s**, displayed
as `70 KB/s` to match the live rate display. The default is rounded down from the 71.0 KB/s running
rate reported on the Fit 4 after the macOS helper stopped polling. This is not a timed end-to-end
benchmark. The earlier 17.8 KiB/s result is a historical baseline from the polling helper
([`data/music-upload.md`](data/music-upload.md), "How large a file fits?").

At this planning rate, 880,266 bytes take about 13 seconds and 3.4 MB about 48 seconds, before
connection setup. Pending and running queue estimates use the default; the live speed display
still uses reported progress.

The estimate is not a limit and not a promise. The watch requests every chunk, one connection carries
the transfer, and a dropped link restarts the next attempt from zero. That is why the queue runs one
item at a time and why no source may open a second connection.

Every size the Music screen shows uses `formatBytes` in `data/format.ts` and binary units: `0 B`,
`512 B`, `780 KB`, `3.3 MB`, `1.2 GB`. KB is a rounded integer; MB/GB keep one decimal below 100
and round to an integer at 100 and above. The unit switch uses the raw byte count. An estimate keeps
its `~` prefix, and a single displayed size carries the exact byte count in its `title` attribute.
The `KB/s` speed display is unchanged and already 1024-based.

## Transfer queue

`lib/transfer-queue.ts` is a small external-store class. `lib/music-queue.ts` owns the app's one
instance; the Music screen only renders it.

- `enqueue(jobs)` appends confirmed jobs and starts the first pending one; duplicate IDs are ignored;
- jobs run strictly one at a time and each `run` is called exactly once;
- **a failure stops the batch**: the failed row stays visible and every remaining pending item is
  marked cancelled with “Stopped after a failed upload.” The queue never retries the failed item,
  and it has no timer or reconnect logic, so a stale pairing or a dead link cannot open N more
  connections;
- `cancelPending(scope?)` marks only waiting items as cancelled; the running upload is left to finish
  because the watch owns that connection;
- `cancelPendingOutsideScope(scope, reason)` drops waiting items from another watch after a selection
  change;
- `clearFinished(scope?)` removes done/failed/cancelled rows while running and pending items stay;
- `whenIdle()` resolves when nothing is running or waiting (used by the tests);
- `isBusy()` is true while anything runs or waits, and drives the shell's sync guard.

### Lifetime and scope

The queue lives for the app window, not the Music screen. Navigating away keeps the pending batch,
the running progress and its result; the Rust upload in flight finishes on its own connection. The
Transfers tab subscribes to the singleton and renders the same rows when the user returns, and every
Music tab except Transfers shows the compact status line while the queue has work.

Each job records a scope, `live:<Bluetooth address>` or `demo:<synthetic id>`, the same split as sync
results (`lib/sync-scope.ts`). Transfers, the status line and the tab count display only the current
scope's rows. If the selection changes while items are waiting, the shell cancels those waiting
items with “The selected watch changed before this upload started, so it was cancelled.” A running
item keeps the watch it started with and finishes there; its result is not shown as the new watch's
upload. This is the minimal correct behaviour: no queued job can ever upload to the newly selected
watch, and the shell still knows an operation owns the connection.

### One watch operation at a time

A sync and a music upload must not open two Bluetooth connections. The protection exists on both
sides:

- **UI.** `AppActions` exposes `uploadBusy` next to `syncBusy` and `manageBusy`. The top bar's
  `Sync now`, every screen's `openSync` refresh button and the shell's `openSync` guard are disabled
  while the queue runs or waits or a delete runs. The shell's status slot shows “Uploading music”
  (or “Music queued”), or “Deleting music” while a delete runs, instead of the last sync state, and
  each source tab's confirm button stays disabled while `syncBusy` or `manageBusy`. A second upload
  is allowed to queue because the queue itself is the serialiser.
- **Backend.** `AppState` has one watch-operation slot (`ActiveOperation`, kind `Sync`, `Upload` or
  `Manage`). `begin_sync` still owns the slot for a run and keeps its cancel receiver;
  `upload_music` claims the same slot with `begin_upload` (the Pocket Casts command claims it before
  the publisher download and keeps it through the same upload body), and `delete_music` with
  `begin_manage`; all leases release it on every return path, including a failed connect. The error names the
  operation that already owns the slot: a sync while an upload runs returns
  `CommandError::UploadAlreadyRunning`, an upload while a sync runs returns
  `CommandError::SyncAlreadyRunning`, and either while a delete runs returns
  `CommandError::MusicDeleteAlreadyRunning`. The demo/simulator path takes the same claim, so tests
  cover it too. Cancelling still applies only to a sync.

Files enqueues exactly one job today. A provider may enqueue a checked batch; the confirmation
dialog lists every item, its byte count and the total estimate, and the confirm button is the only
place `confirmed: true` is set.

## Privacy and consent

- A source's network work belongs in Rust behind a command, not in the webview. Provider sign-in
  tokens live in a mode-0600 file owned by that module and are never returned to the UI, never put
  in a URL, and never written to a trace. The account type exposes only `signedIn` and an optional
  display name. Pocket Casts stores the token and the consent flag and nothing else; its password
  exists only in the sign-in call.
- The first network request for a provider needs an explicit consent notice that names the provider
  and what leaves the Mac (sign-in credentials, the item-list request, the publisher download). This
  is the same rule the route-tile opt-in follows: nothing is requested before the person agrees. For
  Pocket Casts the backend also checks the stored consent, so a UI mistake cannot open a request.
- Downloads land on this Mac; the watch sees only the finished audio through the existing upload.
  The Files panel's promise is unchanged: a hand-picked file never leaves the machine except over
  Bluetooth to the watch (or to the simulator in demo mode). A provider episode is fetched from its
  publisher first and then follows the same rule; the temporary file is deleted afterwards.
- Trace output keeps tags, lengths and key names only. Provider responses are not pasted into
  diagnostics. The example IDs and addresses in docs stay obviously fake.

## Provider feasibility

Recorded while designing the registry and for the Pocket Casts proof of concept, not verified
against a live Pocket Casts account while the feature was designed:

- **Pocket Casts — implemented POC.** The app talks to an unofficial private API and podcast feeds
  expose public publisher enclosure URLs. Sign-in is required for a user's subscriptions; the audio
  itself is a normal publisher file. The connector lists episodes, downloads the selected enclosure
  and queues the file. The token lives in the Rust side's 0600 file, is never logged, and the
  unofficial API is treated as changeable. Only password accounts work; Google/Apple SSO accounts
  are refused with an explanation.
- **Spotify — implemented source (desktop only).** The app never calls the Spotify Web API and
  never signs in. It runs the user's own spotDL (`spotdl save --preload`) to read a **public**
  Spotify playlist, album or track link and resolve each song to a YouTube match, then downloads the
  matched video through the existing `yt-dlp`/`ffmpeg` runner. The audio comes from YouTube, not
  Spotify; the row keeps Spotify's title, artist and duration. A one-time notice says matches can be
  wrong and that downloading may break YouTube's terms. Short links, user-library links and a
  Spotify account stay unsupported. Read
  [`desktop-spotify-source.md`](desktop-spotify-source.md) before touching this path.
- **YouTube — implemented source (desktop only).** The app does not call an official API and does
  not bundle an extractor: it runs the user's own Homebrew-installed `yt-dlp` (+ `ffmpeg`) against a
  **public** playlist, generated `RD…` mix or single-video link the user pastes, converts the
  checked items to MP3 128 kbps in an app-local library, and sends a chosen track through the
  ordinary upload. A one-time notice names YouTube as the third party, says downloading may be
  against its terms of service and puts the responsibility on the user. Private/Liked/Watch Later
  and personal `RDMM…` lists need cookies and stay unsupported. Read
  [`desktop-youtube-source.md`](desktop-youtube-source.md) before touching this path.
- **Apple Music — implemented source (desktop only).** The app requests the **public**
  `music.apple.com` playlist or album page, reads its schema.org track list (with the web player's
  serialized data as the fallback), and runs the user's own `yt-dlp` with `ytsearch5:` for each
  track. The chosen YouTube result is downloaded by the same runner; Apple Music supplies metadata
  only. Subscription downloads are DRM-protected and out of scope, and the app never uses an Apple
  account, token or private web-player API. Read
  [`desktop-apple-music-source.md`](desktop-apple-music-source.md) before touching this path.
- **YouTube Music — covered by the YouTube source.** A `music.youtube.com` link is the same playlist
  and the same `yt-dlp` path; the panel keeps a YouTube Music badge. It is not a second source.

## Tests

- `screens/Music.test.tsx` covers the header, every read state, the default On watch tab, the six-tab
  accessible tablist with decorative icons and the YouTube & Music label, the available Spotify tab
  and its `?tab=spotify` panel, legacy `?tab=add&source=X` links, the
  Files/Pocket Casts/YouTube/Spotify tab states, the Transfers count and the one-line upload status,
  the busy-sync notice and the On watch delete selection (present after a successful read, disabled
  for a partial or failed snapshot).
- `lib/music-refresh.test.ts` covers the write marker's scope and the read evidence, including a
  delete marker (the same rules as an upload).
- `screens/music/tab-state.test.ts` covers URL mapping, the legacy rewrite, parameter preservation,
  the current all-selectable tab order in arrow/Home/End movement and the old `tabIndexForKey`
  arithmetic;
  `screens/music/sources.test.ts` covers registry order, states and fallback.
- `screens/music/Transfers.test.tsx` covers queue-before-library order, the empty queue and empty
  library states, the library send/delete actions, the on-watch hint, the unsupported notice and
  `buildYoutubeLibraryJobs` producing one confirmed job per selected track that the real queue runs.
- `screens/music/YoutubeSource.test.tsx` covers the notice gate, the collapsed ready-tools line with
  its path disclosure, the full missing-tool cards, URL validation (playlists, mixes, videos,
  preselection and sign-in lists), selection math, the playlist/Mix/Single video previews and
  download progress, and that the library no longer renders on this tab.
- `screens/music/SpotifySource.test.tsx` covers the notice gate, the three-tool line, a missing
  spotDL, the Spotify link rules, default selection, the request shape and the mismatch/no-match row
  treatment; `screens/music/spotify/ResolveStatus.test.tsx` covers every read phase, the determinate
  23-of-80 bar, the indeterminate fallback when counts never arrive, the always-visible hint and the
  elapsed-time format; `data/mock.spotify.test.ts` covers the mock states, the staged mock progress
  and Spotify metadata in the library.
- `screens/music/AppleMusicSource.test.tsx` covers the notice gate and DRM sentence, the two-tool
  line, a missing yt-dlp, the Apple Music link rules and library refusal, default (high-confidence)
  selection, the request shape, the match/channel/confidence rows and the defensive truncation
  notice; `data/mock.appleMusic.test.ts` covers the tool status, the three-row fixtures, the staged
  progress, the refusal and Apple Music metadata in the library. The Rust side's own tests cover
  URL validation, both page parsers, ISO 8601 durations, the match score, demo data and the stub
  search/download.
- `data/format.test.ts` covers `formatBytes`: binary units, KB rounding, MB/GB decimals and the
  exact unit boundaries used by the Music screens.
- `screens/music/TransferQueue.test.tsx` covers the waiting estimate, running progress, finished
  metadata outcome, failure and cancellation copy.
- `lib/music-sources.test.ts` covers every `checkTrackFit` reason and the estimate, including the
  observed 880,266-byte upload.
- `lib/transfer-queue.test.ts` covers sequential order, one-at-a-time progress, cancelling waiting
  items, a failure that stops the rest of the batch without retrying, scope cancellation,
  stale-pairing detection, duplicate IDs and clearing rows.
- `components/AppShell.test.tsx` covers the shell's “Uploading music” status and disabled `Sync now`
  while a queue item runs.
- `apps/desktop/src-tauri/tests/spotify_bindings.rs` covers the four Spotify commands and their
  DTOs, including the read-progress event, in the generated bindings; the provider's own tests cover
  the URL rules, tool discovery, spotDL argv and save-file parsing, the log-line progress parser and
  its stub run, duration mismatch, demo data and the metadata-preserving download through the
  YouTube runner.
- `apps/desktop/src-tauri/src/state.rs` and `sync.rs` test both orders of the operation slot:
  a sync claim refuses an upload and a sync start, an upload claim refuses another upload, a sync
  and a delete, a manage claim refuses a sync, an upload and another delete, and dropping each
  lease frees the slot.
- `apps/desktop/src-tauri/src/providers/tests.rs` runs against a hand-rolled `tokio::TcpListener`
  mock server on `127.0.0.1`: login success (and that no e-mail/password reaches the file), a 401
  login, a list 401 that clears the token, tolerant camel/snake/map parsing, consent refusal before
  any request, the download cap and its deleted temporary file, an empty download, the demo path
  making no request, and the upload lease held across a slow download.
- `apps/desktop/ui/src/screens/music/PocketCastsSource.test.tsx` covers the consent gate, the
  password input, list rows with fit reasons and the estimate, the empty and demo states, and
  `buildProviderJobs` producing one confirmed job per episode that the real queue runs.
- `apps/desktop/ui/src/screens/music/PocketCastsSource.lifecycle.test.tsx` drives the real panel and
  query cache: only the current list is requested while visible, a hidden tab requests nothing and
  polls nothing, a hidden broad invalidation does not read the account status, a quick re-entry
  reuses the cache, a return after the 30-second window revalidates only the current list, Refresh
  bypasses the window, one manual refresh survives a list switch in flight, a failed refresh keeps
  the old rows and selection with the warning, an expired session follows the sign-in flow without
  stale rows, a vanished checked episode is dropped from the confirmation and stays unchecked when
  it returns, a changed batch closes an open confirmation without sending, and hiding the tab does
  not reopen it.
- `apps/desktop/ui/src/screens/Music.lifecycle.test.tsx` drives the real Music tablist: a never-opened
  Pocket Casts tab sends no request, the first visit fetches it, switching away and back keeps the
  mounted row and its checkbox, and a return after the stale window revalidates only that list.
- `lib/music-sources.test.ts` covers `providerFileName` and the download-to-queue progress mapping;
  `lib/refresh.test.ts` asserts the provider namespace survives a watch read.

No test performs a network request outside the local mock server, reads a real provider token or
contacts a watch. The visual check uses the production build against the mock source only.
