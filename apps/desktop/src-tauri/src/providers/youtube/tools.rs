//! Tool discovery for the YouTube source (lane **Y1**).
//!
//! The app never bundles or installs anything. It looks for the user's own Homebrew-installed
//! `yt-dlp` and `ffmpeg` in the two Homebrew prefixes and on `PATH`, reads their versions, and
//! reports what it found. A missing tool becomes a [`ToolInfo`] with an install hint; no command
//! tries to run with a partial tool set.
//!
//! Discovery rules (see `docs/desktop-youtube-source.md`):
//!
//! - `/opt/homebrew/bin` (Apple Silicon), `/usr/local/bin` (Intel) and then `PATH`, first match wins;
//! - a candidate must be an executable file, not a directory or a broken symlink;
//! - the version commands are `yt-dlp --version` and `ffmpeg -version` with a short timeout;
//! - an optional user-set path is a later feature; when it arrives it is tried first and is still
//!   validated the same way.
//!
//! Nothing here touches the network. Lane Y1 replaces the stub `detect()` body.

use super::NOT_IMPLEMENTED;
use super::types::{ToolInfo, YoutubeToolStatus};

/// The two executables one download needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoutubeTools {
    /// The `yt-dlp` that will be invoked.
    pub yt_dlp: ToolInfo,
    /// The `ffmpeg` directory or binary passed with `--ffmpeg-location`.
    pub ffmpeg: ToolInfo,
}

impl YoutubeTools {
    /// The status DTO with the stored notice flag.
    #[must_use]
    pub fn status(&self, notice_accepted: bool) -> YoutubeToolStatus {
        YoutubeToolStatus {
            yt_dlp: self.yt_dlp.clone(),
            ffmpeg: self.ffmpeg.clone(),
            notice_accepted,
        }
    }

    /// True when both executables are usable.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.yt_dlp.found && self.ffmpeg.found
    }
}

/// Discovers the two tools. Makes no network request and starts no download.
///
/// Lane **Y1** fills the body. The stub returns two missing tools carrying the contract message so
/// `youtube_tool_status` is the one command that can answer before the feature lands.
#[must_use]
pub fn detect() -> YoutubeTools {
    YoutubeTools {
        yt_dlp: ToolInfo::missing(NOT_IMPLEMENTED),
        ffmpeg: ToolInfo::missing(NOT_IMPLEMENTED),
    }
}
