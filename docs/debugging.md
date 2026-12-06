# Debugging the Bluetooth path

Work from the cheapest, least intrusive tool upward. Every example uses a placeholder address.
Build the wrapper once with `scripts/build-cli-app.sh`; the Rust CLI is
`target/HuaBridge.app/Contents/MacOS/huabridge-cli`.

## 1. `diagnose`: macOS state, and the paste-able report

```sh
target/HuaBridge.app/Contents/MacOS/huabridge-cli diagnose --device AA:BB:CC:DD:EE:FF
```

Reports only what macOS already holds for this process:

- `bluetoothAuthorization`: the privacy (TCC) grant. Anything other than `allowedAlways` explains silent IOBluetooth failures.
- `foundInPairedDevices`, `isPaired`, `isConnected`: IOBluetooth's view. `isConnected` can be `false` while System Settings shows "Connected" (seen with an HFP link).
- `cachedServiceCount`, `cachedHuaweiRecord`, `cachedHuaweiRFCOMMChannel`, `lastServicesUpdate`: whether the SDP cache already holds the Huawei service. If it does, SDP is not on the critical path.

`system_profiler SPBluetoothDataType` gives the system's connected/not-connected grouping for comparison. Redact addresses before sharing.

### `diagnose --report`: the paste-able verification summary

```sh
target/HuaBridge.app/Contents/MacOS/huabridge-cli diagnose --device AA:BB:CC:DD:EE:FF --report
```

Adds the registry row (id, support tier, family, `verified`, quirk source and inheritance,
transport, auth hint, quirk count, expected SDP service),
the live SDP answer (record found, RFCOMM channel present as a boolean), and — when a verified
credential exists — one read-only `fetch device` session with the chosen auth path, LinkParams
bytes, encryption expectation/observation, capability summary, non-identifying product versions and
per-step results. It never binds and never prints an address, account id, serial, key, nonce,
device name or health value, so its output (human or `--json`) is the sanctioned thing to paste
into an issue. The promotion procedure is `docs/devices/verification.md`; the raw trace from §3 is
still read locally and never pasted.

For the three still-open data gaps (stress format 3584, recent TruSleep, the `1a/05` reply), the one
read-only evidence run is `diagnose --evidence <dir>`; the command, bundle fields and raw-file rules
are in [`evidence.md`](evidence.md).

## 2. `probe`: one unencrypted LinkParams round trip

Proves RFCOMM opens and the watch speaks the protocol. Add `--capture <new file>` to save the raw reply locally (git-ignored `*.bin`).

## 3. `HUABRIDGE_TRACE=1`: redacted wire trace

```sh
HUABRIDGE_TRACE=1 target/HuaBridge.app/Contents/MacOS/huabridge-cli pair --device AA:BB:CC:DD:EE:FF --confirm-same-account-pair --json
```

One line per message on stderr: direction, `service/command`, payload length, and TLV `tag:length` pairs. For safe single bytes it also prints the value: HiChain framing, the negotiation auth type, and the HiChain request ID, which is a timestamp. For JSON-bearing tags it prints key names, `message`/`operationCode` numbers, and `+NUL` when the string was NUL-terminated. It never prints values. An encrypted IV that happens to start with `{` is shown as "json(INVALID…)"; that is cosmetic.

How to read a failure:

| Last trace lines | Meaning |
|---|---|
| nothing after `opening RFCOMM` | RFCOMM/SDP problem, see §4 |
| `send` with no matching `recv`, then timeout | watch silent, or our matcher discarded the reply (compare request IDs on `01/28`) |
| `recv x/y` then "unexpected Huawei message x/y" | unsolicited push. Check the async handler; add to `ignorableUnsolicited` only if it is a harmless notification |
| Foundation "data couldn't be read…" | JSON parse failure; look for `json(INVALID…)` on the last `recv` |
| `peerProofRejected` | crypto/PSK mismatch: wrong base key, salt order, or encoding |

### A connection ends about 26 s after it opens (`7f=100004`)

