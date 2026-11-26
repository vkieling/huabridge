//! Synthetic Apple Music data for demo mode.
//!
//! Demo mode never requests `music.apple.com` and never starts `yt-dlp`: the panel gets one
//! obviously fake public playlist whose rows cover the three states the UI has to show — a clean
//! high-confidence match, a low-confidence match with a duration warning, and no match at all. A
//! demo download writes the shared one-second silence WAV and installs it through the same
//! `manifest::add_track` as a live download, with Apple Music's metadata.
//!
//! The browser mock mirrors these fixtures (`apps/desktop/ui/src/data/mock.ts`).

use std::path::{Path, PathBuf};

use super::super::youtube::demo as youtube_demo;
use super::super::youtube::types::{LibraryTrack, ToolInfo, YoutubeSourceKind, YoutubeToolStatus};
use super::AppleMusicError;
use super::types::{
    AppleMusicConfidence, AppleMusicLinkKind, AppleMusicMatch, AppleMusicResolveResult,
    AppleMusicTrack,
};

/// The demo public link. It passes the same URL rules as a real link.
pub const DEMO_PLAYLIST_URL: &str = "https://music.apple.com/us/playlist/example-apple-music-playlist/pl.demoAppleMusic0000000000000001";
/// The demo playlist id.
pub const DEMO_PLAYLIST_ID: &str = "pl.demoAppleMusic0000000000000001";
/// The demo playlist title.
pub const DEMO_PLAYLIST_TITLE: &str = "Example Apple Music Playlist";
/// The demo artist.
pub const DEMO_ARTIST: &str = "Demo Artist";
/// The instant the demo rows were "downloaded".
pub const DEMO_DOWNLOADED_AT: &str = "2026-11-26T10:24:00+01:00";
/// One-second silence WAV size, shared with the YouTube, Spotify and Pocket Casts demo fixtures.
pub const DEMO_AUDIO_BYTES: u64 = 8_044;

