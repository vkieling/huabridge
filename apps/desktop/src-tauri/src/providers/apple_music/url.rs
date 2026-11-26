//! Link validation for the Apple Music source.
//!
//! The pasted link is the only untrusted input. It is parsed here, before any request, and never
//! becomes a process argument: the page is fetched from the canonical URL rebuilt from the
//! validated storefront, kind, slug and id.
//!
//! Accepted shape:
//!
//! ```text
//! https://music.apple.com/<cc>/(playlist|album)/<slug>/<id>[?i=<song id>]
//! ```
//!
//! - `https` only, with no user information and no port;
//! - host exactly `music.apple.com`;
//! - a two-letter storefront segment (`us`, `gb`, `de`, …);
//! - `playlist` (a `pl.…` id) or `album` (a numeric id); an album link may carry `?i=` for one
//!   song, which is ignored because the panel always reads the album's track list;
//! - the slug is the human-readable path segment Apple puts before the id;
//! - every other query parameter and the fragment are ignored.
//!
//! Refused with an explanation: `/library/…` links (they need the user's Apple Music account), and
//! every other Apple page (`/song`, `/artist`, `/curator`, …).

use super::AppleMusicError;
use super::types::AppleMusicLinkKind;

/// The only host the source accepts, lower-case and without a trailing dot.
const ALLOWED_HOST: &str = "music.apple.com";

/// The refusal for an Apple Music library link.
pub const LIBRARY_LINK_MESSAGE: &str =
    "Apple Music library links need your account. Paste a public playlist or album link.";

/// A validated Apple Music reference. The canonical URL is rebuilt from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleMusicRef {
    /// Which page the link names.
    pub kind: AppleMusicLinkKind,
    /// Two-letter storefront (`us`, `gb`, …).
    pub storefront: String,
    /// The human-readable path segment before the id.
    pub slug: String,
    /// The playlist (`pl.…`) or album (numeric) id.
    pub id: String,
    /// An album link's `?i=` song id, kept only for display and never used by the reader.
    pub song_id: Option<String>,
}

/// Validates a pasted Apple Music link.
///
/// Leading and trailing whitespace is ignored so a copied line works. Any whitespace inside the
/// link, a control character, user information, a port or a scheme other than `https` is refused.
///
/// # Errors
///
/// [`AppleMusicError::InvalidUrl`] for a malformed or non-allow-listed link, and
/// [`AppleMusicError::Failed`] with [`LIBRARY_LINK_MESSAGE`] for a user-library link.
pub fn parse_apple_music_url(input: &str) -> Result<AppleMusicRef, AppleMusicError> {
    let trimmed = input.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_control)
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(AppleMusicError::InvalidUrl);
    }

    let (scheme, rest) = trimmed
        .split_once("://")
        .ok_or(AppleMusicError::InvalidUrl)?;
    if !scheme.eq_ignore_ascii_case("https") {
        return Err(AppleMusicError::InvalidUrl);
    }
    let rest = rest.split('#').next().unwrap_or_default();
    let (path_and_query, query) = rest.split_once('?').unwrap_or((rest, ""));
    let authority_end = path_and_query.find('/').unwrap_or(path_and_query.len());
    let authority = &path_and_query[..authority_end];
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains(':')
        || authority.contains('\\')
    {
        return Err(AppleMusicError::InvalidUrl);
    }
    if !authority.eq_ignore_ascii_case(ALLOWED_HOST) {
        return Err(AppleMusicError::InvalidUrl);
    }

    let path = &path_and_query[authority_end..];
    let mut segments = path.split('/');
    if segments.next() != Some("") {
        return Err(AppleMusicError::InvalidUrl);
    }
    let segments: Vec<&str> = segments.collect();
    if segments.last() == Some(&"") || segments.iter().any(|segment| segment.is_empty()) {
        return Err(AppleMusicError::InvalidUrl);
    }

    if segments.iter().take(2).any(|segment| *segment == "library") {
        return Err(AppleMusicError::Failed(LIBRARY_LINK_MESSAGE.to_owned()));
    }

    let [storefront, kind, slug, id] = segments.as_slice() else {
        return Err(AppleMusicError::InvalidUrl);
    };
    if !is_storefront(storefront) || !is_slug(slug) {
        return Err(AppleMusicError::InvalidUrl);
    }
    let kind = match *kind {
        "playlist" => {
            if !is_playlist_id(id) {
                return Err(AppleMusicError::InvalidUrl);
            }
            AppleMusicLinkKind::Playlist
        }
        "album" => {
            if !is_album_id(id) {
                return Err(AppleMusicError::InvalidUrl);
            }
            AppleMusicLinkKind::Album
        }
        _ => return Err(AppleMusicError::InvalidUrl),
    };

    let song_id = query_value(query, "i").filter(|value| is_album_id(value));
    Ok(AppleMusicRef {
        kind,
        storefront: (*storefront).to_owned(),
        slug: (*slug).to_owned(),
        id: (*id).to_owned(),
        song_id,
    })
}

