# HuaweiFitCLI

macOS Swift CLI that talks to a Huawei Watch Fit 4 over Bluetooth Classic RFCOMM using a port of Gadgetbridge's Huawei protocol. The package is split into `HuaweiWatchCore` (wire/auth/credentials), `HuaweiWatchData` (readers and parsers), `HuaweiWatchMacBT` (IOBluetooth transport) and the `HuaweiFitCLI` executable; keep new readers in `HuaweiWatchData` so other front ends can reuse them. The reference checkout lives at `~/code/Gadgetbridge` (`app/src/main/java/nodomain/freeyourgadget/gadgetbridge/{devices,service/devices}/huawei/`); when Swift and Java disagree, Gadgetbridge is the spec until a real-watch trace says otherwise.

## Working loop

- `swift test` is fully offline and must stay green.
- Live commands must run from the app wrapper (`./scripts/build-app.sh`, then `.build/HuaweiFitCLI.app/Contents/MacOS/huawei-fit …`). The bundle carries the Bluetooth usage description macOS requires; `swift run` against the watch is not representative.
- Watch credentials live in `~/.config/huawei-fit/credentials.json` (mode 0600); rebuilding never prompts. Keychain is read only by `credentials migrate`, to import records created by builds before the file store existed.

## Live watch rules

The watch is the user's real device, bound to their Huawei account and phone.

- Run a live command only when the user has authorized that class of operation in the current conversation (read-only `diagnose`/`services`/`probe` versus trust-changing `pair`).
- One attempt per change; read the trace, fix offline, then try again. Automatic retries are out of scope.
- Send only what the flow in `docs/fit4-connection-flow.md` lists. Time, settings, sync, reset and account-switch commands stay unsent.
- Reads follow `docs/data/`: `fetch` never binds, never submits the account, and only sends the replies the watch requires (`2C/06`, P2P `cmd 3`). Fetch files last and ask the user to confirm Huawei Health still reconnects after the first file run.
- Tell the user beforehand to accept an on-watch pairing confirmation and to decline any reset/restore prompt.

## Privacy

The Huawei account ID, Bluetooth addresses, PINs, nonces, tokens and session keys stay out of output, commits, docs and external requests. Use `AA:BB:CC:DD:EE:FF` and masked IDs in examples. The CLI reads the account ID from `HUAWEI_USER_ID` in `.env`; check it through `account status` (masked) and keep the file's contents out of your own output. `HUAWEI_FIT_TRACE=1` is the sanctioned way to see wire traffic: it prints tags, lengths and JSON key names only. Keep new trace output to that shape.

## Where things are explained

- `docs/fit4-connection-flow.md`: the Fit 4's observed connect/auth sequence, its quirks versus Gadgetbridge, and the credential lifecycle. Read before touching `HuaweiPairingCoordinator`, `HuaweiHiChainClassic`, `HuaweiCommandSession` or credentials.
- `docs/debugging.md`: diagnostic tools (`diagnose`, trace, PacketLogger, `bluetoothd` logs) and how each failure stage presents.
- `docs/investigation-2026-11.md`: chronological record of how SDP and pairing were debugged; consult for why a guard or workaround exists.
- `docs/data/README.md`: the data areas, capability gates and `fetch` options. `capabilities.md`, `activity.md`, `sleep.md`, `workouts.md`, `files.md`, `p2p.md` and `other.md` hold the byte layouts. Read the relevant page before changing a reader or parser.
- `docs/data/samples.md`: where fetched samples are stored; `samples/` is git-ignored and must never be committed or pasted into issues.
