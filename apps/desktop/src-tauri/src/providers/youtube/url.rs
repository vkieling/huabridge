//! Link validation for the YouTube source (lane **Y1**).
//!
//! The URL is the only untrusted input the source accepts, so it is parsed here before any process
//! is started. The rules in `docs/desktop-youtube-source.md`:
//!
//! - https only (http and arbitrary schemes are refused);
//! - hosts allowed exactly: `youtube.com`, `www.youtube.com`, `m.youtube.com`,
//!   `music.youtube.com` and `youtu.be`; every other host, including look-alikes, is refused;
//! - three link shapes are accepted:
//!   - a **playlist**: `list=` names a public id (`[A-Za-z0-9_-]{10,64}`), on `/playlist` or
//!     `youtu.be/playlist`, or on a watch URL with or without a `v=`;
//!   - a **mix**: a bare `playlist?list=RD…` (or `youtu.be/playlist?list=RD…`) whose id starts
//!     with `RD` (curated `RDCLAK5uy_…`, `RDAMVM…`, `RDAO…` radio); `RDMM…` (My Mix) is refused
//!     because it is personal. A seeded mix URL is supported by [`PlaylistRef::seed_video_id`] and
//!     [`playlist_url`]; the validator does not infer one from a `watch?v=…&list=RD…` link because
//!     that link names one video;
//!   - a **single video**: `watch?v=<id>` (alone or with an `RD…` list), `m.`/`music.` hosts,
//!     `youtu.be/<id>` or `youtube.com/shorts/<id>`. A short link shared with a real `list=PL…`
//!     reads that playlist and preselects the video, exactly like a watch link; an `RD…` list
//!     stays the one video. `WL`/`LL`/`LM`/`RDMM…` beside any of these is refused;
//! - Watch Later (`WL`), Liked (`LL`, `LM`) and My Mix (`RDMM…`) ids need a YouTube sign-in, which
//!   this build does not read or store;
//! - a video id is a single `[A-Za-z0-9_-]{1,64}` token, validated again before it becomes a file
//!   name or an argument.
//!
//! A `v=` paired with a **real** playlist (`PL…`, `UU…`, …) resolves the playlist; the front end
//! preselects that video after the read. The pasted string is never handed to a process.
//! [`playlist_url`] and [`video_url`] build the only URLs `yt-dlp` sees, from the validated ids.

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

/// The one refusal for account lists. The front end shows the same sentence for `WL`, `LL`, `LM`
/// and a personal `RDMM…` mix.
pub const NEEDS_SIGN_IN_MESSAGE: &str =
    "This list needs your YouTube sign-in, which isn't supported yet.";

/// Which YouTube list a link names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistKind {
    /// A public playlist from the user's library or a share link.
    Playlist,
    /// A YouTube-generated Mix/radio list (`RD…`).
    Mix,
}

/// A validated playlist or mix reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistRef {
    /// The `list=` id.
    pub playlist_id: String,
    /// The front end the link named.
    pub source: YoutubeSourceKind,
    /// Whether this is a normal playlist or an `RD…` mix.
    pub kind: PlaylistKind,
    /// An optional mix seed. A `watch?v=<seed>&list=RD…` link is treated as that video, so the
    /// validator does not set this today; the field keeps the resolver able to read a seeded mix in
    /// the canonical `watch?v=<seed>&list=<RD>` form. Normal playlists never keep one: the playlist
    /// URL is enough and the front end preselects the video.
    pub seed_video_id: Option<String>,
}

/// A validated single-video reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoRef {
    /// The `v=`/path id.
    pub video_id: String,
    /// The front end the link named.
    pub source: YoutubeSourceKind,
}

/// A validated YouTube link: two kinds of playlist and one video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YoutubeLink {
    /// A public playlist or an `RD…` mix.
    Playlist(PlaylistRef),
    /// One video, played with `--no-playlist`.
    Video(VideoRef),
}

