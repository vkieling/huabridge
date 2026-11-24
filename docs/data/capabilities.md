# Capability discovery

`fetch capabilities` connects, authenticates with the stored credential and asks three questions
before any data reader runs. Gadgetbridge's gates (`HuaweiState`) depend on these answers, so the
Fit 4's map is the authority on which readers apply.

## 1. Supported services — `01/02`

Request: `01` = the 43 known service IDs, in Gadgetbridge's fixed order
(`HuaweiCapabilityTable.knownServices`). Response: `02` = one byte per requested service, `1`
means supported. Service `0x01` is implicit. A service Gadgetbridge only mentions in comments
(`0x28`, `0x2C`, `0x31`) cannot be discovered this way; the CLI tries those requests directly.

## 2. Supported commands — `01/03`

Request: `81 { 02: service, 03: command-ids …, … }`. Response: `81 { 02: service, 04: bitmap }`
with one bit per command in the same order as the request. The CLI asks about every discovered
service that has a known command table and tolerates a service the watch does not answer
(Gadgetbridge's init fails the whole chain there; the CLI records it as absent).

`0x7f` in a response is the unified error/result code; `0x000186A0` (100000) is OK.

Service `0x25` asks only for `02`, `04` and `0e`, exactly like Gadgetbridge; `0x08`
(`MusicOperation`) is never queried. Music delete therefore follows the same availability rule as
Gadgetbridge's music-management screen: `25/04` is advertised
(`HuaweiState.supportsMusicUploading()` = `supportsCommandForService(0x25, 0x04)`) and the music
info parameters were read (`HuaweiCoordinator`); see `docs/data/other.md`, "Music operations".

## 3. Expanded capabilities — `01/37`

Request: empty `01`. Response: `01` = a little-endian bitfield where bit *n* is
`bytes[n / 8] & (1 << (n % 8))`. Only sent when `01/37` is advertised.

## Bits the readers use

| Bit | Meaning | Reader |
|---|---|---|
| 29 | skin temperature | `p2p` |
| 52 | OTA changelog (`09/15`, init-queue experiment only) | `HUAWEI_FIT_EXPERIMENT_GB_INIT` |
| 56 | dual RFCOMM socket | not used (main channel only) |
| 106 | ECG | `files` |
| 107 | sleep apnea | `p2p` |
| 109 | multi-device: `01/3e` set-up device status | main-device experiment and init queue (`docs/fit4-connection-flow.md`) |
| 142 | dual-channel "extend" format (tags `03`/`04` of `01/3c`) | `HUAWEI_FIT_EXPERIMENT_GB_INIT` |
| 143 | dictionary sleep sync (`sequence_data`, dict 700013) | `files` |
| 182 | reverse capabilities: `01/3f` | main-device experiment and init queue (`docs/fit4-connection-flow.md`) |
| 199 | bed-time support (sleep stage start) | `files` |
| 206 | emotion | `p2p` |
| 235 | HRV | `p2p` |
| 113 + 168 + 255 | arrhythmia | not read |
| 122 | "more music" (cap the list at 250) | `music` |

## Capturing the map from the `device` session

The desktop app's standard sync lists `device` but not `capabilities` (the UI's
`DEFAULT_SYNC_AREAS`). Every authenticated session discovers the map anyway, and
`fetch capabilities` only shapes that in-memory handshake data, so nothing would be gained by a
second connection. `FetchOptions::with_capture_capabilities(true)` therefore has the run copy
`areas::capabilities::summarize(session.capabilities())` into `results["capabilities"]` as soon as
the `device` session opens:

- no request is sent and no connection is opened — the simulator command trace is identical with
  the flag on and off (`session2_fetch.rs`);
- the flag is off by default, so the CLI's output and its `capabilities` area are unchanged;
- a run that requests `capabilities` itself ignores the flag and uses that area's own result, and a
  run without a `device` area captures nothing;
- the capture has no progress event and no area row of its own. `persist_report` still caches the
  document (that is what the Device screen reads), but `sync.rs` does not write a `sync_runs` row
  for an area the run never requested, so the dialog's area list and `run_is_ok` see only the
  requested areas;
- the new rows the Device screen shows (dictionary sleep sync bit 143, bed-time support bit 199)
  are in the same capability report as the rest of the expanded bits.

## Output

```json
{
  "services": [ { "id": "0x07", "name": "fitness", "commands": ["0x01","0x03",…] } ],
  "expandedCapabilityCount": 0,
  "expandedCapabilities": { "temperature": false, "ecg": false, … },
  "areas": { "activity": { "supported": true, "reason": "service 0x07" } }
}
```

`areas` is the quick answer to "what can I fetch from this watch". A missing capability is
reported as `supported: false` with the gate that failed; readers still verify the gate
themselves before sending.
