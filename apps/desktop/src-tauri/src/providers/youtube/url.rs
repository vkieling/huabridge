//! Link validation for the YouTube source (lane **Y1**).
//!
//! The URL is the only untrusted input the source accepts, so it is parsed here before any process
//! is started. The rules in `docs/desktop-youtube-source.md`:
//!
//! - https only (http and arbitrary schemes are refused);
//! - hosts allowed exactly: `youtube.com`, `www.youtube.com`, `m.youtube.com`,
//!   `music.youtube.com` and `youtu.be`; every other host, including look-alikes, is refused;
//! - the link must name a **playlist**, not a video, a channel or a mix: a `list=` query parameter
//!   with a playlist id, or a `youtu.be/playlist?list=…` / `/playlist?list=…` link;
//! - the playlist id matches `[A-Za-z0-9_-]{10,64}`; the `RD…` (Mix/radio), `WL` (Watch Later) and
//!   `LL` (Liked) ids are refused as not public, cookie-free playlists; the source is
//!   [`YoutubeSourceKind::YoutubeMusic`] when the host is `music.youtube.com` and
//!   [`YoutubeSourceKind::Youtube`] otherwise.
//!
//! No cookies, no sign-in and no private/Liked playlist support: those are out of scope.
//!
//! Lane **Y1** replaces the stub bodies. The signatures are final.

use super::YoutubeError;
use super::types::YoutubeSourceKind;

/// A validated playlist reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistRef {
    /// The `list=` id.
    pub playlist_id: String,
    /// The front end the link named.
    pub source: YoutubeSourceKind,
}

/// Validates a pasted playlist link.
///
/// # Errors
///
/// [`YoutubeError::InvalidUrl`] for a non-https link, a host outside the allow-list, a missing or
/// malformed `list=` id, or a link that only names a video.
pub fn parse_playlist_url(_input: &str) -> Result<PlaylistRef, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Validates one video id before it becomes a file name and an argument.
///
/// The id must be a single path-free token of `[A-Za-z0-9_-]` with at most 64 characters, so it can
/// never escape `<app data>/music-library/files/` or be read as a `yt-dlp` option.
///
/// # Errors
///
/// [`YoutubeError::InvalidUrl`] when the id is empty, too long or contains any other character.
pub fn validate_video_id(_id: &str) -> Result<&str, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}
