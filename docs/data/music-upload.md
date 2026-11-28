# Music upload — `28` file transfer and `25/09` metadata

This is the write path for one audio file to the watch's own music storage. It is not phone
playback control and it does not add the track to a playlist. Everything below is taken from
Gadgetbridge; one upload has been observed live (2026-11-23: an 880,266-byte file completed in one
48.2 s connection, but the track got no title or artist because the host closed before the watch
asked for them, see "Track metadata"). The read side reports `frameCount = 0`, 0 tracks and 1
playlist on a fresh watch (`fit4-observed.md`).

Sources, all relative to a Gadgetbridge checkout under
`app/src/main/java/nodomain/freeyourgadget/gadgetbridge/`:

| What | File and method |
|---|---|
| Picking the file and starting the install | `service/devices/huawei/HuaweiSupportProvider.java`, `onInstallApp` |
| Reading title/artist and validating the format | `util/audio/MusicUtils.java`, `audioInfoFromUri`; `devices/huawei/HuaweiInstallHandler.java`, `checkMediaCompatibility` |
| The upload state machine | `service/devices/huawei/AsynchronousResponse.java`, `handleFileUpload` and the `MusicControl.UploadMusicFileInfo` branch |
| The chunk framing and inner encryption | `devices/huawei/HuaweiPacket.java`, `serializeFileChunk` |
| The messages and tags | `devices/huawei/packets/FileUpload.java`, `devices/huawei/packets/MusicControl.java` |
| The request classes | `service/devices/huawei/requests/SendFileUploadInfo.java`, `SendFileUploadHash.java`, `SendFileUploadAck.java`, `SendFileUploadChunk.java`, `SendFileUploadComplete.java`, `SendUploadMusicFileInfoResponse.java` |
| The watch-side metadata handler | `service/devices/huawei/HuaweiMusicManager.java`, `uploadMusicInfo` |

## Gate

- Service `0x25` (`MusicControl.id`) must advertise command `0x04`:
  `HuaweiState.supportsMusicUploading()` returns `supportsCommandForService(0x25, 0x04)`.
- The file type is `FileUpload.Filetype.music = 2`.
- Gadgetbridge validates the file extension against the `25/04` format bitmap and checks the
  channel count against the per-format restriction before it opens the upload
  (`HuaweiInstallHandler.checkMediaCompatibility`). An unsupported extension never reaches the
  watch.
- The desktop adds a size check Gadgetbridge does not have: it refuses a file larger than the
  reported music free space (`25/04` tag `02`) or a watch already at `maxMusicCount`. Tag `02` is
  **megabytes**: Gadgetbridge prints it with `music_huawei_device_info`, "Watch storage: %2$d MB"
  (`app/src/main/res/values/strings.xml`), and stores it as an `int`
  (`HuaweiMusicUtils.MusicCapabilities.availableSpace`). Compare against
  `availableSpace * 1024 * 1024` bytes, never against the raw value as bytes.

## Sequence

The watch drives every step after the file announcement. Steps 2–8 are asynchronous: the host
answers whatever request arrives next. `25/09` is expected after the completion in practice (see
"Track metadata"), and the sources allow it at any point.

| # | Direction | Message | Tags / payload |
|---|---|---|---|
| 1 | host → watch | `28/02` file info | `01` file name (UTF-8), `02` file size (u32 BE), `03` file type (`02`) |
| 1 | watch → host | `28/02` result | `7f` result code (`0x000186a0` = OK) |
| 2 | watch → host | `28/03` file id request | `01` file id (one byte) |
| 2 | host → watch | `28/03` file hash | `01` file id, `03` SHA-256 (32 bytes) |
| 3 | watch → host | `28/04` upload consult | `01` file id, `02` protocol version, `03` app wait time, `04` bitmap enable, `05` unit size, `06` max apply data size, `07` interval, `08` received file size, `09` no-encrypt (optional) |
| 3 | host → watch | `28/04` consult ack | `7f` `0x000186a0`, `01` file id, and `09` = `01` only when the watch's `09` was `1` |
| 4 | watch → host | `28/05` next chunk | `02` bytes uploaded (u32 BE), `03` next chunk size (u32 BE) |
| 4 | host → watch | `28/06` chunk | raw payload, see below; one message per sub-packet |
| 5 | watch → host | `28/07` completion request | empty TLV |
| 5 | host → watch | `28/07` completion ack | `7f` `0x000186a0`, `01` file id |
| 6 | watch → host | `25/09` metadata request | `01` song index (u16 BE), `02` file name (UTF-8) |
| 6 | host → watch | `25/09` metadata response | `01` song index, `03` title (UTF-8), `04` artist (UTF-8) |
| 7 | watch → host | `28/08` device error | `01` file id, `7f` error code |

Steps 4 repeats until the watch's `02` offset reaches the file size. The host never sends `28/05`;
the watch asks for every range. The host keeps the connection open after the `28/07` ack for
`25/09`, which is step 6 and normally the last exchange of the session.

### 1. File info (`28/02`)

`FileUpload.FileInfoSend.Request` builds `01` file name, `02` file size and `03` file type.
Music sets only these three tags; the `08`–`0c` source/destination package and fingerprint fields
belong to watchface and app uploads. `SendFileUploadInfo.createRequest` sends the selected file's
display name (including its extension), its byte length and `Filetype.music`.

`AsynchronousResponse.handleFileUpload` checks `FileInfoSend.Response.result` (`7f`). Any value
other than `100000` is reported to the caller and the upload is dropped; the host sends nothing
else.

### 2. File id and hash (`28/03`)

The watch sends `28/03` first with tag `01` = the file id it assigned.
`FileHashSend.Response.parseTlv` reads that byte, and the host stores it as the file id.
`SendFileUploadHash` then sends `28/03` with `01` = the same id and `03` = the file's SHA-256.

### 3. Upload consult (`28/04`)

