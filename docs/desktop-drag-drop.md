# External drag and drop into the desktop app

How a public link dragged from Safari, Chrome or another browser, or an audio file dragged from
Finder, reaches the Music screen. The native change is one window setting; the webview does the
forwarding. The Music screen's own drop listener and prefill behaviour are the UI lane's work; this
page records the native prerequisite, the data contract that listener should follow, and the manual
packaged-app smoke test.

## Native setting

`apps/desktop/src-tauri/tauri.conf.json` sets `"dragDropEnabled": false` on the `main` window.

Tauri's built-in drag/drop handler is enabled by default. On macOS it only understands Finder file
lists (`NSFilenamesPboardType`), while a browser link lives on the pasteboard as a URL
(`public.url` / `NSURLPboardType`) plus text types. The handler is installed for the whole webview
and tells AppKit the drop was handled, so the webview's own HTML5 drop path never runs. Tauri's
`drag-drop` event carries `paths: string[]` only, so there is nothing to recover from it either: a
browser link arrives as an empty path list.

Turning the setting off removes that handler. Wry's no-handler default returns `false`, which makes
the overridden `draggingEntered`, `draggingUpdated` and `performDragOperation` call WKWebView's own
implementation, restoring standard HTML5 drag and drop. The same setting is what Tauri documents as
required for HTML5 drag and drop on Windows, where the native handler replaces WebView2's drop
target. It maps to `WebviewBuilder::disable_drag_drop_handler`, not `WindowBuilder::drag_and_drop`.

Versions inspected for this decision: Tauri `2.11.6`, wry `0.55.1`, tao `0.35.3`
(`Cargo.lock`), macOS `27.0.1`.

### Why not use Tauri's drop event

`tauri::DragDropEvent` (and `webview.onDragDropEvent()` in JavaScript) reports file paths for
Finder drops. It has no URL or text payload, and enabling it suppresses the HTML5 events. A
second native handler written in Rust/Objective-C could read the pasteboard URL, but that is more
code, is platform-specific, and still needs a path from Rust into the Music screen. HTML5
DataTransfer is the supported route on all three desktop platforms and needs no new dependency,
command, capability or IPC type.

## What changes for files and the picker

- **File picker:** unchanged. The Files tab uses a hidden `<input type="file">`; Tauri's handler
  only participates in drag and drop. Disabling it does not affect the native open panel or the
  input's `change` event.
- **Dropped audio file:** now arrives as a normal HTML5 `File` with a name and readable bytes
  (`file.arrayBuffer()`), not as a Tauri-scoped path. The Files tab should reuse its existing
  `choose()` path so title/artist, `checkTrackFit`, the estimate and the one confirmation dialog
  remain the only upload route. There is no absolute path to display or store, which is also the
  privacy-safe shape.
- **No native path consumer:** the UI has no `onDragDropEvent` listener, no `convertFileSrc`, no fs
  or asset-protocol plugin, and no command that takes a dropped path, so removing Tauri's
  drop-time file scopes regresses nothing.
- **Navigation guard is now the UI's job:** WKWebView's default action for an unhandled drop is to
  open the dropped URL or file. The shell listener must call `preventDefault()` on `dragover` for
  candidate drops and on every `drop`, including invalid ones. Without that guard a drop can replace
  the app with a browser page even though the Music screen has a listener somewhere else.

## Data contract for the Music screen listener

The native layer only guarantees that the events fire. The listener should treat everything in the
DataTransfer as untrusted input from another application.

1. **Sniff types while dragging.** `dragover` can read `event.dataTransfer.types` (the data itself
   is protected), so use it to decide whether to `preventDefault()`. WebKit exposes only the
   standard DOM-safe types: `text/plain`, `text/html`, `text/uri-list`, plus `Files` when files are
   present.
2. **Links first.** On `drop`, read `text/uri-list` before `text/plain`:
   - split on CRLF or LF, trim each line, skip empty lines and lines beginning with `#` (RFC 2483);
   - take the first value that parses as an absolute `http:` or `https:` URL;
   - fall back to `text/plain` only when the whole value is one such URL (so dragged sentences are
     not treated as links);
   - optionally fall back to the first `a[href]` parsed from `text/html`, still restricted to
     `http(s)`.

   Do not accept `javascript:`, `data:`, `file:`, `blob:` or custom schemes, URLs with embedded
   credentials, or unbounded strings. WebKit itself suppresses `file:` URLs when a pasteboard also
   contains a file.
3. **Files next.** If `Files` is present, use `event.dataTransfer.files` (or `items` of kind
   `file`). Filter to the audio formats the Files tab already accepts and route to
   `?tab=files`. If the drag contains both a file and a URL, prefer the file for the Files tab;
   a link drag from a browser has no `Files` entry.
