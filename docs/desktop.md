# Desktop app behaviour notes

Behaviour that spans several desktop screens: colour, link drag and drop, route map tiles, startup
restore, sync selection and incremental sync. The Music screen has its own page,
[`desktop-music.md`](desktop-music.md); protocol and data pages are indexed in
[`README.md`](README.md).

## Colour

The UI is a neutral frame: warm grey ground, white sheet, ink text. Colour carries meaning in small
doses — an area's icon, a chart series, a thin marker, a soft tint behind a selectable or status
element. It is never a panel fill, a heading colour or a primary button.

The values live in `apps/desktop/ui/src/index.css` (light `:root`, dark
`:root[data-theme="dark"]`). `apps/desktop/ui/src/lib/palette.ts` is the only code interface: screens
name a meaning (area, metric, sport, stage, zone), never a hue.

An area is a navigable part of the app; each has a base hue (icons, marks, text) and a `-soft` tint
(badge and active-row backgrounds, checked chips).

| Area | Routes | Base | Soft | Base contrast |
|---|---|---|---|---|
| `activity` | Today, Trends, Day details | `#17795b` | `#e3efeb` | 5.35:1 on light |
| `calories` | the calories measure and chip | `#c2410c` | `#f8e8e2` | 5.18:1 |
| `heart` | the heart-rate measure and chip | `#b02a4a` | `#f6e5e9` | 6.41:1 |
| `stress` | the stress measure and chip | `#96650a` | `#f2ede2` | 5.04:1 |
| `spo2` | the blood-oxygen measure and chip | `#1d5fa8` | `#e4ecf5` | 6.45:1 |
| `sleep` | Sleep | `#4b4ea8` | `#e9eaf5` | 7.11:1 |
| `workouts` | Workouts, one workout | `#8f3f2b` | `#f2e8e6` | 7.21:1 |
| `device` | Device | `#41546e` | `#e8eaee` | 7.73:1 |
| `watchfaces` | Watchfaces | `#6b3fa0` | `#ede8f4` | 7.38:1 |
| `music` | Music | `#a1289a` | `#f4e5f3` | 6.39:1 |
| `neutral` | Settings, App settings, Diagnostics, Connect, account help | `#5c625c` | `#ebeceb` | 6.26:1 |

Dark-theme bases are lighter so the same roles clear AA on `#161718`: activity `#4fd1a5` (9.40:1),
calories `#f59e68` (8.53:1), heart `#f08a9b` (7.53:1), stress `#e0b44e` (9.24:1), spo2 `#7fb6f0`
(8.42:1), sleep `#a5a8f0` (8.09:1), workouts `#e2937a` (7.43:1), device `#9fb4d0` (8.47:1),
watchfaces `#c0a3f5` (8.38:1), music `#e999e7` (8.70:1), neutral `#b6bab6` (9.14:1).

Route mapping is one table in `components/areas.tsx` (`routeChrome`). `AppShell` wraps the screen
outlet in `RouteChromeProvider`; `PageHeader` reads it and draws the area badge. Detail routes inherit
their parent (`/today/detail` is activity, `/workouts/:id` is workouts); a screen may still pass an
explicit `area` and `icon`.

Other roles: sleep stages (`--sleep-deep`, `-rem`, `-light`, `-awake`, `-nap`/`-unknown`, each with a
soft tint; marks need ≥ 3:1); sports (`--sport-run`, `-walk`, `-cycle`, `-strength`, `-swim`,
`-other`, collapsed from `WorkoutKind` by `sportForKind`); heart-rate zones (`--hr-zone-1`…`5`, blue →
green → yellow → orange → red); music brands (`--brand-pocketcasts`, `-youtube`, `-spotify`,
`-applemusic`; identity marks with dark-safe variants and no soft tint); legacy aliases
(`--metric-heart`/`--metric-stress` point at the heart/stress areas).

Colour may appear on a route icon and page badge, chart series and reference markers, a stat tile's
area dot/icon (the value stays ink), a workout's sport icon/dot and route line/legend, the soft
heart-zone bands behind a workout heart chart, the inset edge on the selected sleep row, the tint
behind an active nav row or checked chip, and status pills (`--positive`, `--negative`, `--warning`;
those are states, not areas). Everywhere else stays neutral; primary buttons stay `--primary-bg`
(near-black in light, near-white in dark). A stress interval is a series, so it takes the stress hue at
three weights, not green/amber/red.

Screen-specific marks: battery (`batteryTone()` in `lib/connection.ts`: positive above 20 %, warning
at/below 20 %, negative at/below 10 %, muted when unknown); link dot (positive connected, accent in
flight, negative failed, faint saved-pairing-no-session; it names the link phase only); Device stats
use `Stat area="device"` and semantic capability pills; Watchfaces' active face gets a
`--area-watchfaces` badge and 3 px inset edge; Music storage stats and progress bars use
`--area-music` (the sync dialog keeps `--chart-1`), source marks are `MusicTabIcon`s with `--brand-*`,
and selected rows/format chips stay neutral; Connect's pairing walkthrough marks only the reported
stage with `--accent`; Diagnostics colours only the label text (`lib/trace-level.ts`: failed/rejected
negative, retry/busy/timeout warning, rest neutral). Settings, App settings, account help and NotFound
stay neutral.

Adding a colour: add `--area-<name>` and `--area-<name>-soft` to both theme blocks; add the name to
`AreaKey`/`AREA_KEYS` in `lib/palette.ts`, the token pair to `AREA_TOKEN` and a light `FALLBACK`
entry; point the route at it in `components/areas.tsx` and, if it is in the sidebar, add the nav row's
`area` in `AppShell.tsx`; run `npm test`, where the contrast test fails under 4.5:1 on `--surface` and
the literal guard fails on any new hex/`rgb()` outside the palette. A measure that is not an area uses
`metricArea`/`metricColor`; a new sport extends `SPORT_BY_KIND`.

Checks: `lib/palette.contrast.test.ts` (area bases ≥ 4.5:1 on `--surface` in both themes, every area
has a soft tint) and `lib/color-guard.test.ts` (no new hex/rgb/hsl literals in `.ts`/`.tsx`, except
palette fallbacks, tests, mock cover art and watch artwork). Screenshots from the mock
(`?mock=normal&theme=light|dark`) are the visual check; `?battery=low` (15 %) and
`?battery=critical` (8 %) are the mock's low-battery states.

