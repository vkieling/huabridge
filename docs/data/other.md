# Alarms, watchfaces, apps, music, contacts

Read-only requests from services `08`, `27`, `2A`, `25` and `03`. No settings are written.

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

The write path (one uploaded file, `28/02`–`28/08` and `25/09`) is in
[music-upload.md](music-upload.md).

## Contacts — `03`

Only the capacity is readable: `03/02` (request `01`, `02` empty) → `01` = max contact count.
Rendering contacts (`03/01`) is a write path in Gadgetbridge and is not implemented.
