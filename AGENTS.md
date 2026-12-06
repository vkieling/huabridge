# HuaBridge

Desktop and CLI access to Huawei watches. The Watch Fit 4 is the only verified model; Gadgetbridge's
Huawei implementation is the protocol reference, and the Fit 4 quirks in `docs/` bind equally.
`CONTRIBUTING.md` is normative for humans.

## Working loop

- `scripts/check.sh` is the only gate; it never connects to a watch, and a change is done when it is
  green. If rustup is not on PATH, prefix commands with
  `export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`.
- Live commands run from `target/HuaBridge.app/Contents/MacOS/huabridge-cli`, after
  `scripts/build-cli-app.sh`: the bundle carries the Bluetooth usage description macOS requires,
  `cargo run` does not.
- `~/.config/huabridge/credentials.json` (0600) is the only credential source; no command
  re-prompts.

## Git workflow

`main` is protected for everyone, the owner included: no direct or force pushes, only pull
requests.

- Work on a `type/short-topic` branch (`fix/windows-paths`), commit Conventional Commits,
  `type(scope): summary` (`fix(desktop): …`), and push only once `scripts/check.sh` is green.
- Open the PR with `gh pr create` only when the user asked; vkieling alone merges. Agents never run
  `gh pr merge` or an admin bypass unless the user explicitly says so in this conversation.
- A PR merges only when `Linux Rust gates`, `macOS gates`, `Windows Rust gates`,
  `macOS desktop bundle (unsigned)` and `gitleaks (full history)` pass and every review conversation
  is resolved; merged branches auto-delete.
- Dependabot PRs pass the same checks; a fork PR from an outside contributor runs workflows only
  after the owner approves.

## Tests

A test must protect behaviour a user, the watch or the protocol depends on (parsing, encoding,
`huabridge_proto::policy`, redaction, sync order, simulator flows, real bug fixes); if you cannot
name the failure it catches, do not add it.

- Never restate a constant, `Debug`/`Default`, a getter, a re-export, exact CSS or layout, copy that
  is not a contract, library or language behaviour, or that a mock echoes its input.
- Fold near-identical table rows into one parameterized test (`it.each`, a Rust table).
- Nothing the compiler or type checker already proves: `Send`, exhaustive maps, prop or return
  shapes.
- No tests of mock or demo data, and no restating a constants table, registry or default.
- UI tests assert behaviour, not markup: no copy (unless it is a promise to the user, such as
  privacy, licence or "nothing was sent"), class names, CSS tokens, colours, layout order, ARIA
  wiring, `href`s, or that a click calls a prop.
- Test logic once, in `lib/` or `data/`; a screen test covers only the wiring a `lib/` test cannot.
- No real time: no sleeps and no fake timers. Flush promises or wait for the observable condition.
  A real or fake wait is allowed only when the timeout itself is the behaviour under test; in the
  UI, disable the lint rule inline and say why.

## Layout and contracts

- `crates/*/src/lib.rs` and every `mod.rs` declare all modules up front: edit implementation files,
  and agree in the issue or pull request before touching `lib.rs`, a `mod.rs`, a shared `Cargo.toml`
  or a contract type.
- New readers live in `huabridge-proto` (parsing) and `huabridge-session` (orchestration), shared by
  CLI, desktop and simulator.
- `huabridge-config` alone names `HUABRIDGE_*` environment variables and storage directories; new
  paths and switches use its `env` and path helpers, never a hardcoded name or `.config/huabridge`.
- `huabridge-sim` never depends on `huabridge_proto::{auth, codec}`; it independently implements the
  watch side.
- Only dependencies already in the crate's `Cargo.toml`; `npm install` only in the desktop UI.
- Watch-side changes go in Rust or the simulator; `macos/` keeps only the Bluetooth helper.

## Live watch rules

The watch is the user's real device, bound to their Huawei account and phone.

- Live commands only for a class the user authorized in this conversation: read-only
  `diagnose`/`services`/`probe`/`fetch`, trust-changing `pair`, or watch writes (music, watch faces).
- One attempt per change: read the trace, fix offline, retry. No automatic retries.
- Send only what `docs/fit4-connection-flow.md` lists; time, settings, sync, reset and
  account-switch commands stay unsent (`huabridge_proto::policy` enforces this).
- Every authenticated connection submits the account (`1a/05`) after capability discovery; without
  it the Fit 4 cuts the link after ~26 s. `--no-submit-account` skips it for one diagnostics run; no
  environment variable does.
- `fetch` follows `docs/data/README.md`: it never binds, sends only the replies the watch requires
  plus the account submission, and fetches files last before the user confirms Huawei Health still
  reconnects.
- Before pairing, tell the user to accept the on-watch confirmation and decline any reset/restore
  prompt.

## Privacy

Account IDs, addresses, PINs, nonces, tokens, session keys and health values stay out of output,
commits, docs and external requests; examples use `AA:BB:CC:DD:EE:FF`, `FF:FF:FF:xx:xx:xx` and fake
IDs. Read the account ID with `account status` (masked), never by printing `.env` or `account.json`.
`HUABRIDGE_TRACE=1` is the sanctioned wire view — tags, lengths, JSON key names — and new trace
output keeps that shape. Never commit `samples/`, `.env`, PacketLogger captures or raw protocol
dumps.

## Documentation

`docs/README.md` indexes every document. Read `docs/architecture.md` before adding a module or
contract type, `docs/data/README.md` before changing a reader or `fetch`, and
`docs/helper-protocol.md` before touching the helper's NDJSON, `docs/debugging.md` when a live run
fails, and `docs/devices/verification.md` before promoting a registry row to verified.
