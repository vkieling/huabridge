//! Regenerates `apps/desktop/ui/src/bindings.ts` without starting the Tauri application.
//!
//! `cargo run -p huawei-desktop --example export-bindings`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    huawei_desktop_lib::write_bindings()
}
