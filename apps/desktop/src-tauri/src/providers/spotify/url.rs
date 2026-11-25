//! Link validation for the Spotify source.
//!
//! The pasted link is the only untrusted input. It is parsed here, before any process starts, and
//! never becomes an argument: spotDL receives a URL rebuilt from the validated kind and id.
//!
//! Accepted shape:
//!
//! ```text
//! https://open.spotify.com[/intl-xx]/(playlist|album|track)/<22-character id>[?si=…]
//! ```
//!
//! - `https` only, with no user information and no port;
//! - host exactly `open.spotify.com`;
//! - an optional `/intl-xx` locale segment (Spotify adds it when a link is copied from a localized
//!   page) and nothing else before the kind;
//! - `playlist`, `album` or `track`, and exactly one id after it;
//! - the id is `[A-Za-z0-9]{22}`;
//! - query strings such as `?si=` are ignored; the fragment is ignored.
//!
//! Refused with an explanation: `spotify.link` short links (they need a network round trip to
//! resolve), `/collection` and `/user/...` library links (they need an account), and every other
//! Spotify page (`/artist`, `/show`, `/episode`, `/search`, …).

use super::SpotifyError;
use super::types::SpotifyLinkKind;

/// The only host the source accepts, lower-case and without a trailing dot.
const ALLOWED_HOST: &str = "open.spotify.com";
/// The short-link host. Resolving it would need a request, so it is refused with a sentence instead.
const SHORT_LINK_HOST: &str = "spotify.link";
/// A Spotify id is exactly 22 ASCII letters and digits.
const ID_LENGTH: usize = 22;

/// A validated Spotify reference. The canonical URL is rebuilt from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyRef {
    /// Which page the link names.
    pub kind: SpotifyLinkKind,
    /// The 22-character Spotify id.
    pub id: String,
}

/// The refusal for a `spotify.link` short link.
pub const SHORT_LINK_MESSAGE: &str = "Short Spotify links are not supported. Open the link and paste the full open.spotify.com address.";

/// The refusal for a saved-songs or user-library link.
pub const LIBRARY_LINK_MESSAGE: &str = "Spotify user-library and collection links are not supported. Paste a public playlist, album or track link.";

/// Validates a pasted Spotify link.
///
/// Leading and trailing whitespace is ignored so a copied line works. Any whitespace inside the
/// link, a control character, user information, a port or a scheme other than `https` is refused.
/// Only `spotifyId` survives; query parameters are dropped.
///
/// # Errors
///
/// [`SpotifyError::InvalidUrl`] for a malformed or non-allow-listed link, and
/// [`SpotifyError::Failed`] with [`SHORT_LINK_MESSAGE`] or [`LIBRARY_LINK_MESSAGE`] for the two
/// refused classes that deserve their own sentence.
pub fn parse_spotify_url(input: &str) -> Result<SpotifyRef, SpotifyError> {
    let trimmed = input.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_control)
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(SpotifyError::InvalidUrl);
    }

    let (scheme, rest) = trimmed.split_once("://").ok_or(SpotifyError::InvalidUrl)?;
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(SpotifyError::InvalidUrl);
    }
    let rest = rest.split('#').next().unwrap_or_default();
    let (path_and_query, _query) = rest.split_once('?').unwrap_or((rest, ""));
    let authority_end = path_and_query.find('/').unwrap_or(path_and_query.len());
    let authority = &path_and_query[..authority_end];
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return Err(SpotifyError::InvalidUrl);
    }
    let host = authority.to_ascii_lowercase();
    if host == SHORT_LINK_HOST {
        return Err(SpotifyError::Failed(SHORT_LINK_MESSAGE.to_owned()));
    }
    if host != ALLOWED_HOST {
        return Err(SpotifyError::InvalidUrl);
    }

    let path = &path_and_query[authority_end..];
    let mut segments = path.split('/');
    let first = segments.next();
    if first != Some("") {
        return Err(SpotifyError::InvalidUrl);
    }
    let mut segments: Vec<&str> = segments.collect();
    if segments.last() == Some(&"") {
        return Err(SpotifyError::InvalidUrl);
    }
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err(SpotifyError::InvalidUrl);
    }

    if segments.first().is_some_and(|segment| is_locale(segment)) {
        segments.remove(0);
    }

    if segments
        .first()
        .is_some_and(|segment| matches!(*segment, "collection" | "user" | "saved" | "liked"))
    {
        return Err(SpotifyError::Failed(LIBRARY_LINK_MESSAGE.to_owned()));
    }

    let [kind, id] = segments.as_slice() else {
        return Err(SpotifyError::InvalidUrl);
    };
    let kind = match *kind {
        "playlist" => SpotifyLinkKind::Playlist,
        "album" => SpotifyLinkKind::Album,
        "track" => SpotifyLinkKind::Track,
        _ => return Err(SpotifyError::InvalidUrl),
    };
    validate_spotify_id(id)?;
    Ok(SpotifyRef {
        kind,
        id: (*id).to_owned(),
    })
}

/// `intl-de`, `intl-pt-BR`, … — the localized path prefix Spotify sometimes copies.
fn is_locale(segment: &str) -> bool {
    let Some(locale) = segment.strip_prefix("intl-") else {
        return false;
    };
    (2..=10).contains(&locale.len())
        && locale
            .chars()
            .all(|character| character.is_ascii_alphabetic() || character == '-')
}

/// Exactly 22 ASCII letters or digits. A Shopify-style id that decodes to a path or an option is
/// impossible under this rule.
///
/// # Errors
///
/// [`SpotifyError::InvalidUrl`] for any other shape.
pub fn validate_spotify_id(id: &str) -> Result<&str, SpotifyError> {
    if id.len() == ID_LENGTH
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        Ok(id)
    } else {
        Err(SpotifyError::InvalidUrl)
    }
}

