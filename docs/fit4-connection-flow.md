# Watch Fit 4 connection flow

Observed on a HUAWEI WATCH FIT 4 from macOS in November 2026, with the exchange sequence of the reference client's Bluetooth-Classic Huawei path as the cross-check.

## Transport

- Bluetooth Classic, RFCOMM. Huawei SDP service UUID `82FF3820-8411-400C-B85A-55BDB32CF060`.
- The watch's RFCOMM channel was **16**.
- macOS caches the watch's SDP records from pairing/connection (`IOBluetoothDevice.getServiceRecord(for:)`). The CLI uses the cached record first. A fresh `performSDPQuery` from this process never delivered its completion callback (see [`history/investigation-2026-11.md`](history/investigation-2026-11.md)); it remains only as a fallback.
- One connection is one `huabridge-bt-helper` child process. It opens the channel, serves the connection and is terminated (and its exit awaited) when the connection closes; before a new open for the same device, the client closes any live helper it still holds for it. See "Helper lifetime" below.

## Helper lifetime

`fetch` opens one connection per area, so each area gets its own helper process. The rule is that no
helper outlives its area, even when the area fails or times out:

- the transport owns the child process; `close()` sends `close`, waits for the helper's `closed`
  event, then kills the child and waits for its exit. Dropping a transport without `close` still
  kills the child;
- an `open` that the host gives up on is not left pending: the client terminates the helper, so the
  Swift side cannot complete `openRFCOMMChannelAsync` later and install a channel nobody waits for.
  The helper closes a channel whose open callback arrives after `HuaweiBluetoothSession.close()`
  (`rfcommChannelOpenComplete`), and the engine closes a backend channel whose `open` threw;
- before opening, if this process still holds a live helper for the same device, it is closed first.

On 2026-11-23 (`bluetoothd` log) a helper from an earlier area of the same `fetch` run — kept alive
until the CLI exited — sent `CBMsgIdPeerOpenRFCOMM` after the alarms area closed channel `0x10`,
connected, and held the channel. Every later area's open then failed with
`RFCOMM Channel connected: result: 0x38f`, about 13 s each. One helper per area, terminated on close,
is the fix.

## Message sequence

All on service `0x01` unless noted. "enc" means the transaction-encryption envelope (tags `7c` flag, `7d` 16-byte IV, `7e` ciphertext; AES-GCM because support type is 4).

| # | Command | Purpose | Notes |
|---|---|---|---|
| 1 | `01/01` LinkParams | Request tags 1–4 | Reply tags: `01 02 03 04 05 07 09 0d 0f 10`. Protocol 2, slice 1022, MTU 666, **auth version 1, device support type 4**, bond state 0. **No `08` (auth algorithm) and no `0c` (encryption method)**: both default to `0x00`. |
| 2 | `01/16` DeviceStatus | | One-byte status. |
| 3 | `01/33` SecurityNegotiation | auth mode 4 (because support type 4), tags `01 02 05 03 04 06 07` | Reply tag `02` = `01` before we were known, `02` once bound. Both select HiChain (HiChain3) through the `01/33` XOR rule. |
| 4 | `01/2c` PinCode | first bind only | 80-byte ciphertext + 16-byte IV, AES-CBC with the auth-version-1 digest secret. |
| 5 | `01/28` HiChain op 1 (auth) | messages 1–4 → replies 32769–32771 + result frame | first bind only; PSK base = SHA-256(uppercase-hex(PIN)). Step 3 yields the **authToken**. |
| 6 | `01/28` HiChain op 2 (bind / reconnect) | messages 17, 18, 19 → replies 32785, 32786 + result frame | PSK base = authToken. Result output (`hichain_return_key`) is this session's transaction key. |
| 7 | `01/02`, `01/03`, `01/37` enc | supported services / commands / expanded capabilities | Required before the account command. |
| 8 | `1a/05` enc | send account ID (tag `01`; `03` only if capability `0xAC`) | Reply not yet observed. See below. |

The watch's own initialization continues with product info, **SetTime**, battery and dynamic services. This host sends the account submission (`1a/05`) on every connection and stops there, so nothing else on the watch is changed. The remaining queue is documented in the data pages but never sent: it contains writes (`01/05` set time, `01/30` agreements) and reads this build does not need.

## Authentication-time pushes

