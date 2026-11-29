# Watch Fit 4 connection flow

Observed on a HUAWEI WATCH FIT 4 from macOS in November 2026, cross-checked against Gadgetbridge's `HuaweiBRSupport` / `HuaweiSupportProvider` path (`HuaweiWatchFit4ProCoordinator` → `HuaweiBRCoordinator`, `ConnectionType.BT_CLASSIC`).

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
| 1 | `01/01` LinkParams | Request tags 1–4 | Reply tags: `01 02 03 04 05 07 09 0d 0f 10`. Protocol 2, slice 1022, MTU 666, **auth version 1, device support type 4**, bond state 0. **No `08` (auth algorithm) and no `0c` (encryption method)**: both default to `0x00`, as in Gadgetbridge. |
| 2 | `01/16` DeviceStatus | | One-byte status. |
| 3 | `01/33` SecurityNegotiation | auth mode 4 (because support type 4), tags `01 02 05 03 04 06 07` | Reply tag `02` = `01` before we were known, `02` once bound. Both select HiChain (HiChain3) via Gadgetbridge's `isHiChain3` XOR rule. |
| 4 | `01/2c` PinCode | first bind only | 80-byte ciphertext + 16-byte IV, AES-CBC with the auth-version-1 digest secret. |
| 5 | `01/28` HiChain op 1 (auth) | messages 1–4 → replies 32769–32771 + result frame | first bind only; PSK base = SHA-256(uppercase-hex(PIN)). Step 3 yields the **authToken**. |
| 6 | `01/28` HiChain op 2 (bind / reconnect) | messages 17, 18, 19 → replies 32785, 32786 + result frame | PSK base = authToken. Result output (`hichain_return_key`) is this session's transaction key. |
| 7 | `01/02`, `01/03`, `01/37` enc | supported services / commands / expanded capabilities | Required before the account command. |
| 8 | `1a/05` enc | send account ID (tag `01`; `03` only if capability `0xAC`) | Reply not yet observed. See below. |

Gadgetbridge's own initialization continues with product info, **SetTime**, battery and dynamic services. This host sends the account submission (`1a/05`) on every connection, as Gadgetbridge does, but stops before the rest so nothing else on the watch is changed — except when one of the four user-approved experiments below is passed as a per-invocation CLI flag: the post-auth configure step (`--experiment-configure`), the main-device declaration (`--experiment-main-device`), the DataSync config reply (`--experiment-datasync-reply`) or the rest of Gadgetbridge's init queue (`--experiment-init-queue`). Each is read once per connection; only the flag (with `1` or `ack` for the DataSync reply) turns one on. None is read from the environment, so a packaged app or a shell profile cannot enable one by accident. All four were tested on 2026-11-23 and none was the cause of the ~26 s cut: the missing account submission was (quirk 8).

## Authentication-time pushes

The watch can interleave unsolicited `37/01` (DataSync config) and `37/02` (DataSync event) pushes
with steps 1–6, before the transaction key exists. It did so on the 2026-11-23 run once the host was
known to the watch: four 107-byte `37/02` and two `37/01` (139 and 366 B) arrived between HiChain
steps (quirk 14 in `docs/data/fit4-observed.md`). The pushes are sealed for a key this host does not
hold yet, so they cannot be answered or verified.

Gadgetbridge drops **every** asynchronous message until the secret key is set
(`AsynchronousResponse.handleResponse`: "Ignore messages if the key isn't set yet"). The Rust channel
does the same:

- during link parameters, device status, negotiation and authentication, any message that does not
  match the awaited reply is skipped and counted in `Channel::ignored_pushes`, under the same
  64-message limit as any other unmatched message. A message whose frame does not decode is dropped
  the same way and counted separately (`Channel::ignored_undecodable`); neither fails the stage;
- after the key exists, a push that is an envelope the session cipher cannot open (or whose body
  does not parse) is logged and skipped, never fatal, as Gadgetbridge drops an asynchronous packet
  it cannot parse. An undecryptable *reply* to the host's own request stays fatal.

The simulator models the shape with `SimConfig::with_auth_pushes` (`docs/sim.md`).

## Post-auth configure experiment (`--experiment-configure`)

