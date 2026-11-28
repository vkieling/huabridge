# The desktop Apple Music source

Music → **Apple Music** takes one public `music.apple.com` playlist or album link, reads its track
list from the public page, matches every track on YouTube with the user's own `yt-dlp`, and
downloads the chosen match as MP3 128 kbps through the existing YouTube runner. It is the same
review → watch-fit → library → Transfers upload path as Spotify and YouTube.

Apple Music subscription audio is DRM-protected. This app never downloads from Apple Music, never
uses an Apple Music account, cookie or token, and never calls Apple's private web-player API. The
audio always comes from the matched YouTube video. It is desktop-only: the CLI has no Apple Music
command and no new crate is added.

## Scope

In scope:

- one **public** Apple Music playlist or album link;
- the page's schema.org track list, with the web player's serialized data as the fallback;
- `yt-dlp "ytsearch5:<artist> - <title>"` metadata only (no audio);
- the chosen YouTube video downloaded as **MP3 128 kbps** by the existing runner;
- the shared app-local library under the app data directory, with delete and "Send to watch" on
  **Transfers**;
- the existing single-file watch upload, confirmation dialog and app-wide queue.

Out of scope, deliberately:

- an Apple Music account, sign-in, MusicKit/Web Player token, cookie or DRM key;
- Apple's private web-player API, HLS audio, subscription streams and any attempt to bypass DRM;
- a user's cloud library, saved songs, artist pages, song pages, curator pages and radio;
- a short `music.apple.com` link that needs a network round trip before it names a list;
- a bundled or auto-installed `yt-dlp`/`ffmpeg`, a background updater or a Homebrew call;
- downloading on the watch or over Bluetooth; the watch only sees a finished MP3;
- cover art as a watch asset, subtitles, video files, CLI parity, scheduled jobs or a download that
  survives quitting the app.

## User flow

1. **Open the tab.** Music lists On watch, Files, Pocket Casts, YouTube & Music, Spotify, Apple
   Music and Transfers. Apple Music is an available tab with its own brand icon.
