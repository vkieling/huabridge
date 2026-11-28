# HuaBridge

Cross-platform desktop and command-line access to Huawei watches: a Rust workspace (`crates/`,
`apps/`) with a Tauri 2 desktop app, plus the macOS Bluetooth Classic helper in `macos/`. The
Watch Fit 4 is the first and only verified model. The reference implementation is Gadgetbridge at
`~/code/Gadgetbridge`
(`app/src/main/java/nodomain/freeyourgadget/gadgetbridge/{devices,service/devices}/huawei/`);
Gadgetbridge plus the documented Fit 4 quirks in `docs/fit4-connection-flow.md` and
`docs/data/fit4-observed.md` are the spec. The Swift CLI was removed in commit `e8412f6`; its
sources stay recoverable from git history with `git show e8412f6^:macos/...`.

## Working loop

- `scripts/check.sh` is the only gate: cargo fmt, clippy `-D warnings`, all Rust tests, `swift
  test` in `macos/` (the Bluetooth helper), and the UI install/build/lint/test. It never connects to a
  watch.
- Rust comes from Homebrew's rustup, which is not on the default PATH; every shell command starts
  with `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`.
- `macos/` now holds only the Bluetooth helper (`HuaweiWatchMacBT`, `HuaweiBTHelper`); `swift
  test` runs in `macos/` and must stay green. The Swift CLI is gone, so change Rust (or the
  simulator) instead of looking for Swift sources in the tree.
- Live commands run from the Rust app wrapper: `scripts/build-cli-app.sh`, then
  `target/HuaBridge.app/Contents/MacOS/huabridge-fit …`. The bundle carries the Bluetooth usage
  description macOS requires; `cargo run` against the watch is not representative.
- Watch credentials live in `~/.config/huabridge/credentials.json` (mode 0600); rebuilding never
  prompts. The file store is the only credential source; Keychain is no longer read.

## Layout and contracts

- `docs/architecture.md`: crate graph, contract types, lane ownership and global code rules.
  Read it before adding a module or a dependency.
- `docs/porting-map.md`: one row per Swift file and Swift test peer, with its Rust module and the
  Gadgetbridge Java files that specify it.
- `docs/helper-protocol.md`: the NDJSON protocol spoken by the macOS Bluetooth helper and by
  `huabridge-sim-helper`.
- `crates/*/src/lib.rs` and every `mod.rs` declare all modules up front. Lanes fill files; they do
  not edit `lib.rs`, `mod.rs`, shared `Cargo.toml`s or a contract type without asking the
  coordinator.
- New readers go in `huabridge-proto` (parsing) and `huabridge-session` (orchestration) so the CLI, the
  desktop app and the simulator all reuse them.
- `huabridge-config` is the only place that names the pre-rename environment variables and storage
  directories. New paths and switches go through its `env`/`migration` helpers instead of a
  hardcoded `HUABRIDGE_*` name or `.config/huabridge`.
- `huabridge-sim` must never depend on `huabridge_proto::{auth, codec}`: the simulator is an
  independent implementation of the watch side.
- Use only dependencies already declared in the crate's `Cargo.toml`. Project-local
  `npm install` is allowed only in `apps/desktop/ui`.

## Live watch rules

The watch is the user's real device, bound to their Huawei account and phone.

- Run a live command only when the user has authorized that class of operation in the current
  conversation (read-only `diagnose`/`services`/`probe` versus trust-changing `pair`).
- One attempt per change; read the trace, fix offline, then try again. Automatic retries are out
  of scope.
- Send only what the flow in `docs/fit4-connection-flow.md` lists. Time, settings, sync, reset and
  account-switch commands stay unsent; `huabridge_proto::policy` enforces this for the Rust code.
- Every authenticated connection submits the account (`1a/05`) after capability discovery, as
  Gadgetbridge does; its absence was the Fit 4's ~26 s connection cut (`docs/data/fit4-observed.md`
  quirk 8). The diagnostics-only `--no-submit-account` CLI flag turns the step off for one
  invocation; no environment variable does.
- Reads follow `docs/data/`: `fetch` never binds and only sends the replies the watch requires
  (`2C/06`, P2P `cmd 3`) plus the account submission. Fetch files last and ask the user to confirm
  Huawei Health still reconnects after the first file run.
- Tell the user beforehand to accept an on-watch pairing confirmation and to decline any
  reset/restore prompt.

## Privacy

The Huawei account ID, Bluetooth addresses, PINs, nonces, tokens, session keys and health values
stay out of output, commits, docs and external requests. Use `AA:BB:CC:DD:EE:FF`,
`FF:FF:FF:xx:xx:xx` and obviously fake IDs in examples. The CLI reads the account ID from
`HUABRIDGE_USER_ID` in `.env` or the desktop app's `~/.config/huabridge/account.json` (0600 file,
0700 directory); check it through `account status` (masked) and keep the file's contents out of
your own output. `HUABRIDGE_TRACE=1` is the sanctioned way to see wire traffic: it prints
tags, lengths and JSON key names only. Keep new trace output to that shape. Never commit
`samples/`, `.env`, PacketLogger captures or raw protocol dumps.

## Where things are explained

- `docs/architecture.md`: crate graph, contracts, lane ownership, code rules.
- `docs/porting-map.md`: Swift → Rust → Gadgetbridge map.
- `docs/fit4-connection-flow.md`: the Fit 4's observed connect/auth sequence, its quirks versus
  Gadgetbridge, and the credential lifecycle. Read before touching pairing, HiChain, the command
  session or credentials.
- `docs/debugging.md`: diagnostic tools (`diagnose`, trace, PacketLogger, `bluetoothd` logs) and
  how each failure stage presents.
- `docs/devices/verification.md`: the runbook for promoting one registry row from untested to
  verified (authorization, `diagnose --report`, trace rules, per-area reads, quirks, evidence).
- `docs/investigation-2026-11.md`: chronological record of how SDP and pairing were debugged;
  consult for why a guard or workaround exists.
- `docs/data/README.md`: the data areas, capability gates and `fetch` options.
  `capabilities.md`, `activity.md`, `sleep.md`, `workouts.md`, `files.md`, `p2p.md` and
  `other.md` hold the byte layouts. Read the relevant page before changing a reader or parser.
- `docs/data/samples.md`: where fetched samples are stored; `samples/` is git-ignored and must
  never be committed or pasted into issues.
