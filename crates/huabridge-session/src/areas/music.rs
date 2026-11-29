//! Music area (`25/04`, `25/05`, `25/06`): stored tracks and playlists.
//!
//! This is the music stored on the watch, not phone playback. The page cap follows the Swift
//! expression `min(frameCount, expandedCapability122 ? 250 : frameCount, 2000)` (shared with the
//! codec as [`music::page_limit`], which also reports when the announcement exceeds the cap), and
//! the paging reuses the second item's index as the next `endIndex`.

use huabridge_proto::codec::music::{self, MusicRead};
use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;

use super::{AreaError, exchange};
use crate::channel::{ChannelError, DecryptedResponseMatcher, EncryptedRequest};
use crate::connect::AuthenticatedSession;

/// Initial `endIndex` of the first `25/05` request, from `HuaweiMusicReader.read`.
const INITIAL_END_INDEX: u16 = 65_535;

/// Correlates one `25/05` reply with the page request it answers.
///
/// The watch echoes the request's `startFrame` in the reply's top-level tag `01`
/// (`MusicControl.MusicList.Response.parseTlv` reads it as `startFrame`). That field is distinct
/// from the top-level `04` end index and from the nested per-item `04` track index, so neither is
/// used as the discriminator. The first page of a command also accepts a reply without tag `01`
/// because no earlier `25/05` request exists on the connection to confuse it with. A later page
/// accepts only an exact ordinal match, including a non-success `0x7f`; an ordinal-free error is
/// not attributable to the later request and is skipped rather than misreported.
struct TrackPageMatcher {
    ordinal: u16,
    first_page: bool,
}

impl DecryptedResponseMatcher for TrackPageMatcher {
    fn matches(&self, message: &Message) -> Result<bool, ChannelError> {
        match page_reply_matches(&message.payload, self.ordinal, self.first_page) {
            Ok(matches) => Ok(matches),
            Err(reason) => {
                // Values are never logged: only the shape that made this candidate unusable.
                tracing::debug!(reason, "ignored an uncorrelatable 25/05 page reply");
                Ok(false)
            }
        }
    }
}

/// Decides whether a decrypted `25/05` payload answers the page request with `ordinal`.
///
/// A reply with the matching ordinal is accepted whether it carries data or a `0x7f` rejection;
/// the existing parser classifies the rejection. An ordinal-free reply is accepted only for page
/// zero, where it is unambiguous; after that it is an uncorrelatable stale candidate.
fn page_reply_matches(
    payload: &[u8],
    ordinal: u16,
    first_page: bool,
) -> Result<bool, &'static str> {
    let tlv = Tlv::parse(payload).map_err(|_| "the reply is not TLV")?;

    let mut echoes = tlv.all(0x01);
    let echo = echoes.next();
    if echoes.next().is_some() {
        return Err("the reply carries more than one page ordinal");
    }

    match echo {
        Some(value) => {
            let bytes: [u8; 2] = value
                .try_into()
                .map_err(|_| "the page ordinal is not a big-endian u16")?;
            Ok(u16::from_be_bytes(bytes) == ordinal)
        }
        None if first_page => Ok(true),
        None => Ok(false),
    }
}

/// Reads capabilities, every announced track page and the playlist list.
///
/// Each `25/05` request is keyed by its page ordinal and its reply is matched by the ordinal the
/// watch echoes in top-level tag `01`; see [`TrackPageMatcher`] and `docs/data/other.md`,
/// "Page correlation".
///
/// # Errors
///
/// [`AreaError::Unsupported`] when neither `0x25` nor `0x10` is advertised, a channel failure, or a
/// rejection of the capabilities, a track page or the playlist list.
pub async fn read(session: &mut AuthenticatedSession) -> Result<MusicRead, AreaError> {
    let mut read = read_upload_view(session).await?;
    let request = music::playlists_request();
    let payload = exchange(session, request.service, request.command, &request.payload).await?;
    read.playlists = music::parse_playlists(&payload)?
        .into_iter()
        .take(music::MAX_PLAYLISTS)
        .collect();
    Ok(read)
}