/// Demo tool status: both tools "found" with example versions, and the notice accepted.
#[must_use]
pub fn tool_status() -> YoutubeToolStatus {
    let tool = |path: &str, version: &str| ToolInfo {
        found: true,
        path: Some(path.to_owned()),
        version: Some(version.to_owned()),
        problem: None,
    };
    YoutubeToolStatus {
        yt_dlp: tool("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
        ffmpeg: tool("/opt/homebrew/bin/ffmpeg", "8.0.1"),
        notice_accepted: true,
    }
}

/// The three-row demo list: one high-confidence match, one low-confidence match, one without a
/// match.
#[must_use]
pub fn resolve() -> AppleMusicResolveResult {
    AppleMusicResolveResult {
        kind: AppleMusicLinkKind::Playlist,
        apple_music_id: DEMO_PLAYLIST_ID.to_owned(),
        title: Some(DEMO_PLAYLIST_TITLE.to_owned()),
        items: vec![
            AppleMusicTrack {
                apple_music_id: "1111111111".to_owned(),
                title: "Example Session One".to_owned(),
                artist: DEMO_ARTIST.to_owned(),
                duration_seconds: Some(214),
                matched: Some(AppleMusicMatch {
                    video_id: "demoTopic01".to_owned(),
                    title: "Example Session One".to_owned(),
                    channel: format!("{DEMO_ARTIST} - Topic"),
                    duration_seconds: Some(214),
                    confidence: AppleMusicConfidence::High,
                }),
                duration_mismatch: false,
                in_library: false,
            },
            AppleMusicTrack {
                apple_music_id: "2222222222".to_owned(),
                title: "Example Session Three".to_owned(),
                artist: DEMO_ARTIST.to_owned(),
                duration_seconds: Some(245),
                matched: Some(AppleMusicMatch {
                    video_id: "demoLive03".to_owned(),
                    title: "Example Session Three (Live)".to_owned(),
                    channel: "Cover Channel".to_owned(),
                    duration_seconds: Some(232),
                    confidence: AppleMusicConfidence::Low,
                }),
                duration_mismatch: true,
                in_library: false,
            },
            AppleMusicTrack {
                apple_music_id: "3333333333".to_owned(),
                title: "Example Session Nine".to_owned(),
                artist: DEMO_ARTIST.to_owned(),
                duration_seconds: Some(201),
                matched: None,
                duration_mismatch: false,
                in_library: false,
            },
        ],
        unmatched_count: 1,
        truncated: false,
        reported_total: Some(3),
    }
}

/// Writes the shared one-second silence WAV for one demo row into the Apple Music cache.
///
/// The caller installs the returned file through `library::manifest::add_track`; the demo never
/// pretends an MP3 encoder ran, so the row says `wav`.
///
/// # Errors
///
/// [`AppleMusicError::Library`] when the cache directory or the file cannot be written.
pub fn write_download(
    cache_root: &Path,
    video_id: &str,
    title: &str,
    artist: &str,
    duration_seconds: Option<u32>,
    playlist_title: Option<&str>,
) -> Result<(PathBuf, LibraryTrack), AppleMusicError> {
    let payload = youtube_demo::audio_payload();
    std::fs::create_dir_all(cache_root).map_err(|_| {
        AppleMusicError::Library("The demo download directory could not be created.".to_owned())
    })?;
    set_mode(cache_root, 0o700);
    let path = cache_root.join(format!("{video_id}.wav"));
    std::fs::write(&path, &payload).map_err(|_| {
        AppleMusicError::Library("The demo audio file could not be written.".to_owned())
    })?;
    set_mode(&path, 0o600);
    let track = LibraryTrack {
        id: video_id.to_owned(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        duration_seconds,
        size_bytes: payload.len() as u64,
        format: "wav".to_owned(),
        source: YoutubeSourceKind::Youtube,
        playlist_title: playlist_title.map(str::to_owned),
        downloaded_at: DEMO_DOWNLOADED_AT.to_owned(),
        on_watch: false,
        watch_file: None,
    };
    Ok((path, track))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::apple_music::url::parse_apple_music_url;

    #[test]
    fn the_demo_rows_cover_high_low_and_no_match() {
        let result = resolve();
        assert_eq!(result.kind, AppleMusicLinkKind::Playlist);
        assert_eq!(result.title.as_deref(), Some(DEMO_PLAYLIST_TITLE));
        assert_eq!(result.items.len(), 3);
        assert_eq!(result.unmatched_count, 1);
        assert_eq!(
            result.items[0]
                .matched
                .as_ref()
                .map(|matched| matched.confidence),
            Some(AppleMusicConfidence::High)
        );
        assert_eq!(
            result.items[1]
                .matched
                .as_ref()
                .map(|matched| matched.confidence),
            Some(AppleMusicConfidence::Low)
        );
        assert!(result.items[1].duration_mismatch);
        assert!(result.items[2].matched.is_none());
        assert!(tool_status().yt_dlp.found);
    }

    #[test]
    fn the_demo_link_is_a_valid_public_playlist() {
        let reference = parse_apple_music_url(DEMO_PLAYLIST_URL).expect("the demo link");
        assert_eq!(reference.kind, AppleMusicLinkKind::Playlist);
        assert_eq!(reference.id, DEMO_PLAYLIST_ID);
    }

    #[test]
    fn a_demo_download_writes_the_shared_wav_with_apple_metadata() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let cache = root.path().join("apple-music-cache");
        let (file, track) = write_download(
            &cache,
            "demoLive03",
            "Example Session Three",
            DEMO_ARTIST,
            Some(245),
            Some(DEMO_PLAYLIST_TITLE),
        )
        .expect("the demo download");
        assert_eq!(file, cache.join("demoLive03.wav"));
        assert_eq!(track.title, "Example Session Three");
        assert_eq!(track.artist, DEMO_ARTIST);
        assert_eq!(track.format, "wav");
        assert_eq!(track.size_bytes, DEMO_AUDIO_BYTES);
        assert_eq!(
            std::fs::read(&file).expect("audio").len() as u64,
            DEMO_AUDIO_BYTES
        );
    }
}
