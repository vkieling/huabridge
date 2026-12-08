# File downloads — `0x2C` (new) and `0x0A` (old)

Implementation: `huabridge_proto::codec::file_transfer`, `huabridge_proto::parsers` and
`huabridge_session::areas::files`.

## Which files exist

| File | Type | Service | Trigger |
|---|---|---|---|
| `sequence_data` (sleep dictionary) | `0x16` + dict 700013 | `2C` | bit 143 |
| `sleep_state.bin` | `0x0E` | `2C` or `0A` | `07/16` TruSleep, no bit 143 |
| `sleep_data.bin` | `0x0F` | `2C` or `0A` | same; stored raw, not analysed |
| `rrisqi_data.bin` | `0x10` | `2C` or `0A` | `20/09` auto stress |
| `ecg_analysis_data.bin` | `0x18` | `2C` | bit 106 |
| `<n>_gps.bin` | `0x11` | `2C` or `0A` | workout `0E` flag |
| `<n>_pdr.bin` | `0x12` | `2C` | workout `0E` flag |

`01/31` (`settingRelated`) decides new vs old sync for TruSleep and RRI: bits `0x02` and `0x04`.
GPS uses bit `0x08`. ECG and `sequence_data` are always `2C`.

## When the area runs

The files area needs positive evidence of the new-sync service before it sends any request:
`0x2C` when it appears in the capability answer, or expanded bit 143 (dictionary sleep), which is
only ever delivered over `0x2C`. Otherwise the area is skipped by its capability gate
(`service 0x2c`), naming the missing service, instead of probing `2C/01` and waiting for an answer
that never comes. The Honor MagicWatch 2 is that case: it advertises `0x0A`, but `0x0A` only lists
commands `01`, `09` and `0A`, not the `02`–`06` download steps, and it advertises neither `0x2C`
nor bit 143. The old-sync path below stays the fallback inside an area that passed the gate (for
example, a watch whose `01/31` settings select old sync, or whose dictionary read is empty).

## New sync (`0x2C`)

| Step | Request | Response |
|---|---|---|
| Init `2C/01` | `01` name, `02` type, `05` start, `06` end, [`0C` dict id for `0x16`] | `01` name, `02` type, `03` fileId u8, `04` size u32 |
| Info `2C/03` | `01` fileId, empty `02–05` | `01` fileId, `02` timeout (s), `03` burst size, `04` max block size, `05` noEncrypt |
| Block `2C/04` | `01` fileId, `02` offset, `03` size, [`04` dict id for `0x16`] | **no direct reply** |
| Data push `2C/05` | — | raw body: `[fileId u8][offset u32][unknown u8][data…]`; may be a `7C 01 01` envelope |
| Complete `2C/06` | `01` fileId, `02` status (1 = OK) | no reply |

Notes:

- For `sequence_data` the block request must repeat the dictionary id (`04`), not just the init.
  Without it the Fit 4 sends nothing.
- The block request is sent with `send` (write-only). The watch answers with one or more `2C/05`
  pushes; every push restarts the inactivity timeout from `2C/03`. The CLI drains pushes until
  `min(remaining, maxBlockSize)` bytes arrived, then asks for the next block.
- A size of `0` means "no data"; a negative size (`0xFFFFFFFF`) is an error on the watch side.
- Every `2C` and `0A` reply may carry the unified `7F` result tag. A code other than
  `0x000186A0` (OK) rejects the request. `7F = 0x000186A4` means the watch ended the connection
  (`docs/data/fit4-observed.md` quirk 8): the request was never answered, so `fetch` reconnects and
  downloads the interrupted file again from the start. The CLI reports the rejection instead of a
  missing file id, which is what the live 2026-11-22 run showed for the `2C/01` inits after 27 s.
- `7F = 0x00023281` means the watch has no data for the requested file and window (observed for
  `sequence_data` with a 30-day window on 2026-11-22). The CLI keeps the rejection text in `sleep`
  and runs the legacy `sleep_state.bin` fallback exactly as for an empty transfer; any other
  non-session rejection of the dictionary init does the same. A session refusal
  (`0x000186A4`) stays a reconnect, never a fallback.
