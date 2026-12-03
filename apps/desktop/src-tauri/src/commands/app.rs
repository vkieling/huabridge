//! Liveness, About metadata and the third-party notices.

use super::*;

/// Liveness reply kept from the first desktop skeleton, so an old bundle can prove the IPC path
/// still works.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Pong {
    /// Always `true` when the command ran.
    pub ok: bool,
    /// Build profile of the running backend.
    pub profile: &'static str,
}

/// Returns a liveness reply.
#[tauri::command]
#[specta::specta]
pub(crate) fn ping() -> Pong {
    Pong {
        ok: true,
        profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    }
}

/* -------------------------------------------------------------------- about */

/// App name shown on the About screen and in `--version`-style output.
pub const ABOUT_NAME: &str = "HuaBridge";
/// One-line description; the same sentence the CLI and the README use.
pub const ABOUT_TAGLINE: &str = "An unofficial desktop and CLI companion for Huawei watches";
/// The project licence; `Cargo.toml` carries the same expression.
pub const ABOUT_LICENSE: &str = "AGPL-3.0-or-later";
/// Canonical source repository.
pub const ABOUT_SOURCE_URL: &str = "https://github.com/vkieling/huabridge";
/// The notice file shipped in the bundle's resource directory.
pub const NOTICES_FILE: &str = "THIRD_PARTY_NOTICES.md";
/// Build target the bundle runs on (`macos`, `linux` or `windows`).
pub const ABOUT_PLATFORM: &str = std::env::consts::OS;

/// Identity, licence and source details for the About screen.
///
/// The version comes from Tauri's package info, so it follows `tauri.conf.json` rather than a
/// second copy in the front end.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AboutInfo {
    /// Product name.
    pub name: &'static str,
    /// One-line description.
    pub tagline: &'static str,
    /// Version reported by the running bundle.
    pub version: String,
    /// SPDX licence expression.
    pub license: &'static str,
    /// Source repository.
    pub source_url: &'static str,
    /// Build target the bundle runs on; the UI branches on `linux` for the unverified-Bluetooth
    /// note.
    pub platform: &'static str,
    /// Whether live music and watch-face writes are enabled for this build.
    ///
    /// Demo mode may still write to the simulator: nothing there reaches a watch.
    pub live_watch_writes: bool,
    /// The one sentence a live write control shows while [`Self::live_watch_writes`] is false.
    pub live_write_blocked_reason: Option<&'static str>,
}

/// The app's identity and licence details.
#[tauri::command]
#[specta::specta]
pub(crate) fn about(app: AppHandle) -> AboutInfo {
    AboutInfo {
        name: ABOUT_NAME,
        tagline: ABOUT_TAGLINE,
        version: app.package_info().version.to_string(),
        license: ABOUT_LICENSE,
        source_url: ABOUT_SOURCE_URL,
        platform: ABOUT_PLATFORM,
        live_watch_writes: crate::opener::LIVE_WATCH_WRITES_VERIFIED,
        live_write_blocked_reason: (!crate::opener::LIVE_WATCH_WRITES_VERIFIED)
            .then_some(crate::opener::LIVE_WATCH_WRITES_UNVERIFIED_NOTE),
    }
}

/// The third-party notices shipped with this bundle.
///
/// The command takes no path: the only file it can read is the bundled resource, with a
/// development fallback to the repository checkout when the resource directory has not been
/// populated (for example a `cargo run` debug build).
///
/// # Errors
///
/// [`CommandError::About`] when neither the bundled file nor the development fallback can be read.
#[tauri::command]
#[specta::specta]
pub(crate) fn third_party_notices(app: AppHandle) -> CommandResult<String> {
    let bundled = app
        .path()
        .resolve(NOTICES_FILE, tauri::path::BaseDirectory::Resource)
        .ok();
    read_notices(bundled.as_deref()).map_err(CommandError::About)
}

/// Reads the notices from the first usable candidate.
///
/// `bundled` is the resolved `$RESOURCE/THIRD_PARTY_NOTICES.md`; the development fallback is the
/// repository root next to `LICENSE` and `NOTICE.md`. Both are fixed paths, never caller input.
pub(crate) fn read_notices(bundled: Option<&std::path::Path>) -> Result<String, String> {
    if let Some(path) = bundled
        && path.is_file()
    {
        return std::fs::read_to_string(path).map_err(|error| error.to_string());
    }
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(NOTICES_FILE);
    std::fs::read_to_string(&checkout).map_err(|error| error.to_string())
}

/* --------------------------------------------------------------------- link */

/// Opens one external HTTPS link in the system browser.
///
/// The webview never navigates away from the app bundle; [`links::navigation_guard`] denies any
/// other origin and this command is the explicit route the UI uses for a link the user clicks.
///
/// # Errors
///
/// [`CommandError::ExternalLink`] for a non-HTTPS or malformed URL, or when the browser cannot be
/// started.
#[tauri::command]
#[specta::specta]
pub(crate) fn open_external_url(url: String) -> CommandResult<()> {
    let url = crate::links::validate_external_url(&url)?;
    crate::links::open_in_system_browser(&url)
}