The watch can interleave unsolicited `37/01` (DataSync config) and `37/02` (DataSync event) pushes
with steps 1–6, before the transaction key exists. It did so on the 2026-11-23 run once the host was
known to the watch: four 107-byte `37/02` and two `37/01` (139 and 366 B) arrived between HiChain
steps (quirk 14 in `docs/data/fit4-observed.md`). The pushes are sealed for a key this host does not
hold yet, so they cannot be answered or verified.

The host drops **every** asynchronous message until the secret key is set
(`AsynchronousResponse.handleResponse`: "Ignore messages if the key isn't set yet"). The Rust channel
does the same:

- during link parameters, device status, negotiation and authentication, any message that does not
  match the awaited reply is skipped and counted in `Channel::ignored_pushes`, under the same
  64-message limit as any other unmatched message. A message whose frame does not decode is dropped
  the same way and counted separately (`Channel::ignored_undecodable`); neither fails the stage;
- after the key exists, a push that is an envelope the session cipher cannot open (or whose body
  does not parse) is logged and skipped, never fatal, just as any asynchronous packet is dropped
  it cannot parse. An undecryptable *reply* to the host's own request stays fatal.

The simulator models the shape with `SimConfig::with_auth_pushes` (`docs/sim.md`).

## Account submission on every connection (required since 2026-11-23)

**This is what fixed the ~26 s cut** (`docs/data/fit4-observed.md` quirk 8): every authenticated
connection submits `1a/05` after capability discovery. The host sends the account submission
on **every** connection, second in the dynamic queue,
gated on the watch advertising `1a/05` and `1a/06`; this host used to send it only in `pair`, and an
unverified peer was cut by the watch about 26 s after the connection opened.

| # | Command | Content | Gate |
|---|---|---|---|
| 1 | `1a/05` | the same payload `pair` sends: tag `01` = the account id, tag `03` = `01` only when expanded bit `0xAC` is set (`codec::account::request_payload`) | `1a/05` **and** `1a/06` advertised (`HuaweiState.supportsAccountJudgment`, `supportsAccountSwitch`) |

- Position: after capability discovery and before the intent's first command.
- **The live result (2026-11-23, user-approved):** with the submission on, the 880,266-byte MP3
  uploaded **completely in one connection, in 48.2 s at 17.8 KB/s**; every earlier connection
  without it was cut at about 26 s with `7f=100004`. The trace line was
  `account step=1a/05 ok=true`.
- `1a/05` is on the `Fetch` and `UploadMusic` policy rows as well as `Pair`, and every front end
  (CLI fetch, CLI upload, desktop sync, desktop upload) goes through the same `connect_with`.
  `--no-submit-account` (or `ConnectOptions::with_submit_account(false)`) turns it off for
  diagnostics only.
- `pair` submits the account itself and never twice.
- The account id comes from the configured source (the same one `pair` and the desktop app use);
  a missing id fails before connecting, as `pair` does. The id is **never** logged.
- The reply is awaited with a 2 s step timeout as the cap. A timeout or any other failure is
  logged and the connection continues; the channel is never closed by this step. The reply itself
  was never captured, so a well-formed one is only reported as received
  (`AuthenticatedSession::account_report`).
- To see the step with the trace on:

  ```sh
  HUABRIDGE_TRACE=1 \
    target/HuaBridge.app/Contents/MacOS/huabridge-fit music upload <file> --confirm-upload
  ```

  The line is `account step=1a/05 ok=true code=None` (or `code=Some(…)` with the watch's `7f`
  status, or `ok=false` with the step error). The step needs the trace filter to include
  `huabridge_session::connect`, which `init_trace` in the CLI and the desktop app already set.
- Because the submission keeps the connection alive, `fetch` no longer passes a per-connection
  budget: it reads an area in one connection and reconnects/resumes only for a genuine link drop or
  a diagnostic budget (`FetchOptions::with_session_budget`). The files area's six-second start
  margin applies only when a budget is set.

## Active listening (research, 2026-11-23: no gap)

A dedicated BR read thread blocks on the input stream and dispatches every message immediately,
so a watch-initiated request is answered even while idle. This host's path is equivalent:

- macOS delivers every RFCOMM chunk to `rfcommChannelData`
  which copies the borrowed buffer and
  hands it straight to the helper. During `open` the same callback buffers at most 256 chunks /
  2 MiB; those bytes are released after the successful `open` result, and a failed open discards
  them. The socket is always drained.
- `huabridge-bt-helper` has no pump or fixed read window. Its owner thread blocks in a wakeable run
  loop; the receive callback emits each chunk as a `data` NDJSON event immediately
  immediately. The 50 ms read loop and 20 ms idle poll are
  gone.
