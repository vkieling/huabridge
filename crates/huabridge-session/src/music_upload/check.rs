//! The local pre-upload check: accepted formats, free space and the track limit.

use huabridge_proto::codec::music::MusicRead;

use crate::connect::AuthenticatedSession;

use super::MusicUploadMetadata;
use super::outcome::MusicUploadError;

/// Checks the metadata an install requires before it starts.
pub(super) fn validate_metadata(metadata: &MusicUploadMetadata) -> Result<(), MusicUploadError> {
    if metadata.file_name.is_empty() {
        return Err(MusicUploadError::InvalidMetadata(
            "the file name is empty".to_owned(),
        ));
    }
    if metadata.title.is_empty() || metadata.artist.is_empty() {
        return Err(MusicUploadError::InvalidMetadata(
            "an install needs a non-empty title and artist".to_owned(),
        ));
    }
    Ok(())
}

/* ------------------------------------------------------- pre-upload check */

/// Message when the music area has never been read, so the local check has no capabilities.
pub const MUSIC_NOT_READ: &str =
    "Sync the watch's music before uploading so its formats and free space are known.";

/// The `25/04` values and stored-track count the pre-upload check needs.
///
/// The desktop fills this from its cached music library and the CLI from a live music read; both
/// then call [`upload_problem`], so the two front ends refuse the same files with the same text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UploadCapabilities {
    /// Whether the music area has been read. False means "not synced", not "empty".
    pub synced: bool,
    /// Audio formats the watch accepts, from the `25/04` format bitmap.
    pub formats: Vec<String>,
    /// Free space in megabytes (`25/04` tag `02` is MB, not bytes).
    pub available_space_mb: Option<u64>,
    /// Maximum number of tracks the watch stores (`25/04` tag `04`).
    pub max_tracks: Option<u64>,
    /// Tracks already stored on the watch.
    pub track_count: u64,
}

impl UploadCapabilities {
    /// From one music area read (`25/04`–`25/06`).
    #[must_use]
    pub fn from_read(read: &MusicRead) -> Self {
        Self {
            synced: true,
            formats: read.capabilities.formats.clone().unwrap_or_default(),
            available_space_mb: read.capabilities.available_space,
            max_tracks: read.capabilities.max_music_count,
            track_count: u64::try_from(read.tracks.len()).unwrap_or(u64::MAX),
        }
    }
}

/// Reads the music capabilities and stored tracks the pre-upload check needs.
///
/// Only `25/04` and `25/05` are sent: the playlist list (`25/06`) is not part of an upload. The
/// CLI runs this on the **upload connection** itself, before `28/02`, so one connection replaces
/// the separate capability read; `Intent::UploadMusic` therefore allows these two reads and
/// nothing else new (`docs/data/music-upload.md`, "One connection for the check and the upload").
///
/// The availability gate is the reference client's `HuaweiState.supportsMusicUploading()`, which
/// asks for `0x25/04`. There is no file-upload service entry to consult: `0x28` is not one of the
/// 43 ids `01/02` asks about, and `HuaweiSupportProvider.onInstallApp` sends `28/02` for a music
/// file without a `0x28` capability check. A watch that advertises `0x25/04` — the Honor
/// MagicWatch 2 does — therefore takes the ordinary upload path instead of being refused
/// (`docs/desktop-music.md`, "Which watches can upload").
///
/// # Errors
///
/// [`MusicUploadError::Area`] when the watch does not advertise the music service, a channel
/// failure, or a reply the music reader cannot parse.
pub async fn read_upload_capabilities(
    session: &mut AuthenticatedSession,
) -> Result<UploadCapabilities, MusicUploadError> {
    let read = crate::areas::music::read_upload_view(session).await?;
    Ok(UploadCapabilities::from_read(&read))
}

