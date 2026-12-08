# Simulator

`huabridge-sim` is an independent implementation of the watch side of the protocol: the watch's
authentication peers, its area responders, a deterministic dataset and the engine that wires them
together. It never touches Bluetooth and never reads a real credential. Everything it reports is
synthetic, including the device name, serial number, PIN and session keys.

It plays six models. `watch-fit-4` is the default and the verified development watch; `magicwatch2`
is the Honor MagicWatch 2, whose the reference client coordinator says its post-authentication transactions
are plaintext. `fit3`, `fit4pro`, `fit5` and `fit5pro` are experimental Fit family variants that
reuse the Fit 4 protocol under each model's identity. The next section explains what each model
changes; `SimModel` in `crates/huabridge-sim/src/model.rs` is the single switch.

Why independent: the simulator may use `huabridge_proto::{crc, frame, message, tlv, crypto, policy}`
but **not** `huabridge_proto::{auth, codec}`. A bug shared with the client's codecs or auth state
machines therefore cannot make a replay test pass twice (`docs/architecture.md`).

## What it models

- **Link and framing.** `01/01` link parameters (protocol 2, slice 1022, MTU 666, auth version 1,
  support type 4, no tags `08`/`0c`), the negotiated reply slice size, `FrameDecoder` reassembly and
  `frame::encode` fragmentation.
- **Authentication.** The HiChain classic peer (`auth/hichain_classic.rs`) with the Fit 4 quirks
  from `docs/fit4-connection-flow.md`: NUL-terminated JSON and a zeroed op-2 result request ID.
  The PIN is a fake six-digit value (`123456`); the stored `authToken` is 32 bytes of `0x5a`.
  The legacy (`01/13`) and HiChain Lite peers exist and are replay-tested against the S1 fixtures.
  The engine selects the classic path for every model and every scenario except `hichain-lite`,
  which selects the Lite peer (`01/2c`, `01/13`, `01/0f`, `01/0e`) and support type `0x02`.
- **Transaction envelope.** On the Fit 4, once the peer has a session credential the engine opens
  an `EnvelopeCipher` with the negotiated support type (4, which always seals with AES-GCM) and
  answers every encrypted request with an encrypted reply; `01/07` and `01/08` refuse a plaintext
  request with `0x7F = 0x000186AA`, like the real watch. The MagicWatch 2 never opens the
  envelope and answers every request in plaintext.
- **Areas.** Capabilities (`01/02`, `01/03`, `01/37`), device (`01/07`, `01/08`, `01/31`, `01/35`,
  `01/3D`, plus `01/05`, `01/3E`/`01/3F` and `01/10` answered for raw-frame tests), activity
  (`07/03`, `07/0A`, `07/0B`), sleep (`07/0C`, `07/0D`), workouts (`17/15`, `17/07`, `17/08`,
  `17/0A`, `17/0C`, `17/14`, `17/16`), files (`2C/*`, `0A/*`), P2P (`34/01`) and alarms,
  watchfaces, apps, music and contacts. Payload layouts live in `docs/data/`.
- **Event alarms.** `08/03` reports the configured list (empty on the observed Fit 4) and `08/01`
  replaces the whole list, keeping each item's fields exactly as received. `SimConfig::with_event_alarms`
  seeds siblings and unknown tags; `with_alarm_write` models success, an applied write with no reply,
  a success reply that keeps the old list, a readback that drops or changes a sibling, a reordered
  list, and a refusal. `with_alarm_write_advertised(false)` proves the client's `08/01` capability
  gate fails closed. These are opt-in and never change the exported fixtures.
- **Pushes.** `01/3D` WearStatus in the op-2 result batch; `37/04` DataSync and `0f/04` Weather in
  the `1a/05` batch (`areas::other::account_pushes`).
- **Policy.** Every incoming host-to-watch command is checked with
  `huabridge_proto::policy::is_allowed` for the configured intent (the `1a/05` account submission is
  allowed for every authenticated intent). A refused command is recorded in
  `SimWatch::violations()` and closes the link, so
  tests in other crates can assert `violations()` stays empty on healthy paths. `SimWatch::served_commands()`
  lists the post-authentication commands in arrival order, which is how the account and area
  ordering tests run. `SimWatch::account_submitted()` reports whether this connection received
  `1a/05`.
  By default the virtual watch accepts whatever any documented intent may send (`probe`, `pair` or
  any `fetch` area); `SimConfig::with_intent` narrows it to one intent, which is how the engine
  tests prove that one area's lease cannot send another area's commands.
