# Adding a watch model

The path from "my watch is not supported" to a registry row, and optionally a simulator model.
Every step before the last is read-only or offline; promoting a row to `verified` follows
[`verification.md`](verification.md).

## 1. Collect a report

The owner runs, with their own authorization and nothing that writes to the watch:

```sh
huabridge-cli diagnose --report --draft
```

`--report` prints the privacy-safe verification summary; `--draft` adds a draft registry row and
the [`verification.md`](verification.md) §9 results template, both filled from the report's
redacted fields. They paste it into a **Device report** issue. Try it offline first:

```sh
scripts/cargo run -q -p huabridge-cli -- --sim default --sim-model magicwatch2 diagnose --report --draft
```

## 2. Add or correct the registry row

1. Review the draft row: the id, display name, name prefix (trailing dash), coordinator family
   and source file. Keep `AuthHint::Unknown` unless a source states the mode, and add the id to
   `PLAINTEXT_TRANSACTION_MODELS` only when the report observed plaintext transactions.
2. Add it to `Registry::new()` in `crates/huabridge-devices/src/registry.rs`. A new row is
   `Support::Unverified`; a row that borrows another model's quirks records it through
   `QuirksSource::InheritedFrom`, and that source must be a verified row (a test enforces this).
   `Support::Experimental` needs the owner's sign-off; the Fit 3, Fit 4 Pro, Fit 5, Fit 5 Pro and
   GT 2 (Pro) rows use it today.
3. Regenerate the table in [`README.md`](README.md):
   `scripts/cargo run -q -p huabridge-devices --example registry-docs`.
4. A protocol deviation becomes a quirk: one entry in the `quirks!` list in
   `crates/huabridge-devices/src/quirks.rs`, citing the document that records it
   ([`verification.md`](verification.md) §7).

## 3. Optional: a simulator model

When a model needs offline coverage (a new transaction envelope, auth path or capability set),
add one `SimModelSpec` row to `SPECS` in `crates/huabridge-sim/src/model.rs` and a variant to
`SimModel`. The CLI, helper, desktop demo picker and error messages read the table; see
[`../sim.md`](../sim.md), "Models". Identity strings stay obviously synthetic.

## 4. Verify

Run `scripts/check.sh`. Promotion beyond `unverified` follows [`verification.md`](verification.md)
§8 and needs a real watch.
