# Observed on the test Watch Fit 4 (November 2026)

Results from the first full read of the development watch. Values are examples, not fixtures;
samples stay local under `samples/`.

## Capabilities

27 services advertised: `01 02 04 07 08 09 0A 0B 0C 0F 14 16 17 18 19 1A 1B 20 25 27 2A 2B 2E 30
32 34 35` (hex, leading `0x` omitted). No `0x03` contacts, no `0x23` ECG.

Expanded capabilities set: `dictSleepSync` (143), `bedTime` (199), `emotion` (206), `hrv` (235),
`sleepApnea` (107) and arrhythmia (113/168/255). **Not** set: skin temperature (29), ECG (106).

Supported areas: device, activity, sleep, workouts, alarms, watchfaces, apps, music, files, p2p.

## Per-area results

| Area | Result |
|---|---|
| `device` | Product info and battery read **only when sent encrypted** (see quirks); battery 93 %, firmware/model/serial/region present |
| `activity` | 303 per-minute records for 7 days; steps/HR/SpO₂ plausible (10 080 samples, HR 45–174, SpO₂ 94–99). Calories arrive in millicalories (13 680 during a 12 km/h minute) and are scaled to kcal |
| `sleep` | 97 basic records / 260 periods in 30 days, but they are not sleep: the type codes are 1 (232 periods), 3 (22), 2 (10), 0 (2) and 4 (1), none starts between 00:00 and 06:00, and 263 of 267 are under 30 minutes. Gadgetbridge names only 6/7 as sleep. The real nights are the 43 dictionary entries in `files`, all from June |
| `workouts` | 43 workouts in 30 days, `newSteps = true`. A 21.3 km run: `maxMET` 969101 → **VO₂max 51.76 ml/kg/min** |
| `alarms` | 0 event alarms; smart alarm not advertised |
| `watchfaces` | 19 installed faces plus display names |
| `apps` | 2 applications; platform parameters present |
| `music` | `frameCount = 0`, 0 tracks, 1 playlist: nothing stored on the watch |
| `contacts` | unsupported (`0x03` absent) |
| `files` | `sequence_data` 27 014 bytes (43 sleep entries, all from June 2026; recent sleep is not in the dictionary). The legacy `sleep_state.bin` fallback also fails (the `0A/05` packet number does not match the requested file). A later 2026-11-22 run with a 30-day window was answered with `7F = 0x00023281` (the watch has no data for the window); the rejection is reported in `sleep` and the legacy fallback still runs. Stress file uses an unparsed version (3584). GPS and PDR tracks parse: 7542 and 7549 points for one run |
| `p2p` | ping `0xCA`; HRV, emotion and sleep apnea acknowledged but empty; skin temperature skipped |

## Quirks versus Gadgetbridge

1. **`01/07` and `01/08` must be encrypted.** Sent plaintext they return `7F = 0x000186AA`
   (100010). This matches Gadgetbridge, whose `HuaweiPacket.isEncrypted` defaults to `true`: it
   seals them like every other packet once `areTransactionsCrypted()` is set (the Fit 4's
   coordinator returns `true`). Both are sent with the transaction envelope here, and the replies
   are accepted either way. Not a deviation; kept as an observation because a plaintext request is
   refused outright.
