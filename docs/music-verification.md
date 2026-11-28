# Music verification: helper-boundary timing, the Spotify smoke and the Apple Music smoke

Two live checks kept out of the offline gate:

1. an **A/B timing comparison** of the same music upload through the polling helper and the
   event-driven helper, using `HUABRIDGE_UPLOAD_TIMING=1`;
2. a **public Spotify playlist smoke** following one lawful sample through matching, download, the
   local library and the ordinary watch upload.

Both are coordinator-owned. This document prepares builds, fixtures, commands, interpretation and
evidence rules; it does not authorize a watch connection, provider request, desktop launch or
cleanup. Read `AGENTS.md`, [`data/music-upload.md`](data/music-upload.md) ("Timing the remaining
bottleneck"), [`helper-protocol.md`](helper-protocol.md) and
[`desktop-spotify-source.md`](desktop-spotify-source.md) first.

## 1. Comparable builds

| Arm | Rust CLI | Bluetooth helper | Output |
|---|---|---|---|
| `event-driven` | current commit (contains `38f1f91`) | current `macos/` | phase summary + helper all-write summary |
| `polling` | current commit, unchanged | `3ba9029`, parent of `e334f79` | phase summary only |

`e334f79` is "Make the Bluetooth helper event-driven"; `3ba9029` is the last polling build. The
current CLI tolerates an older helper: protocol version 1 is unchanged and the helper `timing`
object is additive. Holding the CLI, timing code, fixture and command constant is the point: only
the helper changes.

The current helper also has the later write-deadline hardening (`9c12414`) and timing
instrumentation (`e1c6f7c`, `38f1f91`), so this table measures the cumulative helper improvement.
For boundary-only attribution, build a third helper with `git archive e334f79 macos` by the same
recipe and swap it in; it has no timing object, so compare only its phase summary. Never mix the
two event-driven variants in one comparison. Both old helpers predate the hardening, so compare
successful `complete` runs only. A full build at `3ba9029` is an optional additional arm with no
timing summary; use end-to-end wall clock only.

### Preflight and build

```sh
# If rustup is not on PATH (e.g. Homebrew's rustup):
# export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
git rev-parse --short HEAD
git merge-base --is-ancestor 38f1f91 HEAD && echo "timing build: yes"
scripts/check.sh
```

`scripts/check.sh` is the only offline gate; it never connects to a watch.

```sh
BENCH="$PWD/target/music-verification"
mkdir -p "$BENCH"

./scripts/build-cli-app.sh
CLI_SHA=$(shasum -a 256 target/release/huabridge-fit | awk '{print $1}')
CURRENT_HELPER=$(macos/scripts/build-helper.sh | tail -n 1)

OLD_SRC="$BENCH/old-helper-src"
rm -rf "$OLD_SRC" "$BENCH/HuaBridge-event-driven.app" "$BENCH/HuaBridge-polling.app"
mkdir -p "$OLD_SRC"
git archive 3ba9029 macos | tar -x -C "$OLD_SRC"
OLD_HELPER=$(cd "$OLD_SRC/macos" && ./scripts/build-helper.sh | tail -n 1)
printf 'cli %s\ncurrent_helper %s\nold_helper %s\n' "$CLI_SHA" \
    "$(shasum -a 256 "$CURRENT_HELPER" | awk '{print $1}')" \
    "$(shasum -a 256 "$OLD_HELPER" | awk '{print $1}')"

cp -R target/HuaBridge.app "$BENCH/HuaBridge-event-driven.app"
cp -R target/HuaBridge.app "$BENCH/HuaBridge-polling.app"
cp "$OLD_HELPER" "$BENCH/HuaBridge-polling.app/Contents/MacOS/huabridge-bt-helper"
codesign --force --sign - "$BENCH/HuaBridge-polling.app/Contents/MacOS/huabridge-bt-helper"
codesign --force --sign - "$BENCH/HuaBridge-polling.app"

for app in "$BENCH/HuaBridge-event-driven.app" "$BENCH/HuaBridge-polling.app"; do
    codesign --verify --deep --strict "$app"
done
```

Signing changes signature bytes, so **the equal unsigned CLI payload is the valid comparison**, not
a whole-bundle or signed-binary hash. Record `CLI_SHA` once and each helper's build-product hash;
a signed bundle may be different even with identical code. A replaced helper is a new nested
binary: sign it, then the bundle, then verify. An ad-hoc re-signature can still make macOS ask for
Bluetooth permission again; resolve that before a measured upload, because a prompt during one
invalidates the attempt.

### What `diagnose` does and does not prove

```sh
"$BENCH/HuaBridge-event-driven.app/Contents/MacOS/huabridge-fit" diagnose \
    --device AA:BB:CC:DD:EE:FF
"$BENCH/HuaBridge-polling.app/Contents/MacOS/huabridge-fit" diagnose \
    --device AA:BB:CC:DD:EE:FF
```

Replace the fake address locally; never record the real one.

`diagnose` is radio-free: it reads only what macOS already holds (Bluetooth authorization and
controller state, the paired list, `isPaired`/`isConnected`, cached SDP records and the cached
Huawei RFCOMM channel). It opens no RFCOMM channel, sends no protocol bytes, and performs no
HiChain authentication. It also reports the local `credentialFile` path and a file-level
`credentialState`; a `verified` state means the credential file decoded, **not** that the watch
accepted it.

Use `diagnose` only to catch helper-spawn problems and confirm the cached device view. Its
`bluetoothAuthorization` field is a cached report, not a permission grant; it may not surface the
macOS prompt that the first RFCOMM open triggers. A successful diagnose does **not** prove the
radio link, pairing, HiChain credential or upload path is ready. `music upload` first reads the
`25/04` capabilities on its own read-only authenticated session; that read is the first real
link/auth test, and the upload session is the first write. Do not paste the credential path or the
address into a report, and do not add a `probe`/`services` run as proof that timing will work.

### Stop rules for a failed attempt

A timing attempt that fails before a valid `upload timing` line contributes **no** phase metric.
Stop, do not retry, and record only:

- the last safe progress stage, from `linkParameters`, `deviceStatus`, `negotiation`,
  `authenticating`, `capabilities`, `accountSubmitted`, `announced`, `identified`, `transferring`;
- a category: `helper`, `device`, `open`, `auth`, `capabilities`, `setup`, `data`, `completion`;
- whether the JSON result exists, plus `bytesSent`/`connections` if it does;
- whether any valid timing line exists.

Do not copy the raw stderr, the error sentence, the address, the credential path or the log into the
report. A failed pairing is a trust-changing command with its own approval and one-attempt rule; a
pair timeout ends the session, it is not a timing retry. A failed run is not a slow run.

## 2. Synthetic fixture

```sh
scripts/music-verify.sh fixture
```

This writes `target/music-verification/fixtures/fit4-time-a.mp3` and `fit4-time-b.mp3`, copied from
one generated 55 s mono MP3 at 128 kbps (about 860 KiB). Why:

- equal payloads: byte-identical files keep rounds, frames, bytes and hashes equal;
- distinct equal-length names: the watch refuses an existing name (`140008`) and may rename to its
  own UUID, so both arms run without a watch delete and with equal name lengths;
- synthetic silence: lawful, no user audio.

Use `--title "Timing sample" --artist "Synthetic"` on both arms so the metadata exchange is equal.
For a repeat, `scripts/music-verify.sh fixture target/music-verification/fixtures -r2`. Never reuse
a name already on the watch. MP3 is bit 0 of the `25/04` bitmap; free space and track slots still
apply.

## 3. Run the arms

Record UTC date, commit, `CLI_SHA`, both helper hashes, "same Mac/watch", whether phone Bluetooth
was on, watch battery if shown, and run order. Never record the address, account, PIN, token or real
file names.

Run the event-driven arm first, then polling; if a second repetition is approved, reverse the order.
Use the terminal, not the desktop app, and one bundle at a time.

```sh
BENCH="$PWD/target/music-verification"
RUNS="$BENCH/runs"
mkdir -p "$RUNS"

HUABRIDGE_UPLOAD_TIMING=1 \
  "$BENCH/HuaBridge-event-driven.app/Contents/MacOS/huabridge-fit" music upload \
  "$BENCH/fixtures/fit4-time-a.mp3" \
  --title "Timing sample" --artist "Synthetic" \
  --device AA:BB:CC:DD:EE:FF --confirm-upload --json \
  > "$RUNS/event-driven.json" 2> "$RUNS/event-driven.log"

HUABRIDGE_UPLOAD_TIMING=1 \
  "$BENCH/HuaBridge-polling.app/Contents/MacOS/huabridge-fit" music upload \
  "$BENCH/fixtures/fit4-time-b.mp3" \
  --title "Timing sample" --artist "Synthetic" \
  --device AA:BB:CC:DD:EE:FF --confirm-upload --json \
  > "$RUNS/polling.json" 2> "$RUNS/polling.log"
```

Same boundaries require: `HUABRIDGE_UPLOAD_TIMING=1` **alone** (no `HUABRIDGE_TRACE=1`, which
changes the stdio/IPC cost); no stall or experiment switches; default account submission; the same
fixture, title/artist, CLI and `--device`; one attempt per arm per pair. The bundle path differs by
design; only the helper inside changes. Read the error and stop on failure. No automatic retry and
no second upload "to see".

## 4. Read the timing output

```sh
scripts/music-verify.sh summary "$RUNS"/*.log
```

`summary` does not copy log suffixes. It recognizes the `upload timing` / `write timing` marker and
keeps only this allowlist, rebuilt in a fixed order:

```text
upload: conn outcome data_ms rounds frames bytes rate_kib_s chunk_send_total_ms
        chunk_send_max_ms gap_total_ms gap_max_ms gaps final_wait_ms local_residual_ms
        unit_size req_bytes_min req_bytes_max
write:  helper_samples helper_command_total_ms helper_command_max_ms
        helper_fragment_total_ms helper_fragments rust_writes rust_ok rust_failed
        rust_ok_await_total_ms rust_ok_await_max_ms
```

Values are strict: non-negative integer or decimal for duration/size/rate fields; integer for
counts; `outcome` is one of `complete|cut|budget|stopped`; `final_wait_ms` is `none` or numeric;
`unit_size`/`req_bytes_*` are `-` or an integer. Any missing required key or invalid known value
rejects the whole line. Unknown fields are omitted and only counted on stderr; their names and
values are never printed. The guarantee is tested by:

```sh
scripts/music-verify.sh selftest
```

A non-zero `summary` exit means no valid timing line survived parsing. Record the safe
stage/category from the stop rules; do not attach the raw log or retry the attempt.

Expect one upload line per arm and one write line for event-driven only; the polling helper has no
timing object. Two upload lines in one log mean two connections or two runs; inspect before
comparing. The summary boundaries:

| Field | Meaning |
|---|---|
| `data_ms` | First `28/05` to the watch's `28/07`; setup, `28/07` ack and `25/09` wait are outside. On failure it runs to the failure. |
| `rounds` / `frames` / `bytes` | `28/05` requests, `28/06` messages and file bytes (no chunk header/envelope). |
| `rate_kib_s` | `bytes` over `data_ms`; binary KiB/s, data-phase only. |
| `chunk_send_total_ms` / `max` | Rust `channel.send` awaits for `28/06` only: seal, framing, helper result and stdio; not radio time. |
| `gap_total_ms` / `max` / `gaps` | Last `28/06` of a round to the next `28/05`, including receive/decode/dispatch; not watch processing time. |
| `final_wait_ms` | Last `28/06` to `28/07`; `none` means no completion. |
| `local_residual_ms` | `data_ms` minus the three measured buckets. |
| `unit_size` / `req_bytes_*` | The consult's unit and observed request range. Read them; never assume 935/7480. |

The event-driven helper's all-write line covers auth, setup, all `28/06` frames and metadata, not
only `28/06`. Compare `rust_ok_await_total_ms` with `helper_command_total_ms` only when
`helper_samples == rust_ok`; otherwise a write was skipped or timed out and the totals are partial.
`helper_fragment_total_ms` is nested inside command time and proves IOBluetooth accepted fragments,
not reception. Never subtract `chunk_send_total_ms` from a helper total.

### Checks and interpretation

- `bytes` equals the fixture size; `connections` is 1; `outcome=complete`; `final_wait_ms` numeric.
- `unit_size` and `req_bytes_*` match between arms; otherwise the watch consulted differently.
- Accounting closes: `chunk_send_total + gap_total + final_wait + local_residual ≈ data_ms`.
- Recompute `rate ≈ bytes / 1024 / (data_ms / 1000)`.
- Compare `data_ms`/`rate` first, then the `chunk_send_total` share (where polling delay should
  appear), then `gap_total` (next-request wait, still host-measured), then residual.
- Helper line: use it only for all-write helper/IPC share with the sample-count check. It is
  absent on polling; that is expected.
- Do not infer radio throughput, a watch timer, or comparability with the historical 17.8 KiB/s
  end-to-end and 71.0 KB/s running averages. Simulator timing validates accounting only.
- If the arms differ by under about 10%, or only one repetition was approved, report inconclusive.
  A stronger result needs a second pair with reversed order.

### Sanitized metric sheet

One row per run, raw logs kept local:

```text
utc_date commit arm helper_sha256_12 order conditions
fixture_bytes fixture_sha256_12 data_ms rate_kib_s chunk_send_total_ms gap_total_ms
final_wait_ms local_residual_ms rounds frames unit_size req_bytes_min req_bytes_max
connections outcome metadata_sent json_elapsed_ms
helper_samples helper_command_total_ms helper_fragment_total_ms rust_ok rust_ok_await_total_ms
```

Use `-` for helper fields on polling. `json_elapsed_ms` is end-to-end and includes setup and the
metadata wait; never compare it with `data_ms`. `metadata_sent=false` includes the 10 s wait, so its
wall clock is not comparable with a metadata-sending run. Never include the address, account, PIN,
token, session key, credential path, raw log, real file name, provider link, video id, track title,
serial or health value. Fixture names and helper hashes are safe.

## 5. Public Spotify playlist smoke

This is a UI/backend smoke, not a timing benchmark: spotDL reads public metadata, the existing
YouTube runner downloads the match, the library stores it, and the ordinary upload sends it.

### Preconditions

- Coordinator and user present; provider-network and watch-upload classes authorized.
- Live desktop build: `HUABRIDGE_DESKTOP_DEMO` unset, no `?mock=...`.
- Spotify notice accepted by the user. The stored flag is only `{"consent":true}`; no account,
  token or link.
- `spotDL` 4.x, `yt-dlp` and `ffmpeg` installed by the user and shown by the panel; the app never
  installs them.
- One public playlist/album/track link. No private/liked/collection links, no `spotify.link`, no
  account.
- One lawful sample: a short track the user owns or that is licensed for reuse (public domain or a
  suitable CC licence), preferably a one-track playlist around a minute. A Spotify listing grants
  no download rights; do not use commercial copyrighted music, private lists, or anything the user
  cannot keep.
- Music capabilities read; MP3 advertised; one short track fits; no sync/upload/delete running.
- The user knows matches can be wrong and downloading audio may break YouTube's terms.

Type the link into the UI only; keep it out of the terminal, logs, screenshots, commits and issues.

### Checklist

| Stage | Action | Pass evidence | Record |
|---|---|---|---|
| 0 Build | Start live; confirm the real watch, not `SIM Fit 4`. | Live device, no demo label | commit, app version |
| 1 Notice | Music → Spotify; read/accept; reopen. | Notice before any request, stays accepted | accepted yes/no |
| 2 Tools | Read tools; install manually if missing; Check again. | All three ready; missing tool starts no process | versions |
| 3 Resolve | Paste canonical public link; Load. | Public list returns; invalid/private/short refused | kind, row count |
| 4 Match | Compare Spotify vs YouTube title/duration; choose the lawful sample. | Match exists; mismatches unchecked; no-match disabled; intended recording, not cover/live | matched/mismatch counts, duration delta |
| 5 Download | Select one; confirm; watch progress/cancel. | Row completes; per-row failure not retried; no account/Spotify audio | downloaded, byte size |
| 6 Library | Transfers → On this Mac. | Spotify title/artist, `Spotify → YouTube` badge, playlist title, real MP3 size (~16,000 B/s at 128 kbps) | row present, size, duration |
| 7 Send | Send to watch; read the confirmation; confirm. | One connection; progress; upload result; `metadataSent` or explicit "did not ask" | metadataSent, connections |
| 8 Watch | Open Music on the watch; Sync now; On watch. | Track listed, count increased, authoritative sync lists it | on-watch, metadata sent |
| 9 Dedup (optional) | Resolve the same link again. | Existing row marked in library; no second download | inLibrary |
| 10 Privacy | Inspect diagnostics/trace. | Counts/durations/sizes/stages/booleans only | trace shape only |

Notes:

- A duration difference over 10 s or 10 % is a warning, not proof. Do not download a mismatched row
  to see what happens; choose another lawful sample.
- The download is a lossy MP3 re-encode at 128 kbps from YouTube, not Spotify. This smoke uses one
  row; do not turn it into a batch test.
- The library manifest stores title, artist, playlist title, size and times locally. Do not paste
  them into a report.
- The watch upload is the ordinary `28/02`–`28/08` path; it never hears "Spotify". On watch is stale
  until Sync now. If `metadataSent=false`, the track is stored under the watch's own name and the
  app says so; that is not a failed upload.
- Spotify trace lines look like `music spotify resolve: 3 songs, 2 matched, 820 ms` and
  `music spotify download: 2 ok, 1 failed, 5120000 bytes, 93000 ms`. A link, title, URL, video id or
  path is a privacy defect: stop and report it without copying the line.

### Failure triage

| Symptom | Action |
|---|---|
| Notice required | Accept, retry once |
| Tool missing | Install manually, Check again; no in-app install |
| Invalid link | Use one canonical public playlist/album/track link |
| spotDL credentials rejected | Update spotDL outside the app; no account to add |
| No match / duration warning | Do not download; choose another lawful sample |
| Download fails | Record stage and stop; no retry loop, no URL in the report |
| Upload refused | Read the sentence; stop; no retry, no watch reset |
| `metadataSent=false` | Upload succeeded; do not claim title/artist |

### Cleanup handoff

The person running the check owns cleanup. Decide with the device owner whether to delete the
watch track; live
`music delete` is **NOT YET VERIFIED** and is another approved write. Delete the local row if the
sample should not stay. Keep the consent flag unless asked. Do not unpair, reset, switch accounts
or change Bluetooth permissions. If phone Bluetooth was disabled for timing, re-enable it and ask
the user to confirm Huawei Health reconnects.

## 6. Public Apple Music playlist smoke

This is the same review → download → library → upload path as the Spotify smoke, with one more
third party: a public `music.apple.com` page. Apple Music subscription audio is DRM-protected and is
never downloaded; the audio is always the matched YouTube result.

### Preconditions

- The same coordinator, user, authorization, live build and watch preconditions as section 5.
- Apple Music notice accepted by the user; the stored flag is only `{"consent":true}`.
- The user's `yt-dlp` and `ffmpeg` shown by the panel; the app installs nothing.
- One public playlist or album link. No `/library/…`, account, saved-songs, artist, song or curator
  page, and no Apple Music subscription or token.
- One lawful sample (public domain or a suitable CC licence). An Apple Music listing grants no
  download rights; do not use commercial copyrighted music or a private list.
- Music capabilities read; MP3 advertised; one short track fits; no sync/upload/delete running.
- The user knows the match can be wrong, low-confidence rows are unchecked by default, and
  downloading audio may break YouTube's terms.

Type the link into the UI only; keep it out of the terminal, logs, screenshots, commits and issues.

### Checklist

| Stage | Action | Pass evidence | Record |
|---|---|---|---|
| 0 Build | Start live; confirm the real watch, not `SIM Fit 4`. | Live device, no demo label | commit, app version |
| 1 Notice | Music → Apple Music; read/accept; reopen. | Notice before any request, stays accepted | accepted yes/no |
| 2 Tools | Read tools; install manually if missing; Check again. | yt-dlp and ffmpeg ready; missing tool starts no process | versions |
| 3 Read | Paste canonical public link; Load. | Public list returns; library/invalid/other pages refused; page and match counts progress | kind, row count, reported total |
| 4 Review | Compare Apple Music vs YouTube title, channel and duration. | Intended recording; high/low badges; low-confidence rows unchecked; no-match disabled | matched/low/unmatched counts |
| 5 Download | Select one; download; watch progress/cancel. | Row completes; per-row failure not retried; no Apple account or Apple audio | downloaded, byte size |
| 6 Library | Transfers → On this Mac. | Apple Music title/artist and list title, real MP3 size (~16,000 B/s at 128 kbps) | row present, size, duration |
| 7 Send | Send to watch; read the confirmation; confirm. | One connection; progress; upload result; `metadataSent` or explicit "did not ask" | metadataSent, connections |
| 8 Watch | Open Music on the watch; Sync now; On watch. | Track listed, count increased, authoritative sync lists it | on-watch, metadata sent |
| 9 Dedup (optional) | Resolve the same link again. | Existing row marked in library; no second download | inLibrary |
| 10 Privacy | Inspect diagnostics/trace. | Counts/durations/sizes/stages/booleans only | trace shape only |

Notes:

- A page that reports more tracks than it exposes shows *Apple Music lists only the first N tracks
  on its public page.* Record the reported and parsed counts; do not assume truncation from a long
  list alone. The two development checks (100 and 200 tracks) were not truncated.
- A low-confidence match is a warning, not proof. Do not download it to see what happens; choose
  another lawful sample.
- The download is a lossy MP3 re-encode at 128 kbps from YouTube, not Apple Music. This smoke uses
  one row; do not turn it into a batch test.
- The library manifest stores title, artist, playlist title, size and times locally. Do not paste
  them into a report.
- Apple Music trace lines look like `music apple music page: status=200 bytes=113653`,
  `music apple music resolve: 3 tracks, 2 matched, 1 low, 0 truncated, 820 ms` and
  `music apple music download: 2 ok, 0 failed, 5120000 bytes, 93000 ms`. A link, title, artist, URL
  or path is a privacy defect: stop and report it without copying the line.

### Failure triage

| Symptom | Action |
|---|---|
| Notice required | Accept, retry once |
| Tool missing | Install manually, Check again; no in-app install |
| Invalid or library link | Use one canonical public `music.apple.com` playlist/album link |
| Page asks for a sign-in / 401/403 | Stop; there is no Apple account to add |
| No tracks on the page | Record the HTTP status and stop; do not scrape the web-player API |
| No match / low confidence / duration warning | Do not download; choose another lawful sample |
| Download fails | Record stage and stop; no retry loop, no URL in the report |
| Upload refused | Read the sentence; stop; no retry, no watch reset |
| `metadataSent=false` | Upload succeeded; do not claim title/artist |

### Cleanup handoff

The same as section 5. Keep the Apple Music consent flag unless asked. Do not add an Apple account,
token or cookie, and do not open Apple's web-player API.

## Offline validation performed

No watch, desktop app or provider was used:

- `scripts/music-verify.sh selftest` passes: fake address, token and account fields are omitted;
  malformed known values are rejected; unknown fields are counted only.
- The fixture pair is 880,640 bytes with one SHA-256, MP3 128 kbps, 55.04 s.
- Simulator uploads of both names produced one complete timing line each, no per-frame trace and no
  helper line; this validates plumbing only, not Bluetooth throughput.
- `cargo test -p huabridge-fit --test cli_sim music_upload_prints_a_bounded_timing_summary` passes.
- Helper at `3ba9029` builds; both bundles pass `codesign --verify --deep --strict` and answer
  `hello` with protocol version 1.

No successful live timing pair is recorded in this document; live outcomes belong in the
coordinator's report, not in the runbook.
