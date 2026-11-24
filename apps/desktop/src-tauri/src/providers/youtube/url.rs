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
//!   `LL`/`LM` (Liked) ids are refused as not public, cookie-free playlists; the source is
//!   [`YoutubeSourceKind::YoutubeMusic`] when the host is `music.youtube.com` and
//!   [`YoutubeSourceKind::Youtube`] otherwise;
//! - a video id is a single `[A-Za-z0-9_-]{1,64}` token, validated again before it becomes a file
//!   name or an argument.
//!
//! No cookies, no sign-in and no private/Liked playlist support: those are out of scope.
//!
//! The pasted string is never handed to a process. [`playlist_url`] and [`video_url`] build the only
//! URLs `yt-dlp` sees, from the validated id.

use super::YoutubeError;
use super::types::YoutubeSourceKind;

/// Hosts the source accepts, lower-case and without a trailing dot.
const ALLOWED_HOSTS: [&str; 5] = [
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "music.youtube.com",
    "youtu.be",
];

/// Playlist ids YouTube generates per account or session. They need cookies, which this build
/// never reads.
const PRIVATE_GENERATED_MESSAGE: &str = "Private or generated playlists are not supported yet.";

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
/// Leading and trailing whitespace is ignored so a copied line works; any whitespace inside the
/// link, a control character, user information, a port or a scheme other than `https` is refused.
/// Extra query parameters (`t`, `si`, `index`, a `v` that names the current video) are allowed and
/// dropped: only `list` survives.
///
/// # Errors
///
/// [`YoutubeError::InvalidUrl`] for a non-https link, a host outside the allow-list, a missing or
/// malformed `list=` id, or a link that only names a video.
/// [`YoutubeError::Failed`] for a Mix/radio, Watch Later or Liked playlist, with a sentence that
/// says why those are refused (the contract's `YoutubeInvalidUrl` message is the generic one).
pub fn parse_playlist_url(input: &str) -> Result<PlaylistRef, YoutubeError> {
    let trimmed = input.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_control)
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(YoutubeError::InvalidUrl);
    }

    let (scheme, rest) = trimmed.split_once("://").ok_or(YoutubeError::InvalidUrl)?;
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(YoutubeError::InvalidUrl);
    }
    let rest = rest.split('#').next().unwrap_or_default();

    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains(':')
        || authority.contains('\\')
    {
        return Err(YoutubeError::InvalidUrl);
    }
    let host = authority.to_ascii_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) {
        return Err(YoutubeError::InvalidUrl);
    }

    let query = tail.split_once('?').map_or("", |(_, query)| query);
    let mut list: Option<&str> = None;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key != "list" {
            continue;
        }
        match list {
            Some(existing) if existing != value => return Err(YoutubeError::InvalidUrl),
            Some(_) => {}
            None => list = Some(value),
        }
    }
    let list = list.ok_or(YoutubeError::InvalidUrl)?;

    if is_private_or_generated(list) {
        return Err(YoutubeError::Failed(PRIVATE_GENERATED_MESSAGE.to_owned()));
    }
    validate_playlist_id(list)?;

    let source = if host == "music.youtube.com" {
        YoutubeSourceKind::YoutubeMusic
    } else {
        YoutubeSourceKind::Youtube
    };
    Ok(PlaylistRef {
        playlist_id: list.to_owned(),
        source,
    })
}

/// Watch Later (`WL`), Liked videos/music (`LL`, `LM`) and Mix/radio (`RD…`) ids.
///
/// They are checked before the length rule so the panel can explain them instead of showing the
/// generic "paste a public playlist link" sentence.
#[must_use]
pub fn is_private_or_generated(playlist_id: &str) -> bool {
    matches!(playlist_id, "WL" | "LL" | "LM") || playlist_id.starts_with("RD")
}

/// The canonical playlist URL. It is always `www.youtube.com`, whatever host the user pasted.
#[must_use]
pub fn playlist_url(reference: &PlaylistRef) -> String {
    format!(
        "https://www.youtube.com/playlist?list={}",
        reference.playlist_id
    )
}

/// The canonical watch URL for one validated video id.
///
/// # Errors
///
/// [`YoutubeError::InvalidUrl`] when [`validate_video_id`] refuses the id.
pub fn video_url(video_id: &str) -> Result<String, YoutubeError> {
    let video_id = validate_video_id(video_id)?;
    Ok(format!("https://www.youtube.com/watch?v={video_id}"))
}