/// Validates a pasted playlist, mix or video link.
///
/// Leading and trailing whitespace is ignored so a copied line works; any whitespace inside the
/// link, a control character, user information, a port or a scheme other than `https` is refused.
/// Extra query parameters (`t`, `si`, `index`, `start_radio`) are allowed and dropped.
///
/// # Errors
///
/// [`YoutubeError::InvalidUrl`] for a non-https link, a host outside the allow-list, a path that is
/// not a playlist/watch/Short, a missing or malformed id, or conflicting duplicate parameters.
/// [`YoutubeError::Failed`] for a Watch Later, Liked or personal My Mix list, with
/// [`NEEDS_SIGN_IN_MESSAGE`] (the contract's `YoutubeInvalidUrl` message is the generic one).
pub fn parse_playlist_url(input: &str) -> Result<YoutubeLink, YoutubeError> {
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

    let (path, query) = match tail.split_once('?') {
        Some((path, query)) => (path, query),
        None => (tail, ""),
    };
    let source = if host == "music.youtube.com" {
        YoutubeSourceKind::YoutubeMusic
    } else {
        YoutubeSourceKind::Youtube
    };
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();

    if host == "youtu.be" {
        return match segments.as_slice() {
            ["playlist"] => {
                let list = query_value(query, "list")?.ok_or(YoutubeError::InvalidUrl)?;
                let seed = query_value(query, "v")?;
                playlist_link(list, source, seed)
            }
            [video_id] => match query_value(query, "list")? {
                Some(list) => video_with_list(video_id, list, source),
                None => Ok(YoutubeLink::Video(video_ref(video_id, source)?)),
            },
            _ => Err(YoutubeError::InvalidUrl),
        };
    }

    match segments.as_slice() {
        ["playlist"] => {
            let list = query_value(query, "list")?.ok_or(YoutubeError::InvalidUrl)?;
            let seed = query_value(query, "v")?;
            playlist_link(list, source, seed)
        }
        ["watch"] => {
            let video = query_value(query, "v")?;
            let list = query_value(query, "list")?;
            match list {
                Some(list) => match video {
                    Some(video_id) if !video_id.is_empty() => {
                        video_with_list(video_id, list, source)
                    }
                    Some(_) => Err(YoutubeError::InvalidUrl),
                    None => playlist_link(list, source, None),
                },
                None => {
                    let video_id = video.ok_or(YoutubeError::InvalidUrl)?;
                    Ok(YoutubeLink::Video(video_ref(video_id, source)?))
                }
            }
        }
        // A Short with a shared list follows the same rule as a watch/short link: a real playlist
        // is read and its video preselected, an `RD…` mix stays on the one Short, and an
        // account-only list is refused.
        ["shorts", video_id] => match query_value(query, "list")? {
            Some(list) => video_with_list(video_id, list, source),
            None => Ok(YoutubeLink::Video(video_ref(video_id, source)?)),
        },
        _ => Err(YoutubeError::InvalidUrl),
    }
}

/// A video id shared together with a `list=`, as `watch?v=…&list=…`, `youtu.be/<id>?list=…` and
/// `/shorts/<id>?list=…` all spell it.
fn video_with_list(
    video_id: &str,
    list: &str,
    source: YoutubeSourceKind,
) -> Result<YoutubeLink, YoutubeError> {
    if is_mix(list) {
        return Ok(YoutubeLink::Video(video_ref(video_id, source)?));
    }
    // A real playlist is what is read; `playlist_link` validates the video for preselection and
    // turns `WL`/`LL`/`LM`/`RDMM…` into the sign-in refusal.
    playlist_link(list, source, Some(video_id))
}

/// Watch Later (`WL`), Liked videos/music (`LL`, `LM`) and personal My Mix (`RDMM…`) ids.
///
/// They are checked before the length rule and before the mix rule so the panel can explain them
/// instead of showing the generic "paste a public link" sentence.
#[must_use]
pub fn needs_sign_in(playlist_id: &str) -> bool {
    matches!(playlist_id, "WL" | "LL" | "LM") || playlist_id.starts_with("RDMM")
}

/// A public Mix/radio id: `RD…` but not the personal `RDMM…` variant.
#[must_use]
pub fn is_mix(playlist_id: &str) -> bool {
    playlist_id.starts_with("RD") && !playlist_id.starts_with("RDMM")
}

