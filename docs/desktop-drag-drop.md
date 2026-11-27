# External link drop into the Music screen

A public provider link dragged from Safari, Chrome or another browser reaches the Music screen
through HTML5 drag and drop. The scope is link-only: the Files tab keeps its native picker, and
dragged audio files are refused. The native change is one window setting; the Music-scoped drop
handler and link prefill belong to the UI lane.

## Native setting

`apps/desktop/src-tauri/tauri.conf.json` sets `"dragDropEnabled": false` on the `main` window.

Tauri enables its native drag/drop handler by default. On macOS that handler reads only Finder
file lists (`NSFilenamesPboardType`), while a browser link is a pasteboard URL
(`public.url` / `NSURLPboardType`). It consumes the drop and exposes only file paths in
`DragDropEvent`, so a browser link arrives with an empty path list or never reaches the webview's
HTML5 events. Disabling it makes wry fall back to WKWebView's own drag destination; HTML5
`dragenter`/`dragover`/`drop` then work. Tauri also documents this setting as required for HTML5
drag and drop on Windows, where the native handler replaces WebView2's target. It maps to
`WebviewBuilder::disable_drag_drop_handler`.

Inspected versions: Tauri `2.11.6`, wry `0.55.1`, tao `0.35.3` (`Cargo.lock`), macOS `27.0.1`.
The Files picker is unaffected (`<input type="file">`, not the drag handler). No UI code listens
for `onDragDropEvent`, uses `convertFileSrc`, or adds an fs/asset plugin, so removing the native
drop-time path scopes regresses nothing.

## UI contract

- **Music-scoped handler.** Only the Music screen handles a dropped link. Drops on Today, the shell
  header or any other screen are silently ignored: no navigation, no tab switch, no notice. The
  app shell may install a window-wide `dragover`/`drop` guard that only calls `preventDefault()`;
  it must not route, toast or switch screens.
- **Two text types only.** Read `text/uri-list` first, then `text/plain`. There is no `text/html`
  or anchor-`href` fallback.
- **Exactly one URL.** For `text/uri-list`, split on CRLF/LF, trim, skip blank lines and `#`
  comments, then require exactly one entry. Zero or multiple entries reject the whole drop; never
  take the first valid URL. If `text/uri-list` is present but malformed or multi-link, do not fall
  back to `text/plain`. For `text/plain`, the whole trimmed value must be one URL; extra lines or
  text reject it.
- **HTTP(S) only.** Reject `javascript:`, `data:`, `file:`, `blob:`, custom schemes and URLs with
  embedded credentials.
- **Links route inside Music.** A valid URL accepted by an existing source tab opens that Music tab
  and fills its link input. An unsupported link shows an in-app refusal and stays on the current
  tab. Dropping a link must not start yt-dlp, spotDL or any network request; the existing consent
  and Resolve/Download actions stay in front of provider work.
- **Files are refused.** If `Files` is present, refuse the drop regardless of text entries: do not
  read it, route to the Files tab or create a chosen track. Show a short "drag links only; use the
  file picker" reason on Music. The picker remains the only audio-file route.
- **Consume handled drops.** `preventDefault()` on the Music handler's `dragover` and `drop`, or
  rely on the shell guard, so WKWebView cannot navigate to the dropped URL or `file://` path.

## Platform notes

| Platform | Expectation | Status |
|---|---|---|
| macOS (WKWebView) | Browser link reaches HTML5 `drop` as `text/uri-list`, with `text/plain` fallback | Static evidence only; smoke test pending |
| Windows (WebView2) | Same setting required for HTML5 DnD; URL text through the browser path | Expected; not run |
| Linux (WebKitGTK) | WebKitGTK handles the drop natively; URL text as on macOS | Expected; not run; X11/Wayland pending |

Windows and Linux use the same window setting; no platform-specific native code was added.

## Manual packaged-app smoke test

Uses demo mode and fake public-shaped provider URLs. It never opens Bluetooth, reads an account or
sends a watch command. This lane did not build or launch the app.

### Build

Use the documented build-only script:

```sh
./scripts/relaunch-desktop.sh --build-only
```

