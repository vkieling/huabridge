# Workouts and VO₂max — service `0x17`

Implementation: `huabridge_proto::codec::workout` and `huabridge_session::areas::workouts`. All
requests are encrypted.

## Sequence

1. `17/15` capability — response `01` flags; bit `0x02` = `newSteps` (sent as `06 = 1` in data
   requests). If `17/15` is absent, `newSteps` is false.
2. `17/07` count. Request `81 { 03 start u32, 04 end u32 }`. Response:
   `7F` error, or
   `81 { 02 count u16, 85… { 06 number u16, 07 dataCount, 08 paceCount, 09 segmentsCount?,
   0C spO2Count?, 0D sectionsCount?, 0E trajectories u8, 0F diving u8 } }`.
   `0E = 1` means a GPS and/or PDR file exists.
   On an error the reference client splits the window in half (depth 5); the CLI does the same, and also
   splits the list request. `0x0001E079` is treated as "no workouts in this window".
3. For each workout: `17/08` totals, `17/0A` × dataCount, `17/0C` × paceCount,
   `17/14` × spO2Count, `17/16` × sectionsCount.

## `17/08` summary

Request: `81 { 02 number u16 }`. Response: `81 { … }` with:

| Tag | Field | Encoding |
|---|---|---|
| `02` | number | u16 |
| `03` | status | u8 |
| `04`/`05` | start/end | u32 epoch s |
| `06` | calories | u32, kcal |
| `07` | distance | u32, m |
| `08` | steps | u32 |
| `09` | totalTime | u32 |
| `12` | duration | u32, s |
| `0B`/`1B` | elevation gain/loss | int ÷ 10, m |
| `1C`/`1D` | max/min altitude | int ÷ 10, m |
| `0C` | min/max heart rate | 2 bytes |
| `0D` | workout load | int |
| `0E` | aerobic training effect | int ÷ 10 |
| `20` | anaerobic training effect | u8 ÷ 10 |
| `24` | hrZoneMethod | u8: `0` MHR, `1` HRR, `3` LTHR; other values kept raw |
| `10` | **maxMET** | int; VO₂max = maxMET × 3.5 ÷ 65536 ml/kg/min |
| `11` | recovery time | u16, minutes |
| `14` | activity type | u8 (table below) |
| `15`–`1A` | swim type, strokes, stroke rate, pool length (cm), laps, SWOLF | |
| `50`–`5A` | run-pace zone bounds and times | |
| `5B`/`5C` | jump-rope longest streak / tripped | |
| `63` | training points | |
| `66` | recovery heart rates | bytes |
| `E7… { 68 key u32, 69 value str }` | extra values (water type, depth, posture) | |

`E7` key `300010037` is `postureType`, an integer string: `1` upright, `2` sitting, `3` swimming,
`4` other.

**VO₂max:** the reference client derives it from each workout's `maxMET`. There is no standalone VO₂max
request. The CLI also emits `maxMET`, so the raw value is visible. The value is shown as a
floating-point result; the reference client truncates it to an integer.

### Activity types (u8 → name)

