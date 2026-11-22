# Watch Fit 4 connection flow

Observed on a HUAWEI WATCH FIT 4 from macOS in November 2026, cross-checked against Gadgetbridge's `HuaweiBRSupport` / `HuaweiSupportProvider` path (`HuaweiWatchFit4ProCoordinator` → `HuaweiBRCoordinator`, `ConnectionType.BT_CLASSIC`).

## Transport

- Bluetooth Classic, RFCOMM. Huawei SDP service UUID `82FF3820-8411-400C-B85A-55BDB32CF060`.
- The watch's RFCOMM channel was **16**.
- macOS caches the watch's SDP records from pairing/connection (`IOBluetoothDevice.getServiceRecord(for:)`). The CLI uses the cached record first. A fresh `performSDPQuery` from this process never delivered its completion callback (see `investigation-2026-11.md`); it remains only as a fallback.

## Message sequence

All on service `0x01` unless noted. "enc" means the transaction-encryption envelope (tags `7c` flag, `7d` 16-byte IV, `7e` ciphertext; AES-GCM because support type is 4).

| # | Command | Purpose | Notes |
|---|---|---|---|
| 1 | `01/01` LinkParams | Request tags 1–4 | Reply tags: `01 02 03 04 05 07 09 0d 0f 10`. Protocol 2, slice 1022, MTU 666, **auth version 1, device support type 4**, bond state 0. **No `08` (auth algorithm) and no `0c` (encryption method)**: both default to `0x00`, as in Gadgetbridge. |
| 2 | `01/16` DeviceStatus | | One-byte status. |
| 3 | `01/33` SecurityNegotiation | auth mode 4 (because support type 4), tags `01 02 05 03 04 06 07` | Reply tag `02` = `01` before we were known, `02` once bound. Both select HiChain (HiChain3) via Gadgetbridge's `isHiChain3` XOR rule. |
| 4 | `01/2c` PinCode | first bind only | 80-byte ciphertext + 16-byte IV, AES-CBC with the auth-version-1 digest secret. |
| 5 | `01/28` HiChain op 1 (auth) | messages 1–4 → replies 32769–32771 + result frame | first bind only; PSK base = SHA-256(uppercase-hex(PIN)). Step 3 yields the **authToken**. |
| 6 | `01/28` HiChain op 2 (bind / reconnect) | messages 17, 18, 19 → replies 32785, 32786 + result frame | PSK base = authToken. Result output (`hichain_return_key`) is this session's transaction key. |
| 7 | `01/02`, `01/03`, `01/37` enc | supported services / commands / expanded capabilities | Required before the account command. |
| 8 | `1a/05` enc | send account ID (tag `01`; `03` only if capability `0xAC`) | Reply not yet observed. See below. |

Gadgetbridge's own initialization continues with product info, **SetTime**, battery and dynamic services. The CLI stops after step 8 so nothing on the watch is changed.

## Fit 4 quirks versus a naive port

- **Missing LinkParams tags `08`/`0c`** → default `0x00` (`HuaweiLinkParameters.parseTyped`).
- **HiChain JSON is NUL-terminated.** Android's `org.json` ignores trailing bytes; `JSONSerialization` rejects them. Trailing `0x00` bytes are stripped before parsing.
- **Op-2 result frame echoes request ID `0000000000000000`.** Gadgetbridge never checks request IDs. JSON steps still require an exact echo; the non-JSON result frame (framing tag `04` ≠ 0) is matched by its tag-`02` operation code instead. Op-1's result frame echoed correctly.
- **Unsolicited pushes arrive in the same read batch as replies.**
  - `01/3d` WearStatus right after the bind result.
  - `37/04` DataSync DictData and `0f/04` Weather right after `1a/05`.
  - `HuaweiCommandSession.ignorableUnsolicited` lists the pushes that are always skipped. The account-submission request additionally passes `ignoreUnsolicited: true`. Every other unexpected message still stops the session.

## Credentials

The Huawei user ID comes from `HUAWEI_USER_ID` (environment, else nearest `.env`; `HuaweiAccountSource`). Credential records store only a SHA-256 fingerprint of it, so changing the ID makes them read as `accountMismatch`.

Watch credentials live in `~/.config/huawei-fit/credentials.json` (mode 0600, directory 0700; override with `HUAWEI_CREDENTIALS_FILE`). The file maps `slot[:deviceAddress]` to base64 record data. Builds before this change used Keychain service `org.huawei-fit-cli.credentials`; `credentials migrate --device <addr>` copies those records once and deletes them, so live commands never touch Keychain:

| Slot | Content |
|---|---|
| `client-identity:<ADDR>` | synthetic `FF:FF:FF:xx:xx:xx` address, serial, 32-hex "android ID" used as HiChain self auth ID |
| `pending-auth-credential:<ADDR>` | op-1 authToken saved the moment it is issued, before op 2 |
| `persistent-auth-credential:<ADDR>` | the same authToken, promoted only after op-2 peer proofs verify |

The persistent secret is the **op-1 authToken** (Gadgetbridge's `authkey`), never the op-2 session key. `pair` picks its intent from this state:

- **verified credential** → `reconnect`: op 2 with the stored token; no PIN.
- **pending only** → `resumeBind`: op 2 with the pending token, then promote. This covers a bind that was interrupted after op 1.
- **nothing stored** → `firstBind`: PIN, op 1, then op 2.
- **verified but rejected** → the watch no longer holds this Mac's token (it was reset or re-paired). A read stops with `StoredCredentialRejected` and leaves the file alone. `pair` copies the whole file to `credentials.stale-YYYYMMDD-HHMMSS.json` beside it (mode 0600, never overwriting), deletes only that watch's `persistent-auth-credential` and `pending-auth-credential` (the `client-identity` and other watches stay), closes the failed link and runs one `firstBind` on a fresh one. A second failure is returned as-is: the backup stays, the store has no verified credential, and the next `pair` starts at `firstBind` directly.

## Open points

- The `1a/05` reply has not been captured; three sends were each cut off by pushes before the ignore logic landed. Gadgetbridge logs the reply without interpreting it, so even a received reply is reported as `receivedButUnclassified`.
- Whether Huawei Health on the phone still reconnects after the Mac bound has not been verified.