The watch treats a host that never submitted the account as an unverified peer and ends the session
on a timer (`docs/data/fit4-observed.md` quirk 8). Every connection must send `1a/05` after
capability discovery, as the reference client does. With `HUABRIDGE_TRACE=1` look for
`account step=1a/05 ok=true` right after the `01/02`, `01/03` and `01/37` lines:

- no `1a/05` line at all: `--no-submit-account` was passed, or the watch does not advertise both
  `1a/05` and `1a/06` (the step then logs `ok=false` with the codec's gate message). Release builds
  submit by default.
- `ok=false` with a timeout: the watch ignored the step; the connection continues but may still be
  cut.
- an upload shows the cut as a burst of plaintext `28/06` frames carrying only `7f` and then
  silence; a `fetch` request is refused with `7f=100004` (or times out) and the fetcher reconnects
  and resumes at the first unread item. Both are the same missing submission, not a size or rate
  limit.

## 4. System logs and HCI traces

- `bluetoothd` logs:

  ```sh
  /usr/bin/log show --last 5m --style compact --predicate 'process == "bluetoothd"'
  ```

  Use `/usr/bin/log`, because zsh's `log` builtin shadows it. The interesting fields are rendered `<private>`, and lines saying "sending sdp data" also appear for cached lookups, so these logs alone cannot prove a remote SDP exchange.

- PacketLogger (Additional Tools for Xcode → Hardware). The GUI's live capture recorded nothing without admin rights. The bundled helper needs `sudo` and must be run by the user:

  ```sh
  sudo "/Volumes/Additional Tools/Hardware/PacketLogger.app/Contents/Resources/packetlogger" convert -o /tmp/trace.pklg
  ```

  The trace includes every nearby device and its identifiers; keep it local.

## Linux (unverified)

There is no `.app` wrapper on Linux; build the CLI with `cargo build -p huabridge-cli` (or the
release equivalent) and run it from the target directory. Live access needs a running `bluetoothd`
and the D-Bus development headers at build time; [`linux.md`](linux.md) records the dependency and
the verification still owed.

- `doctor` prints `Platform: Linux`; `diagnose` has no `cachedHuaweiRFCOMMChannel`, because BlueZ
  does not expose the SDP channel over D-Bus. A missing value there is expected.
- `journalctl -u bluetooth -f` (or `journalctl -u bluetoothd -f`) is the Linux equivalent of the
  macOS `log stream` in §4. `busctl tree org.bluez` shows adapters and devices without opening
  anything; `bluetoothctl info AA:BB:CC:DD:EE:FF` shows the cached UUIDs.
- Each open registers one RFCOMM client profile with BlueZ. If `busctl introspect org.bluez
  /org/bluez` still lists a profile after an area closed, the transport did not drop its handle —
  that is a bug, not a watch problem.
- BlueZ error classes map to the same `TransportError` names as the helper; the table is in
  [`linux.md`](linux.md#error-mapping). The raw D-Bus message is deliberately not printed because
  it can contain the device address.

## Unreachable watch / Huawei Health holding the link

The run fails every area with `transport timed out` and each area waits about 12 s (the desktop's
`LIVE_TIMEOUT`) for a link that never opens:

| run | what happened |
|---|---|
| first, 70 s | before the watch was paired with the phone again: every area read |
| second, 88 s | `device`, `activity` and `workouts` read; `sleep`, `music` and `files` failed with `transport timed out` |
| third, 75 s | every area failed with the same message, zero records, about 12 s each |
| fourth, cancelled at 15 s | `device` had failed, the rest were never started |

`transport timed out` is `huabridge_transport::TransportError::Timeout`, mapped from the helper's
`ErrorCode::Timeout` (`crates/huabridge-transport/src/swift_helper/process.rs`, `map_helper_error`):
the helper could not open (or get an answer on) the RFCOMM channel before its deadline. It is
**not** a pairing rejection. A rejected stored credential reads `The watch no longer accepts this
computer's stored pairing …` (`StoredCredentialRejected`), and the second run above proves the
saved credential was still accepted.

**Hypothesis (unproven).** The watch has one usable Bluetooth Classic link. With Huawei Health on
the phone reconnected, the phone competes for that link; the desktop opens one connection per area
with a 0.5 s pause (`LIVE_AREA_PAUSE`), the phone takes the link in between, and some or all opens
time out. It is the most likely explanation for the last three runs above (the phone was paired
again between the all-green first run and the second one), but no trace has captured the phone's
traffic. It is recorded as a hypothesis in `docs/data/fit4-observed.md` (quirk 16), not as a
finding.

What the app does about it:

- The failure is typed, not matched by text: `ConnectError::is_unreachable` is true for a transport
  timeout/closed/busy/SDP failure or a pre-session stage timeout, and false for a rejected
  credential, a protocol error or a read that timed out after the session was up.
- The desktop sync turns on `FetchOptions::stop_when_unreachable`. One dead open does **not** stop
  the run: in the second run above sleep failed and workouts, the next area, still arrived. Only
  `UNREACHABLE_AREAS_BEFORE_STOP` (2) consecutive dead opens stop it, and any area that answers
  resets the count. Then the areas after the stop are recorded as skipped with
  `Not read: the watch did not accept a connection.` and the run note is the Bluetooth/Huawei
  Health sentence. A 75 s all-fail run becomes two ~12 s attempts. Already-read areas are still
  persisted. The CLI keeps the old behaviour (the flag is off), so its output is unchanged.
- A timeout during an area's **own reads** does not stop the run: the session was up and the watch
  answered, so the area's resume path is the right response.
- A cancelled run marks never-started areas `skipped` (`Not read: the sync was cancelled.`) and the
  in-progress one `skipped` with its own message; nothing is stored for that run.

The dialog and the Device log then read `Watch unreachable` when nothing was read, or
`Partial · 3 of 6 read` when the run stopped after some areas answered. A partial run shows the
Huawei-Health sentence only when at least one area's link never opened, never for an ordinary
partial failure. Screens keep the data an earlier successful run stored
(`AreaSyncStatus::last_ok_at`), even when the newest attempt failed.

What to try:

1. Turn off Bluetooth on the phone (or force-quit Huawei Health) and sync again. This is the one
   change the hypothesis predicts; if it works, the phone is competing for the link.
2. `huabridge-cli diagnose --device AA:BB:CC:DD:EE:FF` shows what macOS holds (`isConnected`,
   `cachedServiceCount`); a link Huawei Health holds often shows as connected.
3. `huabridge-cli probe --device AA:BB:CC:DD:EE:FF` proves RFCOMM opens and the watch answers at all.
4. If the area still times out with the phone's Bluetooth off, the link itself is the problem; the
   trace (`HUABRIDGE_TRACE=1`) shows whether `opening RFCOMM` was followed by anything.

## Credential state

Credentials are in a file, not Keychain:

```sh
huabridge-cli credentials status --device AA:BB:CC:DD:EE:FF
```

It prints the path and slot names only. `HUABRIDGE_CREDENTIALS_FILE`
overrides the location. Older Keychain records are never read; the file is the only source.

`The watch no longer accepts this computer's stored pairing …` is `StoredCredentialRejected`: the
stored op-1 authToken is stale, usually because the watch was reset or re-paired with the phone, or
because Huawei Health on the phone reconnected and the watch dropped this Mac's token (from
2026-11-23 the watch then answers the first op-2 step with `errorCode` `-1`; the trace shows
`The watch refused the authentication step 1 (code -1)`). A read leaves the file untouched. `pair`
writes the whole file to `credentials.stale-YYYYMMDD-HHMMSS.json` (mode 0600), removes only that
watch's auth slots and runs one first bind. If that bind also fails, run `pair` again: the next run
starts at a first bind because the old record is already retired and the backup is still beside the
file. The desktop app shows a "Pair again" notice instead of this sentence.
