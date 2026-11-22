# Sleep

Two independent sources:

1. **Basic sleep periods** — service `07`, fetched by `fetch sleep`.
2. **TruSleep** — files, fetched by `fetch files`. Sleep score, efficiency, heart rate, SpO₂,
   breathing rate, HRV baselines and per-minute stages, depending on the watch.

`fetch sleep` never sends a file request; `fetch files` never sends `07/0D`.

**Only type codes `0x06` and `0x07` are sleep.** Gadgetbridge maps `0x06` to light sleep and `0x07`
to deep sleep and every other raw type to `ActivityKind.UNKNOWN`
(`devices/huawei/HuaweiSampleProvider.java`, `RawTypes` and `normalizeType`). The development Fit 4
reports codes 1/2/3 as short daytime watch states that never start between 00:00 and 06:00
([fit4-observed.md](fit4-observed.md) quirk 5); the real nights on that watch are the TruSleep
dictionary entries below. Everything that computes a night, a total or the last sleep uses only 6/7
plus the dictionary nights.

## Basic periods — `07/0C` / `07/0D`

Count (`07/0C`) uses the same request as activity (`81` empty + `03` start + `04` end).

```
Request:  81 { 02 index u16 }
Response: 81 {
            02 index u16,
            83… {
              04 type u8,          0x06 light, 0x07 deep
              05 six bytes         [start u32 BE epoch s][minutes u16 BE]
            }
          }
```

Output:

```json
{
  "recordCount": 2,
  "recordsTruncated": false,
  "records": [
    { "index": 0, "periods": [
      { "type": "light", "typeCode": 6, "isSleep": true, "start": 1700000000,
        "startISO": "…", "minutes": 90, "end": 1700005400, "endISO": "…" },
      { "type": "unknown", "typeCode": 1, "isSleep": false, "start": 1700010000,
        "startISO": "…", "minutes": 8, "end": 1700010480, "endISO": "…" } ] }
  ],
  "periods": [ … flattened copy … ]
}
```

`type` names only `0x06` and `0x07`; every other code stays `unknown` with its raw `typeCode`.
`isSleep` is `true` only for those two codes. The codec keeps the raw code and leaves the flag to
the sleep area, because the codec's period JSON shape is pinned by a frozen fixture; the session
fills it in for every period of the document.

## TruSleep — `sequence_data` (dictionary 700013)

Used when expanded capability **143** (`dictSleepSync`) is set. The file is requested with
`2C/01` as `sequence_data`, file type `0x16`, plus `0C` = dictionary id 700013 (see
[files.md](files.md)). Every block request (`2C/04`) must repeat the dictionary id in tag `04`. Raw bytes are stored as `raw/sequence_data.bin`.

### Container format (big-endian)

```
Header:  dataSize u32 | dictId u32 | fileType u16 | fileVersion u16 | 20 bytes
Record:  start u32 | end u32 | dataVersion u8 | summaryType u8 | summaryLen u16 |
         detailLen u32 | 16 bytes | summary[summaryLen] | details[detailLen]
```

`summary` is TLV only when `dataVersion == 1`, `summaryType == 2` and `fileType != 2`.

### Summary

Two nested levels of "container" tags (any tag with the high bit set), then
`03` dict id (int), `04` value type, `05` value. Types: `1/2/4` int, `3` long, `5` string,
`6` double bits. `0xBF800000` means "missing" (the watch encodes float −1).

Dictionary ids decoded (`HuaweiTrueSleepSequenceDataParser`):

| Id | Field | Id | Field |
|---|---|---|---|
| 700013686 | fallAsleepTime | 700013298 | bedTime |
| 700013973 | risingTime | 700013156 | wakeupTime |
| 700013786 | validData | 700013254 | sleepDataQuality |
| 700013679 | deepPart | 700013721 | snoreFreq |
| 700013245 | sleepScore | 700013713 | sleepLatency |
| 700013232 | sleepEfficiency | 700013436 | minHeartRate |
| 700013502 | maxHeartRate | 700013340 | minOxygenSaturation |
| 700013026 | maxOxygenSaturation | 700013646 | minBreathRate |
| 700013492 | maxBreathRate | 700013824 | hrvDayToBaseline |
| 700013355 | maxHrvBaseline | 700013305 | minHrvBaseline |
| 700013878 | avgHrv | 700013236 | breathRateDayToBaseline |
| 700013225 | maxBreathRateBaseline | 700013839 | minBreathRateBaseline |
| 700013886 | avgBreathRate | 700013718 | oxygenSaturationDayToBaseline |
| 700013227 | maxOxygenSaturationBaseline | 700013633 | minOxygenSaturationBaseline |
| 700013468 | avgOxygenSaturation | 700013810 | heartRateDayToBaseline |
| 700013841 | maxHeartRateBaseline | 700013722 | minHeartRateBaseline |
| 700013580 | avgHeartRate | 700013759 | rdi |
| 700013635 | wakeCount | 700013670 | turnOverCount |
| 700013821 | prepareSleepTime | 700013925 | wakeUpFeeling |
| 700013697 | sleepVersion | | |

Unknown ids are emitted under `unmapped`. Gadgetbridge's `correctSummary` is applied: when
`validData` is negative, bed/rising times become 0 and the scores become −1.

### Stages

`details` are little-endian 8-byte records: `[durationSeconds u32][stage u8][3 reserved]`.
Each record expands to one stage per minute from the start time. The CLI merges consecutive
records with the same stage:

- start = `bedTime` when expanded capability **199** is set and `validData != -1`, otherwise
  `fallAsleepTime`, floored to the minute;
- stage values stay raw in the JSON. Gadgetbridge names them in
  `HuaweiSleepSessionProvider.sleepStageToActivityKind`
  (`devices/huawei/HuaweiSleepSessionProvider.kt`), and the desktop app uses the same names:

| Stage | Name |
|---|---|
| 1 | light |
| 2 | REM |
| 3 | deep |
| 4 | awake |
| 5 | nap |

### Legacy TruSleep (`sleep_state.bin`)

When bit 143 is not set and `07/16` TruSleep is advertised, the old sync is used. The Fit 4
also tries this path when the dictionary file is empty for the window; on the development watch it
returned a `0A/05` file-id mismatch, so no source covers recent nights: the basic `07/0D` periods
are daytime watch states, not sleep ([fit4-observed.md](fit4-observed.md) quirk 5). Init returns a
`;`-separated list (`sleep_state.bin;sleep_data.bin`). Each `sleep_state.bin` record is 16 bytes
little-endian: `start u32`, `end u32`, three unknown bytes, five padding bytes. `sleep_data.bin`
is downloaded and stored raw; its PPG/ACC analysis is a FIXME in Gadgetbridge and is not decoded.