## Link drag and drop

A public provider link dragged from a browser reaches the Music screen through HTML5 drag and drop.
The scope is link-only: the Files tab keeps its native picker and dragged audio files are refused.
`apps/desktop/src-tauri/tauri.conf.json` sets `"dragDropEnabled": false` on the `main` window. Tauri's
native handler reads only Finder file lists (`NSFilenamesPboardType`) on macOS while a browser link is
a pasteboard URL (`public.url` / `NSURLPboardType`); it consumes the drop and exposes only file paths.
Disabling it makes wry fall back to WKWebView's own drag destination, so HTML5
`dragenter`/`dragover`/`drop` work. Tauri also documents this setting as required for HTML5 drag and
drop on Windows, where the native handler replaces WebView2's target; it maps to
`WebviewBuilder::disable_drag_drop_handler`. The Files picker is unaffected, and no UI code listens
for `onDragDropEvent`, uses `convertFileSrc` or adds an fs/asset plugin.

UI contract:

- **Music-scoped.** Only the Music screen handles a dropped link; drops on Today, the shell header or
  another screen are silently ignored. A shell-wide guard may only call `preventDefault()`.
- **Two text types.** Read `text/uri-list` first, then `text/plain`; no `text/html` or anchor fallback.
- **Exactly one URL.** A nonempty `text/uri-list` is split on line breaks, blank lines and `#` comments
  are skipped, and exactly one entry is required; a malformed, zero or multiple list does not fall
  back to `text/plain`. A `text/plain` value must be one URL after trimming.
- **HTTPS only.** Reject other schemes, embedded credentials, whitespace or control characters.
- **Links route inside Music.** A URL accepted by an existing source tab opens that tab and fills its
  input; an unsupported link is refused in-app and stays on the current tab. No read, `yt-dlp` or
  spotDL starts; consent, **Load** and download stay in front of provider work.
- **Files are refused.** If `Files` is present, refuse the drop regardless of text entries and show a
  short "drag links only; use the file picker" reason. The picker is the only audio-file route.
- **Consume handled drops.** Call `preventDefault()` on the Music handler or rely on the shell guard,
  so WKWebView cannot navigate to the dropped URL or `file://` path.

Platform expectations: macOS WKWebView delivers a browser link as `text/uri-list` (static evidence;
packaged smoke pending); Windows WebView2 needs the same setting (expected, not run); WebKitGTK handles
it natively, URL text as on macOS (expected, not run; X11/Wayland pending). No platform-specific
native code was added.

Packaged-app smoke test (demo mode, fake public-shaped links, no Bluetooth, account or watch command):

```sh
./scripts/relaunch-desktop.sh --build-only
HUABRIDGE_DESKTOP_DEMO=1 "target/release/bundle/macos/HuaBridge.app/Contents/MacOS/huabridge"
```

Confirm `SIM Fit 4 (demo)` first. Write fixtures under `target/` (git-ignored), for example a small
440 Hz mono WAV and an HTML page linking a 34-character `PL…` YouTube playlist, a 22-character
Spotify album, an Apple album id and an unrelated `https://example.com/` link, plus a draggable element
whose `text/uri-list` holds two links. Drag each link onto Music and check: the matching tab opens with
the URL filled and no request; the two-link drop, the unsupported link and links dropped outside Music
are refused or ignored; `tone.wav` onto Files is refused while the picker still works. Do not press
Load or Download, or upload to the watch. The actual evidence today is the window setting, the
Tauri/wry/WebKit source reading, the no-native-consumer grep, config/script checks and the fake-id
shapes; every case on macOS Safari/Chrome and on Windows/Linux is still pending.

Limitations: browser-mock tests exercise routing and prefill but do not prove WKWebView receives a
real external drag; a `text/uri-list` may contain several URLs, so count entries before validating;
WebKit can suppress `text/plain` when files are present, and file drops are refused; Windows/Linux and
Wayland drag sources are expected-only.

## Route map tiles

The route is always drawn from the watch's GPS track, with or without tiles. With tiles off, MapLibre
renders only an opaque ground colour and the route line, and makes no request. `fit-reader.prefs`
stores `mapTiles`, `mapTilesChosen` and `tileUrl`. Tiles are on by default and use OpenStreetMap, so a
route opens with its basemap: **opening a route map with tiles on sends the map areas you view to the
tile provider**, which reveals where the route was; the GPS track itself is never uploaded. App
settings and the route panel write the same value, either screen can turn tiles off, and that
explicit off choice survives restarts. The route panel's **Show map tiles** (only shown after a
person turned tiles off) opens a warning naming the host and saying nothing has been requested; only
**Load tiles** switches them back on. `tileUrl` defaults to
`https://tile.openstreetmap.org/{z}/{x}/{y}.png` and is editable so another provider can replace it
without a build. A URL is used only if it parses, uses `https://` (plain `http://` only for loopback),
contains `{z}`, `{x}` and `{y}`, and carries no credentials; an unusable stored URL falls back to
route-only with **Reset tile URL** and a Settings link.

Records written while the old default was off did not distinguish "never chosen" from "chosen off",
and every unrelated preference change persisted `mapTiles: false`. The rename to
`io.github.vkieling.huabridge` also moved WebKit's data store, so an opt-in recorded under the
previous bundle identifier could not survive. `parsePrefs` therefore treats a record without
`mapTilesChosen` as never chosen and starts it on; only a record with `mapTilesChosen: true` can
keep tiles off. `lib/prefs.test.ts` pins both the old-default migration and the explicit-off round
trip.

