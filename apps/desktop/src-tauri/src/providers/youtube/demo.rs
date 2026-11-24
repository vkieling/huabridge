//! Synthetic YouTube data for demo mode (lane **Y1**).
//!
//! Demo mode never starts `yt-dlp`: the panel shows one obviously fake playlist and the app keeps
//! two fake library rows. Every id is eleven characters of `demoTrack…` example data, and no title
//! is a real video. A demo download writes the same one-second silence WAV the Pocket Casts demo
//! uses under `<videoId>.wav`, so the simulator receives a real, well-formed file; the rows say
//! `wav` rather than pretending an MP3 encoder ran.
//!
//! The browser mock mirrors these fixtures (`apps/desktop/ui/src/data/mock.ts`).

use super::YoutubeError;
use super::library::LibraryPaths;
use super::types::{
    LibrarySummary, LibraryTrack, ToolInfo, YoutubePlaylist, YoutubePlaylistItem,
    YoutubeSourceKind, YoutubeToolStatus,
};

/// The demo playlist id.
pub const DEMO_PLAYLIST_ID: &str = "PLdemoPlaylist00000000000000000001";
/// The demo playlist title.
pub const DEMO_PLAYLIST_TITLE: &str = "Example Playlist";
/// The demo uploader.
pub const DEMO_UPLOADER: &str = "Demo Channel";
/// The instant the demo rows were "downloaded".
pub const DEMO_DOWNLOADED_AT: &str = "2026-11-22T16:38:00+01:00";
/// One-second silence WAV size, shared with the Pocket Casts demo fixture.
pub const DEMO_AUDIO_BYTES: u64 = 8_044;

/// The demo video ids, in playlist order.
pub const DEMO_VIDEOS: [&str; 3] = ["demoTrack01", "demoTrack02", "demoTrack03"];

fn item(
    video_id: &str,
    title: &str,
    duration_seconds: u32,
    in_library: bool,
) -> YoutubePlaylistItem {
    YoutubePlaylistItem {
        video_id: video_id.to_owned(),
        title: title.to_owned(),
        artist: DEMO_UPLOADER.to_owned(),
        duration_seconds: Some(duration_seconds),
        estimated_bytes: Some(u64::from(duration_seconds) * 16_000),
        in_library,
        available: true,
    }
}

/// The three-item demo playlist.
#[must_use]
pub fn playlist() -> YoutubePlaylist {
    YoutubePlaylist {
        playlist_id: DEMO_PLAYLIST_ID.to_owned(),
        title: DEMO_PLAYLIST_TITLE.to_owned(),
        uploader: Some(DEMO_UPLOADER.to_owned()),
        source: YoutubeSourceKind::Youtube,
        items: vec![
            item(DEMO_VIDEOS[0], "Example Session One", 214, true),
            item(DEMO_VIDEOS[1], "Example Session Two", 187, true),
            item(DEMO_VIDEOS[2], "Example Session Three", 245, false),
        ],
        unavailable_count: 0,
    }
}

fn track(video_id: &str, title: &str, duration_seconds: u32, on_watch: bool) -> LibraryTrack {
    LibraryTrack {
        id: video_id.to_owned(),
        title: title.to_owned(),
        artist: DEMO_UPLOADER.to_owned(),
        duration_seconds: Some(duration_seconds),
        size_bytes: DEMO_AUDIO_BYTES,
        format: "wav".to_owned(),
        source: YoutubeSourceKind::Youtube,
        playlist_title: Some(DEMO_PLAYLIST_TITLE.to_owned()),
        downloaded_at: DEMO_DOWNLOADED_AT.to_owned(),
        on_watch,
        watch_file: on_watch.then(|| "00000000-0000-4000-8000-000000000001.wav".to_owned()),
    }
}

/// The two-track demo library.
#[must_use]
pub fn library() -> LibrarySummary {
    let tracks = vec![
        track(DEMO_VIDEOS[0], "Example Session One", 214, true),
        track(DEMO_VIDEOS[1], "Example Session Two", 187, false),
    ];
    LibrarySummary {
        total_bytes: tracks.iter().map(|track| track.size_bytes).sum(),
        tracks,
    }
}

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

