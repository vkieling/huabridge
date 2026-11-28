# Watchfaces — `27` reads, `28` install layout, and the fetch question

This page documents the installed-watchface family (`27`), the watchface file upload (`28` with file
type `1`), the `.hwt` package, and the one question the spike was asked: **can an installed face,
or its preview, be read back from the watch?** The answer is no with the documented protocol; the
evidence and the one plausible read-only experiment are below.

What this build does today: `fetch watchfaces` sends `27/01`, `27/02` and `27/06`, and the
`watchfaces activate|delete` commands send one `27/03` operation against the same list; both are
explicit user actions, and delete asks for a confirmation.
Installing a `.hwt` (`28` file type `1`) and the `27/05` upload confirmation are **not
implemented**: the `28` watchface upload stays on the policy deny-list, and the desktop screen
offers activate/delete but no install.

Sources, all under
`~/code/Gadgetbridge/app/src/main/java/nodomain/freeyourgadget/gadgetbridge/`:

| What | File and method |
|---|---|
| Packet ids and structs | `devices/huawei/packets/Watchface.java` (`WatchfaceParams`, `DeviceWatchInfo`, `InstalledWatchfaceInfo`, `WatchfaceOperation`, `WatchfaceConfirm`, `WatchfaceNameInfo`) |
| Packet factory | `devices/huawei/HuaweiPacket.java`, `Watchface.id` branch |
| Read requests | `service/devices/huawei/requests/GetWatchfaceParams.java`, `GetWatchfacesList.java`, `GetWatchfacesNames.java` |
| Activate/delete | `service/devices/huawei/requests/SendWatchfaceOperation.java`, `HuaweiWatchfaceManager.setWatchface`/`deleteWatchface` |
| Confirmation | `requests/SendWatchfaceConfirm.java`; `service/devices/huawei/AsynchronousResponse.java`, `handleWatchface` |
| `.hwt` parsing | `service/devices/huawei/HuaweiFwHelper.java`, `parseAsWatchFace` |
| Resolution and description | `service/devices/huawei/HuaweiWatchfaceManager.java`, `Resolution` and `WatchfaceDescription` |
| Upload state machine | `service/devices/huawei/AsynchronousResponse.java`, `handleFileUpload`; `devices/huawei/packets/FileUpload.java`; `service/devices/huawei/HuaweiUploadManager.java` |
| Install entry point | `service/devices/huawei/HuaweiSupportProvider.java`, `onInstallApp`; `devices/huawei/HuaweiInstallHandler.java` |

---

## 1. Read path (`27/01`, `27/02`, `27/06`)

All values are big-endian. TLV is `tag | length | value`; containers are ordinary TLV fields whose
value is itself TLV.

### 1.1 Parameters — `27/01`

Request (`Watchface.WatchfaceParams.Request`): empty tags, in this exact order:

```
01 00  02 00  03 00  04 00  05 00  0e 00  0f 00
```

Reply (`Watchface.WatchfaceParams.Response`):

| Tag | Type | Field |
|---|---|---|
| `01` | UTF-8 string | `maxVersion` (for example `2.10`) |
| `02` | u16 BE | screen width in pixels |
| `03` | u16 BE | screen height in pixels |
| `04` | u8 | supported file type (`1` = `.hwt`/watchface) |
| `05` | u8 | sort order |
| `06` | UTF-8 string | other supported versions (the Fit 4 cache uses a comma-separated list) |

A `7f` tag, when present, is the result code and must be `100000` (`0x000186A0`); the reader treats
a missing `7f` as success, like Gadgetbridge's TLV helpers.

### 1.2 Installed faces — `27/02`

Request (`Watchface.DeviceWatchInfo.Request`): empty `01`, and `06 = 3` ("overseas non-test"; `2`
is test, `1` presumably null):

```
01 00  06 01 03
```

Reply (`Watchface.DeviceWatchInfo.Response`):

```
81 {
  82 {
    03 <file name UTF-8>         required
    04 <version UTF-8>           required
    05 <type flags u8>           required
    07 <expanded type u8>        optional; a separate field, not a family flag
  }
  ... one 82 per face, in listing order ...
}
```