`FileUpload.FileUploadConsultAck.Response.parseTlv` reads the parameters:

| Tag | Meaning |
|---|---|
| `01` | file id |
| `02` | protocol version string (Fit 4: `1.0.0`) |
| `03` | application wait time (Fit 4: `30`; unit undocumented, see "Cut-off and resume") |
| `04` | bitmap enable (Fit 4: `0`, so no bitmap/ack mode is offered) |
| `05` | unit size: the maximum bytes in one `28/06` sub-packet (Fit 4: `935`) |
| `06` | maximum apply data size: the maximum bytes one request may cover (Fit 4: `7480` = 8 × 935 = what its `28/05` asks for) |
| `07` | interval (Fit 4: `0`) |
| `08` | bytes the watch already has |
| `09` | no-encrypt flag; absent on older watches |

The host stores the parameters and `SendFileUploadAck` answers with `7f = 0x000186a0`,
`01` = the file id, and `09 = 01` when the watch's `09` was `1` (`FileUploadConsultAck.Request`).
Gadgetbridge's constructor parameter is named `fileType`, but the call site
(`AsynchronousResponse.handleFileUpload`) passes the file id, and the request writes tag `01`; the
wire field is the file id.

Gadgetbridge parses `06` and `07` but does not use them: it honours only the watch's
`28/05` chunk size and the consult's `unit_size`. It also ignores `08` (the bytes the watch already
has) and starts from the first chunk request. This port logs `08` on every connection and lets the
watch's first `28/05` offset decide where the next chunk starts ("Cut-off and resume").

### 4. Chunks (`28/05`, `28/06`)

`FileUpload.FileNextChunkParams` reads `02` = bytes uploaded and `03` = next chunk size.
`SendFileUploadChunk` takes that many bytes from the file, starting at the uploaded offset, and
calls `HuaweiPacket.serializeFileChunk(chunk, uploadPosition, unitSize, fileId, encrypted)`.

`28/06` is **not TLV**. Each sub-packet is:

```
byte 0        file id
byte 1        packet index, starting at 0 for every watch request
bytes 2..6    absolute upload offset, u32 big-endian
bytes 6..     file bytes
```

`serializeFileChunk` splits the requested range into
`ceil(nextChunkSize / unit_size)` sub-packets, increments the offset by each sub-packet's content
length, and starts the packet index at zero for every `28/05`. Each sub-packet is written as its own
frame batch, so the host sends one `28/06` message per sub-packet.

The inner payload is encrypted separately from the normal transaction envelope:
`encrypted = fileUploadParams.no_encrypt == 0 && paramsProvider.areTransactionsCrypted()`. When
encrypted, `HuaweiTLV.encryptRaw` wraps the raw chunk in the usual envelope tags (`7c = 01`,
`7d` = nonce, `7e` = ciphertext). The Fit 4's support type 4 always selects AES-GCM. When the watch
set `no_encrypt = 1`, the raw chunk goes out clear even though the session itself is encrypted.

### 5. Track metadata (`25/09`)

`MusicControl.UploadMusicFileInfo.UploadMusicFileInfoRequest` reads `01` = song index (u16) and
`02` = file name. `AsynchronousResponse` passes both to `HuaweiMusicManager.uploadMusicInfo`, which
replies only when the file name equals the selected file's name. The reply is
`UploadMusicFileInfoResponse`: `01` = the same song index, `03` = title, `04` = artist.

`MusicUtils.audioInfoFromUri` fills the metadata from Android's `MediaMetadataRetriever`; an empty
title becomes the file name without its extension and an empty artist becomes the localized
"unknown" string. Gadgetbridge refuses to start when either is empty
(`HuaweiInstallHandler.validateInstallation`).

There is no format, size or hash tag in `25/09`: format is the file extension checked against
`25/04`, size is `28/02` tag `02`, and the hash is `28/03` tag `03`.

#### When it arrives: after the completion

Observed live on 2026-11-23, the first complete upload (880,266 B, one 48.2 s connection):
`28/02` → `28/03` → `28/04` → chunk rounds → `28/07` in → `28/07` ack out → **the host closed the
connection right away**. No `25/09` was received at any point of that connection (`service=37
command=9`, decimal 37 = `0x25`, never appears). The following `fetch music` listed one track:
`file = <uuid>.mp3`, `title = <uuid>`, `artist = <unknown>`. The host had sent `sample-55s.mp3` in
`28/02`, so the watch renamed the file to its own UUID and filled the title with that name because
it never got ours.

That is consistent with the request coming **after** the completion, once the host had already
gone; it does not prove that the window is exactly there. The sources agree that a late request is
answerable:

- `AsynchronousResponse.handleFileUpload` (`AsynchronousResponse.java:466`) clears the **file
  upload** state on `28/07` (`setFileUploadInfo(null)`, `:539-556`), but
- `HuaweiMusicManager.currentMusicInfo` (`HuaweiMusicManager.java:49,57-59`) is only replaced by the
  next `addUploadMusic`, so `uploadMusicInfo` (`:61-74`) still has the title and artist;
- `handleMusicControls` (`AsynchronousResponse.java:279`) answers a `25/09` in its own branch
  (`:382-388`) and calls `uploadMusicInfo` for every request, whatever the file-upload state is.

Gadgetbridge's connection also stays open after the completion, so it answers a `25/09` that
arrives after `28/07`. Our host closed at once, which is why the track has no metadata. The upload
therefore keeps the connection open for `UPLOAD_METADATA_WAIT` (10 s) after its `28/07` ack, answers
`25/09` whenever it comes (before or after the completion), skips pushes, answers `01/10` through
the channel hook when the main-device experiment is on, and closes afterwards. If no `25/09`
arrives, the upload still finishes successfully with `metadata_sent: false`, and the CLI and the
desktop say the watch did not ask for the title and artist.

#### The file name in `28/02`, and Gadgetbridge's match