**Experiment only, approved by the user on 2026-11-23 for one live run. Tested that day: not the
cause of the ~26 s cut** (the missing account submission was, quirk 8); the switch stays available
and off. It is the one case in this build that sends a *write* outside pairing: `01/05` sets the
watch's clock to the Mac's time.

Why: the Fit 4 ends every connection with a **timer about 26 s after it opens**, reads and uploads alike (`docs/data/fit4-observed.md` quirk 8; an upload that idled 10 s inside the connection lost exactly 10 s of transfer). Gadgetbridge sends a configure step after authentication that this host never sends, so the experiment asks whether the missing step is what ends our sessions.

What it sends, right after authentication and before the intent's first command (`HuaweiSupportProvider.initializeDeviceConfigure`, the `initRequestQueue`; our capability discovery follows as usual):

| # | Command | Content |
|---|---|---|
| 1 | `01/07` product information | the tags Gadgetbridge asks for |
| 2 | `01/05` **set time** | `DeviceConfig.TimeRequest`: tag `01` = Unix seconds, tag `02` = zone hour/minute bytes (`HuaweiUtil.getTimeAndZoneId`). The zone *name* is never sent |
| 3 | `01/08` battery | tag `01` |

- Gadgetbridge's `SetTimeRequest(this, true)` re-sends `01/05` when the watch's reported time differs by even one second; the experiment sends it once, so the effect stays one variable.
- **Policy:** `01/05` is on the deny-list (`huabridge_proto::policy::DENIED`) and stays refused in every intent. The three rows live in `huabridge_proto::policy::EXPERIMENT_CONFIGURE` and are reachable only through `huabridge_proto::policy::Experiment::CONFIGURE`, which `ConnectOptions::with_experiment_configure` sets on the channel when `--experiment-configure` is passed. With the switch off nothing changes: no extra frame is sent and `01/05` is still refused.
- Per invocation only: the flag turns it on for this connection. No environment variable can. A reply that carries a `7f` error is logged at debug level and the connection continues.
- Run it with the CLI bundle and the trace on:

  ```sh
  HUABRIDGE_TRACE=1 target/HuaBridge.app/Contents/MacOS/huabridge-fit \
    music upload <file> --confirm-upload --experiment-configure
  ```

- Trace lines to look for, in order: `configure step=01/07 ok=true`, `configure step=01/05 ok=true`, `configure step=01/08 ok=true`, then the intent's own commands. The upload's cut-off line must then be compared with the ~26 s baseline: a cut **later than 26 s** (or an upload that finishes) is the result; anything else means the configure step was not the cause.
- After the experiment, either remove the switch or document its outcome here; it must not become a normal setting by accident.

## Main-device declaration (experiment, user-approved 2026-11-23)

**Experiment only, approved by the user on 2026-11-23 for one live run, extended on the same day after its first result. Tested that day: not the cause of the cut.** The approval overrides this build's read-only policy for the declaration and the exchange it triggers: `01/3f` reverse capabilities, `01/3e` set-up device status, the `01/10` phone-info answer and the `01/10`/`37/02` messages that follow. None is on any intent's allow-list; they live in `huabridge_proto::policy::EXPERIMENT_MAIN_DEVICE` and are reachable only through `huabridge_proto::policy::Experiment::MAIN_DEVICE`, which `ConnectOptions::with_experiment_main_device` / `--experiment-main-device` sets on the channel.

Why: every Fit 4 connection ends about 26 s after it opens, reads and uploads alike (`docs/data/fit4-observed.md` quirk 8), while Huawei Health and Gadgetbridge upload whole songs. Gadgetbridge's `initializeDynamicServices` queues two requests after capability discovery that this host never sends (`HuaweiSupportProvider.java:1059-1060`):

| # | Command | Content | Gate |
|---|---|---|---|
| 1 | `01/3f` reverse capabilities (`DeviceConfig.ReverseCapabilities`) | tag `01` = `FD F7 33 FA 29 37`, the six bytes Gadgetbridge sends verbatim | expanded bit **182** (`HuaweiState.supportsReverseCapabilities`) |
| 2 | `01/3e` set-up device status (`DeviceConfig.SetUpDeviceStatusRequest`) | tag `01` = relationship byte **1** ("main device"), tag `02` = the watch's name, tag `03` = `00` | expanded bit **109** (`HuaweiState.supportsMultiDevice`) |