`03` is the watch's own file name. On a store unit it is usually a numeric id
(`1234567890`); on older files it may be a name with `.hwt`. `04` is the face version (`2.4.11`).
The watch's "active" face is **not** a separate command: bit 0 of `05` marks it. `07`
(`expandedType`) is optional and is **not** a family flag; the desktop previously read it as one,
which is why the spike found 17 faces mislabelled as factory faces. Use tag `05`.

### 1.3 Type flags — tag `05`

| Bit | Mask | Meaning | Gadgetbridge helper |
|---|---|---|---|
| 0 | `0x01` | current / active (the face the watch shows) | `isCurrent()` |
| 1 | `0x02` | factory preset (shipped with the watch) | `isFactory()` |
| 2 | `0x04` | unnamed in the sources ("???") | — |
| 3 | `0x08` | editable (customizable) | `isEditable()` |
| 4 | `0x10` | video face | `isVideo()` |
| 5 | `0x20` | photo face | `isPhoto()` |
| 6 | `0x40` | trial / tryout | `isTryout()` |
| 7 | `0x80` | kaleidoscope | `isKaleidoscope()` |

Examples: `0x2B` = current + factory + editable + photo; `0x22` = factory + photo; `0x04` = only
the unnamed bit. Bits are independent: a face may be both factory and photo.

### 1.4 Display names — `27/06`

Request (`Watchface.WatchfaceNameInfo.Request`): `01 = 1` and one `83 { 04 <file name> }` per listed
face, inside an `82` container. The container is sent even when the list is empty:

```
01 01 01
82 {
  83 { 04 <file name> }
  ...
}
```

Reply:

```
82 {
  83 {
    04 <file name UTF-8>
    05 <display name UTF-8>
  }
  ...
}
```

Gadgetbridge does not check a `7f` result here; a missing display name becomes the empty string.
The reader only asks when `27/02` listed at least one face.

### 1.5 Activate and delete — `27/03`

Request (`Watchface.WatchfaceOperation.Request`):

```
01 <watchface name UTF-8>    the part before "_" in Gadgetbridge's full name
02 <version UTF-8>           the part after "_"
03 <operation u8>            1 = activate, 2 = delete
```

Gadgetbridge's `HuaweiWatchfaceManager.getFullFileName` builds `name + "_" + version` from the
UUID of the listed face and its `27/02` version, then `WatchfaceOperation.Request` splits it again.
A face listed as file name `face002`, version `1.0` therefore sends:

```
01 07 66 61 63 65 30 30 32      "face002"
02 03 31 2e 30                 "1.0"
03 01 01                       operation 1 (activate); 02 deletes
```

`WatchfaceOperation.Response` has no `parseTlv` in Gadgetbridge: any TLV reply is accepted and the
manager re-reads `27/02` to see the effect. **The Fit 4 answered an activation with `7f = 0` on
2026-11-25 while the face really switched**; `100000` (`0x000186A0`) is the other acknowledgement
seen in this family. This build therefore accepts both `0` and `100000` (and a missing `7f`) as an
acknowledgement, but never trusts the code to decide the outcome: after **any** `27/03` reply it
re-reads `27/02` and `27/06` once on the same connection. Activation succeeded iff the target now
has the current bit; deletion succeeded iff the target is no longer listed. A non-success code with
the expected list change is reported as success; a success code without the change is a typed
"not applied" error that includes the code. The simulator can answer either code and can ack
without applying, which is how those paths are tested.

Gadgetbridge never protects factory faces in code: `deleteWatchface(uuid)` sends operation `2` for
whatever UUID the UI selected. This build applies the host rules before the request:

- a delete of a face with tag-`05` bit `0x02` (factory) is refused;
- a delete of the face with bit `0x01` (current/active) is refused; switch first;
- an activation of the already-active face is a refused no-op;
- a name that is not in the fresh `27/02`/`27/06` list is refused, and a display name shared by
  more than one face needs the file name.

Exactly one `27/03` is sent per command, with no retry and no second connection. The simulator
accepts the listed file name with or without its `.hwt` suffix and refuses an unknown name or a
factory delete independently of the host.

### 1.6 Confirmation — `27/05` (not `27/04`)

The install brief calls this "27/04", but the source id is **`0x05`**; there is no `27/04` message in
Gadgetbridge or `Watchface.java`. After a watchface upload, the watch sends `27/05`:

| Direction | Tags |
|---|---|
| watch → host | `01` name, `02` version, optional `03` report type |
| host → watch | `01` name, `02` version, `7f = 0x000186A0` |

`AsynchronousResponse.handleWatchface` replies with `SendWatchfaceConfirm` (built from the watch's
`fileName = name + "_" + version`), then immediately sends `27/03` operation `1` so the freshly
installed face becomes active. The confirm request is fire-and-forget (`addToResponse = false`).
This exchange is only needed for the phase-4 install path; a plain activate/delete does not use it.

### 1.7 Observed Fit 4 parameters (offline cache, 2026-11-25)

Read from the existing desktop cache document for the watchfaces area (read-only; no address, face
name or other personal data is repeated here):

| Field | Value |
|---|---|
| width | `408` |
| height | `480` |
| `maxVersion` | `2.10` |
| `otherVersions` | `2.1,2.2,2.3,2.4,2.5,2.6,2.7,2.8,2.9,2.10` (comma-separated) |
| `fileType` | `1` |
| `sort` | `0` |
| faces | `19` |

Flag statistics across the 19 faces (tag `05`):

| Flag | Faces |
|---|---|
| current / active | 1 |
| factory | 2 |
| editable | 2 |
| photo | 1 |
| video | 0 |
| trial | 0 |
| kaleidoscope | 0 |
| only the unnamed bit `0x04` | 16 |

Every face had a display name. The 16 `0x04` faces are why the family must come from tag `05`:
their `expandedType` is `0` or another small number, but they are neither factory nor editable by
the documented bits. The screen string for the resolution check is `height*width = 480*408`, which
is code **HWHD13** in the table below.

The simulator keeps its earlier synthetic `390 x 450` parameters (`450*390`, code `HNHD03`) because
`fixtures/sim/watchfaces.json` is a generated golden file; that is a simulator value, not a claim
about the Fit 4. The cache above is the device observation.

---

## 2. Install path — `28` file transfer with file type `1`

The transfer machinery is the same as the music upload in
[`music-upload.md`](music-upload.md) and `crates/huabridge-session/src/music_upload.rs`; only the file
type, the `28/02` tags, the payload and the post-transfer confirm/activate differ.

### 2.1 What is uploaded

The watch does **not** receive the `.hwt` ZIP. `HuaweiFwHelper.parseAsWatchFace` unpacks the outer
ZIP, reads `com.huawei.watchface`, and then:

- if that entry is itself a ZIP, reads `watchface.bin` from it;
- otherwise treats the entry as the raw `watchface.bin` (older packages).

The bytes sent as `28/06` chunks are those inner `watchface.bin` bytes. The name, size and SHA-256
in `28/02`/`28/03` describe that payload, not the `.hwt`.

### 2.2 Sequence

| # | Direction | Message | Tags / payload |
|---|---|---|---|
| 1 | host → watch | `28/02` file info | `01` file name, `02` file size u32 BE, `03 = 01`, `05` watchface name, `06` version |
| 1 | watch → host | `28/02` result | `7f = 0x000186A0` |
| 2 | watch → host | `28/03` file id request | `01` file id (one byte) |
| 2 | host → watch | `28/03` file hash | `01` file id, `03` SHA-256 of the payload |
| 3 | watch → host | `28/04` consult | `01` id, `02` protocol version, `03` wait, `04` bitmap, `05` unit size, `06` max apply size, `07` interval, `08` stored bytes, `09` no-encrypt optional |
| 3 | host → watch | `28/04` consult ack | `7f = 0x000186A0`, `01` id, `09 = 01` only when the watch set it |
| 4 | watch → host | `28/05` next chunk | `02` bytes uploaded u32 BE, `03` chunk size u32 BE |
| 4 | host → watch | `28/06` chunk | raw: `[file id u8][packet index u8][offset u32 BE][bytes]`; one frame per sub-packet |
| 5 | watch → host | `28/07` completion | empty TLV |
| 5 | host → watch | `28/07` ack | `7f = 0x000186A0`, `01` file id |
| 6 | watch → host | `27/05` confirm request | `01` name, `02` version, optional `03` report type |
| 6 | host → watch | `27/05` confirm | `01` name, `02` version, `7f = 0x000186A0` |
| 7 | host → watch | `27/03` activate | `01` name, `02` version, `03 = 01` |