Gadgetbridge sends the **original display name** of the picked file in `28/02`
(`HuaweiFwHelper.parseAsMusic` sets `fileName = musicInfo.getFileName()` at
`HuaweiFwHelper.java:254`; `AudioInfo.fileName` is Android's `OpenableColumns.DISPLAY_NAME` read by
`MusicUtils.audioInfoFromUri`), and `currentMusicInfo.getFileName()` is the same string, so its
`uploadMusicInfo` name match compares the original name with the name in `25/09`. For watchfaces it
generates a random name (`getRandomName`), but music keeps the original name.

A watch that reports the UUID it stored (`fetch music`, 2026-11-23) would make that match fail:
Gadgetbridge logs "Upload file info does not exist." and never sends the metadata. It is not known
whether the `25/09` request carries the announced name or the stored UUID name, because the live run
received none. This host answers **either**: it has exactly one upload in flight (one file per
session, announced once per connection), so a `25/09` can only be about that file. The name from the
request is recorded (`watch_file_name` in the outcome, `watchFileName` in the desktop result) and
logged by length, never enforced. This is the one deliberate difference from Gadgetbridge, gated by
`Quirks::music_metadata_name_can_differ` so an unverified model keeps Gadgetbridge's strict match,
and it is what makes the Fit 4's rename harmless.

### 6. Completion (`28/07`)

When the watch has all bytes, it sends `28/07` (empty TLV). `AsynchronousResponse.handleFileUpload`
does not parse a status from it: it sends `FileUploadResult.Request` with `7f = 0x000186a0` and
`01` = file id, reports "upload complete", and clears the upload state. The watch's `28/07` is
therefore the success signal; the host's `28/07` is the acknowledgement.

The acknowledgement is not the end of the session: the watch asks for the track metadata next (see
"Track metadata"). Keep the connection open for it.

### 7. Failure (`28/08` and `28/02`)

- A failed `28/02` result (any `7f` other than `100000`) stops the upload before any bytes move.
- `28/08` carries `01` = file id and `7f` = error code. `HuaweiSupportProvider.onInstallApp` names
  three codes: `140004` (too many watchfaces or tracks installed), `140008` (file already exists)
  and `140009` (insufficient space). Every other code is reported with the generic upload error.

## Accepted audio formats

The capability bitmap in `25/04` tag `03` is decoded by `HuaweiMusicUtils.parseFormatBits`. It is
the same table as [`other.md`](other.md):

| Byte | Bits, low to high |
|---|---|
| 0 | `mp3`, `wav`, `aac`, `sbc`, `msbc`, `hwa`, `cvsd` |
| 1 | `pcm`, `ape`, `m4a`, `flac`, `opus`, `ogg`, `butt` |
| 2 | `amr`, `imy` |

Gadgetbridge stops reading the bitmap after the first byte whose bit 7 is clear
(`parseFormatBits`). It compares the lower-case file extension against that list and rejects the
file when the extension is absent. `25/0d` may additionally advertise per-format restrictions
(bitrate, sample rates, channels, encoding); `checkMediaCompatibility` checks only the channel
count and leaves the rest as TODOs.

## First live upload checklist

This is for the maintainer's first run with the device owner present. It is not part of the offline
gate.

- Unsolicited pushes (`37/01` and others) are expected during the transfer and are skipped without a reply (`fit4-observed.md`), unless the DataSync reply experiment answers the `37/01` copies (`../fit4-connection-flow.md`, "DataSync config reply experiment").

1. **Use a tiny MP3.** 4–6 seconds, mono, 48–64 kbps, so the file is roughly 24–48 KB. MP3 is bit 0
   of the format bitmap and is the most likely format to be advertised. Do not start with a
   multi-megabyte track.
2. **Watch for these messages, in order:**
   `28/02` out → `28/02` result → `28/03` file-id request in → `28/03` hash out → `28/04` consult
   in → `28/04` ack out → one or more `28/05` in / `28/06` out pairs → `28/07` in → `28/07` ack
   out → `25/09` metadata request in → `25/09` metadata out. A `28/08` at any point is a refusal.
   The metadata request is expected **after** the completion (2026-11-23: none arrived before the
   host closed); the host keeps the connection open for it for up to 10 s and closes afterwards.
3. **Success on the watch:** the Music app lists the track with the title and artist sent in
   `25/09`, the track count increases, and the uploaded file appears in the watch's storage list.
   The desktop shows "Uploaded … The watch stored …", and, when the watch asked, the name it stored
   the file under. A watch that never asks for `25/09` keeps its own name as the title; the desktop
   says so instead of claiming the title and artist were stored.
4. **Refusal:** a failed `28/02` result or a `28/08` code. `140004` = too many tracks/faces,
   `140008` = file already exists, `140009` = insufficient space. Any other `28/08` code is
   reported generically by the desktop; record it and stop.
5. **If the transfer stalls:** a genuine cut or a link drop ends the upload, and the Fit 4 does
   **not** keep a partial upload (`28/04` received `0` and the first `28/05` offset `0` on
   connections 2 and 3, 2026-11-23). A live upload therefore runs on **one connection**. The
   ~26 s cut that made files above ~450 KB fail was the missing `1a/05` account submission, fixed
   on 2026-11-23 (see "Cut-off and resume"); a full song now fits one connection.

### How large a file fits?

There is **no single-connection size limit** any more. The 880,266-byte live file uploaded
completely in one 48.2 s connection at 17.8 KB/s once every connection submitted the account
(2026-11-23). A 3 MB MP3 takes about 170 s at that rate and finishes in the same connection; the
limitations are the watch's free space (`25/04` tag `02`) and the format list, both checked before
the upload starts.

A lower-bitrate or shorter file still transfers faster, but it is no longer required for the file
to fit.

## Cut-off and resume

### Resolved 2026-11-23: the missing account submission was the cut

