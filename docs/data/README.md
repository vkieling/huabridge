# Reading data from a Huawei watch

This directory documents every data area the CLI can read, the protocol bytes involved, and how
the results are stored. Everything here is read-only with respect to health records: the only
writes are the protocol acknowledgements the watch requires (see [files.md](files.md) and
[p2p.md](p2p.md)) and the two explicit music writes, one upload and one delete, described in
[music-upload.md](music-upload.md) and [other.md](other.md).

The implementation lives in `crates/huabridge-proto/src/codec` (parsing) and
`crates/huabridge-session/src/areas` (orchestration). Each page below is the contract those
modules implement.

| Module | Protocol | Purpose |
|---|---|---|
| `codec::encoding`, `tlv` | — | TLV/big-endian helpers, `0x7f` error handling |
| `areas::device`, `codec::device` | `01` | product info, battery, sync flags, wear/connect status |
| `areas::activity`, `codec::activity` | `07` | daily totals, per-minute activity, basic sleep |
| `areas::workouts`, `codec::workout` | `17` | workout summaries, samples, pace, SpO2, sections, VO₂max |
| `areas::alarms`, `codec::alarms` | `08` | event and smart alarms |
| `areas::watchface`, `codec::watchface` | `27` | watchface parameters, installed faces, names |
| `areas::{apps,music,contacts}` | `2A`, `25`, `03` | apps, watch music, contact capacity |
| `codec::file_transfer` | `2C`/`0A` | chunked file transfer |
| `parsers::{sequence,stress,ecg,gps,pdr}` | — | `sequence_data`, stress, ECG, GPS, PDR parsers |
| `areas::files` | `2C`/`0A` | sleep/stress/ECG/workout-file orchestration |
| `areas::p2p`, `codec::p2p` | `34` | data dictionary (temperature, HRV, emotion, apnea) |
| `session::fetch` | — | area dispatch, capability summary |

## Command

```sh
# capability map only (no health data)
huabridge-cli fetch capabilities --device AA:BB:CC:DD:EE:FF --json

# one area into samples/<timestamp>/
huabridge-cli fetch activity --device AA:BB:CC:DD:EE:FF --since 7d

# everything, including raw files
huabridge-cli fetch all --device AA:BB:CC:DD:EE:FF --since 30d --out samples
```

`fetch` uses the verified credential from `~/.config/huabridge/credentials.json` and never binds.
Every connection submits the account (`1a/05`) after capability discovery, as the reference client does;
that is what keeps the Fit 4 from ending it after about 26 s (`fit4-observed.md` quirk 8). It
requires `pair` to have succeeded once. Live commands must run through the app bundle:

```sh
scripts/build-cli-app.sh
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch capabilities --device AA:BB:CC:DD:EE:FF
```

On the wire `fetch` stays read-only: the only packets it originates are the replies the watch asks
for — `2C/06` (or `0A/06`) file-complete and the P2P `cmd 3` acknowledgement — plus the account
submission. Files are fetched last; afterwards the owner confirms Huawei Health still reconnects.

Options:

| Option | Meaning |
|---|---|
| `--since`, `--until` | `YYYY-MM-DD`, ISO 8601 or a day offset (`7d`). Default: last 7 days. |
| `--max-records` | Cap on indexed records (steps/sleep/workouts/music), default 2000 |
| `--no-workout-samples` | Fetch workout summaries without the sample series |
| `--ecg-samples` | Include ECG waveform floats in JSON (raw file is always stored) |
| `--out` | Sample root, default `samples` (git-ignored) |
| `--json` | Print the full result instead of the summary |

## Areas

| Area | Service | Capability gate | Read it in |
|---|---|---|---|
| `capabilities` | `01/02`,`01/03`,`01/37` | always | [capabilities.md](capabilities.md) |
| `device` | `01` | service `0x01` | [device.md](device.md) |
| `activity` | `07` | service `0x07` | [activity.md](activity.md) |
| `sleep` | `07` | service `0x07` | [sleep.md](sleep.md) |
| `workouts` | `17` | service `0x17`, `17/15` | [workouts.md](workouts.md) |
| `alarms` | `08` | reads `08/03`, `08/04`; event write `08/01` | [other.md](other.md) |
| `watchfaces` | `27` | `27/01`, `27/02` | [watchfaces.md](watchfaces.md) |
| `apps` | `2A` | `2A/06`, `2A/03` | [other.md](other.md) |
| `music` | `25` | `25/04`, `25/05` | [other.md](other.md) |
| `contacts` | `03` | `03/02` | [other.md](other.md) |
| `files` | `2C`/`0A` | `07/16`, `20/09`, bit 106, bit 143 | [files.md](files.md) |
| `p2p` | `34` | service `0x34`, bits 29/107/206/235 | [p2p.md](p2p.md) |
| `all` | — | every area above | — |

