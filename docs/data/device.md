# Device information — service `0x01`

Implementation: `huabridge_proto::codec::device` and `huabridge_session::areas::device`.

| Field | Command | Encrypted? | Request | Response |
|---|---|---|---|---|
| Product info | `01/07` | yes | empty tags `01 02 07 09 0A 11 12 16 1A 1D 1E 1F 20 21 22 23` | `03` hardware, `07` firmware, `09` serial, `0A` model, `0F` package, `11` name, `14` region (int), `27` OTA signature length |
| Battery | `01/08` | yes | `01` | `01` percent, `02` per-component levels, `03` component status (1 = charging) |
| File-sync flags | `01/31` | yes | empty `01–06` | `02` bitmap: `0x02` new TruSleep, `0x04` new RRI, `0x08` new GPS; `03` smartwatch version |
| Wear status | `01/3D` | yes | `01` | not decoded; TLV tags are reported |
| Connect status | `01/35` | yes | `01 = 0x01` | not decoded; TLV tags are reported |
| Set-up device status | `01/3E` | yes | `01` relationship byte (`1` = main device), `02` the watch's name (raw UTF-8), `03` = `00` | not captured; never sent by this host |
| Reverse capabilities | `01/3F` | yes | `01` = `FD F7 33 FA 29 37` | not captured; never sent by this host |
| Phone info | `01/10` | yes | watch-initiated: one empty TLV per requested tag; an answer would carry one TLV per tag, in the request's order | the watch's request is `DeviceConfig.PhoneInfo.Response` syntax; an ack is one `7f` = `0x000186A0`; never answered by this host |
| Set time | `01/05` | yes | `01` Unix seconds (int), `02` zone hour/minute bytes | `01` device time (int) |
| Dual channel | `01/3C` | yes | empty `01 02`, plus empty `03 04` in the extend format | not captured; never sent by this host |
| Activity type | `01/12` | yes | empty `01` | not decoded; never sent by this host |
| DND/lift wrist type | `01/1D` | yes | empty `01` | `01` (short); never sent by this host |
| Default switch | `01/21` | yes | empty `01` | not decoded; never sent by this host |
| Accept agreements | `01/30` | yes | `81 { 82 { 03 statement, 04 = 01, 05 version, 06 timestamp } × 3 }` | not captured; the three statements are `software_update_service_statement`, `device_information_management`, `user_license_agreement`, version `20230508-20230508-0-0`, timestamp the millisecond value as decimal ASCII |
| OTA changelog | `09/15` | no | `01` OTA version, `02` language | `03` result, `04` uri; never sent by this host |

`01/3C`, `01/12`, `01/1D`, `01/21`, `01/30`, `09/15`, `01/3E` and `01/3F` belong to the watch's
own init chain, not the read path. This host never sends them: `01/30` records agreement consent
(a **write**), the rest are session setup or reads this build does not need. None has an allow-list
row, so the policy refuses them in every intent.

`01/10` is a watch-initiated phone-info request that follows the main-device declaration. This
host never declares itself, so it does not answer `01/10`; a read session skips the push.

ProductInfo and Battery travel **encrypted** like every other packet once the profile has
transactions encrypted; only their replies bypass the envelope. The Fit 4
refuses a plaintext request with `7F = 0x000186AA` (100010); both are sent with the transaction
envelope here whenever the profile's `transactions_encrypted` is true, and replies are decrypted
whenever they carry the `7C` marker.

The battery push `01/27` (same layout, watch-initiated) is not requested by `fetch`; the reply to
`01/08` is used instead.

`01/05` set time is a write to the watch's clock and is on `huabridge_proto::policy::DENIED`; this
host never sends it.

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