The cut below was real, but it was the watch's **account judgment**, not a firmware limit. With
`1a/05` submitted after capability discovery (now the default on every connection,
`HUAWEI_FIT_SUBMIT_ACCOUNT=0` turns it off), the same 880,266-byte file uploaded **completely in
one 48.2 s connection at 17.8 KB/s**, and the trace showed `gb-init step=1a/05 ok=true`. Gadgetbridge
sends that command on every connection (`HuaweiSupportProvider.initializeDynamicServices`); this
host sent it only in `pair`, which is why the watch treated the upload connection as an unverified
peer. `docs/fit4-observed.md` quirk 8 and
[`../fit4-connection-flow.md`](../fit4-connection-flow.md), "Account submission on every
connection", hold the evidence.

The sections below keep the measurements from the runs **without** the submission. They still
explain the plaintext burst, the timer and why the resume machinery exists; they are no longer a
size limit for live uploads. A genuine cut or link drop still ends an upload this way, and the
watch still restarts an upload from zero on a reconnect, so the live default stays one connection.

### Observed on 2026-11-22 (first live upload)

- The capability-read connection was opened, read and closed locally in ~2.6 s.
- The upload connection opened at t = 0; `28/02` went out at 0.3 s, then 63 rounds of `28/05` →
  8 × `28/06` (935 bytes per sub-packet, 7,480 bytes per round). The rate rose from 9 KB/s to
  ~18 KB/s.
- The last good `28/05` was at **26.0 s**. After the host sent the next eight chunks the watch sent
  **15 plaintext `28/06` frames, 6-byte payloads with a `7f` tag only**, and went silent. The link
  was not closed; the host's read timed out at 35.3 s, "after 471,240 of 880,266 bytes".

### The cut was a timer, about 26 s from connection open

Three upload runs of the same 880,266-byte file, each on a fresh connection (one with the phone's
Bluetooth off, so the phone is not the cause), stopped at the same *byte count*:

| Run | Cut at | Notes |
|---|---|---|
| 2026-11-22, phone Bluetooth on | 26.0 s, 471,240 B, 504 `28/06`, 510 encrypted host frames, 79 watch messages | not traced in detail |
| 2026-11-23, phone Bluetooth **off** | 25.3 s, same send mix | the phone is not the cause |
| 2026-11-23, diagnostics build | 25.27 s, `host_messages=507 watch_messages=70 chunk_messages=504 chunk_bytes=471240 code=Some(100004)` | consult: `unit_size=935 max_apply_data_size=7480 app_wait_time=30 bitmap_enable=0 interval=0 protocol_version=1.0.0` |
| 2026-11-23, arm 2 (10 s diagnostic idle) | **25.25 s**, 284,240 B, **304** `28/06`, `code=Some(100004)` | the idle ate 10 s, so 10 × 0.4 s rounds fewer |

63 requests × 8 sub-packets × 935 bytes = 471,240 bytes on the first three runs, and 304 chunks on
the run that idled 10 s. **Ten seconds of idle inside the same connection cost exactly ten seconds
of transfer**, so the limit is a **timer of about 26 s from connection open**, not a count of
requests, chunks or bytes. The identical counts of the first three runs came from the deterministic
9 → 18 KB/s rate ramp: same pace, same number of rounds before the same deadline.

The earlier candidates are settled:

- `28/04` tag `06` `max_apply_data_size` = `7480` = 8 × 935 is the **per-request** size, not a
  whole-upload budget; it cannot explain the cut.
- `28/04` tag `03` `app_wait_time` = `30`: in the sibling upload protocol (`0x1C`
  EphemerisFileUpload) the same position is called `timeOut`
  (`devices/huawei/packets/EphemerisFileUpload.java`), which suggests seconds and would be *longer*
  than the cut, so it is not the limit. Gadgetbridge stores and never uses it
  (`HuaweiEphemerisManager.UploadParameters`), as it ignores `28/04` tags `03`, `06` and `07`.
- `bitmap_enable` = `0`: the Fit 4 offers no bitmap/ack mode, so there is no missing-chunk
  retransmission negotiation to use, and ours is the same path Gadgetbridge takes.
- The timer was the same one `fetch` hit (`fit4-observed.md` quirk 8): reads and uploads both died
  about 26 s after the connection opened. The cause was the missing account submission (above), not
  any 28/04 field or a size ceiling; with `1a/05` the connection stays up and the file finishes.

### Arm 2: the diagnostic stall (`HUABRIDGE_UPLOAD_STALL_MS`), and what it proved

`HUABRIDGE_UPLOAD_STALL_MS=<milliseconds>` (or `UploadOptions::with_stall`) idles the connection
after the `28/04` ack and before the first chunk. It is diagnostic only, never a normal setting:

- read **once per upload**, capped at **20,000 ms**; unset, empty, non-numeric or `0` means off. The
  library reads it, so the CLI and the desktop get it without a flag. Nothing extra is sent while it
  waits, the overall upload deadline still bounds it, and every connection of a multi-connection
  upload stalls the same way;
- the consult line prints `stall_ms`, and a second debug line `idling before the first chunk` prints
  `connection`, `offset` and `stall_ms`;
- the 2026-11-23 run used `10000` and settled the question: the cut moved with the idle, so the
  limit is time. The knob stays for future timing experiments (for example, measuring whether the
  post-auth configure experiment below changes the deadline).

### The post-auth configure experiment (`HUAWEI_FIT_EXPERIMENT_CONFIGURE=1`) — tested, not the cause

Gadgetbridge sends `01/07` (product information), `01/05` (set time) and `01/08` (battery) right
after authentication, before capability discovery
(`HuaweiSupportProvider.initializeDeviceConfigure`); this host normally sends none of them. The user
approved one experiment on 2026-11-23 to see whether that missing step was why the watch ended the
session: with `HUAWEI_FIT_EXPERIMENT_CONFIGURE=1` the connection sends exactly those three in that
order, `01/05` built from the Mac's UTC time and zone offset exactly as `DeviceConfig.TimeRequest`
does. It is a **write to the watch's clock**, allowed only through
`huabridge_proto::policy::Experiment::CONFIGURE`; with the switch off, `01/05` stays on the deny-list
and no extra frame is sent.

