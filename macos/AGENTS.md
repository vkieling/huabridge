# macOS Bluetooth helper

Only the Bluetooth helper lives here: `HuaBridgeMacBT` (the IOBluetooth RFCOMM transport) and
`HuaBridgeBTHelper` (the NDJSON process). No Huawei protocol code.

- Check with `scripts/check/macos.sh` (`swift test`); it is skipped off macOS.
- The wire contract is `docs/helper-protocol.md`. A changed request, event, result or error code is
  changed together with `huabridge-transport`'s `swift_helper` client.
- Build with `macos/scripts/build-helper.sh`; the desktop bundle stages the binary through
  `apps/desktop/src-tauri/scripts/stage-helper.sh`.
- Watch-side protocol changes belong in Rust or `huabridge-sim`, not here.
