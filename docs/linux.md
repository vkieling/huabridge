# Linux Bluetooth transport

**Status: implemented, UNVERIFIED on real hardware.** The Linux path builds and is unit-tested,
but no Watch Fit 4 trace exists for it yet. Do not describe live Linux access as working, and do not
promote a registry row or the platform table on the strength of this code alone. The verification
runbook at the end of this page is the gate.

The transport lives in `crates/huabridge-transport/src/bluer.rs` (Linux only), with the
platform-independent channel and byte-link logic in `src/rfcomm.rs`. The CLI selects it through
`huabridge_transport::platform`, which keeps the macOS Swift helper on macOS and a simulator-only
stub on every other platform.

## Dependency

`huabridge-transport` now declares, **for `cfg(target_os = "linux")` only**:

| Crate | Version | Features | Why |
|---|---|---|---|
| `bluer` | 0.17.4 | `bluetoothd`, `rfcomm` | The official Rust binding to BlueZ. D-Bus is required for paired devices, inquiry and the SDP/profile handshake; `rfcomm` opens the kernel RFCOMM socket. |
| `futures-core` | 0.3 | — | Polls the `Adapter::discover_devices` and `rfcomm::ProfileHandle` streams without pulling in `futures-util`. It is already in `bluer`'s tree. |

Build requirements on Linux: a C toolchain, `pkg-config` and the D-Bus development headers
(`libdbus-1-dev` on Debian/Ubuntu, `dbus-devel` on Fedora) because `bluer`'s `bluetoothd` feature
links `libdbus-1`. Runtime: a running `bluetoothd` and a Bluetooth adapter (powered on when a
link opens or a scan starts).

The alternatives were rejected:

- raw `AF_BLUETOOTH` sockets need `libc` or `unsafe`, and this workspace forbids `unsafe_code`;
- shelling out to `rfcomm(8)` needs root, creates a TTY, and cannot do SDP or inquiry;
- another NDJSON helper would add a second native binary and a second protocol to maintain.

`Cargo.lock` resolves Linux-only dependencies even on a macOS checkout, so the third-party notice
file is regenerated after the dependency change.

## Discovery

`BluezDiscovery` implements the same [`Discovery`](../crates/huabridge-transport/src/lib.rs) trait
as the Swift helper:

| Method | BlueZ source | Notes |
|---|---|---|
| `paired_devices` | `Adapter::device_addresses` + `Device::is_paired` | Alias/name from `Device::alias`/`name`; Classic when the Class of Device is present, LE otherwise. Sorted by address. No radio traffic. |
| `scan` | `Adapter::discover_devices` | `DiscoveryFilter::transport = Auto`, bounded by the caller's `timeout`; collecting stops when the deadline expires or the stream ends. BlueZ also re-reports already-known devices, so a scan can list a device that is not currently in range. |
| `services` | `Device::uuids` | The BlueZ D-Bus API exposes the SDP cache's service UUIDs but **not their RFCOMM channels**, so `rfcomm_channel` is `None`. |

The missing channel in `services` is a platform limitation, not a parsing shortcut. `diagnose`
therefore reports `cachedHuaweiRecord` when the Huawei UUID is present, and omits
`cachedHuaweiRFCOMMChannel` (the report renders a missing value as not available).

`doctor` and `diagnose` report `controllerPowered` without changing it, so an off adapter is
visible. `scan` and opening a link power the adapter on when needed.

## Channel resolution

`rfcomm::resolve_channel` is pure and tested on every build host. It applies this order:

1. an explicit channel supplied by the caller;
2. the matching SDP record's `rfcomm_channel`;
3. the Watch Fit 4's documented channel **16**, only when the caller explicitly opts in with
   `OpenOptions::with_documented_fit4_fallback`.

A matching record without a channel is an SDP failure; it never silently falls through to 16.
Channel 16 is the observation in
[`fit4-connection-flow.md`](fit4-connection-flow.md), not a registry fact for every Huawei watch.

The live CLI does not set the fallback: it asks BlueZ to resolve the channel through SDP. A future
run that proves the fallback is needed on a specific profile can opt in without changing the
default for other models.

## Opening the channel

`OpenOptions::new(address, timeout)` names the Huawei service UUID
`82FF3820-8411-400C-B85A-55BDB32CF060`. Two paths exist:

- **Explicit channel** (`OpenOptions::channel` or the documented fallback): opens
  `bluer::rfcomm::Stream::connect(SocketAddr::new(address, channel))` directly. No SDP, no
  `bluetoothd` profile registration.
- **SDP (default)**: registers an RFCOMM client profile for the Huawei UUID with
  `Session::register_profile`, calls `Device::connect_profile`, and accepts the resulting
  `ConnectRequest` after checking its address. BlueZ performs SDP and resolves the channel. The
  `ProfileHandle` is held for the transport's lifetime; dropping it unregisters the profile.

The profile asks for authentication and declines a separate authorization prompt: a watch that is
already paired and trusted is the normal case, and each `fetch` area opens its own connection.
The open deadline covers SDP and the channel; a timeout closes the profile registration instead of
leaving a pending connection behind.

## Byte link

`rfcomm::Link<S>` is generic over any `AsyncRead + AsyncWrite`, so its contract is tested with an
in-memory duplex pipe on macOS too. It implements the existing `Transport` trait:

- `write` sends the frame in `WRITE_CHUNK` (16 KiB) slices under **one** 12-second deadline, like
  the helper's one-command-per-write rule. A failed or timed-out write poisons the link: a later
  write fails instead of appending to a possibly partial frame.
