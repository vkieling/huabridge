//! Regenerates `apps/desktop/ui/src/bindings.ts` without starting the Tauri application.
//!
//! `cargo run -p huabridge --example export-bindings`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    huabridge_lib::write_bindings()
}
