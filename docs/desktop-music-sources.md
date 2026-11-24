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
- two tabs, **On watch** and **Add music**.

The tab is URL state: `?tab=add` opens Add music, and the default On watch tab carries no parameter.
An unknown value falls back to On watch rather than an empty screen. Add music keeps the selected
source in `?source=` (`?tab=add&source=files`), so a reload or a shared link keeps the pane open.

The tabs are a real tablist (`role="tablist"`, `role="tab"`, `role="tabpanel"`), with a roving
tabindex and Arrow/Home/End movement. `screens/music/Tabs.tsx` holds the control;
`screens/music/tab-state.ts` holds the URL mapping and the keyboard movement as pure functions. Both
panels stay mounted and the inactive one is `hidden`, so the transfer queue and its progress survive
a tab switch while only one panel is visible.

`?mock=normal|empty|error|loading|slow` continues to work for both tabs: the mock data source is
selected before the screen renders, and neither tab introduces a separate data path. `?mock=normal`
also remembers a delete in its in-memory library, so the On watch tab can be exercised end to end
without a watch.

### Modules

| Path | Role |
|---|---|
| `screens/Music.tsx` | Route entry: queries, read-state computation, header, notices, tab switch |
| `screens/music/MusicLibrary.tsx` | On watch: Storage and formats, Playlists, Tracks, every empty/stale state, row selection and the delete flow; exports `formatSpace` |
| `screens/music/MusicDeleteDialog.tsx` | The delete confirmation: what will be removed, the undo warning and the destructive action |
| `screens/music/AddMusic.tsx` | Add music: source list, the selected source panel, the shared queue and the upload wrapper |
| `screens/music/sources.tsx` | `MusicSource` registry and the four placeholder panels |
| `screens/music/FilesSource.tsx` | The working Files source (pick, metadata, checks, estimate, confirmation) |
| `screens/music/TransferQueue.tsx` | The queue panel: waiting estimate, running progress, result, failure, cancellation |
| `screens/music/UploadDialog.tsx` | The one confirmation dialog, for one file or a provider batch |
| `lib/music-queue.ts` | The app-wide queue singleton, its scope key and the React binding |
| `lib/music-manage.ts` | The in-flight delete flag the shell and Add music use as a watch-write busy signal |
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
  is disabled and Add music's controls wait while it is set.

`?mock=normal` supports the whole flow against its in-memory library. Live behaviour is **NOT YET
VERIFIED** on the Fit 4: availability follows `25/04` like Gadgetbridge's music-management screen,
and the request echo, success code and on-watch result are unobserved (`docs/data/other.md`,
"Music operations").

## Source registry and states

A source is one `MusicSource` in `MUSIC_SOURCES`:

```ts
type MusicSourceStatus = "available" | "coming-later";

interface MusicSource {
  id: "files" | "pocket-casts" | "spotify" | "youtube-music" | "youtube";
  label: string;
  status: MusicSourceStatus;
  badge?: string;          // "Coming soon" / "Coming later"
  note: string;            // one line under the name in the list
  component: ComponentType<MusicSourceProps>;
}

interface MusicSourceProps {
  library: MusicLibrary;
  unsupported: boolean;    // the last sync skipped music
  syncBusy: boolean;       // the shell's sync or a music delete owns the connection
  uploadMusic: UploadMusicFn;      // the existing single-file command
  enqueue: (jobs: TransferJob[]) => void;
}
```

Files is `available` and is the only source with a working panel. Pocket Casts is registered as
`coming-later` with the badge "Coming soon": the next lane flips its `status` to `available` and
replaces its placeholder component; no other file has to change. Spotify, YouTube Music and YouTube
stay `coming-later` with "Coming later", because their official APIs do not provide downloadable
audio (see below).

The list is a row of buttons. An unavailable entry is `aria-disabled`, has no click handler, and its
note is both visible and referenced by `aria-describedby`; it is still reachable by keyboard and
screen reader so the reason can be read. A `?source=` deep link to an unavailable source renders its
placeholder panel, which repeats the reason and points at Files. Available sources change the URL
with `replace: true`, so Back does not walk through every source click.

## Provider seam (for the Pocket Casts POC)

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
Add music stamps every job with the current watch/data-source scope; a connector must not build its
own upload loop around the queue.

The job ID must be unique per queued item: the queue ignores a duplicate ID, which is what makes a
double click harmless. A connector that re-uses an episode ID after a download should add a suffix or
clear the finished rows first.

### Backend seam

The current `upload_music` command takes the file's bytes through the Tauri IPC call. That is fine
for a hand-picked file, but an episode of tens of megabytes would be copied through the webview
twice. If the Pocket Casts POC downloads audio to a path, the clean backend addition is a
`upload_music_path` command that takes that path, reads the file in Rust and returns the same
`MusicUploadResult`; the UI seam then only changes the `uploadMusic` prop passed to sources. This
lane does not add the command, and the provider module, its token store and its network calls are
the next lane's work.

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

The estimate uses a documented constant, `MUSIC_UPLOAD_BYTES_PER_SECOND = 18 × 1024`, i.e. ~18 KB/s.
The measured run uploaded 880,266 bytes in one 48.2 s connection, **17.8 KB/s**
([`data/fit4-observed.md`](data/fit4-observed.md) quirk 8 and
[`data/music-upload.md`](data/music-upload.md), "How large a file fits?"). The Files panel shows
`About 48 s` for that file before confirmation; pending queue items show the same estimate, and the
running item shows the bytes left at the same rate.