- `huabridge-transport`'s `read_events` task decodes those events continuously and forwards them to an
  unbounded channel; `SwiftHelperTransport::read` only awaits that queue
  (`crates/huabridge-transport/src/swift_helper/process.rs:305-355`, `:605`).
- `huabridge_session::channel` decodes the queue only inside a request wait or `read_message`, and
  both trace a `37/01` DataSync push through `trace_datasync_config`
  (`crates/huabridge-session/src/channel.rs`). During an upload the loop reads again for every chunk
  request and during a fetch for every command, so a watch request is dispatched within
  milliseconds; between two commands it waits in the queue and is dispatched on the next read.

No data can pile up unread on the RFCOMM credits, and no watch-initiated message that a host
answers is dropped mid-session. A message arriving after the host's last read is never answered,
but the session is over by then. The one real difference found is a message this host skips and
the reference behaviour answers: the weather request `0f/04`, which gets a weather-device reply or
a "weather disabled" error. It was seen only right after
`1a/05` in the `pair` run, is a data exchange rather than a session signal, and needs a weather
payload this host does not have; it is recorded here instead of behind an active-read switch.
Because there is no gap, the environment-switched active-read experiment was not built.

## Fit 4 quirks versus a naive port
- **Missing LinkParams tags `08`/`0c`** → default `0x00` (`HuaweiLinkParameters.parseTyped`).
- **HiChain JSON is NUL-terminated.** Android's `org.json` ignores trailing bytes; `JSONSerialization` rejects them. Trailing `0x00` bytes are stripped before parsing.
- **Op-2 result frame echoes request ID `0000000000000000`.** The reference client never checks request IDs. JSON steps still require an exact echo; the non-JSON result frame (framing tag `04` ≠ 0) is matched by its tag-`02` operation code instead. Op-1's result frame echoed correctly.
- **Unsolicited pushes arrive in the same read batch as replies.**
  - `01/3d` WearStatus right after the bind result.
  - `37/04` DataSync DictData and `0f/04` Weather right after `1a/05`.
  - `HuaweiCommandSession.ignorableUnsolicited` lists the pushes that are always skipped. The account-submission request additionally passes `ignoreUnsolicited: true`. Every other unexpected message still stops the session.

## Credentials

The Huawei user ID comes from one of three places, resolved by `huabridge_session::account`:

| Front end | Precedence |
|---|---|
| Desktop app | `~/.config/huabridge/account.json`, then `HUABRIDGE_USER_ID` in the environment, then the nearest `.env` |
| CLI | `HUABRIDGE_USER_ID` in the environment, then the nearest `.env`, then `account.json` |

The app setting is a `0600` JSON file (`{ "userId": "<digits>" }`) inside the `0700` credential
directory; `HUABRIDGE_ACCOUNT_FILE` overrides its path for tests. App settings writes it
atomically; `account status` names the app setting explicitly when that fallback is used and only
ever prints a masked id. The desktop order
means a Finder launch, whose working directory has no `.env`, still works, and a value set in the
app wins over the environment. The CLI order is unchanged (environment, then `.env`); the file is
only its last fallback, so an existing `.env` keeps its output exactly as before.

Credential records store only a SHA-256 fingerprint of the id, so changing it makes saved records
read as `accountMismatch`: the device list and Connect show attention and a saved pairing needs to
be made again. The change is refused while a sync, upload or delete owns the watch.

Watch credentials live in `~/.config/huabridge/credentials.json` (mode 0600, directory 0700; override with `HUABRIDGE_CREDENTIALS_FILE`). The file maps `slot[:deviceAddress]` to base64 record data. It is the only credential source: no Keychain record is read, and there is no one-time import:

| Slot | Content |
|---|---|
| `client-identity:<ADDR>` | synthetic `FF:FF:FF:xx:xx:xx` address, serial, 32-hex "android ID" used as HiChain self auth ID |
| `pending-auth-credential:<ADDR>` | op-1 authToken saved the moment it is issued, before op 2 |
| `persistent-auth-credential:<ADDR>` | the same authToken, promoted only after op-2 peer proofs verify |