- **File transfers.** The `2C`/`0A` state machines, including the Fit 4 quirks: the dictionary id is
  required on `2C/04`, the old PDR file answers `2C/01` without a file id, and `sequence_data`
  holds only stale nights.

## Models

`SimModel` selects the watch, separately from `Scenario`. Adding a model is adding one row to
`SPECS` in `crates/huabridge-sim/src/model.rs`; the helper, CLI, desktop picker and handler all read
that row.

| `--model` | Bluetooth name | LinkParams support type | Auth path | Transactions | Quirks |
|---|---|---|---|---|---|
| `watch-fit-4` (default) | `HUAWEI WATCH FIT 4` | `0x04` | classic HiChain (auth mode 4) | AES-GCM envelope | `Quirks::WATCH_FIT_4` |
| `fit3` | `HUAWEI WATCH FIT 3-XX31` (fake suffix) | `0x04` | classic HiChain (auth mode 4) | AES-GCM envelope | Fit 4 behaviour; registry row unverified |
| `fit4pro` | `HUAWEI WATCH FIT 4 Pro-XX41` (fake suffix) | `0x04` | classic HiChain (auth mode 4) | AES-GCM envelope | Fit 4 behaviour; registry row unverified |
| `fit5` | `HUAWEI WATCH FIT 5-XX51` (fake suffix) | `0x04` | classic HiChain (auth mode 4) | AES-GCM envelope | Fit 4 behaviour; registry row unverified |
| `fit5pro` | `HUAWEI WATCH FIT 5 Pro-XX52` (fake suffix) | `0x04` | classic HiChain (auth mode 4) | AES-GCM envelope | Fit 4 behaviour; registry row unverified |
| `magicwatch2` | `HONOR MagicWatch 2-XX11` (fake suffix) | none (the client defaults to `0x00`) | legacy `01/13` digest (auth mode 0) | **plaintext** | `Quirks::NONE` |

In process: `SimConfig::for_scenario(scenario).with_model(SimModel::MagicWatch2)`. The helper and
CLI accept `--model fit3` / `--sim-model fit3` (and the registry-id spellings `watch-fit-3`,
`watch-fit-4-pro`, `watch-fit-5`, `watch-fit-5-pro`); the desktop app persists the choice in its
App settings demo section. `with_model` replaces `link_parameters` with the model's own reply, so a
test that needs another link shape sets `SimConfig::link_parameters` afterwards.

### MagicWatch 2: evidence and uncertainty

- **Transport and profile.** `HonorMagicWatch2Coordinator` extends `HuaweiBRCoordinator` (Classic,
  Huawei SDP UUID) and overrides `isTransactionCrypted()` to `false`. The registry row is
  `honor-magic-watch-2`: `verified: false`, `Quirks::NONE`, `transactions_encrypted: false`
  (`docs/devices/README.md`).
- **Authentication path.** A live `01/01` reply from a real Honor MagicWatch 2 carried tags
  `01`–`05` only: no `07` (support type), `08`, `09` or `0c`. The reference client
  (`LinkParams.Response`) defaults an absent support type to `0x00`, which means the legacy
  `01/13` digest: no `01/33` negotiation, no PIN, no bond (the reference client's normal mode
  bonds BLE/AW devices only, never a Classic watch on this path), and the host keeps its own
  16-byte credential as the session key. The simulator plays exactly that through
  `crate::auth::legacy::LegacyPeer`.
- **One set-time during `pair`.** After authentication the reference client's normal mode sets the
  clock before reading the product info, battery and capabilities. `pair` on the legacy path sends
  `01/05` once (user-approved exception, `huabridge_proto::policy`), and the simulator answers it
  with the instant it stored and records it (`SimWatch::time_set()` / `SimWatchHandle::time_set()`).
  A Fit 4/HiChain `pair` and every read never send it.
