<div align="center">
<img src="branding/icon.svg" width="120" alt="HuaBridge">
<h1>HuaBridge</h1>
<p>Your Huawei watch data, on your own computer.</p>
<p>
  <a href="https://github.com/vkieling/huabridge/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/vkieling/huabridge/ci.yml?branch=main&label=CI" alt="CI status"></a>
  <a href="https://github.com/vkieling/huabridge/releases/latest"><img src="https://img.shields.io/github/v/release/vkieling/huabridge?display_name=tag" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--or--later-blue" alt="License: AGPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-blue" alt="Platforms: macOS, Linux and Windows">
</p>
<p>
  <a href="#install"><strong>Download</strong></a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="https://vkieling.github.io/huabridge/">Website</a>
</p>
</div>

HuaBridge reads activity, sleep, workouts, alarms, watch faces and music metadata from a Huawei or
Honor watch over Bluetooth, stores the results on your computer, and sends only the writes you ask
for. The protocol is implemented in Rust; the Watch Fit 4 is the verified model.

<picture><source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/today-dark.webp"><img src="site/assets/shots/today-light.webp" width="860" alt="The Today screen in the desktop app's demo mode: daily steps, calories, heart rate, stress, blood oxygen and sleep score, a through-the-day chart, and last night's sleep."></picture>

<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/workouts-dark.webp"><img src="site/assets/shots/workouts-light.webp" width="425" alt="The Workouts screen: a weekly overview with running, walking and cycling totals, and a sessions table with distance, time, pace and heart rate."></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/sleep-dark.webp"><img src="site/assets/shots/sleep-light.webp" width="425" alt="The Sleep screen: the night list with scores, and a stage chart showing light, REM and deep periods."></picture>
</p>

<picture><source media="(prefers-color-scheme: dark)" srcset="site/assets/shots/music-dark.webp"><img src="site/assets/shots/music-light.webp" width="860" alt="The Music screen: watch storage and accepted formats, playlists, and the tracks stored on the watch."></picture>

<sub>Today, Workouts, Sleep and Music from the desktop app's demo mode. All screenshots use synthetic data.</sub>

## Highlights

| | | |
|---|---|---|
| **Local-first.** Health data stays on your machine. No telemetry, account sync or background service. | **Health data.** Activity, sleep, workouts, heart rate, SpO₂, HRV and VO₂max where the watch exposes them. | **Music on the watch.** Browse the watch's storage and upload tracks from the desktop app or CLI. |
| **Watch faces.** Inspect installed faces, activate one or delete a face you added. | **Simulator included.** A full virtual watch lets you try the CLI and the desktop demo mode without hardware. | **Desktop app and CLI.** A native macOS app and a `huabridge-fit` CLI that builds on every supported host. |

## Install

