# HuaBridge

Desktop and CLI access to Huawei watches: a Rust workspace (`crates/`, `apps/`), a Tauri 2 desktop
app, and the macOS Bluetooth Classic helper in `macos/`. The Watch Fit 4 is the only verified model.
Gadgetbridge's Huawei implementation is the protocol reference; the Fit 4 quirks in `docs/` bind
equally. `CONTRIBUTING.md` is normative for humans.

## Working loop

- `scripts/check.sh` is the only gate: cargo fmt, clippy `-D warnings`, all Rust tests, `swift test`
  in `macos/`, UI install/build/lint/test. It never connects to a watch; a change is done when it is
  green.
- When rustup is not on the default PATH, prefix commands with
  `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`.
- Live commands run from the bundle: `scripts/build-cli-app.sh`, then
  `target/HuaBridge.app/Contents/MacOS/huabridge-fit …`. It carries the Bluetooth usage description
  macOS requires; `cargo run` is not representative against the watch.
- Commit messages follow Conventional Commits, `type(scope): summary`: `fix(desktop): …`, `docs: …`,
  `feat(cli): …`.
- Watch credentials live in `~/.config/huabridge/credentials.json` (mode 0600), the only source;
  rebuilding never prompts.

## Tests

A test earns its place by protecting behaviour a user, the watch or the protocol depends on:
parsing and encoding, `huabridge_proto::policy`, redaction, data completeness, sync ordering,
simulator end-to-end flows and fixes for real bugs. If you cannot name the failure it catches, do
not add it.

- Never restate a constant, `Debug`/`Default`, a getter or a re-export.
- Never pin exact CSS classes, layout declarations or copy that is not a contract.
- Never re-test a library or language behaviour, or assert that a mock echoes its input.
- Fold near-identical table rows into one parameterized test instead of a second test.

## Layout and contracts

- `crates/*/src/lib.rs` and every `mod.rs` declare all modules up front: edit implementation files,
  and agree in the issue or pull request before touching `lib.rs`, a `mod.rs`, a shared `Cargo.toml`
  or a contract type.
- New readers live in `huabridge-proto` (parsing) and `huabridge-session` (orchestration), shared by
  CLI, desktop and simulator.
- `huabridge-config` alone names the pre-rename environment variables and storage directories; new
  paths and switches use its `env`/`migration` helpers, never a hardcoded `HUABRIDGE_*` name or
  `.config/huabridge`.
- `huabridge-sim` never depends on `huabridge_proto::{auth, codec}`; it independently implements the
  watch side.
- Only dependencies already in the crate's `Cargo.toml`; `npm install` only in `apps/desktop/ui`.
- Watch-side changes go in Rust or the simulator; `macos/` keeps only the Bluetooth helper.

## Live watch rules

The watch is the user's real device, bound to their Huawei account and phone.

- Live commands only for a class the user authorized in this conversation: read-only
  `diagnose`/`services`/`probe` versus trust-changing `pair`.
- One attempt per change: read the trace, fix offline, retry. No automatic retries.
- Send only what `docs/fit4-connection-flow.md` lists; time, settings, sync, reset and account-switch
  commands stay unsent (`huabridge_proto::policy` enforces this).
- Every authenticated connection submits the account (`1a/05`) after capability discovery; without
  it the Fit 4 cuts the link after ~26 s. `--no-submit-account` disables the step for one diagnostics
  run; no environment variable does.
- `fetch` follows `docs/data/README.md`: it never binds and sends only the replies the watch requires
  (`2C/06`, P2P `cmd 3`) plus the account submission. Fetch files last, then have the user confirm
  Huawei Health still reconnects.
- Before pairing, tell the user to accept the on-watch confirmation and decline any reset/restore
  prompt.

## Privacy

Account IDs, addresses, PINs, nonces, tokens, session keys and health values stay out of output,
commits, docs and external requests; examples use `AA:BB:CC:DD:EE:FF`, `FF:FF:FF:xx:xx:xx` and fake
IDs. The CLI reads the account ID from `HUABRIDGE_USER_ID` in `.env` or
`~/.config/huabridge/account.json` (0600 file, 0700 directory); read it via `account status` (masked).
`HUABRIDGE_TRACE=1` is the sanctioned wire view — tags, lengths, JSON key names — and new trace
output keeps that shape. Never commit `samples/`, `.env`, PacketLogger captures or raw protocol
dumps.

## Where things are

`docs/README.md` indexes every document; read the matching one first:

- `docs/architecture.md` — modules, dependencies, contract types.
- `docs/fit4-connection-flow.md` — pairing, HiChain, command session, credentials.
- `docs/data/README.md` and its area pages — readers, parsers, `fetch`.
- `docs/debugging.md` — stage symptoms when a live run fails.
- `docs/devices/verification.md` — promoting a registry row to verified.
- `docs/helper-protocol.md` — the Bluetooth helper or `huabridge-sim-helper`.
