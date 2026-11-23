# Desktop route map tiles

How the workout route map decides whether it may contact a tile server, what the app promises
about the provider, and the parts of the public OpenStreetMap service that this build cannot
verify offline.

## Default and preference

- The route is always drawn from the watch's GPS track, with or without tiles. With tiles off,
  MapLibre renders only an opaque ground colour and the route line; no network request is made.
- `fit-reader.prefs` stores `mapTiles` and `tileUrl`. `mapTiles` is `false` on a fresh install.
  Settings and the route panel both write the same value, so an opt-in from one workout is the
  preference the other screens see, and turning it off at the route stops the requests at once.
- The route panel is the direct control: **Show map tiles** opens a warning that names the host
  and says nothing has been requested yet. Only **Load tiles** saves the preference and gives the
  map a tile URL. The panel and Settings can both turn tiles off.
- `tileUrl` defaults to `https://tile.openstreetmap.org/{z}/{x}/{y}.png`. It is editable so a
  self-hosted or commercial provider can replace it without a new build (also recommended by the
  OSM policy). A URL is used only if it parses, uses `https://` (plain `http://` is allowed only
  for loopback), contains `{z}`, `{x}` and `{y}`, and carries no credentials. An unusable stored
  URL falls back to route-only, explains why, and offers **Reset tile URL** (back to the OSM
  default, tiles left off until opted in again) plus a link to Settings; it never reaches MapLibre.

## What is sent

With tiles on, MapLibre requests the raster tiles for the visible viewport and zoom level from the
configured host. The request contains the tile path plus the app's request headers, including the
app-identifying User-Agent; the GPS track is not posted anywhere. The provider can infer the area
around the route from the requested tiles, which is why the warning precedes the first request.
Tiles are held only by the webview's normal HTTP cache; the app does not prefetch, pre-seed or save
areas for offline use.

## Provider naming and attribution

- Only the exact host `tile.openstreetmap.org` over HTTPS is called OpenStreetMap. The map shows
  “© OpenStreetMap contributors” with a link to <https://www.openstreetmap.org/copyright>.
- Every other URL is labelled a **custom tile server** with its hostname. The app does not know
  that server's identity, licence, privacy terms or attribution requirements, so it does not
  reuse OSM attribution or claim OSM in the label. A note in the warning says so explicitly.
- Attribution is never collapsed: MapLibre's attribution control is created with
  `compact: false`, and the warning/active note names the provider before and after opt-in. This
  matches the OSM policy requirement not to hide attribution behind a toggle.
- External links are ordinary anchors with the correct `href`, `target="_blank"` and
  `rel="noopener noreferrer"`; the URL is also in the link title. There is no injected
  `window.open` handler or click interception. The Tauri shell has no opener plugin, so whether a
  packaged build hands these links to the system browser is still a runtime check; the app never
  navigates its own webview to them.

## Public OpenStreetMap service expectations

