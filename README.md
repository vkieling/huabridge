# HuaweiFitCLI

Cross-platform desktop and command-line access to Huawei watches. The protocol is implemented
in Rust (`crates/`, `apps/`); the original macOS Swift CLI is kept in `macos/` as a frozen,
read-only reference and as the macOS Bluetooth Classic helper. The Watch Fit 4 is the first and
only verified model.

## Layout

| Path | Contents |
|---|---|
| `crates/huawei-proto` | sans-IO protocol: CRC, TLV, frames, command policy, trace, crypto, auth, codecs, parsers |
| `crates/huawei-devices` | model registry (transport, auth hint, quirks) |
| `crates/huawei-transport` | `Transport`/`Discovery` traits, memory/mock links, macOS Swift-helper client |
| `crates/huawei-session` | async connect → auth → capabilities → readers, credential lifecycle |
| `crates/huawei-store` | SQLite store, Swift-compatible credential file, JSON export |
| `crates/huawei-sim` | virtual Fit 4 for offline development |
| `crates/test-fixtures` | loader for `fixtures/*.json` |
| `apps/cli` | `huawei-fit` |
| `apps/desktop` | Tauri 2 shell and React UI |
| `macos/` | frozen Swift package: `HuaweiWatchCore`, `HuaweiWatchData`, `HuaweiWatchMacBT`, `HuaweiFitCLI`, tests |
| `docs/` | protocol, data, architecture and porting documentation |

`docs/architecture.md` has the crate graph, the contract types and the lane ownership table.
`docs/porting-map.md` maps every Swift file to its Rust module and Gadgetbridge source.

## Build and test

Rust comes from Homebrew's rustup, which is not on the default PATH:

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo test --workspace
cargo build -p huawei-desktop
```

`scripts/check.sh` runs every offline gate: `cargo fmt --check`, clippy with `-D warnings`, all
Rust tests, `swift test` in `macos/`, and the UI install/build/lint. It never connects to a watch.

The Swift reference still builds and tests on its own:

```sh
cd macos
swift test
```

## Swift CLI (frozen reference)

The Swift `huawei-fit` executable still works for live macOS debugging. Live commands must run
from the app wrapper, because the bundle carries the Bluetooth usage description macOS requires;
`swift run` against the watch is not representative:

```sh
macos/scripts/build-app.sh
macos/.build/HuaweiFitCLI.app/Contents/MacOS/huawei-fit diagnose --device AA:BB:CC:DD:EE:FF
```

The wrapper is produced at `macos/.build/HuaweiFitCLI.app`. The Swift sources are frozen: port
changes to Rust instead of editing them.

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
- The Huawei user ID is read from `HUAWEI_USER_ID`: the environment first, otherwise the nearest
  `.env` from the current directory upward. `.env` is git-ignored; `account status` shows only a
  masked ID.
- `pair` changes the watch's trust state. It requires `--confirm-same-account-pair`, never
  retries, and stores the watch credential in a `0600` file only after the watch's HiChain proofs
  verify. Keychain is used only for the one-time `credentials migrate` of older builds. Accept an
  on-watch pairing confirmation; decline any reset or restore prompt.
- Re-enable phone Bluetooth after testing and verify Huawei Health reconnects.

## Commands

`apps/cli` is the Rust `huawei-fit`, with the Swift CLI's commands, options, output shapes and
safety prompts plus an offline `--sim` switch. Build the macOS app wrapper (Rust CLI + Swift
Bluetooth helper, ad-hoc signed, with the Bluetooth usage description) with:

```sh
scripts/build-cli-app.sh
target/HuaweiFit.app/Contents/MacOS/huawei-fit doctor
```

The same binary runs straight from Cargo. Apart from `pair`, every command is read-only; live
commands must run from the app wrapper in the same way as the Swift CLI:

```sh
cargo run -p huawei-fit -- doctor
cargo run -p huawei-fit -- account status
cargo run -p huawei-fit -- devices
cargo run -p huawei-fit -- scan --timeout 15
cargo run -p huawei-fit -- services --device AA:BB:CC:DD:EE:FF
cargo run -p huawei-fit -- probe --device AA:BB:CC:DD:EE:FF --timeout 12
cargo run -p huawei-fit -- diagnose --device AA:BB:CC:DD:EE:FF
cargo run -p huawei-fit -- pair --device AA:BB:CC:DD:EE:FF --timeout 35 --confirm-same-account-pair
cargo run -p huawei-fit -- fetch capabilities --device AA:BB:CC:DD:EE:FF --json
cargo run -p huawei-fit -- fetch activity --device AA:BB:CC:DD:EE:FF --since 7d
cargo run -p huawei-fit -- fetch all --device AA:BB:CC:DD:EE:FF --since 30d --out samples
```

`--sim <scenario>` replaces the watch with the in-process simulator (`docs/sim.md`), so the whole
CLI can be exercised without Bluetooth:

```sh
cargo run -p huawei-fit -- pair --sim first-bind --confirm-same-account-pair
cargo run -p huawei-fit -- fetch all --sim default --json
cargo run -p huawei-fit -- fetch files --sim default --sim-files samples/<run>
```

Scenarios: `default`, `first-bind`, `resume-bind`, `bad-proof`, `phone-busy`, `drop-mid-file`,
`slow-link`, `unknown-model`. `--sim-files` replays one run's `raw/` files. Every simulated
connection starts a fresh virtual watch, so `pair --sim first-bind` exercises the bind path but
the token it issues belongs to that instance; to exercise `fetch --sim` across runs point
`HUAWEI_CREDENTIALS_FILE` at a credential file (the integration tests seed one with the
simulator's documented `authToken`).

`credentials migrate` stays Swift-only: it imports records from the macOS Keychain, which only the
frozen Swift CLI still reads. The Rust CLI prints a pointer to it.

Set `HUAWEI_FIT_TRACE=1` for a redacted wire trace on stderr (tags, lengths and JSON key names
only). `fetch` authenticates with the stored credential, never binds and never submits the
account; each area gets its own connection and a short pause.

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

Each Swift run writes `samples/<timestamp>/` (`meta.json`, one JSON per area, `raw/` files).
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
