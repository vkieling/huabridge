# Architecture

This repository holds one implementation of the Huawei watch protocol with several front ends:
a Rust workspace (`crates/`, `apps/`), the macOS Bluetooth Classic helper (`macos/`) and the
shared documentation and fixtures. The watch is reached over Bluetooth Classic RFCOMM (Bluetooth
Low Energy later); nothing in this document requires a watch to build or test. The original Swift
CLI was removed in commit `e8412f6`; `docs/porting-map.md` keeps its map as history.

## Layout

```
Cargo.toml                 workspace: members, shared dependencies and lints
rust-toolchain.toml        pinned stable toolchain with clippy and rustfmt
clippy.toml                unwrap/expect/panic allowed in tests only
crates/
  huabridge-config/        environment-name compatibility and the one-time path migration
  huabridge-proto/         sans-IO wire protocol: CRC, TLV, frames, policy, trace, crypto,
                           auth state machines, codecs, file parsers
  huabridge-devices/       model registry: transport, auth hint, quirks
  huabridge-transport/     Transport/Discovery traits; memory link, mock, Swift helper client
  huabridge-session/       async orchestration: connect → auth → capabilities → readers
  huabridge-store/         SQLite store, Swift-compatible credential file, JSON export
  huabridge-sim/           virtual Fit 4: auth peers, area responders, dataset, engine
  test-fixtures/           dev-only loader for fixtures/*.json
apps/
  cli/                     `huabridge-fit` (Rust), parity with the Swift CLI plus `--sim`
  desktop/src-tauri/       Tauri 2 commands and events over session + store
  desktop/ui/              React + TypeScript + Vite + Tailwind
macos/                     macOS Bluetooth helper: HuaweiWatchMacBT (IOBluetooth transport) and
                           HuaweiBTHelper (NDJSON process)
fixtures/                  synthetic test vectors (Phase 0b)
docs/                      protocol and data documentation
scripts/check.sh           every offline gate in one command
```

## Crate dependency graph

An arrow means "depends on". There are no cycles and no crate depends on a front end.

```
huabridge-config   (leaf: every other crate may depend on it)

huabridge-proto
├── huabridge-devices
├── huabridge-transport
├── huabridge-session ── huabridge-proto, huabridge-devices, huabridge-transport
├── huabridge-store   ── huabridge-proto, huabridge-session
├── huabridge-sim     ── huabridge-proto, huabridge-transport
└── test-fixtures  (dev-dependency of every crate with fixture tests)

apps/cli                ── every crate above
apps/desktop/src-tauri  ── proto, devices, transport, session, store
```

Why the split:

- `huabridge-config` is the only place that knows the pre-rename names. It reads a `HUABRIDGE_*`
  variable with the old `HUAWEI_*` / `HUAWEI_FIT_*` name as a fallback (one deprecation line) and
  copies `~/.config/huawei-fit` and the `huawei-fit` data tree to their HuaBridge locations once,
  without moving or deleting the old tree. Every front end and library asks it for paths and
  switches instead of hardcoding a name.
- `huabridge-proto` is pure byte handling so it can run on any thread, in any order, and be replayed
  from fixtures. It has no I/O, no clock and no Bluetooth. (`huabridge-config` reads the process
  environment for the trace switch, as the Swift reference did.)
- `huabridge-transport` owns the only asynchronous boundary to hardware. `huabridge-session` never
  names a concrete transport.
- `huabridge-store` depends on `huabridge-session` only for the record and outcome types; the reverse
  dependency does not exist, so the session can be used without a database.
- `huabridge-sim` is an independent implementation of the watch side. **It must not use
  `huabridge_proto::auth` or `huabridge_proto::codec`.** If it shared the client's code, a symmetric
  bug could make a test pass twice. It may use `huabridge_proto::{crc, frame, message, tlv}`.

## Global rules

- Every crate has `#![forbid(unsafe_code)]`.
- No `unwrap`, `expect`, `panic!`, `todo!` or `unimplemented!` outside `#[cfg(test)]`; clippy
  enforces this (`clippy.toml` re-allows them in tests).
- Errors are `thiserror` enums, one per module.
- Library crates never print. Diagnostics go through `tracing`, redacted by
  `huabridge_proto::trace`: tags, lengths and JSON key names only.
- Types holding secrets implement `Debug` by hand with redacted output and zeroize where the
  dependency set provides `zeroize`.
- Every ported function has a doc comment naming its Swift and Java sources.
- JSON for the CLI and UI keeps the Swift key names (camelCase) so outputs can be diffed.
- `macos/` holds only the Bluetooth helper (`HuaweiWatchMacBT`, `HuaweiBTHelper`) and its tests.
  It contains no Huawei protocol code. The Swift CLI was removed once Rust parity was verified
  against a real watch, in commit `e8412f6`; the sources stay recoverable with
  `git show e8412f6^:macos/...`.

## Protocol contracts

These types and signatures are owned by the coordinator. Lanes implement behaviour behind them
and ask for changes instead of editing them.

### Messages, frames, TLV and CRC (`huabridge-proto`)

