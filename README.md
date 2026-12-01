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

## Install

HuaBridge needs **macOS 13 or later** (Apple Silicon or Intel) for the desktop app and live watch
access. The CLI and the Rust crates also build on Linux, where live Bluetooth is still unverified;
see [`docs/linux.md`](docs/linux.md).

There is no signed release yet. CI uploads the unsigned desktop bundle as the
`huabridge-desktop-macos-unsigned` workflow artifact, which is for inspection only. Everything else
builds from source; the host tools and both bundle commands are in
[`docs/building.md`](docs/building.md).

## Desktop app

The Tauri 2 shell and React UI read a local SQLite store through the same session code as the CLI.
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

`huabridge-fit` is the CLI: it diagnoses a link, pairs, fetches every data area, and carries the
explicit writes from a terminal, with or without a watch. Commands, the simulator and the area
reference are in [`docs/cli.md`](docs/cli.md).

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
