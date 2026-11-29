# Desktop shell

Tauri 2 backend for the watch screens. In demo mode it reads the `huabridge-sim` virtual Fit 4 into a
temporary SQLite database and credential file, so every screen works without Bluetooth.

## Build and test (offline)

```sh
# If rustup is not on PATH (e.g. Homebrew's rustup):
# export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo build -p huabridge-desktop
cargo test -p huabridge-desktop
(cd apps/desktop/ui && npm ci && npm run build && npm run lint && npm run test)
```

The Rust tests create a demo workspace and run the whole `fetch` pipeline against `SimTransport`
and a temp store. They never open Bluetooth, the real store or the credential file.

## Tauri configurations

`tauri.conf.json` is the base, shipped configuration: window, bundle metadata and the release
identifier. `tauri.bundle.conf.json` overlays the bundle-only pieces, today the `externalBin`
sidecar (`binaries/huabridge-bt-helper`), so a shipped `.app` is built from the base plus that
overlay. `tauri.dev.conf.json` overlays ad-hoc local signing (`signingIdentity: "-"` with the
hardened runtime off). `scripts/relaunch-desktop.sh` stages the helper and builds with both overlays
in order, so a developer build is a self-signed `.app` with the sidecar inside.

## Demo mode

The app starts live. `HUABRIDGE_DESKTOP_DEMO=1` starts the simulator instead; any other value, or the
variable being unset, means the real watch, so a misspelt flag never silently shows demo data. The
`set_demo_mode` command switches at runtime, and the Watch settings screen has the same switch. The
startup seed runs once per process (the demo database is in a fresh temp directory), so the screens
open with 30 days of simulated data.

To run only the backend without Bluetooth, use the example binding exporter:

```sh
cargo run -p huabridge-desktop --example export-bindings
```

To screenshot the screens with sim data, build the bundle and launch it with demo mode on; the
sidecar and Bluetooth usage description are only needed for a real watch:

```sh
apps/desktop/src-tauri/scripts/stage-helper.sh   # optional for demo; required for a live bundle
(cd apps/desktop/ui && npm run build)
(cd apps/desktop/src-tauri && ../ui/node_modules/.bin/tauri build --config tauri.bundle.conf.json --bundles app)
HUABRIDGE_DESKTOP_DEMO=1 "target/release/bundle/macos/HuaBridge.app/Contents/MacOS/huabridge-desktop"
```

The app labels the simulator in the device list (`SIM Fit 4 (demo)`) and in the link detail
(`Demo mode · in-process simulator`).

## External links

The webview has no Content Security Policy (`app.security.csp` is `null`). The main window never navigates away from the bundle. `src/links.rs` installs a Tauri
`on_navigation` guard: app origins pass, other HTTPS links are handed to `/usr/bin/open`, and every
other scheme is denied. The `open_external_url` command is the same validation for the UI's
`ExternalLink` component, which is used for every external link instead of a bare `<a href>`.

## External drag and drop

The main window sets `dragDropEnabled: false`. That turns off Tauri's native file-drop handler so
the webview receives ordinary HTML5 `dragenter`/`dragover`/`drop` events, which is the only route
by which a public link dragged from Safari, Chrome or another browser reaches the Music screen.
Tauri's native `DragDropEvent` carries file paths only and swallows browser URL pasteboards on
macOS. The file picker (`<input type="file">`) is unaffected. The Music drop handler is link-only:
dragged audio files are refused by design, so the picker remains the only audio-file route and
drops outside Music are silently ignored. See
[`docs/desktop.md`](../../../docs/desktop.md#link-drag-and-drop) for the evidence, the link-only
data contract and the manual packaged-app smoke test.

## Real watch

On macOS, run `./scripts/relaunch-desktop.sh` from the repository root to build the current
checkout with its Bluetooth helper and reopen the app. The script installs the UI dependencies
from the lockfile before building. It only quits the previous
instance after the new bundle verifies. Use `./scripts/relaunch-desktop.sh --build-only` to
build without quitting or launching anything. A normal launch can run the app's one-time
authenticated watch check if enabled in App settings; it does not pair or run a full sync.

A live build resolves the helper from `HUABRIDGE_BT_HELPER`, next to the executable, or
`Contents/MacOS/huabridge-bt-helper`. It still needs the account id and the credential file
(`HUABRIDGE_CREDENTIALS_FILE` or `~/.config/huabridge/credentials.json`). The account id comes from
App settings (`~/.config/huabridge/account.json`, mode 0600, directory 0700), then
`HUABRIDGE_USER_ID` in the process environment, then the nearest `.env`; this order makes a Finder
launch work and lets the app value win. `account_status`, `set_account_id` and `clear_account_id`
back the App settings section and the Connect gate; the raw id never crosses the IPC boundary,
only a last-four mask. Pairing is refused in demo mode and requires the Connect screen's preflight
confirmation in a live build.
