# Plan: reading data from the Fit 4

Executed in November 2026. Recorded so the scope and the safety decisions stay traceable.

## Goal

Turn the pairing CLI into a reusable reader for everything Gadgetbridge can read from a Huawei
Watch Fit 4, keep the protocol code in reusable modules, document each data area, and store
sample outputs locally.

## Scope decisions (agreed with the user)

| Decision | Choice |
|---|---|
| Required replies (`file complete`, P2P acks, watch file offers) | allowed; files fetched last |
| Samples | `samples/` locally, git-ignored; docs and tests use synthetic data |
| Scope | all areas: device info, activity, sleep, workouts + VO₂max, alarms, watchfaces, apps, music, contacts, files, P2P |

## Steps

1. **Module split, no behaviour change.** `HuaweiWatchCore` (TLV, framing, crypto, HiChain,
   credentials, pairing state machine, capability discovery), `HuaweiWatchData` (readers),
   `HuaweiWatchMacBT` (transport), `HuaweiFitCLI` (command line). Commit `702ec30`.
2. **Capabilities and a push-aware channel.** Full Gadgetbridge command table; tolerant
   discovery; `HuaweiDataChannel` that decrypts replies/pushes, allows repeated request keys,
   and supports write-only sends plus a read-ahead queue for file bursts.
3. **Single-request readers.** Device, alarms, watchfaces, apps, music, contacts.
4. **Indexed readers.** Activity, sleep, workouts (VO₂max from `maxMET`).
5. **File downloads.** `2C` new sync and `0A` old sync, plus parsers for `sequence_data`,
   stress RRI, ECG, GPS and PDR; raw files stored under `samples/`.
6. **P2P dictionary.** Frame/ack handling and capability-gated temperature, HRV, emotion and
   sleep-apnea classes.

Documentation lives in `docs/data/`; offline tests in `DataReaderTests.swift`; the CLI entry
point is `fetch <area> --device …`.

## Safety rules applied

- `fetch` never binds and never sends the account command; it needs the verified credential.
- Reads only. The only writes are the replies the protocol requires.
- Files last, one live attempt per step, fixes made offline between attempts, no automatic
  retries.
- No Bluetooth address, account ID, keys, serial or health values in commits or docs.
- Huawei Health reconnection is checked by the user after the first file run.