The live run on 2026-11-23 kept the cut at about 26 s, so the step was not the cause; the missing
account submission was (above). The switch stays available and off. To replay it, run with
`HUABRIDGE_TRACE=1` and read, right after the authentication lines:
`configure step=01/07 ok=true`, `configure step=01/05 ok=true`, `configure step=01/08 ok=true`,
then the upload's `28/02` and the usual rounds. See
[`../fit4-connection-flow.md`](../fit4-connection-flow.md), "Post-auth configure experiment".

### The main-device declaration (`HUABRIDGE_EXPERIMENT_MAIN_DEVICE=1`) — tested, not the cause

The second approved experiment (2026-11-23) sends Gadgetbridge's `01/3f` reverse capabilities and
`01/3e` set-up device status with relationship `1` ("main device") after capability discovery and
before `28/02`. It was another candidate for the cut: the Fit 4 advertises the two gates (expanded
bits 182 and 109) and a multi-device watch may end a session whose host never declares itself. The
declaration and the follow-up exchange it triggers are allowed only through
`huabridge_proto::policy::Experiment::MAIN_DEVICE`; with the switch off nothing extra is sent.

The traced run (2026-11-23) answered `01/3f` but **never answered `01/3e`**: the declaration
is fire-and-forget, and 60 ms later the watch started treating the Mac as its phone (`37/01`, a
watch-initiated `01/10` phone-info request, `37/02`). That run was lost to the old step timeout, so
`01/3e` is now sent without waiting and `01/10` is answered from inside the upload loop. The
connection still ended at about 26 s, so the declaration was not the cause. Read
`main-device step=01/3f ok=true`, `main-device step=01/3e sent (no reply expected)` and
`phone-info answered tags=8` after the discovery lines, then `28/02`. See
[`../fit4-connection-flow.md`](../fit4-connection-flow.md), "Main-device declaration (experiment,
user-approved 2026-11-23)", and `docs/data/fit4-observed.md` quirk 11.

### The DataSync config reply (`HUABRIDGE_EXPERIMENT_DATASYNC_REPLY`) — tested, not the cause

The third approved experiment (2026-11-23) answers the watch's repeated `37/01` DataSync config
request instead of skipping it. The Fit 4 sends the same 214-byte copy three times about 5 s apart
and ended the connection about 11.5 s after the third (`fit4-observed.md` quirk 13). `=1` answers
only Gadgetbridge's `featureManager` case; `=ack` also sends the generic success acknowledgement to
an unknown package. The reply is allowed only through
`huabridge_proto::policy::Experiment::DATASYNC_REPLY`. The live `=ack` run sent the copies again and
still cut at about 26 s, so it was not the cause. Read
`datasync config src=… dst=… config_id=… action=… data_len=… copy=…` for each copy and
`datasync config answered src=… action=… mode=…` when one goes out; a `copy` that stops at 1 means
the watch accepted it.

### Observed on 2026-11-23 (resume build, same file, no account submission)

- Connection 1: `28/04` received `0`, first `28/05` offset `0`, 403,920 bytes before the 22 s host
  budget stopped it.
- Connection 2: `28/04` received **`0`** and first `28/05` offset **`0`**: the watch **restarted
  the upload from zero**. 344,080 bytes, then the budget stopped it. Connection 3: identical.
- No `140008` refusal of the second `28/02`, and no `28/06` burst (the host stopped first).
- **Conclusion: this watch never keeps a partial upload.** With the account submission the whole
  file fits one connection; resume cannot beat the watch restarting from zero.

### Live policy: one connection

Live uploads use `UploadOptions::new()`: `session_budget: None`, `max_connections: 1`, no pause.
The per-file overall deadline is 900 seconds (15 minutes); the 10-second wait for the next watch
message is separate.
The default stays one connection because the watch restarts an upload from zero on a reconnect, not
because of a size limit. The watch decides when the connection ends:

- `28/07` completes the upload;
- the plaintext `28/06` `7f` burst ends it immediately (the marker is recognised as soon as it
  arrives, not after the 10 s step timeout);
- silence until the step timeout fails the upload with the step and byte count.

When a genuine cut or link drop ends the single connection, the error says what happened, using the
measured rate and the measured connection time (not a constant):

> The watch ended the connection 26.1 s in, after 471,240 of 880,266 bytes (about 18 KB/s, 28/06
> error 0x…). If it keeps happening, check the link and the watch's free space.

The desktop shows the same text; the CLI prints it as the failure message. There is no size warning
any more: the old 450 KB estimate described the cut that the account submission removed.

### The resume machinery (kept for other watches)

The resume path stays, because another Huawei model may keep partial uploads, and the simulator can
model both behaviours. It is opt-in through `UploadOptions`:

1. Before answering a `28/05`, the upload checks the connection budget. When it is spent it stops
   answering, closes the link cleanly, waits and reconnects through the same connect path (same
   intent, no bind, and the one `1a/05` submission every connection sends).
2. A watch-to-host `28/06` is read as the cut-off marker (it has no other meaning in the documented
   sequence). Its `7f` code is logged at debug level and is added to the error text when the upload
   cannot continue.
3. On the new connection the host re-sends `28/02` with the **identical** name, size and hash, and
   then follows the watch:
   - `28/04` tag `08` (bytes already stored), the consult's `no_encrypt` and `unit_size`, and the
     first `28/05` offset are logged;
   - **the `28/05` offset is the only authority** for where the next chunk starts; the host never
     skips bytes on its own,
   - an offset below the best offset of an earlier connection means the watch restarted the
     upload. That is reported (`restarted` on progress and in the outcome) and is still answered
     normally, because it is what the watch asked for.
