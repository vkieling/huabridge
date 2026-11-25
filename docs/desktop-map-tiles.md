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

## Route colour, casing and split markers

- The map line is a vivid magenta-red tuned for cartography, never the chart teal: `--map-route`
  is `#d1196a` in the light theme and `#df1470` in the dark theme. Teal sits too close to OSM's
  water and desaturated road greys, especially when tiles are drawn at 0.82 opacity and −0.25
  saturation.
- The line is 3.5 px over a roughly 5.5 px casing, `--map-route-casing`: white `#ffffff` in the
  light theme and near-black `#14161a` in the dark theme. A dark casing gives the magenta a clean
  edge on light raster tiles and fades into the dark ground; a white one would vanish on the
  tiles. White marker numbers stay above 4.5:1 on both fills, and the line itself stays above
  3:1 against the ground and the light OSM water tone.
- The start/end dots use the same two tokens (start filled with the route colour, finish filled
  with the casing and outlined with the route). The sketch-first legend swatch also names the map
  line, so it uses `--map-route` with the casing ring.
- A theme change recolours the existing MapLibre style — ground, casing, line and both dots — in
  place. It does not remount the map, recreate the camera or drop loaded tiles.
- Kilometre splits are placed from `WorkoutSplit.endSeconds`, which is the same workout-relative
  second count as `GeoPoint.t` (both are seconds from the workout start). A boundary inside the
  sample interval is fractional; the marker is where the straight line between the two route
  points bracketing that time puts it.
- A split with an end time outside the route's range is skipped, as is one whose bracketing route
  points are more than 60 seconds apart: that is a GPS pause or loss, and interpolation across it
  would invent a place. The route is sorted by time on a copy; the caller's array is untouched.
- The last split is skipped when its marker would land within 10 m of the finish dot, which is the
  usual case for the final full remainder. It is still drawn when the track ends elsewhere.
- Markers are HTML elements (an 18 px numbered disc, route fill, white number, casing ring) added
  through MapLibre's marker API. They use `role="img"` and labels such as `Split 3, km 3` or
  `Split 4, final 0.30 km`, have `pointer-events: none` so they cannot swallow a drag, and are
  removed when the map is destroyed or fails. Their colours come from CSS variables, so a theme
  change needs no marker rebuild. Because they are HTML, MapLibre requests no glyphs or fonts for
  them and no network request is added.
- The no-tile/failed sketch draws the same casing, line, dots and numbered discs at the same
  interpolated positions with the same token-driven CSS. A 21+ split run shows every disc at every
  zoom; at 18 px they remain legible without thinning.
- Long map overlays keep the markers inside the frame: they live in the MapLibre canvas container,
  which the frame clips in both its collapsed and expanded states.

## What is sent

With tiles on, MapLibre requests the raster tiles for the visible viewport and zoom level from the
configured host. The request contains the tile path plus the app's request headers, including the
app-identifying User-Agent; the GPS track is not posted anywhere. The provider can infer the area
around the route from the requested tiles, which is why the warning precedes the first request.
Tiles are held only by the webview's normal HTTP cache; the app does not prefetch, pre-seed or save
areas for offline use.

MapLibre loads the raster tiles itself from the configured URL, so its normal headers, CORS and
HTTP cache behaviour apply unchanged. The app listens to native MapLibre map events for readiness:
the `data` event names a raster tile only after that tile is in `state: "loaded"` with a GPU
texture the painter can draw. A configured preference, a queued request or the style's `load` event
is not readiness; the panel switches to "tiles on" only after a texture exists.

## Basemap readiness

- The legend and panel say **loading tiles from &lt;host&gt;** (or **requesting map tiles from
  &lt;host&gt;**) while the map is starting. They do not name OpenStreetMap, show its attribution,
  or say "Map tiles on" until a tile texture is on the canvas.
- Readiness comes from MapLibre's own tile `data` event carrying a loaded tile with a GPU texture,
  not from the saved preference, the style `load` event or the fact that requests were queued. A
  map whose container has no drawable size reports a canvas failure instead.
- A new map instance (a retry, a tile-source change or a workout change) resets readiness to
  "requesting". A theme change recolours the existing style in place instead of remounting, so it
  keeps the camera, the loaded tiles and the readiness state.
- When the first tile texture arrives, the panel switches to the provider attribution and the
  legend names OpenStreetMap (or the custom host). The map's attribution control is already
  present, uncollapsed.
- A single missing tile after the basemap is visible is tolerated and leaves a hole; it is not a
  reason to remove the whole map. While nothing has a texture yet, one or two failed tiles are also
  tolerated (edges and transient errors), but three failures before any tile texture, or ten
  seconds without a texture, move the screen to the sketch fallback.
- These bounds are not retries. If the fallback is reached, no further tile request is made by the
  app and the panel offers **Try again**, which mounts a new instance only when a person asks.

## Provider naming and attribution

- Only the exact host `tile.openstreetmap.org` over HTTPS is called OpenStreetMap. The map shows
  “© OpenStreetMap contributors” with a link to <https://www.openstreetmap.org/copyright>.
- Every other URL is labelled a **custom tile server** with its hostname. The app does not know
  that server's identity, licence, privacy terms or attribution requirements, so it does not
  reuse OSM attribution or claim OSM in the label. A note in the warning says so explicitly.
