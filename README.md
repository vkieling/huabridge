# HuaBridge

HuaBridge — an unofficial desktop and CLI companion for Huawei watches.

Cross-platform desktop and command-line access to Huawei watches. The protocol is implemented
in Rust (`crates/`, `apps/`); `macos/` holds the macOS Bluetooth Classic helper. The Watch Fit 4
is the only verified model. The Watch Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro are **experimental**:
Gadgetbridge ships their coordinators as experimental and they differ from the Fit 4 only in
presentation, so they borrow its observed behaviour and ask for an explicit acknowledgement
before any watch write. The original Swift CLI was removed once Rust reached parity; its sources
are recoverable from git history (`git show e8412f6^:macos/...`).

## Layout

| Path | Contents |
|---|---|
| `crates/huabridge-config` | environment-name compatibility and the one-time config/data migration |
| `crates/huabridge-proto` | sans-IO protocol: CRC, TLV, frames, command policy, trace, crypto, auth, codecs, parsers |
| `crates/huabridge-devices` | model registry (transport, auth hint, quirks) |
| `crates/huabridge-transport` | `Transport`/`Discovery` traits, memory/mock links, macOS Swift-helper client |
| `crates/huabridge-session` | async connect → auth → capabilities → readers, credential lifecycle |
| `crates/huabridge-store` | SQLite store, Swift-compatible credential file, JSON export |
| `crates/huabridge-sim` | virtual Fit 4 for offline development |
| `crates/test-fixtures` | loader for `fixtures/*.json` |
| `apps/cli` | `huabridge-fit` |
| `apps/desktop` | Tauri 2 shell and React UI |
| `macos/` | macOS Bluetooth helper: `HuaweiWatchMacBT` byte transport and the `HuaweiBTHelper` NDJSON process |
| `docs/` | protocol, data, architecture and porting documentation |

`docs/architecture.md` has the crate graph, the contract types and the lane ownership table.
`docs/porting-map.md` maps every Swift file to its Rust module and Gadgetbridge source.

## Build and test