`28/02` example for a generated name `123456789_1.0.0` and a payload of 0x0002A300 bytes:

```
01 0f 31 32 33 34 35 36 37 38 39 5f 31 2e 30 2e 30   "123456789_1.0.0"
02 04 00 02 a3 00                                   size, u32 BE
03 01 01                                            file type 1 = watchface
05 09 31 32 33 34 35 36 37 38 39                    "123456789"
06 05 31 2e 30 2e 30                                "1.0.0"
```

Gadgetbridge generates the outer name from `HuaweiWatchfaceManager.getRandomName`:
`%09d_1.0.0` with a random 0…999,999,999 number. The watch replaces/keeps its own name later; the
`27/02` listing is the authority for the stored name and version.

### 2.3 What differs from the music upload (`music_upload.rs`)

| | Music (`Intent::UploadMusic`) | Watchface (proposed `Intent::UploadWatchface`) |
|---|---|---|
| `28/02` tag `03` | `2` | `1` |
| `28/02` extra tags | none | `05` watchface name, `06` version |
| Announced name | original file name | random `%09d_1.0.0` |
| Payload | audio file bytes | inner `watchface.bin` bytes |
| Metadata exchange | `25/09` title/artist after completion; 10 s wait | none |
| Post-completion | close after the metadata wait | answer the watch's `27/05`, then send `27/03` activate |
| Pre-upload check | format bitmap from `25/04`, channel count, free space | `.hwt` structure, description `screen` code vs device `height*width`, watch full/space errors from the watch |
| Capability gate | service `0x25`, command `0x04` | service `0x28` advertised; `27/01`/`27/02` readable in practice |
| Encryption | per `28/04` tag `09` | same |
| Failure codes | `140004`, `140008`, `140009` | same (`HuaweiSupportProvider.onInstallApp` names them once for both) |

`28/06` encryption and framing, the consult fields, the one-connection live policy and the failure
handling are otherwise identical. Do not duplicate the loop: phase 4 should reuse the transfer
engine and parameterize the file type, the `28/02` tags and the completion hook.

### 2.4 `.hwt` package layout

Outer ZIP:

```
description.xml
preview/cover.jpg          (optional; used only by Gadgetbridge's installer UI)
preview/aod.jpg            (optional, community packages; not sent to the watch)
preview/icon_small.jpg     (optional, community packages)
com.huawei.watchface       (Huawei root: <HwTheme>)
com.honor.watchface        (Honor root: <HnTheme>)
```

`description.xml` fields read by `WatchfaceDescription` (first element with the name, trimmed,
missing = empty):

| Element | Use |
|---|---|
| root `HwTheme` / `HnTheme` | chooses `com.huawei.watchface` vs `com.honor.watchface`; also `isHonor` |
| `title` | installer name and required by the phase-4 check |
| `title-cn` | Chinese title |
| `author` | installer info |
| `designer` | designer |
| `screen` | resolution code, required for validation |
| `version` | face version, shown in the installer |
| `font`, `font-cn` | font metadata |

`com.huawei.watchface` is either a ZIP containing `watchface.bin` or the raw `watchface.bin`. The
binary layout below is from the community `hwt-gt2e` research (GT2e, 454×454); it is **not yet
verified on the Fit 4**:

```
0   2  u16le  version       1 = older analog, 2 = newer digital
2   2  u16le  xmllen        length of the layout/proto section
4   4  u32le  maplen        length of the image directory (FAT)
8   4  u32le  binlen        body bytes + 8
12  4  u32le  unknown       observed 0
16  xmllen   layout section (protobuf-like placement elements)
... maplen   FAT, 8 bytes per image: u32le offset, u32le size (size 0 = sentinel)
... 8        marker; not always 0x55×8 (Carrera/A.323 use 0x55×8, others differ)
... binlen-8 image body; each image has an 8-byte header and RLE BGRA pixels
```

Do not rely on the marker bytes; compute its position as `16 + xmllen + maplen`.

### 2.5 Resolution validation