4. A refused second `28/02` stops with the code named: `140008` = a file with this name already
   exists, `140009` = insufficient space, `140004` = the watch is full. Nothing on the watch is
   deleted and no command outside `28/02`–`28/08` and `25/09` is sent.
5. A connection that stores no bytes is retried once, then the upload stops with "no bytes were
   stored on that connection" — never an endless reconnect loop. At most
   `MAX_UPLOAD_CONNECTIONS` (40) connections are opened, and the overall deadline stays 900 s.

The command set is unchanged: `huabridge_proto::policy` still allows exactly `28/02`–`28/08` and
`25/09` for `Intent::UploadMusic` (plus the `1a/05` account submission every authenticated intent
carries). A reconnect re-runs `28/02`, which was already allowed.

### Trace lines to look for

With `HUABRIDGE_TRACE=1` both front ends install the redacted trace and the `music_upload` debug
lines. A live upload of a file that fits prints, in order:

```
the watch reports the bytes it already stored  connection=1 received=0 no_encrypt=… unit_size=…
                                               max_apply_data_size=… app_wait_time=… interval=…
                                               bitmap_enable=… protocol_version=… stall_ms=0
the watch asked for its first chunk            connection=1 offset=0
… (chunk rounds; the watch now decides when the connection ends)
the watch sent its 28/06 cut-off marker        connection=1 sent=… elapsed_s=… host_messages=…
                                               watch_messages=… chunk_messages=… chunk_bytes=… code=Some(…)
the watch ended the upload connection          connection=1 stored=… elapsed_s=… host_messages=…
                                               watch_messages=… chunk_messages=… chunk_bytes=… code=Some(…)
```

A file that fits ends without either of the last two lines. When `HUABRIDGE_UPLOAD_STALL_MS` is
set, `idling before the first chunk  connection=1 offset=… stall_ms=…` appears between the first two
lines. A resumed upload (only with explicit resume options) also prints
`reconnecting to resume the upload` and a second set of `received=`/`offset=` lines; see
`git show 19bf4f3` for that trace. The counters are per connection: on the Fit 4's cut the
handshake messages are not included, so 507 host messages = 504 chunks + `28/02` + `28/03` +
`28/04`, and the watch's 70 = 63 chunk requests + 4 upload replies + the three `37/01` pushes.

The metadata wait after the completion prints:

```
waiting for the track metadata request after completion  connection=1 wait_ms=10000 answered=true
the watch reports another name for the uploaded file     connection=1 announced_len=13 watch_len=41
```

`answered=false` is the 2026-11-23 case: the watch never asked, the upload still succeeded and the
outcome says `metadata_sent: false`. The second line appears only when the watch reports a name
other than the one announced (its UUID); lengths only, never the names.

### Timing the remaining bottleneck (`HUABRIDGE_UPLOAD_TIMING=1`)

The transfer's average rate alone cannot say where the time goes. This opt-in summary splits one
connection into measured buckets without changing any command, deadline, frame, size or retry
behaviour. It is diagnostic only, read once per upload, and only the literal value `1` turns it on.
There is no per-frame output and no query to the watch.

Run it with the bundled CLI (the `--device` address is still required for a live upload):

```sh
HUABRIDGE_UPLOAD_TIMING=1 \
  target/HuaBridge.app/Contents/MacOS/huabridge-fit music upload <file> \
  --device <ADDRESS> --confirm-upload
```

Timing-only output uses the dedicated `huabridge_upload_timing` tracing target. The CLI installs only
that target when `HUABRIDGE_UPLOAD_TIMING=1` is set alone, so the ordinary per-frame wire trace is
**not** enabled and does not perturb the stdio/IPC cost being measured. `HUABRIDGE_TRACE=1` stays a
separate switch for the sanitized wire tags; use it only when those tags are needed, and treat that
run as a different measurement because it adds per-frame debug output.

The session summary line is:

```
upload timing conn=1 outcome=complete data_ms=… rounds=… frames=… bytes=… rate_kib_s=…
chunk_send_total_ms=… chunk_send_max_ms=… gap_total_ms=… gap_max_ms=… gaps=…
final_wait_ms=… local_residual_ms=… unit_size=… req_bytes_min=… req_bytes_max=…
```

| Field | Boundary and meaning |
|---|---|
| `data_ms` | First `28/05` received to the watch's `28/07` received. Setup (`28/02`–`28/04`), the diagnostic stall, the `28/07` ack and the `25/09` wait are outside. On a failure it runs to the failure instead of the `28/07`. |
| `rounds` | `28/05` requests in the data phase. |
| `frames` / `bytes` | `28/06` messages and the file bytes they carried (the 6-byte chunk header and envelope excluded). |
| `rate_kib_s` | `bytes` over `data_ms`, in binary kibibytes per second. It is a data-phase rate, not the old end-to-end connection average. |
| `chunk_send_total_ms` / `chunk_send_max_ms` | Time inside the Rust `channel.send` await for **`28/06` frames only**: seal, framing, helper write result and stdio. This is the Rust-observed chunk write cost, not the radio time. |
| `gap_total_ms` / `gap_max_ms` / `gaps` | Sum and maximum of the tail from the last `28/06` completion of one round to the next `28/05`, plus the count of those intermediate tails. It includes receive, decode and dispatch, so it is **not** proof of watch processing time. |
| `final_wait_ms` | Last `28/06` completion to the `28/07` receipt. The final wait is separate from the intermediate tails. `none` means the completion never arrived. |
| `local_residual_ms` | `data_ms − chunk_send_total − gap_total − final_wait`: parse, chunk slicing, scheduling and the parts of dispatch outside the send await. It is labelled as a residual because it is measured by subtraction. |
| `unit_size` / `req_bytes_min` / `req_bytes_max` | The consult's `unit_size` and the smallest/largest `28/05` request seen. These are observed per run; the Fit 4's historical 935-byte unit and 7,480-byte request are not assumed. |