The map line is a cartography-tuned magenta-red, `--map-route` `#d1196a` light / `#df1470` dark, 3.5
px over a roughly 5.5 px casing (`--map-route-casing` white / near-black). Start and finish dots use
the same tokens. A theme change recolours the existing MapLibre style in place without remounting,
recreating the camera or dropping tiles. Kilometre splits are placed from `WorkoutSplit.endSeconds`
(the same workout-relative count as `GeoPoint.t`), interpolated between bracketing points. A split
outside the route range or with bracketing points more than 60 seconds apart is skipped (a GPS pause
must not invent a place), as is the last split landing within 10 m of the finish dot. Markers are
18 px HTML discs added through MapLibre's marker API, with `role="img"`, labels such as `Split 3, km 3`
or `Split 4, final 0.30 km`, `pointer-events: none`, and CSS-variable colours. The no-tile/failed
sketch draws the same casing, line, dots and discs with the same tokens.

With tiles on, MapLibre requests raster tiles for the visible viewport and zoom from the configured
host; the request carries the tile path and the app's headers, including the identifying User-Agent.
The GPS track is not posted anywhere, but the provider can infer the route's area from the tiles, so
the panel names the host and says it sees the map area as soon as a route opens, and a person who
turned tiles off sees the warning before their first new request. Tiles use only the webview's
normal HTTP cache; the app does not prefetch, pre-seed or save areas offline. Readiness is a native
MapLibre `data` event naming a raster tile in `state: "loaded"` with a GPU texture — not a saved
preference, a queued request or the style's `load` event. Until then the panel says **loading tiles
from &lt;host&gt;** (or **requesting map tiles from &lt;host&gt;**) and does not show OSM attribution
or "tiles on". A new map instance resets readiness; a theme change keeps it.

A single missing tile after the basemap is visible is tolerated as a hole. Three failures before any
texture, or ten seconds without one, move the screen to the sketch fallback. These bounds are not
retries: the app makes no further request and the panel offers **Try again**, which mounts a new
instance only on request.

Only the exact host `tile.openstreetmap.org` over HTTPS is called OpenStreetMap; the map shows “©
OpenStreetMap contributors” linking to <https://www.openstreetmap.org/copyright>. Every other URL is
labelled a **custom tile server** with its hostname, without reusing OSM attribution or claiming OSM.
Attribution is never collapsed (`compact: false`) and is themed from app tokens for both themes.
External links are ordinary anchors with `target="_blank"` and `rel="noopener noreferrer"`; the app
never navigates its own webview to them.

OSM Foundation Tile Usage Policy expectations, verified while writing this: use exactly
`https://tile.openstreetmap.org/{z}/{x}/{y}.png` (other subdomains may be withdrawn); show visible
licence attribution; the service is donation-funded and best-effort with no SLA; no bulk downloading,
prefetching, offline area downloads or automated pan/zoom; caching must honour HTTP headers (or at
least seven days); send an identifiable, stable User-Agent naming the app, with no randomisation and a
version bumped per release; be able to switch providers without an update (`tileUrl`). This app sets
`userAgent: "HuaBridge/0.1.0-alpha.1"` in `tauri.conf.json`. An offline WKWebView probe loaded the built
bundle from a custom `tauri://localhost` scheme against loopback HTTP and HTTPS tile servers: the
module worker, raster source, CORS (with `Access-Control-Allow-Origin: *`), request origin
`tauri://localhost` and texture readiness all worked, so the worker and tile chain are not why an
old build's route map opened blank. Whether WKWebView forwards that exact User-Agent to OSM, what
`Referer` it attaches, and whether its cache keeps tiles for seven days, can only be confirmed by
inspecting a packaged build's traffic. Until then public OSM use is
best-effort; if tiles are blocked, the panel removes the layer and stays route-only, and a user who
needs reliable tiles should point `tileUrl` at a provider they control. Do not retry or prefetch
around a block. The User-Agent has no contact URL; add one if the app is distributed beyond personal
use.

CSP: `tauri.conf.json` currently has `app.security.csp` `null`, so webview HTTPS tile requests are not
blocked and Tauri 2 needs no URL allowlist. No CSP is added for tiles alone: a narrow one would break
when `tileUrl` changes and a wildcard would weaken the app-wide policy. A future CSP needs at least
`img-src https://tile.openstreetmap.org`, `connect-src https://tile.openstreetmap.org` and
`worker-src 'self' blob:`, plus the same entries for any custom host derived from `tileUrl`. CORS is
not an app-side switch; a custom host must allow cross-origin image use or its tiles fail.

A MapLibre error — three failed tiles before any texture, no texture within ten seconds, a failed
style, or a canvas/WebGL construction failure — is reported once. The canvas is cleared immediately,
any raster source/layer is dropped so no further tiles are requested, and the panel replaces the map
with the route sketch; the frame stays mounted, so an expanded overlay keeps its expansion and focus.
The banner distinguishes “Map tiles did not load” from “The map canvas could not start”. The retry
counter is bumped only by **Try again**; the route panel is keyed by workout id, provider URL and tile
preference, so one workout's failure cannot carry into the next.

**Expand map** sits in the frame for any track with at least two points. Expansion is an in-app,
fixed, near full-window overlay that reuses the same frame, sketch and MapLibre instance; a
`ResizeObserver` calls `map.resize()`. Collapsed, the frame is a labelled `region` (sketch decorative);
expanded, it is a modal dialog with `Tab`/`Shift-Tab` containment, **Close map**/`Escape` exits, focus
to Close on open and back to Expand afterwards, and the app's `.sheet-scroll` and page body locked.
**Fit route** and zoom controls act on the same instance; a failed or tile-less route keeps the sketch
frame and Expand but no map controls. Tile links on the workout screen and route panel point to
`/app-settings#maps`.

Tests: `lib/map-tiles.test.ts` (provider naming, attribution, custom hosts, URL rejection,
User-Agent); `lib/prefs.test.ts` (on by default, old-default migration, explicit off round trip, tile
URL edits not becoming a tile choice); `MapTiles.test.tsx` (warning text and links, custom host never
labelled OSM);
`route-map-instance.test.ts` (mocked MapLibre: no source without a URL, a loaded texture as the only
readiness signal, tolerance and fallback bounds, zero-sized frame, constructor failure, in-place theme
change, layer order, markers, no automatic remount); `route-splits.test.ts` (interpolation, gaps,
reversed routes, the 10 m finish rule, 21 splits); `derive.test.ts` (`endSeconds`);
`RouteSketch.test.tsx`, `route-map-state.test.ts`, `RouteMapFrame.test.tsx` and the default-on and
explicit-off screen checks. The UI harness has no WebGL, so no test mounts the real map; a development
headless-Chrome run against a loopback tile server checked frame size, textures, legend,
expand/close, focus and Escape, and the WKWebView probe above checked the packaged-style origin, but
neither is part of the gate. No test contacts a tile service, opens a GUI or reads a watch/sample, and
the packaged app's exact User-Agent and OSM acceptance remain a manual check.

