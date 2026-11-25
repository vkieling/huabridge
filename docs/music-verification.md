# Music verification: helper-boundary timing and the Spotify smoke

Practical, reproducible procedure for two checks that are deliberately kept out of the offline
gate:

1. an **A/B timing comparison** of the same music upload through the polling helper and the
   event-driven helper, using the opt-in `HUAWEI_FIT_UPLOAD_TIMING=1` summary;
2. a **public Spotify playlist smoke** that follows one lawful sample through matching, download,
   the local library and the ordinary watch upload.

Both checks are live and coordinator-owned. This document prepares the builds, fixtures, commands,
interpretation and evidence rules; it does not authorize a watch connection, a provider request,
a desktop launch or any cleanup. Read the live rules in `AGENTS.md`, the upload boundaries in
[`data/music-upload.md`](data/music-upload.md), the helper contract in
[`helper-protocol.md`](helper-protocol.md) and the Spotify design in
[`desktop-spotify-source.md`](desktop-spotify-source.md) before the first run.

## Part 1 — comparable builds across the event-driven boundary

### What is compared

| Arm | Rust CLI | Bluetooth helper | Purpose |
|---|---|---|---|
| `event-driven` | current commit (contains `38f1f91`) | current `macos/` | phase summary **and** helper all-write summary |
| `polling` | current commit, unchanged | `3ba9029`, the parent of `e334f79` | phase summary only; proves the polling boundary |

`e334f79` is "Make the Bluetooth helper event-driven"; `3ba9029` is the last build with the 50 ms
read window and 20 ms idle poll. The current Rust CLI tolerates an older helper: the helper
protocol stays version 1 and the optional `timing` object is additive. Holding the CLI, timing
instrumentation, fixture and command constant is the point: **only the helper changes**.

The current helper also contains the later write-deadline hardening (`9c12414`) and the helper
timing instrumentation (`e1c6f7c`, `38f1f91`), so the table above measures the cumulative helper
improvement, not the single `e334f79` commit. For a boundary-only attribution, build a third helper
with the same recipe using `git archive e334f79 macos` and swap it in exactly like the polling
helper; it has no timing object, so compare only its phase summary. Do not put the two event-driven
variants in the same comparison. Both old helpers predate the hardening, so a stalled link may fail
differently; compare successful, `complete` runs only.

A full build of the repository at `3ba9029` can be used as an optional additional arm, but it has no
upload timing summary, so only end-to-end wall clock and the printed KB/s are available. Do not put
that arm in the same phase table as the two arms above.

### Preflight

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
git rev-parse --short HEAD
git merge-base --is-ancestor 38f1f91 HEAD && echo "timing build: yes"
scripts/check.sh
```

`scripts/check.sh` is the only offline gate and must pass before building the arms. It never
connects to a watch.

### Build both bundles

Run from the repository root. The archive step does not create another worktree and cannot modify
the main checkout.

```sh
BENCH="$PWD/target/music-verification"
mkdir -p "$BENCH"

# Event-driven arm: the normal bundle.
./scripts/build-cli-app.sh
rm -rf "$BENCH/HuaweiFit-event-driven.app"
cp -R target/HuaweiFit.app "$BENCH/HuaweiFit-event-driven.app"

# Polling arm: build the helper at the boundary's old side, then swap it into a copy.
OLD_SRC="$BENCH/old-helper-src"
rm -rf "$OLD_SRC"
mkdir -p "$OLD_SRC"
git archive 3ba9029 macos | tar -x -C "$OLD_SRC"
OLD_HELPER=$(cd "$OLD_SRC/macos" && ./scripts/build-helper.sh | tail -n 1)

rm -rf "$BENCH/HuaweiFit-polling.app"
cp -R target/HuaweiFit.app "$BENCH/HuaweiFit-polling.app"
cp "$OLD_HELPER" "$BENCH/HuaweiFit-polling.app/Contents/MacOS/huawei-bt-helper"
codesign --force --sign - "$BENCH/HuaweiFit-polling.app/Contents/MacOS/huawei-bt-helper"
codesign --force --sign - "$BENCH/HuaweiFit-polling.app"

