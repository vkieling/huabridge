# Building from source

HuaBridge is a Rust workspace with a Tauri 2 desktop shell, a React UI and a Swift Bluetooth
helper. The published releases are unsigned; you can also build the desktop app and the CLI locally
from a checkout. Packaging, versioning and the draft release workflow are in
[`releasing.md`](releasing.md).

## Host tools

Rust through [rustup](https://rustup.rs), Node.js 22 and npm, and Xcode/Swift on macOS are what a
build needs. [`CONTRIBUTING.md`](../CONTRIBUTING.md#host-tools) lists them with the optional
music-source tools and the `PATH` note for a Homebrew rustup.

A Linux live build additionally needs `pkg-config` and the D-Bus development headers
(`libdbus-1-dev` on Debian/Ubuntu, `dbus-devel` on Fedora) for BlueZ, plus a running `bluetoothd` at
runtime. The simulator path does not need them. See [`linux.md`](linux.md).

## Build the CLI wrapper

The wrapper pairs the Rust CLI with the Swift helper, ad-hoc signs it and carries the Bluetooth
usage description macOS requires:

```sh
scripts/build-cli-app.sh
target/HuaBridge.app/Contents/MacOS/huabridge-fit doctor
```

## Build the desktop app

```sh
scripts/relaunch-desktop.sh --build-only
```

The desktop app is also available through Cargo and the UI's own scripts:

```sh
cargo build -p huabridge-desktop
(cd apps/desktop/ui && npm ci && npm run build && npm run lint && npm test)
```

## The offline gate

`scripts/check.sh` runs every offline gate: formatting, clippy with `-D warnings`, all Rust tests,
`swift test` in `macos/`, and the UI install/build/lint/test. It never connects to a watch. The
rules and the shared-target caveat are in [`CONTRIBUTING.md`](../CONTRIBUTING.md). The built binary's
commands are in [`cli.md`](cli.md).