Download the latest build from [GitHub Releases](https://github.com/vkieling/huabridge/releases).
Builds are unsigned; the macOS app is not notarized.

- **macOS** — `huabridge-desktop-macos-unsigned.zip` for the app, or `huabridge-cli-macos-unsigned.zip` for the CLI bundle.
- **Linux** — `huabridge-fit-linux-x86_64` for the CLI. Live Bluetooth is implemented over BlueZ but is unverified on real hardware; see [`docs/linux.md`](docs/linux.md).
- **Windows** — `huabridge-fit-windows-x86_64.exe` for the CLI. The simulator works, but there is no Bluetooth transport.

After moving `HuaBridge.app` to `/Applications`, open it once with right-click (or Control-click) →
**Open**, then confirm. Alternatively remove the quarantine attribute:

```sh
xattr -d com.apple.quarantine /Applications/HuaBridge.app
```

Or build from a checkout:

```sh
git clone https://github.com/vkieling/huabridge
cd huabridge
scripts/build-cli-app.sh                 # macOS CLI bundle
cargo build --release -p huabridge-fit   # CLI on any host
```

Host tools, the desktop bundle and the offline gate are in [`CONTRIBUTING.md`](CONTRIBUTING.md) and
[`docs/building.md`](docs/building.md).

## Quick start

On macOS, run live commands from the bundle: `cargo run` lacks the Bluetooth usage description. The
commands below use `huabridge-fit` for brevity; prefix it with `target/HuaBridge.app/Contents/MacOS/`
when running from a local build.

1. **Pair the watch.** Accept the on-watch confirmation and decline any reset, restore or phone-transfer prompt.

   ```sh
   huabridge-fit pair --device AA:BB:CC:DD:EE:FF --confirm-same-account-pair
   ```

2. **Fetch your data.** Each run writes `samples/<timestamp>/`; `--json` prints full values.

   ```sh
   huabridge-fit fetch all --device AA:BB:CC:DD:EE:FF --since 30d --out samples
   ```

3. **Open the desktop app.** `HuaBridge.app` reads its local store and can sync the watch from its own shell; the CLI and app share the connection and credential code.

### Try it without a watch

The simulator is a full virtual watch; scenarios, models, trace output and the complete command
reference are in [`docs/cli.md`](docs/cli.md).

```sh
export HUABRIDGE_USER_ID=12345678901234567890
export HUABRIDGE_CREDENTIALS_FILE="$(mktemp -d)/credentials.json"
cargo run -p huabridge-fit -- pair --sim first-bind --confirm-same-account-pair
cargo run -p huabridge-fit -- fetch all --sim default --json
```

## Compatibility

| Watch tier | Models | Reads | Writes |
|---|---|---|---|
| **Verified** | HUAWEI WATCH FIT 4 | Yes | Yes |
| **Experimental** | Watch Fit 3, Fit 4 Pro, Fit 5, Fit 5 Pro | Yes | With `--experimental-ok`, or the desktop warning |
| **Unverified** | Everything else in the registry | Yes | Refused |

| Platform | Desktop app | CLI | Live Bluetooth |
|---|---|---|---|
| **macOS 13 or later** | Yes | Yes | Yes, through the macOS Bluetooth helper |
| **Linux** | — | Yes | Unverified BlueZ/RFCOMM transport |
| **Windows** | — | Yes | No transport; simulator only |

The registry resolves models by advertised name, and tiers gate every write. Model ids and the
promotion process are in [`docs/devices/README.md`](docs/devices/README.md).

## Privacy and safety

- **Your data stays local.** No telemetry, account sync or background service; network access is limited to opt-in music-source lookups and map tiles. See [`docs/privacy.md`](docs/privacy.md).
- **Credentials and local state are private by default.** `credentials.json`, `account.json` and `startup.json` live in `~/.config/huabridge/` with mode 0600 in a 0700 directory; the desktop store is under the platform data directory.
- **Pair carefully.** Sync with Huawei Health first. Decline any reset or transfer prompt, make one live attempt per change, and remember that reads never change the watch's trust state.
- **Writes are explicit.** Music upload/delete and watch-face changes are separate, tier-gated commands. Re-enable phone Bluetooth after a live run and confirm Huawei Health still reconnects.

The contributor rules, including the live-watch and privacy rules, are in [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Documentation

- [`docs/README.md`](docs/README.md) — the full documentation index.
- [`docs/cli.md`](docs/cli.md) — commands, simulator scenarios, trace and data areas.
- [`docs/privacy.md`](docs/privacy.md) — network access, credentials and local data.
- [`docs/devices/README.md`](docs/devices/README.md) — device registry and support tiers.
- [`docs/releasing.md`](docs/releasing.md) — versioning and the draft release workflow.
- [`SECURITY.md`](SECURITY.md) and [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) — reporting and community rules.

## Contributing

HuaBridge talks to real watches and handles private data. `scripts/check.sh` is the offline gate; it
never connects to a watch. Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before opening a pull request.

## License

HuaBridge is free software under the **GNU Affero General Public License, version 3 or later**
(AGPL-3.0-or-later). See [`LICENSE`](LICENSE) and [`NOTICE.md`](NOTICE.md); third-party components
are listed in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

HuaBridge is an unofficial project. It is not affiliated with, endorsed by, sponsored by or supported
by Huawei, Honor, Google/YouTube, Spotify, Apple, Pocket Casts, Freeyourgadget or the Gadgetbridge
project. Product names and trademarks belong to their respective owners and are used only to identify
the devices and services involved.