## Startup restore and the one check

The app remembers the last **live** watch that completed a pairing or authenticated a read. It is not
the store's `devices.last_seen`, which also changes for a listing, selection or a run whose connection
never authenticated. `~/.config/huabridge/startup.json` (beside `credentials.json`, 0600 in 0700)
holds:

| Field | Meaning |
|---|---|
| `watch.address` | the remembered live address (local only, never printed) |
| `watch.name` | the safe display name captured at success |
| `watch.lastAuthenticatedAt` | when the watch last accepted this Mac's credential |
| `checkOnOpen` | the user's setting; on by default for the first remembered watch, a saved value is preserved |

Only a successful `pair`, a successful authenticated read, an upload completion or a successful
startup check writes the file; a failed attempt leaves the previous record. Demo mode never reads or
writes it. The temporary is 0600 from its first byte and a failed rename removes it.

On launch:

1. The record is loaded and its watch selected **before** any Bluetooth helper starts. Identity,
   saved pairing, sync history and cached area documents come from local files, so screens render
   while the watch is out of range.
2. With no record yet, a single unambiguous watch is restored locally without discovery: exactly one
   `persistent-auth-credential` for the configured account, or, with no persistent credential, exactly
   one desktop cache with a successful local read. Zero or multiple candidates select nothing;
   another account's fingerprint is not used. `last_seen` is never evidence.
3. An inferred watch is not written to `startup.json`; the next successful pairing or authenticated
   read makes it explicit. A history-only restore has `automaticCheck: false`, so it stays offline;
   an explicit off setting is preserved.
4. With the setting on and the saved credential still `paired`, the app makes **one**
   `Intent::Fetch(Device)` connection: submit the account, discover capabilities, close, never retry.
   It does not bind, pair, read an area, change trust or keep a socket.
5. Success records the watch again and ends `ready` with the link closed; the shell says **Ready**,
   never **Connected**.
6. An unanswered watch, missing/rejected credential or other failure keeps the saved pairing, last
   sync and every cached screen. The shell says **Offline** for an unanswered/failed check and offers a
   retry, or the Connect screen for a missing/rejected credential.

The check uses the same single watch-operation slot as a sync, upload, delete or pairing: a manual
operation already owning the watch makes the check a no-op, and the shell disables manual watch
controls while it runs. The stale-result fence and marker/link write happen under one state lock
(`complete_startup_success`/`complete_startup_failure`). The shell decides the automatic check once
per launch; toggling the setting afterwards neither re-runs it nor resets the phase.

App settings → **Startup** controls `checkOnOpen`; the explicit recovery button still runs one manual
check when it is off. `apps/desktop/src-tauri/src/startup.rs` tests a restart with no Bluetooth, the
zero/one/multiple credential and history fallbacks, account mismatch, `last_seen` not being evidence,
preserved off settings, phase-preserving toggles, missing credentials, operation-guard exclusion,
failure classification, private temporaries and the atomic fence; `lib/startup.test.ts` and the App
settings tests cover the Ready/Offline words, actions and switch.

## Pairing a watch this Mac has not paired

The Connect screen lists the watches macOS has paired, so a new watch would never appear there.
**Search nearby** runs one explicit inquiry (10 s, never automatic) through the helper's `scan` and
replaces the list with the merge of the paired devices and the found ones: a watch both paired and
found keeps its normal row, and one macOS has not paired comes back as `nearby` — a row with no saved
pairing that is still selectable. Choosing it starts the ordinary pair flow, whose first step bonds
the watch (`discovery().bond`) before the RFCOMM link opens, and the advertised name is remembered so
the registry resolves the model and the watch's profile from an address alone. Unknown names stay in
the list, marked unknown; an empty result leaves a hint instead of a silent empty panel. The backend
is `scan_nearby_devices` (`apps/desktop/src-tauri/src/commands/device.rs`); the merge and its sort are
a pure function tested there, and `lib/nearby.ts` holds the panel mapping the screen uses.

## Sync selection

The top bar's **Sync now** is a split control: the main button reads the saved selection and the
chevron opens the area menu.

| Area | Default | Feeds |
|---|---|---|
| `device` | on | Device identity, battery; also refreshes the capability map |
| `activity` | on | Today, Trends |
| `sleep` | on | Sleep night list, stages and score |
| `workouts` | on | Workouts list, samples and maps |
| `music` | on | Music library and upload checks |
| `files` | on | Sleep detail (TruSleep dictionary), workout GPS routes |
| `alarms` | off | Watch settings: alarm times |
| `watchfaces` | off | Watchfaces screen; Watch settings count |
| `apps` | off | Watch settings: installed apps |

Watch settings shows each event alarm's time, enabled flag and repeat days, and a next-alarm line
computed from the repeat mask rather than assuming tomorrow. A one-shot alarm has no date in the
watch's data, so the screen says that instead of inventing one. The alarm editor changes exactly one
existing event alarm's time, enabled flag and repeat days on the verified Watch Fit 4. **Live editing
is disabled until the hardware verification run**, and the screen says so; the simulator/demo path
stays editable. The backend enforces the live gate, model/capability/stale gates and returns an
unconfirmed error for a timeout or any full-list readback mismatch. It compares every sibling by
index, not just the target, because `08/01` replaces the list; see `docs/data/other.md`, "Alarms".

`p2p` is deliberately absent: it returns temperature, HRV, emotion and apnea, but no desktop screen
renders those, so offering it would only add a connection. `contacts` is not selectable either; Watch
settings shows its capacity from the reads it already has. The six standard areas are the old
`DEFAULT_SYNC_AREAS`; the three Watch settings areas are real reads the default run never requested,
so they stay opt-in. The capability map is captured from the device session
(`FetchOptions::capture_capabilities`); deselecting Device leaves it as of the last read.