for app in "$BENCH/HuaweiFit-event-driven.app" "$BENCH/HuaweiFit-polling.app"; do
    codesign --verify --deep --strict "$app"
    shasum -a 256 "$app/Contents/MacOS/huawei-bt-helper"
done
```

Both bundles keep the same `CFBundleIdentifier` and Bluetooth usage description. An ad-hoc
re-signature can still make macOS ask again, so grant any prompt in the preflight below. A replaced
helper is a new nested binary: re-sign it first, then the bundle, and verify both. Record the two
helper SHA-256 values as the build identity in the metric sheet.

Run the bundles one at a time. Never start the desktop app while a timed upload is running; it can
own the same watch-operation slot and the same RFCOMM link.

### Preflight each arm against the watch

With the user present and the upload class authorized, run the read-only diagnostic for each bundle
before measuring:

```sh
"$BENCH/HuaweiFit-event-driven.app/Contents/MacOS/huawei-fit" diagnose \
    --device AA:BB:CC:DD:EE:FF
"$BENCH/HuaweiFit-polling.app/Contents/MacOS/huawei-fit" diagnose \
    --device AA:BB:CC:DD:EE:FF
```

Replace the example address locally; never paste the real address into a report. This surfaces the
macOS Bluetooth prompt and confirms each helper sees the watch. A permission prompt during a timed
upload invalidates that run; keep it in the preflight.

## Part 2 — the synthetic timing fixture

```sh
scripts/music-verify.sh fixture
```

The script writes `target/music-verification/fixtures/fit4-time-a.mp3` and
`fit4-time-b.mp3`, both copied from one generated 55 s mono MP3 at 128 kbps (about 860 KiB, the
historical live file's size class). It prints the byte count, SHA-256, duration, format and
`equal_payloads=yes`.

Why this shape:

- **Equal payloads.** The two files are byte-identical, so rounds, frames, bytes and hashes are
  equal; only the helper behaviour changes.
- **Distinct names.** The watch refuses a file name it already has (`28/08` code `140008`) and may
  store the file under its own UUID. Distinct, equal-length names (`fit4-time-a.mp3` /
  `fit4-time-b.mp3`) let both arms run without a watch delete, and keep the `28/02` and `25/09`
  name lengths equal.
- **Synthetic and lawful.** Silence generated locally has no rights problem and contains no user
  audio.

Pass the same explicit metadata on both arms so the metadata exchange is identical:

```sh
--title "Timing sample" --artist "Synthetic"
```

For a repeat run, make a new pair with a suffix, for example:

```sh
scripts/music-verify.sh fixture target/music-verification/fixtures -r2
```

Never reuse a name that is already on the watch. MP3 is bit 0 of the `25/04` format bitmap, so it is
the most likely accepted format; the watch's free space and track count still apply.

An equivalent manual generation is in the script. Use the script so the pair is always a copy of
one file, not two independent encodes.

## Part 3 — run the timing arms

Record the conditions once: UTC date, current commit, helper hashes, same Mac, same watch, whether
the phone's Bluetooth was on, watch battery if shown, and whether this was the first upload since
the watch was last charged or synced. Do not record the watch address, account, PIN, token or file
names beyond the synthetic fixture names.

Use the terminal, not the desktop app. Run the event-driven arm first and the polling arm second;
if a second repetition is approved, reverse the order (`polling`, then `event-driven`) so the
warm-up is not always on the same arm.

```sh
BENCH="$PWD/target/music-verification"
RUNS="$BENCH/runs"
mkdir -p "$RUNS"