`HuaweiInstallHandler.validateInstallation` (watchface branch) builds the device string as:

```
String.format(Locale.ROOT, "%d*%d", deviceState.getHeight(), deviceState.getWidth())
```

and compares it for equality with `Resolution.map[description.screen]`. The map is "height*width",
so the Fit 4's `408 x 480` cache means the string is `480*408`. Codes from
`HuaweiWatchfaceManager.Resolution`:

| Code | Resolution (H×W) | Code | Resolution (H×W) |
|---|---|---|---|
| `HWHD01` | 390×390 | `HWHD08` | 320×320 |
| `HWHD02` | 454×454 | `HWHD09` | 466×466 |
| `HWHD03` | 240×120 | `HWHD10` | 360×320 |
| `HWHD04` | 160×80 | `HWHD11` | 480×336 |
| `HWHD05` | 460×188 | `HWHD12` | 240×240 |
| `HWHD06` | 456×280 | `HWHD13` | **480×408** |
| `HWHD07` | 368×194 | `HWHD14` | 482×286 |
| `HNHD01` | 466×466 | `HNHD02` | 368×194 |
| `HNHD03` | 450×390 | `HNHD04` | 454×454 |
| `HNHD05` | 402×256 | `QXHD01` | 402×256 |
| `QXHD02` | 502×410 | | |

A face for the Fit 4 therefore needs `<screen>HWHD13</screen>` and the exported resolution
`408 x 480` (Theme Studio's tool page lists "408 x 480"; community reports say older Theme Studio
builds omitted it, so check the installed version). Gadgetbridge's UI also sets `installEnabled`
to `true` before the check and then shows an error, so a production client should reject the file
before it opens the Bluetooth connection.

### 2.6 Signing, verification and encryption

- There is **no signature field** in the `.hwt` outer ZIP, `description.xml`, or the documented
  `watchface.bin` header/FAT. Gadgetbridge never verifies a signature; it only sends the payload's
  SHA-256 in `28/03` (transfer integrity) and reacts to `28/08` error codes.
- `28/02`/`28/03` run inside the authenticated, encrypted Huawei session, so the watch knows which
  account is installing the file; that is authentication of the connection, not of the `.hwt`.
- Community `.hwt` files built or edited without Huawei signing are installed on Huawei/Honor
  watches, including Fit 3/Fit 4 threads, through Gadgetbridge or a modded Huawei Health app. No
  source documents a watch-side signature check for `28` type `1`.
- Some `.hwt` files are **encrypted** (author password; third-party extractors say they cannot
  decrypt them). That is resource encryption inside the package, not a signature, and Gadgetbridge
  does not decrypt it.
- Firmware risk is real and separate: Gadgetbridge issue #6199 and the Gadgetbridge Huawei page
  report that HarmonyOS 6.1+ no longer installs `.hwt` faces through the `28` path (the transfer
  appears to complete but the face never appears). The Fit 4's firmware level is not established
  here. Treat phase 4 as unverified until a live run on this exact watch.

**What editing could realistically mean.** Without a read path (next section), the only editable
artifact is a `.hwt` already on disk: replace or add images in `watchface.bin` and rebuild the FAT
and layout section (the `hwt-gt2e` approach), or author at `408 x 480` in Theme Studio/Facemaker and
export. The community tool is validated at 454×454 only; a Fit 4 face must be rebuilt at 480×408,
and an image above roughly 686 KB encoded has crashed a watch in the community report. This is
plausible but unvalidated on the Fit 4.

---

## 3. Can an installed face (binary or preview) be fetched from the watch?

**Answer: no documented command exists. The protocol is unknown, not merely unimplemented here.**

Evidence:

| Check | Finding |
|---|---|
| `Watchface.java` | Only ids `01`, `02`, `03`, `05`, `06`. `03` is activate/delete, `05` is confirm. No "get face", "get preview", "download", or "theme" command. |
| `HuaweiPacket.java` | The `0x27` branch decodes only `01`, `02`, `05`, `06`; `03` has no parsed response. No hidden download response. |
| Request classes | `GetWatchfaceParams`, `GetWatchfacesList`, `GetWatchfacesNames`, `SendWatchfaceOperation`, `SendWatchfaceConfirm` — reads stop at names. |
| `27/02` | Reports file name, version, flags only. No size, no URL, no blob. |
| `28` | `FileUpload` is host → watch only (`FileInfoSend`, `FileHashSend`, `FileUploadConsultAck`, chunks, result). Gadgetbridge has no watchface download over `28`. |
| `2C` | `FileDownloadService2C.FileType` has sleep, RRI, GPS, PDR, sequence, ECG; file ids `0x0e`–`0x18`. No watchface/theme type. `2C/07` is a **watch-initiated** incoming transfer (watch → host) that the host cannot request. |
| `0A` | `FileDownloadService0A` covers debug, sleep, GPS and RRI files. `0A/03` takes a file name, but the init types have no watchface type and Gadgetbridge never uses it for themes. |
| Preview | `preview/cover.jpg` is read only from the local `.hwt` in `HuaweiFwHelper`; there is no watch request for a preview. Huawei Health's "Mine" previews were downloaded/stored on the phone when the face was installed. |
| Other services | `0x2b` is Earphones, not themes. No service in Gadgetbridge's Huawei support exposes a watchface store read. |

Other open-source work checked:

| Project | What it covers | Watchface read? |
|---|---|---|
| `Silenttttttt/hwt-gt2e` | `.hwt`/`com.huawei.watchface` binary layout, building and replacing images, pushing via Gadgetbridge/ADB | No; local file only |
| `BlackHatDevX/Huawei-Watchface-Extractor-Python` | Extracts images from a local `.hwt`/`com.huawei.watchface` | No; local file only |
| `leeorichi/huawei-watch-face-maker` | Extracts local `.hwt` resources for Theme Studio | No |
| `zyv/huawei-lpv2` | Huawei BLE Link Protocol v2; services `01`, `02`, `07`, `0c` only | No |
| SBA Research "Reverse Engineering the Huawei Health Android App" (2019) | Generic Huawei Link Protocol v2, GT-era | No watchface read documented |
| Gadgetbridge issues/website | Install path and HarmonyOS 6.1 regression | No fetch/backup request |

The absence of a command in the reference implementation is strong evidence but not proof that the
firmware lacks an undocumented one. The one plausible read-only probe uses the **legacy debug-file
channel**, which is the only documented path that accepts an arbitrary file name (`0A/03`).

### 3.1 The single live experiment the coordinator could run later (do not run it now)

**Experiment: `0A` debug-file listing probe, one read-only connection.**

1. Add a diagnostic-only code path (not a normal CLI command) that authenticates, submits `1a/05`,
  then sends exactly one `0A/01` with an empty TLV payload — Gadgetbridge's
  `FileDownloadService0A.FileDownloadInit.DebugFilesRequest` — and closes. Do **not** send `0A/02`,
  `0A/03` or any block request on this first attempt.
2. Trace only the reply shape: service/command, whether `01` (a semicolon-separated name list) is
  present, the number of names, and each name's length. Do not print the names until the user has
  seen the count; names are watch data but not health data.
