# Promoting a registry model to verified

This runbook turns one registry row into a row with real-watch evidence. A row moves through
three tiers (`Support` in `crates/huabridge-devices/src/profile.rs`):

- `unverified`: no source states the model's behaviour. Read-only.
- `experimental`: the reference client ships the model as experimental and its coordinator differs from a
  verified model's only in presentation; the row borrows that model's quirks with
  `QuirksSource::InheritedFrom`. Writes need an explicit per-operation acknowledgement
  (`--experimental-ok` in the CLI, a warning dialog in the desktop).
- `verified`: real hardware confirmed the profile end to end. The section 8 checklist decides
  this flip.

The worked example is the **Honor MagicWatch 2** (`honor-magic-watch-2`), now `verified`: Bluetooth
Classic, the **Huawei** SDP UUID (`HonorMagicWatch2Coordinator` extends `HuaweiBRCoordinator`), and
the reference client's `isTransactionCrypted()` overridden to `false`. Its `01/01` reply has no
support type, so the session selects the legacy path from LinkParams exactly as the reference
client does. [`honor-magicwatch-2.md`](honor-magicwatch-2.md) records the observations, the filled
§9 template and the row's own quirk set.

The four non-Fit-4 **HarmonyOS Watch Fit** rows (Fit 3, Fit 4 Pro, Fit 5, Fit 5 Pro) start from
the Fit 4's behaviour with `quirksSource = inherited from watch-fit-4`. Their promotion run is the
same; the goal is to replace the inherited quirks with observations and to confirm the screen
(`408×480` from published specifications), the auth path and the transaction envelope on the
model itself. Until then they are `verified` by the owner's decision (§8).

The watch is the user's device. Read the live-watch rules in `AGENTS.md` first, get explicit
authorization for the class of operation in this conversation, and run each step once.

## 0. Prerequisites

- The user authorized this run. For the first pass that is the **read-only** class
  (`diagnose`, `services`, `probe`, and the authenticated read-only `fetch`), plus **one**
  trust-changing `pair` if the watch has no stored credential for this Mac.
