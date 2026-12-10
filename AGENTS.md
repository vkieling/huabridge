# HuaBridge

Desktop and CLI access to Huawei watches. The Watch Fit 4 and the Honor MagicWatch 2 are verified on
real hardware, the rest of the Fit family by owner decision, and the GT 2 (Pro) is experimental;
`docs/devices/README.md` is the source of truth for tiers. Gadgetbridge's Huawei implementation is
the protocol reference, and the model quirks in `docs/` bind equally.
`CONTRIBUTING.md` is normative for humans. Area rules live in the `AGENTS.md` beside the code
(`CLAUDE.md` links to the same file); read it before editing that area.

## Working loop

While working, run `scripts/check/changed.sh` (or the area script it names). Before pushing, run
`scripts/check.sh`; a change is done when the full gate is green. Neither connects to a watch.

- Use `scripts/cargo` for a direct `cargo` call: it fixes the rustup PATH itself.
- Live commands run from `target/HuaBridge.app/Contents/MacOS/huabridge-cli`, after
  `scripts/build-cli-app.sh`: the bundle carries the Bluetooth usage description macOS requires,
  `cargo run` does not.
- `~/.config/huabridge/credentials.json` (0600) is the only credential source; no command
  re-prompts.

## Map

| Path | Owns |
|---|---|
| `crates/huabridge-config` | `HUABRIDGE_*` names and storage directories; leaf, never depends on proto |
| `crates/huabridge-proto` | sans-IO protocol: crc, frame, tlv, policy, trace, crypto, auth, codecs, parsers; no I/O or clock |
| `crates/huabridge-devices` | model registry: transport, auth hint, quirks, support tier; no protocol logic |
| `crates/huabridge-transport` | `Transport`/`Discovery` traits; the only async boundary to hardware |
| `crates/huabridge-session` | connect → authenticate → capabilities → readers; never names a concrete transport |
| `crates/huabridge-store` | SQLite store, JSON credential file and export; session never depends on it |
| `crates/huabridge-sim` | independent virtual watch: auth peers, responders, dataset, engine; shares no client auth/codec |
| `crates/huabridge-test-fixtures` | dev-only loader for `fixtures/*.json`; never a runtime dependency |
| `apps/cli` | the `huabridge-cli` front end and its `--sim` mode; no protocol logic |
| `apps/desktop/src-tauri` | Tauri commands and events over session and store; no protocol logic |
| `apps/desktop/ui` | React screens over `DataSource`; display types only, no Rust structs |
| `macos/` | Bluetooth Classic helper only; no protocol code |

## Task → read → edit

| Change | Read first | Edit |
|---|---|---|
| Data reader or `fetch` area | `docs/data/README.md`, "Areas", then the area's page | `huabridge-proto`, `huabridge-session` |
| Music upload or Music screen | `docs/desktop-music.md`, "On watch management" and "Transfer queue" | `huabridge-session`, `apps/desktop/ui` |
| Helper NDJSON | `docs/helper-protocol.md`, "Requests" | `macos/`, `huabridge-transport` |
| A live run fails | `docs/debugging.md` | — |
| Add a model | `docs/devices/adding-a-model.md` | `huabridge-devices`, optionally `huabridge-sim` |
| Promote a registry row | `docs/devices/verification.md`, "8. When to flip the tier to `verified`" | `huabridge-devices` |
| Simulator scenario | `docs/sim.md`, "Scenarios" | `huabridge-sim` |
| New module or contract type | `docs/architecture.md`, "Protocol contracts" | — |

## Git workflow

`main` is protected for everyone, the owner included: no direct or force pushes, only pull
requests.

- Work on a `type/short-topic` branch (`fix/windows-paths`), commit Conventional Commits,
  `type(scope): summary` (`fix(desktop): …`), and push only once `scripts/check.sh` is green.
- Before opening a PR, rebase the branch onto the latest `origin/main` (`git fetch` first), resolve
  conflicts so every commit still builds, and rerun `scripts/check.sh`.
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

- New readers live in `huabridge-proto` (parsing) and `huabridge-session` (orchestration), shared by
  CLI, desktop and simulator.
- `huabridge-config` alone names `HUABRIDGE_*` variables and storage paths;
  `scripts/check/repo.sh` rejects a literal elsewhere.
- `huabridge-sim` implements the watch side independently; `scripts/check/repo.sh` rejects an
  `auth`/`codec` import from `huabridge-proto`.
- Watch-side changes go in Rust or the simulator; `macos/` keeps only the Bluetooth helper.

## Live watch rules

The watch is the user's real device, bound to their Huawei account and phone.

- Live commands only for a class the user authorized in this conversation: read-only
  `diagnose`/`services`/`probe`/`fetch`, trust-changing `pair`, or watch writes (music, watch faces).
- One attempt per change: read the trace, fix offline, retry. No automatic retries.
- Send only what `docs/fit4-connection-flow.md` lists; time, settings, sync, reset and
  account-switch commands stay unsent (`huabridge_proto::policy` enforces this), except one
  set-time during `pair` on a legacy watch (user-approved; `huabridge_proto::policy`).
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

## Recipes

- One crate's gates: `scripts/check/rust.sh huabridge-proto`
- One test: `scripts/cargo test -p huabridge-proto crc16_matches_known_huawei_request_vector`
- Simulator probe: `scripts/cargo run -q -p huabridge-cli -- --sim default --json probe`
- Other simulator shapes: `--sim <scenario>` and `--sim-model <model>`; `docs/sim.md`, "Scenarios"
  and "Models".
- Redacted wire trace: put `HUABRIDGE_TRACE=1` in front of any command.
- Regenerate bindings: `scripts/check/bindings.sh`
- Regenerate the model table in `docs/devices/README.md`:
  `scripts/cargo run -q -p huabridge-devices --example registry-docs`
- Live CLI bundle: `scripts/build-cli-app.sh`
