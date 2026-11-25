# Sync timing and the Files payload split

This page records the opt-in timing added to the health sync (`fetch`), the sanitized benchmark
recipe, the actual consumers of the Files area's documents, and the proposed phase-2 payload
split. Phase 1 only adds observations: no command, window, pause, reconnect rule, default or
stored document changes.

## Switch and target

`HUAWEI_FIT_SYNC_TIMING=1` turns the timing on. Only the literal value `1` counts;
unset, empty, `0`, `true` and every other value leave it off. The switch is read once per run.

The lines go to the dedicated `huawei_sync_timing` tracing target, not to
`HUAWEI_FIT_TRACE=1` (`huawei_proto::trace`, `huawei_session::channel`, …). A timing-only run
therefore does not enable the per-frame wire output whose cost it is measuring. Both switches can
be set together when the wire tags are also needed, but that run is a different measurement.

Both front ends install the target from the same session switch:

- `apps/cli/src/main.rs`: `trace_filter`/`init_trace` add
  `huawei_session::fetch::SYNC_TIMING_TARGET` when
  `huawei_session::fetch::sync_timing_enabled()` is true.
- `apps/desktop/src-tauri/src/lib.rs`: `init_trace` adds the same target under the same condition.

Sync timing alone installs only `huawei_sync_timing=debug`. `HUAWEI_FIT_UPLOAD_TIMING=1`,
`HUAWEI_FIT_SYNC_TIMING=1` and `HUAWEI_FIT_TRACE=1` are independent: each selected target is kept
when they are combined, and enabling sync timing never adds the per-frame wire or provider trace.

## What is measured

| Line | Meaning |
|---|---|
| `sync timing area=…` | One requested area. `connections` counts every open including resumed attempts. `open_ms` is the link, authentication, capability discovery and account submission (`SessionOpener::open`). `read_ms` is the area reader itself. `pause_ms` is the intentional host pause before the area plus every reconnect pause; it is not watch time. `total_ms = open_ms + read_ms + pause_ms`; the three are disjoint. Files areas append `files=`, `files_bytes=` and `subreads=`, which are a breakdown inside `read_ms`. |
| `sync timing file area=files subread=…` | One Files protocol step or document: `settings`, `sleep`, `sleepLegacy`, `stress`, `stressLegacy`, `ecg`, `workoutList`, `workoutFiles`. `elapsed_ms` is the step's wall time **and includes `wait_ms`**; `wait_ms` is time inside block-push reads, a subset of `elapsed_ms`, not an additional bucket. `files`/`bytes` count completed transfers inside the step. |
| `sync timing transfer area=files kind=…` | One GPS or PDR file. `kind` is `gps`/`pdr`, never the file name. `elapsed_ms` is the block transfer **including `wait_ms`**; `wait_ms` is the block-push subset. `files`/`bytes` describe the completed transfer. |
| `sync timing run …` | One run: monotonic wall time, area counts by outcome, connections, summed open/read/pause and Files bytes. A cancelled run still logs the partial summary when the future is dropped. |
| `sync timing persist …` | Desktop only, around the store write: `store_ms` is `persist_report`, `rows_ms` is the per-area `sync_runs` loop, `fetch_ms` is the monotonic span around `fetch_areas` (not a UTC timestamp difference). |

Timed but not split in phase 1:

- The open bucket includes authentication, capability discovery and the `1a/05` submission. A
  split needs the connect stage events in the `SessionOpener` contract.
- Request round-trip time inside the command channel is part of `read_ms` for every non-Files
  area. File block-push waits are split because they dominate a File transfer.
- The `file` and `transfer` lines are breakdowns of the Files `read_ms`; do not add them to the
  area totals. A resumed transfer can appear once per attempt, so `files`/`files_bytes` count
  transfers rather than unique payloads.
- `close()` is not attributed to an area; it appears only in the run's residual wall time.
- The simulator's numbers are in-process times, not Bluetooth throughput.

## Privacy

The lines contain durations, counts, byte sizes, the area name and fixed sub-read/kind labels.
They never contain a Bluetooth address, account id, credential, PIN, nonce, token, session key,
file name (which would carry a workout number), date, or health value. Byte sizes and file counts
are metadata; they are required to understand the transfer cost and cannot be removed without
making the benchmark meaningless.

## Sanitized simulator benchmark

The ignored test runs a complete `fetch all` against `huawei-sim` with an explicitly enabled
recorder and prints only the lines above:

```sh
cargo test -p huawei-session --test session2_fetch sync_timing_benchmark \
  -- --ignored --nocapture
```

