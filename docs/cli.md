# Command line

`apps/cli` builds the `huabridge-cli` binary; [`building.md`](building.md) covers the wrapper and
the desktop app. Live commands must run from the app wrapper because the bundle carries the
Bluetooth usage description macOS requires:

```sh
target/HuaBridge.app/Contents/MacOS/huabridge-cli doctor
```

The same binary runs from Cargo for simulator work:

```sh
cargo run -p huabridge-cli -- account status
cargo run -p huabridge-cli -- devices
cargo run -p huabridge-cli -- scan --timeout 15
cargo run -p huabridge-cli -- services --device AA:BB:CC:DD:EE:FF
cargo run -p huabridge-cli -- probe --device AA:BB:CC:DD:EE:FF --timeout 12
cargo run -p huabridge-cli -- diagnose --device AA:BB:CC:DD:EE:FF
cargo run -p huabridge-cli -- diagnose --device AA:BB:CC:DD:EE:FF --report --draft
cargo run -p huabridge-cli -- pair --device AA:BB:CC:DD:EE:FF --confirm-same-account-pair
cargo run -p huabridge-cli -- fetch capabilities --device AA:BB:CC:DD:EE:FF --json
cargo run -p huabridge-cli -- fetch activity --device AA:BB:CC:DD:EE:FF --since 7d
cargo run -p huabridge-cli -- fetch all --device AA:BB:CC:DD:EE:FF --since 30d --out samples
```

## Commands

| Command | What it does |
|---|---|
| `doctor` | Reports platform and Bluetooth controller state without connecting. |
| `devices` | Lists Bluetooth devices already paired with this machine. |
| `scan --timeout <seconds>` | Runs a bounded Bluetooth inquiry. |
| `services --device <addr>` | Queries SDP records without opening the data channel. |
| `probe --device <addr> [--capture <path>]` | Sends one link-parameters query and prints the redacted reply; `--capture` writes the raw reply to a new file and never overwrites. |
| `diagnose --device <addr>` | Shows local state and stored-credential status without a write. `--report` prints the verification report; `--draft` (only with `--report`) adds a draft registry row and the pre-filled [`devices/verification.md`](devices/verification.md) §9 results template; `--evidence <dir>` writes the diagnostic evidence bundle over one read-only connection, and `--keep-raw` adds verbatim files. |
| `pair --device <addr> --confirm-same-account-pair` | Bonds with the watch over Bluetooth when macOS has not paired it yet (accept the confirmation on the watch), then authenticates, binds or reconnects, and submits the account id. This changes the watch's trust state. |
| `fetch <area> --device <addr>` | Reads one data area. Options: `--since`, `--until`, `--out`, `--max-records`, `--no-workout-samples`, `--ecg-samples`. |
| `credentials status --device <addr>` | Inspects stored watch credentials. |
| `account status` | Prints the configured Huawei account id, masked. |
| `music upload <file> --confirm-upload` | Sends one audio file to the watch's music storage. `--title` and `--artist` override the stored metadata. |
| `music delete --track-id <id> --yes` | Deletes selected tracks or playlists (`--playlist-id`); without `--yes` nothing connects. |
| `watchfaces activate <name>` | Makes an installed face the active face. |
| `watchfaces delete <name> --confirm` | Deletes an installed face that was not shipped with the watch. |

`pair` and the writes are explicit changes; `music upload`, `music delete` and `watchfaces
activate|delete` send only the commands the protocol policy allows. On an experimental model each
write needs `--experimental-ok`. The read commands never write to the watch, and no read command
binds or changes the trust state.

`diagnose --report --draft` is the promotion helper: it prints a draft `model(...)` call in the
shape of `crates/huabridge-devices/src/registry.rs` and the `devices/verification.md` §9 results
template, filled from the report. With `--json` both strings arrive in a `draft` object
(`registryRow`, `resultsTemplate`). The row is a proposal, not a registry change: it is not
compiled, the tier is always `Support::Unverified`, and every fact the report cannot answer stays a
`<placeholder>`. Both artifacts come only from the report's redacted fields, so they carry no
address, account id, serial or observed Bluetooth name; still review every field before adding the
row.

## Global options

| Option | Effect |
|---|---|
| `--json` | Emits JSON instead of the human summary. |
| `--verbose` | Prints progress messages on stderr. |
| `--sim [scenario]` | Replaces the watch with the in-process simulator; bare `--sim` means `default`. |
| `--sim-model <model>` | Plays `watch-fit-4` (the default), `fit3`, `fit4pro`, `fit5`, `fit5pro` or `magicwatch2`. |
| `--sim-files <dir>` | Serves the raw files of one `samples/<run>` directory from the simulator. |
| `--sim-push <service/command>` | Injects an unsolicited watch push into simulated music reads; diagnostics only, repeatable. |
| `--timeout <seconds>` | Per-request deadline, greater than 0 and at most 120. |
| `--no-submit-account` | Diagnostics only: leaves the `1a/05` account submission off this connection. No environment variable can do this. |

`--sim` makes the whole CLI work without Bluetooth. Scenarios are `default`, `first-bind`,
`resume-bind`, `forgotten-step1`, `bad-proof`, `phone-busy`, `drop-mid-file`, `slow-link` and
`unknown-model`; see [`sim.md`](sim.md) for what each fault models.

Set `HUABRIDGE_TRACE=1` for a redacted wire trace on stderr (tags, lengths and JSON key names only).
`fetch` authenticates with the stored credential, never binds, submits the account on every
connection as Gadgetbridge does, and gives each area its own connection and a short pause. It exits
non-zero when every requested area failed, and prints `N of M areas failed` when only some did.

## Try it without a watch

The simulator only needs an obviously fake account id and no watch credential of its own:

```sh
export HUABRIDGE_USER_ID=12345678901234567890
export HUABRIDGE_CREDENTIALS_FILE="$(mktemp -d)/credentials.json"
cargo run -p huabridge-cli -- pair --sim first-bind --confirm-same-account-pair
cargo run -p huabridge-cli -- fetch all --sim default --json
```

`pair` writes the simulator credential to `HUABRIDGE_CREDENTIALS_FILE` when it is set, and to
`~/.config/huabridge/credentials.json` otherwise; the temporary path above keeps a real
configuration untouched. `fetch` writes the run under `samples/`, which is git-ignored.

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

## Samples

Each run writes `samples/<timestamp>/`:

- `meta.json` describes the run, the watch and the selected window;
- one JSON file per area holds the parsed records;
- `raw/` holds the verbatim files a `files` read downloaded.

`--out <dir>` changes the sample root. Use `--since`/`--until` (`YYYY-MM-DD`, ISO 8601 or `7d`),
`--max-records`, `--no-workout-samples` and `--ecg-samples` to bound a fetch. The terminal summary
shows counts only; `--json` prints full values.

`samples/` is git-ignored because it contains personal health data and device identifiers. Never
commit it, attach it to an issue, or share it. The byte layouts and capability gates are in
[`data/README.md`](data/README.md), and [`data/samples.md`](data/samples.md) has the directory
reference.