- **The account command is not advertised.** The same live capability answer carried service
  `0x1a` without commands `05` and `06`, so `pair` sends nothing for the account and reports
  `notAdvertised` (`accountSubmitted: false`), as the reference client's
  `SendExtendedAccountRequest` does. The first legacy bind promotes its pending credential once
  the watch's digest verifies (`PromotionEvidence::LegacyAuthenticationVerified`), so the
  following read reconnects.
- **Plaintext transactions.** The engine never opens `EnvelopeCipher` for this model. Every area
  request and reply stays plaintext, and `01/07`/`01/08` are answered in the clear instead of
  returning `0x000186AA`. A sealed request arriving on a plaintext model is a client that ignored
  `transactions_encrypted`: the engine flags it (`SimWatch::sealed_on_plaintext_model()`), records
  no envelope, and closes the link. The Fit 4 keeps the opposite behaviour, so a test can compare
  the two.
- **No Fit 4 quirks.** No account command is sent at all, so the Fit 4's `37/04` DataSync or
  `0f/04` Weather pushes never appear (`SimWatch::account_pushes_sent()` is 0), and the device
  reads do not require the envelope. The session limit and music/watchface behaviors are never
  armed by the model; they remain opt-in `SimConfig` models for tests.
- **Capabilities.** The map is the live answer, exactly
  `01 02 04 07 08 09 0a 0b 0c 0f 16 17 18 19 1a 20 25 27 2a 2b 2e 32`: the Fit 4's `0x14`,
  `0x1b`, `0x30`, `0x34` and `0x35` are removed, while music (`0x25`) and watchfaces (`0x27`,
  plus the legacy `0x0f` gate) stay. Their command sets also follow the live answer (`25` =
  `02 04`, `27` = `01`), and the account service keeps neither `1a/05` nor `1a/06`. It advertises
  only expanded bit 107. Activity, heart rate, sleep and workouts stay advertised.
  `fetch contacts` reports `Skipped` from the watch's own capability answer, and `fetch files`
  does too: the watch has no `0x2C` and no dictionary-sleep bit, so the files area skips before
  probing new sync instead of timing out on `2C/01`.
- **Dataset.** The same deterministic generator, then trimmed to 7 days and given the model's fake
  identity (`MagicWatch 2 SIM`, `SIM-HW-MW2`, `SIM-9.0.0.2`, serial `SIM0000000002`, battery 71 %).
  The TruSleep dictionary file is cleared because bit 143 is not advertised. Every value is still
  synthetic and inside the documented LiteOS-era ranges.

### Fit family: evidence and uncertainty

`fit3`, `fit4pro`, `fit5` and `fit5pro` are **experimental**. They are modelled on the verified
Fit 4 because the reference client has no model-specific code for them:

- **Coordinators.** `HuaweiWatchFit3Coordinator` (Fit 3 support `f2c360ae8a`, SpO₂ chart fix
  `2a1dc9fca3`), `HuaweiWatchFit4ProCoordinator` (shared with the Fit 4, `dcb6f6fa59`) and
  `HuaweiWatchFit5Coordinator`/`HuaweiWatchFit5ProCoordinator` (coordinator only, `a6a1188a11`) all
  extend `HuaweiBRCoordinator`. None overrides `isTransactionCrypted()`, `supportsHiChainPake()`,
  the authentication path, the quirks or the capability table.
- **Names.** The name prefixes are `huawei watch fit 3-`, `huawei watch fit 4-`,
  `huawei watch fit 4 pro-`, `huawei watch fit 5-` and `huawei watch fit 5 pro-`, matched
  case-insensitively. The simulator advertises the uppercase form with an obviously fake suffix.
- **Protocol.** Every variant keeps the Fit 4's `0x04` support type, HiChain 3/auth mode 4
  handshake, AES-GCM transaction envelope, `01/07`/`01/08` encryption requirement, account
  submission and its two pushes, capability map (music, watchfaces and SpO₂ included) and 30-day
  dataset. Only the identity strings, battery and generated values differ.