It is offline, opens no Bluetooth link, writes no sample and reads no credential. Use it to check
the accounting and the relative cost of the Files sub-reads.

The CLI exposes the same lines for a real command. With the app wrapper built:

```sh
HUAWEI_FIT_SYNC_TIMING=1 \
  target/HuaweiFit.app/Contents/MacOS/huawei-fit fetch capabilities \
  --device AA:BB:CC:DD:EE:FF
```

That run installs only `huawei_sync_timing=debug`. Add `HUAWEI_FIT_TRACE=1` when the redacted wire
tags are also needed; the timing lines stay. Add `HUAWEI_FIT_UPLOAD_TIMING=1` for an upload run;
none of the three switches disables another.

## Files consumers (inventory)

The Files area currently runs every gate the watch advertises. These are the actual consumers in
this tree:

| Files document or step | Consumer | Status |
|---|---|---|
| `syncSettings` (`01/31`) | `read_resuming_timed` chooses new vs old RRI/stress sync (`rriNewSync`); tests assert the keys. | Control data; no user-facing payload. Retain. |
| `sleep` (`sequence_data`, dictionary 700013) | Desktop Sleep screen (`queries::dictionary_nights`), CLI JSON/summary. | Detailed nights, score and stages. Retain. |
| `sleepLegacy` (`sleep_state.bin`) | Fallback when the dictionary is empty or rejected; CLI JSON; simulator/fallback tests. Desktop queries currently read `sleep` only, but the fallback is the only source when the dictionary has no data. | Retain with the fallback. |
| `stress` (`rrisqi_data.bin`, new or old sync) | Desktop Today and Trends (`queries::stress_entries`), CLI JSON. | Retain. |
| `ecg` (`ecg_analysis_data.bin`) | No desktop screen or query consumes it. It is stored as a raw file and cached; the CLI reports `sampleCount` and includes floats only with `--ecg-samples`. The Fit 4's bit 106 is clear, so it does not run on the verified unit. | Unused payload; opt-in candidate. |
| `workoutFiles.gps` (`<n>_gps.bin`) | Desktop `persist_files` → `track_points` → Workout detail route; CLI JSON; store/export tests. | Retain. |
| `workoutFiles.pdr` (`<n>_pdr.bin`) | Stored in `track_points`, but `WorkoutDetailPayload` and the UI have no PDR field. No export path reads it. | Unused payload; opt-in candidate. |
| Raw files (`FetchReport::raw_files`) | Desktop `persist_report` stores every raw file; the CLI writes them under `samples/<timestamp>/raw/` for export/diagnostics. | Not rendered by the desktop UI, but the CLI/export path uses them. Do not change without an export check. |
| `workoutList` (`17/07`) | Required to find workouts that announced a trajectory file; also the standalone files connection's only workout read. | Retain. |

## Proposed phase-2 split (exact, not implemented here)

Goal: keep the detailed sleep (including its fallback), stress and GPS defaults; make the payloads
with no consumer opt-in; leave the CLI's current output and the Files-last order unchanged.

