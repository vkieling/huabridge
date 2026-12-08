# Honor MagicWatch 2 observations

The evidence behind the verified `honor-magic-watch-2` row
(`crates/huabridge-devices/src/registry.rs`). The run followed
[`verification.md`](verification.md); this page records what the watch answered without an
address, account id, serial, device name or health value.

Registry row:

- id `honor-magic-watch-2`, display name `Honor MagicWatch 2`, pattern `honor magicwatch 2-`;
- Bluetooth Classic over the **Huawei** SDP UUID (`HonorMagicWatch2Coordinator` extends
  `HuaweiBRCoordinator`);
- `auth_hint: Legacy`, `transactions_encrypted: false`
  (`HonorMagicWatch2Coordinator.isTransactionCrypted()` returns `false`);
- `Support::Verified`, `QuirksSource::Observed`, `Quirks::HONOR_MAGICWATCH_2`;
- no published screen resolution is recorded, so `watchface_screen` stays `None` and the live value
  comes from `27/01` alone.

## Observations

Each observation is a fact one live run produced, not an inference from the Fit 4.

| Observation | Evidence |
|---|---|
| The `01/01` LinkParams reply carries tags `01`–`05` only; tag `07` (device support type) is absent. The client defaults the absent type to `0x00`. | The reply's tag list in the redacted trace; the report's `linkParameters.deviceSupportType` is `0`. |
| The negotiated path is the legacy `01/13` digest, not HiChain Lite or HiChain 3. | The report's `session.authenticationPath` is `legacy`; `authenticationMode` is `0`. |
| The watch advertises neither `1a/05` nor `1a/06`; the account step skips itself from the capability answer and the pair still completes. | The capability map has no `0x1a` service; the report's account response is `notAdvertised`. |
| A legacy `pair` sends the one `01/05` set-time after authentication. Reads never send it. | The pair trace's single `01/05` line; the policy's legacy set-time exception (`huabridge_proto::policy`). |
| A new area connection 0.5 s after the previous one closed is refused; 1.5 s is accepted every time. | Repeated area runs, first at the Fit family's 0.5 s pause and then at the session default 1.5 s. |
| The post-authentication payloads are plaintext. | The report's `transactionsEncrypted.observed` is `false`, matching the profile's `expected: false`. |
| SDP returns the Huawei UUID with an RFCOMM channel present. | `services --json`: `found: true` for the Huawei UUID; the report prints `rfcommChannelPresent: true`. |
| One bind succeeded, and later runs reconnected with the stored credential. | The report's `session.status` is `ok` with a resume/reconnect intent after the first bind. |
| The device, activity, sleep and workouts areas read successfully. | One `fetch` per area against a fresh sample root. |

The remaining areas were not part of this pass. In particular the capability answer drops music and
watchface management, so those areas are `skipped` by the watch's own gate rather than untried.

## Quirks

Four flags live in `Quirks::HONOR_MAGICWATCH_2` (`crates/huabridge-devices/src/quirks.rs`); each
cites this page. Only the last one is read by a consumer today, and the others say so on the field:

| Flag | Read by | Why it stays a flag |
|---|---|---|
| `link_parameters_without_support_type` | none | The absent tag already defaults to `0x00` in `huabridge_proto::codec::link`, so the legacy path follows from the reply; the flag documents which reply this model sends. |
| `no_account_service` | none | `huabridge_session::connect::flow::submit_account` reads the capability answer, so the skip is automatic; the flag records that the watch really has no `1a/05`. |
| `set_time_once_at_pair` | none | `huabridge_proto::policy` allows the one set-time for `Intent::Pair` on the legacy path; the flag records the live behaviour. |
| `long_pause_between_area_connections` | **gated**: `AppState::live_area_pause` (`apps/desktop/src-tauri/src/state/mod.rs`) | The desktop live sync waits the session's 1.5 s default instead of the Fit family's 0.5 s for a verified row carrying this flag. |

The Fit 4's flags are deliberately off: none of them was observed on this model.

## 9. Results template

```markdown
### Model verification: Honor MagicWatch 2 (`honor-magic-watch-2`)

- Date / region / firmware: 2026-12 (pairing and read work in this checkout) / not recorded /
  not recorded
- Registry row: support=verified, family=other,
  quirksSource=observed
- Registry row: transport=classic, SDP=huawei,
  source=devices/huawei/honormagicwatch2/HonorMagicWatch2Coordinator.java
- The reference client: isTransactionCrypted=false, supportsHiChainPake=absent
- SDP: expectedRecordFound=true, rfcommChannelPresent=true
- Session: status=ok, intent=reconnect (after one firstBind),
  authPath=legacy
- LinkParams: supportType=0 (tag `07` absent), authVersion=not recorded,
  authMode=0
- Encryption: observed=false, negotiatedMethod=not applicable (plaintext),
  expected=false (profile)
- Capabilities: services and commands as reported; `1a/05`/`1a/06` absent
- Steps: linkParameters, deviceStatus, negotiation, authenticating, capabilities,
  accountSubmitted (`notAdvertised`), productInformation
- Account submission: notAdvertised

| Area | Result | Records | Gate / note |
|---|---|---|---|
| capabilities | ok | — | the watch's own answer |
| device | ok | — | |
| activity | ok | read | |
| sleep | ok | read | |
| workouts | ok | read | |
| alarms | not run | — | not part of this pass |
| watchfaces | skipped | — | no `0x27` service |
| apps | not run | — | not part of this pass |
| music | skipped | — | no `0x25` service |
| contacts | not run | — | not part of this pass |
| p2p | not run | — | not part of this pass |
| files | not run | — | not part of this pass |

**Deviations and quirks.** LinkParams without support type, no account service, the one pair
set-time and the 1.5 s area pause are recorded in `Quirks::HONOR_MAGICWATCH_2`; the architecture
table says which one is gated. No Fit 4 quirk reproduced.

**Follow-ups.** The areas above were not run; a later pass can add them without changing the tier.
Files stay last and still need the phone reconnect check from `verification.md` §6.

**Verdict.** Promote to verified — SDP, one bind plus a stored-credential reconnect, the legacy
selector, the advertised areas and the quirk set all hold; the caveats above are untried areas, not
failures.

**Privacy check.** No address, account id, serial, key, nonce, device name or health value; no
trace, `samples/`, PacketLogger capture or credential file attached.
```

## Related documents

- [`verification.md`](verification.md) — the runbook and the §9 template.
- [`README.md`](README.md) — the registry table and support tiers.
- [`../../docs/architecture.md`](../architecture.md) — the model-quirks table.

## Music upload

A live upload of a 55 s MP3 (880,266 bytes, about 120 KB/s, one connection) works without `0x28`
being advertised: `28/02` is accepted, every `28/05` chunk request is answered, `28/07` is
acknowledged and the watch asks for the title and artist with `25/09`.

The watch adds the track to its library only if the host keeps the link open after the `25/09`
reply. The first live upload closed about 50 ms after that reply: the transfer was acknowledged but
the track never appeared, not after reopening the player and not after a restart, and `25/04`
reported no track frames. With `Quirks::keep_link_after_music_metadata` the upload keeps the link
for 10 s after the reply; the watch sent nothing in that time, and afterwards `fetch music` listed
the track (title, artist, file name, default playlist) and it played on the watch.