`apps/desktop/ui/src/lib/sync-selection.ts` owns the model: key `fit-reader.sync-selection.v1`, value
`{"version":1,"areas":["device",…]}`. Every read validates it: unknown ids are dropped, duplicates and
order normalised to the menu's order, and unreadable JSON, a foreign version or an empty list fall
back to all six standard areas. The menu refuses to clear the last checkbox. Checkbox changes are the
saved default immediately; the menu has **Sync selected** and **Reset to default**, with no separate
save step. The choice is per Mac, not per watch; a less capable watch skips an area through its
capability gate.

Behaviour:

- **Main button** runs the saved selection; the label stays `Sync now` for the untouched default and
  otherwise shows the count (`Sync now · 4 of 6`, `· 6 of 6 + 1`, or `· all areas`). A dot marks a
  non-default selection when the narrow layout hides the label; the accessible name lists every
  selected area.
- **Menu** is a Radix dialog (the project has no popover dependency; the dialog gives focus trapping,
  Escape and a responsive width). It groups standard areas and Watch settings extras, explains that
  files reads routes and detailed sleep, and that Device refreshes capabilities. No duration estimate
  is promised.
- **Busy**: both halves are disabled while a sync, music upload or music delete owns the watch, with
  the label becoming Syncing / Uploading / Deleting. The selection cannot be edited mid-operation.
- **Background runs**: `openSync(areas, { background: true })` keeps the one-operation lock, progress
  events, history, final refresh and the top bar's pill and Cancel, but opens no progress dialog.
- **Scoped syncs are unchanged**: `openSync([...])`, Sleep's/Workouts'/Device's own syncs and
  Connect's first sync pass an explicit list through `resolveSyncAreas` and never the saved
  selection. Connect's first sync stays all six standard areas.
- **Counts** come from `run.areas`, so a scoped run says `2 of 3 read`, never `2 of 6`.
- Excluded areas in Sleep, Workouts and Device change an empty state from "not synced" to "not in your
  sync selection"; their sync buttons remain scoped. Music's not-read copy does not promise that the
  ordinary sync reads music when the selection leaves it out.

No Rust change is needed: `start_sync` already validates requested names, builds its report from them
and treats an empty list as `Area::ALL` (the UI never sends one); capability capture stays tied to the
device area. Tests: `lib/sync-selection.test.ts`, `components/SyncMenu.test.tsx`,
`components/AppShell.test.tsx`, `components/AppShell.background-sync.test.tsx`,
`components/SyncDialog.test.tsx`, `screens/Sleep.test.tsx` and `screens/Workouts.test.tsx`.

## Workouts history

The Workouts screen reads the real local store through `workouts()`; opening a filter, range or
comparison never starts a sync. `lib/workouts.ts` owns the arithmetic and `Workouts.tsx` renders it.

- **Range.** `range=week|month|year|all|custom` is URL state (default `week`), with `from`/`to` for
  `custom` and `at=YYYY-MM-DD` for a stepped past period. A preset change returns to the current
  period. Old links keep working: `30d` resolves to this month, `12m` to this year and `12w` to this
  week. All stored uses the oldest stored local start date, so sessions older than a watch's current
  sync window stay reachable without a new read. A custom range whose dates are missing, malformed
  or reversed falls back to the current week with a visible notice.
- **Periods.** Week, month and year resolve to their calendar period, clipped at today for the
  period in progress. The header shows `‹ label ›` beside the presets (`17–23 Nov 2026`,
  `November 2026`, `2026`); weeks start on Monday, `at` is the period's first day and is omitted for
  the current period, and Next is disabled because there is no future history. The previous/next
  anchors are `at` values, so stepping is another URL round trip rather than component state.
- **Navigation.** `kind`, `sort`, `range`, `at`, `from` and `to` stay in the query string and every
  detail link carries them. `WorkoutDetail`'s back links use the incoming query, so returning
  restores the list, including the stepped period, rather than resetting it.
- **Overview.** `sportPeriodOverview` renders an Overview panel above the sessions table: one row
  per sport over the whole selected period, scoped to the kind filter, with sessions, recorded
  time, distance and elevation gain. Only sports with a session in the period or its prior window
  are listed, so a sport that dropped to zero stays visible, and the panel has an empty state when
  neither window holds a session. When more than one sport is listed, a total row sums them. Each
  row carries the same figures for the previous equal period: one week, month or year earlier for a
  preset (the same span, so a month clipped at today compares with the matching days of the
  previous month), and the equally long span immediately before a custom range. All stored history
  has no prior period. Recorded time is the watch summary's workout duration, not moving time, so
  pauses may be included. A missing measure stays a dash; distances and durations are summed only
  when the watch recorded a positive value, while a recorded zero elevation gain stays `0 m`. If
  the prior window starts before the oldest stored session and that sport has no session there, its
  empty figures are unknown (`prior —`), not a measured zero.
- **Personal bests.** `personalBests` reads stored summaries only: longest recorded run and ride
  distance, and the biggest recorded outdoor climb. Indoor runs and rides count when the watch
  recorded a positive distance. Equal distances use the newer session, then the smaller id, as a
  deterministic tie break. It deliberately has no fastest 5K/10K, estimated load or recovery claim.
- **Comparison.** Picking a session limits the next pick to the same sport (`sameWorkoutSport`;
  broad running/walking/cycling/swimming variants group, while `other` needs the exact kind). Two
  selected sessions use the existing `workout(id)` detail read for duration, distance, pace or
  speed, average/max heart rate, elevation gain and splits. Summary measures stay visible when the
  split series is absent; only the split row says it was not recorded. A missing value is a dash.
- **Elevation in the list.** The desktop `WorkoutSummary` DTO exposes `elevationGainMeters` from
  `17/08` tag `0b`, because the sport overview and personal bests need it without opening every
  session's detail. The bindings are regenerated from the DTO.

Tests: `lib/workouts.test.ts` (calendar periods and their month/year/leap edges, future cap, legacy
range aliases, `at` round trips, Monday weeks, per-sport totals over the selected period and the
prior one, prior-only and unknown prior periods, missing measures, distance personal bests and their
tie break, same-sport comparison with and without splits), `screens/Workouts.test.tsx` (default
week, stepped period links, empty states, the overview above the table, one row per sport, the total
row, sport filtering, recorded-time wording, personal bests without range controls, link
preservation), `screens/Workouts.compare.test.tsx` (interactive same-sport selection and the detail
table) and `screens/WorkoutDetail.test.tsx` (the back link keeps the list query).

