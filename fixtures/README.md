# Synthetic fixtures

Byte-level test vectors. Every Rust crate loads the same committed files through the
`huabridge-test-fixtures` crate (`crates/huabridge-test-fixtures`), so a port is checked against
the behaviour of the code that was verified on the real Watch Fit 4.

Everything here is synthetic. Inputs come from the Swift tests or from the layouts in `docs/data/`
and use fake addresses (`AA:BB:CC:DD:EE:FF`, `FF:FF:FF:xx:xx:xx`), a fake account ID and the
documented test PINs (`123456`, `246810`). No watch data, real nonce, token or key appears here.

## Provenance (frozen)

- The fixtures were exported from the Swift reference implementation, which was removed in commit
  `e8412f6` ("Retire the Swift CLI and keep only the Bluetooth helper").
- `git show e8412f6^:macos/Tests/HuaweiFitCLITests/FixtureExport/<File>.swift` recovers the Swift
  exporter, and `git show e8412f6^:macos/Sources/...` any Swift source it used.
- The fixtures are **not regenerated**. Nothing in the repository produces `fixtures/*` from Swift
  any more, and `scripts/check.sh` no longer checks them for drift against a Swift producer.
- New fixtures come only from live-verified Rust output or from `huabridge-sim-helper export`
  (`fixtures/sim`), with any sample data redacted per `AGENTS.md`.

Do not edit a fixture by hand. If Rust disagrees with a fixture, the Rust code is wrong unless the
Swift and Java sources (recoverable from git history and a Gadgetbridge checkout) show the fixture
itself is wrong; report that instead of editing it.

## Format

```json
{
  "schema": 1,
  "suite": "<group>.<suite>",
  "generatedBy": "macos/Tests/HuaweiFitCLITests/FixtureExport/<File>.swift",
  "cases": [
    {
      "name": "stable-case-name",
      "source": "Swift test or function the case came from",
      "input": {},
      "expected": {}
    }
  ]
}
```

Bytes are lowercase hex in keys ending in `Hex`. Arrays of fields are `{ "tag": <int>, "valueHex": "…" }`.
Error expectations use `{ "kind": "<Swift enum case>", "description": "…" }`; `kind` is the stable
part. When a Swift case carries associated values the kind embeds them, for example
`watchError(100010)`. `generatedBy` names the producer the file originally came from; that Swift
path is history now (see "Provenance"), while the simulator suites name
`huabridge-sim-helper export`.

## Loading

```rust
let suite = huabridge_test_fixtures::load("proto", "crc16");
suite.assert_all(|case| {
    let bytes = case.hex_in("bytesHex");
    let expected = case.u64_out("crc16") as u16;
    if huabridge_proto::crc::crc16(&bytes) == expected { Ok(()) } else { Err("CRC mismatch".into()) }
});
```

`assert_all` runs every case and reports every failing case name. It also checks that the closure
ran exactly as many times as the file declares, so a filtered runner cannot pass silently.

## Suites

| Group | Suites |
|---|---|
| `proto` | `crc16`, `tlv`, `frame` |
| `codec` | `link-params`, `device-status`, `security-negotiation`, `capabilities`, `account`, `device-info`, `error-7f` |
| `crypto` | `envelope`, `pin`, `digest`, `bond-key`, `next-iv`, `pbkdf2-hmac` |
| `auth` | `hichain-classic-first-bind`, `hichain-classic-reconnect`, `hichain-classic-resume-bind`, `hichain-classic-bad-proof`, `hichain-lite`, `legacy` |
| `data` | `activity`, `sleep`, `workouts`, `alarms`, `watchfaces`, `apps`, `music`, `contacts`, `p2p`, `file-transfer` |
| `files` | `sequence-data`, `stress`, `ecg`, `gps`, `pdr` |
| `credentials` | `file-store` |
| `sim` | `capabilities`, `device`, `activity`, `sleep`, `workouts`, `alarms`, `watchfaces`, `apps`, `music`, `contacts`, `files`, `p2p` (exported by `huabridge-sim-helper export`; see `crates/huabridge-proto/tests/sim_conformance.rs`) |
