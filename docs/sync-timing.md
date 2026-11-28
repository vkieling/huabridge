# Sync timing and the payload split

This page records the opt-in timing added to the health sync (`fetch`), the sanitized benchmark
recipe, the actual consumers of the Files area's documents, the phase-2 payload split, the desktop's
per-area checkpoints and incremental windows, and the measured before/after cost.

Phase 1 only adds observations. Phase 2 makes the two payloads with no consumer opt-in and leaves
the CLI's output byte-compatible. Phase 3 narrows the desktop's windows from durable history and
persists each finished area as soon as it completes.

## Switch and target

`HUABRIDGE_SYNC_TIMING=1` turns the timing on. Only the literal value `1` counts;
unset, empty, `0`, `true` and every other value leave it off. The switch is read once per run.

The lines go to the dedicated `huabridge_sync_timing` tracing target, not to
`HUABRIDGE_TRACE=1` (`huabridge_proto::trace`, `huabridge_session::channel`, …). A timing-only run
therefore does not enable the per-frame wire output whose cost it is measuring. Both switches can
be set together when the wire tags are also needed, but that run is a different measurement.

Both front ends install the target from the same session switch:

- `apps/cli/src/main.rs`: `trace_filter`/`init_trace` add
  `huabridge_session::fetch::SYNC_TIMING_TARGET` when
  `huabridge_session::fetch::sync_timing_enabled()` is true.
- `apps/desktop/src-tauri/src/lib.rs`: `init_trace` adds the same target under the same condition.

Sync timing alone installs only `huabridge_sync_timing=debug`. `HUABRIDGE_UPLOAD_TIMING=1`,
`HUABRIDGE_SYNC_TIMING=1` and `HUABRIDGE_TRACE=1` are independent: each selected target is kept
when they are combined, and enabling sync timing never adds the per-frame wire or provider trace.

## What is measured

| Line | Meaning |
|---|---|
| `sync timing area=…` | One requested area. `connections` counts every open including resumed attempts. `open_ms` is the link, authentication, capability discovery and account submission (`SessionOpener::open`). `read_ms` is the area reader itself. `pause_ms` is the intentional host pause before the area plus every reconnect pause; it is not watch time. `total_ms = open_ms + read_ms + pause_ms`; the three are disjoint. Files areas append `files=`, `files_bytes=` and `subreads=`, which are a breakdown inside `read_ms`. |
| `sync timing file area=files subread=…` | One Files protocol step or document: `settings`, `sleep`, `sleepLegacy`, `stress`, `stressLegacy`, `ecg`, `workoutList`, `workoutFiles`. `elapsed_ms` is the step's wall time **and includes `wait_ms`**; `wait_ms` is time inside block-push reads, a subset of `elapsed_ms`, not an additional bucket. `files`/`bytes` count completed transfers inside the step. |
| `sync timing transfer area=files kind=…` | One GPS or PDR file. `kind` is `gps`/`pdr`, never the file name. `elapsed_ms` is the block transfer **including `wait_ms`**; `wait_ms` is the block-push subset. `files`/`bytes` describe the completed transfer. |
| `sync timing run …` | One run: monotonic wall time, area counts by outcome, connections, summed open/read/pause and Files bytes. A cancelled run still logs the partial summary when the future is dropped. |
| `sync timing checkpoint area=…` | Desktop only, one finished area: `persist_ms` is the per-area cache + typed + raw-file write done before the next area starts. |
| `sync timing persist …` | Desktop only, around the final bulk store write: `store_ms` is the remaining `persist_report` work, `rows_ms` is the per-area `sync_runs` loop, `fetch_ms` is the monotonic span around `fetch_areas` (not a UTC timestamp difference). |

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

The ignored test runs a complete `fetch all` against `huabridge-sim` with an explicitly enabled
recorder and prints only the lines above:

```sh
cargo test -p huabridge-session --test session2_fetch sync_timing_benchmark \
  -- --ignored --nocapture
```

A second ignored test runs the desktop shape (both payload flags off, then a second, narrower run)
so the incremental win is measurable offline:

```sh
cargo test -p huabridge-session --test session2_fetch sync_timing_desktop_benchmark \
  -- --ignored --nocapture
```

It is offline, opens no Bluetooth link, writes no sample and reads no credential. Use it to check
the accounting and the relative cost of the Files sub-reads.

The CLI exposes the same lines for a real command. With the app wrapper built:

```sh
HUABRIDGE_SYNC_TIMING=1 \
  target/HuaBridge.app/Contents/MacOS/huabridge-fit fetch capabilities \
  --device AA:BB:CC:DD:EE:FF
```

That run installs only `huabridge_sync_timing=debug`. Add `HUABRIDGE_TRACE=1` when the redacted wire
tags are also needed; the timing lines stay. Add `HUABRIDGE_UPLOAD_TIMING=1` for an upload run;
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
| `ecg` (`ecg_analysis_data.bin`) | No desktop screen or query consumes it. It is stored as a raw file and cached; the CLI reports `sampleCount` and includes floats only with `--ecg-samples`. The Fit 4's bit 106 is clear, so it does not run on the verified unit. | No desktop consumer. Opt-in (desktop off, CLI on). |
| `workoutFiles.gps` (`<n>_gps.bin`) | Desktop `persist_files` → `track_points` → Workout detail route; CLI JSON; store/export tests. | Retain. |
| `workoutFiles.pdr` (`<n>_pdr.bin`) | Stored in `track_points`, but `WorkoutDetailPayload` and the UI have no PDR field. No export path reads it. | No consumer. Opt-in (desktop off, CLI on). |
| Raw files (`FetchReport::raw_files`) | Desktop `persist_report` stores every raw file; the CLI writes them under `samples/<timestamp>/raw/` for export/diagnostics. | Desktop stores only GPS/sleep/stress bytes now; the CLI keeps every file. |
| `workoutList` (`17/07`) | Required to find workouts that announced a trajectory file; also the standalone files connection's only workout read. | Retain. |

## Phase-2 payload split (implemented)

Goal: keep the detailed sleep (including its fallback), stress and GPS defaults; make the payloads
with no consumer opt-in; leave the CLI's current output and the Files-last order unchanged.