4. **Route, do not fetch.** A dropped provider-shaped URL should open the matching Music tab
   (YouTube & Music, Spotify, Apple Music) with the link filled into that tab's input. An
   unsupported URL should produce an in-app notice and leave the current screen usable. Do not
   start yt-dlp, spotDL, a page request or any other network work merely because a link was
   dropped; the existing notice/consent gate and the user's Resolve/Download action stay in front
   of all network work. The exact prefill mechanism (router state, app event or context) belongs to
   the UI lane; it must not open a second window or navigate the webview away from the app.
5. **Files route too.** A dropped audio file should open Music → Files with the same chosen-file
   state as the picker. No upload is started; the confirmation dialog remains the only place
   `confirmed: true` is set.
6. **Always consume the drop.** Even when there is no usable URL or audio file, `preventDefault()`
   and show a short reason. Dropping onto any route, including Today or the empty shell, must not
   navigate the webview to the dropped URL or `file://` path.

Safari and Chrome on macOS both expose a dragged link through WebKit as `text/uri-list` (WebKit
maps `public.url` / `NSURLPboardType` to it); `text/plain` is the portable fallback. The exact mix
of `text/html` and URL text can vary by browser, page and whether the drag started in the address
bar or on an anchor, which is why the order above is explicit.

## Platform notes

| Platform | Expected behaviour with this setting | Status |
|---|---|---|
| macOS (WKWebView) | Browser link or address-bar URL reaches HTML5 `drop` as `text/uri-list`; Finder file reaches it as `File`; picker unchanged | Statically supported; manual smoke test pending |
| Windows (WebView2) | Tauri documents this setting as required for HTML5 drag and drop; URL text and `File` drops use the browser path; picker unchanged | Expected; not run here |
| Linux (WebKitGTK) | GTK/WebKitGTK handles the drop natively; URL text and `File` drops as on macOS | Expected; not run here; X11/Wayland drag sources still need a manual check |

Windows and Linux have no special native code in this change; the same window setting applies. Do
not add a platform-specific override without a failing smoke test on that platform.

## Manual packaged-app smoke test

This test uses demo mode, synthetic fixtures and public/example URLs only. It never opens
Bluetooth, reads an account or credential file, sends a watch command, or requires Huawei Health.
The link fixtures deliberately use fake IDs and must not be resolved; a drop is expected to
prefill, not to fetch.

### Build the packaged demo app

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
(cd apps/desktop/ui && npm ci && npm run build)
(cd apps/desktop/src-tauri && ../ui/node_modules/.bin/tauri build --config tauri.bundle.conf.json --bundles app)
```

No helper staging is needed for demo mode. Launch it as the person running the test:

```sh
HUAWEI_DESKTOP_DEMO=1 "target/release/bundle/macos/Huawei Watch.app/Contents/MacOS/huawei-desktop"
```

Confirm the packaged window is the demo app (`SIM Fit 4 (demo)` in the device list) before dropping
anything.

### Fixtures

Write the fixtures under `target/` (ignored by git; do not use `samples/`):

```sh
mkdir -p target/drop-smoke
python3 - <<'PY'
import math, struct, wave
with wave.open("target/drop-smoke/tone.wav", "wb") as out:
    out.setnchannels(1)
    out.setsampwidth(2)
    out.setframerate(8000)
    frames = b"".join(
        struct.pack("<h", int(2000 * math.sin(2 * math.pi * 440 * i / 8000)))
        for i in range(8000)
    )
    out.writeframes(frames)
