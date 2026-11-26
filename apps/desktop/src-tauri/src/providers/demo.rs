//! Synthetic Pocket Casts data for demo mode.
//!
//! The demo never contacts Pocket Casts or a publisher. The lists below are obviously fake
//! (example show names, `1111…` ids), and a demo upload sends a generated one-second silence WAV
//! to the in-process simulator. The bytes are a real RIFF/WAVE file so the simulator stores
//! something well-formed; they are not a copy of any podcast.

use super::{POCKET_CASTS_ID, ProviderItem, ProviderPlaylist, ProviderStatus};

/// Show one's id and title.
pub const SHOW_ONE: &str = "11111111-1111-4111-8111-111111111111";
/// Show two's id and title.
pub const SHOW_TWO: &str = "22222222-2222-4222-8222-222222222222";
/// The demo manual playlist's id.
pub const PLAYLIST_MANUAL: &str = "cccccccc-cccc-4ccc-8ccc-ccccccccccc1";
/// The demo smart playlist's id.
pub const PLAYLIST_SMART: &str = "cccccccc-cccc-4ccc-8ccc-ccccccccccc2";
/// The one-second silence's byte count: a 44-byte WAV header and 8,000 samples at 8 kHz.
pub const DEMO_AUDIO_BYTES: u64 = 8_044;

/// The demo account's status. Signed in and consented, because neither a request nor a file is
/// involved; the note says so in the panel.
#[must_use]
pub fn status() -> ProviderStatus {
    ProviderStatus {
        provider: POCKET_CASTS_ID.to_owned(),
        label: "Pocket Casts".to_owned(),
        available: true,
        demo: true,
        consent_accepted: true,
        signed_in: true,
        display_name: None,
        note: Some(
            "Demo mode: synthetic episodes. Nothing is sent to Pocket Casts or a publisher."
                .to_owned(),
        ),
    }
}

fn podcast(id: &str, title: &str, author: &str) -> ProviderItem {
    ProviderItem {
        id: id.to_owned(),
        title: title.to_owned(),
        artist: author.to_owned(),
        url: String::new(),
        duration_seconds: None,
        size_bytes: None,
        format: None,
        published_at: None,
        // Demo mode never fetches a cover: the panel keeps the Pocket Casts tab icon.
        image_url: None,
        podcast_id: None,
    }
}

fn episode(
    id: &str,
    title: &str,
    show_id: &str,
    show: &str,
    duration: u64,
    published: &str,
) -> ProviderItem {
    ProviderItem {
        id: id.to_owned(),
        title: title.to_owned(),
        artist: show.to_owned(),
        url: format!("https://publisher.example/demo/{id}.wav"),
        duration_seconds: Some(duration),
        size_bytes: Some(DEMO_AUDIO_BYTES),
        format: Some("wav".to_owned()),
        published_at: Some(published.to_owned()),
        // Synthetic rows and no network: the cover falls back to the tab icon.
        image_url: None,
        podcast_id: Some(show_id.to_owned()),
    }
}

/// The demo subscriptions.
#[must_use]
pub fn subscriptions() -> Vec<ProviderItem> {
    vec![
        podcast(SHOW_ONE, "The Synthetic Signal", "Example Studio"),
        podcast(SHOW_TWO, "Demo Harbour", "Sample Audio Co."),
    ]
}

/// The demo Up Next queue.
#[must_use]
pub fn up_next() -> Vec<ProviderItem> {
    vec![
        episode(
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1",
            "A one-second silence",
            SHOW_ONE,
            "The Synthetic Signal",
            1,
            "2026-11-21T09:00:00Z",
        ),
        episode(
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2",
            "Two minutes about demo data",
            SHOW_ONE,
            "The Synthetic Signal",
            120,
            "2026-11-20T09:00:00Z",
        ),
        episode(
            "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb1",
            "Harbour lights",
            SHOW_TWO,
            "Demo Harbour",
            95,
            "2026-11-19T09:00:00Z",
        ),
    ]
}

/// The demo new releases.
#[must_use]
pub fn new_releases() -> Vec<ProviderItem> {
    vec![
        episode(
            "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa3",
            "Why fixtures beat live calls",
            SHOW_ONE,
            "The Synthetic Signal",
            180,
            "2026-11-22T09:00:00Z",
        ),
        episode(
            "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb2",
            "The quiet pier",
            SHOW_TWO,
            "Demo Harbour",
            150,
            "2026-11-22T08:00:00Z",
        ),
    ]
}

