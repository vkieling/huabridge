//! The generated bindings must carry the whole YouTube contract.
//!
//! The UI is written against `apps/desktop/ui/src/bindings.ts`, which is regenerated from the
//! command registry by `cargo run -p huabridge-desktop --example export-bindings`. This test fails if a
//! command, event or DTO is dropped from the registry without a deliberate bindings refresh.

/// The committed, generated bindings.
const BINDINGS: &str = include_str!("../../ui/src/bindings.ts");

#[test]
fn every_youtube_command_is_exported() {
    for command in [
        "youtube_tool_status",
        "youtube_accept_notice",
        "youtube_resolve_playlist",
        "youtube_download",
        "youtube_cancel_download",
        "library_tracks",
        "library_delete",
        "upload_library_track",
    ] {
        assert!(
            BINDINGS.contains(command),
            "the bindings do not export the command `{command}`"
        );
    }
}

#[test]
fn the_youtube_calls_and_event_are_exported_with_their_types() {
    for call in [
        "youtubeToolStatus",
        "youtubeAcceptNotice",
        "youtubeResolvePlaylist",
        "youtubeDownload",
        "youtubeCancelDownload",
        "libraryTracks",
        "libraryDelete",
        "uploadLibraryTrack",
    ] {
        assert!(
            BINDINGS.contains(call),
            "the bindings do not export the call `{call}`"
        );
    }
    assert!(
        BINDINGS.contains("youtube-download-progress"),
        "the download progress event is missing"
    );
    for name in [
        "YoutubeToolStatus",
        "YoutubePlaylist",
        "LibrarySummary",
        "LibraryTrack",
        "YoutubeDownloadProgress",
        "YoutubeDownloadRequest",
        "YoutubeDownloadResult",
    ] {
        assert!(
            BINDINGS.contains(&format!("export type {name}")),
            "the bindings do not export the type `{name}`"
        );
    }
}