- **Screen.** `27/01` reports the published panel resolution, `width = 408`, `height = 480`. Huawei
  lists `480 × 408` pixels for the Fit 3 (1.82 in, 347 ppi), Fit 4 Pro (1.82 in, 347 ppi), Fit 5
  (1.82 in, 347 ppi) and Fit 5 Pro (1.92 in, 328 ppi, same pixel count). This is an expectation
  the client compares against the live answer; the Fit 4 and MagicWatch 2 keep the historical
  synthetic `390 × 450` the exported fixtures carry.
- **Identity and seed.** Each variant has fake `01/07` strings (`Watch Fit 3 SIM`, `SIM-HW-FIT3`,
  `SIM-1.0.0.3`, serial `SIM0000000003`, and so on), its own battery level and its own seed XOR
  (`dataset_seed_offset`), so two variants never produce identical synthetic values. The Fit 4 and
  MagicWatch 2 use offset `0`, which keeps `fixtures/sim/` byte-identical.
- **Registry rows.** A front end resolves the advertised name through the registry exactly as it
  would live: `huawei-watch-fit-3`, `huawei-watch-fit-4-pro`, `huawei-watch-fit-5` and
  `huawei-watch-fit-5-pro`, all `verified: false`. On a base without the Fit 4 Pro row, the shared
  Fit 4 row answers through its `huawei watch fit 4 pro-` pattern. **Uncertainty:** an unverified
  row may still carry `Quirks::NONE`; device reads are still sealed because the profile's
  `transactions_encrypted` is true, so `01/07` succeeds and `Quirks::NONE` only disables the
  documented Fit 4 workarounds. A client that sent `01/07` plaintext would get the Fit 4's
  `7F = 0x000186AA`, exactly as a plaintext-transaction model would. The support tier for these
  rows comes from the device registry, not from the simulator.
- **Writes.** No variant is verified, so `music upload`/`delete` and watchface activation/deletion
  stay disabled at every front end until a real-watch run promotes the row
  ([`devices/verification.md`](devices/verification.md)).
- **Evidence gaps.** No Fit 3, Fit 4 Pro, Fit 5 or Fit 5 Pro link-params or `01/33` trace exists in
  this workspace. The shared Fit 4 protocol is the best-supported reading of the the reference client
  source; the first live `diagnose --report` per model must confirm transport, support type, auth
  path and every quirk before the model is called verified.

## Scenarios

| `--scenario` | Behaviour |
|---|---|
| `default` | Bound watch; the client reconnects with the stored `authToken` (op 2). |
| `first-bind` | Nothing stored: PIN fetch, op 1, then op 2. Issues the fixed `0x5a` test token, so a later `default` run reconnects with the credential the pairing command stored. |
| `resume-bind` | A pending `authToken` only (op 1 finished, op 2 did not): op 2, then promotion. |
| `forgotten-step1` | A bound watch that forgot this Mac: the first op-2 step is refused with `errorCode` -1 (live 2026-11-23), so a read reports a stale pairing and `pair` rebinds. |
| `bad-proof` | The watch's first op-1 proof is corrupted; the client must stop before binding. |
| `phone-busy` | The link never answers link parameters and closes on the first write. |
| `drop-mid-file` | The link vanishes after about half of the first file's bytes. |
| `slow-link` | Every write arrives in 64-byte chunks, 10 ms apart (about 6.4 KB/s). |
| `unknown-model` | Different name/model and fewer capabilities (workouts, music, three expanded bits). |
| `hichain-lite` | A HiChain Lite watch: support type 2, PIN, `01/13` challenge, `01/0f`/`01/0e` bond. |
| `drop-after-link-parameters` | The link closes right after the `01/01` reply. |
| `drop-mid-handshake` | The link closes after 700 host bytes, inside the HiChain op-1 exchange. |
| `drop-after-first-read` | The link closes after the first post-authentication command's reply. |
| `truncated-reply` | The first reply batch is cut to 8 bytes and the link stays open (a deadline, not a close). |
| `duplicated-reply` | The first reply batch is written twice, so the host must not accept the duplicate. |
| `pushes-before-reply` | An unsolicited `37/02` precedes every session reply in the same batch. |
| `pushes-next-batch` | That push is held until the next session reply batch instead. |
| `session-cut` | The account-judgment cut after 12 served commands unless `1a/05` arrives. |

