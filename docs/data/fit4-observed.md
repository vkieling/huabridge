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
| `sleep` | 97 basic records / 260 periods in 30 days. Stage codes seen: 1 (233), 3 (22), 2 (5). Gadgetbridge only names 6/7 |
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
   (100010). Gadgetbridge sends them unencrypted; the Fit 4 refuses. Both are sent with the
   transaction envelope here, and the replies are accepted either way.
2. **`sequence_data` block requests need the dictionary id.** `2C/04` must include `04 = 700013`
   (Gadgetbridge's `RequestBlock` does this for file id `0x16`). Without it the watch sends no
   data for the sleep dictionary. Plain `2C` files (RRI, GPS, PDR) do not include it.
3. **`17/07` for a very wide window returns `0x0001E079`.** Treated as "no workouts" and windows
   are split for the count; the list reader splits too.
4. **The dictionary sleep file can be stale.** With a `since` of 1970 the watch returned only 43
   entries from months earlier; the recent nights live in `07/0D`. Both sources are kept.
5. **Basic sleep stage codes differ.** This firmware uses 1/2/3 (and TruSleep status 5) rather
   than Gadgetbridge's 6/7, with no upstream mapping; the JSON keeps `typeCode`.
6. **P2P acks are not data.** The watch answers a dictionary request with `cmd 3` code `0xCF`,
   then sends `cmd 2` data only if it has any. An ack alone is reported as `empty`.
7. **PDR for an old workout seemed to lack a file id** — **not reproduced after 2026-11-22**: with
   the session limit handled, all 18 PDR files downloaded on the first attempt. The earlier `2C/01`
   reply without a file id was most likely the `7F = 0x000186A4` refusal misread. The
   `MissingFileId` handling stays in code for replies that genuinely have no tag `03`.
8. **A connection ends after about 26–30 s.** The limit is wall-clock, not a request count: live
   runs on 2026-11-22 ended regardless of how fast requests were sent. Sometimes the in-flight
   request is answered with `7F = 0x000186A4`; sometimes the watch just stops answering and the
   request times out. `fetch` therefore gives each live connection a 22 s budget and resumes
   `activity`, `sleep`, `workouts` and `files` on a fresh connection, continuing at the first item
   that was not read. The files area also stops starting a file six seconds before the budget ends
   (one GPS file took 2.5–6 s), and a file interrupted mid-transfer is downloaded again from the
   start.