- **Hypothesis:** a multi-device watch treats a host that never declares itself the main device as temporary and ends its session after a grace period.
- A live read-only `fetch` on 2026-11-23 shows the test Fit 4 has **bit 109 set, bit 182 set**; `dualSocket` (bit 56) is not set.
- Order: after `01/02`/`01/03`/`01/37` capability discovery, before the intent's first command (`28/02` for an upload, the first area command for a `fetch`; for `pair` it is before `1a/05`, while Gadgetbridge's own account request precedes the two — the difference does not matter for the upload this experiment tests).
- Each step is gated by its own bit, so a watch that advertises only one gets only that one. A watch that advertises neither gets nothing.
- Tag `02` is the watch name the session knows: the CLI passes the paired-device name (`DeviceRef.name`, what macOS reports and what Gadgetbridge's `GBDevice.getName()` holds for a Bluetooth-Classic Huawei watch, e.g. `HUAWEI WATCH FIT 4-E4E`); `ConnectOptions::with_watch_name` sets it, and without it the profile's display name (`HUAWEI WATCH FIT 4`) is sent.
- **`01/3f` is a request; `01/3e` is fire-and-forget.** The live run answered `01/3f` with a 6-byte plaintext `7f` (`ok=true code=None`). `01/3e` got **no direct reply**: within 60 ms the watch sent `37/01` (107 B), an encrypted `01/10` (59 B, a watch-initiated `DeviceConfig.PhoneInfo` request), another `37/01` (124 B) and `37/02` (110 B, a DataSync event). Gadgetbridge's init chain simply moves on after its 2 s `initTimeout` (`HuaweiSupportProvider.java:256`, `:838`), so the host must do the same: `EncryptedChannel::send`, no wait, and a late `01/3e` reply, if any, is skipped like a push. Waiting for a reply made the channel close the whole link on its own timeout.
- **The watch then treats the host as its phone** and expects the `01/10` answer, exactly as `AsynchronousResponse.handlePhoneInfo` (`AsynchronousResponse.java:429-447`) builds it with `GetPhoneInfoRequest`: `DeviceConfig.PhoneInfo.Request` (`DeviceConfig.java:814-860`) writes one TLV per requested tag, in the request's order, with forced values — `02`/`04` empty, `08` = `"14"`, `0f` skipped, `11` = int `1600103320`, `15` empty, `00` skipped, every other tag one `0x00` byte. A body that is only `7f = 0x000186A0` is an ack and gets no reply. The answer must work wherever the request arrives: inside a request wait and inside the upload loop's own reads. One hook in `Channel` (`answer_watch_request`) does both; `huabridge_session::channel` is the only implementation.
- `01/10` and `37/02` arrive around the declaration; a main-device session skips a late `01/3e` reply, `37/02` (Gadgetbridge only routes it to callbacks) and skips `37/01` unless the DataSync reply experiment is on (see the next section).
- Independent of the configure experiment: either switch may be on alone, and both together send the configure step first.
- Per invocation only: the flag turns it on for this connection.
- Run it with the CLI bundle and the trace on:

  ```sh
  HUABRIDGE_TRACE=1 target/HuaBridge.app/Contents/MacOS/huabridge-fit \
    music upload <file> --confirm-upload --experiment-main-device
  ```

- Trace lines to look for, in order: `main-device step=01/3f ok=true code=None`, `main-device step=01/3e sent (no reply expected)`, `phone-info answered tags=8` (the count only, never the values), then the intent's own commands (`28/02`). A step whose gate is missing logs `main-device step=01/3e skipped=…` instead, and a rejected `01/3f` logs `ok=false` with the reply's `7f` code in decimal as `code=Some(…)` (`code=None` means OK or no `7f`). An ack-only `01/10` logs `phone-info ack (no reply)`. (These lines need the trace filter to include `huabridge_session::connect`, which `init_trace` in the CLI and the desktop app now does.)
- Read the result as: the upload either completes inside one connection or is still cut at about 26 s. Completion means the missing declaration was the cause; a cut with the declaration and the phone-info answer both logged means it was not.
- After the experiment, either remove the switch, make the declaration the default (with the resume/budget changes that implies), or document the outcome here; it must not stay an experiment by accident.

## DataSync config reply experiment (`--experiment-datasync-reply`)

**Experiment only, approved by the user on 2026-11-23 for one live upload. Tested that day: it is
WeChat's config request, and answering it does not help** (quirk 13). The approval overrides
this build's read-only policy for exactly one command and direction: the answer to the watch's
`37/01` DataSync `ConfigCommand` (`huabridge_proto::policy::EXPERIMENT_DATASYNC_REPLY`, reachable only
through `huabridge_proto::policy::Experiment::DATASYNC_REPLY`). The request is a config **query**; the
reply is either Gadgetbridge's feature answer or a generic success acknowledgement, never a
settings write.

Why: the Fit 4 sends the same 214-byte `37/01` three times about 5 s apart and ends the connection
about 11.5 s after the third copy (`docs/data/fit4-observed.md` quirk 13). Fetch and upload
connections are both cut, and this host never answered any copy. Gadgetbridge answers only a
`featureManager` request with action `2`
(`AsynchronousResponse.handleDataSyncCommands` → `HuaweiDataSyncFeatureManager.onConfigCommand`),
so it also leaves most copies unanswered; Huawei Health answers everything.

Two modes, read once per connection like the other experiments:

| value | what the host sends to a `37/01` |
|---|---|
| `1` | Gadgetbridge's behaviour, byte for byte: only a `featureManager` source with first action `2` gets `37/01` from `hw.unitedevice.configManager` to `featureManager` with config id `900100007`, action `2` and data `30 31` (`HuaweiDataSyncFeatureManager.sendCommonFeaturesData`). Every other package stays unanswered, as in Gadgetbridge |
| `ack` | The `featureManager` case above, and every other request gets the generic success acknowledgement: tags `01`/`02` swapped, `7f = 100000` (`DataSync.getError` returns `HuaweiDataSyncCommon.REPLY_OK` when `7f` is absent, so the explicit value is unambiguous). No `83` items are echoed: an item without its `07` data could read as an empty config value |
| anything else | off: every copy stays a skipped push, exactly as before |

- Read-only part, always on: every `37/01` is decoded and, under `HUABRIDGE_TRACE=1`, logged. The
  same hook serves `fetch` waits and the upload loop (`Channel::answer_watch_request`), so both see
  the lines. The reply never counts as the awaited response.
- Why `ack` exists: the live request is 214 bytes, while Gadgetbridge's feature exchange is much
  smaller, so the six traced copies probably do not come from `featureManager`. `1` therefore keeps
  strict parity for the first run and `ack` is the mode that can actually answer an unknown package.
  The first run with the trace on names the package and the action, and decides which mode fits.
- Gadgetbridge's feature answer is followed by a features **file upload** over `28/02`; this host
  does not implement that follow-up. The feature reply alone is sent.
- Run it with the CLI bundle and the trace on:

  ```sh
  HUABRIDGE_TRACE=1 target/HuaBridge.app/Contents/MacOS/huabridge-fit \
    music upload <file> --confirm-upload --experiment-datasync-reply ack
  ```

- Trace lines to look for, one per config item per copy:

  `datasync config src=<package> dst=<package> config_id=<n> action=<n> data_len=<n> copy=<n>`

  followed, when the reply goes out, by
  `datasync config answered src=<package> action=<n> mode=ack`. The `copy` counter ends at `1`
  when the watch accepted the answer and at `3` when it kept repeating.
- Read the result as: if the second and third copies stop and the upload passes 26 s (or finishes),
  the unanswered request was the cause. If three copies still arrive and the cut stays at about
  26 s, the reply was not what the watch waits for; the traced package, config id and action are the
  next input.
- After the experiment, either remove the switch or make the reply the default; it must not become
  a normal setting by accident.


## Account submission on every connection (required since 2026-11-23)

**This is what fixed the ~26 s cut** (`docs/data/fit4-observed.md` quirk 8): every authenticated
connection submits `1a/05` after capability discovery. Gadgetbridge queues `SendExtendedAccountRequest`
on **every** connection, second in the dynamic queue (`HuaweiSupportProvider.java:1055-1056`),
gated on the watch advertising `1a/05` and `1a/06`; this host used to send it only in `pair`, and an
unverified peer was cut by the watch about 26 s after the connection opened.

| # | Command | Content | Gate |
|---|---|---|---|
| 1 | `1a/05` | the same payload `pair` sends: tag `01` = the account id, tag `03` = `01` only when expanded bit `0xAC` is set (`codec::account::request_payload`) | `1a/05` **and** `1a/06` advertised (`HuaweiState.supportsAccountJudgment`, `supportsAccountSwitch`) |

- Position: after capability discovery and before the intent's first command; with the main-device
  experiment also on, before the declaration, which is Gadgetbridge's own order.
- **The live result (2026-11-23, user-approved):** with the submission on, the 880,266-byte MP3
  uploaded **completely in one connection, in 48.2 s at 17.8 KB/s**; every earlier connection
  without it was cut at about 26 s with `7f=100004`. The trace line was
  `init-queue step=1a/05 ok=true`.
- **Now the default**, not an experiment: `1a/05` is on the `Fetch` and `UploadMusic` policy rows as
  well as `Pair`, and every front end (CLI fetch, CLI upload, desktop sync, desktop upload) goes
  through the same `connect_with`. `--no-submit-account` (or
  `ConnectOptions::with_submit_account(false)`) turns it off for diagnostics only. The flag set
  `HUAWEI_FIT_EXPERIMENT_ACCOUNT=1` and `Experiment::ACCOUNT` are gone.
- `pair` is unchanged: it submits the account itself, after the init chain, and never twice.
- The account id comes from the configured source (the same one `pair` and the desktop app use);
  a missing id fails before connecting, as `pair` does. The id is **never** logged.
- The reply is awaited with Gadgetbridge's 2 s `initTimeout` cap. A timeout or any other failure is
  logged and the connection continues; the channel is never closed by this step. The reply itself
  was never captured, so a well-formed one is only reported as received
  (`AuthenticatedSession::account_report`).
- To see the step with the trace on:

  ```sh
  HUABRIDGE_TRACE=1 \
    target/HuaBridge.app/Contents/MacOS/huabridge-fit music upload <file> --confirm-upload
  ```

  The line is `init-queue step=1a/05 ok=true code=None` (or `code=Some(…)` with the watch's `7f`
  status, or `ok=false` with the step error). The step needs the trace filter to include
  `huabridge_session::connect`, which `init_trace` in the CLI and the desktop app already set.
- Because the submission keeps the connection alive, `fetch` no longer passes a per-connection
  budget: it reads an area in one connection and reconnects/resumes only for a genuine link drop or
  a diagnostic budget (`FetchOptions::with_session_budget`). The files area's six-second start
  margin applies only when a budget is set.

## Gadgetbridge init queue experiment (`--experiment-init-queue`)

**Experiment only, approved by the user on 2026-11-23 for live upload and fetch runs. Tested that
day: not the cause of the ~26 s cut** (the account submission was, and the queue's own `1a/05` is
now sent by every connection before it). The approval overrides this build's read-only policy for
the reads and the session steps below
(`huabridge_proto::policy::EXPERIMENT_INIT_QUEUE`, reachable only through
`huabridge_proto::policy::Experiment::INIT_QUEUE`, which `ConnectOptions::with_experiment_init_queue` /
`--experiment-init-queue` sets on the channel).

Why: Gadgetbridge's `initializeDynamicServices` queues the rest of its init chain after the
account command (`HuaweiSupportProvider.java:1055-1102`). This host sends none of it, so if the
watch needs one of those steps to consider the host "set up", the session ends at about 26 s. The
queue is sent in Gadgetbridge's order, each step with Gadgetbridge's own gate, each capped at the
2 s `initTimeout`, and a step that times out never closes the channel.

| # | Command | Kind | Gate (Gadgetbridge) | Fit 4 |
|---|---|---|---|---|
| 1 | `01/3C` dual channel | session | expanded bit 56 + BR transport | skipped: bit 56 not set |
| 2 | `1a/05` account | session | `1a/05` + `1a/06` | skipped: the default submission already sent it (and `pair` submits its own) |
| 3 | `01/31` setting related | read | `01/31` | sent: advertised |
| 4 | `01/30` accept agreements | **write** | `01/30` | sent: advertised |
| 5 | `01/3F` reverse capabilities | session | expanded bit 182 | sent |
| 6 | `01/3E` set-up device status (`relationship = 1`) | session, fire-and-forget | expanded bit 109 | sent, no wait |
| 7 | `01/12` activity type | read | `01/12` | skipped: `01/12` is not advertised |
| 8 | `01/3D` wear status | read | expanded bit 109 | sent |
| 9 | `01/35` connect status (`01 = 01`) | session | `01/35` | sent: advertised |
| 10 | `01/1D` DND/lift wrist type | read | `01/1D` | sent only if advertised (not sampled) |
| 11 | `02/05` notification capabilities | read | stored notification-capabilities byte | skipped: see below |
| 12 | `02/02` notification constraints | read | `02/01` + protocol version 2 | sent only if advertised (not sampled) |
| 13 | `27/01` watchface parameters | read | `27/01` | sent: advertised |
| 14 | `2A/06` app parameters | read | `2A/06` | sent: advertised |
| 15 | `01/21` default switch | read | `01/21` | sent only if advertised (not sampled) |
| 16 | `25/04` music parameters | read | `25/04` | sent: advertised |
| 17 | `25/0D` extended music parameters | read | `25/04` | sent with `25/04` |
| 18 | `03/02` contacts count | read | `03/01` | skipped: service `0x03` absent |
| 19 | `09/15` OTA changelog | read | expanded bit 52 + OTA version | skipped: bit 52 not set, version never read |
| 20 | `17/15` workout capability | read | `17/15` | sent: advertised |
| 21 | `08/03` event alarms | read | `08/03` | sent: advertised |
| 22 | `08/04` smart alarm | read | `08/03` + `08/02` | skipped: smart alarm is not advertised |

The "sent"/"skipped" column is what the 2026-11-23 capability sample showed where it is known
(`01/30`, `01/31`, `01/35`, `1a/05`, `1a/06` present; `01/12` and `08/02` absent; bits 109 and 182
set, 56 and 52 clear). Commands whose advertisement was not sampled are sent only when the watch's
own map gates them in, and each one logs `skipped=<gate>` otherwise.

- **Settings writes skipped on purpose** (they change the user's watch configuration and are not
  part of the experiment): DND delete/add, activate-on-lift, wear location, navigate-on-rotate,
  notification state, wear-message push, time zone, language, date format, activity reminder,
  TruSleep, sleep breath, fitness user info, run-pace config, device report threshold, heart-rate
  zones (and the extended zones), medium/strength threshold, fitness goal, menstrual capability,
  OTA auto-update, country code, ECG open and camera-remote setup. All of them stay outside every
  intent and outside `EXPERIMENT_INIT_QUEUE`, so the switch cannot reach them.
- `01/30` is the one **write** in the chain: `DeviceConfig.AcceptAgreement.Request` records the
  three statements and their version/timestamp on the watch (tag `06` is the millisecond value as
  decimal ASCII, exactly as `String.valueOf(System.currentTimeMillis())` writes it). It is on the
  list because Gadgetbridge sends it on every connection; if a maintainer wants it out, that is a
  policy row change, not a code change.
- `02/05` is implemented but gated off, as Gadgetbridge's own gate does: `supportsPromptPushMessage()`
  reads the byte that the `02/05` reply itself stores and defaults to `0xFF`
  (`HuaweiState.java:54`, `:879-887`), whose bit 1 is set. A first Gadgetbridge run therefore never
  queues it; this host has no such store either and logs
  `init-queue step=02/05 skipped=no stored notification-capabilities byte …`.
- `01/3F`/`01/3E`, `01/10` and `37/02` reuse the main-device code. With
  `--experiment-main-device` also on, the declaration is sent once, by that experiment,
  and this one logs the two as skipped; `01/10` is answered and `37/02` skipped in both cases.
- Run it with the CLI bundle and the trace on:

  ```sh
  HUABRIDGE_TRACE=1 target/HuaBridge.app/Contents/MacOS/huabridge-fit \
    music upload <file> --confirm-upload --experiment-init-queue
  ```

- Trace lines to look for, in this order:
  `init-queue step=1a/05 ok=true …`, `init-queue step=01/31 …`, `init-queue step=01/30 …`,
  `init-queue step=01/3f …`, `init-queue step=01/3e sent (no reply expected)`, `init-queue step=01/12 …`,
  `init-queue step=01/3d …`, `init-queue step=01/35 …`, `init-queue step=01/1d …`,
  `init-queue step=02/05 skipped=…`, `init-queue step=02/02 …`, `init-queue step=27/01 …`,
  `init-queue step=2a/06 …`, `init-queue step=01/21 …`, `init-queue step=25/04 …`,
  `init-queue step=25/0d …`, `init-queue step=17/15 …`, `init-queue step=08/03 …`,
  `init-queue step=08/04 …`, with `01/3c`, `03/02` and `09/15` as `skipped=<gate>`. A `code=Some(…)`
  is the watch's `7f` status; `ok=false` without a code is the step's error (a timeout logs
  `ok=false` and the step error).
- Read the result as: an upload that passes 26 s (or finishes) means a step in this queue was the
  missing signal; a cut at about 26 s with every step logged means the queue was not the cause.
  If it works, bisect by commenting rows out in `run_init_queue_experiment`, keeping `01/30` and
  `01/35` for last: they change watch state.
- After the experiment, either remove the switch, make the useful part the default, or document
  the outcome here; it must not stay an experiment by accident.

## Active listening (research, 2026-11-23: no gap)

Gadgetbridge runs a dedicated BR read thread that blocks on `getInputStream().read(buffer)` and
dispatches every message immediately (`service/btbr/BtBRQueue.java:74-130`), so it answers a
watch-initiated request even while idle. This host's path is equivalent:

- macOS delivers every RFCOMM chunk to `rfcommChannelData`
  (`macos/Sources/HuaweiWatchMacBT/BluetoothClient.swift`), which copies the borrowed buffer and
  hands it straight to the helper. During `open` the same callback buffers at most 256 chunks /
  2 MiB; those bytes are released after the successful `open` result, and a failed open discards
  them. The socket is always drained.
- `huabridge-bt-helper` has no pump or fixed read window. Its owner thread blocks in a wakeable run
  loop; the receive callback emits each chunk as a `data` NDJSON event immediately
  (`macos/Sources/HuaweiBTHelper/HelperEngine.swift`). The 50 ms read loop and 20 ms idle poll are
  gone.
- `huabridge-transport`'s `read_events` task decodes those events continuously and forwards them to an
  unbounded channel; `SwiftHelperTransport::read` only awaits that queue
  (`crates/huabridge-transport/src/swift_helper/process.rs:305-355`, `:605`).
- `huabridge_session::channel` decodes the queue only inside a request wait or `read_message`, and
  both call `answer_watch_request` for every message they decode
  (`crates/huabridge-session/src/channel.rs`). During an upload the loop reads again for every chunk
  request and during a fetch for every command, so a watch request is dispatched within
  milliseconds; between two commands it waits in the queue and is dispatched on the next read.

No data can pile up unread on the RFCOMM credits, and no watch-initiated message that Gadgetbridge
answers is dropped mid-session. A message arriving after the host's last read is never answered,
but the session is over by then. The one real difference found is a message this host skips and
Gadgetbridge answers: the weather request `0f/04`, which `HuaweiWeatherManager.handleAsyncMessage`
answers with a weather-device reply or a "weather disabled" error. It was seen only right after
`1a/05` in the `pair` run, is a data exchange rather than a session signal, and needs a weather
payload this host does not have; it is recorded here instead of behind an active-read switch.
Because there is no gap, `HUAWEI_FIT_EXPERIMENT_ACTIVE_READ` was not built.

## Fit 4 quirks versus a naive port
- **Missing LinkParams tags `08`/`0c`** → default `0x00` (`HuaweiLinkParameters.parseTyped`).
- **HiChain JSON is NUL-terminated.** Android's `org.json` ignores trailing bytes; `JSONSerialization` rejects them. Trailing `0x00` bytes are stripped before parsing.
- **Op-2 result frame echoes request ID `0000000000000000`.** Gadgetbridge never checks request IDs. JSON steps still require an exact echo; the non-JSON result frame (framing tag `04` ≠ 0) is matched by its tag-`02` operation code instead. Op-1's result frame echoed correctly.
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

Watch credentials live in `~/.config/huabridge/credentials.json` (mode 0600, directory 0700; override with `HUABRIDGE_CREDENTIALS_FILE`). The file maps `slot[:deviceAddress]` to base64 record data. It is the only credential source: the Keychain is no longer read, and the one-time Keychain import (`credentials migrate`) was removed with the Swift CLI in commit `e8412f6`:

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
Old `HUAWEI_*` / `HUAWEI_FIT_*` environment names still work as a fallback with one deprecation
line; the `HUABRIDGE_*` name wins when both are set.

The persistent secret is the **op-1 authToken** (Gadgetbridge's `authkey`), never the op-2 session key. `pair` picks its intent from this state:

- **verified credential** → `reconnect`: op 2 with the stored token; no PIN.
- **pending only** → `resumeBind`: op 2 with the pending token, then promote. This covers a bind that was interrupted after op 1.
- **nothing stored** → `firstBind`: PIN, op 1, then op 2.
- **verified but rejected** → the watch no longer holds this Mac's token (it was reset, re-paired, or Huawei Health on the phone took it back). Two signatures have been observed:
  1. `PeerProofRejected`: a later op-2 step answers with a peer proof that does not verify. Seen on 2026-11-22 (`credentials.stale-20261122-*.json`).
  2. `PeerRefused { step: 1 }`: the **first** op-2 step is answered with `errorCode` `-1` and no step fields instead of `isoSalt`/`peerAuthId`/`token`. Seen from 08:35 on 2026-11-23, after the phone's Bluetooth was switched back on and Huawei Health reconnected to the watch (an upload had authenticated at 07:10). The 160-byte reply carried `authForm, currentVersion, errorCode, groupErrorMsg, message, minVersion, payload, version`; `groupErrorMsg` was present but did not come out as a non-empty string, so the error carries only the code. Every connection (`upload`, `pair`, `fetch capabilities`) failed the same way, and the host's first `01/28` was unchanged (539 B, same keys as the good run, which was answered with 477 B and `isoSalt`/`peerAuthId`/`token`).

  A read stops with `StoredCredentialRejected` and leaves the file alone. `pair` copies the whole file to `credentials.stale-YYYYMMDD-HHMMSS.json` beside it (mode 0600, never overwriting), deletes only that watch's `persistent-auth-credential` and `pending-auth-credential` (the `client-identity` and other watches stay), closes the failed link and runs one `firstBind` on a fresh one. A second failure is returned as-is: the backup stays, the store has no verified credential, and the next `pair` starts at `firstBind` directly.

  The desktop app persists that rejection per watch in `<data dir>/desktop-cache/<ADDR>/pairing.json` (only a timestamp), because the credential file still holds the verified slot. The device list and the shell therefore say "pairing rejected" after a relaunch instead of "paired". A successful pair, or any successful authenticated read or upload for that address, removes the marker; the credential slot then decides between paired, pending and unpaired.

  The stale rule is deliberately narrow: **only** a classic HiChain `PeerProofRejected`, or a `PeerRefused` at protocol step 1, **and only while a verified credential is stored for this watch**. A verified credential always selects `Reconnect` (op 2), so a step-1 refusal in that state is the first op-2 step; a first bind has no verified credential and is never retried, and a refusal at a later step keeps its own error.

## Open points

- The `1a/05` reply has not been captured; three sends were each cut off by pushes before the ignore logic landed. Gadgetbridge logs the reply without interpreting it, so even a received reply is reported as `receivedButUnclassified`.
- Huawei Health on the phone **does** reconnect after the Mac bound: on 2026-11-23 it took the watch back and every later connection was refused at the first op-2 step (`errorCode` `-1`, credential lifecycle above). Whether the two hosts can stay bound at once, and whether a different bind choice (`peerUserType`, `isDeviceLevel`) would prevent the eviction, is unresolved: Gadgetbridge hardcodes the same `peerUserType 0` / `isDeviceLevel false` and has no multi-host handling.