The fault scenarios are deterministic: all of them are derived from the connection's own input
bytes, never from a clock or the OS. `--seed` still controls the synthetic dataset, PIN IVs,
nonces and envelope IVs. A scenario only changes the watch's behaviour; request/reply shapes stay
documented, so the client follows the same path whether the virtual watch is healthy or faulty.

`session-cut` models the live Fit 4's account judgment for a client that does **not** submit
`1a/05` (for example `--no-submit-account` in a diagnostics run). It counts served
post-authentication commands instead of the live ~26 s, exactly like
`SimConfig::with_session_limit`, and a `1a/05` on the connection disarms it.

### Config-driven faults

Every scenario is a preset over the same options, which an in-process test can arm directly:

| Option | Fault |
|---|---|
| `with_link_fault(LinkFault::AfterBytes(n))` | Deliver at most `n` host bytes, then close. The tail of the crossing write is lost, so a partial frame can reach the watch. |
| `with_link_fault(LinkFault::AfterFrames(n))` | Reply to `n` decoded host messages, then close after the last reply. |
| `with_link_fault(LinkFault::AfterStage(LinkStage::…))` | Reply to the first request of that stage (`LinkParameters`, `DeviceStatus`, `Negotiation`, `Authentication`, `Capabilities`, `Account`, `Session`), then close. |
| `with_reply_fault(ReplyFault::Truncate(n))` | Write only `n` bytes of the first reply batch and stay open. |
| `with_reply_fault(ReplyFault::Duplicate)` | Write the first reply batch twice. |
| `with_push_fault(PushFault::BeforeReply)` | Put an unsolicited `37/02` at the front of every session reply batch. |
| `with_push_fault(PushFault::NextBatch)` | Hold that push and prepend it to the next batch. |
| `with_bonded(bool)` | HiChain Lite only: the watch already holds this host's 16-byte credential (`true` for a reconnect). |

A scenario's preset never overrides an option the caller set, so a test can start from
`hichain-lite` and tighten one fault. `SimWatch::new` applies the preset, which means the helper,
the fixture export and an in-process test take the same path.


In-process tests can also inject unsolicited `37/01` pushes into a music upload with
`SimConfig::with_upload_pushes` (one `UploadPushPoint` per position: before the file-info ack,
between chunks, before `25/09`, while the host waits) or `with_upload_push_flood` (more than the
skip limit). Both are off by default, so exported fixtures are unchanged.

`SimConfig::with_injected_pushes` injects arbitrary unsolicited watch messages into a named request's
reply batch. Each `InjectedPush` names the request (`25/04`/`25/05` for the music reads) and the
pushed `service`/`command` (`34/01`, DataSync `37/02`, …), one copy by default; the pushes travel
sealed with the reply and the host must skip them without answering. `SimWatch::injected_pushes_sent()`
reports how many reached the wire. The CLI exposes the same fault for the pre-upload reads with the
repeatable, simulator-only `--sim-push SERVICE/COMMAND` flag (hex, for example
`--sim-push 34/01 --sim-push 37/02`). Both are off by default.

`SimConfig::with_upload_round(UploadRound::FIT_4)` makes the virtual watch ask for the live Fit 4's
shape: 935-byte `28/06` sub-packets and 7,480-byte `28/05` rounds (eight sub-packets). It replies
with the next `28/05` only once the whole requested range is stored, which is what makes a round
one batch on the host side. The default stays the synthetic 4,096-byte unit and request, so
exported fixtures do not change.

### HiChain Lite (`--scenario hichain-lite`)

The scenario plays a watch that negotiates support type `0x02`; the `01/33` reply is tag `02 = 01`
before a bind and `02` after one, so the client's selector dispatches `AuthPath::HiChainLite`. The
engine then uses `auth/hichain_lite.rs`, not the classic peer:

- first bind (`with_bonded(false)`, the default): `01/2c` PIN, `01/13` challenge, `01/0f` bond
  parameters with status `0x00`, `01/0e` bond. The 16-byte credential the client generated is the
  transaction key, and the support-type-2 envelope is AES-CBC;