/// Two ASCII letters, case-insensitive (`us`, `gb`, `jp`, …).
fn is_storefront(value: &str) -> bool {
    value.len() == 2
        && value
            .chars()
            .all(|character| character.is_ascii_alphabetic())
}

/// A non-empty, bounded path segment without separators or a `.`/`..` special case.
fn is_slug(value: &str) -> bool {
    (1..=200).contains(&value.len())
        && value != "."
        && value != ".."
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '~' | '%')
        })
}

/// Apple playlist ids look like `pl.d25f5d1181894928af76c85c967f8f31` (and `pl.u-…`).
fn is_playlist_id(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("pl.") else {
        return false;
    };
    (2..=120).contains(&rest.len())
        && rest.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '.' | '_')
        })
}

/// Apple album and song ids are decimal catalog ids.
fn is_album_id(value: &str) -> bool {
    (1..=20).contains(&value.len()) && value.chars().all(|character| character.is_ascii_digit())
}

/// The first value of one query parameter, already limited to the characters this parser accepts.
fn query_value(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| value.to_owned())
    })
}

/// The canonical URL the page is fetched from. An album's `?i=` is dropped: the reader always wants
/// the album's whole track list.
#[must_use]
pub fn canonical_url(reference: &AppleMusicRef) -> String {
    format!(
        "https://music.apple.com/{}/{}/{}/{}",
        reference.storefront,
        reference.kind.path(),
        reference.slug,
        reference.id
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYLIST: &str = "pl.d25f5d1181894928af76c85c967f8f31";
    const ALBUM: &str = "1440833098";

    fn parse(input: &str) -> AppleMusicRef {
        parse_apple_music_url(input).expect("a valid Apple Music link")
    }

    #[test]
    fn every_kind_is_accepted_and_the_canonical_url_drops_the_query() {
        let playlist = parse(&format!(
            "https://music.apple.com/us/playlist/top-100-global/{PLAYLIST}?l=en-GB"
        ));
        assert_eq!(playlist.kind, AppleMusicLinkKind::Playlist);
        assert_eq!(playlist.storefront, "us");
        assert_eq!(playlist.slug, "top-100-global");
        assert_eq!(playlist.id, PLAYLIST);
        assert_eq!(playlist.song_id, None);
        assert_eq!(
            canonical_url(&playlist),
            format!("https://music.apple.com/us/playlist/top-100-global/{PLAYLIST}")
        );

        let album = parse(&format!(
            "https://music.apple.com/gb/album/example-album/{ALBUM}?i=1440833099"
        ));
        assert_eq!(album.kind, AppleMusicLinkKind::Album);
        assert_eq!(album.storefront, "gb");
        assert_eq!(album.id, ALBUM);
        assert_eq!(album.song_id.as_deref(), Some("1440833099"));
        assert_eq!(
            canonical_url(&album),
            format!("https://music.apple.com/gb/album/example-album/{ALBUM}")
        );
    }

    #[test]
    fn a_pasted_line_may_carry_whitespace_around_it() {
        let link = format!("\n https://music.apple.com/us/playlist/example/{PLAYLIST}\t");
        assert_eq!(parse(&link).id, PLAYLIST);
    }

    #[test]
    fn the_https_scheme_and_the_exact_host_are_required() {
        for link in [
            format!("http://music.apple.com/us/playlist/example/{PLAYLIST}"),
            format!("ftp://music.apple.com/us/playlist/example/{PLAYLIST}"),
            format!("//music.apple.com/us/playlist/example/{PLAYLIST}"),
            format!("music.apple.com/us/playlist/example/{PLAYLIST}"),
            format!("https://www.music.apple.com/us/playlist/example/{PLAYLIST}"),
            format!("https://itunes.apple.com/us/playlist/example/{PLAYLIST}"),
            format!("https://music.apple.com.evil.example/us/playlist/example/{PLAYLIST}"),
            format!("https://music.apple.com:443/us/playlist/example/{PLAYLIST}"),
            format!("https://user@music.apple.com/us/playlist/example/{PLAYLIST}"),
        ] {
            assert!(
                matches!(
                    parse_apple_music_url(&link),
                    Err(AppleMusicError::InvalidUrl)
                ),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn only_playlist_and_album_pages_are_accepted() {
        for link in [
            "https://music.apple.com/us/song/example/1440833099".to_owned(),
            "https://music.apple.com/us/artist/example/12345".to_owned(),
            "https://music.apple.com/us/curator/example/12345".to_owned(),
            "https://music.apple.com/us/playlist/example".to_owned(),
            format!("https://music.apple.com/us/playlist/example/{PLAYLIST}/extra"),
            format!("https://music.apple.com/us/playlist/example/{PLAYLIST}/"),
            "https://music.apple.com/".to_owned(),
            "https://music.apple.com/us/playlist/./top-100-global/{PLAYLIST}".to_owned(),
            "https://music.apple.com/u/playlist/example/{PLAYLIST}".to_owned(),
            "https://music.apple.com/usa/playlist/example/{PLAYLIST}".to_owned(),
        ] {
            assert!(
                matches!(
                    parse_apple_music_url(&link),
                    Err(AppleMusicError::InvalidUrl)
                ),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn a_playlist_needs_a_pl_id_and_an_album_a_numeric_one() {
        for link in [
            "https://music.apple.com/us/playlist/example/1440833098".to_owned(),
            "https://music.apple.com/us/playlist/example/pl.".to_owned(),
            "https://music.apple.com/us/playlist/example/pl.a".to_owned(),
            format!("https://music.apple.com/us/album/example/{PLAYLIST}"),
            "https://music.apple.com/us/album/example/abc".to_owned(),
            "https://music.apple.com/us/album/example/123456789012345678901".to_owned(),
        ] {
            assert!(
                matches!(
                    parse_apple_music_url(&link),
                    Err(AppleMusicError::InvalidUrl)
                ),
                "refused: {link}"
            );
        }
    }

    #[test]
    fn a_library_link_explains_itself() {
        for link in [
            "https://music.apple.com/library/playlist/pl.example".to_owned(),
            "https://music.apple.com/us/library/playlist/pl.example".to_owned(),
        ] {
            match parse_apple_music_url(&link) {
                Err(AppleMusicError::Failed(message)) => {
                    assert_eq!(message, LIBRARY_LINK_MESSAGE, "{link}");
                }
                other => panic!("expected the library-link refusal for {link}, got {other:?}"),
            }
        }
    }

    #[test]
    fn unicode_and_control_characters_are_refused() {
        for link in [
            format!("https://music.apple.com/us/playlist/example/{PLAYLIST}\u{0}"),
            format!("https://music.apple.com/us/playlist/example/{PLAYLIST}\nX"),
            format!("https://music.apple.com/us/playlist/exämple/{PLAYLIST}"),
        ] {
            assert!(parse_apple_music_url(&link).is_err(), "refused: {link:?}");
        }
    }
}