2. **`sequence_data` block requests need the dictionary id.** `2C/04` must include `04 = 700013`
   (Gadgetbridge's `RequestBlock` does this for file id `0x16`). Without it the watch sends no
   data for the sleep dictionary. Plain `2C` files (RRI, GPS, PDR) do not include it.
3. **`17/07` for a very wide window returns `0x0001E079`.** Treated as "no workouts" and windows
   are split for the count; the list reader splits too.
4. **The dictionary sleep file can be stale.** With a `since` of 1970 the watch returned only 43
   entries from June; no recent night is in the dictionary. The `07/0D` periods that cover recent
   days are daytime watch states, not sleep (quirk 5), so recent nights have no source at all. Both
   data sources are still kept.
5. **Only type codes 6 and 7 are sleep.** The basic `07/0D` records on this firmware carry type
   codes 1 (232 periods), 3 (22), 2 (10), 0 (2) and 4 (1) over 8 days. None of them starts between
   00:00 and 06:00 and 263 of 267 are under 30 minutes, so they are short daytime watch states, not
   sleep stages. Gadgetbridge names only `0x06` (`LIGHT_SLEEP`) and `0x07` (`DEEP_SLEEP`) and maps
   every other raw type to `ActivityKind.UNKNOWN` (`devices/huawei/HuaweiSampleProvider.java`,
   `RawTypes` and `normalizeType`). The real nights are the TruSleep dictionary entries in `files`,
   all from June, which is what Huawei Health shows as the last tracked sleep. The JSON keeps every
   period with its raw `typeCode`, but every sleep total, night and "last sleep" uses only 6/7
   (`huabridge_proto::codec::sleep::is_sleep`).
6. **P2P acks are not data.** The watch answers a dictionary request with `cmd 3` code `0xCF`,
   then sends `cmd 2` data only if it has any. An ack alone is reported as `empty`.
7. **PDR for an old workout seemed to lack a file id** — **not reproduced after 2026-11-22**: with
   the session limit handled, all 18 PDR files downloaded on the first attempt. The earlier `2C/01`
   reply without a file id was most likely the `7F = 0x000186A4` refusal misread. The
   `MissingFileId` handling stays in code for replies that genuinely have no tag `03`.
8. **A connection was cut after about 26 s until the account was submitted. Resolved 2026-11-23:
   the cause was the missing `1a/05` account command.** Without it, live runs on 2026-11-22/23 cut
   every connection 25.25–26.1 s after it opened, reads and uploads alike, whatever the request
   rate: `fetch` runs with 400 ms spacing simply fit fewer commands
   (`huabridge_session::connect::LIVE_REQUEST_SPACING`), and an upload that idled 10 s before its first
   chunk (`HUABRIDGE_UPLOAD_STALL_MS`, still inside one connection) still cut at 25.25 s — after
   284,240 bytes and 304 chunks instead of 471,240 and 504. The identical upload byte counts seen on
   three runs (`63` `28/05` requests = `504` `28/06` sub-packets = 471,240 bytes, at 26.0 s, 25.3 s
   and 25.27 s) were the deterministic 9 → 18 KB/s rate ramp, not a count ceiling.
   Sometimes the in-flight request was answered with `7F = 0x000186A4`; sometimes the watch just
   stopped answering and the request timed out. **Uploads ended differently:** at the cut the watch
   sent a burst of 15 plaintext `28/06` frames (6-byte payloads carrying only a `7f` code,
   `0x000186A4` = 100004, not wrapped in the transaction envelope) and went silent without closing
   the link; the host's next read timed out. A second connection for the same file reported `28/04`
   received `0` and first `28/05` offset `0` (2026-11-23), so a multi-connection upload restarted
   from zero.
   **The fix (2026-11-23, user-approved live run):** Gadgetbridge queues
   `SendExtendedAccountRequest` (`1a/05`) on **every** connection
   (`HuaweiSupportProvider.initializeDynamicServices`, `HuaweiSupportProvider.java:1056`); this host
   sent it only in `pair`. With the then-experiment `HUAWEI_FIT_EXPERIMENT_ACCOUNT=1` (the account
   submission is now the default; `HUAWEI_FIT_SUBMIT_ACCOUNT=0` turns it off) the 880,266-byte MP3
   uploaded **completely in one connection, in 48.2 s at 17.8 KB/s**, and the trace showed
   `gb-init step=1a/05 ok=true`. The cut
   is the watch's account judgment: without the submission it treats the host as an unverified
   peer and ends the session on a timer. Since 2026-11-23 every authenticated connection submits
   the account after capability discovery, and a live `fetch` no longer needs a host budget: it
   reads an area in one connection and keeps the reconnect-and-resume path only for a genuine link
   drop or a diagnostic budget.
   The four hypotheses tested the same day and refuted as the cause are recorded here for the
   record: the post-auth configure step (`HUAWEI_FIT_EXPERIMENT_CONFIGURE=1`), the main-device
   declaration (`HUABRIDGE_EXPERIMENT_MAIN_DEVICE=1`, quirk 11), the `37/01` DataSync reply
   (`HUABRIDGE_EXPERIMENT_DATASYNC_REPLY`, quirk 13) and the rest of Gadgetbridge's init queue
   (`HUABRIDGE_EXPERIMENT_GB_INIT=1`). The **account submission was the cause**: the dedicated
   account experiment isolated it (Gadgetbridge's init queue also sends `1a/05`, so the init-queue
   run was not independent of that step). See
   [`../fit4-connection-flow.md`](../fit4-connection-flow.md), "Account submission on every
   connection".
9. **`37/01` pushes arrive unsolicited, three times.** During long sessions, a `fetch` area and a
   music upload both see `37/01` (DataSync `ConfigCommand`) mid-session: the watch sends it on its
   own, not as a reply to the host's request. The full pattern — three identical copies, then a cut
   — is quirk 13. Its body was never captured; the host decodes and traces it (quirk 13). With the
   reply experiment off, reads ignore it and the upload counts it as an ignorable push.
10. **A refused first op-2 step after the phone reconnected (2026-11-23).** At 07:10 an upload
    authenticated normally. The user then switched the phone's Bluetooth back on, Huawei Health
    reconnected to the watch, and from 08:35 on every connection (upload, `pair`, `fetch
    capabilities`; five runs) failed at the first classic HiChain step: the watch answered the
    host's unchanged 539-byte `01/28` op-2 message 17 with 160 bytes whose JSON keys were
    `authForm, currentVersion, errorCode, groupErrorMsg, message, minVersion, payload, version`
    and `errorCode` `-1` (a good run answers 477 bytes with `isoSalt, peerAuthId, token, …`).
    `groupErrorMsg` was present but not a non-empty string. This is the same "watch forgot this
    Mac" state as the 2026-11-22 peer-proof rejection, with an earlier signature: `fetch` reports
    `StoredCredentialRejected`, `pair` backs up and rebinds. The simulator scenario is
    `forgotten-step1`. **Open:** whether Huawei Health rechecking the watch is what drops the
    Mac's token, or whether the phone's reconnect evicts the Mac on its own; the account-level
    coexistence question is unresolved (see the lane-SP report and `docs/fit4-connection-flow.md`,
    "Open points").

11. **After the main-device declaration the watch treats this host as its phone (2026-11-23).**
    One traced upload ran with `HUABRIDGE_EXPERIMENT_MAIN_DEVICE=1`. `01/3F` was answered with a
    6-byte plaintext `7f` (`main-device step=01/3f ok=true code=None`). `01/3E` (relationship `1`,
    the watch's own name) was sent at *t* and **never answered directly**: within 60 ms the watch
    sent `37/01` (107 B), then an encrypted `01/10` (59 B, a watch-initiated `DeviceConfig.PhoneInfo`
    request), then `37/01` (124 B) and `37/02` (110 B, a DataSync event). Waiting for a `01/3E` reply
    was wrong: after the experiment's 5 s step timeout the channel closed the link itself
    ("request failed; closing the channel service=1 command=62") and the upload failed with
    "transport is closed" — the watch never had a chance to cut us. Gadgetbridge never waits either
    (its init chain moves on after `initTimeout` = 2000 ms), so `01/3E` is fire-and-forget here and a
    late reply, if any, is skipped like a push. The `01/10` request must be answered
    (`AsynchronousResponse.handlePhoneInfo`); an ack-only `01/10` (`7f = 0x000186A0`) is not.
    **Resolved 2026-11-23 by quirk 8:** the declaration was never the cause of the 26 s cut; the
    missing `1a/05` account submission was. The experiment stays available but off.

12. **A DataSync event `37/02` follows the declaration.** The 110-byte `37/02` push arrived in the
    same burst as the phone-info request and is not a reply to anything. Gadgetbridge only routes it
    to `HuaweiDataSyncManager.handleEventCommandResponse`; it needs no answer. With the experiment
    on, a main-device session skips it (`huabridge_session::channel`, `is_ignorable`); the default
    session is unchanged.

13. **The watch sends the same 214-byte `37/01` three times and then cuts the session
    (2026-11-22/23).** Six live upload runs, times in seconds after the upload connection opened:

    | run | `37/01` (214 B) at | cut (`7f=100004`) at |
    |---|---|---|
    | up1 | 4.9, 9.8, 14.6 | 26.2 |
    | up3 (phone BT off) | 4.9, 9.7, 14.5 | 26.2 |
    | up4 | 4.9, 9.7, 14.8 | 26.1 |
    | up5 (10 s host stall) | 11.6, 11.6, 14.7 | 26.1 |
    | up10 (configure experiment) | 4.6, 9.9, 14.8 | 26.3 |
    | up12 (main-device experiment) | 4.6, 9.4, 14.3 | 26.0 |

    Exactly three copies, about 5 s apart, and never a fourth; the cut comes about 11.5 s after the
    third. The series does not depend on either experiment (up10 and up12 differ elsewhere and still
    send it), and `fetch` connections are cut at the same time while also ignoring it. A periodic
    push would send a fourth copy before the cut, so the retries look like an unanswered request.
    **Hypothesis:** `37/01` is a DataSync config query the watch retries twice and then times out on,
    ending the session. The user approved a reply experiment on 2026-11-23
    (`HUABRIDGE_EXPERIMENT_DATASYNC_REPLY`, see
    [`../fit4-connection-flow.md`](../fit4-connection-flow.md), "DataSync config reply experiment").

    The body was never captured (the trace showed only the envelope tags), so the host now decodes
    it with `huabridge_proto::codec::device::parse_datasync_config`
    (`docs/data/other.md`, "DataSync config — `37`"). With `HUABRIDGE_TRACE=1` each copy logs one
    line per item:

    `datasync config src=<package> dst=<package> config_id=<n> action=<n> data_len=<n> copy=<n>`

    Package names, ids and actions are protocol identifiers; the data bytes are never decoded into
    a printable value. The first live upload with the trace on shows which package the 214-byte
    request names and whether the three copies are identical, which decides between Gadgetbridge's
    `featureManager` answer and the generic acknowledgement (see the experiment section in
    [`../fit4-connection-flow.md`](../fit4-connection-flow.md)).

    **Result (2026-11-23): it is WeChat's config request, and answering it does not help.** The
    trace named the source package `com.tencent.wechatrtos` (the on-watch WeChat app) in all six
    copies of the six runs; the config id and action identify a WeChat config query, not
    Gadgetbridge's `featureManager` exchange. One upload ran with
    `HUABRIDGE_EXPERIMENT_DATASYNC_REPLY=ack`, which answers every package with the DataSync
    success acknowledgement: the watch sent the three copies again (`copy=1`, `2`, `3`) and the
    connection still ended about 26 s after it opened. The unanswered request is therefore **not**
    the cause of the cut; the experiment stays off, the pushes stay skipped, and the hypothesis is
    recorded as refuted.

14. **Pushes arrive during authentication (2026-11-23).** On the `device` area connection the watch
    interleaved four `37/02` (107 B) and two `37/01` (139 and 366 B) pushes **between HiChain
    steps**, before the session key existed; the area failed with "Huawei transaction encryption or
    authentication failed". With the account submitted the watch treats this Mac as its phone and
    starts pushing DataSync from the connection start. Gadgetbridge ignores every asynchronous
    message while its secret key is null (`AsynchronousResponse.handleResponse`, around line 108);
    the host now does the same: during link parameters and authentication, a message that is not
    the awaited reply is skipped — including one that fails to decrypt or parse — counted in
    `Channel::ignored_pushes`/`ignored_undecodable` and never fatal, with the 64-message skip limit
    intact. After the key exists an undecryptable push is skipped and logged as well; only an
    undecryptable reply to the host's own request stays fatal. The simulator option is
    `SimConfig::with_auth_pushes` (`docs/sim.md`), and
    `docs/fit4-connection-flow.md` ("Authentication-time pushes") records the rule.

15. **The watch opens an HID connection to the Mac (2026-11-23).** With the account submitted, the
    watch also tries to attach as an HID device; macOS accepted the connection and then logged
    `HID handshake … Failed to set protocol with error 2604 — disconnecting`. Nothing in this tool
    opens or uses HID, and the RFCOMM session is unaffected. Recorded, not a bug; no action.

16. **Runs after the phone reconnected: every area `transport timed out` (2026-11-24, hypothesis,
    not a finding).** Four desktop syncs in a row, with no re-pairing in between:

    | run | result |
    |---|---|
    | first, 70 s | all six areas read (before the watch was paired with the phone again) |
    | second, 88 s | device, activity and workouts read; sleep, music and files failed `transport timed out` |
    | third, ~75 s | every area failed with the same message, zero records, about 12 s each |
    | fourth, 15 s, cancelled | device failed; the rest were never started |

    `transport timed out` is the helper's `ErrorCode::Timeout` (`TransportError::Timeout`): RFCOMM
    could not be opened or answered before the desktop's 12 s deadline. It is **not** a pairing
    rejection: the same Mac's stored credential was accepted by the second run's areas, and a
    rejected credential has its own message (`StoredCredentialRejected`).

    **Hypothesis:** the Fit 4 keeps one usable Bluetooth Classic link, Huawei Health on the phone
    reconnected to the watch, and the phone takes the link between the desktop's per-area
    connections; the 1.5 s pause between areas is enough for the phone to win it. The run note in
    the app therefore says the phone *may* be holding the link, never that it is. No trace captured
    the phone's side, and the watch was not reset: a `pair` would tell the two apart only because it
    would force a first bind.

    Because the failure is typed (`ConnectError::is_unreachable`), the desktop rides out a single
    dead open and stops after two consecutive ones (`UNREACHABLE_AREAS_BEFORE_STOP`), then marks
    the rest `Not read: the watch did not accept a connection.`; records from areas read before the
    stop stay stored. That is what keeps the second run's workouts: sleep's open timed out and the
    next area answered, so the counter reset instead of ending the run. The CLI's behaviour is
    unchanged. See
    [`../debugging.md`](../debugging.md), "Unreachable watch / Huawei Health holding the link".
17. **A music delete attempt hit the same link timeout (2026-11-24).** A read-only `fetch music`
    finished normally and reported three stored tracks, two of them this project's test artifacts (a
    UUID-named upload and `sample-55s.mp3`), and one playlist that is not a test artifact. Less than
    a minute later the first live `music delete` attempt (one music id, trace on) never reached
    authentication: the trace ended at `helper request request="open"`, and the CLI printed
    `transport timed out` after its 12 s deadline. No `huawei frame` line appeared in either
    direction, so the watch received no frame and no `25/08` operation; at that point the delete path
    was still unverified. This is quirk 16's failure at the link stage on a different intent. No
    desktop process was running during the attempt, nothing was retried and nothing was re-paired.
    A second attempt later the same day succeeded (quirk 18).
18. **Music delete verified live (2026-11-24).** One read-only `fetch music` re-confirmed the
    UUID-named test upload at music id 0 (three tracks, one playlist), then one
    `music delete --track-id 0 --yes` opened a `MusicManage` session and completed in 589 ms. The
    trace (tags and lengths only) showed the decrypted `25/08` request as 11 bytes with tags
    `01, 02, 04` (operation 4, playlist 0, one music id) inside a 50-byte sealed envelope
    (`7c`, `7d`, `7e`); the reply's sealed envelope was 56 bytes and the decrypted reply 17 bytes
    with tags `01, 02, 04, 7f`. The session log read
    `operation=4 playlist_id=0 music_ids=1 code=Some(100000)`, so the `7f` success code is 100000 and
    the echoed operation and playlist id matched. The reply put `7f` **last**, unlike Gadgetbridge's
    `7f`-first request builder; the parser is order-independent. A read more than 15 s later
    reported two tracks (down from three), the UUID copy gone, `sample-55s.mp3` ("Sample 55s" by
    "Fit Reader test") still present, and the same single playlist that was there before. The
    on-watch Music app was not checked, so what it shows after a delete remains unobserved. One
    write, one connection, no retry and no re-pair.

