//! Tauri build script.
//!
//! Besides generating the Tauri context, it makes sure `../ui/dist` exists so
//! `cargo build -p huabridge-desktop` works in a clean checkout where the UI has not been built
//! yet. `npm run build` replaces the placeholder with the real bundle.

use std::fs;
use std::path::Path;

fn main() {
    ensure_frontend_dist();
    tauri_build::build();
}

/// Creates a placeholder `index.html` when the frontend has not been built.
///
/// Tauri embeds the frontend at compile time and fails when the directory is missing. The
/// placeholder is only a build aid; it is never committed because `dist/` is git-ignored.
fn ensure_frontend_dist() {
    let dist = Path::new("../ui/dist");
    if dist.join("index.html").exists() {
        return;
    }
    let created = fs::create_dir_all(dist).and_then(|()| {
        fs::write(
            dist.join("index.html"),
            "<!doctype html><html><body><p>Run `npm run build` in apps/desktop/ui.</p></body></html>",
        )
    });
    if let Err(error) = created {
        println!("cargo:warning=could not create the frontend placeholder: {error}");
    }
}
