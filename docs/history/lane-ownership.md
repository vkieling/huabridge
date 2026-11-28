# Lane ownership (historical)

This table records how the Rust port was split into lanes during 2025–2026. It is kept for
history and for explaining why some files and test names still talk about a "lane"; it no longer
describes who owns a file. Today the maintainers named in [`../../CONTRIBUTING.md`](../../CONTRIBUTING.md)
review changes in the affected area.

Phases and lanes ran in the waves listed in the plan. After the workspace skeleton merged, the
files below belonged to the named lane; shared files were owned by the coordinator.

| Lane | Owned |
|---|---|
| HuaBridge rename | `crates/huabridge-config/**`, the environment names and the one-time config/data migration |
| Workspace skeleton | the move to `macos/`, root `Cargo.toml`, `rust-toolchain.toml`, `clippy.toml`, every crate skeleton and `lib.rs`/`mod.rs`, contract types, `crc.rs`, `tlv.rs`, `frame.rs`, `message.rs`, `policy.rs`, `trace.rs`, `docs/architecture.md`, the porting map, `docs/helper-protocol.md`, `scripts/check.sh`, CI, desktop and UI skeletons |
| Fixtures | `fixtures/**`, `crates/test-fixtures/src/lib.rs` |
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