/// Reads only what a pre-upload check needs: the `25/04` capabilities and the `25/05` track list.
///
/// The playlist list (`25/06`) is not part of an upload, so a caller that runs this on the upload
/// connection never sends it. The result's `playlists` is empty and every other field is the same
/// as [`read`] produces for the same watch.
///
/// # Errors
///
/// [`AreaError::Unsupported`] when neither `0x25` nor `0x10` is advertised, a channel failure, or a
/// rejection of the capabilities or a track page.
pub async fn read_upload_view(session: &mut AuthenticatedSession) -> Result<MusicRead, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    if !(capabilities.supports_service(0x25) || capabilities.supports_service(0x10)) {
        return Err(AreaError::Unsupported("service 0x25/0x10".to_owned()));
    }
    let more_music = capabilities.has_bit(music::EXPANDED_MORE_MUSIC);

    let request = music::info_request();
    // The Fit 4 pushes unrelated messages (`34/01`, DataSync events) around these reads; a read
    // skips them instead of ending the connection the upload is about to use.
    let payload = session
        .request(
            EncryptedRequest::new(request.service, request.command, &request.payload)
                .ignore_unsolicited(),
        )
        .await?
        .payload;
    let (frame_count, capabilities) = music::parse_info(&payload)?;

    let (limit, pages_truncated) = music::page_limit(frame_count, more_music);

    let mut tracks = Vec::new();
    let mut frame = 0_u64;
    let mut end_index = INITIAL_END_INDEX;
    let mut first_page = true;
    while frame < limit {
        let start_frame = u16::try_from(frame).unwrap_or(u16::MAX);
        let request = music::track_page_request(start_frame, end_index);
        // The request key carries the actual page ordinal, so the next page is not mistaken for a
        // repeated request. The matcher compares the echoed ordinal, not the key alone.
        let ordinal = start_frame.to_be_bytes();
        let matcher = TrackPageMatcher {
            ordinal: start_frame,
            first_page,
        };
        let reply = session
            .request(
                EncryptedRequest::new(request.service, request.command, &request.payload)
                    .with_correlation(&ordinal)
                    .with_decrypted_matcher(&matcher)
                    .ignore_unsolicited(),
            )
            .await?;
        let page = music::parse_track_page(&reply.payload, end_index)?;
        if page.items.len() == 2
            && let Some(index) = page.items[1].index
        {
            end_index = u16::try_from(index).unwrap_or(u16::MAX);
        }
        tracks.extend(page.items);
        first_page = false;
        frame += 1;
    }

    Ok(MusicRead {
        capabilities,
        frame_count,
        tracks,
        playlists: Vec::new(),
        pages_truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(echo: Option<&[u8]>, end_index: u16) -> Vec<u8> {
        let mut fields = Vec::new();
        if let Some(echo) = echo {
            fields.push(huabridge_proto::tlv::TlvField::new(0x01, echo.to_vec()));
        }
        fields.push(huabridge_proto::tlv::TlvField::new(
            0x04,
            end_index.to_be_bytes().to_vec(),
        ));
        fields.push(huabridge_proto::tlv::TlvField::new(0x82, vec![0x00]));
        Tlv::encode(&fields)
    }

    #[test]
    fn a_page_matches_only_its_own_echoed_ordinal() {
        assert_eq!(
            page_reply_matches(&page(Some(&[0, 1]), 5), 1, false),
            Ok(true)
        );
        assert_eq!(
            page_reply_matches(&page(Some(&[0, 0]), 5), 1, false),
            Ok(false)
        );
        // Top-level 04 is the end index, never the discriminator: an ordinal-free reply that only
        // has a matching 04 must not pass a later page.
        assert_eq!(page_reply_matches(&page(None, 1), 1, false), Ok(false));
    }

    #[test]
    fn only_the_first_page_accepts_a_missing_ordinal() {
        assert_eq!(page_reply_matches(&page(None, 5), 0, true), Ok(true));
        assert_eq!(page_reply_matches(&page(None, 5), 1, false), Ok(false));
    }

    #[test]
    fn a_malformed_or_duplicate_ordinal_is_never_coerced() {
        assert_eq!(
            page_reply_matches(&page(Some(&[0, 1, 0]), 1), 1, false),
            Err("the page ordinal is not a big-endian u16")
        );
        assert_eq!(
            page_reply_matches(&page(Some(&[0, 1, 0]), 1), 0, true),
            Err("the page ordinal is not a big-endian u16")
        );

        let duplicate = Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, vec![0, 1]),
            huabridge_proto::tlv::TlvField::new(0x01, vec![0, 1]),
        ]);
        assert_eq!(
            page_reply_matches(&duplicate, 1, false),
            Err("the reply carries more than one page ordinal")
        );
    }

    #[test]
    fn an_ordinal_free_rejection_is_only_a_page_zero_legacy_reply() {
        let rejection = Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
            0x7f,
            0x0001_86A4_u32.to_be_bytes().to_vec(),
        )]);
        assert_eq!(page_reply_matches(&rejection, 0, true), Ok(true));
        assert_eq!(page_reply_matches(&rejection, 7, false), Ok(false));

        let matching_rejection = Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, 7_u16.to_be_bytes().to_vec()),
            huabridge_proto::tlv::TlvField::new(0x7f, 0x0001_86A4_u32.to_be_bytes().to_vec()),
        ]);
        assert_eq!(page_reply_matches(&matching_rejection, 7, false), Ok(true));
    }
}