/// The canonical URL spotDL receives. It is always `https://open.spotify.com/<kind>/<id>`, whatever
/// locale prefix or tracking parameters the user pasted.
#[must_use]
pub fn canonical_url(reference: &SpotifyRef) -> String {
    format!(
        "https://open.spotify.com/{}/{}",
        reference.kind.path(),
        reference.id
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";

    fn parse(input: &str) -> SpotifyRef {
        parse_spotify_url(input).expect("a valid Spotify link")
    }

    #[test]
    fn every_kind_is_accepted_and_keeps_only_the_id() {
        for (path, kind) in [
            ("playlist", SpotifyLinkKind::Playlist),
            ("album", SpotifyLinkKind::Album),
            ("track", SpotifyLinkKind::Track),
        ] {
            let reference = parse(&format!("https://open.spotify.com/{path}/{ID}?si=example"));
            assert_eq!(reference.kind, kind);
            assert_eq!(reference.id, ID);
            assert_eq!(
                canonical_url(&reference),
                format!("https://open.spotify.com/{path}/{ID}")
            );
        }
    }

    #[test]
    fn an_international_prefix_is_dropped() {
        for link in [
            format!("https://open.spotify.com/intl-de/track/{ID}"),
            format!("https://open.spotify.com/intl-pt-BR/album/{ID}"),
            format!("https://open.spotify.com/intl-fr/playlist/{ID}?si=abc"),
        ] {
            assert!(!canonical_url(&parse(&link)).contains("intl-"), "{link}");
        }
    }

    #[test]
    fn a_pasted_line_may_carry_whitespace_around_it() {
        let link = format!("\n  https://open.spotify.com/track/{ID}\t");
        assert_eq!(parse(&link).id, ID);
    }

    #[test]
    fn the_https_scheme_and_the_exact_host_are_required() {
        for link in [
            format!("http://open.spotify.com/track/{ID}"),
            format!("ftp://open.spotify.com/track/{ID}"),
            format!("spotify:track:{ID}"),
            format!("//open.spotify.com/track/{ID}"),
            format!("open.spotify.com/track/{ID}"),
            format!("https://open.spotify.com.evil.example/track/{ID}"),
            format!("https://evil-open.spotify.com/track/{ID}"),
            format!("https://open.spotify.com./track/{ID}"),
            format!("https://open.spotify.com:443/track/{ID}"),
            format!("https://user@open.spotify.com/track/{ID}"),
            format!("https://user:pass@open.spotify.com/track/{ID}"),
        ] {
            assert!(
                matches!(parse_spotify_url(&link), Err(SpotifyError::InvalidUrl)),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn only_playlist_album_and_track_pages_are_accepted() {
        for link in [
            format!("https://open.spotify.com/artist/{ID}"),
            format!("https://open.spotify.com/show/{ID}"),
            format!("https://open.spotify.com/episode/{ID}"),
            format!("https://open.spotify.com/search/{ID}"),
            "https://open.spotify.com/track".to_owned(),
            format!("https://open.spotify.com/track/{ID}/extra"),
            format!("https://open.spotify.com/track/{ID}/"),
            "https://open.spotify.com/".to_owned(),
        ] {
            assert!(
                matches!(parse_spotify_url(&link), Err(SpotifyError::InvalidUrl)),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn the_id_is_exactly_22_ascii_letters_or_digits() {
        for id in [
            "short",
            "4uLU6hMCjMI75M1A2tKUQ",
            "4uLU6hMCjMI75M1A2tKUQCC",
            "../../etc/passwd--------",
            "4uLU6hMCjMI75M1A2tKUQ-",
            "4uLU6hMCjMI75M1A2tKUQé",
            "",
        ] {
            let link = format!("https://open.spotify.com/track/{id}");
            assert!(
                matches!(parse_spotify_url(&link), Err(SpotifyError::InvalidUrl)),
                "refused: {id}"
            );
        }
        assert_eq!(validate_spotify_id(ID).expect("valid"), ID);
    }

    #[test]
    fn short_links_and_library_links_explain_themselves() {
        match parse_spotify_url("https://spotify.link/AbCdEf123") {
            Err(SpotifyError::Failed(message)) => assert_eq!(message, SHORT_LINK_MESSAGE),
            other => panic!("expected the short-link refusal, got {other:?}"),
        }
        for link in [
            "https://open.spotify.com/collection/tracks".to_owned(),
            format!("https://open.spotify.com/user/example/playlist/{ID}"),
        ] {
            match parse_spotify_url(&link) {
                Err(SpotifyError::Failed(message)) => {
                    assert_eq!(message, LIBRARY_LINK_MESSAGE, "{link}");
                }
                other => panic!("expected the library-link refusal for {link}, got {other:?}"),
            }
        }
    }

    #[test]
    fn unicode_and_control_characters_are_refused() {
        for link in [
            format!("https://open.spotify.com/track/{ID}\u{0}"),
            format!("https://open.spotify.com/track/{ID}\nX"),
            format!("https://open.spotify.com/track/{ID}\u{00a0}extra"),
        ] {
            assert!(parse_spotify_url(&link).is_err(), "refused: {link:?}");
        }
    }

    #[test]
    fn the_canonical_url_is_built_from_the_id_only() {
        let reference = parse(&format!(
            "https://open.spotify.com/intl-de/track/{ID}?si=tracking&context=album"
        ));
        assert_eq!(
            canonical_url(&reference),
            format!("https://open.spotify.com/track/{ID}")
        );
        assert!(!canonical_url(&reference).contains("si="));
        assert!(!canonical_url(&reference).contains("context="));
    }
}
