//! Synthetic Spotify data for demo mode.
//!
//! Demo mode never starts `spotdl` or `yt-dlp`: the panel gets one obviously fake Spotify list whose
//! rows cover the three states the UI has to show — already on this Mac, a matched YouTube video
//! whose duration differs, and no match at all. A demo download writes the shared one-second
//! silence WAV and installs it through the same `manifest::add_track` as a live download, with the
//! Spotify metadata and `source: "spotify"`.
//!
//! The browser mock mirrors these fixtures (`apps/desktop/ui/src/data/mock.ts`).

use std::path::{Path, PathBuf};

use super::super::youtube::demo as youtube_demo;
use super::super::youtube::types::{LibraryTrack, ToolInfo, YoutubeSourceKind};
use super::SpotifyError;
use super::types::{
    SpotifyLinkKind, SpotifyMatch, SpotifyResolveResult, SpotifyToolStatus, SpotifyTrack,
};

/// The demo Spotify playlist id.
pub const DEMO_PLAYLIST_ID: &str = "demoSpotifyPlaylist001";
/// The demo playlist title.
pub const DEMO_PLAYLIST_TITLE: &str = "Example Spotify Playlist";
/// The demo artist.
pub const DEMO_ARTIST: &str = "Demo Artist";
/// The instant the demo rows were "downloaded".
pub const DEMO_DOWNLOADED_AT: &str = "2026-11-22T16:38:00+01:00";
/// One-second silence WAV size, shared with the YouTube and Pocket Casts demo fixtures.
pub const DEMO_AUDIO_BYTES: u64 = 8_044;

/// The demo Spotify track ids, in playlist order.
pub const DEMO_TRACKS: [&str; 3] = [
    "demoSpotifyTrack000001",
    "demoSpotifyTrack000002",
    "demoSpotifyTrack000003",
];

/// Demo tool status: all three tools "found" with example versions, and the notice accepted.
#[must_use]
pub fn tool_status() -> SpotifyToolStatus {
    let tool = |path: &str, version: &str| ToolInfo {
        found: true,
        path: Some(path.to_owned()),
        version: Some(version.to_owned()),
        problem: None,
    };
    SpotifyToolStatus {
        spotdl: tool("/opt/homebrew/bin/spotdl", "4.2.11"),
        yt_dlp: tool("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
        ffmpeg: tool("/opt/homebrew/bin/ffmpeg", "8.0.1"),
        notice_accepted: true,
    }
}

/// The three-row demo list: one match, one duration mismatch, one without a match.
#[must_use]
pub fn resolve() -> SpotifyResolveResult {
    SpotifyResolveResult {
        kind: SpotifyLinkKind::Playlist,
        spotify_id: DEMO_PLAYLIST_ID.to_owned(),
        title: Some(DEMO_PLAYLIST_TITLE.to_owned()),
        items: vec![
            SpotifyTrack {
                spotify_id: DEMO_TRACKS[0].to_owned(),
                title: "Example Session Three".to_owned(),
                artists: vec![DEMO_ARTIST.to_owned()],
                duration_seconds: Some(245),
                album: Some("Example Album".to_owned()),
                matched: Some(SpotifyMatch {
                    video_id: "demoTrack03".to_owned(),
                    title: Some("Example Session Three".to_owned()),
                    duration_seconds: Some(245),
                }),
                duration_mismatch: false,
                in_library: false,
                image_url: None,
            },
            SpotifyTrack {
                spotify_id: DEMO_TRACKS[1].to_owned(),
                title: "Example Session Three (Live)".to_owned(),
                artists: vec![DEMO_ARTIST.to_owned()],
                duration_seconds: Some(232),
                album: Some("Example Live Album".to_owned()),
                matched: Some(SpotifyMatch {
                    video_id: "demoTrack04".to_owned(),
                    title: Some("Example Session Three (Live)".to_owned()),
                    duration_seconds: Some(245),
                }),
                duration_mismatch: true,
                in_library: false,
                image_url: None,
            },
            SpotifyTrack {
                spotify_id: DEMO_TRACKS[2].to_owned(),
                title: "Example Session Nine".to_owned(),
                artists: vec![DEMO_ARTIST.to_owned()],
                duration_seconds: Some(201),
                album: None,
                matched: None,
                duration_mismatch: false,
                in_library: false,
                image_url: None,
            },
        ],
        unmatched_count: 1,
    }
}

/// Writes the shared one-second silence WAV for one demo row into the Spotify cache.
///
/// The caller installs the returned file through `library::manifest::add_track`; the demo never
/// pretends an MP3 encoder ran, so the row says `wav`.
///
/// # Errors
///
/// [`SpotifyError::Failed`] for an id outside [`DEMO_TRACKS`], or [`SpotifyError::Library`] when the
/// cache directory or the file cannot be written.
pub fn write_download(
    cache_root: &Path,
    video_id: &str,
    title: &str,
    artist: &str,
    duration_seconds: Option<u32>,
    playlist_title: Option<&str>,
) -> Result<(PathBuf, LibraryTrack), SpotifyError> {
    let payload = youtube_demo::audio_payload();
    std::fs::create_dir_all(cache_root).map_err(|_| {
        SpotifyError::Library("The demo download directory could not be created.".to_owned())
    })?;
    set_mode(cache_root, 0o700);
    let path = cache_root.join(format!("{video_id}.wav"));
    std::fs::write(&path, &payload).map_err(|_| {
        SpotifyError::Library("The demo audio file could not be written.".to_owned())
    })?;
    set_mode(&path, 0o600);
    let track = LibraryTrack {
        id: video_id.to_owned(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        duration_seconds,
        size_bytes: payload.len() as u64,
        format: "wav".to_owned(),
        source: YoutubeSourceKind::Spotify,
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

    #[test]
    fn the_demo_rows_cover_match_mismatch_and_no_match() {
        let result = resolve();
        assert_eq!(result.kind, SpotifyLinkKind::Playlist);
        assert_eq!(result.title.as_deref(), Some(DEMO_PLAYLIST_TITLE));
        assert_eq!(result.items.len(), 3);
        assert_eq!(result.unmatched_count, 1);
        assert!(result.items[0].matched.is_some());
        assert!(!result.items[0].duration_mismatch);
        assert!(result.items[1].duration_mismatch);
        assert!(result.items[2].matched.is_none());
        assert!(tool_status().ready());
    }

    #[test]
    fn a_demo_download_writes_the_shared_wav_with_spotify_metadata() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let cache = root.path().join("spotify-cache");
        let (file, track) = write_download(
            &cache,
            "demoTrack03",
            "Example Session Three (Live)",
            DEMO_ARTIST,
            Some(232),
            Some(DEMO_PLAYLIST_TITLE),
        )
        .expect("the demo download");
        assert_eq!(file, cache.join("demoTrack03.wav"));
        assert_eq!(track.title, "Example Session Three (Live)");
        assert_eq!(track.artist, DEMO_ARTIST);
        assert_eq!(track.source, YoutubeSourceKind::Spotify);
        assert_eq!(track.format, "wav");
        assert_eq!(track.size_bytes, DEMO_AUDIO_BYTES);
        assert_eq!(track.duration_seconds, Some(232));
        assert_eq!(
            std::fs::read(&file).expect("audio").len() as u64,
            DEMO_AUDIO_BYTES
        );
    }
}