- The watch is charged, unlocked and near the Mac. The Mac's Bluetooth is on.
- The phone's Bluetooth is off, or Huawei Health is force-quit. A phone holding the Classic link
  is the leading explanation for `transport timed out` runs (`docs/debugging.md`, "Unreachable
  watch / Huawei Health holding the link").
- You know which row is under test and what the reference client says about it:
  - model id and name patterns (`crates/huabridge-devices/src/registry.rs`);
  - transport and SDP UUID (`docs/devices/README.md`, "Transport and the SDP service");
  - the recorded source file for the row (the `source` field in the registry);
  - `transactions_encrypted` and the authentication hint.
- The account is configured: `huabridge-cli account status` prints the masked id and its source.
  Do not print `~/.config/huabridge/account.json` or `credentials.json`.
- Build the live wrapper once: `scripts/build-cli-app.sh`. Every live example below uses
  `target/HuaBridge.app/Contents/MacOS/huabridge-cli`. `cargo run` is not representative: the bundle
  carries the Bluetooth usage description macOS requires.
- `samples/` stays git-ignored. Traces, PacketLogger captures, `.env` and raw protocol dumps never
  enter a commit, a PR or an issue.

## 1. Offline baseline

`scripts/check.sh` must be green before the watch is involved. It runs fmt, clippy,
every Rust test, `swift test` in `macos/` and the UI build; it never connects to a watch.

If a previous attempt failed, fix the code offline first. Automatic retries are out of scope; a
live run is one attempt per change.

## 2. Radio-free checks and SDP

```sh
target/HuaBridge.app/Contents/MacOS/huabridge-cli diagnose --device AA:BB:CC:DD:EE:FF
target/HuaBridge.app/Contents/MacOS/huabridge-cli services --device AA:BB:CC:DD:EE:FF --json
target/HuaBridge.app/Contents/MacOS/huabridge-cli diagnose --device AA:BB:CC:DD:EE:FF --report
```

`diagnose` reads only state macOS already holds: the TCC grant, IOBluetooth's paired/connected
view and the cached SDP record. `services` performs the SDP query and prints the Huawei UUID and
the channel number.

For the MagicWatch 2 the expected SDP answer is:

- `found: true` for `82FF3820-8411-400C-B85A-55BDB32CF060` (the **Huawei** UUID, not the Honor
  one), and
- an RFCOMM channel is present. The report prints only `rfcommChannelPresent: true`, not the
  number.

`diagnose --report` also prints the registry row (`id`, `support`, `family`, `verified`,
`quirksSource`, `quirksInheritedFrom`, `transport`, `authHint`, `quirkCount`, `expectedSdp`), the
host facts and, when a verified credential already exists, the session facts. For an experimental
row, `support` is `experimental`, `family` is `harmonyFit`, `quirksSource` is `inherited` and
`quirksInheritedFrom` is `watch-fit-4`; the report is the starting evidence, not a promotion. Before the first `pair` the session is `skipped` with
`reason: "noVerifiedCredential"`; that is expected and is still a useful baseline to paste.

**Accept / decline on the watch.** No prompt should appear for these read-only commands. If macOS
shows a pairing prompt while opening RFCOMM, cancel it; `services` and `diagnose` do not need a
bond.

## 3. One pairing attempt

```sh
HUABRIDGE_TRACE=1 target/HuaBridge.app/Contents/MacOS/huabridge-cli \
  pair --device AA:BB:CC:DD:EE:FF --confirm-same-account-pair --json \
  2> "$TMPDIR/huawei-verify-honor-magicwatch-2-pair.log"
```

Before starting, tell the user:

- **Accept** the on-watch confirmation to pair/connect to this Mac, when it appears.
- **Decline** any reset, restore, factory-settings or "clear data" prompt. A reset would drop the
  watch's Huawei Health pairing and the Mac's token.
- Cancel any unrelated transfer, app-install or watchface prompt.

`pair` sends one same-account bind and submits the account (`1a/05`) when the capability answer
advertises it; an older watch without the account service reports `notAdvertised` and still
completes (see `honor-magicwatch-2.md`). It may recover **once** from
`StoredCredentialRejected` by backing up the old record and starting a first bind; that is the
only retry in the flow. If the run fails for any other reason: stop, read the trace, fix offline,
then ask for a new attempt.

## 4. Trace capture rules

`HUABRIDGE_TRACE=1` writes one line per message on **stderr**: direction, `service/command`,
payload length, `tag:length` pairs, JSON key names and safe single bytes (framing, negotiation
auth type, HiChain request id). It never prints values.

- Keep the log outside the repository or under `target/`; never commit it.
- Never paste the log, PacketLogger captures, `samples/`, `credentials.json`, `.env` or a raw
  protocol dump into an issue, PR or doc.
- The only sanctioned paste is `diagnose --report` output and the template in §9, both of which
  contain protocol ids, booleans and non-identifying version strings only.
- `docs/debugging.md` explains how to read a failed trace;
  `docs/history/investigation-2026-11.md` records why the existing SDP and pairing guards exist.

## 5. Report after pairing

```sh
target/HuaBridge.app/Contents/MacOS/huabridge-cli diagnose --device AA:BB:CC:DD:EE:FF --report
```

With the stored credential this opens **one read-only `fetch device` session** and reports:

- `session.status`, `pairingIntent`, `authenticationPath`;
- `linkParameters.deviceSupportType`, `authenticationVersion`, `authenticationMode`;
- `transactionsEncrypted.observed` and `.negotiatedMethod`, plus `.expected` and
  `.expectedSource: "profile"`;
- the capability map (`serviceCount`, ids, `commandCount`, `expandedCapabilityCount`);
- `versions` (`hardwareVersion`, `softwareVersion`, `productModel`) and **never** the serial or
  device name;
- `steps` for `linkParameters`, `deviceStatus`, `negotiation`, `authenticating`, `capabilities`,
  `accountSubmitted` and `productInformation`, and the `1a/05` `accountResponse`.

For the MagicWatch 2, check that:

- the chosen `authenticationPath` matches the LinkParams support type by the reference client's
  `isHiChain3` rule (4 → HiChain 3, 2/8 → HiChain Lite, 0/1/3 → HiChain/Legacy);
- `expectedSdp` is `huawei`;
- `transactionsEncrypted.expected` is `false` and comes from the profile's
  `transactions_encrypted`, which mirrors `HonorMagicWatch2Coordinator` overriding
  `isTransactionCrypted()`. `observed: false` is then the correct plaintext result; an
  `observed: true` is a real deviation to record, not the Fit 4's expected behaviour.

`--json` prints the same report as JSON. Neither form contains an address, account id, serial,
nonce, key, device name or health value.

A failed session is still a successful report: `session.status` is `"failed"`, `detail` carries
the redacted connect error and `steps` marks the failing stage. The command exits 0 because the
report was produced; read the status and steps, not the exit code, when judging the attempt.

## 6. Read every data area once

One read per area. Do not loop a failing area; a capability gate (`skipped`) is an answer, a
transport timeout is not. Use a fresh sample root so this run is distinguishable:

```sh
OUT=samples/$(date +%F)-honor-magicwatch-2
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch capabilities --device AA:BB:CC:DD:EE:FF --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch device      --device AA:BB:CC:DD:EE:FF --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch activity    --device AA:BB:CC:DD:EE:FF --since 7d --max-records 2000 --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch sleep       --device AA:BB:CC:DD:EE:FF --since 7d --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch workouts    --device AA:BB:CC:DD:EE:FF --since 30d --no-workout-samples --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch alarms      --device AA:BB:CC:DD:EE:FF --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch watchfaces  --device AA:BB:CC:DD:EE:FF --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch apps        --device AA:BB:CC:DD:EE:FF --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch music       --device AA:BB:CC:DD:EE:FF --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch contacts    --device AA:BB:CC:DD:EE:FF --out "$OUT"
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch p2p         --device AA:BB:CC:DD:EE:FF --out "$OUT"
# Files last: it is the longest area and needs a link the phone is not holding.
target/HuaBridge.app/Contents/MacOS/huabridge-cli fetch files       --device AA:BB:CC:DD:EE:FF --since 7d --out "$OUT"
```

- `--since`/`--until` accept `YYYY-MM-DD`, ISO 8601 or a day offset; the default window is the last
  7 days. `--max-records` defaults to 2000.
- The first workouts pass uses `--no-workout-samples`; a second pass without it is a **new
  observation**, not a retry, and only if summaries already worked.
- Add `--ecg-samples` only if the watch advertises ECG and the user asked for waveform values.
- Do not run `music upload`, `music delete`, `watchfaces activate` or `watchfaces delete` during
  verification. They are writes outside the read path.
- After the first `files` run, ask the user to open Huawei Health on the phone and confirm it still
  reconnects. A file run that breaks the phone pairing is a finding, not a success.

Areas without the advertised gate are `skipped`, not failed; record the gate from the capability
summary.

## 7. Recording a deviation as a quirk

A deviation is only a quirk when the trace shows it and the reference client does not already do the same
thing. Record it in all four places, in this order:

1. **`Quirks` field** (`crates/huabridge-devices/src/quirks.rs`): a named `bool` whose doc comment
   states the observation, the date and the trace command. Contract types are coordinator-owned;
   ask before editing, and do not reuse a Fit 4 flag for a different observation.
2. **Registry row**: add the flag to the model's own `Quirks` constant (only after verification);
   never copy `Quirks::WATCH_FIT_4`.
3. **`docs/architecture.md`**, "Model quirks": one row with *Flag*, *Effect*, *Where it is applied*
   and the *the reference client default*. A gated effect names the consumer that reads the flag; a
   general tolerant superset says so and justifies why it is safe for every model.
4. **Simulator and tests**: `huabridge-sim` reproduces the watch side without
   `huabridge_proto::{auth, codec}` (it may use `crc`, `frame`, `message`, `tlv`), and a session or
   conformance test proves the flag changes the outcome. If the deviation cannot be reproduced,
   say so in the architecture table and keep the flag off.

The report is the evidence for steps 1–3: quote its `--json` values and the step result, not the
raw trace.

## 8. When to flip the tier to `verified`

Flip the row to `Support::Verified` only when **all** of these hold:

- SDP returns the UUID the registry row expects, with an RFCOMM channel.
- One bind succeeded and a later run reconnected with the stored credential (the report shows
  `session.status: "ok"` and a sensible `pairingIntent`).
- The chosen `authenticationPath` agrees with LinkParams and the reference client's selector.
- Every advertised area was read once; every unread area is `skipped` by a capability gate, not a
  timeout.
- Every deviation has a `Quirks` flag, an architecture-table row, and a test or simulator case —
  or is documented as not reproducible with the flag off.
- `scripts/check.sh` is green.
- The paste-able report was checked for identifiers: no address, account id, serial, nonce, key,
  device name or health value.
- `docs/devices/README.md` changes the row's Status to `verified` and adds its quirks sentence.

For a row that inherited its quirks, also replace `QuirksSource::InheritedFrom("watch-fit-4")`
with `QuirksSource::Observed` and give the row its own `Quirks` constant; never leave it pointing
at the Fit 4 after the model has observations of its own. If the model's quirks turn out not to
match the Fit 4's, remove the inherited flags that do not reproduce and record that in the results
template.

Then change the registry row (a dedicated constructor like `watch_fit_4()` when the row needs its
own quirk set). Keep the the reference client source in `RegistryEntry::source`; the table stays
reproducible. If any item above is missing, the row stays at its current tier (`untested` or
`experimental`) and the evidence is attached to the open item.

### Owner-decision exception (2026-12-08)

The repository owner decided that **Huawei Watch Fit 3**, **Watch Fit 4 Pro**, **Watch Fit 5** and
**Watch Fit 5 Pro** are `Support::Verified` although none of the four was run against real
hardware. The evidence is the reference client's coordinators: each differs from the Fit 4's only
in presentation, and the Fit 4's behaviour is verified. The rows therefore keep
`QuirksSource::InheritedFrom("watch-fit-4")` — `Support::Verified` does not make those quirks
observed — and their write gates are the verified ones.

This is a deliberate exception to the checklist above, not a precedent: every other row still
needs its own trace, and a later real-watch run should replace each inherited quirk set with
`Observed` and fill the §9 template. Two consequences a reviewer must accept knowingly:

- the four models' screens (`408×480`/`480×408`), auth path and envelope are **not** independently
  confirmed;
- the desktop and CLI treat their writes like the Fit 4's, with no experimental warning.

## 9. Results template

Copy this into the pull request. Replace every placeholder; keep the report itself attached, not
the trace.

```markdown
### Model verification: <display name> (`<id>`)

- Date / region / firmware: <YYYY-MM-DD> / <region> / <softwareVersion from --report>
- Registry row: support=<verified|experimental|unverified>, family=<harmonyFit|other>,
  quirksSource=<observed|inherited from watch-fit-4>
- Registry row: transport=<classic|le>, SDP=<huawei|honor|none>, source=<source file>
- The reference client: isTransactionCrypted=<true|false>, supportsHiChainPake=<yes|no|absent>
- SDP: expectedRecordFound=<bool>, rfcommChannelPresent=<bool>
- Session: status=<ok|failed|skipped>, intent=<firstBind|resumeBind|reconnect>,
  authPath=<legacy|hiChainLite|hiChain>
- LinkParams: supportType=<n>, authVersion=<n>, authMode=<n>
- Encryption: observed=<bool>, negotiatedMethod=<aesCbc|aesGcm>,
  expected=<bool> (profile)
- Capabilities: services=<n>, commands=<n>, expandedBits=<n>
- Steps: <copy the Steps line from --report>
- Account submission: <accountResponse>

| Area | Result | Records | Gate / note |
|---|---|---|---|
| capabilities | <ok|skipped|error> | — | |
| device | | | |
| activity | | | |
| sleep | | | |
| workouts | | | |
| alarms | | | |
| watchfaces | | | |
| apps | | | |
| music | | | |
| contacts | | | |
| p2p | | | |
| files | | | |

**Deviations and quirks.** <none, or a table: observation → Quirks flag → architecture row →
test/sim case>

**Follow-ups.** <open questions, unsupported areas, files re-check>

**Verdict.** <stays untested | stays experimental | promote to verified> — <one sentence why every §8 condition holds>

**Privacy check.** Report pasted from `diagnose --report`; no address, account id, serial, key,
nonce, device name or health value; no trace, `samples/`, PacketLogger capture or credential file
attached.
```

## Related documents

- `docs/devices/README.md` — registry table, transport/SDP rules and the verified/untested status.
- `docs/debugging.md` — `diagnose`, `services`, `probe`, trace reading and unreachable-watch causes.
- `docs/architecture.md` — model quirks table, front-end selection and the supporting-other-models
  rules.
- `docs/data/README.md` — area gates and `fetch` options; `docs/data/samples.md` — where samples go.
- `docs/fit4-connection-flow.md` and `docs/data/fit4-observed.md` — the only fully verified
  sequence, the account submission and the Fit 4 quirks.
