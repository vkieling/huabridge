# Desktop shell

Tauri 2 commands and events over `huabridge-session` and `huabridge-store`.

- Check with `scripts/check/rust.sh huabridge` and `scripts/check/bindings.sh`.
- A change to a `#[tauri::command]`, a DTO in `src/dto.rs` or an event changes
  `apps/desktop/ui/src/bindings.ts`: run the scripts above and commit the regenerated file; never
  hand-edit it.
- `src/opener.rs` (`SessionSetup::demo`) and `src/demo.rs` run on the simulator and never open
  Bluetooth.
- Cross-screen behaviour is in `docs/desktop.md`; the Music screen's backend is in
  `docs/desktop-music.md`, "Screen structure" and "Source registry and provider seam".