1. Add two switches to `ReaderOptions` in `crates/huawei-session/src/areas/mod.rs`, both defaulting
   to `true` so every existing caller and all CLI semantics stay identical:
   - `include_ecg_file` (fetch `ecg_analysis_data.bin` when bit 106 is set);
   - `include_pdr_files` (fetch `<n>_pdr.bin` after each trajectory's GPS).
   Add matching `FetchOptions::with_…` builders next to `with_ecg_samples`.
2. Gate the two call sites:
   - `crates/huawei-session/src/areas/files.rs`, the `if has_ecg` branch in
     `read_resuming_timed`: fetch only when `options.include_ecg_file`; otherwise leave the
     existing `SubRead::skipped("expanded capability 106 (ECG) is not set")` shape and add a
     truthful "not requested" skip only for the desktop path (the CLI defaults to on, so its JSON
     is unchanged).
   - `read_workout_files`: skip the PDR block when `options.include_pdr_files` is false. Do not
     touch `budget.check()`/`completed_one()` for GPS, the current-entry state machine or the
     Fit 4 quirk-7 `pdrError` reporting when PDR is on. With PDR off, the entry simply has
     `pdr: None` and no error.
3. Desktop: `apps/desktop/src-tauri/src/sync.rs` builds `FetchOptions` in `start_sync`; set both
   new flags to `false` there. Sleep, stress, GPS and the raw-file store stay as they are.
4. CLI: leave the default `true` flags in `apps/cli/src/main.rs`. Its `fetch files` output,
   `--out` raw files and `--ecg-samples` semantics stay byte-for-byte compatible.
5. Keep `files` last (`fetch::order_areas`) and keep the resumed Files state unchanged; the two
   flags are per reader options, not per resume item.

Before changing any default, complete these checks:

- **Export paths.** `crates/huawei-store/src/export.rs` builds GPX from GPS only; no PDR or ECG.
  The CLI raw-file export writes whatever `raw_files` contains, so the CLI must keep both flags
  on. The desktop does not export raw tracks today.
- **Sleep fallback.** The dictionary `sleep` → `sleepLegacy` path is untouched. A test must prove
  that an empty/rejected dictionary still reads `sleep_state.bin` with the new flags off.
- **Stress fallback.** New vs old RRI choice from `syncSettings` is untouched; both paths stay.
- **GPS and quirk 7.** GPS stays on by default. With PDR on, the one workout whose `2C/01` has no
  file id still reports `pdrError` while GPS succeeds; with PDR off, no PDR request is made.
- **Capability gates.** ECG remains gated by bit 106; PDR remains part of the trajectory group.
- **Files-last and selection.** `tests/session2_fetch.rs` `files_runs_last...`, the desktop
  selection tests and the scoped `openSync(["files"])` path must stay green.

Tests to add with phase 2: a simulator test with both flags off proving no `ecg`/`pdr` transfer
happens, a default-on test proving the CLI shape is unchanged, a desktop cache test showing Sleep
and routes still populate, and a PDR-off resume test.

## Persistence and checkpoint seams (lane D)

The timing shows where a durable checkpoint could be placed without changing the fetch contract:

- **Earliest per-area document boundary.** In `crates/huawei-session/src/fetch.rs`
  `fetch_areas_with_timing`, `run_area` returns an `AreaRun` with the complete
  `AreaOutcome<serde_json::Value>` and its `raw_files` before the result is inserted into
  `FetchReport::results`. That is the first point where one finished area can be persisted.
- **Current desktop write.** `apps/desktop/src-tauri/src/sync.rs` calls
  `persist_report_to_store` only after the whole `fetch_areas` future returns. A crash mid-run
  loses every area in that report even though the areas before it completed.
- **Per-area rows.** The following loop calls `record_area` for each report entry. A checkpoint
  writer needs the same row per completed area, but must be idempotent: a resumed run can report
  the same area twice. `persist_report` also writes the area cache document and raw files, so a
  checkpoint should call an equivalent per-area path rather than the whole report.
- **Sink limitation.** `FetchProgressSink`/`FetchEvent` carries only the area status, not the
  document. A checkpoint sink needs either a new internal hook where `AreaRun` is returned or a
  per-area variant of `persist_report`; the public `FetchReport` should stay unchanged.
- **Timing relation.** `sync timing area=…` is emitted as each area finishes; `sync timing
  persist=…` in the desktop measures the bulk write. A checkpoint implementation should add its
  own duration/count line and must not store the timing values as health data.

## Off-mode overhead and read behaviour

When `HUAWEI_FIT_SYNC_TIMING` is unset, the production path still creates one empty `SyncTiming`
per run but never formats a line, calls tracing or stores an area record. Per open attempt it takes
two monotonic timestamps (around `open` and `read`) and, when the live pause is non-zero, one around
the pause; the Files area uses a disabled `FilesTiming` whose empty vectors do not allocate and
whose recording methods are no-ops. The per-block `Instant` captures are skipped, so the only
per-block addition is the saturating byte/file arithmetic. No command, await, deadline, pause,
retry, read order or cancellation point differs; `sync_timing_does_not_change_the_read_order_or_the_report`
compares the report, raw files, progress events, opened areas and the commands every simulator
connection served with the recorder off and on.

When enabled, the additional work is the formatted area/file/transfer strings and the ledger
vectors. The file and transfer `elapsed_ms` include their `wait_ms`; the area `read_ms` includes
those sub-reads, so the sub-read lines are a breakdown and must not be added to the area totals.

## Implementation notes

- Timing is disabled by default and keeps no per-area record when disabled; the enabled path is
  `SyncTiming` in `crates/huawei-session/src/fetch.rs` and `FilesTiming` in
  `crates/huawei-session/src/areas/files.rs`.
- `fetch_areas_with_timing` is the test seam; production `fetch_areas` is unchanged for callers.
- The benchmark and unit tests assert only counts, labels and byte arithmetic, never a wire byte
  or a health value.
