//! Synthetic YouTube data for demo mode (lane **Y1**).
//!
//! Demo mode never starts `yt-dlp`: the panel shows one obviously fake playlist and the app keeps
//! two fake library rows. Every id is eleven characters of `demoTrack…` example data, and no title
//! is a real video. A demo download writes the same one-second silence WAV the Pocket Casts demo
//! uses under `<videoId>.wav`, so the simulator receives a real, well-formed file; the rows say
//! `wav` rather than pretending an MP3 encoder ran.
//!
//! The browser mock mirrors these fixtures (`apps/desktop/ui/src/data/mock.ts`).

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