Verified against the OSM Foundation Tile Usage Policy
(<https://operations.osmfoundation.org/policies/tiles/>) while writing this:

- The URL must be exactly `https://tile.openstreetmap.org/{z}/{x}/{y}.png`; other subdomains may
  be withdrawn. This app's default matches, and any other host is treated as custom.
- Visible licence attribution is mandatory. This app shows it on the map and in the route panel.
- The service is donation-funded and best-effort: no SLA, and access may be blocked without notice.
- No bulk downloading, prefetching, offline area downloads or automated pan/zoom. The app only
  loads the viewport a person is looking at.
- Caching must honour HTTP headers (or at least seven days if the cache cannot read them); browsers
  with default settings satisfy this. The app adds no no-cache headers.
- Apps should send an identifiable, stable User-Agent naming the app (or an automatic platform
  `X-Requested-With` app ID) and web pages a valid `Referer`. The policy permits a browser's
  default User-Agent for web content, but packaged desktop apps are expected to identify
  themselves. This app's main window sets
  `userAgent: "HuaweiWatchDesktop/0.1.0"` in `tauri.conf.json`, replacing the WebKit default for
  every request (tiles and any future remote content). Keep the name stable and bump the version
  with a release; do not randomise it.
- Be able to switch providers without a software update. `tileUrl` is editable for this reason.

### Unresolved in this build

A packaged Tauri app renders through WKWebView, not a normal browser tab. The main window now
declares the app-identifying User-Agent above, which is the policy's native-app requirement, but
whether WKWebView forwards that exact header, and what `Referer` it attaches for requests from the
`tauri://localhost` origin, can only be confirmed by inspecting a packaged build's traffic. The
policy expects a valid HTTP `Referer` from web pages and treats native apps without one as
acceptable, but traffic the operators cannot identify or contact may be blocked.

Caching is left to WKWebView's default HTTP cache, which should honour the tile server's
`Cache-Control`/`ETag` headers; the app sends no no-cache headers and does not prefetch. Whether
the packaged webview really keeps tiles for the policy's seven-day minimum is likewise a runtime
check, not something the offline tests can prove.

Until those headers and cache behaviour are verified on a packaged build with a synthetic route,
public `tile.openstreetmap.org` use remains best-effort. If tiles are blocked, the route panel
removes the layer and stays route-only; a user who needs reliable tiles should point `tileUrl` at
a provider they control or one whose terms they have checked. Do not retry or prefetch around a
block.

The User-Agent has no contact URL or email; the policy only recommends one. Add contact details
if the app is distributed beyond personal use. See the policy at
<https://operations.osmfoundation.org/policies/tiles/>.

## CSP and network feasibility

- `apps/desktop/src-tauri/tauri.conf.json` currently sets `app.security.csp` to `null`: no CSP is
  injected, so the webview's HTTPS tile requests are not blocked and Tauri 2 needs no URL
  allowlist for them.
- This change deliberately does not add a CSP. Adding one only for tiles would either be a narrow
  policy for one host (and break when the user edits `tileUrl`) or a broad wildcard, which would
  weaken the app-wide policy. If the app adopts a CSP later, route tiles need at least:
  - `img-src https://tile.openstreetmap.org` (image fallback path),
  - `connect-src https://tile.openstreetmap.org` (MapLibre fetches raster tiles),
  - `worker-src 'self' blob:` for MapLibre's worker,
  plus the same entries for any configured custom host, derived from `tileUrl` rather than a
  wildcard.
- CORS is not an app-side switch: MapLibre loads raster tiles through the webview. OSM's raster
  responses allow cross-origin image use; a custom host must do the same or its tiles fail. The
  failure path below is what the user sees.

## Failure fallback

A MapLibre error — a failed tile, a failed style, or a canvas/WebGL construction failure — is
reported once to the route panel. The canvas is cleared from the container immediately so a
half-initialised map cannot cover the SVG sketch, any raster source/layer is dropped so no further
tiles are requested, and the panel replaces the map with the route sketch. The banner distinguishes
“Map tiles did not load” from “The map canvas could not start”, and the note no longer claims tiles
are on when they are not.

Nothing is retried automatically: the retry counter is bumped only by **Try again**, which mounts a
new MapLibre instance. The route panel is keyed by workout ID, provider URL and tile preference, so
a warning, failure or retry from one workout cannot carry over when the router reuses the screen
for the next one.

## Tests and validation limits

- `apps/desktop/ui/src/lib/map-tiles.test.ts` covers provider naming, the OSM attribution link,
  custom-host handling, rejection of empty, unparsable, non-HTTPS, placeholder-less and
  credential-bearing URLs, and that the Tauri main window keeps an app-identifying User-Agent.
- `MapTiles.test.tsx` checks the warning text, the “nothing has been requested yet” claim, the OSM
  policy/attribution links, and that a custom provider is never labelled OpenStreetMap.
- `route-map-instance.test.ts` drives a mocked MapLibre `Map` with synthetic coordinates: no tile
  source without a URL, the raster source/attribution with one, one-shot tile failure that hides
  the canvas and stops requests, constructor failure, and no automatic remount.
- `route-map-state.test.ts` covers the warning/failure/retry state machine and asserts that a
  failure never increments retry and that the panel key changes with workout, provider or toggle.
- `RouteSketch.test.tsx` and `WorkoutDetail.test.tsx` use synthetic coordinates and assert the
  default route-only screen contains no tile host, plus the invalid-URL reset and tiles-on states.
- The UI harness has no jsdom or WebGL, so no test mounts the React map component or clicks the
  live warning; those paths are covered by the mocked MapLibre instance and the SSR state tests.
- No test contacts a tile service, opens a GUI, or reads a watch/sample. The packaged app, the
  actual WKWebView headers, CORS and OSM acceptance cannot be validated offline; that remains a
  manual check with a synthetic route and tiles explicitly enabled.