The pre-rename directory `~/.config/huawei-fit` is copied to `~/.config/huabridge` on first
access (credentials, account setting, startup state and provider files); the old directory is left
in place and an existing new one is never overwritten. The same applies to the desktop data tree
(`~/Library/Application Support/huawei-fit` to `~/Library/Application Support/huabridge`, or the
Linux `~/.local/share` pair), which brings over the SQLite history, raw files, cache and music library.
A symlinked legacy root is followed; a link inside the tree is copied when it resolves inside that
root, and a broken link, a link that points outside it or a loop is skipped with one path-free
warning. Old `HUAWEI_*` / `HUAWEI_FIT_*` environment names still work as a fallback with one deprecation
line; the `HUABRIDGE_*` name wins when both are set.

The persistent secret is the **op-1 authToken**, never the op-2 session key. `pair` picks its intent from this state:

- **verified credential** → `reconnect`: op 2 with the stored token; no PIN.
- **pending only** → `resumeBind`: op 2 with the pending token, then promote. This covers a bind that was interrupted after op 1.
- **nothing stored** → `firstBind`: PIN, op 1, then op 2.
- **verified but rejected** → the watch no longer holds this Mac's token (it was reset, re-paired, or Huawei Health on the phone took it back). Two signatures have been observed:
  1. `PeerProofRejected`: a later op-2 step answers with a peer proof that does not verify. Seen on 2026-11-22 (`credentials.stale-20261122-*.json`).
  2. `PeerRefused { step: 1 }`: the **first** op-2 step is answered with `errorCode` `-1` and no step fields instead of `isoSalt`/`peerAuthId`/`token`. Seen from 08:35 on 2026-11-23, after the phone's Bluetooth was switched back on and Huawei Health reconnected to the watch (an upload had authenticated at 07:10). The 160-byte reply carried `authForm, currentVersion, errorCode, groupErrorMsg, message, minVersion, payload, version`; `groupErrorMsg` was present but did not come out as a non-empty string, so the error carries only the code. Every connection (`upload`, `pair`, `fetch capabilities`) failed the same way, and the host's first `01/28` was unchanged (539 B, same keys as the good run, which was answered with 477 B and `isoSalt`/`peerAuthId`/`token`).

  A read stops with `StoredCredentialRejected` and leaves the file alone. `pair` copies the whole file to `credentials.stale-YYYYMMDD-HHMMSS.json` beside it (mode 0600, never overwriting), deletes only that watch's `persistent-auth-credential` and `pending-auth-credential` (the `client-identity` and other watches stay), closes the failed link and runs one `firstBind` on a fresh one. A second failure is returned as-is: the backup stays, the store has no verified credential, and the next `pair` starts at `firstBind` directly.

  The desktop app persists that rejection per watch in `<data dir>/desktop-cache/<ADDR>/pairing.json` (only a timestamp), because the credential file still holds the verified slot. The device list and the shell therefore say "pairing rejected" after a relaunch instead of "paired". A successful pair, or any successful authenticated read or upload for that address, removes the marker; the credential slot then decides between paired, pending and unpaired.

  The stale rule is deliberately narrow: **only** a classic HiChain `PeerProofRejected`, or a `PeerRefused` at protocol step 1, **and only while a verified credential is stored for this watch**. A verified credential always selects `Reconnect` (op 2), so a step-1 refusal in that state is the first op-2 step; a first bind has no verified credential and is never retried, and a refusal at a later step keeps its own error.

**HiChain Lite** (`docs/sim.md`, `--scenario hichain-lite`) has no op-1/op-2 token pair. The client
draws the 16-byte credential, saves it pending before the challenge, and promotes it when the watch
accepts it in the `01/0e` bond; the session key is that same credential. A Lite bind interrupted
before the bond cannot be resumed, so the next `pair` restarts and replaces the pending record. The
`resumeBind` intent above is classic HiChain only.

## Open points

- The `1a/05` reply has not been captured; three sends were each cut off by pushes before the ignore logic landed. The reply is logged without being interpreted, so even a received reply is reported as `receivedButUnclassified`. `diagnose --evidence <dir>` (`docs/evidence.md`) keeps the reply's tags, lengths and value classes for the capture attempt; the stress v3584 and recent-TruSleep gaps use the same single connection.
- Huawei Health on the phone **does** reconnect after the Mac bound: on 2026-11-23 it took the watch back and every later connection was refused at the first op-2 step (`errorCode` `-1`, credential lifecycle above). Whether the two hosts can stay bound at once, and whether a different bind choice (`peerUserType`, `isDeviceLevel`) would prevent the eviction, is unresolved: the reference client makes the same `peerUserType 0` / `isDeviceLevel false` choice and has no multi-host handling.