2. **One-time notice.** The first time the panel opens it shows the notice in
   [ToS notice text](#tos-notice-text) and an accept button. The backend refuses every read and
   download until the flag is stored. The flag lives in
   `~/.config/huabridge/providers/apple-music.json` (mode 0600, directory 0700) as
   `{"consent":true}`. No account, token or link is written.
3. **Tools.** The panel asks `apple_music_tool_status`. It needs `yt-dlp` and `ffmpeg` — the same
   executables and the same install hints as the YouTube tab. When both work they collapse into one
   line with a paths disclosure; a missing tool is a first-class state with the full card.
4. **Paste a link.** Load validates it before anything starts (see [Link validation](#link-validation)).
   A refusal says *Paste a public Apple Music playlist or album link.* and makes no request.
5. **Review the matches.** Each row shows Apple Music's title, artist and duration beside the chosen
   YouTube result: its title, channel, duration and a **High confidence** or **Low confidence**
   badge. A duration difference over ten seconds is called out. "Select all matched" checks every
   selectable row; only high-confidence rows are selected automatically, so a low-confidence row
   needs a deliberate click. A no-match row cannot be checked. Rows already on this Mac are marked.
   The selected total is shown at 128 kbps (`16,000 × durationSeconds`).
6. **Download.** `apple_music_download` runs one matched video at a time through the existing
   YouTube runner and emits the existing `youtube-download-progress` event, keyed by the matched
   video id. The shared Cancel control calls `youtube_cancel_download`. A failed row is reported on
   its own row; a failed batch is not retried. A finished row becomes a library row on Transfers.
7. **Library (Transfers).** *On this Mac* lists the downloaded MP3 with Apple Music's title, artist
   and list title. The audio is YouTube's, so the row's source badge stays the ordinary YouTube
   source; there is no second library.
8. **Send (Transfers).** *Send to watch* opens `UploadDialog` and enqueues through the same queue,
   progress event and watch-operation lease as Files, YouTube and Spotify. The watch receives an
   ordinary `28/02` upload; it never hears the words Apple Music.
9. **On watch tab.** The uploaded track is the watch's ordinary music row. The next **Sync now** is
   the authoritative read.

## Public page format

The reader requests the canonical page with a browser-like User-Agent and a 30 s timeout:

```text
GET https://music.apple.com/<cc>/(playlist|album)/<slug>/<id>
```

It accepts the response only as UTF-8 HTML up to 16 MiB. The page is parsed twice, in this order.

### 1. Schema.org document (preferred)

A public page carries:

```html
<script id=schema:music-playlist type="application/ld+json">
  {"@context":"http://schema.org","@type":"MusicPlaylist",
   "name":"Top 100: Global","numTracks":100,
   "track":[{"@type":"MusicRecording","name":"…","duration":"PT3M44S",
             "url":"https://music.apple.com/us/song/…/6819802968"}]}
</script>
```

Notes from the observed pages:

- Apple writes the `id` attribute **unquoted** on playlist pages and quoted on some album pages;
  the parser locates the id and checks the enclosing `<script>` tag, so both spellings work.
- Album pages use `schema:music-album` and `@type: MusicAlbum`; both ids and types are accepted.
- Fields used: top-level `name` and `numTracks`; `track[]` (or `tracks[]`), each entry's `name`,
  optional `byArtist` (a string, a `MusicGroup`/`Person` object or an array of either), `duration`
  in ISO 8601 form (`PT3M44S`, `PT1H2M3S`) and `url` (its trailing numeric segment is the catalog
  song id).
- Playlist tracks on the observed public pages **omit `byArtist`**. The schema list is still the
  authoritative order and titles; the server document below fills the artist.

### 2. Serialized server data (fallback and artist source)

The page also carries the web player's document:

```html
<script id="serialized-server-data" type="application/json">…</script>
```

Its track lockups have `artistName`, `title` and `duration` in milliseconds (or
`durationInMillis`). The parser walks the document in page order, keeps objects with all three
fields and a duration over five seconds, and drops duplicate title/artist/duration rows. That keeps
album headers, artist rows and navigation entries out of the list.

- If the schema document is missing or unusable, these lockups are the whole list and the list name
  comes from the page's `<title>` (with ` - Playlist - Apple Music` / ` - Album - Apple Music`
  removed).
- If the schema document exists, its order and titles win and a matching lockup (by catalog id,
  then by normalised title) supplies a missing artist or duration.

A page with neither document, or with no tracks, fails with *Apple Music did not list any songs on
that page.* instead of showing an empty list.

### Truncation finding

Two public pages were requested during this work (2026-11-26), with the same browser-like
User-Agent the app uses:

| Page | Page says | Schema `track[]` | Server lockups |
|---|---|---|---|
| `Top 100: Global` (100 songs) | `numTracks: 100` | 100 | 100 |
| `200 Most-Streamed Songs from the 2010s` (200 songs) | `numTracks: 200` | 200 | 200 |

**Apple's public page did not truncate the 100+ track list.** Both documents carried every track
in order. There is therefore no UI notice today. The reader still compares `numTracks` with the
parsed rows and sets `truncated` when the page claims more than it exposed; the panel then shows
*Apple Music lists only the first N tracks on its public page.* That is a defensive path for a
future Apple change, not current behaviour.

The import is capped at 500 rows, like the Spotify source. A page that reports more is refused with
*This Apple Music list is larger than one import allows.*

## Link validation

`providers/apple_music/url.rs`. The pasted URL is the only untrusted input and never becomes a
process argument.

- scheme must be `https`; no user information and no port;
- host must be exactly `music.apple.com` (case-insensitive); `www.`, `itunes.apple.com` and
  look-alikes are refused;
- path is exactly `/<cc>/(playlist|album)/<slug>/<id>`;
  - `<cc>` is two ASCII letters;
  - `<slug>` is 1–200 characters of ASCII letters/digits and `- _ . ~ %`, and is not `.` or `..`;
  - a playlist id starts with `pl.` and is 2–120 characters of ASCII letters/digits and `- . _`;
  - an album id is 1–20 decimal digits;
- an album's `?i=<song id>` is accepted and ignored: the panel always reads the album's track list;
- every other query parameter and the fragment are ignored;
- `/library/...` (with or without a storefront) is refused with
  *Apple Music library links need your account. Paste a public playlist or album link.*
- `/song`, `/artist`, `/curator` and every other page are the generic refusal.

Only the validated parts survive. The page request is rebuilt as
`https://music.apple.com/<cc>/<kind>/<slug>/<id>`; the pasted string is never forwarded.

## Matching

`providers/apple_music/matcher.rs`. Every track becomes one argument-vector process:

```text
<yt-dlp> --ignore-config --no-exec --no-plugin-dirs --flat-playlist -J
         "ytsearch5:<artist> - <title>"
```

- No shell, no config, no plugin directory, no exec hook and no audio download. The query is the
  only value that comes from the page; the pasted Apple Music link never reaches a process.
- The run has a 30 s timeout and a 4 MiB stdout cap. A whole resolve matches four tracks at a time
  with a 10-minute budget; a search that fails or runs out of budget leaves that row unmatched.
- Only `entries[].id`, `title`, `duration`, `channel`/`uploader` are read. An id must pass the
  YouTube id rule before it can become an argument or a path. Duplicate ids collapse to the first.
- The Apple Music duration comes from the page; the YouTube duration from the search result.

### Score and confidence

The comparison text is folded to lowercase ASCII letters/digits (common Latin-1 accents included)
and split on everything else.

```text
title  = 1.0 exact, 0.85 containment, else 0.9 × token Jaccard
artist = max(channel similarity, 0.9 × artist-in-title similarity)
        (an artist "Topic" channel also contains the artist and scores 1.0)
time   = 1.0 within 10 s, 0.6 within 20 s, 0.3 within 45 s, else 0
bonus  = 0.08 for a "Topic"/"official"/"VEVO" channel or "official audio" in the title
score  = 0.50 × title + 0.25 × artist + 0.20 × time + bonus
```

The best score above 0.35 is chosen. **High confidence** needs a title similarity of at least 0.80,
an artist similarity of at least 0.50 (or an official channel) **and** both durations known within
ten seconds. Every other chosen result is **Low confidence**; it is listed with its channel and
duration but is not selected by default. A result below the threshold is not offered, so the row
reads *No match* and cannot be downloaded. `durationMismatch` is true when both durations exist and
differ by more than ten seconds.

## Download and library

`apple_music_download` takes
`{ items: [{ appleMusicId, videoId, title, artist, durationSeconds }], collection: { kind,
appleMusicId, title } | null }`.

- The request must be non-empty, at most 500 rows, with non-empty safe row ids, a valid YouTube id
  per row and no video id twice.
- The command holds the same process-wide download slot as `youtube_download` and
  `spotify_download`; `youtube_cancel_download` cancels any of them.
- The live path needs the notice and `yt-dlp` + `ffmpeg`. No Apple request is made here.
- Each row calls the existing `yt-dlp` runner with Apple Music's title, artist and duration, so the
  library and the watch receive Apple Music's metadata while the MP3 comes from YouTube. The
  library id is the YouTube video id.
- `playlistTitle` is the Apple Music list name. The library source remains the ordinary YouTube
  source because the audio file is YouTube's; the list name is what identifies the Apple Music
  origin.
- Progress is the existing `youtube-download-progress`, keyed by the matched video id, so the panel
  reuses the YouTube progress component.
- Delete, on-watch matching and "Send to watch" are the existing library code and are unchanged.

## Commands and types

All four commands are registered in `specta_builder` and exported to
`apps/desktop/ui/src/bindings.ts` by `cargo run -p huabridge-desktop --example export-bindings`.
The DTOs live in `providers/apple_music/types.rs`. The tool status deliberately reuses
`YoutubeToolStatus`, because this source needs the same two executables.

| Command | Arguments | Returns | Notes |
|---|---|---|---|
| `apple_music_tool_status` | — | `YoutubeToolStatus` | no request, no process |
| `apple_music_accept_notice` | — | `YoutubeToolStatus` | stores the flag, keeps it forever |
| `apple_music_resolve` | `url: string` | `AppleMusicResolveResult` | validates, requires notice + tools; emits `apple-music-resolve-progress` |
| `apple_music_download` | `request: AppleMusicDownloadRequest` | `AppleMusicDownloadResult` | the shared runner; emits `youtube-download-progress` |

There is no `apple_music_cancel_download`: the shared runner's `youtube_cancel_download` stops this
batch too. A resolve has no cancel; it finishes or hits its budget.

### Read progress

`apple-music-resolve-progress` carries `{ stage, completed, total }` only:

| `stage` | When | Panel |
|---|---|---|
| `starting` | before the page request | spinner, *Reading the playlist from Apple Music…* |
| `readingList` | the page arrived and is being parsed | same sentence, indeterminate bar |
| `matching` | once the track count is known; one increment per search answer | *Matching tracks on YouTube: 23 of 80* with a determinate bar |
| `done` | every search answered or the budget expired | *Checking the YouTube matches…*, indeterminate |

Missing counts keep the bar indeterminate rather than looking frozen. The long-list hint is always
visible.

```ts
AppleMusicResolveResult = {
  kind: "playlist" | "album",
  appleMusicId: string,
  title: string | null,
  items: AppleMusicTrack[],
  unmatchedCount: number,
  truncated: boolean,
  reportedTotal: number | null,
}

AppleMusicTrack = {
  appleMusicId: string, title: string, artist: string, durationSeconds: number | null,
  match: {
    videoId: string, title: string, channel: string,
    durationSeconds: number | null, confidence: "high" | "low"
  } | null,
  durationMismatch: boolean, inLibrary: boolean,
}

AppleMusicDownloadRequest = {
  items: { appleMusicId, videoId, title, artist, durationSeconds }[],
  collection: { kind, appleMusicId, title } | null,
}

AppleMusicDownloadResult = {
  items: { appleMusicId, videoId, ok, track: LibraryTrack | null, error: string | null }[],
  cancelled: boolean,
}
```

Failures use the existing `CommandError::Provider` message channel, so the webview receives only a
safe sentence: the invalid-link text, the notice text, the tool install hint, the HTTP status
sentence, *Apple Music did not find that playlist or album.*, *Apple Music could not be reached;
check this Mac's network connection.*, or the runner's own download sentence.

## TOS notice text

Shown once, before any request; the accept button is the only place the flag is set to true.

> **Apple Music needs network access.**
>
> This app reads the public Apple Music playlist or album page, then runs your own `yt-dlp` to
> search YouTube for every track and download the best match. The audio comes from YouTube, not
> Apple Music, and both requests can see this Mac's IP address. Matches can be wrong: check the
> YouTube title, channel and duration before you download. Downloading audio may break YouTube's
> Terms of Service. You are responsible for downloading only content you have the right to keep and
> use. Nothing is requested until you accept this notice.
>
> Apple Music subscription downloads are DRM-protected and not supported. This app never uses an
> Apple Music account, token or private web-player API, and it only supports public links. If the
> page asks for a sign-in, the panel reports it as an error; there is no account to add.
>
> Only the accepted flag is stored, in a mode-0600 file. No Apple Music account, token or link is
> stored. Files stay in the library on this Mac until you send them to the watch from Transfers. You
> can keep using Files without this.

The link help keeps the matching caveat only: *yt-dlp searches YouTube for each track;
low-confidence matches are unchecked and tracks without a match cannot be downloaded.* The DRM
sentence appears once, in the warning notice above; the panel subtitle and link help do not repeat
it.

## Privacy

- The app-local library stores title, artist, playlist title, duration, size and times on this Mac,
  because the library shows them. They are sent nowhere except to the watch as its ordinary music
  metadata.
- Neither the Apple Music link nor the matched YouTube URL is stored, logged or traced. The trace
  gets statuses, counts, matched/low counts, byte totals, durations and elapsed times only.
- `HUABRIDGE_TRACE=1` lines for this source look like
  `music apple music page: status=200 bytes=113653`,
  `music apple music resolve: 3 tracks, 2 matched, 1 low, 0 truncated, 820 ms` and
  `music apple music download: 2 ok, 0 failed, 5120000 bytes, 93000 ms` — no title, artist or path.
- The notice file contains only `{"consent":true}`. There is no Apple account, MusicKit token,
  cookie jar or DRM key.
- Search working directories live under `<app data>/apple-music-cache/search-<n>/`, are 0700 and
  are removed after each search. No Apple page, HTML document or search answer is written to disk.
- Error messages shown to the user never include the link. A process failure is reduced to a safe
  sentence; the child's stderr is discarded except for the existing runner's failure classes.

## Demo mode

Demo mode (`HUABRIDGE_DESKTOP_DEMO=1`, or `?mock=...` in the browser) never requests
`music.apple.com` and never starts `yt-dlp`:

- `providers/apple_music/demo.rs` answers with both tools "found", the notice accepted, and a
  three-row list: one high-confidence "Topic" match, one low-confidence cover with a duration
  difference (245 s vs 232 s), and one row with no match. The demo link is a valid public playlist
  URL with an obviously fake `pl.demoAppleMusic…` id.
- A demo download writes the shared one-second silence WAV into the Apple Music cache and installs
  it through the same `add_track` as a live download, with Apple Music metadata. The row says `wav`
  rather than pretending an MP3 encoder ran. A simulator upload has real bytes.
- The browser mock mirrors the fixtures and adds screenshot states:
  `?apple=notice`, `?apple=missing`, `?apple=resolved`, `?apple=reading`, `?apple=downloading` and
  `?apple=library`. `reading` selects the Apple Music tab and holds *Matching tracks on YouTube: 23
  of 80*; the other states load the list, with `downloading` holding the first row mid-download and
  `library` seeding one YouTube-sourced row with the Apple Music list title and selecting Transfers.
  Progress is simulated with short timers.

## Tests

| Gate | Covers |
|---|---|
| `providers/apple_music/url.rs` tests | playlist and album links, storefront, slug and id rules, album `?i=`, query/fragment, scheme/host/port/userinfo refusals, library refusal, control characters |
| `providers/apple_music/parser.rs` tests | unquoted and quoted script ids, schema playlist and album, server-data fallback, artist fill, duplicate lockups, short-duration filter, page-title fallback, ISO 8601 durations, normalisation, no-track error |
| `providers/apple_music/matcher.rs` tests | exact Topic/±10 s high confidence, weak channel/duration low confidence, unrelated result refused, similarity and duration thresholds, official-channel detection |
| `providers/apple_music/mod.rs` tests | error sentences, demo fixtures, demo resolve through the validated URL, stub search high/low/none, metadata-preserving stub download through the YouTube runner, duplicate video ids, cancelled demo batch, truncation flag |
| `providers/apple_music/demo.rs` tests | demo link validation, high/low/no-match fixtures, shared WAV install |
| `src-tauri/tests/apple_music_bindings.rs` | the four commands and every DTO in the generated bindings, plus the two event names |
| `screens/music/AppleMusicSource.test.tsx` | notice gate and DRM sentence, two-tool line, missing yt-dlp, URL rules, library refusal, default selection, request shape, match/channel/confidence rows, truncation notice |
| `data/mock.appleMusic.test.ts` | tool status, three-row fixtures, staged progress, refusal, Apple Music metadata into the library |
| `screens/music/sources.test.ts`, `tab-state.test.ts`, `Music.test.tsx` | registry order and note, tab order/url/arrow movement, the available Apple Music tab |
| `tests/fixtures/yt-dlp-stub.sh` | canned `ytsearch5:` answers for the offline tests; it is never shipped or invoked by the app |

No test requests `music.apple.com`, starts a real `yt-dlp`, or contacts a watch. The two public page
requests recorded in [Truncation finding](#truncation-finding) were made during development only;
no HTML was committed.

## Limits and risks

- The page shape is Apple's public HTML, not an API guarantee. The schema document is the stable
  first choice; the serialized document is a fallback whose field names can change. A page with
  neither is an explicit error, never an empty list.
- Apple can change its page, add a sign-in wall or regionalise the content. The failure is reported;
  the app does not retry, scrape the web-player API or add an account.
- The match is a search result. It can be the wrong version, a live take or a cover; the channel and
  confidence are shown so the user can exclude it. A duration warning is a hint, not proof.
- `ytsearch5:` depends on YouTube and on the user's `yt-dlp` version. Rate limits and sign-in walls
  are reported as row or resolve failures; there is no cookie path.
- Apple Music subscription audio is DRM-protected and stays out of scope. This source downloads a
  YouTube match; it does not promise Apple's master or bitrate.
- The MP3 is a lossy re-encode at 128 kbps: fine for the watch, not an archive copy.
- A long list is capped at 500 rows. Matching is four searches at a time with a 10-minute budget;
  unanswered rows stay unmatched and can be read again.
- No retry, no resume and no background download. Cancelling or quitting stops the batch; the next
  attempt starts from zero for that row.