/// One demo show's episodes.
#[must_use]
pub fn podcast_episodes(podcast_id: &str) -> Vec<ProviderItem> {
    match podcast_id {
        SHOW_ONE => vec![
            episode(
                "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1",
                "A one-second silence",
                SHOW_ONE,
                "The Synthetic Signal",
                1,
                "2026-11-21T09:00:00Z",
            ),
            episode(
                "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2",
                "Two minutes about demo data",
                SHOW_ONE,
                "The Synthetic Signal",
                120,
                "2026-11-20T09:00:00Z",
            ),
            episode(
                "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa3",
                "Why fixtures beat live calls",
                SHOW_ONE,
                "The Synthetic Signal",
                180,
                "2026-11-22T09:00:00Z",
            ),
        ],
        SHOW_TWO => vec![
            episode(
                "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb1",
                "Harbour lights",
                SHOW_TWO,
                "Demo Harbour",
                95,
                "2026-11-19T09:00:00Z",
            ),
            episode(
                "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb2",
                "The quiet pier",
                SHOW_TWO,
                "Demo Harbour",
                150,
                "2026-11-22T08:00:00Z",
            ),
        ],
        _ => Vec::new(),
    }
}

/// The demo account's playlists: one manual and one smart.
#[must_use]
pub fn playlists() -> Vec<ProviderPlaylist> {
    vec![
        ProviderPlaylist {
            id: PLAYLIST_MANUAL.to_owned(),
            title: "Demo commute".to_owned(),
            kind: "manual".to_owned(),
            episode_count: Some(2),
            ignored_rules: false,
        },
        ProviderPlaylist {
            id: PLAYLIST_SMART.to_owned(),
            title: "Short unplayed episodes".to_owned(),
            kind: "smart".to_owned(),
            episode_count: None,
            ignored_rules: true,
        },
    ]
}

/// One demo playlist's episodes.
#[must_use]
pub fn playlist_episodes(playlist_id: &str) -> Vec<ProviderItem> {
    match playlist_id {
        PLAYLIST_MANUAL => vec![
            episode(
                "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2",
                "Two minutes about demo data",
                SHOW_ONE,
                "The Synthetic Signal",
                120,
                "2026-11-20T09:00:00Z",
            ),
            episode(
                "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb1",
                "Harbour lights",
                SHOW_TWO,
                "Demo Harbour",
                95,
                "2026-11-19T09:00:00Z",
            ),
        ],
        PLAYLIST_SMART => vec![
            episode(
                "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1",
                "A one-second silence",
                SHOW_ONE,
                "The Synthetic Signal",
                1,
                "2026-11-21T09:00:00Z",
            ),
            episode(
                "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb2",
                "The quiet pier",
                SHOW_TWO,
                "Demo Harbour",
                150,
                "2026-11-22T08:00:00Z",
            ),
        ],
        _ => Vec::new(),
    }
}

/// Finds one demo episode by id across the three lists.
#[must_use]
pub fn find_episode(id: &str) -> Option<ProviderItem> {
    up_next()
        .into_iter()
        .chain(new_releases())
        .chain(podcast_episodes(SHOW_ONE))
        .chain(podcast_episodes(SHOW_TWO))
        .find(|episode| episode.id == id)
}

/// A generated one-second silence WAV at 8 kHz, 8-bit mono.
///
/// This is real RIFF/WAVE data, not a copy of an episode: the demo upload needs a well-formed tiny
/// file and must never touch the network.
#[must_use]
pub fn audio_payload() -> Vec<u8> {
    const SAMPLE_RATE: u32 = 8_000;
    const SAMPLES: u32 = SAMPLE_RATE;
    let data_len = SAMPLES;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1_u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes()); // byte rate
    bytes.extend_from_slice(&1_u16.to_le_bytes()); // block align
    bytes.extend_from_slice(&8_u16.to_le_bytes()); // bits per sample
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.resize(44 + data_len as usize, 128); // 8-bit PCM silence
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_lists_are_synthetic_and_non_empty() {
        assert_eq!(subscriptions().len(), 2);
        assert!(!up_next().is_empty());
        assert!(!new_releases().is_empty());
        for item in up_next().into_iter().chain(new_releases()) {
            assert!(item.id.starts_with("aaaa") || item.id.starts_with("bbbb"));
            assert_eq!(item.format.as_deref(), Some("wav"));
        }
    }

    #[test]
    fn the_demo_payload_is_a_one_second_wav() {
        let bytes = audio_payload();
        assert_eq!(bytes.len() as u64, DEMO_AUDIO_BYTES);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[36..40], b"data");
    }

    #[test]
    fn every_demo_episode_can_be_found() {
        for item in up_next().into_iter().chain(new_releases()) {
            assert_eq!(find_episode(&item.id).as_ref(), Some(&item));
        }
    }
}
