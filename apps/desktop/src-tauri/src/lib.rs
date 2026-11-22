//! Tauri commands and the app builder.
//!
//! Phase 0a ships one `ping` command so the IPC path and the generated TypeScript bindings can
//! be verified end to end. Lanes H and W add the real session and store commands.

#![allow(unused_crate_dependencies)]
use serde::Serialize;
use specta::Type;
use tauri_specta::Builder;

/// Liveness reply used by the placeholder page and the IPC smoke test.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Pong {
    /// Always `true` when the command ran.
    pub ok: bool,
    /// Build profile of the running backend.
    pub profile: &'static str,
}

/// Returns a liveness reply.
///
/// A plain `#[tauri::command]` with a `specta::Type` result, so `collect_commands!` can export
/// its signature.
#[tauri::command]
#[specta::specta]
fn ping() -> Pong {
    Pong {
        ok: true,
        profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    }
}

/// Builds and runs the desktop application.
pub fn run() {
    let mut builder = Builder::<tauri::Wry>::new().commands(tauri_specta::collect_commands![ping]);

    #[cfg(debug_assertions)]
    export_bindings(&mut builder);

    let invoke_handler = builder.invoke_handler();
    let result = tauri::Builder::default()
        .invoke_handler(invoke_handler)
        .setup(move |app| {
            builder.mount_events(app);
            Ok(())
        })
        .run(tauri::generate_context!());

    if let Err(error) = result {
        tracing::error!(%error, "the Tauri application exited with an error");
    }
}

/// Writes `apps/desktop/ui/src/bindings.ts` during development.
///
/// `tauri-specta` regenerates the file whenever a debug build starts, which keeps the frontend
/// types in step with the commands. A failed export is a warning, never a crash.
#[cfg(debug_assertions)]
fn export_bindings(builder: &mut Builder<tauri::Wry>) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/src/bindings.ts");
    if let Err(error) = builder.export(specta_typescript::Typescript::default(), path) {
        tracing::warn!(%error, "could not export the TypeScript bindings");
    }
}
