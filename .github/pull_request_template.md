## Summary

<!-- What changes, and why? Link the issue if there is one. -->

## Safety

- [ ] The change adds no automatic retry, reset, unpair or account-switch path.
- [ ] Write commands stay explicit and remain gated by support tier / `--experimental-ok`.
- [ ] I did not need a hardware write to test this, or I describe the authorized live step below.
- [ ] I have not asked a reviewer to run anything against their own watch.

## Gate

<!-- Paste the result line, and say which OS. -->

- [ ] `scripts/check.sh` passes locally (ShellCheck, actionlint, fmt, clippy, Rust tests, `swift test`, UI install/build/lint/test).

## Bindings and contracts

- [ ] If a `#[tauri::command]`, DTO or event changed, `apps/desktop/ui/src/bindings.ts` was regenerated with
      `cargo run -p huabridge-desktop --example export-bindings`.
- [ ] If a data area, contract type or device row changed, the matching `docs/` page was updated.
- [ ] No shared `Cargo.toml`, `lib.rs`/`mod.rs` module list or contract type was edited without agreement.

## Privacy

- [ ] No credential, account ID, Bluetooth address, key, trace, PacketLogger capture, `.bin` file or `samples/` output is included.
- [ ] New fixtures are synthetic, simulator-generated or fully scrubbed.
- [ ] Any log or error text added keeps to tags, lengths and JSON key names.

## Notes for reviewers

<!-- Anything uncertain, follow-up work, or a device that still needs verification. -->
