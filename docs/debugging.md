# Debugging the Bluetooth path

Work from the cheapest, least intrusive tool upward. Every example uses a placeholder address.
Build the wrapper once with `scripts/build-cli-app.sh`; the Rust CLI is
`target/HuaweiFit.app/Contents/MacOS/huawei-fit`.

## 1. `diagnose`: no radio traffic

```sh
target/HuaweiFit.app/Contents/MacOS/huawei-fit diagnose --device AA:BB:CC:DD:EE:FF
```

Reports only what macOS already holds for this process:

- `bluetoothAuthorization`: the privacy (TCC) grant. Anything other than `allowedAlways` explains silent IOBluetooth failures.
- `foundInPairedDevices`, `isPaired`, `isConnected`: IOBluetooth's view. `isConnected` can be `false` while System Settings shows "Connected" (seen with an HFP link).
- `cachedServiceCount`, `cachedHuaweiRecord`, `cachedHuaweiRFCOMMChannel`, `lastServicesUpdate`: whether the SDP cache already holds the Huawei service. If it does, SDP is not on the critical path.

`system_profiler SPBluetoothDataType` gives the system's connected/not-connected grouping for comparison. Redact addresses before sharing.

## 2. `probe`: one unencrypted LinkParams round trip

Proves RFCOMM opens and the watch speaks the protocol. Add `--capture <new file>` to save the raw reply locally (git-ignored `*.bin`).

## 3. `HUAWEI_FIT_TRACE=1`: redacted wire trace

```sh
HUAWEI_FIT_TRACE=1 target/HuaweiFit.app/Contents/MacOS/huawei-fit pair --device AA:BB:CC:DD:EE:FF --confirm-same-account-pair --json
```

One line per message on stderr: direction, `service/command`, payload length, and TLV `tag:length` pairs. For safe single bytes it also prints the value: HiChain framing, the negotiation auth type, and the HiChain request ID, which is a timestamp. For JSON-bearing tags it prints key names, `message`/`operationCode` numbers, and `+NUL` when the string was NUL-terminated. It never prints values. An encrypted IV that happens to start with `{` is shown as "json(INVALID…)"; that is cosmetic.

How to read a failure:

| Last trace lines | Meaning |
|---|---|
| nothing after `opening RFCOMM` | RFCOMM/SDP problem, see §4 |
| `send` with no matching `recv`, then timeout | watch silent, or our matcher discarded the reply (compare request IDs on `01/28`) |
| `recv x/y` then "unexpected Huawei message x/y" | unsolicited push. Check Gadgetbridge's `AsynchronousResponse`; add to `ignorableUnsolicited` only if it is a harmless notification |
| Foundation "data couldn't be read…" | JSON parse failure; look for `json(INVALID…)` on the last `recv` |
| `peerProofRejected` | crypto/PSK mismatch: wrong base key, salt order, or encoding |

### A connection ends about 26 s after it opens (`7f=100004`)

The watch treats a host that never submitted the account as an unverified peer and ends the session
on a timer (`docs/data/fit4-observed.md` quirk 8). Every connection must send `1a/05` after
capability discovery, as Gadgetbridge does. With `HUAWEI_FIT_TRACE=1` look for
`gb-init step=1a/05 ok=true` right after the `01/02`, `01/03` and `01/37` lines:

- no `1a/05` line at all: `HUAWEI_FIT_SUBMIT_ACCOUNT=0` is set, or the watch does not advertise both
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

## Credential state

Credentials are in a file, not Keychain:

```sh
huawei-fit credentials status --device AA:BB:CC:DD:EE:FF
```

It prints the path and slot names only. `HUAWEI_CREDENTIALS_FILE`
overrides the location. The Swift-only Keychain import (`credentials migrate`) was removed with
the Swift CLI; older Keychain records are no longer read.

`The watch no longer accepts this computer's stored pairing …` is `StoredCredentialRejected`: the
stored op-1 authToken is stale, usually because the watch was reset or re-paired with the phone, or
because Huawei Health on the phone reconnected and the watch dropped this Mac's token (from
2026-11-23 the watch then answers the first op-2 step with `errorCode` `-1`; the trace shows
`The watch refused the authentication step 1 (code -1)`). A read leaves the file untouched. `pair`
writes the whole file to `credentials.stale-YYYYMMDD-HHMMSS.json` (mode 0600), removes only that
watch's auth slots and runs one first bind. If that bind also fails, run `pair` again: the next run
starts at a first bind because the old record is already retired and the backup is still beside the
file. The desktop app shows a "Pair again" notice instead of this sentence.
