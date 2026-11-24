# Alarms, watchfaces, apps, music, contacts, DataSync config

Read requests from services `08`, `27`, `2A`, `25` and `03`. No settings are written. The one
write in this page is the music delete (`25/08`), a separate intent
([`Music operations`](#music-operations--2508)).

## Alarms — `08`

Event alarms (`08/03`, request empty `01`):

```json
[
  { "index": 0, "enabled": true, "hour": 7, "minute": 30, "repeat": 31, "name": "Wake" }
]
```

`05` packs hour and minute as one u16 (`hour << 8 | minute`); `06` is the repeat bitmask.
Smart alarm (`08/04`, request empty `01`): `81 { 82 { 04 enabled, 05 time, 06 repeat,
07 aheadMinutes } }`. Gadgetbridge allows both requests to fail without aborting its init; the
CLI reports the failure per sub-read.

## Watchfaces — `27`

- `27/01`: parameters `{ maxVersion, width, height, fileType, sort, otherVersions }`.
- `27/02`: installed faces; request `01` empty and `06 = 3` (overseas non-test).
  Each `82` has `03` fileName, `04` version, `05` type flags, `07` expanded type.
  Type bits: 0 current, 1 factory, 3 editable, 4 video, 5 photo, 6 trial, 7 kaleidoscope.
- `27/06`: display names; request `01 = 1`, `82 { 83 { 04 fileName } … }` → `82 { 83 { 04, 05 } }`.

Names are only requested when faces were listed. Listing watchfaces is not the same as reading
the active one; the `current` flag identifies it.

## Apps — `2A`

- `2A/06`: parameters (`81 { 82 { 03 type, 04 osApiLevel, 05 osVersion, 06 screenShape,
  07 width, 08 height, 09 buildLevel, 0A buildType } }`).
- `2A/03`: installed apps (`81 { 82… { 03 package, 04 version, 05 size, 06 name, 07 installTime,
  09 versionCode, 0D packageType } }`).

## Music — `25`

This is the music stored **on the watch**, not the phone's library or playback state.

- `25/04`: capabilities `{ frameCount, availableSpace, format bits, maxMusicCount,
  currentMusicCount }`. `availableSpace` is **megabytes, not bytes**: Gadgetbridge prints the raw
  `02` value with the `music_huawei_device_info` string, "Watch storage: %2$d MB"
  (`app/src/main/res/values/strings.xml`), and keeps it as an `int`
  (`HuaweiMusicUtils.MusicCapabilities.availableSpace`). A realistic Fit 4 value is four digits.
  Format bits follow Gadgetbridge `HuaweiMusicUtils.parseFormatBits`: byte 0
  is `mp3, wav, aac, sbc, msbc, hwa, cvsd`, byte 1 is `pcm, ape, m4a, flac, opus, ogg, butt`, and
  byte 2 is `amr, imy`; parsing stops after the first byte whose high bit is clear.
- `25/05`: paged track list. Request `01 = startFrame u16`, `04 = endIndex u16` (initially
  65535; after a two-item reply, the second item's index). Response `82 { 83 { 04 index,
  05 title, 06 artist, 07 file } }`. The loop runs `frameCount` times, capped at 250 when
  expanded bit 122 is set.
- `25/06`: playlists `81 { 82 { 03 id, 04 name, 05 frameCount } }`. Playlist membership
  (`25/07`) is not fetched: Gadgetbridge syncs it for transfer, not for reading.

### Music operations — `25/08`

`25/08` is `MusicControl.MusicOperation`, the command behind Gadgetbridge's music-manager
actions. Only the two delete operations are implemented here; create (`0`), rename (`2`) and
add-to-playlist (`3`) stay unsent.

Request (Gadgetbridge `MusicControl.MusicOperation.Request`, `MusicControl.java:425-446`):

```
01  <operation>            u8
02  <playlist id>          u16 BE, operations 1–4 (0 = All songs)
03  <playlist name>        UTF-8, operations 0 and 2 only
04  <music ids>            consecutive u16 BE, operations 3 and 4 only
```

The music id is the `25/05` tag `04` track index: Gadgetbridge builds
`GBDeviceMusic(index, …)` from it (`MusicList.Response.parseTlv`) and sends `getId()` back in tag
`04` (`MusicManagerActivity.deleteMusicFromDevice`); it is not the row's position. The playlist id
is `25/06` tag `03`.

| Operation | Meaning | Tags | What it does |
|---|---|---|---|
| `1` | delete playlist | `01`, `02` | Removes the playlist only; its songs stay on the watch |
| `4` | delete songs | `01`, `02`, `04` | With playlist `0` (Gadgetbridge's local "All songs", `initPlaylists`) removes them from the watch |

Reply (`MusicControl.MusicOperation.Response`, `MusicControl.java:448-501`): `7f` result code,
`01` operation, `02` playlist id, `03` playlist name, `04` music ids as consecutive big-endian
`u16`. The success code is `0x000186A0` (100000), the one
`HuaweiMusicManager.onMusicOperationResponse` compares before it updates Gadgetbridge's local list
(operation `1` removes the playlist from `playlists`; operation `4` with id `0` removes the tracks
from `allMusic` and `musicList`).

Sources, all under `~/code/Gadgetbridge/app/src/main/java/nodomain/freeyourgadget/gadgetbridge/`:

| What | File and method |
|---|---|
| Request and reply tags | `devices/huawei/packets/MusicControl.java`, `MusicControl.MusicOperation` |
| The operation ids the UI sends | `activities/musicmanager/MusicManagerActivity.java`, `deletePlaylistFromDevice` (1) and `deleteMusicFromDevice` (4) |
| Request class | `service/devices/huawei/requests/SendMusicOperation.java` |
| Success handling and local update | `service/devices/huawei/HuaweiMusicManager.java`, `onMusicOperationResponse`; `deviceevents/GBDeviceMusicUpdate.java`; `MusicManagerActivity.musicOperationResponse` |
| The "All songs" pseudo-playlist | `MusicManagerActivity.initPlaylists` (`id = 0`) |

Only All-songs deletion is offered: the reader never fetches playlist membership (`25/07`), so the
screen cannot show which songs a non-zero playlist contains. Deleting a playlist keeps its songs,
which is what Gadgetbridge's operation `1` and its local update do.

Availability follows the same rule as Gadgetbridge's music-management screen: the music service
must advertise `25/04` (`HuaweiState.supportsMusicUploading()` =
`supportsCommandForService(0x25, 0x04)`) and the music info parameters must have been read
(`HuaweiCoordinator`); the desktop's cached music snapshot is that second half. Anything else is
refused as unsupported. `25/08` is **not** queried during capability discovery — the `01/03`
request for service `0x25` stays exactly Gadgetbridge's `02`, `04` and `0e` — so no additional
command is sent on any connection. The delete path is **verified live on the Fit 4 for its reply and
its list effect (2026-11-24)**: a one-song operation `4` was acknowledged with `7f` = 100000 and the
watch's track list lost exactly that song, while the playlists stayed unchanged. The on-watch Music
app after a delete was not observed, and the reply's echoed music-id value is not printed. No retry
is attempted; a refusal stops the batch. An earlier attempt the same day stopped at link open with
`transport timed out` and sent no frame; `fit4-observed.md` quirks 17 and 18 record both runs.
The CLI command and the desktop both call `huawei_session::music_manage::delete_music` on one
`MusicManage`-intent session. The redacted wire trace prints the sealed envelope's tags (`7c`, `7d`,
`7e`) and, next to it, the decrypted command's own tags and length: a one-song request is 11 bytes
with tags `01`, `02`, `04`, and its reply 17 bytes with tags `01`, `02`, `04`, `7f`. The session also
logs the operation, playlist id, music-id count and `7f` code. After a success code the client
compares a present `02`/`04` echo with the request; a different echo is a typed failure, while a
missing echo is accepted on the result code alone as Gadgetbridge does.

In the desktop app, music is one of the standard sync areas, so the top bar's `Sync now` and the
first sync after pairing read it along with device, activity, sleep, workouts and files. Asking for
a scoped sync still reads only the areas named (for example `music` alone); the Music screen itself
has no refresh action and points to the global `Sync now`. Reading changes nothing on the watch.
The snapshot's `readAt` is the cache document's write time with milliseconds, so a stale list
cannot claim it was read "just now" and two reads in one second stay distinguishable; a failed read
leaves the previous snapshot in place and the screen reports it as stale instead of empty. A
`skipped` music status is shown as unsupported (the watch does not advertise `0x25`) rather than
asking for another sync, and a local query reload failure is kept distinct from a failed watch read.
Only a successful music run may call the watch empty; a cache with no recorded successful run is
"no tracks in this snapshot". When `frameCount` exceeds the page cap (250 with expanded bit 122,
otherwise 2000), the list is a prefix and the view-model marks it `incomplete`, which the screen
calls "showing part of the library". Neither an upload nor a delete opens a second connection to
re-read the list: the screen says the list predates the file until a later successful music read
and points to the global `Sync now`. After a delete the screen removes the acknowledged rows from
its cached snapshot locally and keeps the same "changed after the last read" marker, so the next
`Sync now` is the authoritative read. That marker is
kept in the webview module's memory for this app session, keyed by the mode and watch (the demo
workspace in demo mode): it survives ordinary screen navigation but not a reload, and nothing about
the watch is written to persistent browser storage. It is cleared only by a later successful music
read with evidence strictly after the write; an old successful status row is never enough.

The write paths are one uploaded file (`28/02`–`28/08` and `25/09`, in
[music-upload.md](music-upload.md)) and deletion (`25/08`, above).

## Contacts — `03`

Only the capacity is readable: `03/02` (request `01`, `02` empty) → `01` = max contact count.
Rendering contacts (`03/01`) is a write path in Gadgetbridge and is not implemented.

## DataSync config — `37`

DataSync is the watch's package-addressed config channel. Only `37/01` `ConfigCommand` matters for
sessions: the Fit 4 sends it three times during a fetch or upload and cuts the connection when it
goes unanswered (`fit4-observed.md` quirk 13). Layout (`DataSync.ConfigCommand.Request`,
`devices/huawei/packets/DataSync.java`; parsed by `HuaweiDataSyncCommon.ConfigCommandData`):

```
01  <source package>        UTF-8       the package that sent the command
02  <destination package>   UTF-8       the package it is addressed to
83  {                                    config list
84    { 05 config id (4-byte BE int),     one config item
          06 action (1 byte),
          07 config data (bytes, length only is decoded),
          08 unknown (long) } … }
7f  <code u32>              success is 100000 (0x000186A0); absent also means success
```

- Gadgetbridge routes a watch `37/01` by **source package**
  (`AsynchronousResponse.handleDataSyncCommands` → `HuaweiDataSyncManager`): only a registered
  callback sees it, and an unregistered package gets no answer at all.
- Only `HuaweiDataSyncFeatureManager.onConfigCommand` replies: a `featureManager` source whose
  first item has action `2` gets `37/01` from `hw.unitedevice.configManager` to `featureManager`
  with config id `900100007`, action `2` and data `30 31`, followed by a features file upload over
  `28/02`. Every other callback (`sleep apnea`, `find device`, goals, ECG, emotion, …) records
  state and sends nothing.
- The DataSync reply convention is the generic one: same service/command, `7f` set to the result
  code (`DataSync.getError`). The host's generation of replies is the user-approved experiment in
  [`../fit4-connection-flow.md`](../fit4-connection-flow.md), "DataSync config reply experiment";
  the codec is `huawei_proto::codec::device::{parse_datasync_config,
  datasync_feature_reply_payload, datasync_config_ack_payload}`.
- The data bytes (`07`) are never decoded into a printable value. The trace line carries the
  package names (long hex runs masked as `<id>`), the config id, the action, the data length and a
  per-connection copy count:
  `datasync config src=… dst=… config_id=… action=… data_len=… copy=…`.
- The Fit 4's repeated 214-byte request comes from **`com.tencent.wechatrtos`** (the wear-OS WeChat
  app); the live trace named it with the experiment off. Answering it with the generic success
  acknowledgement (`HUAWEI_FIT_EXPERIMENT_DATASYNC_REPLY=ack`) did not stop the retries and did
  not change the cut (`fit4-observed.md` quirk 13), so it is not its cause: the missing `1a/05`
  account submission was (quirk 8). The reply experiment stays off.