On the macOS helper the same switch also adds an optional `timing` object to a **successful**
`write` result: `{"command_us":…,"fragment_us":…,"fragments":…}`. It is additive within helper
protocol version 1; a client ignores unknown fields, and a helper that does not measure writes omits
the object entirely (the simulator and an older helper are unchanged). At close the client logs one
all-write transport line on the same dedicated target:

```
write timing helper_samples=… helper_command_total_ms=… helper_command_max_ms=…
helper_fragment_total_ms=… helper_fragments=… rust_writes=… rust_ok=… rust_failed=…
rust_ok_await_total_ms=… rust_ok_await_max_ms=…
```

- The helper and the Rust transport both cover **all successful writes on the connection**: auth,
  capability/upload setup, every `28/06` frame and the metadata exchange. This is deliberately not
  the `28/06`-only scope of `chunk_send_total_ms`.
- `helper_samples` counts successful writes that carried a timing object. `rust_writes` counts every
  `Transport::write` attempt; `rust_ok` and `rust_failed` split successes from failures/timeouts.
  `rust_ok_await_total_ms` sums only successes, so it is the value comparable with
  `helper_command_total_ms`. If `helper_samples < rust_ok`, some successful writes lacked timing
  (for example an older helper). A helper success that arrives after the host's write deadline can
  make `helper_samples > rust_ok`. If the counts differ in either direction, the run had a skip,
  timeout or desync and the totals are only partial.
- `helper_command_total_ms`/`max` run from the helper engine accepting the write to its completion,
  including its queue. `helper_fragment_total_ms` is the first-RFCOMM-fragment-to-last-completion
  time nested inside that command time; `helper_fragments` counts those fragments. The callback
  proves IOBluetooth accepted the fragments, not that the watch received them over the air.
- The helper summary is per helper process, which is per connection. Compare durations, never
  absolute timestamps from the two processes.

**What stays unmeasured.** The helper's stdin-arrival-to-dispatch wait has no timestamp (the
mailbox stores lines only). The difference between `rust_ok_await_total_ms` and
`helper_command_total_ms` is one matched all-write lump containing Rust seal/framing, the stdio pipes
and helper scheduling; it is not a `28/06`-only number. There is no chunk-only helper attribution in
this patch, so **do not subtract `chunk_send_total_ms` from any helper total**. The
`gap_total_ms`/`final_wait_ms` tails include host receive and dispatch, so they do not isolate watch
processing.

**How to read it.** Start with the data phase, then use the all-write line for the IPC/helper share:

- `chunk_send_total_ms` dominates the data phase → the `28/06` write awaits are the limit. Then check
  whether `rust_ok_await_total_ms` is close to `helper_command_total_ms` (helper/IPC accounts for the
  writes) and whether `helper_fragment_total_ms` is close to `helper_command_total_ms` (RFCOMM
  fragment completion dominates the helper writes). These are all-write comparisons; use the
  `helper_samples`/`rust_ok` counts before trusting them.
- `gap_total_ms`/`final_wait_ms` dominate → the watch's next-request wait dominates; this is still
  measured at the host and includes receive/dispatch, so it does not isolate watch processing.
- Large `local_residual_ms` → local parse/slicing/scheduling.
- Attribution of the helper times to `28/06` alone would need a chunk-write marker in the transport;
  that is the next experiment if the all-write comparison shows helper/IPC dominates.

Nothing here adds a command, a retry, a wait or a byte, and normal runs print nothing new. The
2026-11-23 `17.8 KiB/s` connection average is an end-to-end baseline and is not comparable with
`rate_kib_s`; the later 71.0 KB/s running average was observed after the event-driven helper removed
the 20/50 ms polling and is not a phase measurement either. An offline run against the simulator
validates this plumbing only: its numbers are not Bluetooth throughput.

The live benchmark stays a separate, explicitly approved run with the same file used for the first
measurement; it is not part of the offline gate. Record both lines (`upload timing` and, when the Swift helper is
bundled, `write timing`) before deciding the next experiment. The reproducible helper-boundary A/B
procedure and its sanitized metric sheet are in
[`../music-verification.md`](../music-verification.md).

### no_encrypt and speed

`28/04` carries `09 no_encrypt`. The host holds it as `UploadParams::no_encrypt` (a boolean: tag
`09 = 1`), answers `28/04` with `09 = 01` only when the watch set it
(`consult_ack_request`), and seals `28/06` chunks only when it is false — the same rule as
Gadgetbridge's `SendFileUploadAck(…, no_encrypt, …)` and
`isEncrypted = getEncrypt() && areTransactionsCrypted()` (`getEncrypt()` is `no_encrypt == 0`).
The live watch's value was not visible in the redacted trace; the new debug field prints it. If it
sends `no_encrypt = 1` while the host still encrypts, or the reverse, the log will show it before
any code change.

### Gadgetbridge, for comparison

`HuaweiUploadManager.FileUploadInfo` keeps only the current offset and chunk size, and
`setUploadData` resets both. `SendFileUploadInfo` carries only name, size and type — no offset or
upload id — so a resume can only mean re-sending the identical `28/02`.
`FileUpload.FileUploadConsultAck.Response` parses `08 received_file_size` and
`AsynchronousResponse.handleFileUpload` stores the whole params object, but nothing reads the
field; `28/05`'s `02` sets `currentUploadPosition`, so a watch that reported a partial file would
already be continued correctly. `SendFileUploadHash` always hashes the whole file.

## Open points

These are gaps in the sources, not guessed behaviour:

- **One successful live upload (2026-11-23).** The 880,266-byte file completed in one 48.2 s
  connection once every connection submitted the account. The handshake, chunks and the plaintext
  cut-off are traced; the Fit 4's `max_apply_data_size` = `7480`, `interval` = `0`,
  `app_wait_time` = `30`, `bitmap_enable` = `0` and `protocol_version` = `1.0.0` are observed, but
  the units and the meaning of `app_wait_time` are not. Hash/size-mismatch codes are still unknown.