/// `[A-Za-z0-9_-]{10,64}`; a playlist id never percent-decodes or contains a separator.
fn validate_playlist_id(playlist_id: &str) -> Result<(), YoutubeError> {
    let acceptable = (10..=64).contains(&playlist_id.len())
        && playlist_id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'));
    if acceptable {
        Ok(())
    } else {
        Err(YoutubeError::InvalidUrl)
    }
}

/// Validates one video id before it becomes a file name and an argument.
///
/// The id must be a single path-free token of `[A-Za-z0-9_-]` with at most 64 characters, so it can
/// never escape `<app data>/music-library/files/` or be read as a `yt-dlp` option.
///
/// # Errors
///
/// [`YoutubeError::InvalidUrl`] when the id is empty, too long or contains any other character.
pub fn validate_video_id(id: &str) -> Result<&str, YoutubeError> {
    let acceptable = (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'));
    if acceptable {
        Ok(id)
    } else {
        Err(YoutubeError::InvalidUrl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYLIST: &str = "PLdemoPlaylist00000000000000000001";

    fn playlist(input: &str) -> PlaylistRef {
        parse_playlist_url(input).expect("a valid playlist link")
    }

    #[test]
    fn every_allowed_host_becomes_a_source() {
        let standard = playlist(&format!("https://www.youtube.com/playlist?list={PLAYLIST}"));
        assert_eq!(standard.source, YoutubeSourceKind::Youtube);

        for host in ["youtube.com", "m.youtube.com", "WWW.YouTube.com"] {
            let link = format!("https://{host}/playlist?list={PLAYLIST}");
            assert_eq!(playlist(&link).source, YoutubeSourceKind::Youtube, "{host}");
        }

        let short = playlist(&format!("https://youtu.be/playlist?list={PLAYLIST}"));
        assert_eq!(short.source, YoutubeSourceKind::Youtube);

        let music = playlist(&format!(
            "https://music.youtube.com/watch?v=demoTrack01&list={PLAYLIST}&si=example"
        ));
        assert_eq!(music.source, YoutubeSourceKind::YoutubeMusic);
        assert_eq!(music.playlist_id, PLAYLIST);
    }

    #[test]
    fn a_pasted_line_may_carry_whitespace_around_it() {
        let link = format!("\n  https://www.youtube.com/playlist?list={PLAYLIST}\t");
        assert_eq!(playlist(&link).playlist_id, PLAYLIST);
    }

    #[test]
    fn extra_parameters_and_a_fragment_are_dropped() {
        let reference = playlist(&format!(
            "https://www.youtube.com/watch?v=demoTrack01&list={PLAYLIST}&index=4&t=90#part"
        ));
        assert_eq!(reference.playlist_id, PLAYLIST);
    }

    #[test]
    fn the_http_scheme_and_other_schemes_are_refused() {
        for link in [
            format!("http://www.youtube.com/playlist?list={PLAYLIST}"),
            format!("ftp://www.youtube.com/playlist?list={PLAYLIST}"),
            format!("javascript:alert(1)//www.youtube.com/playlist?list={PLAYLIST}"),
            format!("file:///etc/passwd?list={PLAYLIST}"),
            format!("//www.youtube.com/playlist?list={PLAYLIST}"),
            format!("www.youtube.com/playlist?list={PLAYLIST}"),
        ] {
            assert!(
                matches!(parse_playlist_url(&link), Err(YoutubeError::InvalidUrl)),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn credentials_in_the_url_are_refused() {
        for link in [
            format!("https://user:pass@www.youtube.com/playlist?list={PLAYLIST}"),
            format!("https://www.youtube.com@evil.example/playlist?list={PLAYLIST}"),
            format!("https://user@youtu.be/playlist?list={PLAYLIST}"),
        ] {
            assert!(parse_playlist_url(&link).is_err(), "refused: {link}");
        }
    }

    #[test]
    fn look_alike_hosts_and_ports_are_refused() {
        for host in [
            "youtube.com.evil.example",
            "evil-youtube.com",
            "youtube.co",
            "youtu.be.example",
            "www.youtube.com.",
            "www.youtube.com:443",
            "m.youtube.com.",
            "",
        ] {
            let link = format!("https://{host}/playlist?list={PLAYLIST}");
            assert!(
                matches!(parse_playlist_url(&link), Err(YoutubeError::InvalidUrl)),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn a_video_channel_or_short_without_a_list_is_refused() {
        for link in [
            "https://www.youtube.com/watch?v=demoTrack01",
            "https://youtu.be/demoTrack01",
            "https://www.youtube.com/shorts/demoTrack01",
            "https://www.youtube.com/channel/UCexample",
            "https://www.youtube.com/playlist",
            "https://www.youtube.com/playlist?list",
            "https://www.youtube.com/playlist?list=",
            "https://www.youtube.com/playlist?List=PLdemoPlaylist0000000000",
        ] {
            assert!(
                matches!(parse_playlist_url(link), Err(YoutubeError::InvalidUrl)),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn the_playlist_id_charset_and_length_are_enforced() {
        let too_long = "A".repeat(65);
        for id in [
            "short",
            "PLdemo/../../etc",
            "PLdemo playlist",
            "PLdemo%41Playlist000000",
            "PLdemoPlaylist0000000000000000000é",
            too_long.as_str(),
            "",
        ] {
            let link = format!("https://www.youtube.com/playlist?list={id}");
            assert!(
                matches!(parse_playlist_url(&link), Err(YoutubeError::InvalidUrl)),
                "refused: {id}"
            );
        }

        let longest = "A".repeat(64);
        assert_eq!(
            playlist(&format!("https://www.youtube.com/playlist?list={longest}")).playlist_id,
            longest
        );
    }

    #[test]
    fn duplicate_list_parameters_must_agree() {
        let link = format!("https://www.youtube.com/playlist?list={PLAYLIST}&list={PLAYLIST}");
        assert_eq!(playlist(&link).playlist_id, PLAYLIST);

        let link = format!(
            "https://www.youtube.com/playlist?list={PLAYLIST}&list=PLotherPlaylist000000000000"
        );
        assert!(matches!(
            parse_playlist_url(&link),
            Err(YoutubeError::InvalidUrl)
        ));
    }

    #[test]
    fn private_generated_playlists_say_why() {
        for id in ["WL", "LL", "LM", "RDdemoPlaylist000000000000000000"] {
            let link = format!("https://www.youtube.com/playlist?list={id}");
            match parse_playlist_url(&link) {
                Err(YoutubeError::Failed(message)) => {
                    assert_eq!(message, PRIVATE_GENERATED_MESSAGE);
                    assert!(message.contains("not supported yet"));
                }
                other => panic!("expected the private/generated refusal, got {other:?}"),
            }
        }
        // A public id that merely begins with the same letters is still valid.
        assert!(!is_private_or_generated(
            "PLdemoPlaylist00000000000000000001"
        ));
        assert!(is_private_or_generated("RDdemo"));
    }

    #[test]
    fn unicode_and_control_characters_are_refused() {
        for link in [
            format!("https://www.youtube.com/playlist?list={PLAYLIST}\u{0}"),
            format!("https://www.youtube.com/playlist?list={PLAYLIST}\nX"),
            "https://www。youtube.com/playlist?list=PLdemoPlaylist0000000000".to_owned(),
            "https://www.youtube.com/playlist?list=ＰＬdemoPlaylist00000000".to_owned(),
        ] {
            assert!(parse_playlist_url(&link).is_err(), "refused: {link:?}");
        }
    }

    #[test]
    fn the_canonical_urls_are_built_from_the_id_only() {
        let reference = playlist(&format!(
            "https://music.youtube.com/watch?v=demoTrack01&list={PLAYLIST}&si=tracking"
        ));
        assert_eq!(
            playlist_url(&reference),
            format!("https://www.youtube.com/playlist?list={PLAYLIST}")
        );
        assert_eq!(
            video_url("demoTrack01").expect("a valid id"),
            "https://www.youtube.com/watch?v=demoTrack01"
        );
        assert!(!playlist_url(&reference).contains("si="));
    }

    #[test]
    fn a_video_id_is_one_path_free_token() {
        let longest = "a".repeat(64);
        let too_long = "a".repeat(65);
        for valid in ["demoTrack01", "_-Az09", longest.as_str()] {
            assert!(
                matches!(validate_video_id(valid), Ok(value) if value == valid),
                "accepted: {valid}"
            );
        }
        for invalid in [
            "",
            "../etc/passwd",
            "demo/Track",
            "demo Track",
            "demo%41",
            "https://www.youtube.com/watch?v=demoTrack01",
            "demoTrack01&list=example",
            too_long.as_str(),
            "demö",
        ] {
            assert!(
                matches!(validate_video_id(invalid), Err(YoutubeError::InvalidUrl)),
                "refused: {invalid}"
            );
        }
        assert!(video_url("../etc/passwd").is_err());
    }
}