Rust comes from Homebrew's rustup, which is not on the default PATH:

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo test --workspace
cargo build -p huabridge-desktop
```

`scripts/check.sh` runs every offline gate: `cargo fmt --check`, clippy with `-D warnings`, all
Rust tests, `swift test` in `macos/`, and the UI install/build/lint. It never connects to a watch.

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

The Swift Bluetooth helper builds and tests on its own:

```sh
cd macos
swift test
```

## Bluetooth helper

`macos/` contains only the macOS Bluetooth Classic helper: `HuaweiWatchMacBT` (IOBluetooth device
lookup, scan, SDP and RFCOMM byte transport) and the `HuaweiBTHelper` NDJSON process that the Rust
CLI spawns. It contains no Huawei protocol code. `macos/scripts/build-helper.sh` builds and prints
the release binary; `scripts/build-cli-app.sh` bundles it next to the Rust CLI.

## Safety notes

- Sync the watch with Huawei Health first and verify recent records are present there.
- Do not unpair the watch or choose a phone-transfer/factory-reset option for this PoC.
- `probe` opens an RFCOMM channel and transmits one link-parameters query. It never calls a
  pairing API, but macOS or the watch may still present a system Bluetooth pairing prompt as a
  side effect of the connection attempt. Cancel unexpected pairing, account-transfer, or reset
  prompts.
- If RFCOMM is rejected or the watch requests a transfer/reset, stop; do not retry by resetting
  the watch.
- The `services` command performs SDP discovery, which itself opens a baseband connection, but
  does not open the Huawei RFCOMM data channel or send application protocol bytes.
- `--capture` writes raw response bytes to a new file only; it refuses to overwrite. Treat the
  capture as private protocol data.
- The Huawei user ID is read from `HUABRIDGE_USER_ID`: the environment first, otherwise the nearest
  `.env` from the current directory upward, and finally the desktop app's
  `~/.config/huabridge/account.json`. The desktop app prefers that file, then the environment,
  then `.env`, so a Finder launch works and App settings wins. `.env` is git-ignored;
  `account status` shows only a masked ID.
- `pair` changes the watch's trust state. It requires `--confirm-same-account-pair`, retries once
  only when the watch has rejected the stored credential (after backing the old record up to a
  `0600` sibling), and stores the watch credential in a `0600` file only after the watch's HiChain
  proofs verify. Accept an on-watch pairing confirmation; decline any reset or restore prompt.
- Re-enable phone Bluetooth after testing and verify Huawei Health reconnects.

## Commands

`apps/cli` is the Rust `huabridge-fit`, with the retired Swift CLI's commands, options, output shapes
and safety prompts plus an offline `--sim` switch. Build the macOS app wrapper (Rust CLI + Swift
Bluetooth helper, ad-hoc signed, with the Bluetooth usage description) with:

```sh
scripts/build-cli-app.sh
target/HuaBridge.app/Contents/MacOS/huabridge-fit doctor
```

The same binary runs straight from Cargo. The read commands never write to the watch; `pair`,
`music upload`, `music delete` and `watchfaces activate|delete` are the writes and each is an
explicit user command (`watchfaces delete` additionally requires `--confirm`). Live commands must
run from the app wrapper because the bundle carries the Bluetooth usage description macOS requires:

```sh
cargo run -p huabridge-fit -- doctor
cargo run -p huabridge-fit -- account status
cargo run -p huabridge-fit -- devices
cargo run -p huabridge-fit -- scan --timeout 15
cargo run -p huabridge-fit -- services --device AA:BB:CC:DD:EE:FF
cargo run -p huabridge-fit -- probe --device AA:BB:CC:DD:EE:FF --timeout 12
cargo run -p huabridge-fit -- diagnose --device AA:BB:CC:DD:EE:FF
cargo run -p huabridge-fit -- pair --device AA:BB:CC:DD:EE:FF --timeout 35 --confirm-same-account-pair
cargo run -p huabridge-fit -- fetch capabilities --device AA:BB:CC:DD:EE:FF --json
cargo run -p huabridge-fit -- fetch activity --device AA:BB:CC:DD:EE:FF --since 7d
cargo run -p huabridge-fit -- fetch all --device AA:BB:CC:DD:EE:FF --since 30d --out samples
cargo run -p huabridge-fit -- watchfaces activate <file-name-or-display-name> --device AA:BB:CC:DD:EE:FF
cargo run -p huabridge-fit -- watchfaces delete <file-name-or-display-name> --confirm --device AA:BB:CC:DD:EE:FF
```

`--sim <scenario>` replaces the watch with the in-process simulator (`docs/sim.md`), so the whole
CLI can be exercised without Bluetooth:

```sh
cargo run -p huabridge-fit -- pair --sim first-bind --confirm-same-account-pair
cargo run -p huabridge-fit -- fetch all --sim default --json
cargo run -p huabridge-fit -- fetch files --sim default --sim-files samples/<run>
```

Scenarios: `default`, `first-bind`, `resume-bind`, `forgotten-step1`, `bad-proof`, `phone-busy`,
`drop-mid-file`, `slow-link`, `unknown-model`. `--sim-model magicwatch2` plays the plaintext Honor
MagicWatch 2; `--sim-model fit3`, `fit4pro`, `fit5` or `fit5pro` plays an experimental Fit family
variant that reuses the Fit 4 protocol under that model's identity. The default is the Watch Fit 4.
`--sim-files` replays one run's `raw/` files. Every
simulated connection starts a fresh virtual watch, so `pair --sim first-bind` exercises the bind path
but the token it issues belongs to that instance; to exercise `fetch --sim` across runs point
`HUABRIDGE_CREDENTIALS_FILE` at a credential file (the integration tests seed one with the
simulator's documented `authToken`).

`credentials status` prints the credential-file path and slot names. The file store is the only
credential source; the Swift-only Keychain import (`credentials migrate`) was removed with the
Swift CLI.

Set `HUABRIDGE_TRACE=1` for a redacted wire trace on stderr (tags, lengths and JSON key names
only). `fetch` authenticates with the stored credential, never binds, and submits the account
(`1a/05`) on every connection as Gadgetbridge does; each area gets its own connection and a short
pause. Its exit status is non-zero when
every requested area failed; when only some failed it exits 0 and prints `N of M areas failed` on
stderr, so a script can still tell a full failure from a partial one.

`music upload <file> --confirm-upload` is the one writing command: it sends one audio file to the
watch's music storage (`28/02`–`28/08` plus `25/09`; [`docs/data/music-upload.md`](docs/data/music-upload.md)).
It reads the `25/04` capabilities first and refuses a file the watch would not accept, then prints
each step with the bytes sent and the KB/s rate. Without `--confirm-upload` it refuses; with
`--sim` the file goes to the simulator instead of a watch:

```sh
cargo run -p huabridge-fit -- music upload track.mp3 --title "Track" --artist "Artist" \
  --confirm-upload --device AA:BB:CC:DD:EE:FF
