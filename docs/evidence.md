# Evidence run: stress v3584, recent sleep and the `1a/05` reply

One future, user-approved **read-only** live run collects all the evidence needed for the three
open gaps in one connection:

1. the Fit 4 stress file (`rrisqi_data.bin`) reports format version **3584**, which this build does
   not decode (`data/files.md`);
2. recent detailed **TruSleep** does not arrive: the `sequence_data` dictionary only holds older
   nights and the legacy `sleep_state.bin` fallback failed (`data/sleep.md`);
3. the `1a/05` **account-submission reply** was never captured
   (`fit4-connection-flow.md`, "Open points").

The command is `diagnose --evidence <dir>`. It opens exactly one authenticated `files` connection,
makes one attempt, never binds, sends only the documented handshake, the `files` area rows
(`01/31`, `2C/01`–`2C/06`, `0A/01`–`0A/06`) and the `1a/05` submission every connection sends, and
writes a privacy-safe bundle.

## What the user runs

Build the bundle once, then run the command from it (the bundle is the only copy that carries the
Bluetooth usage description macOS requires):

```sh
scripts/build-cli-app.sh

target/HuaBridge.app/Contents/MacOS/huabridge-cli diagnose \
  --device AA:BB:CC:DD:EE:FF \
  --evidence "$HOME/Library/Application Support/huabridge/evidence-$(date +%Y%m%d-%H%M%S)" \
  --keep-raw
```

- `--device` is the watch's address; replace the placeholder.
- `--evidence` is created with mode `0700`. Put it under the private data directory, as above.
- `--keep-raw` writes the verbatim watch files to `<dir>/raw/` as mode `0600` files in a `0700`
  directory, next to `PRIVATE-NEVER-COMMIT.txt`. It is off by default.
- `--since`/`--until` narrow the window (`YYYY-MM-DD`, ISO 8601 or a day offset). The default is the
  last 30 days.
- `--json` prints the redacted document instead of the summary.
- `--report` and `--evidence` are mutually exclusive so the run stays one connection.

The command needs a verified credential, like `fetch`: run `pair --confirm-same-account-pair`
first if this Mac has never paired. It fails before connecting when the account id or credential is
missing. It does not fall back to a bind and does not retry.

Nothing else should run against the watch during the run. A failure (phone holding the link,
rejected credential, timeout) ends the command; read the message and run it again later by hand.
There is no automatic retry.

## Reading the bundle

`<dir>/evidence.json` is the machine-readable document and `<dir>/summary.txt` is the same facts as
a paste-able summary. Both are safe to share; both are written `0600` anyway.

What to check for each gap:

| Gap | Fields | What a useful answer looks like |
|---|---|---|
| Stress v3584 | `files.stress.files[].shape` | `version: 3584`, `bodyLength`, `dividingStrides`, `bigEndianStrides`/`littleEndianStrides` (stride × count, no timestamps), `headerNonzeroOffsets` and byte-class counts. The strides and offsets are what a decoder needs; values are deliberately absent. |
| Recent sleep | `files.sleep` | `dictionaryRecords` (e.g. 43) with `dictionaryRecordsInWindow: 0`, `syncSettings` (`truSleepNewSync`), `legacyAttempted`, `legacyNames`, and the legacy outcome. `dictionaryRecordsInWindow: 0` states the gap without a timestamp. |
| `1a/05` reply | `account` | `response` plus `reply.payloadLen`, `reply.tlv.entries` (`tag`/`length`/`class`) and `reply.statusCode`. A reply with no TLV body means the watch answered with an empty payload. |

A `note` explains a capability gate (`07/16` or `20/09` absent, bit 143 absent) or a documented
fallback that did not run.

After the run, open Huawei Health on the phone and confirm it still reconnects to the watch. The
command downloads files and sends `2C/06`/`0A/06` file-complete replies; if Huawei Health stops
reconnecting, record that in the issue with the bundle and do not run internet-facing sync features
until it is understood.

## Privacy guarantees

The bundle never contains an address, account id, serial number, device name, key, nonce, token,
timestamp or health value.

- Payloads are reduced to `payloadLen`, TLV `tag`/`length`, a coarse value class (`empty`, `zero`,
  `text`, `digits`, `binary`), the protocol `7f` status code and a byte-class histogram.
- Files are reduced to length, documented protocol header words (`dataSize`, `dictId`, `fileType`,
  `fileVersion`, `fileSize`, `bitmap`, `version`), record and block counts, TLV dictionary ids and
  value types, candidate strides, and byte-class histograms.
- Free text (an error or a note) passes through the same `redact_text` as `diagnose --report`, which
  removes MAC addresses, long hex runs and long digit runs.
- Raw bytes are the exception and need `--keep-raw`: they are health data and are written only into
  `<dir>/raw/` with `0600` files in a `0700` directory. `PRIVATE-NEVER-COMMIT.txt` marks them. Do not
  paste, commit or share that directory; delete it once the bundle has been reviewed. `samples/`,
  `.env`, PacketLogger captures and raw protocol dumps stay uncommitted for the same reason.

## Simulator

The offline end-to-end path is `--sim default` with a seeded verified credential. The simulator
already serves a version-3584 `rrisqi_data.bin` and a `sequence_data` dictionary with only stale
nights, which is the shape of both data gaps. `SimConfig::with_account_reply` can serve a synthetic
`1a/05` body so the evidence plumbing is testable; the live reply remains the unknown the run is
meant to capture. The run narrows the simulator policy to `Intent::Fetch(Area::Files)`, so a
command outside the files area fails the test.
