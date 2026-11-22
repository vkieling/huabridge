# P2P data dictionary — service `0x34`

Implementation: `HuaweiP2PReader.swift`; reference `HuaweiP2PDataDictionarySyncService.java`,
`HuaweiBaseP2PService.java`, `P2P.java`.

This is the only source for skin temperature, HRV (RMSSD), emotion and sleep-apnea values.
All packets travel as service `0x34`, command `0x01`, with the P2P frame in the payload TLV.

## Frame

| Tag | Field |
|---|---|
| `01` | command: 1 ping, 2 data, 3 ack/response, 4 get version |
| `02` | sequence (short) |
| `03`/`04` | source / destination package |
| `05`/`06` | source / destination fingerprint (command 2 only) |
| `07` | data |
| `08` | code (int when sent, may be a single byte when received) |

## Exchange

1. **Ping** — command 1, source `com.huawei.health`, destination
   `hw.watch.health.filesync`. The watch must answer with code `0xCA`; otherwise the dictionary
   is unavailable on this connection.
2. **Request** — command 2, source `hw.unitedevice.datadictionarysync`, destination
   `hw.watch.health.filesync`, fingerprints `UniteDeviceManagement` / `SystemApp`. Data is
   `01` + TLV `{ 01 = 1 (operation), 02 = dictionary class (minimal bytes),
   05 = start (8-byte ms), 06 = now (8-byte ms), 0D = 1 }`.
3. **Response** — command 2 from the watch. Each response is acknowledged with command 3, the
   same sequence, source/destination swapped and code `0xCF`.
4. Response data: `01` operation, `02` class, then `83… { 84… { 05 start (8-byte ms),
   06 end?, 0C modify?, 87… { 88… { 09 value id, 0A double (8-byte BE), 0B string } } } }`.
5. An acknowledgement (`cmd 3`, code `0xCF`) with no `cmd 2` data means the class has nothing to
   send for this window; it is reported as `empty`, not as an error.
6. If a page is non-empty, request the same class again from `max(end, modify) + 1000 ms`.
   Empty means done. The CLI caps this at 20 pages per class.

## Classes

| Class | Name | Value ids | Gate |
|---|---|---|---|
| 400012 | skin temperature | 400012430 °C | bit 29 |
| 500044 | HRV | 500044831 RMSSD ms | bit 235 |
| 500031 | emotion | 500031195 status, 500031347 valence, 500031160 origin, 500031842 arousal | bit 206 |
| 500002 | sleep apnea | 500002847 level | bit 107 |

Gadgetbridge also defines arterial stiffness (400017), altitude (200003), blood pressure (10002)
and AMS (500006) but leaves them disabled ("not fully discovered"). The CLI reports them as
not supported rather than guessing.

## Writes made by this area

One acknowledgement (`cmd 3`, code `0xCF`) for every ping/data packet the watch sends. No
settings or state are changed.

## Output

```json
{
  "available": true,
  "pingCode": "0xca",
  "classes": {
    "skinTemperature": {
      "class": 400012, "valueCount": 1,
      "values": [ { "start": 1700000000000, "startISO": "…",
                    "values": [ { "id": 400012430, "name": "temperatureCelsius", "value": 33.7 } ] } ]
    }
  }
}
```

`startISO` is derived from the 8-byte millisecond timestamp. Values are doubles (tag `0A`) or
strings (tag `0B`); unknown ids are kept as `unknown(id)`.