- Attribution is never collapsed: MapLibre's attribution control is created with
  `compact: false`, and the warning/active note names the provider before and after opt-in. This
  matches the OSM policy requirement not to hide attribution behind a toggle.
- The control is themed from app tokens rather than MapLibre's translucent white strip: an opaque
  `--surface` background, `--muted` text and `--accent-ink` links in both themes. That keeps the
  attribution readable in the dark theme (light text on the dark surface) and leaves the page's
  own text colour out of the map's controls.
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

A MapLibre error — three failed tiles (404, blocked or an undecodable image) before any texture,
no texture within ten seconds, a failed style, or a canvas/WebGL construction failure — is reported
once to the route panel. The canvas is cleared from the container immediately so a half-initialised
map cannot cover the SVG sketch, any raster source/layer is dropped so no further tiles are
requested, and the panel replaces the map with the route sketch. The frame itself stays mounted, so
a map that fails while the overlay is expanded keeps that expansion and its focus. The banner
distinguishes “Map tiles did not load” from “The map canvas could not start”, and the note no
longer claims tiles are on when they are not. A single missing tile after the basemap is visible is
left as a hole instead of failing the map.

Nothing is retried automatically: the retry counter is bumped only by **Try again**, which mounts a
new MapLibre instance. The route panel is keyed by workout ID, provider URL and tile preference, so
a warning, failure or retry from one workout cannot carry over when the router reuses the screen
for the next one.

## Expanding the route

- **Expand map** sits in the route frame for any track with at least two points; a session without
  a route renders no frame, so it offers no expand action.
- Expansion is an in-app, fixed, near full-window overlay. The same frame, sketch and MapLibre
  instance are reused, so the camera and any loaded tiles carry over instead of a second map
  mounting. A `ResizeObserver` calls `map.resize()` when the frame changes size.
- Collapsed, the frame is a labelled `region`, so the Expand and map controls keep their button
  semantics; the sketch is decorative. Expanded it is a modal dialog with `Tab`/`Shift-Tab`
  contained inside it. **Close map** and `Escape` are the exits; focus moves to Close on open and
  returns to the Expand control afterwards. The app's `.sheet-scroll` container and the page body
  are both locked while expanded.
- **Fit route**, zoom in and zoom out are inside the frame and act on the same instance. A failed
  or tile-less route keeps the sketch frame and its independent expand action, without map
  controls.
- Tile links on the workout screen and in the route panel point to `/app-settings#maps`, which the
  settings lane owns.

## Tests and validation limits

- `apps/desktop/ui/src/lib/map-tiles.test.ts` covers provider naming, the OSM attribution link,
  custom-host handling, rejection of empty, unparsable, non-HTTPS, placeholder-less and
  credential-bearing URLs, and that the Tauri main window keeps an app-identifying User-Agent.
- `MapTiles.test.tsx` checks the warning text, the “nothing has been requested yet” claim, the OSM
  policy/attribution links, and that a custom provider is never labelled OpenStreetMap.
- `route-map-instance.test.ts` drives a mocked MapLibre `Map` (and `Marker`) with synthetic
  coordinates: no tile source without a URL, attribution with one, a loaded tile with a GPU
  texture as the only readiness signal (style load and requests do not count), one missing tile
  tolerated, several failures before any texture falling back, the bounded no-texture wait, a
  zero-sized frame, constructor failure, no readiness after destroy, in-place theme recolouring,
  casing-before-line layer order, numbered marker count/labels, marker removal on destroy, and no
  automatic remount.
- `route-splits.test.ts` covers exact interpolation, out-of-range and over-60-second gaps, a
  reversed route that must not be mutated, the 10 m finish rule for the last split, a 21-split
  long run, zero splits and the partial-split label.
- `derive.test.ts` keeps the existing split distances, pace, elevation and heart-rate numbers and
  adds the workout-relative `endSeconds` values, including the partial final split.
- `RouteSketch.test.tsx` checks the casing and token classes and that split discs appear at the
  projected positions.
- `route-map-state.test.ts` covers the warning/readiness/failure/retry state machine and asserts
  that a failure never increments retry and that readiness is dropped by failure, a new preference
  or a retry.
- `RouteMapFrame.test.tsx` checks the sketch-only frame still offers Expand and that map controls
  appear only with a live canvas.
- `RouteSketch.test.tsx` and `WorkoutDetail.test.tsx` use synthetic coordinates and assert the
  default route-only screen contains no tile host, that tiles-on names the host only while
  requesting, plus the invalid-URL reset state and the `/app-settings#maps` link.
- The UI harness has no WebGL and the jsdom lifecycle tests do not mount the React map component, so
  no test mounts the map or clicks the live warning; those paths are covered by the mocked MapLibre
  instance and the SSR state tests.
  A headless-Chrome run against the production bundle and a loopback tile server was used during
  development to check the frame size, native tile textures, legend, expand/close, focus and Escape; it is not
  part of the gate.
- No test contacts a tile service, opens a GUI, or reads a watch/sample. The packaged app, the
  actual WKWebView headers, CORS and OSM acceptance cannot be validated offline; that remains a
  manual check with a synthetic route and tiles explicitly enabled.