/// The canonical URL the resolver reads.
///
/// A mix with a seed video uses `watch?v=<seed>&list=<id>` because the bare
/// `/playlist?list=RD…` form often needs that seed. Everything else uses
/// `https://www.youtube.com/playlist?list=<id>`, whatever host the user pasted.
#[must_use]
pub fn playlist_url(reference: &PlaylistRef) -> String {
    match &reference.seed_video_id {
        Some(video_id)
            if reference.kind == PlaylistKind::Mix && validate_video_id(video_id).is_ok() =>
        {
            format!(
                "https://www.youtube.com/watch?v={video_id}&list={}",
                reference.playlist_id
            )
        }
        _ => format!(
            "https://www.youtube.com/playlist?list={}",
            reference.playlist_id
        ),
    }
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

/// One `list` or `v` value. Duplicate parameters must agree, like the rest of the parser.
fn query_value<'a>(query: &'a str, key: &str) -> Result<Option<&'a str>, YoutubeError> {
    let mut found: Option<&str> = None;
    for pair in query.split('&') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        if name != key {
            continue;
        }
        match found {
            Some(existing) if existing != value => return Err(YoutubeError::InvalidUrl),
            Some(_) => {}
            None => found = Some(value),
        }
    }
    Ok(found)
}

/// A playlist or mix from a `list=` id and an optional `v=` seed.
fn playlist_link(
    list: &str,
    source: YoutubeSourceKind,
    seed: Option<&str>,
) -> Result<YoutubeLink, YoutubeError> {
    if needs_sign_in(list) {
        return Err(YoutubeError::Failed(NEEDS_SIGN_IN_MESSAGE.to_owned()));
    }
    validate_playlist_id(list)?;
    // A video next to a real playlist must still be one valid id; the playlist is what is read and
    // the front end preselects the row.
    if let Some(seed) = seed {
        validate_video_id(seed)?;
    }
    let kind = if is_mix(list) {
        PlaylistKind::Mix
    } else {
        PlaylistKind::Playlist
    };
    let seed_video_id = if kind == PlaylistKind::Mix {
        seed.map(str::to_owned)
    } else {
        None
    };
    Ok(YoutubeLink::Playlist(PlaylistRef {
        playlist_id: list.to_owned(),
        source,
        kind,
        seed_video_id,
    }))
}