- reconnect (`with_bonded(true)`): the watch reports bond status `0x01`, and the same exchange runs
  with the stored 16-byte credential. `LiteFlow` distinguishes the intent: a first bind refuses a
  status-`0x01` watch and a reconnect refuses a status-`0x00` one, so the two configs cannot be
  mixed up.

The client promotes the pending Lite credential when the watch accepts it in `01/0e`
(`PromotionEvidence::HiChainLiteBondAccepted`). That is the Lite counterpart of the classic op-2
promotion: the bond acknowledgement is the only watch-side proof in that path, and the session key
is the same credential. An interrupted Lite bind leaves a pending record; a later `pair` cannot
resume it (there is no op-1 token), so it restarts and replaces that record instead of being blocked
by `PendingCredentialExists`.

The helper/CLI accept the scenario like any other. A second connection in a test is a new
`SimConfig` with `with_bonded(true)` and the same credential store.

### Authentication pushes (`SimConfig::with_auth_pushes`)

`SimConfig::with_auth_pushes(AuthPushes)` models the watch that sends DataSync pushes before the
session key exists (`docs/data/fit4-observed.md` quirk 14). It is off by default.

- **Where.** Every handshake reply batch (link parameters, device status, negotiation and each
  HiChain step) carries the configured number of `37/01` and `37/02` pushes. They are appended before
  the sim opens its own envelope, so they are pre-key for the client as well.
- **Shape.** Each push is a well-formed transaction envelope (`7c` marker `01`, a 12-byte IV and
  synthetic ciphertext) that no client key can open, with roughly the live sizes (96 and 128 bytes
  of ciphertext). The bytes are deterministic and fake; the real pushes were sealed for the phone's
  key and their body was never captured.
- **Counts.** `AuthPushes::FIT4` sends one copy of each per step, the 2026-11-23 shape;
  `AuthPushes::FLOOD` sends 70 `37/01` copies per batch, more than a client may skip, so the session
  must stop with `TooManyUnmatchedMessages` instead of reading pushes for ever.
- **Observation.** `SimWatch::auth_pushes_sent()` / `SimWatchHandle::auth_pushes_sent()` report how
  many pushes the connection sent, so a test can prove they really were on the wire.

Nothing here changes the fixture export while the option is off (`SimConfig::default()`).

### Account judgment (`SimConfig::with_session_limit`)

**`SimConfig::with_session_limit(commands)`** models the Fit 4's account judgment
(`docs/data/fit4-observed.md` quirk 8). Without the `1a/05` account submission the live watch ended
every connection about 26 s after it opened; the submission makes it stay. A synchronous engine has
no clock, so the live timer becomes a count of served post-authentication commands:

- once the connection served `commands` commands and no `1a/05` arrived, it ends the way the live
  cut did: an upload gets the plaintext `28/06` burst and silence (the same
  `UploadCutoff::AfterBytes` machinery), and every other command gets a `7f = 100004` refusal that a
  resumable reader reconnects from;
- a `1a/05` on the connection disarms the limit for the rest of it, and
  `SimWatch::account_submitted()` reports it;
- `None` (the default) keeps the unlimited connection the exported fixtures describe, because the
  default scenario is also the fixture export and conformance path. Tests arm the model with
  `with_session_limit`; `--scenario session-cut` is the same model with a 12-command window.

`without_answer(service, command)` makes the virtual watch ignore one command, so a client step
times out while the link stays usable; it models the Fit 4 ignoring a request it does not
implement.

Nothing here changes the fixture export while the model is off (`SimConfig::default()`).

Seed and clock are configurable (`--seed`, `--now`); the defaults (`0x5eedf17a`,
`2023-11-14T22:13:20Z`) make every test repeatable. Randomness comes from
`huabridge_proto::crypto::random::SeededRandom`, never from the OS.

## Ways to run it

### In-process