The estimate is not a limit and not a promise. The watch requests every chunk, one connection carries
the transfer, and a dropped link restarts the next attempt from zero. That is why the queue runs one
item at a time and why no source may open a second connection.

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
Add music tab subscribes to the singleton and renders the same rows when the user returns.

Each job records a scope, `live:<Bluetooth address>` or `demo:<synthetic id>`, the same split as sync
results (`lib/sync-scope.ts`). Add music displays only the current scope's rows. If the selection
changes while items are waiting, the shell cancels those waiting items with “The selected watch
changed before this upload started, so it was cancelled.” A running item keeps the watch it started
with and finishes there; its result is not shown as the new watch's upload. This is the minimal
correct behaviour: no queued job can ever upload to the newly selected watch, and the shell still
knows an operation owns the connection.

### One watch operation at a time

A sync and a music upload must not open two Bluetooth connections. The protection exists on both
sides:

- **UI.** `AppActions` exposes `uploadBusy` next to `syncBusy` and `manageBusy`. The top bar's
  `Sync now`, every screen's `openSync` refresh button and the shell's `openSync` guard are disabled
  while the queue runs or waits or a delete runs. The shell's status slot shows “Uploading music”
  (or “Music queued”), or “Deleting music” while a delete runs, instead of the last sync state, and
  Add music's confirm button stays disabled while `syncBusy` or `manageBusy`. A second upload
  is allowed to queue because the queue itself is the serialiser.
- **Backend.** `AppState` has one watch-operation slot (`ActiveOperation`, kind `Sync`, `Upload` or
  `Manage`). `begin_sync` still owns the slot for a run and keeps its cancel receiver;
  `upload_music` claims the same slot with `begin_upload`, and `delete_music` with `begin_manage`;
  both leases release it on every return path, including a failed connect. The error names the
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
  display name.
- The first network request for a provider needs an explicit consent notice that names the provider
  and what leaves the Mac (sign-in credentials, the item-list request). This is the same rule the
  route-tile opt-in follows: nothing is requested before the person agrees.
- Downloads land on this Mac; the watch sees only the finished audio through the existing upload.
  The Files panel's promise is unchanged: a hand-picked file never leaves the machine except over
  Bluetooth to the watch (or to the simulator in demo mode).
- Trace output keeps tags, lengths and key names only. Provider responses are not pasted into
  diagnostics. The example IDs and addresses in docs stay obviously fake.

## Provider feasibility

Recorded while designing the registry, not verified against a live account in this lane:

- **Pocket Casts — POC next.** The app talks to an unofficial private API and podcast feeds expose
  public publisher enclosure URLs. Sign-in is required for a user's subscriptions; the audio itself
  is a normal publisher file. The connector can list episodes, download the selected enclosure and
  queue the file. Keep the sign-in token in the Rust side's 0600 file, do not log it, and treat the
  unofficial API as changeable.
- **Spotify — placeholder.** The Web API offers metadata, search and playback control, not audio
  files. Playback is DRM-protected and the developer terms forbid downloading or re-recording
  tracks, so a connector could only show what you have or control another device. It cannot put a
  Spotify track on the watch.
- **YouTube Music — placeholder.** No official API returns downloadable audio, and its terms do not
  allow downloads. Metadata and playback links do not become a file the watch can store.
- **YouTube — placeholder.** The official API offers metadata, thumbnails and embedded playback, not
  audio files. Extracting audio is against the terms, so this build does not offer it.

## Tests

- `screens/Music.test.tsx` covers the header, every read state, the default On watch tab, the
  accessible tablist, `?tab=add`, the source list with its four disabled placeholders, a deep link
  to a coming-later source, the not-read/unsupported add-tab copy, the busy-sync notice and the
  delete selection (present after a successful read, disabled for a partial or failed snapshot).
- `lib/music-refresh.test.ts` covers the write marker's scope and the read evidence, including a
  delete marker (the same rules as an upload).
- `screens/music/tab-state.test.ts` covers URL mapping, parameter preservation and arrow/Home/End
  movement; `screens/music/sources.test.ts` covers registry order, states and fallback.
- `screens/music/TransferQueue.test.tsx` covers the waiting estimate, running progress, finished
  metadata outcome, failure and cancellation copy.
- `lib/music-sources.test.ts` covers every `checkTrackFit` reason and the estimate, including the
  observed 880,266-byte upload.
- `lib/transfer-queue.test.ts` covers sequential order, one-at-a-time progress, cancelling waiting
  items, a failure that stops the rest of the batch without retrying, scope cancellation,
  stale-pairing detection, duplicate IDs and clearing rows.
- `components/AppShell.test.tsx` covers the shell's “Uploading music” status and disabled `Sync now`
  while a queue item runs.
- `apps/desktop/src-tauri/src/state.rs` and `sync.rs` test both orders of the operation slot:
  a sync claim refuses an upload and a sync start, an upload claim refuses another upload and a
  sync, and dropping the upload lease frees the slot.

No test performs a network request, reads a provider token or contacts a watch. The visual check uses
the production build against the mock source only.