/// The well-formed one-second silence the demo download writes.
#[must_use]
pub fn audio_payload() -> Vec<u8> {
    crate::providers::demo::audio_payload()
}

/// Whether the id belongs to the demo playlist; anything else is refused the way the browser mock
/// refuses it.
#[must_use]
pub fn is_demo_video(video_id: &str) -> bool {
    DEMO_VIDEOS.contains(&video_id)
}

fn demo_entry(video_id: &str) -> Option<(&'static str, u32)> {
    match video_id {
        "demoTrack01" => Some(("Example Session One", 214)),
        "demoTrack02" => Some(("Example Session Two", 187)),
        "demoTrack03" => Some(("Example Session Three", 245)),
        _ => None,
    }
}

/// Writes the shared one-second silence WAV for one demo video and returns its library row.
///
/// This is the only demo download step: no process is started, no MP3 encoder is pretended to have
/// run, and the row says `wav`. The simulator's upload path receives real bytes.
///
/// # Errors
///
/// [`YoutubeError::Failed`] for an id outside [`DEMO_VIDEOS`], or [`YoutubeError::Library`] when
/// the files directory or the file cannot be written.
pub fn write_download(paths: &LibraryPaths, video_id: &str) -> Result<LibraryTrack, YoutubeError> {
    let Some((title, duration_seconds)) = demo_entry(video_id) else {
        return Err(YoutubeError::Failed(
            "That video is not in the demo playlist.".to_owned(),
        ));
    };
    let payload = audio_payload();
    let directory = paths.files();
    std::fs::create_dir_all(&directory).map_err(|_| {
        YoutubeError::Library("The demo library directory could not be created.".to_owned())
    })?;
    set_mode(&directory, 0o700);
    let path = paths.file_for(video_id, "wav");
    std::fs::write(&path, &payload).map_err(|_| {
        YoutubeError::Library("The demo audio file could not be written.".to_owned())
    })?;
    set_mode(&path, 0o600);
    Ok(LibraryTrack {
        id: video_id.to_owned(),
        title: title.to_owned(),
        artist: DEMO_UPLOADER.to_owned(),
        duration_seconds: Some(duration_seconds),
        size_bytes: payload.len() as u64,
        format: "wav".to_owned(),
        source: YoutubeSourceKind::Youtube,
        playlist_title: Some(DEMO_PLAYLIST_TITLE.to_owned()),
        downloaded_at: DEMO_DOWNLOADED_AT.to_owned(),
        on_watch: false,
        watch_file: None,
    })
}

/// Sets POSIX permissions where the platform has them.
#[cfg(unix)]
fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &std::path::Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_demo_download_writes_the_shared_wav_and_stays_offline() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let paths = LibraryPaths::new(root.path().join("music-library"));
        let track = write_download(&paths, DEMO_VIDEOS[2]).expect("the demo download");

        assert_eq!(track.id, "demoTrack03");
        assert_eq!(track.title, "Example Session Three");
        assert_eq!(track.artist, DEMO_UPLOADER);
        assert_eq!(track.format, "wav");
        assert_eq!(track.size_bytes, DEMO_AUDIO_BYTES);
        assert_eq!(track.duration_seconds, Some(245));
        assert_eq!(track.playlist_title.as_deref(), Some(DEMO_PLAYLIST_TITLE));
        assert!(!track.on_watch);

        let file = paths.file_for("demoTrack03", "wav");
        let bytes = std::fs::read(&file).expect("the demo audio");
        assert_eq!(bytes.len() as u64, DEMO_AUDIO_BYTES);
        assert_eq!(bytes, audio_payload());
        assert_eq!(audio_payload(), crate::providers::demo::audio_payload());
    }

    #[test]
    fn an_unknown_demo_id_is_refused_without_writing() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let paths = LibraryPaths::new(root.path().join("music-library"));
        let error = write_download(&paths, "demoUnknown1").expect_err("not a demo video");
        assert!(error.to_string().contains("not in the demo playlist"));
        assert!(!paths.files().exists());
        assert!(is_demo_video("demoTrack01"));
        assert!(!is_demo_video("demoUnknown1"));
    }
}
