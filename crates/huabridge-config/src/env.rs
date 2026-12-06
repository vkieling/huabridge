//! The `HUABRIDGE_*` environment variables.
//!
//! Every switch and override has exactly one name here and at its call site. An empty value
//! counts as unset, matching the callers' historical `filter(|value| !value.is_empty())`.
//!
//! Each constant is the variable's exact name, so searching for `HUABRIDGE_TRACE` finds the
//! declaration and every reader; a front end imports the constant instead of repeating the string.

use std::ffi::OsString;

/// Huawei account id, else the nearest `.env`, for the CLI's historical order.
pub const HUABRIDGE_USER_ID: &str = "HUABRIDGE_USER_ID";

/// Overrides the desktop app's account setting file location.
pub const HUABRIDGE_ACCOUNT_FILE: &str = "HUABRIDGE_ACCOUNT_FILE";

/// Overrides the Swift-compatible credential file location.
pub const HUABRIDGE_CREDENTIALS_FILE: &str = "HUABRIDGE_CREDENTIALS_FILE";

/// Overrides the platform data directory (database, raw files, cache, music library).
pub const HUABRIDGE_DATA_DIR: &str = "HUABRIDGE_DATA_DIR";

/// Overrides helper discovery for the macOS Bluetooth helper.
pub const HUABRIDGE_BT_HELPER: &str = "HUABRIDGE_BT_HELPER";

/// Enables the redacted per-frame wire trace.
pub const HUABRIDGE_TRACE: &str = "HUABRIDGE_TRACE";

/// Enables the opt-in sync timing summary.
pub const HUABRIDGE_SYNC_TIMING: &str = "HUABRIDGE_SYNC_TIMING";

/// Enables the opt-in upload and helper write timing summaries.
pub const HUABRIDGE_UPLOAD_TIMING: &str = "HUABRIDGE_UPLOAD_TIMING";

/// Turns the per-round `28/06` upload batch off with the literal value `0`.
pub const HUABRIDGE_UPLOAD_BATCH: &str = "HUABRIDGE_UPLOAD_BATCH";

/// Overrides the metadata wait after the `28/07` ack, in milliseconds, for one upload.
pub const HUABRIDGE_UPLOAD_METADATA_WAIT_MS: &str = "HUABRIDGE_UPLOAD_METADATA_WAIT_MS";

/// Sets a diagnostic stall before the first upload chunk, in milliseconds.
pub const HUABRIDGE_UPLOAD_STALL_MS: &str = "HUABRIDGE_UPLOAD_STALL_MS";

/// Runs the desktop app against the simulator when the value is `1`.
pub const HUABRIDGE_DESKTOP_DEMO: &str = "HUABRIDGE_DESKTOP_DEMO";

/// Selects the simulator model at desktop startup.
pub const HUABRIDGE_DESKTOP_DEMO_MODEL: &str = "HUABRIDGE_DESKTOP_DEMO_MODEL";

/// Overrides the desktop provider store directory (`providers/`).
pub const HUABRIDGE_PROVIDERS_DIR: &str = "HUABRIDGE_PROVIDERS_DIR";

/// Names one `spotdl` executable for the desktop Spotify import.
pub const HUABRIDGE_SPOTDL_OVERRIDE: &str = "HUABRIDGE_SPOTDL_OVERRIDE";

/// Names one `yt-dlp` executable for the desktop YouTube import.
pub const HUABRIDGE_YT_DLP_OVERRIDE: &str = "HUABRIDGE_YT_DLP_OVERRIDE";

/// Names one `ffmpeg` executable for the desktop YouTube import.
pub const HUABRIDGE_FFMPEG_OVERRIDE: &str = "HUABRIDGE_FFMPEG_OVERRIDE";

/// Looks up `name`; an empty value counts as unset.
#[must_use]
pub fn var(name: &str) -> Option<OsString> {
    non_empty(std::env::var_os(name))
}

/// [`var`] for callers that want UTF-8 text; a non-UTF-8 value is treated as unset.
#[must_use]
pub fn string(name: &str) -> Option<String> {
    var(name).and_then(|value| value.into_string().ok())
}

/// Drops an empty value, which every caller treats as an unset variable.
fn non_empty(value: Option<OsString>) -> Option<OsString> {
    value.filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_value_counts_as_unset() {
        assert_eq!(non_empty(Some(OsString::new())), None);
        assert_eq!(
            non_empty(Some(OsString::from("value"))),
            Some(OsString::from("value"))
        );
    }
}