- `read` returns the bytes that arrived, never an empty chunk. End of stream and socket errors
  return `None`, the trait's "link closed" signal; the session maps that to its usual timeout.
- `close` asks the socket to shut down with a 2-second bound and is idempotent.
- The transport is byte-transparent. Frame parsing, CRC checks and fragment reassembly stay in
  `huabridge_proto::frame::FrameDecoder`, exactly as on the macOS path.

## Error mapping

`rfcomm::map_io_error_kind` and `rfcomm::map_bluetooth_failure` keep the error names the session
already handles. BlueZ messages are never propagated: some D-Bus errors embed the device address.
The transport reports only the class.

| Source | `TransportError` |
|---|---|
| `PermissionDenied`, BlueZ `NotAuthorized`/`NotPermitted` | `PermissionDenied` |
| BlueZ `NotFound`/`DoesNotExist`, socket `NotFound` | `NotFound` |
| `TimedOut`, SDP deadline | `Timeout` |
| BlueZ `InProgress`/`AlreadyConnected`, `AddrInUse`/`WouldBlock` | `Busy` |
| BlueZ `NotSupported`/`NotRegistered`, socket `Unsupported` | `Unsupported` |
| BlueZ authentication failures, `ConnectionAttemptFailed` | `Failed` |
| socket reset/broken pipe/not connected | `Closed` |
| no `bluetoothd`, no adapter | `Unsupported` with a start-the-service message |

## Build and test on a Linux host

```sh
sudo apt install libdbus-1-dev pkg-config bluez
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"   # only when rustup is not on PATH
cargo check --target x86_64-unknown-linux-gnu -p huabridge-transport -p huabridge-cli
cargo test -p huabridge-transport --lib
cargo clippy -p huabridge-transport -p huabridge-cli --all-targets -- -D warnings
```

On macOS, the same Linux checks can run in an arm64 `rust:1.100.0-bookworm` container with the
worktree mounted read-write, `libdbus-1-dev` and `pkg-config` installed inside the container, and a
container-local `CARGO_TARGET_DIR`. That container has no Bluetooth hardware and the tests never
touch a radio.

For this change the Linux checks ran in such a container as:

```sh
docker run -d --name huabridge-linux-dev \
  -v "$PWD:/work" -w /work rust:1.100.0-bookworm sleep infinity
docker exec huabridge-linux-dev sh -c \
  'apt-get update && apt-get install -y libdbus-1-dev pkg-config'
docker exec huabridge-linux-dev sh -c \
  'cd /work && CARGO_TARGET_DIR=/tmp/target cargo check -p huabridge-transport -p huabridge-cli'
docker exec huabridge-linux-dev sh -c \
  'cd /work && CARGO_TARGET_DIR=/tmp/target cargo test -p huabridge-transport --lib'
docker exec huabridge-linux-dev sh -c \
  'cd /work && CARGO_TARGET_DIR=/tmp/target cargo test -p huabridge-cli'
docker exec huabridge-linux-dev sh -c \
  'cd /work && CARGO_TARGET_DIR=/tmp/target cargo clippy -p huabridge-transport -p huabridge-cli --all-targets -- -D warnings'
```

The macOS-host `cargo check --target x86_64-unknown-linux-gnu -p huabridge-transport` stops at
`libdbus-sys` because `pkg-config` is not configured for a cross sysroot; that is the expected
system-library limitation, not a source error. The native Linux container is the compile check.

## What must be verified on real Linux hardware

Run these in order, one attempt per change, and record the evidence in
[`devices/verification.md`](devices/verification.md). Stop on an on-watch reset, restore or
phone-transfer prompt, and confirm Huawei Health still reconnects after the run.

1. **Adapter and discovery** — `huabridge-cli doctor`, `devices` and `scan` on a Linux host with
   `bluetoothd` running. The paired Watch Fit 4 must appear with its advertised name. A scan must
   not need a watch address.
2. **SDP view** — `huabridge-cli services --device <address>` must list the Huawei UUID
   `82FF3820-8411-400C-B85A-55BDB32CF060`. Its channel is expected to be absent because BlueZ does
   not expose it over D-Bus; confirm the SDP profile path still opens the channel.
3. **Probe** — `probe --device <address>` must send exactly one `01/01` and receive the Fit 4 reply
   with protocol 2, slice 1022, MTU 666 and support type 4. Confirm the SDP/profile open did not
   produce an extra RFCOMM connection or leave a profile registered.
4. **Pairing and reconnect** — `pair --confirm-bind` on a watch that lost its credential, then a
   second `pair` with the stored credential. Confirm the on-watch prompt, the HiChain steps and the
   `1a/05` account submission. The link must stay alive past 26 seconds.
5. **Fetch** — one area first (`fetch activity --device <address>`), then the full run. Confirm one
   connection per area, files last, clean closes and no `RFCOMM Channel connected: 0x38f`-style
   leftovers. BlueZ profile registrations must be gone after each area (`busctl` or `bluetoothctl`
   logs).
6. **Channel evidence** — record whether BlueZ's SDP resolved channel 16 on the Fit 4. Only then
   consider wiring the documented fallback for the verified profile.
7. **Throughput and failures** — a music upload or a large file download should not time out at the
   12-second write deadline; record the observed rate and whether a timed-out write poisoned the
   link as intended. Repeat with `bluetoothd` stopped, the adapter powered off and a nonexistent
   address to confirm the mapped errors.
8. **Phone handback** — re-enable the phone's Bluetooth and confirm Huawei Health reconnects.

Until steps 1–8 are recorded, Linux live support is **unverified**; the simulator path is the only
supported Linux path.