- A `0A/04` block request is acknowledged with `7F` OK (see below); the CLI accepts that reply and
  treats a rejection as resumable.
- `noEncrypt = 1` means the block request and the pushed body are plaintext. Otherwise the
  request uses the transaction envelope and the pushed body may itself be an envelope.
- The reference client verifies a SHA-256 for watch-initiated files (`2C/02`, `2C/07`); the CLI does not
  request hashes and does not accept watch-initiated uploads.
- The Watch Fit 4 silently ignores `2C` on the main socket **while the dual RFCOMM channel is
  active**. The CLI never negotiates `01/3C`, so this does not apply.

## Old sync (`0x0A`)

| Step | Request | Response |
|---|---|---|
| Init `0A/01` | sleep `02=1, 83{04 start, 05 end}`; RRI `02=4, 8F{10 start, 11 end}` | `01` = `name1;name2` |
| Params `0A/02` | `06` file kind (1 sleep, 2 GPS (+`07=3`), 4 RRI) | `04` max block size, `05` timeout |
| Info `0A/03` | `01` name | `02` length |
| Block `0A/04` | `01` name, `02` offset, `03` size | `7F` OK (no data) |
| Data push `0A/05` | — | `[packetNumber u8][data…]`, counted from 0 per block |
| Complete `0A/06` | `06=true` | — |

## Writes made by the file area

Exactly three kinds, all protocol replies:

1. `2C/06` (or `0A/06`) `file complete` after a verified transfer;
2. none for the queue itself — the CLI downloads files one after another; when the watch's
   connection limit ends a connection the CLI reopens one and continues with the first file that
   was not finished (an interrupted file restarts);
3. nothing else (no time, settings, goals).

The reference client does not say whether `file complete` marks the data as consumed on the watch. The
data is requested by time window and the CLI never deletes anything, so re-reading the same
window should return it again. Check Huawei Health after the first `fetch files` run.

## Parsers

- `sequence_data` → see [sleep.md](sleep.md).
- `rrisqi_data.bin` (big-endian): u64 file size, u16 bitmap, u16 version at offset 12. Version 3
  only: skip to offset 48, then 66-byte entries `[start u32][end u32][algorithm u32][score u8]
  [level u8][cFlag][type][accFlag][ppgFlag][12 × float32]`. Any other version is reported as
  `version` plus `note`, keeps the raw file, and is not a parsed stress source; the desktop shows
  it as an unrecognized file format. The Fit 4's version 3584 has no documented layout, so no
  decoder is inferred. To collect that layout, `diagnose --evidence <dir> --keep-raw`
  ([`../evidence.md`](../evidence.md)) records the header fields and structural hints in the
  shareable bundle and the raw bytes only in the private, 0600 `raw/` directory. A version-3 series is complete only when the actual downloaded length is
  whole 66-byte entries and a credible nonzero `fileSize` agrees with it. A trailing fragment, a
  declared size that disagrees with the download (including a missing whole entry), or a `fileSize`
  of `0` leaves the series incomplete or unknown, and neither earns stress coverage. Old-sync files
  are merged the same way: readable entries are kept, but an invalid file makes the merge
  incomplete and an unsupported version makes it unrecognized.
- `ecg_analysis_data.bin` (big-endian): header (version must be 0, then package name), records
  `[start u32][end u32][dataLen u32][appVersion 32B][arrhythmiaType u32][avgHR u16][u16]
  [userSymptoms u32]` + `dataLen / 4` float32 samples. Samples are omitted from JSON unless
  `--ecg-samples`; `sampleCount` is always reported.
- `<n>_gps.bin` (little-endian): skip `0x20`, file type (bit `0x03` = altitude), base timestamp,
  longitude, latitude, [altitude], then 15/19-byte deltas. The reference client's deltas are applied to
  the base in radians with the Krassovsky radius 6 378 245; the last partial record is ignored.
- `<n>_pdr.bin` (little-endian): skip `0x20`, timestamp, 2 bytes, then 6-byte records
  `[dt i16][yaw u16 ×0.01°][distance u8 ×0.1 m][quality u8]`. The reference client never requests PDR;
  the CLI does when the flag is set.

Raw files are written under `<out>/<timestamp>/raw/` when `--out` is used (default `samples/`).