Static check: the script is executable, passes `sh -n`, and `--help` accepts `[--build-only]`. It
runs `npm --prefix apps/desktop/ui ci --include=dev`, stages the helper through the executable
`apps/desktop/src-tauri/scripts/stage-helper.sh` (its `macos/scripts/build-helper.sh` exists), then
runs the UI's `node_modules/.bin/tauri build --config tauri.bundle.conf.json --bundles app`.
`package.json` declares `@tauri-apps/cli`; the lockfile provides 2.12.6 with bin `tauri`. Both Tauri
configs parse, and `productName` `Huawei Watch` matches the script's output path. Not run here.

Launch the demo bundle (person running the test):

```sh
HUAWEI_DESKTOP_DEMO=1 "target/release/bundle/macos/Huawei Watch.app/Contents/MacOS/huawei-desktop"
```

Confirm `SIM Fit 4 (demo)` before dropping anything.

### Fixtures

Write under `target/` (git-ignored; never `samples/`):

```sh
mkdir -p target/drop-smoke
python3 - <<'PY'
import math, struct, wave
with wave.open("target/drop-smoke/tone.wav", "wb") as out:
    out.setnchannels(1); out.setsampwidth(2); out.setframerate(8000)
    out.writeframes(b"".join(struct.pack("<h", int(2000 * math.sin(2 * math.pi * 440 * i / 8000)))
                             for i in range(8000)))
PY
cat > target/drop-smoke/links.html <<'HTML'
<!doctype html>
<meta charset="utf-8">
<title>Drop smoke links</title>
<p><a href="https://www.youtube.com/playlist?list=PLaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa">YouTube playlist</a></p>
<p><a href="https://open.spotify.com/album/0000000000000000000000">Spotify album</a></p>
<p><a href="https://music.apple.com/us/album/drop-smoke/0000000000">Apple Music album</a></p>
<p><a href="https://example.com/drop-smoke">Unsupported link</a></p>
<p id="multi" draggable="true">Two-link drag</p>
<script>
document.getElementById("multi").addEventListener("dragstart", (event) => {
  event.dataTransfer.setData("text/uri-list",
    "https://www.youtube.com/playlist?list=PLaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n" +
    "https://open.spotify.com/album/0000000000000000000000");
  event.dataTransfer.setData("text/plain",
    "https://www.youtube.com/playlist?list=PLaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
});
</script>
HTML
```

The fake IDs match current validators: a 34-character `PL…` playlist ID, a 22-character Spotify
album ID, and an Apple album ID with no `?i` song parameter. Open it in Safari or Chrome:

```sh
open -a Safari "$PWD/target/drop-smoke/links.html"
```

### Cases

| # | Action | Expected | Actual |
|---|---|---|---|
| 1 | Safari: drag the YouTube playlist link onto Music | YouTube & Music opens with the URL filled in; no request or new page | Pending |
| 2 | Safari: drag the Spotify album link onto Music | Spotify opens with the URL filled in; no spotDL/network run | Pending |
| 3 | Safari: drag the Apple Music album link onto Music | Apple Music opens with the URL filled in; no request | Pending |
| 4 | Chrome: repeat cases 1–3 | Same result for the three provider anchors | Pending |
| 5 | Drag the two-link element onto Music | Whole drop refused; neither URL used; no request/navigation | Pending |
| 6 | Drag the unsupported link, or `https://example.com/` from the address bar, onto Music | In-app refusal; no request; app stays put | Pending |
| 7 | Drag any link or `tone.wav` onto Today, the shell header or another screen | Silently ignored; no navigation, notice or tab switch | Pending |
| 8 | Music → Files: drag `tone.wav` onto the Files panel | Refused as a file drop; no chosen track, upload or `file://` navigation | Pending |
| 9 | Music → Files: press the picker and select `tone.wav` | Picker works; chosen row shows title/artist/format | Pending |

Do not press Resolve/Download or upload to the watch.

### Actual versus pending

- **Actual now:** the window setting, Tauri/wry/WebKit source evidence, the no-native-consumer grep,
  config/JSON checks, build-script static checks and the fake-ID shape checks.
- **Pending:** every table row on macOS Safari and Chrome, plus Windows/Linux. No app launch or
  build was performed here.

## Limitations

- The UI handler and prefill do not exist yet, so the table stays pending. Without a shell guard an
  unhandled drop can still navigate the webview.
- A `text/uri-list` may contain multiple URLs; count entries before validating, never take the
  first.
- WebKit can suppress `text/plain` when files are present; file drops are refused, so the picker is
  the tested audio route.
- Windows and Linux are expected-only; Wayland/XWayland drag sources are the likeliest variance.