1. Two switches on `ReaderOptions` in `crates/huabridge-session/src/areas/mod.rs`, both defaulting to
   `true` so every existing caller and all CLI semantics stay identical:
   - `include_ecg_file` (fetch `ecg_analysis_data.bin` when bit 106 is set);
   - `include_pdr_files` (fetch `<n>_pdr.bin` after each trajectory's GPS).
   They have `FetchOptions::with_ecg_file` and `with_pdr_files` builders next to `with_ecg_samples`.
2. The two call sites are gated:
   - `crates/huabridge-session/src/areas/files.rs`, the `if has_ecg` branch in
     `read_resuming_timed`: with the flag off and bit 106 set, the sub-read is
     `skipped: "ECG file was not requested by this sync"` and no transfer starts. With bit 106
     clear the capability sentence is unchanged.
   - `read_workout_files`: the PDR block is skipped when `include_pdr_files` is false. The GPS
     `budget.check()`/`completed_one()`, the current-entry state machine and the Fit 4 quirk-7
     `pdrError` are untouched; with PDR off the entry simply has `pdr: None` and no error.
3. The desktop `start_sync` sets both flags to `false`. Sleep, stress, GPS and the raw-file store
   stay as they are.
4. The CLI leaves the default `true` flags. Its `fetch files` output, `--out` raw files and
   `--ecg-samples` semantics stay byte-for-byte compatible.
5. `files` stays last (`fetch::order_areas`), and the resumed Files state is unchanged; the flags
   are per reader options, not per resume item.

Pre-change checks and their tests:

- **Export paths.** `crates/huabridge-store/src/export.rs` builds GPX from GPS only; no PDR or ECG.
- **Sleep fallback.** The dictionary `sleep` → `sleepLegacy` path is untouched; the desktop cache
  test proves the dictionary nights still populate with the flags off.
- **Stress fallback.** New vs old RRI choice from `syncSettings` is untouched.
- **GPS and quirk 7.** GPS stays on; the default-on simulator test still sees quirk 7's one
  `pdrError`, while the PDR-off run has no PDR transfer or error.
- **Capability gates.** ECG remains gated by bit 106; PDR remains part of the trajectory group.
- **Files-last and selection.** The existing tests stay green.

Tests added with phase 2:

- `the_phase_two_flags_off_skip_the_ecg_and_pdr_transfers` (both off: no PDR entry, raw file or
  `2C/01` init; ECG absent; default still has PDR and quirk 7).
- `the_cli_reader_defaults_keep_the_ecg_and_pdr_files_on` (the CLI shape is unchanged).
- `a_desktop_sync_still_stores_sleep_and_routes_with_the_phase_two_flags_off`.
- `the_files_area_resumes_with_pdr_off`.

## Persistence and checkpoint seams

The timing shows where a durable checkpoint can be placed without changing the fetch contract:

- **Earliest per-area document boundary.** In `crates/huabridge-session/src/fetch.rs`
  `fetch_areas_with_checkpoint`, the `AreaRun` is complete before it is inserted into
  `FetchReport::results`. `AreaCheckpoint::area_finished` receives that document and its raw files
  there.
- **Desktop write.** `apps/desktop/src-tauri/src/sync.rs`'s `StoreCheckpoint` calls `persist_area`
  (area cache document + typed rows + raw files) and `record_area` as soon as an area finishes. A
  crash, cancel or later area failure keeps every area before it. `sync timing checkpoint` reports
  the write time.
- **Idempotency.** `persist_area` is safe to call twice: the cache write replaces the document and
  every typed table is keyed by time/number. `StoreCheckpoint` also remembers the areas it wrote,
  so the final bulk `persist_report_skipping` skips them, their `sync_runs` rows and (for Files)
  their raw files. A resumed run that reports an area twice therefore creates no second row.
- **Cancellation.** A cancelled desktop run now reports `ok = false` but keeps its checkpointed
  areas and shows their record counts. The dialog's done/skip/failed states are unchanged.

## Phase 3: incremental windows

The desktop no longer reads a fixed `since_days` window for every area. Each area starts at its
newest durable data point minus a safety overlap, clamped to `[now − since_days, now]`, **but only
when durable coverage proves the requested older part was already read**. The constants are
`ACTIVITY_WINDOW_OVERLAP` (3 h) and `SLEEP_WINDOW_OVERLAP` (36 h) in
`apps/desktop/src-tauri/src/sync.rs`. A first sync, an empty or migrated store, a wider
`since_days`, a failed/partial read, and the Sync menu's **Full resync** read the full window.

`FetchOptions::window_for(area)` returns the per-area override (or the shared window), so the CLI's
one window is unchanged. The report's `since`/`until` still describe the shared window.

### Durable coverage (why narrowing is safe)

`source_coverage` (migration 6) stores one continuous interval per device and **source**:
`[continuous_from, covered_to]` is the window that source was successfully stored over. A row is
written only after the area's data reached the store, so a failed persist cannot narrow the next
run. A read that starts after the stored `covered_to` is a gap and restarts the interval; an older
disconnected read does not displace the recent tail.

A source narrows only when both hold:

- `continuous_from <= base.since` — the requested older part was covered by an earlier run;
- `covered_to >= newest stored point` (when the source has data) — the tail before the newest point
  is covered, not just the older part.

Otherwise the area keeps the full `base` window. This is what preserves first and backfill history:

| Situation | Coverage | Result |
|---|---|---|
| First sync / fresh store | no row | full window |
| Database migrated from an older build | no row (migration 6 starts empty) | full window once, then covered |
| User asks for a wider `since_days` | row starts later than `base.since` | full window (backfill) |
| Last area read failed, was cancelled, or the store rejected it | no new row | full window for that source |
| Activity or basic sleep hit `max_records` (`recordsTruncated`) | no row | full window; the stored prefix is kept, the rest is read next time |
| Files area succeeded but one sub-read errored | that sub-read's source has no row | that source (and therefore the shared Files window) stays full |
| Files sub-read was skipped by a capability gate | no row | full window; a later supported read must backfill |
| Files sleep used the legacy `sleep_state.bin` fallback | no row | full window; its periods are cached, not in the durable store |
| Files stress was an unsupported version (`note`/`version`, raw bytes only) | no row | full window; no entries reached `stress_intervals` |
| Successful, untruncated read with no data | row exists | narrows from the covered end |
| Successful, untruncated read stored data | row exists | narrows from the newest point minus the overlap |

Coverage is per source: basic sleep (`07/0D`), the Files sleep document (dictionary or legacy
fallback), stress and the trajectory listing never advance one another's start. The Files area has
one `2C/01` window, so it takes the earliest of its three sources; an uncovered source keeps the
whole Files window open. On a watch whose stress file is an unsupported version, `stress` coverage
never forms and the Files window stays full (only the trajectory/detail markers still cut the
per-workout transfers). Workout detail/trajectory skips use the per-workout markers, not coverage.

### How Gadgetbridge chooses its start

Gadgetbridge stores a last-fetch timestamp per data type rather than using one window:

| Data | Where the start comes from |
|---|---|
| Activity (steps) | `HuaweiSampleProvider.getLastStepFetchTimestamp()` — newest stored `0x0b` source (`HuaweiSampleProvider.java:135-188`). |
| Sleep | `getLastSleepFetchTimestamp()` over sources `0x0a`/`0x0d`, combined with `HuaweiSleepStatsSampleProvider.getLastSleepFetchTimestamp()` by taking the later one (`HuaweiSupportProvider.java:1685-1692`). |
| ECG | `HuaweiEcgDataProvider.getLatestEndTimestamp()` (`HuaweiSupportProvider.java:1694`, `HuaweiEcgDataProvider.java:85`). |
| Sleep/stress files | The same `sleepStart` is passed to `downloadTruSleepData(start, end)` and `downloadStressData(start, end)` (`HuaweiSupportProvider.java:1730-1734`). |
| Workouts | `HuaweiWorkoutSyncManager.getStartTimeFromDb()` — newest workout end + 1, falling back to 2022-06-10 (`HuaweiWorkoutSyncManager.java:124-126`, `:741-786`). |

The activity/sleep/ECG starts are also written to the `lastSyncTimeMillis` preference after a
background sync and consumed on the next one (`HuaweiSupportProvider.java:1675-1683`). Gadgetbridge
has no separate coverage proof; this host adds one so a first, migrated or widened read cannot skip
history just because a recent row exists.

### Per-area decisions

| Area | Stored history used | Overlap | Coverage source | Does the watch accept an arbitrary start? | Decision |
|---|---|---|---|---|---|
| `activity` (daily totals + minutes) | `MAX(activity_minutes.ts)` | 3 h | `activity` | Yes. `07/0A` carries `since`/`until` as u32 seconds and the reader re-sends it on every connection. | Narrow when `activity` coverage covers `base.since` and the newest minute, and the report is not `recordsTruncated`. The current hour is still being backfilled; 3 h covers it plus one container. |
| `sleep` (`07/0D`) | `MAX(sleep_periods.end_ts)` only | 36 h | `sleep-basic` | Yes. `07/0C` carries `since`/`until`. | Narrow when `sleep-basic` coverage covers the window and the report is not `recordsTruncated`. A Files dictionary night never narrows this stream. A night spans midnight and is finalised in the morning; 36 h covers the last complete night and the one in progress. |
| `files` — sleep document | `MAX(truesleep_nights.end_ts)` | 36 h | `files-sleep` | Yes. `2C/01` carries `since`/`until` for the file list. | Narrow only with `files-sleep` coverage from a parsed dictionary (`sleeps`). The legacy `sleep_state.bin` fallback and a capability skip do not count: neither proves durable dictionary history for a later supported read. |
| `files` — stress | `MAX(stress_intervals.end_ts)` | 36 h | `stress` | Yes. Same `2C/01` window. | Narrow only with `stress` coverage from parsed `entries`. An `error`, a capability skip, or an unsupported version (`note`/`version`, raw bytes only) does not advance it. |
| `files` — trajectories | `MIN(workouts.start_ts)` of a route not marked complete | 36 h; the old workout start for a missing route | `trajectories` | Yes. Same `2C/01` window. | Narrow only with `trajectories` coverage from a parsed `workoutFiles` array; a missing route widens to that workout. A wider `since_days` without coverage reads the full window so older workouts can be listed and fetched. |
| `files` overall | Earliest of the three sources above | — | — | — | One `2C/01` window: an uncovered source keeps the whole Files window full. A missing route must not be hidden by a narrow list. |
| `workouts` — list | None (the `17/07` list is cheap) | — | — | Yes, with the documented too-wide split (`17/07` `0x0001E079`). | List over the **full** run window, exactly as before. |
| `workouts` — summary/pace/SpO₂/sections/samples | `workouts.detail_complete = 1` | — | — | The detail requests are keyed by workout number, not time. | Skip only a workout whose document carries the reader's `detailComplete: true` proof (desktop-only; absent from the CLI JSON), and set the marker only after the summary, samples and durable extras all land. A missing/`false` proof, a failed summary, or a dropped page leaves it unmarked and it is retried. |
| `files` — GPS/PDR | `workouts.trajectory_complete = 1` | — | — | Keyed by workout number. | Skip a trajectory already stored with a parsed GPS (and no PDR error when PDR is requested). |
| `p2p` | None usable | — | — | The dictionary query carries a window in milliseconds, but this tree has no documented per-record start and the desktop does not offer the area. | Keep the full run window and document the gap. |
| `device`, `alarms`, `watchfaces`, `apps`, `music`, `contacts`, `capabilities` | None (no time-range read) | — | — | Readers take the shared window but send lists/no health range. | Keep the shared window. |
| `files` — ECG | — | — | — | — | Off in the desktop entirely (phase 2). |

SpO₂ has no separate read: the per-minute value is in `activity_minutes` (activity window) and the
workout value is part of the workout detail (detail marker).

### Merge semantics

- `activity_minutes` upserts by `(device, ts)` and keeps the newer non-null value; the overlapping
  minutes are one row each (`overlapping_activity_windows_upsert_without_losing_minutes`).
- `sleep_periods` upserts by `(device, start_ts, type_code)`. Its delete is scoped to the
  record's own start/end span, not the window-relative record index, so a narrower sleep read
  cannot erase periods from another night with the same index
  (`sleep_upserts_are_idempotent_and_nights_group_across_midnight`).
- `truesleep_nights` upserts by `(device, start_ts)`; `stress_intervals` by
  `(device, start_ts, end_ts)`; both keep a newer capture and never shrink
  (`overlapping_truesleep_and_stress_windows_upsert_and_never_shrink`).
- Workout summaries merge fields, samples upsert by `(device, workout, ts)` and extras replace per
  workout. The detail marker is a proof, not a guess: the reader adds `detailComplete` only when
  the desktop asks for it and only when every requested summary/pace/SpO₂/section/sample page
  parsed; `persist_area` writes it after the summary, samples and durable extras finish. Missing
  or `false` keeps the workout unmarked, and migration 7 clears the markers the earlier build set
  from a summary alone, so they are read once more.
- A second run after a first full run leaves the stored history identical
  (`a_second_sync_requests_narrower_windows_and_keeps_the_same_history`).
- Mixed-history regressions prove the source split and the conservative fallbacks:
  `recent_rows_without_coverage_keep_the_full_window`,
  `basic_and_dictionary_sleep_coverage_are_independent`,
  `a_partial_or_failed_read_does_not_cover_the_failed_source`,
  `a_truncated_or_malformed_report_is_stored_without_claiming_coverage`,
  `a_wider_since_days_keeps_the_full_window_until_it_is_covered`, and
  `a_proven_empty_files_source_still_narrows`.

### Full resync

The Sync now menu's **Full resync** action sends `SyncRequest.fullResync = true`. It ignores the
per-area starts, coverage and the workout-detail/trajectory markers, so every requested area reads
the full window and every detail is fetched again. It is the explicit recovery path when a
capability/model change makes stored coverage less trustworthy. The per-area persistence checkpoints
still run: recovery is about what is read, not about losing crash safety.

## Measured before/after

All numbers are from the offline simulator benchmark, in-process times, one run each. `files` is
the Files area total; `transfers` is the `2C` file count (GPS + PDR + sleep/stress). The CLI rows
are `fetch all` over 12 areas; the desktop rows are the standard 6-area selection.

| Run | areas | connections | wall_ms | open_ms | read_ms | files | files_bytes |
|---|---|---|---|---|---|---|---|
| Before: CLI defaults (`fetch all`, 30 d, PDR on) | 12 | 12 | 2407.3 | 1490.9 | 878.0 | 59 | 512,926 |
| After: CLI defaults, same benchmark | 12 | 12 | 2176.2 | 1379.2 | 766.0 | 59 | 512,926 |
| After: desktop first sync (flags off, full 30 d) | 6 | 6 | 1390.4 | 696.8 | 693.0 | 31 | 396,308 |
| After: desktop second sync (3 h/36 h, details skipped, stress uncovered) | 6 | 6 | 686.9 | 671.1 | 15.4 | 2 | 19,826 |

The CLI row is unchanged by design: the same commands, the same 59 transfers and the same
512,926 bytes. (Its wall/read time varies with the machine; the counts and bytes are the invariant.)
The desktop's first sync already halves the Files payload by dropping PDR; the second sync reads
only the two sleep/stress documents, no workout detail and no trajectory.

The desktop second row is the synthetic second run in `sync_timing_desktop_benchmark`: it applies
the same 3 h/36 h windows and the detail/trajectory skips the planner derives once a store has
coverage. The session crate has no store, so the benchmark cannot call `incremental_plan`; the real
first run records the coverage rows that make the second run narrow. It keeps the Files window full
because the simulator's stress file is an unsupported version, which earns no coverage; only
activity and basic sleep narrow, and the stored-complete trajectory set removes the GPS transfers.
With no coverage at all (a migrated store or a wider lookback) the second run reads the full window
and its numbers match the first.

Per-area detail, before (CLI defaults):

| Area | open_ms | read_ms | total_ms |
|---|---|---|---|
| capabilities | 113.5 | 0.1 | 113.6 |
| device | 113.0 | 0.3 | 113.4 |
| activity | 113.2 | 467.1 | 580.3 |
| sleep | 115.3 | 26.6 | 141.9 |
| workouts | 122.2 | 39.9 | 162.1 |
| alarms | 146.1 | 0.1 | 146.2 |
| watchfaces | 155.6 | 0.9 | 156.6 |
| apps | 122.3 | 0.2 | 122.5 |
| music | 126.8 | 0.2 | 127.0 |
| contacts (skipped) | 115.3 | 0.0 | 115.3 |
| p2p | 119.5 | 0.6 | 120.1 |
| files | 128.0 | 341.9 | 469.9 |

Files breakdown (before): `settings` 0.1 ms/0 B, `sleep` 10.7 ms/17,930 B, `stress` 1.1 ms/1,896 B,
`workoutFiles` 276.3 ms/493,100 B (57 transfers).

Per-area detail, desktop first/second (same dataset):

| Area | first read_ms | second read_ms |
|---|---|---|
| device | 0.4 | 0.3 |
| activity | 459.0 | 2.2 |
| sleep | 13.2 | 0.2 |
| workouts | 35.0 | 1.1 |
| music | 0.2 | 0.2 |
| files | 185.2 | 11.4 |

The open bucket dominates the second run: it still opens one authenticated connection per area
(6 connections, 671 ms) because that is the live protocol, not something the window changes. The
Files `workoutFiles` sub-read is 156.7 ms on the first run and 0.0 ms on the second. The Files
window itself stays full on this simulator because its stress file is an unsupported version (not
coverage); the stored-complete trajectory set is what removes the 29 GPS transfers.

## Off-mode overhead and read behaviour

When `HUABRIDGE_SYNC_TIMING` is unset, the production path still creates one empty `SyncTiming`
per run but never formats a line, calls tracing or stores an area record. Per open attempt it takes
two monotonic timestamps (around `open` and `read`) and, when the live pause is non-zero, one around
the pause; the Files area uses a disabled `FilesTiming` whose empty vectors do not allocate and
whose recording methods are no-ops. The per-block `Instant` captures are skipped, so the only
per-block addition is the saturating byte/file arithmetic. No command, await, deadline, pause,
retry, read order or cancellation point differs; `sync_timing_does_not_change_the_read_order_or_the_report`
compares the report, raw files, progress events, opened areas and the commands every simulator
connection served with the recorder off and on.

When enabled, the additional work is the formatted area/file/transfer/checkpoint strings and the
ledger vectors. The file and transfer `elapsed_ms` include their `wait_ms`; the area `read_ms`
includes those sub-reads, so the sub-read lines are a breakdown and must not be added to the area
totals.

## Implementation notes

- Timing is disabled by default and keeps no per-area record when disabled; the enabled path is
  `SyncTiming` in `crates/huabridge-session/src/fetch.rs` and `FilesTiming` in
  `crates/huabridge-session/src/areas/files.rs`.
- `fetch_areas_with_timing` is the test seam; `fetch_areas_with_checkpoint` adds the desktop's
  per-area persistence hook and is otherwise the same loop. Production `fetch_areas` is unchanged
  for callers.
- The desktop's plan is `incremental_plan` in `apps/desktop/src-tauri/src/sync.rs`; the store
  provides `latest_activity_timestamp`, `latest_sleep_basic_timestamp`,
  `latest_truesleep_timestamp`, `latest_stress_timestamp`, `workout_numbers_with_*`,
  `oldest_incomplete_trajectory_start`, and `coverage`/`record_coverage` in
  `crates/huabridge-store/src/records.rs`. Coverage is recorded only after the area is persisted and
  only for an `Ok`, untruncated area document; a Files sub-read must have consumed its payload
  (parsed dictionary/entries/trajectory array) — an `error`, capability skip, legacy fallback or
  unsupported stress version does not advance it.
- `ReaderOptions::include_workout_completeness` is desktop-only (default off). It adds the
  `detailComplete` field to each workout, which the CLI never emits; the store uses it, together
  with a finished durable write, to decide the detail marker.
- The benchmark and unit tests assert only counts, labels and byte arithmetic, never a wire byte
  or a health value.