## Heart-rate zones

The workout screen derives time in five zones from the stored samples; App settings chooses how.
The choice is local (`fit-reader.prefs`, beside the theme and tile preferences), applies to every
workout and never writes to the watch.

| Setting | Default | Meaning |
|---|---|---|
| Method | `recorded` | Use the workout's own `hrZoneMethod`; fall back to `mhr` when it has none. |
| Method values | — | `mhr`, `hrr` or `lthr` force one of the three calculations. |
| Max HR | `age` | Huawei's 220 − age, with the age required (10–100); without one the observed maximum is used and reported as such. |
| Max HR alternative | — | `observed` is the second-highest workout maximum over the 30 days up to the workout (`hrMaxBaseline`), then the session maximum; `manual` stores a 60–250 bpm value. |
| Resting HR | `auto` | The session's minimum, the app's previous stand-in for resting HR. |
| Resting alternative | — | `manual` stores a 25–150 bpm value. |
| Custom thresholds | none | Optional Z1–Z5 lower-bound percentages per method; `null` uses the defaults below. |

Huawei Health uses the same `220 − age` base, then adjusts it for the session's posture: upright
takes nothing off, sitting 6 bpm, swimming 10 and other 5
(`HuaweiHeartRateZonesSpec.getHRCorrection`). The app applies that only to an age-based maximum; the
posture is the summary's `postureType` (`1` upright, `2` sitting, `3` swimming, `4` other) when it
sent one, else the workout kind mapped as `HuaweiWorkoutUtils.getHRZonePostureTypeByActivity` does
(cycling, indoor cycling and the rowing machine sit; both swims swim; yoga is other; running,
walking, hiking, indoor running and the elliptical are upright). A kind Gadgetbridge leaves
unmapped, such as strength or HIIT, gets no correction. The applied bpm comes back as
`hrMaxCorrection` and the workout card names it.

In the observed path an age, when set, also bounds the reading: an observation above `220 − age` is
treated as a spike and skipped, so the session maximum is used when it is under the limit and
otherwise `220 − age` becomes the reference. A stored max source is kept; a prefs record that
predates the setting starts on the age estimate. App settings and the workout card build their
zone config with the same `zoneConfigFromPrefs` helper, so the live preview cannot diverge from the
card.

Lower bounds come from Huawei/Gadgetbridge:

- **MHR** — 50, 60, 70, 80, 90 % of max.
- **HRR** — resting + 59, 74, 84, 88, 95 % of (max − resting).
- **LTHR** — threshold is resting + 85 % of (max − resting); zones start at 67, 80, 89, 97, 102 %
  of that threshold.

Zone N spans `[boundN, boundN+1)`; Z5 is open-ended and only capped for display/counting at 110 %
of max. A sample below Z1 is not counted. Each sample counts the time until the next sample (`t`),
capped at 60 seconds so a pause cannot inflate a zone; the final sample keeps the previous gap.
App settings shows the live bpm preview, and the workout card names the method plus where its max
and resting references came from. Invalid stored methods, sources, ages, bpm values or threshold
lists fall back without breaking the zones. Tests: `derive.test.ts` (the three method tables,
custom thresholds, recorded→fallback, every max-source resolution, each posture correction and its
kind mapping, gap caps and below-Z1 samples) and `prefs.test.ts` (valid round trip, the old record
without a source and damaged-value fallbacks).

## Incremental sync

The desktop no longer reads a fixed `since_days` window for every area. Each area starts at its newest
durable data point minus a safety overlap, clamped to `[now − since_days, now]`, **but only when
durable coverage proves the requested older part was already read**. `ACTIVITY_WINDOW_OVERLAP` is 3 h
and `SLEEP_WINDOW_OVERLAP` 36 h in `apps/desktop/src-tauri/src/sync/plan.rs`. A first sync, an empty or
migrated store, a wider `since_days`, a failed/partial read and the Sync menu's **Full resync** read
the full window. `FetchOptions::window_for(area)` returns the per-area override (or the shared window),
so the CLI's one window is unchanged; the report's `since`/`until` still describe the shared window.

**Durable coverage.** `source_coverage` (migration 6) stores one continuous interval per device and
source, `[continuous_from, covered_to]`, the window that source was successfully stored over. A row is
written only after the area's data reached the store, so a failed persist cannot narrow the next run.
A read starting after the stored `covered_to` is a gap and restarts the interval; an older
disconnected read does not displace the recent tail. A source narrows only when both
`continuous_from <= base.since` and (when the source has data) `covered_to >= newest stored point`.
Otherwise the area keeps the full window. This is what preserves first and backfill history:

| Situation | Result |
|---|---|
| First sync, fresh store, migrated store, wider `since_days` | full window (then covered) |
| Last area read failed, was cancelled or rejected by the store | full window for that source |
| Activity/basic sleep hit `max_records`, or a report is truncated/malformed | full window; the stored prefix is kept |
| Files sub-read errored, was skipped by a capability gate, used the legacy sleep fallback, held only stale records outside the window, or was an unsupported/partial stress file | that source, and therefore the shared Files window, stays full |
| Successful, untruncated read | narrows from the newest point minus the overlap (or from the covered end when empty) |

Coverage is per source: basic sleep (`07/0D`), the Files sleep document (dictionary or legacy),
stress and the trajectory listing never advance one another. The Files area has one `2C/01` window, so
it takes the earliest of its three sources; an uncovered source keeps the whole window open. On a
watch whose stress file is an unsupported version, `stress` coverage never forms and the Files window
stays full (only the trajectory/detail markers cut the per-workout transfers). Workout detail and
trajectory skips use per-workout markers, not coverage.

Per-area starts:

| Area | History used | Overlap | Coverage source | Decision |
|---|---|---|---|---|
| `activity` | `MAX(activity_minutes.ts)` | 3 h | `activity` | `07/0A` carries `since`/`until`; narrow when coverage covers `base.since` and the newest minute and the report is not truncated. The current hour is still backfilling. |
| `sleep` (`07/0D`) | `MAX(sleep_periods.end_ts)` | 36 h | `sleep-basic` | Narrow when coverage covers the window and the report is not truncated; a Files dictionary night never narrows this stream. A night spans midnight and is finalised in the morning. |
| `files` — sleep | `MAX(truesleep_nights.end_ts)` | 36 h | `files-sleep` | Narrow only with coverage from a parsed dictionary (`sleeps`) whose records cover the requested window; legacy fallback, capability skips and stale-only records do not count. |
| `files` — stress | `MAX(stress_intervals.end_ts)` | 36 h | `stress` | Narrow only with coverage from parsed `entries` that cover the window and whose announced file has no trailing partial record; an error, skip, unsupported version or stale-only/partial series does not advance it. |
| `files` — trajectories | oldest not-complete route | 36 h; old workout start when a route is missing | `trajectories` | Narrow only with coverage from a parsed `workoutFiles`; a missing route widens to that workout. |
| `files` overall | earliest of the three | — | — | One `2C/01` window; an uncovered source keeps it full, so a missing route is never hidden. |
| `workouts` — list | none (`17/07` is cheap) | — | — | Full run window, as before. |
| `workouts` — detail | `detail_complete = 1` | — | — | Skip only a workout carrying `detailComplete: true`; set the marker only after summary, samples and durable extras land. Missing/false/failed/dropped page means retry. |
| `files` — GPS/PDR | `trajectory_complete = 1` | — | — | Skip a trajectory already stored with parsed GPS (and no PDR error when PDR is requested). |
| `p2p` | none usable | — | — | Keep the full run window and document the gap. |
| `device`, `alarms`, `watchfaces`, `apps`, `music`, `contacts`, `capabilities` | none (no range read) | — | — | Keep the shared window. |
| `files` — ECG | — | — | — | Off in the desktop entirely (the payload split below). |

SpO₂ has no separate read: the per-minute value is in `activity_minutes` and the workout value is part
of workout detail.

**Merge semantics.** `activity_minutes` upserts by `(device, ts)` and keeps the newer non-null value;
`sleep_periods` upserts by `(device, start_ts, type_code)` and its delete is scoped to the record's own
start/end span, so a narrower sleep read cannot erase another night's periods;
`truesleep_nights` upserts by `(device, start_ts)` and `stress_intervals` by
`(device, start_ts, end_ts)`, both keeping a newer capture and never shrinking. Workout summaries merge
fields, samples upsert by `(device, workout, ts)` and extras replace per workout. The detail marker is
a proof: `detailComplete` is added only when the desktop asks and every requested page parsed, and
`persist_area` writes it after the summary, samples and extras finish; migration 7 cleared markers an
earlier build set from a summary alone, so those workouts are read once more. Regressions cover the
source split and conservative fallbacks (`recent_rows_without_coverage_keep_the_full_window`,
`basic_and_dictionary_sleep_coverage_are_independent`,
`a_partial_or_failed_read_does_not_cover_the_failed_source`,
`a_truncated_or_malformed_report_is_stored_without_claiming_coverage`,
`a_wider_since_days_keeps_the_full_window_until_it_is_covered`,
`a_proven_empty_files_source_still_narrows`, and the second-run idempotency test).

**Payload split and persistence.** `ReaderOptions` in `crates/huabridge-session/src/areas/mod.rs` has
`include_ecg_file` and `include_pdr_files`, both default `true` so every existing caller and CLI
semantics stay identical (builders `FetchOptions::with_ecg_file`/`with_pdr_files`). The desktop sets
both `false`: with ECG off and bit 106 set, the sub-read reports
`skipped: "ECG file was not requested by this sync"`; with PDR off the entry carries `pdr: None` and no
error, while the GPS budget/state machine and Fit 4 quirk 7 stay untouched. The CLI keeps the defaults,
so its `fetch files` output, raw files and `--ecg-samples` stay byte-compatible. Files stays last
(`fetch::order_areas`).

`fetch_areas_with_checkpoint` completes an `AreaRun` before inserting it into `FetchReport::results`;
`AreaCheckpoint::area_finished` receives it there, and the desktop's `StoreCheckpoint` calls
`persist_area` (cache document, typed rows, raw files) and `record_area` as soon as an area finishes.
A crash, cancel or later failure keeps every earlier area. `persist_area` is idempotent (the cache
write replaces the document and typed tables are keyed by time/number), and `StoreCheckpoint`
remembers what it wrote so the final bulk write skips those areas, their `sync_runs` rows and Files raw
files. A cancelled run reports `ok = false` but keeps its checkpointed areas.

**Full resync.** The Sync now menu's **Full resync** sends `SyncRequest.fullResync = true`; it ignores
per-area starts, coverage and the workout-detail/trajectory markers so every requested area reads the
full window and every detail is fetched again. It is the recovery path when a capability/model change
makes stored coverage less trustworthy. Per-area persistence checkpoints still run.

**Sync timing.** `HUABRIDGE_SYNC_TIMING=1` (only the literal `1`) turns on timing through the
dedicated `huabridge_sync_timing` tracing target, not `HUABRIDGE_TRACE=1`, so a timing-only run does
not pay for per-frame wire output. The CLI and desktop install the target from
`huabridge_session::fetch::sync_timing_enabled()`; the three switches (`SYNC_TIMING`, `UPLOAD_TIMING`,
`TRACE`) are independent. Lines are `sync timing area=…` (`connections`, `open_ms`, `read_ms`,
`pause_ms`, `total_ms`, and for Files `files`/`files_bytes`/`subreads`), `sync timing file
area=files subread=…` (`settings`, `sleep`, `sleepLegacy`, `stress`, `stressLegacy`, `ecg`,
`workoutList`, `workoutFiles`), `sync timing transfer … kind=gps|pdr`, `sync timing run …`, and, on
the desktop, `sync timing checkpoint area=…` and `sync timing persist …` (`store_ms`, `rows_ms`,
`fetch_ms`). Sub-read and transfer times are inside the area `read_ms`; do not add them to the totals.
The lines carry durations, counts, byte sizes, area names and fixed labels only — never an address,
account, credential, PIN, nonce, token, session key, file name, date or health value. When the switch
is unset the production path takes only a few monotonic timestamps and formats nothing; read order,
commands, deadlines, pauses and cancellation are unchanged (`sync_timing_does_not_change_the_read_order_or_the_report`).
The ignored simulator benchmarks (`sync_timing_benchmark`,
`sync_timing_desktop_benchmark` in `crates/huabridge-session/tests/session2_fetch.rs`) check
accounting offline and prove no Bluetooth throughput.