/// The local pre-upload check performed before a transfer opens.
///
/// The free-space check is this
/// port's own addition: `25/04` tag `02` is megabytes (`music_huawei_device_info`,
/// "Watch storage: %2$d MB"), so the comparison scales it to bytes.
///
/// Returns the text to refuse the upload with, or `None` when the file passes. The desktop command,
/// its screen and the CLI all show this text unchanged.
#[must_use]
pub fn upload_problem(
    file_name: &str,
    file_size: u64,
    capabilities: &UploadCapabilities,
) -> Option<String> {
    if !capabilities.synced {
        return Some(MUSIC_NOT_READ.to_owned());
    }
    let supported = capabilities.formats.join(", ");
    let Some(extension) = file_extension(file_name) else {
        return Some(format!(
            "This watch does not accept files without an extension (supported: {supported})"
        ));
    };
    if !capabilities
        .formats
        .iter()
        .any(|format| format.eq_ignore_ascii_case(&extension))
    {
        return Some(format!(
            "This watch does not accept {extension} files (supported: {supported})"
        ));
    }
    if let Some(free_mb) = capabilities.available_space_mb
        && file_size > free_mb.saturating_mul(1024).saturating_mul(1024)
    {
        let file_kb = file_size.saturating_add(1023) / 1024;
        return Some(format!(
            "This file is {file_kb} KB, larger than the watch's {free_mb} MB of free space."
        ));
    }
    if let Some(max_tracks) = capabilities.max_tracks
        && capabilities.track_count >= max_tracks
    {
        return Some(format!(
            "This watch already stores its maximum of {max_tracks} tracks."
        ));
    }
    None
}

/// Lower-case file extension, or `None` when the name has no usable one.
fn file_extension(name: &str) -> Option<String> {
    let (_, extension) = name.rsplit_once('.')?;
    if extension.is_empty() || extension.contains('/') || extension.contains('\\') {
        return None;
    }
    Some(extension.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_length_metadata_name_is_rejected_before_any_byte_is_sent() {
        let metadata = MusicUploadMetadata {
            file_name: String::new(),
            title: "Title".to_owned(),
            artist: "Artist".to_owned(),
        };
        // The validation returns before touching the session; a stub is enough here.
        assert!(matches!(
            validate_metadata(&metadata),
            Err(MusicUploadError::InvalidMetadata(_))
        ));
    }

    fn capabilities() -> UploadCapabilities {
        UploadCapabilities {
            synced: true,
            formats: vec!["mp3".to_owned(), "wav".to_owned(), "aac".to_owned()],
            available_space_mb: Some(4_096),
            max_tracks: Some(100),
            track_count: 0,
        }
    }

    #[test]
    fn a_full_song_is_not_refused_by_size_alone() {
        // The 880,266-byte live file uploaded completely in one 48.2 s connection once every
        // connection submitted the account (`docs/data/fit4-observed.md` quirk 8).
        assert_eq!(
            upload_problem("track.mp3", 880_266, &capabilities()),
            None,
            "there is no single-connection size limit"
        );
        assert_eq!(
            upload_problem("track.mp3", 3 * 1024 * 1024, &capabilities()),
            None,
            "a 3 MB file only has to fit the watch's free space"
        );
    }

    #[test]
    fn the_shared_check_refuses_the_same_files_as_the_music_screen() {
        assert_eq!(upload_problem("track.mp3", 1_000, &capabilities()), None);
        assert_eq!(
            upload_problem("track.MP3", 1_000, &capabilities()).as_deref(),
            None,
            "the extension check is case-insensitive"
        );
        assert_eq!(
            upload_problem("track.ogg", 1_000, &capabilities()).as_deref(),
            Some("This watch does not accept ogg files (supported: mp3, wav, aac)")
        );
        assert_eq!(
            upload_problem("track", 1_000, &capabilities()).as_deref(),
            Some(
                "This watch does not accept files without an extension (supported: mp3, wav, aac)"
            )
        );
    }

    #[test]
    fn a_file_larger_than_the_reported_megabytes_is_refused() {
        let mut capabilities = capabilities();
        capabilities.available_space_mb = Some(1);
        assert_eq!(upload_problem("track.mp3", 1_025, &capabilities), None);
        assert_eq!(
            upload_problem("track.mp3", 1024 * 1024 + 1, &capabilities).as_deref(),
            Some("This file is 1025 KB, larger than the watch's 1 MB of free space.")
        );
        capabilities.available_space_mb = Some(0);
        assert_eq!(
            upload_problem("track.mp3", 1, &capabilities).as_deref(),
            Some("This file is 1 KB, larger than the watch's 0 MB of free space.")
        );
    }

    #[test]
    fn a_full_track_list_and_an_unread_area_are_refused() {
        let mut capabilities = capabilities();
        capabilities.max_tracks = Some(1);
        capabilities.track_count = 1;
        assert_eq!(
            upload_problem("track.mp3", 1_000, &capabilities).as_deref(),
            Some("This watch already stores its maximum of 1 tracks.")
        );
        capabilities.synced = false;
        assert_eq!(
            upload_problem("track.mp3", 1_000, &capabilities).as_deref(),
            Some(MUSIC_NOT_READ)
        );
    }
}