3. If and only if a returned name exactly matches an installed face's `27/02` `fileName` (or ends
  in `.hwt`), and the user approves the follow-up in the same session, send `0A/02` with an empty
  TLV (Gadgetbridge's debug parameters), then `0A/03 { 01 <name> }`; then
  `0A/04 { 01 <name>, 02 <offset>, 03 <size> }` and drain `0A/05` pushes until the reported length
  is reached; finish with `0A/06 { 06 true }`. Stop on any `7f` refusal and do not retry.
4. Expected negative result on current firmware: `0A/01` lists only debug/sleep artefacts, or
   refuses the empty debug init, and no watchface name appears. That confirms there is no
   documented read path and the answer to the user is **cannot fetch**.

Why not another command: `2C/01` needs a file type byte from a closed enum with no watchface value;
`2C/03` takes only a file id the watch assigned; `27/03` is a write; there is no `27/04`, `27/07` or
`27/08`. The `0A/03` info request is the only documented "give me a file by name" read, and only in
the legacy file service.

If the probe fails, editing can only start from a `.hwt` obtained outside the watch (store download,
community package, Theme Studio export). A factory face cannot be backed up from the watch with any
known command.

---

## 4. Phases 3 and 4

### Phase 3 — activate and delete user faces (implemented)

Goal: switch to, or remove, a face the user installed, with an explicit user action (delete keeps
its confirmation dialog), and never a factory face.

Policy (`crates/huabridge-proto/src/policy.rs`):

- `Intent::WatchfaceManage` is the only intent that opens `27/03`, in both directions, together
  with the `27/01`, `27/02` and `27/06` reads so the client can refresh before and after it.
  `27/03` is no longer in `DENIED`; every other intent's table omits it, so `Fetch`, `Pair`,
  `UploadMusic` and `MusicManage` still refuse it.
- The intent row cannot inspect the payload, so `policy::is_allowed_watchface_operation(intent,
  operation)` is the second gate: only `1` (activate) and `2` (delete) are values
  (`WATCHFACE_OPERATIONS`), every other byte is refused. No `28` row is added and `27/05` stays
  out; activation/delete is a separate connection from an install.

Code and UI:

- `crates/huabridge-session/src/watchface_manage.rs` reads the list, resolves the target by file name
  or unique display name, applies the host rules of §1.5, sends exactly one `27/03`, and re-reads
  `27/02`/`27/06` after any reply. The outcome is `{ operation, fileName, version, acknowledged,
  resultCode, activeAfter, faces, names }`; failures are typed (`FactoryProtected`,
  `CurrentFaceProtected`, `AlreadyActive`, `UnknownFace`, `AmbiguousFace`, `NotApplied { code,
  read }`, `RereadFailed`, …). `NotApplied` still carries the list the watch really has.
- CLI: `huabridge-fit watchfaces activate <name|filename>` and
  `huabridge-fit watchfaces delete <name|filename> --confirm`. The delete refuses to connect without
  `--confirm`; nothing is retried.
- Desktop: the Watchfaces screen has "Set as active" on every non-current face and "Delete" only
  on non-current, non-factory faces. "Set as active" starts immediately with the row showing
  "Switching…"; Delete goes through a Radix confirmation dialog whose copy says it cannot be
  undone there and needs Huawei Health to reinstall. The command holds the shell's one
  watch-operation lease, shows the existing top-bar busy status, writes the fresh list to the
  watchfaces cache in both the applied and not-applied cases, and refreshes the screen. An
  activation error is an inline, dismissible alert above the table; a delete error stays in its
  dialog.
- Simulator: `27/03` mutates its list, refuses a factory delete and an unknown name, accepts the
  listed file name with or without `.hwt`, and can answer `7f = 0`, a non-success code, or a code
  that disagrees with the applied state. It can also make the first post-operation `27/02`
  malformed for the re-read failure test.

Tests: policy allow/deny in `crates/huabridge-proto/src/policy.rs`, codec bytes in
`codec/watchface.rs`, session flows in
`crates/huabridge-session/tests/session2_watchface_manage.rs`, simulator behaviour in
`crates/huabridge-sim/tests/s2b_other.rs`, and the screen/dialog in
`apps/desktop/ui/src/screens/Watchfaces.test.tsx` and
`apps/desktop/ui/src/screens/watchfaces/WatchfaceManageDialog.test.tsx`.

Live validation runbook (user present, one attempt per change). The activation step was observed
on 2026-11-25: the watch switched and answered `7f = 0`; the store must therefore be judged by the
re-read, not by the code. The restore and delete steps are still open:

1. Read the list first (`fetch watchfaces`) and write down the active face's file name and one
   *user* face's file name. Do not choose a factory face and do not choose the active face.
2. Open one `watchfaces activate <user-face file name>` attempt, then `fetch watchfaces` and
   confirm the user face is active. One attempt only; no automatic retry. The observed reply was
   `7f = 0`, so also confirm the app reports success from the re-read.
3. Restore the previous active face with one `watchfaces activate <previous file name>` attempt
   and read the list again. A factory face is acceptable for this restore step because it is only
   being activated, not deleted.
4. If the user wants a deletion validated, use one `watchfaces delete <user-face> --confirm`
   attempt on a non-active user face, then read the list and confirm it is gone. Ask the user to
   confirm Huawei Health still reconnects; the face can only be reinstalled from Huawei Health or
   another installer.
5. Stop on any malformed reply or a re-read that shows no change. Report the operation, the code
   and the list before/after; never paste a face name into a commit or issue.

### Phase 4 — install a user `.hwt` (not implemented)

Goal: pick a local `.hwt`, validate it offline, upload its `watchface.bin`, answer the confirm and
optionally activate the new face.

Policy:

- New `Intent::UploadWatchface` with the `28/02`–`28/08` rows (host and watch) and `27/03`/`27/05`
  for the post-upload confirm/activate. No `25/09`, no `27/01`/`27/02` unless the flow re-reads the
  list after the upload. Keep `UploadMusic` unchanged.

Preflight (before any Bluetooth connection):

- Read the outer ZIP and `description.xml`. Validate the root (`HwTheme`/`HnTheme`), `title` and
  `screen`; require `Resolution.is_valid(screen, "<height>*<width>")` against the live `27/01`
  parameters, and a `com.huawei.watchface` entry that resolves to `watchface.bin`.
- Refuse a package whose inner payload is empty or whose name/version split is not exactly one
  underscore, and refuse anything larger than a conservative ceiling until the watch's space is
  known. Do not guess the image-format validity; the watch is the authority and returns `28/08`.
- Parsing needs a ZIP reader and a tiny XML reader. Neither `zip` nor an XML crate is currently a
  workspace dependency, so adding them requires coordinator approval. A hand-rolled ZIP reader is
  not recommended.

Upload:

- Reuse the music transfer engine with the file type, `28/02` `05`/`06` tags and completion hook
  parameterized. The payload is `watchface.bin`, the announced name is the generated
  `%09d_1.0.0`, and the hash is over the payload.
- After the watch's `28/07`, keep the connection open for the `27/05` request, reply with
  `7f = 100000`, then send `27/03` operation `1` as Gadgetbridge does. If no `27/05` arrives, do
  not fabricate one; report the upload as complete but not confirmed, and offer a phase-3
  activation on a later connection.
- One connection by default; the watch does not keep partial uploads. The `28/08` codes
  `140004` (full), `140008` (exists) and `140009` (space) are the named refusals.
- Desktop: file picker, preview from `preview/cover.jpg` if present, validation summary, explicit
  confirmation, then the same queue/progress surface as music. Read the watchfaces area after a
  successful install to show the new face.

Live validation (later, user present): start with a tiny community Fit 4 `.hwt` at `HWHD13`
(480×408), confirm the watch is on firmware that still accepts `.hwt`, and ask the user to confirm
Huawei Health still reconnects afterwards. Record the `28/02` result, consult fields, completion,
whether `27/05` arrived and the `27/02` list afterwards. No retry on a failure.

---

## 5. In this repository

- `crates/huabridge-proto/src/codec/watchface.rs`: `27/01`, `27/02`, `27/06` builders/parsers,
  `TYPE_FLAGS`, and the `27/03` `WatchfaceOperation` enum, request builder and reply parser.
- `crates/huabridge-session/src/areas/watchface.rs`: the read orchestration; parameter failure is
  non-fatal, the face list is required, names are best-effort.
- `crates/huabridge-session/src/watchface_manage.rs`: the activate/delete orchestration, host rules,
  list re-read and typed errors.
- `apps/cli/src/main.rs` / `commands.rs` / `backend.rs`: `watchfaces activate|delete` and the
  `WatchfaceManage` session opener.
- `apps/desktop/src-tauri/src/queries.rs`: maps a `27` read to `WatchfaceInfo`; the manage command
  reuses the same mapping for its post-operation list and writes it to the watchfaces cache.
- `apps/desktop/ui/src/screens/Watchfaces.tsx`: the list with the two actions; activation starts
  immediately and the delete confirmation is in `screens/watchfaces/WatchfaceManageDialog.tsx`.
- `crates/huabridge-sim/src/areas/other.rs`: independent `27/01`, `27/02`, `27/03` and `27/06`
  responders; `27/03` mutates the virtual watch's list, refuses a factory delete and an unknown
  name, and can be armed to refuse every operation.
- `crates/huabridge-proto/src/policy.rs`: `Intent::WatchfaceManage` opens `27/03` and the reads; the
  operation-level gate is `is_allowed_watchface_operation`. The upload rows exist only for
  `Intent::UploadMusic`.