## Data source status

`source_status` (migration 8) answers a different question from `source_coverage`. Coverage says
which window the next sync may skip; status says what the last attempt of one source produced and
when that source last succeeded. It is written only after the area reached the store, so a rejected
write, an interrupted transfer or an unreadable file cannot claim a recent successful read.

| Source | Key | Where it comes from |
|---|---|---|
| Basic sleep | `sleep-basic` | the `sleep` area, `07/0C` → `07/0D` |
| Detailed sleep | `files-sleep` | the `files` area, the TruSleep dictionary or the legacy `sleep_state.bin` fallback |
| Stress | `stress` | the `files` area, `rrisqi_data.bin` or the old RRI files |

A missing row is `notSynced`. The other states are deliberately distinct:

| State | Meaning |
|---|---|
| `ok` | records were parsed and stored |
| `empty` | the watch answered successfully and had no records for the window |
| `stale` | records were parsed, but every one falls outside the requested window; the read is not proof of this window and does not update the last successful read |
| `unsupported` | the watch does not advertise the service, command, expanded bit or file |
| `unrecognized` | the file or document format is not one this app decodes |
| `failed` | the transfer, parse or read was interrupted, the report was truncated, or a stress series is incomplete/unknown |
| `notSynced` | the source was not attempted in the latest run (a dead link, a cancelled run or an excluded area) |

`empty` never becomes `0`, `0 min` or "no activity". It says the watch answered for that window and
had no records in it. `stale` is separate again: the Fit 4 dictionary can return old nights for a
recent request, and that is not a read of the requested window. A failed, unreadable or stale read
keeps the previous `lastSuccessAt` and its origin, so the screens can show "last read failed" or
"only older records" with the last successful read beside it, without pretending the new attempt
stored anything.

Basic sleep uses only codes `0x06` and `0x07`; a successful read of the Fit 4's daytime codes is
`empty`, not a zero-hour night. Detailed sleep is `ok` only when a parsed record overlaps the
requested window; an empty list is `empty`, and old-only records are `stale`. A legacy fallback is
named by its origin. Stress is `unrecognized` for the Fit 4's version 3584 because no decoder is
documented for that layout. A version-3 stress series is `failed` unless the actual downloaded
length is whole 66-byte entries and a credible nonzero declared size agrees; trailing bytes, a
declared size that disagrees with the download, or a zero declared size are incomplete or unknown
and never earn stress coverage. The old-sync RRI files are merged with the same rule: readable
entries stay, but one invalid/unknown file makes the merge incomplete and one unsupported file makes
it unrecognized; either keeps stress coverage open. The raw files stay in the store.

Sleep shows the basic and detailed states beside the night list and uses them for its empty state.
Trends shows the stress state above or instead of the stress chart. Diagnostics lists all three
sources with their last successful read, origin and requested window. The states are display and
diagnostic evidence only: `incremental_plan` and **Full resync** keep their coverage-only behaviour.

## Workout and daily export

The workout screen exports one stored session as GPX 1.1 or TCX 2.0, and Trends exports its selected
week, month or year as one daily CSV. Both commands read only the local store; they never connect to
the watch or make a network request. The **Export** / **Export CSV** button opens a dialog with the
format (for a workout), the range, the privacy note, **Save** and **Cancel**. Closing or cancelling
writes nothing.

The command chooses the destination; the webview never sends a filesystem path. Files land in
`<store data directory>/exports` (the directory is 0700 and each file 0600 on Unix), and the success
panel names the exact path and offers **Reveal in Finder**. This is the app-local save path because
the declared stack has no native save panel: `tauri` core, `tauri-specta` and the existing webview do
not expose a file picker, and neither `tauri-plugin-dialog` nor `tauri-plugin-fs`/`rfd` is a declared
dependency or permission. Adding one would be a dependency and capability change, so it was not
done; an IPC command that accepted a caller-supplied destination would broaden the privileged path
surface. The private folder plus Reveal is the documented deviation until a reviewed dialog plugin
is approved.

- **GPX** is offered only when every stored route point is usable: at least one point, a finite
  latitude/longitude in range and, when present, a finite altitude. It carries the position, optional
  altitude and time; the pause byte is not a GPX concept.
- **TCX** also handles an indoor workout. Garmin's [TCX 2.0
  schema](https://www8.garmin.com/xmlschemas/TrainingCenterDatabasev2.xsd) requires
  `TotalTimeSeconds`, `DistanceMeters`, `Calories`, `Intensity` and `TriggerMethod` in every lap, and
  none of them has a null lexical value. TCX is therefore offered only when the watch recorded a
  start, a positive duration, a non-negative distance and a calorie count in the schema's
  `unsignedShort` range. A missing distance or calorie count disables TCX with the reason in the
  dialog instead of writing a fake zero; a recorded zero (`Some(0)`) is a measurement and stays `0`.
  The activity carries one whole-workout lap because the watch does not record calories per section.
  Heart-rate, cadence, altitude and the GPS position are emitted only when recorded. `Intensity` and
  `TriggerMethod` use the schema's neutral values; `AverageHeartRateBpm`/`MaximumHeartRateBpm` are
  omitted when no usable sample exists. The full output validates against the Garmin XSD.
- **Daily CSV** is one row per local day for the exact inclusive `from`/`to` window the Trends chart
  requested, from the same `daily_metrics` query. The header names every unit (`caloriesKcal`,
  `distanceMeters`, `heartRateBpm`, `spo2Percent`, …). A missing measurement is an empty cell; a
  recorded zero stays `0`.

All three files contain personal health data (a GPS export also contains the recorded route). They are
never written to the trace, the log or an error message, and should be shared deliberately.
