# HuaBridge

HuaBridge — an unofficial desktop and CLI companion for Huawei watches.

> HuaBridge is an unofficial project. It is not affiliated with, endorsed by, sponsored by or
> supported by Huawei, Honor, Google/YouTube, Spotify, Apple, Pocket Casts, Freeyourgadget or the
> Gadgetbridge project. Product names and trademarks belong to their respective owners and are used
> only to identify the devices and services involved.

HuaBridge reads activity, sleep, workouts, alarms, watch faces and music metadata from a Huawei or
Honor watch over Bluetooth, stores the results locally, and can send a few explicit writes back
(music upload/delete and watch-face activation/deletion). The protocol is implemented in Rust in
this workspace; the macOS Bluetooth Classic helper lives in `macos/`. The Watch Fit 4 is the first
and only model verified on real hardware; a few related Fit models are experimental, and the rest
of the registry is read-only and untested.

The protocol knowledge comes from [Gadgetbridge](https://codeberg.org/Freeyourgadget/Gadgetbridge),
plus the Fit 4 behaviour recorded in [`docs/fit4-connection-flow.md`](docs/fit4-connection-flow.md)
and [`docs/data/fit4-observed.md`](docs/data/fit4-observed.md). See [`NOTICE.md`](NOTICE.md) for the
upstream attribution.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/today-dark.webp">
  <img src="site/assets/shots/today-light.webp" width="860"
    alt="The Today screen in the desktop app's demo mode: daily steps, calories, heart rate, stress, blood oxygen and sleep score, a through-the-day chart, and last night's sleep.">
</picture>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/workouts-dark.webp">
    <img src="site/assets/shots/workouts-light.webp" width="280"
      alt="The Workouts screen: a weekly overview with running, walking and cycling totals, and a sessions table with distance, time, pace and heart rate.">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/sleep-dark.webp">
    <img src="site/assets/shots/sleep-light.webp" width="280"
      alt="The Sleep screen: the night list with scores, and a stage chart showing light, REM and deep periods.">
  </picture>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/music-dark.webp">
    <img src="site/assets/shots/music-light.webp" width="280"
      alt="The Music screen: watch storage and accepted formats, playlists, and the tracks stored on the watch.">
  </picture>
</p>

<sub>Today, Workouts, Sleep and Music from the desktop app's demo mode. All screenshots use synthetic data.</sub>

## Platform support

| Platform | What works |
|---|---|
| **macOS 13 or later** | Desktop app and CLI, including live watch access through the macOS Bluetooth Classic helper. Apple Silicon and Intel. |
| **Linux** | The portable Rust crates and `huabridge-fit` build, pass their tests and run against the simulator (`--sim`) in CI. Live Bluetooth Classic/RFCOMM is implemented over BlueZ in `crates/huabridge-transport/src/bluer.rs`, but it is **unverified on real hardware**; see [`docs/linux.md`](docs/linux.md). |
| **Windows** | The portable Rust crates and `huabridge-fit` build, pass their tests and run against the simulator (`--sim`) in CI. There is no Bluetooth transport. Windows does not enforce the POSIX 0600/0700 modes; credential and store files stay under the user profile. |

The desktop app is macOS-only today. The simulator is a full virtual watch, so the CLI and the
desktop demo mode work without Bluetooth on every supported build host. CI builds the unsigned
desktop bundle on macOS and uploads it as a workflow artifact; it is not a release.

## Supported watches

Support comes from the registry in `crates/huabridge-devices`. Writes are gated by tier: the
verified model writes normally, experimental models need an explicit acknowledgement, and every
other row is refused for writes while pairing and reads remain available.

| Tier | Models | What it means |
|---|---|---|
| **Verified** | HUAWEI WATCH FIT 4 (`watch-fit-4`) | Real-watch traces cover the transport, authentication, capability gates and quirks. Writes allowed. |
| **Experimental** | Huawei Watch Fit 3, Watch Fit 4 Pro, Watch Fit 5, Watch Fit 5 Pro | Gadgetbridge ships these as experimental and their coordinators differ from the Fit 4 only in presentation, so they inherit its behaviour. No trace of their own. Writes need `--experimental-ok` (CLI) or the one-time warning in the desktop app. |
| **Unverified** | Everything else in the registry, including the Honor MagicWatch 2 and the GT/Band families | No source states the model's protocol behaviour. Pairing and read-only reads stay available; every write is refused. |

The registry also resolves a watch by its advertised Bluetooth name and shows the connected model in
the desktop shell. Details, model ids and the promotion runbook are in
[`docs/devices/README.md`](docs/devices/README.md) and
[`docs/devices/verification.md`](docs/devices/verification.md).

## Safety

HuaBridge talks to a real, personal device that is also paired with a phone and Huawei Health.

- Sync the watch with Huawei Health first and confirm recent records are visible there. Back up
  anything you care about.
- **Accept** the on-watch pairing confirmation when it appears. **Decline** any reset, restore or
  phone-transfer prompt.
- If the watch asks for a transfer or reset, or the RFCOMM link is rejected, stop. Never "fix" a
  failed attempt by resetting or unpairing the watch.
- Only one live attempt per change: read the trace, fix the code offline, then try again. Automatic
  retries are out of scope.
- Reads (`diagnose`, `services`, `probe`, `fetch`) never change the watch's trust state. Writes
  (`pair`, `music upload`, `music delete`, `watchfaces activate`, `watchfaces delete`) are explicit
  user commands and are gated by the support tier.
- Re-enable phone Bluetooth after a live run and confirm Huawei Health still reconnects.

The full contributor rules, including the live-watch and privacy rules, are in
[`CONTRIBUTING.md`](CONTRIBUTING.md).

## Install and build from source

Requirements:

- **Rust** through [rustup](https://rustup.rs), using the stable toolchain pinned by
  `rust-toolchain.toml`. If rustup is not on your PATH (e.g. Homebrew's rustup at
  `/opt/homebrew/opt/rustup/bin`), add that directory to `PATH`.
- **Node.js 22** (see `.nvmrc`) and npm, for the desktop UI.
- **Xcode / Swift** on macOS, for the Bluetooth helper and the desktop bundle.
- **Linux live builds** additionally need `pkg-config` and the D-Bus development headers
  (`libdbus-1-dev` on Debian/Ubuntu, `dbus-devel` on Fedora) for BlueZ; a running `bluetoothd` is
  needed at runtime. The simulator path does not.
- **ShellCheck** and **actionlint** only if you run the full gate.

Build the macOS CLI wrapper (Rust CLI plus the Swift helper, ad-hoc signed, with the Bluetooth usage
description macOS requires):

```sh
scripts/build-cli-app.sh
target/HuaBridge.app/Contents/MacOS/huabridge-fit doctor
```

Build the desktop app:

```sh
scripts/relaunch-desktop.sh --build-only
```

The desktop app is also available through Cargo and the UI's own scripts:

```sh
cargo build -p huabridge-desktop
(cd apps/desktop/ui && npm ci && npm run build && npm run lint && npm test)
```

`scripts/check.sh` runs every offline gate: formatting, clippy with `-D warnings`, all Rust tests,
`swift test` in `macos/`, and the UI install/build/lint/test. It never connects to a watch.

Try the whole CLI without a watch. The simulator only needs an obviously fake account id and no
watch credential of its own:

```sh
export HUABRIDGE_USER_ID=12345678901234567890
export HUABRIDGE_CREDENTIALS_FILE="$(mktemp -d)/credentials.json"
cargo run -p huabridge-fit -- pair --sim first-bind --confirm-same-account-pair
cargo run -p huabridge-fit -- fetch all --sim default --json
```

`pair` writes the simulator credential to `HUABRIDGE_CREDENTIALS_FILE` when it is set, and to
`~/.config/huabridge/credentials.json` otherwise; the temporary path above keeps a real
configuration untouched. `fetch` writes the run under `samples/`, which is git-ignored.

## Desktop app

The Tauri 2 shell and React UI read a local SQLite store through the same session code as the CLI.
Screens:

| Screen | What it shows |
|---|---|
| Today | Daily totals, the seven-day chart and the day's sleep/workouts; `#/?date=YYYY-MM-DD` opens a past day. |
| Trends | Week, month and year views per metric. |
| Sleep | Sleep periods and nights, including the TruSleep document when present. |
| Workouts | Workout summaries, detail, samples, splits and the optional route map. |
| Device | Connection state, battery, firmware and the live-watch controls. |
| Watchfaces | Installed faces, with activate and delete. |
| Watch settings / App settings | Watch preferences and the app's own settings, including demo mode, maps, the Huawei account and startup behaviour. |
| Diagnostics | The redacted verification report and the helper state. |
| Connect | The pairing/account gate and the preflight confirmation. |

The music screen has tabs for the watch's stored tracks, local files, Pocket Casts, YouTube & Music,
Spotify, Apple Music and the transfer queue. Music sources are opt-in and use tools you install:

- **YouTube & Music** needs `yt-dlp` and `ffmpeg`;
- **Spotify** needs `spotdl` (which uses `yt-dlp` and `ffmpeg` for the download);
- **Apple Music** reads a public page and matches tracks on YouTube with `yt-dlp`/`ffmpeg`;
- **Pocket Casts** uses the user's account against its community-documented web API.

HuaBridge never bundles, downloads or auto-installs these tools; it runs your copies and reports a
missing or unusable tool in the panel.

### What goes over the network

Health data never leaves the machine. The watch is reached over local Bluetooth only. The desktop
app's outbound requests are limited to the features you opt into:

- the public provider link, playlist metadata, search terms and media IDs you ask it to resolve are
  sent to YouTube/YouTube Music, Spotify, Apple Music or Pocket Casts respectively, and a download
  fetches the media from the provider or publisher it names;
- workout-map tiles are on by default and go to the configured tile server (OpenStreetMap by
  default) when a route map opens, for the visible map area and zoom level — the GPS track itself is
  never uploaded; turn tiles off in App settings to stop the request;
- nothing else. There is no telemetry, account sync or background service.

Music downloads land in the app's own data directory. Provider requests can see your IP address and
what you asked for; the provider's own privacy terms apply.

### Credentials and local data

The Huawei account ID, watch credentials and the remembered watch live in `~/.config/huabridge/`:
`credentials.json`, `account.json` and `startup.json` are mode 0600 in a 0700 directory. The desktop
data tree (SQLite store, raw files, downloads and the music library) lives under the platform data
directory. Nothing is uploaded.

### Connect at launch

The app remembers the last live watch that completed a pairing or an authenticated read. At launch
it can make **one** authenticated check (`Intent::Fetch(Device)`) of that watch: it submits the
account, discovers capabilities and closes the link. It never pairs, reads an area or keeps a
socket. Connect at launch is **opt-in for newly remembered watches**; turn it on in App settings if
you want the check. A manual recovery button can always run one check, and a failed check leaves the
saved pairing, the last sync and every cached screen in place. See
[`docs/desktop.md`](docs/desktop.md#startup-restore-and-the-one-check).

### Music sources and provider terms

The music features are opt-in, use tools you supply, and are not a download service. Depending on
where you live and on the provider's terms, downloading or converting a stream may be prohibited or
may require a subscription; check the provider's terms and your local law before using those tabs.
HuaBridge bundles no audio, bypasses no DRM and does not support subscription-protected playback:
Apple Music subscription audio is out of scope, and YouTube/Spotify downloads only work when the
public source is already accessible to your tools. The providers' own terms also apply to the
metadata the desktop sends.

## Command line

`apps/cli` builds the `huabridge-fit` binary. Live commands must run from the app wrapper because
the bundle carries the Bluetooth usage description macOS requires:

```sh
target/HuaBridge.app/Contents/MacOS/huabridge-fit doctor
```

The same binary runs from Cargo for simulator work:

```sh
cargo run -p huabridge-fit -- account status
cargo run -p huabridge-fit -- devices
cargo run -p huabridge-fit -- scan --timeout 15
cargo run -p huabridge-fit -- services --device AA:BB:CC:DD:EE:FF
cargo run -p huabridge-fit -- probe --device AA:BB:CC:DD:EE:FF --timeout 12
cargo run -p huabridge-fit -- diagnose --device AA:BB:CC:DD:EE:FF
cargo run -p huabridge-fit -- pair --device AA:BB:CC:DD:EE:FF --confirm-same-account-pair
cargo run -p huabridge-fit -- fetch capabilities --device AA:BB:CC:DD:EE:FF --json
cargo run -p huabridge-fit -- fetch activity --device AA:BB:CC:DD:EE:FF --since 7d
cargo run -p huabridge-fit -- fetch all --device AA:BB:CC:DD:EE:FF --since 30d --out samples
```

`pair` and the writes are explicit changes. `music upload <file> --confirm-upload` sends one audio
file; `music delete --track-id <id> --yes` removes one; `watchfaces activate|delete <name>` changes
the active face (`delete` also needs `--confirm`). On an experimental model each write needs
`--experimental-ok`. The read commands never write to the watch.

`--sim <scenario>` replaces the watch with the in-process simulator, so the whole CLI works without
Bluetooth. Scenarios are `default`, `first-bind`, `resume-bind`, `forgotten-step1`, `bad-proof`,
`phone-busy`, `drop-mid-file`, `slow-link` and `unknown-model`; `--sim-model` plays `watch-fit-4`
(the default), `fit3`, `fit4pro`, `fit5`, `fit5pro` or `magicwatch2`. See
[`docs/sim.md`](docs/sim.md).

Set `HUABRIDGE_TRACE=1` for a redacted wire trace on stderr (tags, lengths and JSON key names only).
`fetch` authenticates with the stored credential, never binds, submits the account on every
connection as Gadgetbridge does, and gives each area its own connection and a short pause. It exits
non-zero when every requested area failed, and prints `N of M areas failed` when only some did.

## Reading data

| Area | Contents |
|---|---|
| `capabilities` | services, commands and expanded capabilities; shows which readers apply |
| `device` | product/firmware info, battery, sync flags, wear/connect status |
| `activity` | daily totals, per-minute steps/calories/distance/heart rate/SpO₂/resting heart rate |
| `sleep` | basic light/deep periods (TruSleep is under `files`) |
| `workouts` | summaries, sample series, pace, SpO₂, laps and **VO₂max** (from `maxMET`) |
| `alarms` | event and smart alarms |
| `watchfaces` | parameters, installed faces and display names |
| `apps` | app platform info and installed packages |
| `music` | the watch's stored tracks and playlists |
| `contacts` | contact capacity |
| `files` | TruSleep dictionary, stress (RRI), ECG, workout GPS/PDR (raw files stored) |
| `p2p` | skin temperature, HRV, emotion, sleep apnea (capability-gated) |
| `all` | every area above |

Each run writes `samples/<timestamp>/` (`meta.json`, one JSON per area, `raw/` files). `samples/` is
git-ignored because it contains personal health data and device identifiers. Use
`--since`/`--until` (`YYYY-MM-DD`, ISO 8601 or `7d`), `--max-records`, `--no-workout-samples` and
`--ecg-samples` to bound a fetch. The terminal summary shows counts only; `--json` prints full
values. The byte layouts and capability gates are in [`docs/data/`](docs/data/README.md).

## Migrating from the pre-HuaBridge name

The project used to be called `HuaweiFitCLI`; the rename is automatic and non-destructive.

- `~/.config/huawei-fit` is **copied** to `~/.config/huabridge` the first time a front end reads
  its configuration (`credentials.json`, `account.json`, `startup.json`, `providers/*`).
- The desktop data tree (`~/Library/Application Support/huawei-fit` on macOS,
  `~/.local/share/huawei-fit` on Linux: `store.sqlite3`, raw files, cache, downloads and the music
  library) is copied to `huabridge` the first time the store opens.
- The old directories stay in place; nothing is moved or deleted, so an older build still works.
  A new directory is never overwritten. Delete the old tree yourself once you no longer need it.
- The `HUABRIDGE_*` environment variables replace the old `HUAWEI_*` / `HUAWEI_FIT_*` names. The
  new name wins when both are set; the old name still works and logs one deprecation line.

## Project layout

| Path | Contents |
|---|---|
| `crates/huabridge-config` | environment-name compatibility and the one-time config/data migration |
| `crates/huabridge-proto` | sans-IO protocol: CRC, TLV, frames, command policy, trace, crypto, auth, codecs, parsers |
| `crates/huabridge-devices` | model registry (transport, auth hint, quirks) |
| `crates/huabridge-transport` | `Transport`/`Discovery` traits, memory/mock links, macOS Swift-helper client |
| `crates/huabridge-session` | async connect → auth → capabilities → readers, credential lifecycle |
| `crates/huabridge-store` | SQLite store, credential file, JSON export |
| `crates/huabridge-sim` | virtual watches for offline development |
| `crates/huabridge-test-fixtures` | loader for `fixtures/*.json` |
| `apps/cli` | `huabridge-fit` |
| `apps/desktop` | Tauri 2 shell and React UI |
| `macos/` | macOS Bluetooth helper: `HuaBridgeMacBT` byte transport and the `HuaBridgeBTHelper` NDJSON process |
| `docs/` | protocol, data, device and desktop documentation |

`docs/architecture.md` has the crate graph, the contract types and the code rules.

## Documentation and community

- [`CONTRIBUTING.md`](CONTRIBUTING.md) — the offline gate, host tools and the live-watch and privacy rules.
- [`SECURITY.md`](SECURITY.md) — private vulnerability reporting and what never belongs in a report.
- [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) — the community rules.
- [`docs/README.md`](docs/README.md) — the full documentation index.
- [Landing page](https://vkieling.github.io/huabridge/) — the public tour, screenshots and build steps.
- [`docs/history/README.md`](docs/history/README.md) — how the Rust port was organised.

## License

HuaBridge is free software under the **GNU Affero General Public License, version 3 or later**
(AGPL-3.0-or-later). See [`LICENSE`](LICENSE) and [`NOTICE.md`](NOTICE.md). Third-party components
and their licenses are listed in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

This software is provided "as is", without warranty of any kind. It talks to a real watch and can
change its state; use it at your own risk.
