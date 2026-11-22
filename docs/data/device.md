# Device information — service `0x01`

Implementation: `HuaweiDeviceReader.swift`; reference `DeviceConfig.java`.

| Field | Command | Encrypted? | Request | Response |
|---|---|---|---|---|
| Product info | `01/07` | yes | empty tags `01 02 07 09 0A 11 12 16 1A 1D 1E 1F 20 21 22 23` | `03` hardware, `07` firmware, `09` serial, `0A` model, `0F` package, `11` name, `14` region (int), `27` OTA signature length |
| Battery | `01/08` | yes | `01` | `01` percent, `02` per-component levels, `03` component status (1 = charging) |
| File-sync flags | `01/31` | yes | empty `01–06` | `02` bitmap: `0x02` new TruSleep, `0x04` new RRI, `0x08` new GPS; `03` smartwatch version |
| Wear status | `01/3D` | yes | `01` | not decoded by Gadgetbridge; TLV tags are reported |
| Connect status | `01/35` | yes | `01 = 0x01` | not decoded; TLV tags are reported |

Gadgetbridge sends ProductInfo and Battery **unencrypted** (`DeviceConfig.java` sets
`isEncrypted = false`). The Fit 4 refuses that with `7F = 0x000186AA` (100010); both requests are
sent with the transaction envelope here, and replies are decrypted whenever they carry the `7C`
marker (Gadgetbridge's `attemptDecrypt` behaviour).

The battery push `01/27` (same layout, watch-initiated) is not requested by `fetch`; the reply to
`01/08` is used instead.

## Output

```json
{
  "productInformation": { "softwareVersion": "…", "productModel": "…", "serialNumber": "…" },
  "battery": { "level": 87 },
  "settingRelated": { "truSleepNewSync": true, "rriNewSync": true, "gpsNewSync": true },
  "wearStatus": { "tlv": [ { "tag": "0x01", "length": 1, "value": 0 } ] }
}
```

Sub-reads fail independently and appear as `<name>Error`. The serial number and device name are
identifiers: keep them local.