fn video_ref(video_id: &str, source: YoutubeSourceKind) -> Result<VideoRef, YoutubeError> {
    Ok(VideoRef {
        video_id: validate_video_id(video_id)?.to_owned(),
        source,
    })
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
    const MIX: &str = "RDAMVMdemoMix00000000000000001";

    fn playlist(input: &str) -> PlaylistRef {
        match parse_playlist_url(input).expect("a valid playlist link") {
            YoutubeLink::Playlist(reference) => reference,
            other => panic!("expected a playlist, got {other:?}"),
        }
    }

    fn video(input: &str) -> VideoRef {
        match parse_playlist_url(input).expect("a valid video link") {
            YoutubeLink::Video(reference) => reference,
            other => panic!("expected a video, got {other:?}"),
        }
    }

    #[test]
    fn every_allowed_host_becomes_a_source() {
        let standard = playlist(&format!("https://www.youtube.com/playlist?list={PLAYLIST}"));
        assert_eq!(standard.source, YoutubeSourceKind::Youtube);
        assert_eq!(standard.kind, PlaylistKind::Playlist);
        assert_eq!(standard.seed_video_id, None);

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
        assert_eq!(
            reference.seed_video_id, None,
            "a real playlist does not need the video seed"
        );
    }

    #[test]
    fn mixes_are_accepted_except_the_personal_my_mix() {
        let curated = playlist("https://www.youtube.com/playlist?list=RDCLAK5uy_demoRadio");
        assert_eq!(curated.kind, PlaylistKind::Mix);
        assert_eq!(curated.seed_video_id, None);

        let radio = playlist(&format!("https://www.youtube.com/playlist?list={MIX}"));
        assert_eq!(radio.kind, PlaylistKind::Mix);
        assert_eq!(radio.playlist_id, MIX);

        // A playlist URL may still carry a seed video; the mix keeps it for the watch form.
        let seeded = playlist(&format!(
            "https://www.youtube.com/playlist?list={MIX}&v=demoSeed001"
        ));
        assert_eq!(seeded.kind, PlaylistKind::Mix);
        assert_eq!(seeded.seed_video_id.as_deref(), Some("demoSeed001"));

        // A copied watch link with a mix list is the video, not the generated radio.
        let video = video(&format!(
            "https://www.youtube.com/watch?v=demoSeed001&list={MIX}&start_radio=1"
        ));
        assert_eq!(video.video_id, "demoSeed001");

        // The seeded mix form is still supported by the resolver, even though the validator reads
        // `watch?v=…&list=RD…` as a single video.
        let seeded = PlaylistRef {
            playlist_id: MIX.to_owned(),
            source: YoutubeSourceKind::Youtube,
            kind: PlaylistKind::Mix,
            seed_video_id: Some("demoSeed001".to_owned()),
        };
        assert_eq!(
            playlist_url(&seeded),
            format!("https://www.youtube.com/watch?v=demoSeed001&list={MIX}")
        );

        for id in ["RDMMdemoPersonal00000001", "RDMMdemo"] {
            let link = format!("https://www.youtube.com/playlist?list={id}");
            match parse_playlist_url(&link) {
                Err(YoutubeError::Failed(message)) => {
                    assert_eq!(message, NEEDS_SIGN_IN_MESSAGE);
                    assert!(message.contains("sign-in"));
                }
                other => panic!("expected the sign-in refusal, got {other:?}"),
            }
        }
    }

    #[test]
    fn single_video_forms_are_accepted_on_every_allowed_host() {
        for host in [
            "youtube.com",
            "www.youtube.com",
            "m.youtube.com",
            "music.youtube.com",
        ] {
            let link = format!("https://{host}/watch?v=demoVideo01");
            let reference = video(&link);
            assert_eq!(reference.video_id, "demoVideo01");
            assert_eq!(
                reference.source,
                if host == "music.youtube.com" {
                    YoutubeSourceKind::YoutubeMusic
                } else {
                    YoutubeSourceKind::Youtube
                }
            );

            let shorts = video(&format!("https://{host}/shorts/demoShort01"));
            assert_eq!(shorts.video_id, "demoShort01");
        }

        let short = video("https://youtu.be/demoVideo01?si=tracking-example");
        assert_eq!(short.video_id, "demoVideo01");
        assert_eq!(short.source, YoutubeSourceKind::Youtube);

        let shorts = video("https://www.youtube.com/shorts/demoShort01?feature=share");
        assert_eq!(shorts.video_id, "demoShort01");
    }

    #[test]
    fn a_video_with_a_real_playlist_reads_the_playlist_and_a_mix_reads_only_the_video() {
        for link in [
            format!("https://www.youtube.com/watch?v=demoVideo01&list={PLAYLIST}"),
            format!("https://youtu.be/demoVideo01?list={PLAYLIST}&si=tracking"),
            format!("https://www.youtube.com/shorts/demoShort01?list={PLAYLIST}"),
        ] {
            let real = playlist(&link);
            assert_eq!(real.playlist_id, PLAYLIST, "{link}");
            assert_eq!(
                real.seed_video_id, None,
                "{link}: a real playlist drops the video seed"
            );
        }

        for link in [
            format!("https://www.youtube.com/watch?v=demoVideo01&list={MIX}"),
            format!("https://youtu.be/demoVideo01?list={MIX}"),
            format!("https://www.youtube.com/shorts/demoShort01?list={MIX}"),
        ] {
            let mix = video(&link);
            assert!(
                matches!(mix.video_id.as_str(), "demoVideo01" | "demoShort01"),
                "{link}"
            );
        }
    }

    #[test]
    fn account_lists_say_why() {
        for id in ["WL", "LL", "LM"] {
            let link = format!("https://www.youtube.com/playlist?list={id}");
            match parse_playlist_url(&link) {
                Err(YoutubeError::Failed(message)) => {
                    assert_eq!(message, NEEDS_SIGN_IN_MESSAGE);
                }
                other => panic!("expected the sign-in refusal, got {other:?}"),
            }
        }
        // The same list beside any short form is still an account list.
        for link in [
            "https://www.youtube.com/watch?v=demoVideo01&list=WL",
            "https://youtu.be/demoVideo01?list=LL",
            "https://www.youtube.com/shorts/demoShort01?list=LM",
            "https://youtu.be/demoVideo01?list=RDMMdemoPersonal00000001",
        ] {
            assert!(
                matches!(
                    parse_playlist_url(link),
                    Err(YoutubeError::Failed(message)) if message == NEEDS_SIGN_IN_MESSAGE
                ),
                "refused: {link}"
            );
        }
        assert!(!needs_sign_in(PLAYLIST));
        assert!(is_mix(MIX));
        assert!(!is_mix(PLAYLIST));
        assert!(!is_mix("RDMMdemoPersonal000000001"));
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
            "https://user@youtu.be/demoVideo01".to_owned(),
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
            "youtube-nocookie.com",
            "",
        ] {
            let link = format!("https://{host}/playlist?list={PLAYLIST}");
            assert!(
                matches!(parse_playlist_url(&link), Err(YoutubeError::InvalidUrl)),
                "refused: {link}"
            );
            let video = format!("https://{host}/watch?v=demoVideo01");
            assert!(
                matches!(parse_playlist_url(&video), Err(YoutubeError::InvalidUrl)),
                "refused: {video}"
            );
        }
    }

    #[test]
    fn channels_and_unknown_paths_are_refused() {
        for link in [
            "https://www.youtube.com/channel/UCexample",
            "https://www.youtube.com/@example",
            "https://www.youtube.com/playlist",
            "https://www.youtube.com/playlist?list",
            "https://www.youtube.com/playlist?list=",
            "https://www.youtube.com/playlist?List=PLdemoPlaylist0000000000",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch?list=",
            "https://www.youtube.com/shorts",
            "https://www.youtube.com/shorts/",
            "https://youtu.be/",
            "https://youtu.be/playlist",
            "https://youtu.be/demoVideo01/extra",
            "https://youtu.be/demoVideo01?list=",
            "https://www.youtube.com/shorts/demoShort01?list=",
            "https://www.youtube.com/shorts/demoShort01?list=PLdemoPlaylist00000000&list=PLother000000000000000",
            "https://www.youtube.com/playlist?list=PLdemoPlaylist00000000&list=PLother000000000000000",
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
    fn duplicate_parameters_must_agree() {
        let link = format!("https://www.youtube.com/playlist?list={PLAYLIST}&list={PLAYLIST}");
        assert_eq!(playlist(&link).playlist_id, PLAYLIST);

        let link = format!(
            "https://www.youtube.com/playlist?list={PLAYLIST}&list=PLotherPlaylist000000000000"
        );
        assert!(matches!(
            parse_playlist_url(&link),
            Err(YoutubeError::InvalidUrl)
        ));

        let link =
            format!("https://www.youtube.com/watch?v=demoVideo01&list={PLAYLIST}&v=demoVideo02");
        assert!(matches!(
            parse_playlist_url(&link),
            Err(YoutubeError::InvalidUrl)
        ));
    }

    #[test]
    fn unicode_and_control_characters_are_refused() {
        for link in [
            format!("https://www.youtube.com/playlist?list={PLAYLIST}\u{0}"),
            format!("https://www.youtube.com/playlist?list={PLAYLIST}\nX"),
            "https://www。youtube.com/playlist?list=PLdemoPlaylist0000000000".to_owned(),
            "https://www.youtube.com/playlist?list=ＰＬdemoPlaylist00000000".to_owned(),
            "https://www.youtube.com/watch?v=demo Video01".to_owned(),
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

        let mix = PlaylistRef {
            playlist_id: MIX.to_owned(),
            source: YoutubeSourceKind::Youtube,
            kind: PlaylistKind::Mix,
            seed_video_id: Some("demoSeed001".to_owned()),
        };
        assert_eq!(
            playlist_url(&mix),
            format!("https://www.youtube.com/watch?v=demoSeed001&list={MIX}")
        );

        let bare_mix = playlist(&format!("https://www.youtube.com/playlist?list={MIX}"));
        assert_eq!(
            playlist_url(&bare_mix),
            format!("https://www.youtube.com/playlist?list={MIX}")
        );

        assert_eq!(
            video_url("demoTrack01").expect("a valid id"),
            "https://www.youtube.com/watch?v=demoTrack01"
        );
        assert!(!playlist_url(&reference).contains("si="));
        assert!(!playlist_url(&mix).contains("si="));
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
