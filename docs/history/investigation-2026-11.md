# Investigation log, November 2026: from SDP timeout to authenticated pairing

A record of how the Fit 4 went from "Timed out while discovering Bluetooth services" to an authenticated, bound connection. Each step lists the evidence that drove it.

## 1. SDP never completed

**Symptom.** `probe` and `services` failed at SDP while the watch was paired with the Mac and System Settings showed it "Connected".

**Changes and checks, none of which fixed it:**

- Switched to the UUID-targeted query `performSDPQuery(_:uuids:)`. The plain overload requests every attribute of every service.
- Made callback state one-shot and thread-safe, and used an explicit `IOBluetoothDeviceAsyncCallbacks` delegate. A test verifies the `sdpQueryComplete:status:` selector exists.
- Split errors into: query failed to start, no callback, SDP error, and service missing.

**Every retry ended the same way:** the query started, no callback arrived within 20 s, and IOBluetooth reported the baseband link down both before and after.

**What the logs and traces showed:**

- `bluetoothd` logs showed our Classic session registering, but no observable remote SDP exchange.
- The PacketLogger GUI recorded 0 HCI/ACL packets because it lacked admin rights.

**Gadgetbridge check.** The Fit 4 is a `HuaweiBRCoordinator` device: Bluetooth Classic with the same SDP UUID. There is no transport difference to copy.

**Resolution.** The new `diagnose` command showed:

- Bluetooth permission was `allowedAlways`.
- macOS already held 12 cached service records, including the Huawei service on **RFCOMM channel 16**, refreshed that day.

The CLI now uses the cached record and falls back to a fresh SDP query only when it is missing. The next `probe` succeeded on the first try. Why a fresh query from this process never calls back is still unexplained, but it is no longer on the critical path.

## 2. Matching the Fit 4's auth branch

The LinkParams reply (auth version 1, support type 4, tags `08`/`0c` absent) mapped onto Gadgetbridge's path:

DeviceStatus → SecurityNegotiation with auth mode 4 → HiChain3 → PIN → `GetHiChainRequest` op 1, then op 2.

Two problems in our port came out of comparing it line by line with Gadgetbridge, before any live attempt:

- The coordinator **failed closed on the missing `08`/`0c` tags**; Gadgetbridge defaults both to 0.
- First bind **persisted the op-2 session key** as the long-term secret. Gadgetbridge stores the op-1 authToken (`supportProvider.setSecretKey` → `authkey`) and uses it as the PSK base for every later op 2, so every reconnect would have failed. The synthetic test peer shared the same wrong assumption and was corrected too.

The negotiation, PIN-decryption, HiChain JSON and transaction-encryption code otherwise matched field for field.

## 3. Live attempts

A consent-gated `pair --confirm-same-account-pair` command and the redacted `HUABRIDGE_TRACE` were added. Each attempt was made once; the trace was read and the fix made offline before the next.

| Attempt | Got as far as | Failure | Fix |
|---|---|---|---|
| 1 | HiChain op 1 step 1 reply | Foundation JSON format error | Trace showed `last byte 0x00`; strip trailing NULs |
| 2 | op 1 complete (authToken saved as pending), op 2 complete with proofs verified | unexpected `01/3d` in the same batch as the op-2 result | WearStatus added to `ignorableUnsolicited`; new `resumeBind` intent to finish a bind from the pending token |
| 3 | resume op 2, proofs verified | timeout, pending not promoted | — (diagnosed next) |
| 4 | **authenticated**; encrypted capability discovery; `1a/05` sent | unexpected `37/04` | Trace showed the op-2 result echoes request ID 0 → match result frames by op code; DataSync push ignored |
| 5 | **reconnect** with the stored credential (no PIN); capabilities; `1a/05` sent | unexpected `0f/04` (Weather) | Account submission waits with `ignoreUnsolicited: true`; a timeout there reports `sentNoReplyBeforeTimeout` |

After attempt 4 the watch reported itself paired to the user, and the Keychain held a persistent credential. In attempt 5 negotiation returned `02`, meaning the watch recognised us as a known peer.

Afterwards the account ID source moved from Keychain to `HUABRIDGE_USER_ID` in `.env`. `diagnose` reported `credentialState: verified`, confirming the stored credential's account fingerprint matches the `.env` value.

## Safety held throughout

- No time, settings, sync, reset or account-switch command was sent.
- No reset prompt was accepted.
- Credentials are promoted only after the watch's HiChain proofs verify.
- Logs and docs carry masked or placeholder identifiers only.

## Still open

- Capture the `1a/05` reply with the final build (one reconnect).
- Verify Huawei Health on the phone reconnects to the watch.
- Optionally, explain the missing SDP callback with a `sudo` PacketLogger trace.