`1` running, `2` walking, `3` cycling, `4` mountainHike, `5` indoorRun, `6` poolSwim,
`7` indoorCycle, `8` openWaterSwim, `11` trailRun, `13` indoorWalk, `14` hiking, `21` jumpRope,
`22` freeDiving, `23` apneaTraining, `24` apneaTest, `25` scubaDiving, `128` pingPong,
`129` badminton, `130` tennis, `131` soccer, `132` basketball, `133` volleyball,
`134` elliptical, `135` rowingMachine, `136` stepper, `137` yoga, `138` pilates,
`139` aerobics, `140` strengthTraining, `141` spinning, `142` airWalker, `143` hiit,
`145` crossfit, `146` functionalTraining, `147` physicalTraining, `148` taekwondo,
`149` boxing, `150` freeSparring, `151` karate, `152` fencing, `153` bellyDance,
`154` jazzDance, `155` latinDance, `156` ballet, `157` coreTraining, `158` bodyCombat,
`159` kendo, `160` horizontalBar, `161` parallelBars, `162` streetDance, `163` rollerSkating,
`164` martialArts, `165` plazaDancing, `166` taiChi, `167` dance, `168` hulaHoop,
`169` frisbee, `170` darts, `171` archery, `172` horseRiding, `173` laserTag,
`174` kiteFlying, `175` tugOfWar, `176` swing, `177` stairClimbing, `178` obstacleRace,
`179` billiardPool, `180` bowling, `181` shuttlecock, `182` handball, `183` baseball,
`184` softball, `185` cricket, `186` rugby, `187` beachSoccer, `188` beachVolleyball,
`189` gateball. Unknown values are reported as `unknown(n)`.

## `17/0A` sample series

Request: `81 { 02 workout, 03 dataNumber, 06 = 1 if newSteps, 07 empty }`.

Response contains `04` = 14-byte header and `05` = raw samples, plus optional `08` (inner block
length) and `09` (inner bitmap):

```
Header: workout u16 | dataNumber u16 | timestamp u32 | interval u8 | dataCount u16 |
        dataLength u8 | bitmap u16
Time:   timestamp + interval × sampleIndex
```

Outer bitmap widths `[1,2,1,2,2,4,inner,2,2,2]`:
`0` heart rate, `1` speed (÷10 m/s), `2` step rate, `3` SWOLF, `4` stroke rate,
`5` altitude (÷10 m), `6` inner block, `7` calories, `8` frequency, `9` cycling power.

Inner bitmap widths `[2,2,2,1,2,1,1,1,1,2,2,1,2,2,2,2,1,1,1,2,2,1,2]`:
`0` cadence, `1` step length, `2` ground contact, `3` impact, `4` swing angle,
`5–7` fore/mid/back foot landing, `8` eversion, `9` hang time, `10` impact-hang rate,
`11` ride cadence, `12` ap (÷10), `13` vo (÷10), `14` gtb (÷100), `15` vr (÷10),
`16` ceiling, `17` temperature, `18` SpO₂, `19` cns. Bits 20–22 are not decoded upstream.

Samples are emitted sparsely, e.g. `{ "t": …, "heartRate": 142, "speedMetersPerSecond": 2.8 }`.
Use `--no-workout-samples` to skip the (large) series.

## Pace, SpO₂, sections

- `17/0C`: `81 { 02 workout, 08 paceNumber }` → `83 { 04 distance u16, 05 unit (0 km, 1 mile),
  06 pace seconds, 07 point index, 09 correction }`.
- `17/14`: top-level `01 workout, 02 number, 03 empty` → `83 { 84 { 05 interval, 06 value } }`.
- `17/16`: top-level `01 workout, 02 index, 03 empty` → laps/intervals/diving sections with
  number, time, distance, pace, HR, cadence, step length, rise/descend, GCT, impact, swing,
  eversion, avg cadence, interval type and dive fields. Error `0x0001E079` is "no more
  sections", not a failure.

## GPS / PDR

When the count's `0E` flag is set, `fetch files` downloads `<number>_gps.bin` (`0x11`) and
`<number>_pdr.bin` (`0x12`); see [files.md](files.md).

## Output

```json
{
  "count": 3,
  "supportsNewStep": true,
  "workouts": [
    { "number": 42,
      "summary": { "startISO": "…", "typeName": "running", "distanceMeters": 5200,
                   "calories": 310, "avgHeartRate": … , "vo2MaxMlKgMin": 47.2 },
      "hasTrajectoryFile": true,
      "data": [ { "baseTimestamp": …, "intervalSeconds": 1, "samples": [ … ] } ],
      "pace": [ … ], "spo2": [ … ], "sections": [ … ] }
  ]
}
```