```rust
// huabridge_proto::message
pub struct Message { pub service: u8, pub command: u8, pub payload: Vec<u8> }
impl Message { pub fn tlv(&self) -> Result<Tlv, ProtoError>; }

// huabridge_proto::frame
pub fn encode(message: &Message, slice_size: u16) -> Result<Vec<Vec<u8>>, ProtoError>;
impl FrameDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Message>, ProtoError>;
}

// huabridge_proto::tlv
pub struct Tlv { /* ordered (tag, value) list */ }
impl Tlv {
    pub fn parse(data: &[u8]) -> Result<Tlv, ProtoError>;
    pub fn parse_with_limit(data: &[u8], maximum_value_length: usize) -> Result<Tlv, ProtoError>;
    pub fn first(&self, tag: u8) -> Option<&[u8]>;
    pub fn all(&self, tag: u8) -> impl Iterator<Item = &[u8]>;
    pub fn encode(fields: &[TlvField]) -> Vec<u8>;
    pub fn encode_empty_tags(tags: &[u8]) -> Vec<u8>;
}

// huabridge_proto::crc
pub fn crc16(bytes: &[u8]) -> u16;
```

`huabridge_proto::codec::link` holds the `01/01` exchange: `request()` builds the exact
Gadgetbridge frame, `parse()` returns a serialisable summary that reports the server-nonce
length but never the nonce, and `parse_typed()` returns the authentication inputs, defaulting
absent Fit 4 tags `08`/`0c` to `0x00`.

`encode` returns one frame when the body fits `slice_size` (244 by default, 1022 on the Fit 4)
and otherwise a `0x01`, `0x02`…, `0x03` fragment sequence of at most 256 frames.
`FrameDecoder` buffers partial reads, validates every CRC and reassembles fragments strictly in
sequence. Both are ports of `HuaweiProtocol.swift`.

### Command policy (`huabridge-proto::policy`)

```rust
pub enum Intent { Probe, Diagnose, Pair, Fetch(Area), UploadMusic, MusicManage, WatchfaceManage }
pub enum Area { Capabilities, Device, Activity, Sleep, Workouts, Alarms, Watchfaces,
                Apps, Music, Contacts, Files, P2p }
pub enum Direction { HostToWatch, WatchToHost }
pub struct Experiment(/* bit set */);
impl Experiment {
    pub const OFF: Self;
    pub const CONFIGURE: Self;         // --experiment-configure
    pub const MAIN_DEVICE: Self;       // --experiment-main-device
    pub const DATASYNC_REPLY: Self;    // --experiment-datasync-reply
    pub const GB_INIT: Self;           // --experiment-gb-init
    pub const fn with(self, other: Self) -> Self;
    pub const fn allows(self, service: u8, command: u8, direction: Direction) -> bool;
}
pub fn is_allowed(intent: Intent, service: u8, command: u8, direction: Direction) -> bool;
pub fn is_allowed_with(intent: Intent, service: u8, command: u8, direction: Direction,
                       experiment: Experiment) -> bool;
pub fn is_allowed_watchface_operation(intent: Intent, operation: u8) -> bool;
pub const WATCHFACE_OPERATIONS: [u8; 2];
pub const IGNORABLE_UNSOLICITED: [[u8; 2]; 3];
```

The policy is an allow-list. Each row cites the document that justifies it. Watch-to-host rows
cover the replies and the documented pushes; `IGNORABLE_UNSOLICITED` holds the pushes every
session skips: `01/3d` and `37/04` (from the Swift session) and `37/01` (observed live on the Fit 4). Time, settings, sync, reset, account switch, OTA,
watchface/app/`2C` file upload and live-measurement commands are on a deny-list with reasons and
are refused for every intent. `UploadMusic` allows exactly the
`28/02`–`28/08` music file transfer and the `25/09` metadata exchange
(`docs/data/music-upload.md`); `MusicManage` allows exactly `25/08` in both directions and
nothing else (`docs/data/other.md`, "Music operations"), and is offered only when the watch
advertises `25/04`, like Gadgetbridge's music-management screen. `WatchfaceManage` allows the
`27/01`, `27/02` and `27/06` reads plus `27/03` in both directions, and only for operation `1`
(activate) or `2` (delete) through `is_allowed_watchface_operation`
(`docs/data/watchfaces.md` §1.5); the `28` upload and `27/05` stay out. None of the write intents
can read, upload or touch another service. All write intents never bind (no stored credential
means `CredentialRequired`), and no `Fetch` intent can send their commands. `Diagnose` allows
nothing because it never opens RFCOMM. Every outgoing command in the session and the CLI passes
through `is_allowed` before it reaches the transport.

Every authenticated intent (`Pair`, `Fetch`, `UploadMusic`, `MusicManage`, `WatchfaceManage`)
carries the `1a/05` account submission and its reply. It is not an experiment and not an account switch: Gadgetbridge sends it
on every connection, and its absence was the Fit 4's ~26 s connection cut
(`docs/data/fit4-observed.md` quirk 8). The CLI's diagnostics-only `--no-submit-account` flag turns
the step off for one invocation without changing the policy; no environment variable can.

