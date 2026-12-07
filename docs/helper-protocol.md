# Bluetooth helper protocol

The macOS Bluetooth Classic path lives in a small Swift binary, `huabridge-bt-helper`, because
IOBluetooth has no Rust binding. The Rust transport starts it as a child process and speaks
newline-delimited JSON (NDJSON) over its standard streams. The simulator ships the same protocol
through `huabridge-sim-helper`, so `huabridge-session` and the CLI are identical against a watch and the
simulator. Linux does not use this protocol: its transport is native Rust over BlueZ
([`linux.md`](linux.md), unverified on hardware).

## Transport and framing

- One JSON object per line.
- Requests arrive on the helper's stdin; events leave on its stdout.
- The helper writes **nothing else** to stdout.
- stderr carries only error codes, never addresses or bytes.
- One open channel at a time. stdin EOF closes the channel and exits with status 0; nothing is
  written after EOF, even when a `write` was still in flight.
- One helper serves one connection. The client terminates the process after `close`, and also when
  an `open` it gave up on could still complete: the helper must not keep an RFCOMM channel for a
  session nobody waits for (see `docs/fit4-connection-flow.md`, "Helper lifetime").

Limits: one request line may be at most 4 MiB. A longer line is discarded through its newline and
answered with `bad_request`, so an endless stdin line cannot grow the helper's mailbox. The helper
adds no separate cap on a decoded `write` payload; the frame decoder's own message ceiling is 1 MiB.

The helper's owner thread blocks in a wakeable run loop; a stdin thread appends to a FIFO mailbox
and signals a persistent run-loop source. There is no periodic idle poll and no fixed read window.
Discoveries and `open` keep their bounded nested run loops; lines that arrive during one are handled
in order after it returns.

## Handshake and results

- Each request line names its kind under the key `request`, e.g.
  `{"request":"open","id":3,"address":"AA:BB:CC:DD:EE:FF","timeout_ms":12000}`.
- A line that can't be attributed (malformed JSON, missing or non-integer `id`) gets
  `{"event":"result","id":0,"ok":false,"error":{"code":"bad_request",…}}`.
- Default `timeout_ms`: 12000 for `open`, `services` and `write`; 10000 for `scan`; 30000 for
  `bond`. Values are capped at 120000. `close` is idempotent: always `ok`, then `closed` with
  reason `local`.

- First event: `{"event":"hello","version":1,"platform":"macos"}`.
- Requests carry an `id`; each gets exactly one `result` event:
  `{"event":"result","id":N,"ok":true|false,"error":{"code":"…","message":"…"}?}`.

## Requests

| Request | Fields | Result / events |
|---|---|---|
| `diagnose` | `address` | `result` with `diagnosis`: the fields of `BluetoothClient.diagnose` (`bluetoothAuthorization`, `controllerPowered`, `pairedDeviceCount`, `foundInPairedDevices`, `isPaired`, `isConnected`, `classOfDevice`, `lastServicesUpdate`, `cachedServiceCount`, `cachedServiceNames`, `cachedHuaweiRecord`, `cachedHuaweiRFCOMMChannel`, and `deviceObject`; treat it as an open map). No radio traffic: it reports only what macOS already holds. |
| `paired_devices` | — | `result` with `devices: [{address, name, kind}]` |
| `scan` | `timeout_ms` | `result` with `devices` |
| `services` | `address` | `result` with `services: [{uuid, name?, rfcomm_channel?}]` |
| `bond` | `address`, `timeout_ms` | `result` with `bonded: true` and `alreadyPaired: <bool>`; radio traffic only when macOS does not already hold the device as paired. The host answers the numeric-comparison confirmation itself and never emits its value: the user confirms on the watch. A PIN or passkey request fails with `pairing_failed`. |
| `open` | `address`, `uuid` (default Huawei UUID), `channel?`, `timeout_ms` | `result` with `mtu`; then `data` events |
| `write` | `b64` | `result` |
| `close` | — | `result`, then `closed` |

`kind` is `classic` or `le`. `b64` is standard base64 without line breaks.

## Unsolicited events

- `{"event":"data","b64":"…"}`
- `{"event":"closed","reason":"remote|local|error"}`
- `{"event":"error","code":"…"}`

`data` events come from the IOBluetooth receive callback on the owner thread, in arrival order.
Bytes that arrive while `open` is still running are buffered (at most 256 chunks / 2 MiB) and
released only after the successful `open` result. A failed or abandoned open discards them; a
receive limit exceeded before the result fails the `open` with `io`.

## Write acknowledgement

One `write` request is one command. The helper splits it at the negotiated RFCOMM MTU, submits
fragments in order and advances on the IOBluetooth write callbacks. The `result` is written only
after the last fragment completes, so the frame is on the wire before the client sends the next one.
The request's `timeout_ms` (default 12000) is one deadline for the whole command; fragments do not
get fresh deadlines. The monotonic deadline is checked before each fragment and again when its
completion arrives, so a late final callback cannot turn an expired command into a success even if
the wake-up timer has not run yet.

**In-flight window.** `HUABRIDGE_HELPER_WRITE_WINDOW` sets how many fragments one write may keep in
flight: `1` (the shipped default, and exactly the one-at-a-time behaviour above), `2`, `3` or `4`.
Anything unset, non-numeric or out of range stays at 1. With a window, fragments are still submitted
in byte order and completions are accounted in submission order, so a window never changes the byte
stream, the one deadline or the poison rule. `kIOReturnNoResources` from IOBluetooth is
**backpressure**, not a failure: that fragment was not accepted, no byte of it is on the stream, and
it is retried, in order, when the next completion arrives. With no fragment outstanding nothing
could deliver that completion, so the write fails with `io` and leaves the stream usable. A window
above 1 is an experiment (`docs/desktop-music.md`, "Upload speed A/B"), not a default.

If a fragment fails or the deadline passes after any fragment was queued, the command may have left
a prefix on the stream. The helper reports that one `result` (and, when the stream is torn down,
`closed` with reason `error`) and does not start another write on the same channel. A failure
before any fragment is queued, and an empty `b64`, do not close or poison the channel. A `close`
or remote close aborts an in-flight write with one `result` before the close result/event.

Writes are answered in request order. A queued write keeps the deadline from when its request was
accepted, so it can time out before it is ever submitted; that result does not touch the stream.

## Error codes

`permission_denied`, `not_found`, `timeout`, `sdp_failed`, `open_failed`, `pairing_failed`,
`not_open`, `busy`, `io`, `bad_request`.

## Privacy

The helper never logs addresses, payload bytes or key material. A `data` event is the only place
bytes appear, and the Rust side feeds them straight into the frame decoder and the redacted trace
layer (`huabridge_proto::trace`). Helper stderr is captured for diagnostics but must stay free of
identifiers.
