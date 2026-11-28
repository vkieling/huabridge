# Device information — service `0x01`

Implementation: `HuaweiDeviceReader.swift`; reference `DeviceConfig.java`.

| Field | Command | Encrypted? | Request | Response |
|---|---|---|---|---|
| Product info | `01/07` | yes | empty tags `01 02 07 09 0A 11 12 16 1A 1D 1E 1F 20 21 22 23` | `03` hardware, `07` firmware, `09` serial, `0A` model, `0F` package, `11` name, `14` region (int), `27` OTA signature length |
| Battery | `01/08` | yes | `01` | `01` percent, `02` per-component levels, `03` component status (1 = charging) |
| File-sync flags | `01/31` | yes | empty `01–06` | `02` bitmap: `0x02` new TruSleep, `0x04` new RRI, `0x08` new GPS; `03` smartwatch version |
| Wear status | `01/3D` | yes | `01` | not decoded by Gadgetbridge; TLV tags are reported |
| Connect status | `01/35` | yes | `01 = 0x01` | not decoded; TLV tags are reported |
| Set-up device status | `01/3E` | yes | `01` relationship byte (`1` = main device), `02` the watch's name (raw UTF-8), `03` = `00` | not captured; the main-device experiment only logs whether it was answered |
| Reverse capabilities | `01/3F` | yes | `01` = `FD F7 33 FA 29 37` | not captured; the main-device experiment only logs whether it was answered |
| Phone info | `01/10` | yes | watch-initiated: one empty TLV per requested tag; the host answers with one TLV per tag, in the request's order | the watch's request is `DeviceConfig.PhoneInfo.Response` syntax; an ack is one `7f` = `0x000186A0` |
| Set time | `01/05` | yes | `01` Unix seconds (int), `02` zone hour/minute bytes | `01` device time (int) |
| Dual channel | `01/3C` | yes | empty `01 02`, plus empty `03 04` in the extend format | not captured; init-queue experiment only |
| Activity type | `01/12` | yes | empty `01` | not decoded by Gadgetbridge; init-queue experiment only |
| DND/lift wrist type | `01/1D` | yes | empty `01` | `01` (short); read, never a write |
| Default switch | `01/21` | yes | empty `01` | not decoded; init-queue experiment only |
| Accept agreements | `01/30` | yes | `81 { 82 { 03 statement, 04 = 01, 05 version, 06 timestamp } × 3 }` | not captured; the three statements are `software_update_service_statement`, `device_information_management`, `user_license_agreement`, version `20230508-20230508-0-0`, timestamp the millisecond value as decimal ASCII |
| OTA changelog | `09/15` | no (Gadgetbridge) | `01` OTA version, `02` language | `03` result, `04` uri; init-queue experiment only, gated on expanded bit 52 and a known version. This host never reads an OTA version, so the step is always skipped |

`01/3C`, `01/12`, `01/1D`, `01/21`, `01/30` and `09/15` come from Gadgetbridge's
`initializeDynamicServices` queue, not from the read path (`HuaweiDeviceReader.swift` does not send
them). They are reachable only through the user-approved init-queue experiment
(`HUABRIDGE_EXPERIMENT_GB_INIT=1`; [`../fit4-connection-flow.md`](../fit4-connection-flow.md),
"Gadgetbridge init queue experiment"). `01/30` is a **write** that records agreement consent on the
watch; the others are reads or session steps. The turn-by-turn table, gates and the list of
settings writes the experiment deliberately skips are in that section.

`01/10` is a **watch-initiated** request that follows the main-device declaration; the host's
answer is experiment-only. Gadgetbridge's `AsynchronousResponse.handlePhoneInfo`
(`AsynchronousResponse.java:429-447`) builds it with `GetPhoneInfoRequest`, and
`DeviceConfig.PhoneInfo.Request` (`DeviceConfig.java:814-860`) forces the values: `02` manufacturer
and `04` model are empty, `08` Android version is `"14"`, `11` app version is the int `1600103320`,
`15` OS platform version is empty, `00` and `0f` are skipped, and every other tag (including `10`,
`13`, `14`, `16`) is a single `0x00`. The ack form (`7f = 0x000186A0` alone) gets **no** reply.
`huabridge_proto::codec::device::{parse_phone_info_request, phone_info_reply_payload}` implement both
halves; `huabridge_session::channel` answers from inside a wait, so the reply works during connect, a
`fetch` request and the music upload loop.

`01/3E` and `01/3F` are **never** part of a normal read. Gadgetbridge sends them after
capability discovery when expanded bits 109 and 182 are set (`HuaweiState.supportsMultiDevice`,
`HuaweiState.supportsReverseCapabilities`, `HuaweiSupportProvider.java:1059-1060`); here they are
reachable only through the user-approved main-device experiment
(`HUABRIDGE_EXPERIMENT_MAIN_DEVICE=1`;
[`../fit4-connection-flow.md`](../fit4-connection-flow.md), "Main-device declaration (experiment,
user-approved 2026-11-23)"). The payload builders are `huabridge_proto::codec::device::
{reverse_capabilities_payload, set_up_device_status_payload}`, byte-for-byte from
`DeviceConfig.ReverseCapabilities.Request` and `DeviceConfig.SetUpDeviceStatusRequest`
(`SetUpDeviceStatusRequest.java` hardcodes relationship `1`).

Gadgetbridge sends ProductInfo and Battery **encrypted** like every other packet:
`HuaweiPacket.isEncrypted` defaults to `true` and the request is sealed when
`ParamsProvider.areTransactionsCrypted()` is set. The `isEncrypted = false` at
`DeviceConfig.java:472`/`:717` belongs to the two `Response` classes, not to the requests. The Fit 4
refuses a plaintext request with `7F = 0x000186AA` (100010); both are sent with the transaction
envelope here whenever the profile's `transactions_encrypted` is true, and replies are decrypted
whenever they carry the `7C` marker (Gadgetbridge's `attemptDecrypt` behaviour).

The battery push `01/27` (same layout, watch-initiated) is not requested by `fetch`; the reply to
`01/08` is used instead.

`01/05` set time is **never** part of a normal read: it is a write to the watch's clock, it is on
`huabridge_proto::policy::DENIED`, and only the user-approved post-auth configure experiment reaches it
(`HUAWEI_FIT_EXPERIMENT_CONFIGURE=1`;
[`../fit4-connection-flow.md`](../fit4-connection-flow.md), "Post-auth configure experiment"). The
encoding is `DeviceConfig.TimeRequest` over `HuaweiUtil.getTimeAndZoneId`; the zone name is not sent.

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