Each area reports `error` (or `skipped`) independently; one failing area does not stop the rest.
The watch refuses commands after a long single session (`0x000186A4`), so `fetch` still opens one
authenticated connection per area with a short pause between them. Every connection submits the
account (`1a/05`), which is what keeps it alive: before 2026-11-23 the watch ended it about 26 s
after it opened, reads and uploads alike (`fit4-observed.md` quirk 8). A live fetch therefore
passes no per-connection budget and reads each area in one connection. The long areas (`activity`,
`sleep`, `workouts`, `files`) still keep a resume state: a genuine link drop reconnects and
continues where the previous connection stopped, and a diagnostic `FetchOptions::with_session_budget`
can force the same path. With a budget set, `files` stops starting a new file six seconds before it
ends (one GPS file took 2.5–6 s live), and a file interrupted mid-transfer is downloaded again from
the start on the next connection.
See [fit4-observed.md](fit4-observed.md) for what the development Fit 4 actually returned, and
the firmware-specific deviations found while testing.

## Desktop sync selection

The desktop app's top bar has a split **Sync now** button. The main half runs the user's saved
selection; the chevron opens a menu of watch areas with a one-line description of the screen each
one feeds. The menu's checkboxes are saved immediately as the default on this Mac
(`fit-reader.sync-selection.v1` in localStorage), so there is no separate save step.

- The six standard areas — `device`, `activity`, `sleep`, `workouts`, `music`, `files` — are
  selected by default and behave like the old full run.
- `alarms`, `watchfaces` and `apps` are opt-in: only the Watch settings screen consumes them, and
  each costs one short connection. `p2p` is not offered because no desktop screen renders its
  dictionary.
- A screen's own sync (`openSync(["files"])`, Connect's first sync) passes an explicit area list
  and bypasses the saved selection. The post-pairing first sync reads all six standard areas.
- The menu never allows an empty selection; a corrupt or empty saved value falls back to all six.
- The capability map is captured from the `device` session. Deselecting Device therefore leaves the
  capability list as of the last read: nothing else refreshes it.
- Each run reads only what is new once durable coverage proves the requested older part was
  already stored: activity since the newest stored minute minus 3 h, basic sleep and the Files
  documents since their own newest stored end minus 36 h, and a workout's detail or trajectory only
  when the store has marked it proven complete (a capped, failed or partially parsed source keeps
  the full window and is retried). A first sync, a migrated store, a wider `since_days`, a
  failed/partial read or a source with no coverage keeps the full window; the chevron menu's
  **Full resync** does so explicitly for recovery. The CLI keeps its fixed window. See
  [`../desktop.md`](../desktop.md), "Incremental sync".
- The desktop does not download the ECG or PDR payloads because no screen or query consumes them;
  the CLI keeps both. See [`../desktop.md`](../desktop.md), "Incremental sync".

`SyncDialog` counts only the areas the run requested, because the Rust app builds its per-area
report from the request. See [`../desktop.md`](../desktop.md), "Sync selection" for the
model, the UX decisions and the tests.

## What the reference client covers, and what is missing

The reference client is the reference implementation (`HuaweiSupportProvider`, `HuaweiWorkoutSyncManager`,
`HuaweiFileDownloadManager`, `HuaweiP2PDataDictionarySyncService`). The CLI ports the read paths
and the parsers. Not ported:

- playback/notification/settings writes, OTA and watchface uploads;
- live RR-interval measurement (`19/01`), which starts a measurement on the watch;
- the dual RFCOMM channel (`01/3C`); the Fit 4 answers `2C` on the main channel while dual
  channel is inactive;
- sleep analysis from `sleep_data.bin` PPG/ACC streams (the reference client leaves it as a FIXME).

Music upload is implemented separately from `fetch`, behind `Intent::UploadMusic`; its wire
sequence and its open points are in [music-upload.md](music-upload.md). Music deletion is the
separate `Intent::MusicManage` write over `25/08`; its layout and the live open points are in
[other.md](other.md), "Music operations". Watchface activation and deletion are the separate
`Intent::WatchfaceManage` write over `27/03`; the host rules and the live runbook are in
[watchfaces.md](watchfaces.md), "Phase 3". Installing a `.hwt` is still not ported.

## Privacy

Health values, the serial number, the device name and raw files are personal. `samples/` is in
`.gitignore`; do not commit it or paste its contents into issues. The terminal summary prints
counts only; `--json` prints full values. [`../desktop.md`](../desktop.md), "Incremental sync"
records the opt-in sync timing and never includes health values, addresses or file names.