HUAWEI_FIT_UPLOAD_TIMING=1 \
  "$BENCH/HuaweiFit-event-driven.app/Contents/MacOS/huawei-fit" music upload \
  "$BENCH/fixtures/fit4-time-a.mp3" \
  --title "Timing sample" --artist "Synthetic" \
  --device AA:BB:CC:DD:EE:FF --confirm-upload --json \
  > "$RUNS/event-driven.json" 2> "$RUNS/event-driven.log"

HUAWEI_FIT_UPLOAD_TIMING=1 \
  "$BENCH/HuaweiFit-polling.app/Contents/MacOS/huawei-fit" music upload \
  "$BENCH/fixtures/fit4-time-b.mp3" \
  --title "Timing sample" --artist "Synthetic" \
  --device AA:BB:CC:DD:EE:FF --confirm-upload --json \
  > "$RUNS/polling.json" 2> "$RUNS/polling.log"
```

The same timing boundaries require all of the following:

- `HUAWEI_FIT_UPLOAD_TIMING=1` **alone**. Do not add `HUAWEI_FIT_TRACE=1`: the per-frame trace
  changes the stdio/IPC cost being measured. A trace run is a separate diagnostic, not a metric.
- No `HUAWEI_FIT_UPLOAD_STALL_MS`, no `HUAWEI_FIT_EXPERIMENT_*`, and the default account submission
  (`HUAWEI_FIT_SUBMIT_ACCOUNT` unset).
- The same fixture bytes and SHA-256, the same `--title`/`--artist`, the same CLI binary and the
  same `--device`. The bundle path differs by design; only the helper inside it changes.
- One upload attempt per arm per pair. If an arm fails, read the error and stop; no automatic retry,
  no second upload to "see if it works".

During the run, expect progress lines on stderr (`… chunk` and KB/s). The `upload timing` summary
is a debug line on the dedicated target, not part of the progress output.

## Part 4 — read the timing output

Extract only the privacy-safe summary lines, without timestamps or log prefixes:

```sh
scripts/music-verify.sh summary "$RUNS"/*.log
```

Expect one `upload timing` line per arm, plus one `write timing` line for the event-driven arm. The
polling helper has no helper timing object, so its all-write line is absent; that is expected, not a
failure. If an arm prints two upload summaries, the upload had more than one connection or the log
contains two runs; stop and inspect before comparing.

The summary is one line:

```text
upload timing conn=1 outcome=complete data_ms=… rounds=… frames=… bytes=… rate_kib_s=…
chunk_send_total_ms=… chunk_send_max_ms=… gap_total_ms=… gap_max_ms=… gaps=…
final_wait_ms=… local_residual_ms=… unit_size=… req_bytes_min=… req_bytes_max=…
```

| Field | Boundary |
|---|---|
| `data_ms` | First `28/05` received to the watch's `28/07` received. Setup, the `28/07` ack and the `25/09` wait are outside; on a failure it runs to the failure. |
| `rounds` / `frames` / `bytes` | `28/05` requests, `28/06` messages, and the file bytes those frames carried (no chunk header, no envelope). |
| `rate_kib_s` | `bytes` over `data_ms`, binary KiB/s. This is a data-phase rate, not the end-to-end connection average. |
| `chunk_send_total_ms` / `max` | Rust `channel.send` awaits for `28/06` only: seal, framing, helper write result and stdio. Not radio time. |
| `gap_total_ms` / `max` / `gaps` | Last `28/06` of one round to the next `28/05`, plus the count. Includes receive, decode and dispatch; not watch processing time. |
| `final_wait_ms` | Last `28/06` to the `28/07`; `none` means completion never arrived. |
| `local_residual_ms` | `data_ms − chunk_send_total − gap_total − final_wait`: parse, slicing and non-send dispatch. |
| `unit_size` / `req_bytes_min` / `req_bytes_max` | The consult's unit size and the observed request range. Never assume 935/7480; read the run. |

The event-driven helper also logs one all-write line:

```text
write timing helper_samples=… helper_command_total_ms=… helper_command_max_ms=…
helper_fragment_total_ms=… helper_fragments=… rust_writes=… rust_ok=… rust_failed=…
rust_ok_await_total_ms=… rust_ok_await_max_ms=…
```

Both sides cover **all successful writes** (auth, setup, every `28/06`, metadata), not only
`28/06`. Compare `rust_ok_await_total_ms` with `helper_command_total_ms` only when
`helper_samples == rust_ok`. If the counts differ in either direction, a write was skipped or timed
out and the totals are partial. `helper_fragment_total_ms` is nested inside the command time and
proves IOBluetooth accepted the fragments, not that the watch received them. Never subtract
`chunk_send_total_ms` from a helper total: the scopes are different.

### Checks before comparing

- `bytes` equals the fixture byte count; otherwise the upload was partial or duplicated.
- `connections` in the JSON result is `1`; the live default never resumes on this watch.
- `outcome=complete` and `final_wait_ms` is numeric. A `cut`, `budget` or `stopped` outcome is a
  failed run, not a slow one.
- `unit_size` and `req_bytes_*` match between arms. If the watch consulted differently, the arms
  are not comparable.
- The accounting closes: `chunk_send_total + gap_total + final_wait + local_residual ≈ data_ms`.
  Treat `final_wait_ms=none` as zero only when explaining a failed run.
- Recompute `rate ≈ bytes / 1024 / (data_ms / 1000)`.

### How to interpret

Compute each bucket's share of `data_ms` and compare the arms in this order:

1. **`data_ms` and `rate_kib_s`** answer whether the helper change moved the whole data phase.
2. **`chunk_send_total_ms`** is where polling latency should show first: every write await includes
   the wait for the helper to notice, pump and answer. A lower share in the event-driven arm points
   at the write path.
3. **`gap_total_ms`** includes the wait for the next `28/05`. Polling can delay the host's read of a
   request that is already waiting, so a lower gap in the event-driven arm is consistent with the
   same change, but it still includes receive/decode/dispatch and is not proof of watch timing.
4. **`final_wait_ms`** is the same tail once. It is often small; do not read it as a separate
   protocol phase.
5. **`local_residual_ms`** should be small and similar. A large residual means host parse,
   slicing or scheduling noise, so repeat before drawing a conclusion.
6. **Helper line, event-driven arm only**: use it to ask whether the Rust write awaits are close to
   the helper's command time (helper/IPC share) and whether fragment completion is close to command
   time. Both are all-write comparisons, subject to the sample-count check.

Do not infer:

- radio throughput from `helper_fragment_total_ms` or from `chunk_send_total_ms`;
- a watch timer from `gap_total_ms`/`final_wait_ms`;
- that `rate_kib_s` is comparable to the historical 17.8 KiB/s end-to-end baseline or the later
  71.0 KB/s running average. Those measured different boundaries on different helper builds.
- that a simulator run's timing is Bluetooth throughput. The simulator validates the accounting
  only.

If the arms differ by less than roughly 10%, or one repetition is all that was approved, call the
result inconclusive rather than claiming a winner. A second pair with reversed order is the minimum
for a stronger statement.

### Sanitized metric sheet

Keep the raw logs local. Put only these fields in the report, one row per run:

```text
utc_date  commit  arm  helper_sha256_12  order  conditions
bytes  sha256_12  data_ms  rate_kib_s  chunk_send_total_ms  gap_total_ms
final_wait_ms  local_residual_ms  rounds  frames  unit_size  req_bytes_min  req_bytes_max
connections  outcome  metadata_sent  json_elapsed_ms
helper_samples  helper_command_total_ms  helper_fragment_total_ms  rust_ok  rust_ok_await_total_ms
```

Use `-` for helper fields on the polling arm. `json_elapsed_ms` is the end-to-end wall clock from
the JSON result; it includes connection setup and the metadata wait and is **not** comparable with
`data_ms`. `metadata_sent=false` also means the run includes the 10 s post-completion wait, so do
not compare its wall clock with a run that sent metadata.

Never include in the metric sheet or an issue: the Bluetooth address, account ID, PIN, auth token,
session key, credential path, raw log, real file name, provider link, video id, track title, watch
serial or health value. The fixture name and helper hash are safe.

## Part 5 — public Spotify playlist smoke

This is a UI/backend smoke, not a timing benchmark. The app calls the user's own spotDL for public
metadata, downloads the matched audio from YouTube through the existing `yt-dlp`/`ffmpeg` runner,
stores it in the app-local library, and sends it to the watch as an ordinary music upload.

### Preconditions

- Coordinator and user present; the user has authorized the provider-network and watch-upload
  classes for this smoke.
- A live desktop build, not demo mode: `HUAWEI_DESKTOP_DEMO` unset. Do not use `?mock=...`.
- The Spotify notice is accepted by the user after reading it. The stored flag is only
  `{"consent":true}`; there is no Spotify account, token or link.
- `spotDL` 4.x, `yt-dlp` and `ffmpeg` are installed by the user and reported by the panel. The app
  never installs or updates them.
- One **public** playlist, album or track link. No private/liked/collection links, no
  `spotify.link` short link, no account.
- One **lawful sample**: a short track the user owns or that is licensed for reuse (public domain or
  an applicable Creative Commons licence), preferably a one-track playlist around one minute. The
  Spotify listing does not grant download rights; the notice puts that responsibility on the user.
  Do not use commercial copyrighted music, a private list, or anything the user cannot keep.
- Music capabilities were read successfully; MP3 is advertised; free space and track slots allow
  one short track; no sync, upload or delete is running.
- The user has been told that matches can be wrong and that downloading audio may break YouTube's
  terms of service.

Keep the link out of the terminal, logs, screenshots, commits and issues. Type it into the UI only.

### Checklist

| Stage | Action | Pass evidence | Safe to record |
|---|---|---|---|
| 0. Build | Start the live build; confirm the Watch screen shows the real watch, not `SIM Fit 4`. | Live device, no demo label | commit, app version |
| 1. Notice | Open Music → Spotify. Read and accept the one-time notice; reopen the tab. | Notice appears before any request, accepts once, stays accepted | accepted yes/no |
| 2. Tools | Read the tools line; if missing, follow the install hint and press Check again. | `spotDL`, `yt-dlp`, `ffmpeg` ready; missing tool starts no process | three versions |
| 3. Resolve | Paste the canonical public link; press Load. | Public link accepted; list returns; invalid/private/short links are refused with their own sentence | kind (playlist/album/track), row count |
| 4. Match | Compare each row's Spotify title/duration with the YouTube match; choose the lawful sample. | At least one matched row; mismatch rows unchecked; no-match rows disabled; the chosen match is the intended recording, not a cover/live edit | matched count, mismatch count, duration delta |
| 5. Download | Select only the lawful sample; confirm; watch the progress and Cancel states. | Row completes; failure is per row and not retried; no account or Spotify audio is used | downloaded yes/no, byte size |
| 6. Local library | Open Transfers → On this Mac. | Row shows Spotify title/artist, `Spotify → YouTube` badge, playlist title and real MP3 size (~16,000 bytes per second at 128 kbps); play/delete/send actions are present | row present, size, duration |
| 7. Send | Press Send to watch; read the confirmation (track, size, estimate); confirm. | One connection; queue progress; `Uploaded… The watch stored…`; `metadataSent` true or the explicit "did not ask" sentence | `metadataSent`, connection count |
| 8. Watch | On watch, open Music; then run Sync now and open On watch. | The watch lists the track (title/artist when metadata was sent); track count increased; the app's authoritative sync lists it | on-watch yes/no, metadata sent yes/no |
| 9. Dedup (optional) | Resolve the same public link again. | The downloaded row is marked as already in the library; no second download is offered for the same video id | inLibrary yes/no |
| 10. Privacy | Inspect diagnostics/trace for this smoke. | Only counts, durations, sizes, stages and booleans; no link, title, URL, video id, path or token | trace shape only |

Notes for the stages:

- **Matching.** A duration difference of more than 10 seconds or more than 10 % is a warning, not
  proof. Never download a mismatched row just to see what happens; choose another lawful sample.
- **Download.** The audio is a lossy MP3 re-encode at 128 kbps from YouTube, not Spotify. A failed
  row does not stop the batch, but this smoke uses one row; do not turn it into a batch test.
- **Local library.** The manifest stores title, artist, playlist title, size and times so the screen
  can show them. These stay on the Mac and go nowhere except to the watch as ordinary music
  metadata. Do not paste them into a report.
- **Watch.** The upload is the ordinary `28/02`–`28/08` path; the watch never hears "Spotify". The
  On watch list is stale until Sync now; do not judge by the cached list. If `metadataSent` is
  false, the track is still stored under the watch's own name and the app says the watch did not
  ask for title/artist; record that, do not call it a failed upload.
- **Trace shape.** With `HUAWEI_FIT_TRACE=1`, the Spotify lines look like
  `music spotify resolve: 3 songs, 2 matched, 820 ms` and
  `music spotify download: 2 ok, 1 failed, 5120000 bytes, 93000 ms`. If a link, title, URL, video
  id or path appears, stop and report a privacy defect; do not copy the raw line.

### Failure triage

| Symptom | Meaning | Action |
|---|---|---|
| Notice required | Consent flag was never stored | Accept the notice, then retry once |
| Tool missing | `spotDL`, `yt-dlp` or `ffmpeg` not found | Follow the hint, install manually, Check again; no in-app install |
| Invalid link | Short link, user-library link, private list, artist/show/search page | Use one canonical public playlist/album/track link |
| spotDL credentials rejected | Spotify refused spotDL's built-in client | Update spotDL outside the app; there is no account to add |
| No match / duration warning | Search result is absent or the wrong edit | Do not download; choose another lawful sample |
| Download fails | yt-dlp/ffmpeg/network failure for that row | Record the stage, stop; no retry loop, no URL in the report |
| Upload refused | stale pairing, format, free space or track limit | Read the app's sentence; stop; no retry, no watch reset |
| `metadataSent=false` | The watch did not ask for `25/09` within 10 s | Upload succeeded; record it and do not claim title/artist |

### Cleanup handoff

The coordinator owns cleanup. After the smoke:

- Decide with the user whether to delete the test track from the watch. The On watch tab can delete
  it, but live `music delete` behaviour is **NOT YET VERIFIED** on the Fit 4; it is another
  approved write, not an automatic cleanup.
- Delete the local library row if the lawful sample should not stay on the Mac.
- Keep the accepted provider notice unless the user asks to clear it.
- Do not unpair, reset, switch accounts, or change Bluetooth permissions as part of cleanup.
- If phone Bluetooth was disabled for the timing comparison, re-enable it and ask the user to
  confirm Huawei Health reconnects.

## Offline validation performed while preparing this procedure

These checks were run in the verification lane; none used a watch, the desktop app or a provider:

- `scripts/music-verify.sh fixture` generated a 880,640-byte MP3 pair with the same SHA-256 and
  different names; `ffprobe` reported MP3, 128 kbps, 55.04 s.
- Both files were uploaded to the in-process simulator with `HUAWEI_FIT_UPLOAD_TIMING=1`; each
  produced one `upload timing conn=1 outcome=complete` line with `bytes=880640`, no per-frame trace
  and no helper line. This validates the fixture shape and the summary plumbing only; the
  simulator's rate is not Bluetooth throughput.
- `cargo test -p huawei-fit --test cli_sim music_upload_prints_a_bounded_timing_summary` passes.
- The helper at `3ba9029` builds with `macos/scripts/build-helper.sh`; both assembled bundles pass
  `codesign --verify --deep --strict`, and both helpers answer `hello` with protocol version 1.
- No live upload, pairing, Spotify/spotDL request, desktop launch or cleanup was performed.
