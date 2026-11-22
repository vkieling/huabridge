# Activity data — service `0x07`

Implementation: `HuaweiActivityReader.swift`; reference `FitnessData.java`,
`HuaweiSupportProvider.fetchActivityData`. All requests are encrypted.

Sequence: `07/03` totals (optional), `07/0A` count → `07/0B` per index for activity;
`07/0C` count → `07/0D` per index for basic sleep (see [sleep.md](sleep.md)).

## Daily totals — `07/03`

Request: empty `01`.

```
Response: 81 { 83 { 05 steps u32, 06 calories u16, 07 distance u32 } … }
```

Values from all `83` containers are summed, as Gadgetbridge does. The calories unit is not
documented upstream; it is reported as `calories` unchanged.

## Activity records

Count (`07/0A`):

```
Request:  81(empty)  03 = start (u32 epoch s)  04 = end (u32 epoch s)     ← siblings, not nested
Response: 81 { 02 count u16 }
```

Data (`07/0B`, one index at a time):

```
Request:  81 { 02 index u16 }
Response: 81 {
            02 index u16,
            03 baseTimestamp u32,
            84… {
              05 minuteOffset u8,   → sample time = base + 60 × offset
              06 data[bitmap1][bitmap2?][values…]
            }
          }
```

### Per-minute bitmap

| Bitmap | Bit | Width | Field |
|---|---|---|---|
| 1 | `0x02` | 2 | steps |
| 1 | `0x04` | 2 | calories, millicalories (÷1000 → kcal) |
| 1 | `0x08` | 2 | distance (metres) |
| 1 | `0x40` | 1 | heart rate |
| 1 | `0x20` | 1 | unknown |
| 1 | `0x01`, `0x10` | 2 | unknown |
| 2 | `0x01` | 1 | SpO₂ % |
| 2 | `0x02` | 1 | resting heart rate |

Bitmap 2 is present when `bitmap1 & 0x80` is set and is the next byte. Fields are emitted only
when their bit is set, so the JSON stays sparse. The Fit 4 reports calories in millicalories
(13 680 for a 12 km/h minute ≈ 13.68 kcal), so `kcal` is scaled and `kcalRaw` keeps the wire value;

Gadgetbridge stores the raw number without scaling.

```json
{
  "totals": { "steps": 8123, "calories": 240, "distanceMeters": 6100 },
  "recordCount": 42,
  "records": [
    { "index": 0, "baseTimestamp": 1700000000,
      "samples": [ { "t": 1700000000, "steps": 12, "kcal": 1, "m": 9, "hr": 92 }, … ] }
  ]
}
```

`recordsTruncated` is set when the watch holds more records than `--max-records`.
