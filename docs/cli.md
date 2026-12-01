# Command line

`apps/cli` builds the `huabridge-fit` binary; [`building.md`](building.md) covers the wrapper and
the desktop app. Live commands must run from the app wrapper because the bundle carries the
Bluetooth usage description macOS requires:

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
(the default), `fit3`, `fit4pro`, `fit5`, `fit5pro` or `magicwatch2`. See [`sim.md`](sim.md).

Set `HUABRIDGE_TRACE=1` for a redacted wire trace on stderr (tags, lengths and JSON key names only).
`fetch` authenticates with the stored credential, never binds, submits the account on every
connection as Gadgetbridge does, and gives each area its own connection and a short pause. It exits
non-zero when every requested area failed, and prints `N of M areas failed` when only some did.

## Try it without a watch

The simulator only needs an obviously fake account id and no watch credential of its own:

```sh
export HUABRIDGE_USER_ID=12345678901234567890
export HUABRIDGE_CREDENTIALS_FILE="$(mktemp -d)/credentials.json"
cargo run -p huabridge-fit -- pair --sim first-bind --confirm-same-account-pair
cargo run -p huabridge-fit -- fetch all --sim default --json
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

Each run writes `samples/<timestamp>/` (`meta.json`, one JSON per area, `raw/` files). `samples/` is
git-ignored because it contains personal health data and device identifiers. Use
`--since`/`--until` (`YYYY-MM-DD`, ISO 8601 or `7d`), `--max-records`, `--no-workout-samples` and
`--ecg-samples` to bound a fetch. The terminal summary shows counts only; `--json` prints full
values. The byte layouts and capability gates are in [`docs/data/`](data/README.md).