```rust
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SimTransport, SimDiscovery};
use huabridge_sim::Scenario;

let (transport, watch) = SimTransport::start(SimConfig::for_scenario(Scenario::Default))?;
// transport implements huabridge_transport::Transport; watch exposes state/violations.
let discovery = SimDiscovery::new(); // one Fit 4 at AA:BB:CC:DD:EE:FF
// SimDiscovery::for_model(SimModel::MagicWatch2, Scenario::Default) for the plaintext model
// SimDiscovery::for_model(SimModel::WatchFit3, Scenario::Default) for a Fit family variant
```

`SimTransport` needs a Tokio runtime, puts the engine on the watch end of a `MemoryLink` and
returns the client end. Dropping it aborts the engine task.

### As a helper process

`huabridge-sim-helper` speaks the same NDJSON protocol as the macOS Bluetooth helper
(`docs/helper-protocol.md`) on stdio, so `SwiftHelperTransport` and the session layer can be tested
end to end:

```sh
cargo run -p huabridge-sim --bin huabridge-sim-helper -- --scenario default --seed 7
cargo run -p huabridge-sim --bin huabridge-sim-helper -- --model magicwatch2
cargo run -p huabridge-sim --bin huabridge-sim-helper -- --model fit4pro
cargo run -p huabridge-sim --bin huabridge-sim-helper -- --scenario hichain-lite
cargo run -p huabridge-sim --bin huabridge-sim-helper -- --scenario truncated-reply
cargo run -p huabridge-sim --bin huabridge-sim-helper -- --scenario session-cut
```

`--scenario session-cut` only shows the cut when the client does not submit `1a/05`; run the CLI's
simulator mode with `--no-submit-account` (a diagnostics run) to reproduce it. `--scenario
hichain-lite` is a first bind; a reconnect needs a watch that already holds the credential, which
the helper does not model across `open` calls (see "Known gaps").

It answers `hello`, `diagnose`, `paired_devices`, `scan`, `services`, `open`, `write` and `close`
from the simulator. `open` returns MTU 244; `write` feeds the engine and returns its bytes as
`data` events. stdin EOF closes the channel and exits 0.

### Replay the user's own raw files

`--sim-files <dir>` serves the raw files a real `fetch` stored instead of the generated ones, so a
parser can be regression-tested against the user's own bytes without a watch:

```sh
cargo run -p huabridge-sim --bin huabridge-sim-helper -- --sim-files samples/20261121-234500
```

- `<dir>` is one run directory (`meta.json` plus `raw/`) or its `raw/` child. `meta.json` supplies
  the `since`/`until` window (ISO 8601, or epoch seconds); that window also dates the generated
  dataset, so the areas that are not replayed line up with the ones that are.
- Only the names `docs/data/samples.md` lists are replayed: `sequence_data.bin`,
  `rrisqi_data.bin`, `ecg_analysis_data.bin`, `sleep_state.bin`, `sleep_data.bin`,
  `<number>_gps.bin` and `<number>_pdr.bin`. Every other request, and every name the run did not
  capture, keeps the generated dataset; a request missing from both gets the normal no-data answer.
- A directory inside the repository's `fixtures/` is refused, because fixtures are checked in.
- The helper prints one line saying replay data is private. Nothing else is printed: no file name,
  no device name from `meta.json`, no value. Diagnostics are counts and byte sizes only.
- In process, load the same directory with `huabridge_sim::replay::ReplayStore::load` and pass it to
  `SimConfig::with_replay`.

`--sim-files` is a helper-mode flag; `export` rejects it.

### Fixture export

```sh
cargo run -p huabridge-sim --bin huabridge-sim-helper -- export --out /tmp/sim-fixtures
```

writes one fixture suite per area (`capabilities.json`, `device.json`, …, `p2p.json`). Each
suite has `schema: 1`, `suite: "sim.<area>"` and:

1. a `<area>-dataset` case with the dataset ground truth for that area: counts and values, the
   file-sync flags, wear/connect TLVs, the `17/0A`/`17/0C`/`17/14`/`17/16` pages of the replayed
   workout, SHA-256 and lengths for the directly addressable files, and per-workout GPS/PDR
   lengths, point counts and first/last points;
2. one case per request with the **decrypted** request payload (`input.payloadHex`), the
   service/command and the **decrypted** reply batch (`expected.services`, `expected.commands`,
   `expected.payloadsHex`). The payloads are byte-identical to what the readers and
   the documented packets send, so the conformance suite compares requests as well as
   replies.