The three write intents (`UploadMusic`, `MusicManage`, `WatchfaceManage`) also carry an `01/07`
product-information read and its reply. After connecting they compare the device-reported product
model with the profile the Bluetooth name selected; see "Selection at the front ends". The read
never changes a setting and is not an experiment.

`Experiment` is the flag set of the four remaining approved exceptions, all off by default and
combined with `with`: `CONFIGURE` adds `01/07`, `01/05` and `01/08` (`EXPERIMENT_CONFIGURE`) on top
of any intent (`docs/fit4-connection-flow.md`); `MAIN_DEVICE` adds `01/3f`, `01/3e` and the
phone-info exchange; `DATASYNC_REPLY` adds the `37/01` answer; `GB_INIT` adds the rest of
Gadgetbridge's non-settings init queue. The deny-list reason for `01/05` still stands with
`CONFIGURE` off.

### Trace (`huabridge-proto::trace`)

```rust
pub struct TraceEvent {
    pub direction: Direction,
    pub service: u8,
    pub command: u8,
    pub payload_len: usize,
    pub tags: Vec<u8>,
    pub json_keys: Vec<String>,
}
pub fn summarize(direction: Direction, message: &Message) -> TraceEvent;
pub fn enabled() -> bool;              // HUABRIDGE_TRACE=1
```

The direction is an argument because a `Message` does not know which way it travelled. Trace
output never contains values, key material, nonces, PINs, tokens, addresses or health values.

### Transport (`huabridge-transport`)

```rust
pub trait Transport: Send {
    fn write<'a>(&'a mut self, bytes: &'a [u8])
        -> impl Future<Output = Result<(), TransportError>> + Send + 'a;
    fn read<'a>(&'a mut self) -> impl Future<Output = Option<Vec<u8>>> + Send + 'a;
    fn close<'a>(&'a mut self) -> impl Future<Output = ()> + Send + 'a;
}
pub trait ErasedTransport: Send { /* boxed equivalents */ }
pub type DynTransport = Box<dyn ErasedTransport + Send>;

pub trait Discovery: Send + Sync {
    fn paired_devices(&self) -> impl Future<Output = Result<Vec<DeviceRef>, TransportError>> + Send;
    fn scan(&self, timeout: Duration)
        -> impl Future<Output = Result<Vec<DeviceRef>, TransportError>> + Send;
    fn services<'a>(&'a self, address: &'a str)
        -> impl Future<Output = Result<Vec<ServiceRecord>, TransportError>> + Send + 'a;
}

pub struct DeviceRef { pub address: String, pub name: Option<String>, pub kind: DeviceKind }
pub enum DeviceKind { Classic, Le }
pub struct ServiceRecord { pub uuid: String, pub name: Option<String>, pub rfcomm_channel: Option<u8> }
pub enum TransportError { Closed, Timeout, NotFound, PermissionDenied, Busy, SdpFailed,
                          Failed, Unsupported, Unimplemented }
```

`read` returns `None` when the link closed; a deadline is `TransportError::Timeout`. Native
`async fn` in traits cannot be dispatched dynamically, so `ErasedTransport` boxes the futures
and `DynTransport` is the object-safe handle.

### Devices (`huabridge-devices`)

```rust
pub struct DeviceProfile {
    pub id: String,
    pub display_name: String,
    pub name_patterns: Vec<String>,
    pub family: ModelFamily,        // Other | HarmonyFit
    pub transport: TransportKind,   // Classic | Le
    pub auth_hint: AuthHint,        // Unknown | Legacy | HiChainLite | HiChainClassic
    pub quirks: Quirks,
    pub quirks_source: QuirksSource, // Observed | InheritedFrom(model id)
    pub support: Support,            // Verified | Experimental | Unverified
    pub transactions_encrypted: bool,
    pub upload_rate_hint: Option<u32>,          // bytes per second
    pub connection_time_limit: Option<Duration>,
    pub watchface_screen: Option<ScreenResolution>,
}
pub struct Quirks { /* 11 documented flags */ }
```

`DeviceProfile::verified()` is the compatibility helper for callers that only need the
verified/not split; the full tier is `support`. `ModelFamily::HarmonyFit` groups the five
HarmonyOS Watch Fit models (Fit 3, Fit 4, Fit 4 Pro, Fit 5, Fit 5 Pro). Gadgetbridge's four
coordinators for that line differ only in presentation, so the four non-Fit-4 rows are
`Support::Experimental` and record `QuirksSource::InheritedFrom("watch-fit-4")`; see
[`devices/README.md`](devices/README.md), "Support tiers and the HarmonyOS Watch Fit family".

