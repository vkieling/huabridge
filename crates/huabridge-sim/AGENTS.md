# Simulator

An independent implementation of the watch side: auth peers, area responders, a deterministic
dataset and the engine. `docs/sim.md` is the reference.

- Never import `huabridge_proto::{auth, codec}` or a module below either; `scripts/check/repo.sh`
  rejects it. A bug shared with the client would make a test pass twice. `crc`, `frame`, `message`,
  `tlv`, `crypto` and `policy` are allowed.
- Check with `scripts/check/rust.sh huabridge-sim`.
- Add a scenario as a variant in `Scenario` (`src/lib.rs`), its `name`/description in
  `src/scenario.rs`, and a preset over `SimConfig` options in `SimConfig::for_scenario`
  (`src/engine/config.rs`); document it under `docs/sim.md`, "Scenarios". Keep `SimConfig::default()`
  byte-identical for the fixture export.
- A scenario preset never overrides an option the caller set; a new option stays off by default so
  `fixtures/sim/` does not change, and is regenerated with the command in `docs/sim.md`, "Fixture
  export".