- **The old cut was the missing account submission.** A 10 s idle inside a connection without
  `1a/05` cost 10 s of transfer, so it looked like a timer (`28/04` fields were ruled out); the
  fix is the submission every connection now sends (see "Cut-off and resume" and
  `fit4-observed.md` quirk 8). The four experiments approved on 2026-11-23 were tested and none was
  the cause.
- **No alternative host→watch bulk path exists in the sources.** Every Gadgetbridge upload uses
  `28` on the main RFCOMM socket: watchfaces, apps and background images (`onInstallApp`,
  `HuaweiSupportProvider.java`), and P2P map files, which announce over P2P `34` and then transfer
  with `28` (`HuaweiP2PMapkitService.uploadMapToDevice`). The dual channel `01/3C` cannot carry it
  (`alwaysMainChannelServices = {0x28, 0x2C}`, `DeviceConfig.java`; `HuaweiDualChannelHelper
  .useExtraChannel`). The only other bulk services are `0x1C` EphemerisFileUpload (GNSS files) and
  `0x09` OTA (firmware), neither of which is a music path and neither of which this build may send.
- **`bitmap_enable` = 0** means the Fit 4 does not offer the bitmap/ack window that OTA uses
  (`HuaweiOTAManager.decodeBitmap`, `serializeOTAChunk(..., bitmap)`), so there is no missing-chunk
  retransmission to negotiate.
- **Hash mismatch has no named error code.** Gadgetbridge compares nothing after the transfer; it
  only reacts to `28/08`. A watch that rejects a bad hash reports some `28/08` code, but the code
  is not documented.
- **`max_apply_data_size`, `app_wait_time` and `interval` are parsed and ignored** by Gadgetbridge
  (and by this port). The Fit 4 values are recorded above.
- **`received_file_size` is logged but never trusted over `28/05`**: the chunk request is the only
  authority for the offset. The Fit 4 always reported `0` (2026-11-23), so it never resumes.
- **The metadata request comes after the completion on the Fit 4** (2026-11-23: none arrived
  before or during the transfer, and the host closed too early to see it afterwards). The sources
  allow it at any point (`AsynchronousResponse` is asynchronous), so the host answers a `25/09`
  whenever it comes and waits `UPLOAD_METADATA_WAIT` (10 s) after the `28/07` ack. Whether the live
  `25/09` carries the announced name or the stored UUID name is **not observed**; the host answers
  both, because only one upload is ever in flight.
- **Title/artist extraction is Android-specific** (`MediaMetadataRetriever`). The desktop passes
  the values the user confirms, defaulting to the file stem and "Unknown artist".

## In this repository

- `apps/desktop/src-tauri/src/providers/` holds the Pocket Casts client, the consent/token store,
  the download guard and the demo fixtures. `upload_provider_episode` ends in the same
  `perform_music_upload` body as `upload_music`; see [`../desktop-music-sources.md`](../desktop-music-sources.md),
  "Pocket Casts (proof of concept)".
- `crates/huabridge-proto/src/codec/music_upload.rs`: builders and parsers for every tag above.
- `crates/huabridge-session/src/music_upload.rs`: the watch-driven loop, the one-connection live
  default and the opt-in resume path (`UploadSessions`, `UploadOptions`), the shared pre-upload
  check (`upload_problem` over `UploadCapabilities`), the cut-off diagnostics (`UploadStep`,
  `TransferProgress`, `UploadCutStatus`, `UploadProgress.connection`/`elapsed`, the per-connection
  `ConnectionTally`), the diagnostic `HUABRIDGE_UPLOAD_STALL_MS` idle
  (`UploadOptions::with_stall`, capped at `MAX_UPLOAD_STALL`), the opt-in bounded timing summary
  (`HUABRIDGE_UPLOAD_TIMING=1`, "Timing the remaining bottleneck") and the post-completion metadata
  wait (`UPLOAD_METADATA_WAIT`, `UploadOptions::with_metadata_wait`, `MusicUploadOutcome.metadata_sent`
  and `watch_file_name`).
- `apps/cli/src/commands.rs`: `huabridge-fit music upload <file> --confirm-upload`, which reads the
  music capabilities live, applies the shared check and prints step, bytes and KB/s.
- `crates/huabridge-proto/src/policy.rs`: `Intent::UploadMusic`, which allows exactly the commands in
  the table and nothing else. Every `fetch` intent still refuses them. Deletion uses the separate
  `Intent::MusicManage` (`25/08` only; [`other.md`](other.md), "Music operations").
- `crates/huabridge-sim/src/areas/other.rs`: the virtual watch's independent responder; it stores the
  bytes it receives and exposes them through `SimWatch::uploaded_music`. `UploadCutoff` ends a
  connection with the plaintext `28/06` `7f` burst, and `UploadResume` (`Continue`/`Restart`/
  `Refuse`) over an `UploadCarry` decides what the next connection reports for `28/04` tag `08`.
  `MusicMetadataTiming` puts the `25/09` request after the completion (the observed default), before
  the consult, or never, and `MusicStoredName` makes it report the announced name or the watch's own
  UUID; `UploadedMusic` records the name it asked about and the metadata it got, or the defaults it
  kept when none arrived.
- `apps/desktop/src-tauri`: the `upload_music` command, its progress event (bytes, total, elapsed),
  the `metadataSent`/`watchFileName` fields of its result and the Diagnostics trace lines it pushes
  to the same ring a sync uses. The upload never opens a second connection afterwards; the Music
  screen reports that the list predates the file until a later successful music read, and points to
  the top bar's `Sync now`, whose standard areas include music (see [`other.md`](other.md)).
  [`../desktop-music-sources.md`](../desktop-music-sources.md) covers the screen's tabs, provider
  registry, compatibility check, sequential transfer queue and current transfer estimate. The
  17.8 KiB/s connection average above predates the event-driven macOS helper.