`Quirks` carries the six Fit 4 quirks from `docs/data/fit4-observed.md`, the four from
`docs/fit4-connection-flow.md` and one from `docs/data/music-upload.md`, each documented on the
field. `Quirks::WATCH_FIT_4` is the verified combination; a registry row for an unverified model
uses `Quirks::NONE` until a trace says otherwise. The experimental Fit rows are the deliberate
exception: they carry `WATCH_FIT_4` with an `InheritedFrom` source, never `Observed`. That is a
property of the registry profile, not a promise about how every front end resolves a name it
cannot match (see [Selection at the front ends](#selection-at-the-front-ends)).

## Model quirks

A quirk is a per-model protocol deviation. `Quirks::WATCH_FIT_4` enables every row below;
`Quirks::NONE` (every unverified registry row and `Registry::resolve`'s unrecognised device)
keeps Gadgetbridge's behaviour. The four experimental Watch Fit rows also enable every row, but
their profile records `InheritedFrom("watch-fit-4")` so a reader can tell an assumption from an
observation. Only the rows marked **gated** make the consumer read the flag. The
others are either
exactly what Gadgetbridge does or a tolerant superset that is harmless for every model, and the
flag documents the observation that proved it. Keeping a strict-superset behaviour general avoids
weakening an unverified model for no benefit.

| Flag | Effect | Where it is applied | Gadgetbridge default |
|---|---|---|---|
| `missing_link_parameter_security_tags` | Absent `08`/`0c` default to `0x00` | general: `huabridge_proto::codec::link::parse_typed` | Same: `DeviceConfig.LinkParams.Response` defaults both to `0x00` |
| `hichain_json_nul_terminated` | Trailing NUL bytes are stripped before JSON parsing | general: `huabridge_proto::auth::hichain_classic::json_payload` | Android `org.json` ignores trailing bytes, so the effect matches |
| `hichain_op2_result_zero_request_id` | A non-JSON result frame is matched by tag-`02` operation code | general: `ParsedResponse::correlates`, `OutboundRequest::matches` | Gadgetbridge never checks request IDs |
| `unsolicited_pushes_share_read_batch` | A push in the reply's read batch is skipped, not fatal | general: `huabridge_session::channel` request loop | Gadgetbridge routes pushes from a dedicated read thread |
| `sequence_data_block_needs_dictionary_id` | `2C/04` repeats tag `04 = 700013` for `sequence_data` | general: `huabridge_proto::codec::file_transfer::block_request` | Same: `FileDownloadService2C.RequestBlock` adds tag `04` for `dictId > 0` and file id `0x16` |
| `wide_workout_window_returns_error` | `17/07` `0x0001E079` splits the window and retries | general: `huabridge_session::areas::workouts::{count_window, number_list}` | Same: `HuaweiWorkoutSyncManager.syncSmallerTimeslot` halves the window on a count error |
| `dictionary_sleep_file_can_be_stale` | Both the dictionary and the `07/0D`/legacy sleep sources are kept | general: `huabridge_session::areas::{files,sleep}` | Gadgetbridge reads basic sleep and the TruSleep file independently |
| `basic_sleep_stage_codes_differ` | Only codes `6`/`7` count as sleep; other codes stay raw `typeCode` | general: `huabridge_proto::codec::sleep::is_sleep`, `huabridge-store` normalisation | Same: `HuaweiSampleProvider.normalizeType` maps every other code to `UNKNOWN` |
| `p2p_ack_is_not_data` | A `cmd 3` code `0xCF` without data is `empty`, not an error | general: `huabridge_proto::codec::p2p::P2pReader` | Same acknowledgement semantics |
| `pdr_reply_without_file_id` | Reserved: no workaround remains. A `2C/01` reply without tag `03` is `MissingFileId` | none: `huabridge_proto::codec::file_transfer::parse_init_response` still errors | Also requires tag `03`; the observation was not reproduced after 2026-11-22 |
| `music_metadata_name_can_differ` | A `25/09` under the watch's stored name is answered for the one upload in flight | **gated**: `huabridge_session::music_upload::answer_metadata` | Strict match against the name announced in `28/02`; a mismatch is skipped |

Plumbing rule: `huabridge-proto` does not depend on `huabridge-devices` (the graph has
`huabridge-devices → huabridge-proto`), so proto helpers never read `Quirks`. The session passes a
`Copy` `Quirks` value, or the boolean it needs, from `SessionCapabilities` to the consumer. The
gated site above reads `session.capabilities().quirks`; the general sites take no flag.

### Packet encryption (session versus Gadgetbridge)

Gadgetbridge's `HuaweiPacket.isEncrypted` defaults to `true` (`devices/huawei/HuaweiPacket.java:274`)
and a packet is sealed whenever `ParamsProvider.areTransactionsCrypted()` is set (`:295`). Only the
packets listed as `isEncrypted = false` bypass it. That is a per-**packet** decision, not a
per-model one: `01/07` and `01/08` are ordinary encrypted requests, and the `isEncrypted = false`
at `DeviceConfig.java:472`/`:717` belongs to their `Response` classes, not to their requests.
`transactions_encrypted` (the coordinator's `isTransactionCrypted()`) only switches the whole layer
off for a model such as the MagicWatch 2.

The session follows the same split. Pre-auth handshake packets are written on the framing
`Channel`, which has no envelope; everything after authentication goes through `EncryptedChannel`
and is sealed iff `transactions_encrypted`. `device::read_request` no longer exists: `01/07` and
`01/08` use `EncryptedRequest` like every other read.

| Commands sent | Gadgetbridge `isEncrypted` | This host |
|---|---|---|
| `01/01` LinkParams, `01/16` device status, `01/33` security negotiation, `01/28` HiChain, `01/13` legacy auth, `01/2c` PIN, `01/0e` bond, `01/0f` bond params | `false` (the `Request`/`Response` classes of each) | Plaintext on the framing `Channel`, before the session key exists |
| `01/02` supported services, `01/03` supported commands, `01/37` expanded capabilities | `true` (default) | Sealed iff `transactions_encrypted` |
| `01/07` product information, `01/08` battery | `true` (default; only the replies set `false`) | Sealed iff `transactions_encrypted` |
| `01/31` setting related, `01/3d` wear status, `01/35` connect status | `true` (default) | Sealed iff `transactions_encrypted` |
| `01/05` set time (CONFIGURE experiment), `01/3e`/`01/3f` main-device declaration, `01/10` phone-info reply, `01/3c` dual channel, `01/30` accept agreements, `01/12` activity type, `01/1d` DND/lift type, `01/21` default switch, `02/05`/`02/02` notification reads, `25/0d` extended music parameters (GB-init experiment) | `true` (default; none of these classes sets `false`) | Sealed iff `transactions_encrypted` |
| `1a/05` account submission | `true` (default) | Sealed iff `transactions_encrypted` |
| `37/01` DataSync config answer (experiment) | `true` (default) | Sealed iff `transactions_encrypted` |
| `07/03`, `07/0a`–`07/0d` activity and sleep | `true` (`FitnessData` sets `true` explicitly) | Sealed iff `transactions_encrypted` |
| `17/07`, `17/08`, `17/0a`, `17/0c`, `17/14`, `17/15`, `17/16` workouts | `true` (default) | Sealed iff `transactions_encrypted` |
| `08/03`, `08/04` alarms | `true` (default) | Sealed iff `transactions_encrypted` |
| `27/01`, `27/02`, `27/03`, `27/06` watchfaces | `true` (default) | Sealed iff `transactions_encrypted` |
| `2a/03`, `2a/06` apps; `03/02` contacts; `25/04`, `25/05`, `25/06`, `25/08`, `25/09` music; `34/01` P2P | `true` (default; `Contacts` sets `true` explicitly) | Sealed iff `transactions_encrypted` |
| `2c/01`, `2c/03`, `2c/04`, `2c/06` new-sync files | `true` (default), except `2c/04`: `FileDownloadService2C.RequestBlock` uses `isEncrypted = !noEncrypt` from the `2c/03` reply's tag `05` | Same: `2c/04` is sealed unless the watch's info reply sets `no_encrypt`; every other request is sealed |
| `0a/01`–`0a/06` legacy files | `true` (default) | Sealed iff `transactions_encrypted` |
| `28/02`, `28/03`, `28/04`, `28/06`, `28/07` music upload | `true` (default); the consult ack and chunk writes carry the consult's `no_encrypt` flag | Same: `EncryptedChannel::send(..., encrypted)` honours that flag |

No other packet we send has an `isEncrypted = false` in Gadgetbridge. The 2026-11-26 audit that
produced this table is why the Fit 4's `7F = 0x000186AA` on a plaintext `01/07` is a **Fit 4**
reaction to a request Gadgetbridge also encrypts, not a Fit 4 deviation from it.

### Behaviour carried by the profile, not by constants

The profile is the single source of model-specific behaviour. Besides transport, auth hint, quirks
and verification, it carries:

- `transactions_encrypted`. Source: `HuaweiCoordinator.isTransactionCrypted()` (default `true`; the
  coordinators that override it return `false`). `huabridge_session::channel` seals post-auth payloads
  only when this is true, exactly as `HuaweiPacket.serialize`/`attemptDecrypt` honour
  `areTransactionsCrypted`; `01/07` and `01/08` follow the same switch as every other request. The
  session key and the envelope layer still exist on a plaintext model, because a sealed push still
  has to be opened, exactly like Gadgetbridge keeps its secret key while skipping
  `HuaweiTLV.encrypt`. The channel's own watch-request answers (`01/10`, `37/01`) follow the same
  switch.
- `upload_rate_hint` (bytes per second). The verified Fit 4 records 70 KiB/s, rounded down from the
  71.0 KiB/s observed live (`docs/data/music-upload.md`); other rows keep `None`.
- `connection_time_limit`. The Fit 4's historical ~26 s cut was the missing `1a/05` account
  submission and is fixed, so the verified row is `None`. A model with a real limit gets `Some`, and
  `UploadOptions::for_profile` turns it into the per-connection upload budget.
- `watchface_screen`. An optional expectation only; the live width/height always come from the
  watch's `27/01` reply (`docs/data/watchfaces.md`). `ScreenResolution::hw_hd_code` maps the
  documented `height*width` table, and an unknown resolution has no code.

The desktop exposes these through `ConnectionSnapshot.model` (`DeviceModel` in
`apps/desktop/src-tauri/src/dto.rs`): the shell names the connected model, the music planner uses
its rate instead of a Fit 4 constant, and the support tier drives the notice and the write gate.
`DeviceModel` carries `support`, `family` and `quirksInheritedFrom` in addition to `verified`;
the new fields are optional so a snapshot written by an older build stays readable. A missing
value is reported as `null`/`None`, never filled from Fit 4 defaults.

`docs/data/music-upload.md`'s transfer rate is the only music constant left in the Fit 4 profile.
Sync defaults are deliberately not model-specific: the standard six areas are gated by the watch's
own capability answer (`01/02`/`01/03`/`01/37`) and a service a model does not advertise is skipped
with a reason, so no per-model sync list is needed. The files-last order and the diagnostic
file-start margin are protocol-generic, not Fit 4 facts.

### Selection at the front ends

`Quirks::NONE` is what the registry returns for an unverified **row**; it is not what every front
end necessarily connects with when the name cannot be resolved.

- **CLI live path.** `Backend::resolve_profile` asks `Registry::global().lookup` for the paired
  name and refuses an unknown name with an error. A truly unknown live watch is therefore never
  silently treated as a Fit 4. `--sim` resolves `--sim-model`: `watch-fit-4` (the default) uses
  `DeviceProfile::watch_fit_4()`; every other model (`fit3`, `fit4pro`, `fit5`, `fit5pro`,
  `magicwatch2`) looks its advertised name up in the registry, so the session runs that model's
  own row (`magicwatch2`: `Quirks::NONE`, `transactions_encrypted: false`,
  `Support::Unverified`; `fit3`/`fit4pro`/`fit5`/`fit5pro`: the experimental row with
  `Quirks::WATCH_FIT_4` inherited from `watch-fit-4`).
- **Desktop demo mode.** `SessionSetup::demo` (`opener.rs`) uses the profile of the workspace's
  `SimModel`; the Fit 4 is the default and keeps its verified profile, while every other model
  (`fit3`, `fit4pro`, `fit5`, `fit5pro`, `magicwatch2`) resolves its own registry row. The App
  settings demo section persists the choice and recreates the throwaway workspace when it
  changes. Demo writes therefore go through the same support-tier gate as live writes: the
  experimental Fit variants need the warning confirmation and the MagicWatch 2's writes are
  refused.
- **Desktop live path.** `AppState::profile_for` (`apps/desktop/src-tauri/src/state.rs`) resolves,
  in order: the advertised Bluetooth name through `Registry::lookup`; the advertised name and the
  stored model through `queries::profile_for_model` (the same table `queries::model_label` renders:
  registry name, exact id, exact display label and the documented `SYA-B19` product alias); and
  finally `DeviceProfile::unverified(name)`. `watch_fit_4()` is returned only when one of those
  inputs positively identifies the Fit 4 row. There is no blanket Fit 4 fallback.

  An unknown watch therefore keeps pairing, connecting and read-only reads with `Quirks::NONE`
  while `01/01`, `01/33` and the capability exchange decide its transport and supports. Watch
  writes are the exception: `AppState::require_write_support` applies the tier matrix to music
  upload/delete and watchface activation/deletion. `Verified` writes; `Experimental` writes only
  when the command receives `experimentalConfirmed`, which every screen sets only after its
  one-time warning dialog ("Experimental support: <model> hasn't been tested with this app; it
  uses Watch Fit 4 behaviour. Continue?"); `Unverified` is refused with "This model isn't verified
  yet; changes to the watch are disabled." The backend enforces the flag, so a screen cannot skip
  the dialog. The CLI applies the same matrix in `music upload`, `music delete` and
  `watchfaces`: an experimental model needs `--experimental-ok`, and an unverified one stays
  blocked. This is stricter than the registry row alone, and it is the one deliberate difference
  between the desktop and CLI live selection: the CLI still refuses a name it cannot match
  instead of creating an unverified profile.

  **Write identity.** A Bluetooth name is a hint, not proof: any device can advertise a Fit 4-like
  name. Every write session therefore enables `ConnectOptions::with_identity_check`, reads `01/07`
  and passes tag `0a` (the product model) to `huabridge_devices::registry::write_identity`. The name-selected
  profile is kept only when the reported model names the same row (the Fit 4's documented `SYA-B19`
  alias, or a simulator identity). A different known row lowers the tier to the weaker of the two,
  so a spoofed Fit 4 name that reports a Fit 3 gets experimental treatment and the existing
  acknowledgement. An unrecognised or missing model lowers a `Verified` selection to `Unverified`
  and the write is refused with that reason; an already experimental selection keeps its tier
  because it still needs the user's explicit confirmation. The reported identity can never upgrade
  a tier. A `01/07` timeout or error is not fatal to the connection; it turns the write check into
  "unknown" and the write is refused. Both front ends run the check on the session that is about to
  write, before the first write command. The read path does not send `01/07`; `fetch device` still
  reads it for its ordinary report.

## Supporting other models

- **Transport.** The registry has both Classic (`HuaweiBR`/`HonorBR`) and LE families, but the
  macOS helper (`macos/HuaweiWatchMacBT`) only opens RFCOMM through IOBluetooth. The LE rows
  resolve by name and transport kind, yet there is no CoreBluetooth LE transport, so a live LE
  watch cannot connect until one is added.
- **Simulator.** `huabridge-sim` models six watches. `SimModel::WatchFit4` (the default) keeps the
  Fit 4's dataset, auth peers, device responder and quirks (`Quirks::WATCH_FIT_4`,
  `SIM_PRODUCT_MODEL`); tests that rely on a quirk build sessions with
  `DeviceProfile::watch_fit_4()`. `SimModel::WatchFit3`, `WatchFit4Pro`, `WatchFit5` and
  `WatchFit5Pro` are the
  experimental Fit family variants: their Gadgetbridge coordinators only change the name prefix,
  so they reuse the Fit 4's support type 4, classic HiChain, envelope, pushes, capability map and
  quirks, and differ in identity, published `408 × 480` screen and a per-model dataset seed
  (`docs/sim.md`, "Fit family"). `SimModel::MagicWatch2` plays the registry's plaintext Honor row:
  a fake `HONOR MagicWatch 2-` name, support type 1, classic HiChain, no envelope, no Fit 4 pushes
  or quirks, and a 7-day capability-gated dataset (`docs/sim.md`, "Models"). `Scenario` still
  controls faults only; `Scenario::UnknownModel` changes the product identity for any model, not
  the protocol behaviour.
- **UI strings naming the Watch Fit 4.** They are driven by the connected profile or generic now:
  `AppShell.tsx` uses `ConnectionSnapshot.model.displayName` for the brand scope and shows the
  support-tier / connection-limit notice; `WatchIdentity.tsx` and `lib/watch-art.ts` key the
  drawing from `model.id` and fall back to the generic mark; `HuaweiAccountHelp.tsx` says "some
  watches, including the verified Watch Fit 4"; `lib/music-sources.ts` takes the rate from the
  connection DTO and uses generic copy when the model reports none. The Fit family drawings are the
  `watch-fit-3`/`watch-fit-4`/`watch-fit-4-pro`/`watch-fit-5`/`watch-fit-5-pro` catalog entries in
  `WatchArt.tsx`/`lib/watch-art.ts`, which are cosmetic and selected by the model id, never by name
  matching alone.

  Intentional Fit 4 leftovers outside tests/docs/fixtures: `DeviceProfile::watch_fit_4` and its
  registry row (`crates/huabridge-devices`), `Backend::for_sim`'s Fit 4 arm and the default demo model
  (the other models are resolved by name); the Fit 4 fallback rate in `lib/music-sources.ts` (used
  only when no model rate is known); the Fit 4 illustration catalog and demo mock copy; and
  generated/comment text in `bindings.ts` and the mock data.
- **Verification.** A registry row starts with `Support::Unverified` and `Quirks::NONE`. A row
  may be promoted to `Support::Experimental` when Gadgetbridge ships the same coordinator
  behaviour as a verified model and no source documents a deviation; the four experimental Watch
  Fit rows do this with `QuirksSource::InheritedFrom("watch-fit-4")`. Promoting to
  `Support::Verified` means a real-watch trace for the transport, auth path, capability gates and
  every quirk before its flags are added to its own `Quirks` constant; the Fit 4's flags are not a
  registry default. An unrecognised watch gets `DeviceProfile::unverified`, not a Fit 4 profile,
  and watch writes stay disabled for every unverified model. The step-by-step procedure, the
  `diagnose --report` summary and the evidence template are in
  [`devices/verification.md`](devices/verification.md).

### Session (`huabridge-session`)

```rust
pub trait Clock: Send + Sync { fn now(&self) -> DateTime<Utc>; }
pub trait CredentialStore: Send + Sync {
    fn read(&self, slot: CredentialSlot, device_address: Option<&str>)
        -> Result<Option<Vec<u8>>, CredentialError>;
    fn write(&self, slot: CredentialSlot, device_address: Option<&str>, value: &[u8])
        -> Result<(), CredentialError>;
    fn delete(&self, slot: CredentialSlot, device_address: Option<&str>)
        -> Result<(), CredentialError>;
}
pub enum CredentialSlot { ClientIdentity, PersistentAuthCredential,
                          PendingAuthCredential, PeerAuthIdentity }
pub struct FetchWindow { pub since: DateTime<Utc>, pub until: DateTime<Utc>, pub max_records: usize }
pub enum AreaOutcome<T> { Ok(T), Skipped(String), Error(String) }
pub struct FetchReport { /* results, stopped: Option<FetchStop>, raw_files */ }
```

`CredentialSlot` string values (`client-identity`, …) are the on-disk names in
`~/.config/huabridge/credentials.json` and must not change. `AreaOutcome` lets one failing area
report an error without stopping the rest of a run. `FetchStop` is the one typed exception: with
`FetchOptions::stop_when_unreachable` (off for the CLI, on for the desktop sync) two consecutive
links that never open (`UNREACHABLE_AREAS_BEFORE_STOP`) stop the run, the areas after it become
`Skipped`, and `FetchReport::stopped` names the last dead area; `unreachable_areas` lists every
dead open. The shell never parses the error prose for that, and both keys are omitted from the
JSON when no run recorded them, so the CLI's output is unchanged.

### Simulator (`huabridge-sim`)

```rust
pub trait Responder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>>;
}
pub trait AuthPeer {
    fn handle(&mut self, request: &Message) -> Result<Vec<Message>, SimError>;
    fn session_key(&self) -> Option<SessionKey>;
    fn state(&self) -> PeerState;
}
pub struct SimContext {
    pub now: DateTime<Utc>,
    pub encrypted: bool,
    pub rng: ChaCha20Rng,
    pub commands_served: u32,
    pub scenario: Scenario,
    pub model: SimModel,
}
pub enum SimModel { WatchFit4, Fit3, Fit4Pro, Fit5, Fit5Pro, MagicWatch2 }
pub enum Scenario { Default, FirstBind, ResumeBind, BadProof, PhoneBusy, DropMidFile,
                    SlowLink, UnknownModel }
pub struct SimDataset;   // filled by S2a
```

`Responder::handle` returns `None` when the request is not its own. `SessionKey` is a redacted,
zeroing newtype. The simulator is independent of the client's auth and codec modules.

## Lane ownership

Phases and lanes run in the waves listed in the plan. After Phase 0a merges, the files below
belong to the named lane; shared files are owned by the coordinator.

| Lane | Owns |
|---|---|
| HuaBridge rename | `crates/huabridge-config/**`, the environment names and the one-time config/data migration |
| Phase 0a | the move to `macos/`, root `Cargo.toml`, `rust-toolchain.toml`, `clippy.toml`, every crate skeleton and `lib.rs`/`mod.rs`, contract types, `crc.rs`, `tlv.rs`, `frame.rs`, `message.rs`, `policy.rs`, `trace.rs`, `docs/architecture.md`, `docs/porting-map.md`, `docs/helper-protocol.md`, `scripts/check.sh`, CI, desktop and UI skeletons |
| Phase 0b | `fixtures/**`, `crates/test-fixtures/src/lib.rs` |
| A | `crates/huabridge-proto/src/codec/{encoding,link,security,capabilities,device,account}.rs` |
| B1 | `crates/huabridge-proto/src/crypto/**` |
| B2 | `crates/huabridge-proto/src/auth/**` |
| C1 | `crates/huabridge-proto/src/codec/{activity,sleep}.rs`, `src/parsers/{sequence,stress}.rs` |
| C2 | `crates/huabridge-proto/src/codec/workout.rs`, `src/parsers/{gps,pdr,ecg}.rs` |
| C3 | `crates/huabridge-proto/src/codec/{file_transfer,p2p}.rs` |
| C4 | `crates/huabridge-proto/src/codec/{alarms,watchface,apps,music,contacts}.rs` |
| D | `crates/huabridge-devices/src/registry.rs` |
| E | `macos/Sources/HuaweiBTHelper/**` |
| F | `crates/huabridge-transport/src/{memory,mock,swift_helper}` |
| G | `crates/huabridge-store/src/{schema,records,credential_file,export}.rs` |
| H | `apps/desktop/ui/**` (shell) |
| S1 | `crates/huabridge-sim/src/auth/**` |
| S2a | `crates/huabridge-sim/src/dataset.rs`, `src/areas/{capabilities,device,activity,sleep,workouts}.rs` |
| S2b | `crates/huabridge-sim/src/areas/{files,p2p,other}.rs`, `src/generate/**` |
| S3 | `crates/huabridge-sim/src/{scenario,engine,transport,export}.rs`, `src/bin/huabridge-sim-helper.rs` |
| R | `crates/huabridge-sim/src/replay.rs` |
| K | Swift/sim conformance fixes reported as contract requests |
| Session-1 | `crates/huabridge-session/src/{account,channel,connect,capabilities}.rs` |
| Session-2 | `crates/huabridge-session/src/{fetch,areas/mod}.rs`, `crates/huabridge-proto` reader fixes via request |
| P | `apps/cli/src/main.rs` |
| W | `apps/desktop/src-tauri/**`, `apps/desktop/ui/**` (wiring) |
| Live | `docs/live/**`, coordinator-run on the real watch |

## Tests

- `swift test` in `macos/` runs the Bluetooth helper's suite offline.
- `cargo test --workspace` runs the Rust unit tests, including the ported `ProtocolTests`
  cases, the policy refusal tests and the simulator conformance checks
  (`crates/huabridge-proto/tests/sim_conformance.rs`).
- `scripts/check.sh` runs both, plus formatting, clippy with `-D warnings`, and the UI build and
  lint. It never connects to a watch.
- Fixtures in `fixtures/` are ground truth. A disagreement with a fixture means the code is
  wrong unless the Swift and Java sources prove the fixture is.