PY
cat > target/drop-smoke/links.html <<'HTML'
<!doctype html>
<meta charset="utf-8">
<title>Drop smoke links</title>
<p><a href="https://www.youtube.com/watch?v=aaaaaaaaaaa">YouTube-shaped fake link</a></p>
<p><a href="https://open.spotify.com/track/0000000000000000000000">Spotify-shaped fake link</a></p>
<p><a href="https://music.apple.com/us/album/drop-smoke/0000000000?i=0000000001">Apple Music-shaped fake link</a></p>
<p><a href="https://example.com/drop-smoke">Unsupported example link</a></p>
HTML
printf 'not audio\n' > target/drop-smoke/not-audio.txt
```

Open the page in the browser under test:
`open -a Safari "$PWD/target/drop-smoke/links.html"` or the same with
`-a "Google Chrome"`.

### Cases and expected results

Record the actual result next to each row. The expected result assumes the UI lane has added the
shell listener described above; until then the native setting alone cannot make a link appear in
the Music screen.

| # | Action | Expected | Actual |
|---|---|---|---|
| 1 | Safari: drag the YouTube-shaped anchor onto the Music screen | App comes forward, YouTube & Music tab opens with the fake URL in its input; no request starts; Safari does not open a new page | Pending |
| 2 | Safari: drag the Spotify-shaped anchor onto the app | Spotify tab opens with the fake URL filled in; no spotDL/network run | Pending |
| 3 | Safari: open `https://example.com/`, select the address-bar URL and drag it onto the app; repeat with the `file://` fixture page | The public URL is refused/forwarded as unsupported without a request; a `file://` address is refused in-app and never opened | Pending |
| 4 | Chrome: repeat cases 1–3 | Same result; address-bar and anchor drags both reach the app | Pending |
| 5 | Drag the Unsupported example link onto Today | App stays on Today (or shows the Music drop notice); it does not navigate to example.com; no crash | Pending |
| 6 | Drag any fixture link onto empty shell space / the header | Same as case 5: consumed, no webview navigation | Pending |
| 7 | Music → Files: drag `target/drop-smoke/tone.wav` onto the Files panel | Chosen-file row appears with title `tone`, artist `Unknown artist`, format `wav`, fit passes; nothing is uploaded | Pending |
| 8 | Music → Files: press the file-input control and pick the same `tone.wav` | Native picker still opens and the same chosen-file row appears; picker is not regressed | Pending |
| 9 | Drag `not-audio.txt` onto Files | Refused with an in-app format/size reason; no upload, no `file://` navigation | Pending |
| 10 | Drag `tone.wav` or a link onto another screen, then return to Music | The other screen does not navigate away; the Music tab still works and no queued upload was created | Pending |

For a watch-visible check, build with a live bundle only when the person has separately authorized
it. This smoke test deliberately stops before upload; demo mode's simulator upload is not needed to
prove that the drop reached the Files tab.

### Optional native-only capture probe (development build)

If the UI listener is not ready and the packaged app cannot be inspected, run a development build
and open its Web Inspector (Safari → Develop → the app's webview). In the console, add a
temporary capture listener:

```js
for (const type of ["dragenter", "dragover", "drop"]) {
  window.addEventListener(type, (event) => {
    event.preventDefault();
    console.log(type, [...event.dataTransfer.types],
      type === "drop" ? {
        uri: event.dataTransfer.getData("text/uri-list"),
        text: event.dataTransfer.getData("text/plain"),
        files: [...event.dataTransfer.files].map((file) => file.name),
      } : "");
  }, true);
}
```

Then repeat Safari/Chrome cases 1–4 and a Finder file drag. This only proves the webview receives
HTML5 events and which types it receives; it is not a substitute for the packaged test and must not
be left in production code. It prints only the public fixture URLs and file names.

### Static checks recorded now

Run from the repository root:

```sh
jq -e '.app.windows[0].dragDropEnabled == false' apps/desktop/src-tauri/tauri.conf.json
grep -rn "onDragDropEvent\|drag-enter\|drag-drop" apps/desktop/ui/src || true
grep -rn "convertFileSrc\|asset:\|tauri-plugin-fs\|plugin-fs" apps/desktop/ui/src apps/desktop/src-tauri || true
```

Expected: the config check exits 0; the two greps find no native drop consumer, fs plugin or asset
protocol use. The UI's File picker is one `<input type="file">` in
`apps/desktop/ui/src/screens/music/FilesSource.tsx`.

### Actual versus pending

- **Actual (this change):** the window setting, source-level justification against Tauri/wry, the
  no-native-consumer check, the JSON parse check, and the version record above.
- **Pending:** every row of the table, on macOS Safari and Chrome, and all Windows/Linux checks.
  This lane did not launch the desktop app, open a watch connection or use the account; runtime
  proof is intentionally left to the integration/manual pass.

## Limitations and follow-ups

- The smoke test depends on the UI lane's shell-level drop listener and Music prefill. Until that
  lands, a dropped link may be consumed by the browser default or produce no visible result.
- WebKit's `getData` protection rules mean `text/plain` can be empty when the pasteboard also
  contains files; the Files branch must not try to treat an empty `text/plain` as a URL.
- A browser may put a page title in `text/plain` while the URL is only in `text/uri-list`; that is
  why URL list wins. Conversely, some non-browser sources only provide `text/plain`, which the
  single-URL fallback covers.
- There is no absolute file path after this change. If a future feature needs one, it must add a
  native path handler plus an fs plugin and would be incompatible with HTML5 link drops in the same
  window; that is not needed for the Music upload flow, which only needs bytes.
- Windows and Linux remain expected-only until their smoke tests are run. Wayland/XWayland drag
  sources are the most likely source of platform-specific surprises.
