# Synthetic fixtures

Byte-level test vectors exported from the frozen Swift reference in `macos/`. Every Rust lane
loads the same committed files through the `test-fixtures` crate (`crates/test-fixtures`), so a
port is checked against the behaviour of the code that was verified on the real Watch Fit 4.

Everything here is synthetic. Inputs come from the Swift tests or from the layouts in `docs/data/`
and use fake addresses (`AA:BB:CC:DD:EE:FF`, `FF:FF:FF:xx:xx:xx`), a fake account ID and the
documented test PINs (`123456`, `246810`). No watch data, real nonce, token or key appears here.

## Generating

```sh
cd macos
EXPORT_FIXTURES=1 swift test --filter FixtureExport
```

The exporter writes `fixtures/<group>/<suite>.json`. Without `EXPORT_FIXTURES=1`, `swift test`
regenerates the documents in memory and fails when a committed file is missing, stale, or has no
producer. `scripts/check.sh` therefore catches drift between the Swift reference and the fixtures.

Do not edit a fixture by hand. Change the Swift exporter (or, when a test proves it, the Swift
source) and regenerate. If the Rust lane disagrees with a fixture, the Rust code is wrong unless
the Swift and Java sources show the fixture itself is wrong; report that instead of editing it.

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
`watchError(100010)`.

## Loading

```rust
let suite = test_fixtures::load("proto", "crc16");
suite.assert_all(|case| {
    let bytes = case.hex_in("bytesHex");
    let expected = case.u64_out("crc16") as u16;
    if huawei_proto::crc::crc16(&bytes) == expected { Ok(()) } else { Err("CRC mismatch".into()) }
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