The file suite drives complete transfers instead of isolated requests, because each step depends
on the previous reply:

- `2C` (`file-*`, `stress-*`, `gps-<n>-*`, `pdr-<n>-*`): `init`, `info`, one
  `block-NNN` per `min(remaining, 1022)`-byte block (the block size from the `2C/03` reply), then
  `complete`. Every block of `sequence_data`, `rrisqi_data.bin` and the GPS/PDR tracks of two
  workouts (the first and the longest) is present, so the client can reassemble and hash the
  whole file. `sequence_data` block requests repeat dictionary `700013`.
- `0A` (`legacy-*`): `init`, `parameters`, then `info`/`block-NNN`/`complete` for both
  `sleep_state.bin` and `sleep_data.bin`. The responder numbers `0A/05` packets from zero for
  every block, exactly as documented, so replaying the export reproduces the observed
  packet-number mismatch on the second block.

`01/03` puts every advertised service inside one `0x81` (`DeviceConfig.SupportedCommands.Request`);
`27/06` asks one `83/04` name per installed face; `25/05` asks frame 0 with end index `0xffff`
and its reply echoes the page ordinal in top-level `01`
([`data/other.md`](data/other.md), "Page correlation"); and the P2P sequence is a two-byte short
. The dataset has no P2P `cmd 2` data page, so
no data case is exported and the dictionary request is answered with the documented empty ack.

Output is byte-identical for the same seed and clock; a different seed or clock changes the
dataset cases. `fixtures/sim/` is checked against a fresh export (`s3_export.rs`), so regenerate it
with the command above rather than editing a file. The export does not replay the handshake, which
the S1 fixtures already cover.

## Known gaps

- **Bluetooth-level behaviour is not modelled.** There is no RFCOMM, SDP, pairing confirmation,
  connection interval or packet loss; the helper reports an MTU and an RFCOMM channel as constants.
  Packet loss and link drops are modelled as whole-message faults (`LinkFault`), not as corrupt or
  reordered bytes inside a frame.
- **The `1a/05` reply was never captured** (`docs/fit4-connection-flow.md`, open points). By
  default the simulator replies with an empty TLV body and appends the two documented pushes, and a
  client must keep reporting "received but unclassified". `SimConfig::with_account_reply` can serve
  `AccountReplyModel::Synthetic` (`areas::other`), an obviously fake TLV body, so the diagnostic
  evidence run (`docs/evidence.md`) can prove it records a reply's tags and lengths end to end.
- **Health values are synthetic.** Counts and ranges follow `docs/data/fit4-observed.md`, but no
  value is copied from the development watch.
- **The legacy `01/13` path has a model.** The Honor MagicWatch 2 plays the live watch's `01/01`
  reply (tags `01`–`05`, no support type), so the client defaults to `0x00` and runs the legacy
  digest without a bond. HiChain Lite is reachable only through the `hichain-lite` scenario, which
  overrides the model's link reply. A live watch that turns out to be Lite can be reproduced, but
  the Lite credential lifecycle is proven offline only against the documented `01/0e` bond, not
  against a real watch.
- **The Lite bond status is a config flag, not learned state.** A new connection plays
  `with_bonded(false)` unless the test says otherwise, because the simulator has no watch-side bond
  table across connections. The helper always starts a fresh engine per `open`, so a helper-driven
  Lite sequence is a first bind each time.
- **The simulator does not enforce client deadlines or retries.** It reacts to what it receives; the
  Swift/Rust session layers own timing. The responder-level command limit (4096 per connection) is
  enforced.
- **ECG is disabled** unless the capability map advertises bit 106; the observed Fit 4 does not.
- **Contacts are unadvertised.** `03/02` is allowed by the policy but answered with the no-data
  result, which is what the engine does for any allowed command no responder implements.

## Privacy

The simulator's data, PIN, `authToken`, session keys and envelope key are constants chosen to be
obviously fake. They must stay that way: do not paste a real watch's values into a scenario, a
fixture or an issue. `HUABRIDGE_TRACE=1` still applies to the client side and prints tags, lengths
and JSON key names only.
