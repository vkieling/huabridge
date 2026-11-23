//! Music area (`25/04`, `25/05`, `25/06`): stored tracks and playlists.
//!
//! Port of `HuaweiMusicReader.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
//! `devices/huawei/packets/MusicControl.java` and `docs/data/other.md`.
//!
//! This is the music stored on the watch, not phone playback. The page cap follows the Swift
//! expression `min(frameCount, expandedCapability122 ? 250 : frameCount, 2000)` (shared with the
//! codec as [`music::page_limit`], which also reports when the announcement exceeds the cap), and
//! the paging reuses the second item's index as the next `endIndex`.

use huawei_proto::codec::music::{self, MusicRead};

use super::{AreaError, exchange};
use crate::connect::AuthenticatedSession;

/// Initial `endIndex` of the first `25/05` request, from `HuaweiMusicReader.read`.
const INITIAL_END_INDEX: u16 = 65_535;

/// Reads capabilities, every announced track page and the playlist list.
///
/// Port of `HuaweiMusicReader.read(using:capabilities:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when neither `0x25` nor `0x10` is advertised, a channel failure, or a
/// rejection of the capabilities, a track page or the playlist list.
pub async fn read(session: &mut AuthenticatedSession) -> Result<MusicRead, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    if !(capabilities.supports_service(0x25) || capabilities.supports_service(0x10)) {
        return Err(AreaError::Unsupported("service 0x25/0x10".to_owned()));
    }
    let more_music = capabilities.has_bit(music::EXPANDED_MORE_MUSIC);

    let request = music::info_request();
    let payload = exchange(session, request.service, request.command, &request.payload).await?;
    let (frame_count, capabilities) = music::parse_info(&payload)?;

    let (limit, pages_truncated) = music::page_limit(frame_count, more_music);

    let mut tracks = Vec::new();
    let mut frame = 0_u64;
    let mut end_index = INITIAL_END_INDEX;
    while frame < limit {
        let start_frame = u16::try_from(frame).unwrap_or(u16::MAX);
        let request = music::track_page_request(start_frame, end_index);
        let payload = exchange(session, request.service, request.command, &request.payload).await?;
        let page = music::parse_track_page(&payload, end_index)?;
        if page.items.len() == 2
            && let Some(index) = page.items[1].index
        {
            end_index = u16::try_from(index).unwrap_or(u16::MAX);
        }
        tracks.extend(page.items);
        frame += 1;
    }

    let request = music::playlists_request();
    let payload = exchange(session, request.service, request.command, &request.payload).await?;
    let playlists = music::parse_playlists(&payload)?
        .into_iter()
        .take(music::MAX_PLAYLISTS)
        .collect();

    Ok(MusicRead {
        capabilities,
        frame_count,
        tracks,
        playlists,
        pages_truncated,
    })
}
