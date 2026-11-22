# Huawei Fit 4 macOS CLI PoC

A macOS command-line tool that pairs with a Huawei Watch Fit 4 over Bluetooth Classic RFCOMM using a conservative, same-Huawei-account flow ported from Gadgetbridge.

`pair` runs LinkParams → DeviceStatus → SecurityNegotiation → PIN → HiChain auth/bind (or a reconnect with the stored credential) → encrypted capability discovery → account submission. It has paired and reconnected with a real Fit 4. It sends no time, settings, sync, reset, watchface or firmware commands. See `docs/` for the observed protocol flow, debugging tools and the investigation history.

## Safety notes

- Sync the watch with Huawei Health first and verify recent records are present there.
- Do not unpair the watch or choose a phone-transfer/factory-reset option for this PoC.
- `probe` opens an RFCOMM channel and transmits one link-parameters query. It never calls a pairing API, but macOS or the watch may still present a system Bluetooth pairing prompt as a side effect of the connection attempt. Cancel unexpected pairing, account-transfer, or reset prompts.
- If RFCOMM is rejected or the watch requests a transfer/reset, stop; do not retry by resetting the watch.
- The `services` command performs SDP discovery, which itself opens a baseband connection, but does not open the Huawei RFCOMM data channel or send application protocol bytes.
- `--capture` writes the raw response bytes to a new file only; it refuses to overwrite. Treat the capture as private protocol data.
- The Huawei user ID is read from `HUAWEI_USER_ID`: the environment first, otherwise the nearest `.env` from the current directory upward. `.env` is git-ignored; `account status` shows only a masked ID.
- `pair` changes the watch's trust state. It requires `--confirm-same-account-pair`, never retries, and stores the watch credential in a `0600` file only after the watch's HiChain proofs verify. Keychain is used only for the one-time `credentials migrate` of older builds. Accept an on-watch pairing confirmation; decline any reset or restore prompt.
- Re-enable phone Bluetooth after testing and verify Huawei Health reconnects.

## Build

Requirements: macOS 13 or newer, Xcode Command Line Tools, Swift 5.9 or newer.

```sh
cd ~/code/HuaweiFitCLI
swift test
swift build
```

`IOBluetooth` is a legacy macOS framework. If macOS requires a Bluetooth usage description, build the small app bundle wrapper (no GUI is included):

```sh
./scripts/build-app.sh
```

The wrapper embeds `NSBluetoothAlwaysUsageDescription`. Run the executable directly so output remains in the current terminal.

## Commands

```sh
swift run huawei-fit doctor
swift run huawei-fit account status
swift run huawei-fit devices
swift run huawei-fit scan --timeout 15
swift run huawei-fit services --device AA:BB:CC:DD:EE:FF
swift run huawei-fit probe --device AA:BB:CC:DD:EE:FF --timeout 12
swift run huawei-fit diagnose --device AA:BB:CC:DD:EE:FF
swift run huawei-fit pair --device AA:BB:CC:DD:EE:FF --timeout 35 --confirm-same-account-pair
swift run huawei-fit fetch capabilities --device AA:BB:CC:DD:EE:FF --json
swift run huawei-fit fetch activity --device AA:BB:CC:DD:EE:FF --since 7d
swift run huawei-fit fetch all --device AA:BB:CC:DD:EE:FF --since 30d --out samples
```

Run live commands from the app wrapper (`.build/HuaweiFitCLI.app/Contents/MacOS/huawei-fit`) so macOS applies the Bluetooth usage description. Set `HUAWEI_FIT_TRACE=1` for a redacted wire trace.

`probe` prints a safety reminder before connecting. To explicitly save the raw response:

```sh
swift run huawei-fit probe --device AA:BB:CC:DD:EE:FF --capture ./fit4-response.bin
```

JSON output is available with `--json`. Add `--verbose` for progress messages on stderr. Addresses shown by `devices`/`scan` can be passed with hyphens or colons.

`devices` lists Bluetooth devices paired with this Mac; `scan` performs a bounded inquiry. The Fit 4 may not appear in either list while connected to the phone. A failed scan is not proof that RFCOMM is unsupported. The device generally needs to be known to macOS for IOBluetooth to create its device object; this CLI intentionally does not initiate pairing.

Set `HUAWEI_USER_ID` only to the same Huawei account used by Huawei Health. Stored credentials are bound to a fingerprint of that ID; `diagnose` reports `credentialState: accountMismatch` if the ID changes.

## Reading data

`fetch` authenticates with the stored credential (it never binds or sends the account command)
and reads one area:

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

Each run writes `samples/<timestamp>/` (`meta.json`, one JSON per area, `raw/` files). `samples/`
is git-ignored: it contains personal health data and device identifiers. Use `--since`/`--until`
(`YYYY-MM-DD`, ISO 8601 or `7d`), `--max-records`, `--no-workout-samples` and `--ecg-samples` to
bound a fetch. The terminal summary shows counts only; `--json` prints full values.

Full protocol notes are in [`docs/data/`](docs/data/README.md).

## What success means

A successful `pair` means the watch completed HiChain authentication with this Mac, encrypted capability discovery worked, and the account command was sent. The account reply is reported as `receivedButUnclassified` (Gadgetbridge does not interpret it either) or `sentNoReplyBeforeTimeout`. It does not establish health-data sync or that Huawei Health on the phone still reconnects.

`swift test` runs fully offline against synthetic peers, including the Fit 4 quirks observed live (missing LinkParams tags, NUL-terminated HiChain JSON, zero request ID on the op-2 result, unsolicited pushes).

## Protocol source and license

The protocol behavior is based on Gadgetbridge's Huawei device support, notably `HuaweiPacket`, `HuaweiTLV`, `HuaweiCrypto`, `DeviceConfig`, `GetLinkParamsRequest`, `GetAuthRequest`, and `SendExtendedAccountRequest`. Gadgetbridge is Copyright (C) its respective contributors and is licensed under AGPL-3.0-or-later. This PoC is provided under the same license; see `LICENSE` and `NOTICE.md`.