```

`watchfaces activate <name|filename>` and `watchfaces delete <name|filename> --confirm` read the
installed list, apply the host rules (no factory delete, no delete of the active face, no
activating the active face, no unknown name), send exactly one `27/03` and read the list again;
nothing is retried. Installing a `.hwt` is not available. The wire layout, host rules and the
live runbook are in [`docs/data/watchfaces.md`](docs/data/watchfaces.md).

## Models and support

`crates/huabridge-devices` resolves a watch by its advertised Bluetooth name. The Watch Fit 4
(`watch-fit-4`) is `verified`: it has real-watch traces and every write is allowed. The four
HarmonyOS Watch Fit models below are `experimental`: they use the Fit 4's quirks with
`quirksSource = inherited from watch-fit-4`, keep the transaction envelope and negotiate auth at
runtime, and do not copy the Fit 4's measured upload rate or connection budget.

| Model | id | Support |
|---|---|---|
| HUAWEI WATCH FIT 4 | `watch-fit-4` | verified |
| Huawei Watch Fit 4 Pro | `huawei-watch-fit-4-pro` | experimental |
| Huawei Watch Fit 3 | `huawei-watch-fit-3` | experimental |
| Huawei Watch Fit 5 | `huawei-watch-fit-5` | experimental |
| Huawei Watch Fit 5 Pro | `huawei-watch-fit-5-pro` | experimental |

Every other registry row stays `unverified` and read-only. Watch writes (`music upload`,
`music delete`, `watchfaces activate|delete`) on an experimental model need
`--experimental-ok`; without it the CLI prints the warning and sends nothing. The desktop shows
the same warning in its confirmation dialog. Details and the promotion runbook are in
[`docs/devices/README.md`](docs/devices/README.md) and
[`docs/devices/verification.md`](docs/devices/verification.md).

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

Each run writes `samples/<timestamp>/` (`meta.json`, one JSON per area, `raw/` files).
`samples/` is git-ignored: it contains personal health data and device identifiers. Use
`--since`/`--until` (`YYYY-MM-DD`, ISO 8601 or `7d`), `--max-records`, `--no-workout-samples`
and `--ecg-samples` to bound a fetch. The terminal summary shows counts only; `--json` prints
full values.

Full protocol notes are in [`docs/data/`](docs/data/README.md).

## What success means

A successful `pair` means the watch completed HiChain authentication with this Mac, encrypted
capability discovery worked, and the account command was sent. The account reply is reported as
`receivedButUnclassified` (Gadgetbridge does not interpret it either) or
`sentNoReplyBeforeTimeout`. It does not establish health-data sync or that Huawei Health on the
phone still reconnects.

## Protocol source and license

The protocol behavior is based on Gadgetbridge's Huawei device support, notably `HuaweiPacket`,
`HuaweiTLV`, `HuaweiCrypto`, `DeviceConfig`, `GetLinkParamsRequest`, `GetAuthRequest`, and
`SendExtendedAccountRequest`. Gadgetbridge is Copyright (C) its respective contributors and is
licensed under AGPL-3.0-or-later. This project is provided under the same license; see `LICENSE`
and `NOTICE.md`.
