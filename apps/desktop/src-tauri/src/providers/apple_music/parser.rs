//! Reading a public Apple Music playlist or album page.
//!
//! Apple's public pages carry the track list twice:
//!
//! - a schema.org document in `<script id=schema:music-playlist type="application/ld+json">`
//!   (`@type: MusicPlaylist`, or `MusicAlbum` on an album page) with `name`, `numTracks` and
//!   `track[]`, where each track has `name`, an optional `byArtist` and an ISO 8601 `duration`;
//! - a large `<script id="serialized-server-data">` JSON document used by the web player, whose
//!   track lockups carry `artistName`, `title` and a duration in milliseconds.
//!
//! The schema.org list is read first because it is the documented, stable shape. Its playlist
//! tracks often omit `byArtist`, so the server document fills the artist when a title or catalog id
//! matches. When the schema document is missing or unusable the server document is read on its own.
//!
//! This module never calls Apple's private web-player API and never sends a token: it parses the
//! same public HTML a browser receives.

use serde_json::Value;

use super::AppleMusicError;

/// One track parsed from the page. It has no YouTube match yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTrack {
    /// Apple's catalog song id, when the page named one.
    pub catalog_id: Option<String>,
    /// Track title.
    pub title: String,
    /// Artist or album artist.
    pub artist: String,
    /// Duration in whole seconds.
    pub duration_seconds: Option<u32>,
}

/// The track list one public page exposed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCollection {
    /// Playlist or album name.
    pub title: Option<String>,
    /// Tracks in page order.
    pub tracks: Vec<ParsedTrack>,
    /// The count the schema document reported, when it did.
    pub reported_total: Option<u32>,
}

/// Reads a public Apple Music page.
///
/// # Errors
///
/// [`AppleMusicError::Failed`] when neither the schema document nor the server document contains a
/// track, so the panel can say Apple Music did not list any songs instead of showing an empty list.
pub fn parse_page(html: &str) -> Result<ParsedCollection, AppleMusicError> {
    let schema = script_content(html, "schema:music-playlist")
        .or_else(|| script_content(html, "schema:music-album"))
        .and_then(|json| serde_json::from_str::<Value>(json).ok())
        .and_then(|value| parse_schema(&value));
    let server = script_content(html, "serialized-server-data")
        .and_then(|json| serde_json::from_str::<Value>(json).ok())
        .map(|value| server_tracks(&value))
        .filter(|tracks| !tracks.is_empty());

    let mut collection = match (schema, server) {
        (Some(mut schema), Some(server)) if !schema.tracks.is_empty() => {
            merge_server_metadata(&mut schema.tracks, &server);
            schema
        }
        (Some(schema), _) if !schema.tracks.is_empty() => schema,
        (_, Some(server)) => ParsedCollection {
            title: page_title(html),
            reported_total: u32::try_from(server.len()).ok(),
            tracks: server,
        },
        _ => {
            return Err(AppleMusicError::Failed(
                "Apple Music did not list any songs on that page.".to_owned(),
            ));
        }
    };
    if collection.title.is_none() {
        collection.title = page_title(html);
    }
    Ok(collection)
}

/// The content of a `<script>` whose open tag carries `id=<id>`.
///
/// Apple writes the attribute unquoted (`id=schema:music-playlist`) on some pages and quoted on
/// others, so the id substring is located and the enclosing tag is checked instead of matching one
/// exact spelling.
fn script_content<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let mut search_from = 0;
    while let Some(relative) = html[search_from..].find(id) {
        let id_at = search_from + relative;
        let script_at = html[..id_at].rfind("<script")?;
        let open_end = html[script_at..]
            .find('>')
            .map(|offset| script_at + offset)?;
        if open_end > id_at {
            let content_start = open_end + 1;
            let content_end = html[content_start..]
                .find("</script")
                .map(|offset| content_start + offset)?;
            return Some(&html[content_start..content_end]);
        }
        search_from = id_at + id.len();
    }
    None
}

fn parse_schema(value: &Value) -> Option<ParsedCollection> {
    let object = schema_object(value)?;
    let title = text(object.get("name"));
    let reported_total = object
        .get("numTracks")
        .and_then(Value::as_u64)
        .and_then(|count| u32::try_from(count).ok());
    let entries = object
        .get("track")
        .or_else(|| object.get("tracks"))
        .and_then(Value::as_array)?;
    let mut tracks = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let Some(title) = text(entry.get("name")) else {
            continue;
        };
        tracks.push(ParsedTrack {
            catalog_id: catalog_id_from_url(
                entry
                    .get("url")
                    .or_else(|| entry.get("@id"))
                    .and_then(Value::as_str),
            ),
            title,
            artist: by_artist(entry.get("byArtist")).unwrap_or_else(|| "Unknown artist".to_owned()),
            duration_seconds: entry
                .get("duration")
                .and_then(Value::as_str)
                .and_then(parse_iso_duration),
        });
    }
    Some(ParsedCollection {
        title,
        tracks,
        reported_total,
    })
}

/// A schema object, or the first matching object in an array or `@graph`.
fn schema_object(value: &Value) -> Option<&serde_json::Map<String, Value>> {
    match value {
        Value::Object(object) => {
            let types = object.get("@type");
            let is_music = types.is_some_and(|types| match types {
                Value::String(kind) => matches!(kind.as_str(), "MusicPlaylist" | "MusicAlbum"),
                Value::Array(kinds) => kinds
                    .iter()
                    .any(|kind| matches!(kind.as_str(), Some("MusicPlaylist" | "MusicAlbum"))),
                _ => false,
            });
            if is_music || object.contains_key("track") {
                Some(object)
            } else {
                object
                    .get("@graph")
                    .and_then(Value::as_array)
                    .and_then(|graph| graph.iter().find_map(schema_object))
            }
        }
        Value::Array(values) => values.iter().find_map(schema_object),
        _ => None,
    }
}

/// `byArtist` is a string, a `MusicGroup`/`Person` object, or an array of either.
fn by_artist(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(name) => non_empty(name),
        Value::Object(object) => text(object.get("name")),
        Value::Array(values) => {
            let names: Vec<String> = values
                .iter()
                .filter_map(|value| by_artist(Some(value)))
                .collect();
            if names.is_empty() {
                None
            } else {
                Some(names.join(", "))
            }
        }
        _ => None,
    }
}

/// The catalog id at the end of a song URL: `https://music.apple.com/us/song/example/6819802968`.
fn catalog_id_from_url(url: Option<&str>) -> Option<String> {
    let url = url?.split(['?', '#']).next().unwrap_or_default();
    let last = url.rsplit('/').next()?;
    ((1..=20).contains(&last.len()) && last.chars().all(|character| character.is_ascii_digit()))
        .then(|| last.to_owned())
}

/// Collects the track lockups from the web player's serialized document.
///
/// A lockup must have a non-empty `artistName` and `title` and a millisecond duration over five
/// seconds; that keeps album headers, artist rows and navigation entries out of the list. The
/// document repeats a track in a few sections, so equal title/artist/duration rows collapse to the
/// first one in page order.
fn server_tracks(value: &Value) -> Vec<ParsedTrack> {
    let mut tracks = Vec::new();
    collect_server_tracks(value, &mut tracks);
    let mut seen = std::collections::HashSet::new();
    tracks
        .into_iter()
        .filter(|track| {
            seen.insert((
                normalise(&track.title),
                normalise(&track.artist),
                track.duration_seconds,
            ))
        })
        .collect()
}

fn collect_server_tracks(value: &Value, tracks: &mut Vec<ParsedTrack>) {
    match value {
        Value::Object(object) => {
            let title = text(object.get("title"));
            let artist = text(object.get("artistName"));
            let duration = object
                .get("duration")
                .and_then(Value::as_u64)
                .or_else(|| object.get("durationInMillis").and_then(Value::as_u64));
            if let (Some(title), Some(artist), Some(duration)) = (title, artist, duration)
                && duration > 5_000
            {
                tracks.push(ParsedTrack {
                    catalog_id: catalog_id_from_lockup(object.get("id").and_then(Value::as_str)),
                    title,
                    artist,
                    duration_seconds: Some(
                        u32::try_from((duration + 500) / 1_000).unwrap_or(u32::MAX),
                    ),
                });
            }
            for child in object.values() {
                collect_server_tracks(child, tracks);
            }
        }
        Value::Array(values) => {
            for child in values {
                collect_server_tracks(child, tracks);
            }
        }
        _ => {}
    }
}

/// `"track-lockup - pl.example - 6819802968"` → `6819802968`.
fn catalog_id_from_lockup(id: Option<&str>) -> Option<String> {
    let id = id?;
    let last = id.rsplit([' ', '-']).find(|part| !part.is_empty())?;
    ((1..=20).contains(&last.len()) && last.chars().all(|character| character.is_ascii_digit()))
        .then(|| last.to_owned())
}

/// Fills a schema track's missing artist (and a missing duration) from a matching server lockup.
fn merge_server_metadata(tracks: &mut [ParsedTrack], server: &[ParsedTrack]) {
    for track in tracks.iter_mut() {
        let found = track
            .catalog_id
            .as_deref()
            .and_then(|id| {
                server
                    .iter()
                    .find(|candidate| candidate.catalog_id.as_deref() == Some(id))
            })
            .or_else(|| {
                let title = normalise(&track.title);
                server
                    .iter()
                    .find(|candidate| normalise(&candidate.title) == title)
            });
        if let Some(found) = found {
            if track.artist == "Unknown artist" {
                track.artist = found.artist.clone();
            }
            if track.duration_seconds.is_none() {
                track.duration_seconds = found.duration_seconds;
            }
        }
    }
}

fn page_title(html: &str) -> Option<String> {
    let start = html.find("<title").map(|at| {
        let open_end = html[at..].find('>').map(|offset| at + offset + 1)?;
        Some(open_end)
    })??;
    let end = html[start..].find("</title").map(|offset| start + offset)?;
    let raw = html[start..end].trim().trim_start_matches('\u{200e}');
    let cleaned = raw
        .strip_suffix(" - Playlist - Apple Music")
        .or_else(|| raw.strip_suffix(" - Album - Apple Music"))
        .or_else(|| raw.strip_suffix(" - Single - Apple Music"))
        .or_else(|| raw.strip_suffix(" on Apple Music"))
        .unwrap_or(raw)
        .trim();
    non_empty(cleaned)
}

/// `PT3M44S`, `PT1H2M3S` → seconds. Fractions and a day/month/year component are not needed for a
/// track duration and make the value unusable rather than guessed.
#[must_use]
pub fn parse_iso_duration(value: &str) -> Option<u32> {
    let mut rest = value.trim();
    rest = rest.strip_prefix('P')?;
    rest = rest.strip_prefix('T')?;
    let mut digits = String::new();
    let mut total: u32 = 0;
    for character in rest.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
            continue;
        }
        let number: u32 = digits.parse().ok()?;
        digits.clear();
        match character {
            'H' => total = total.saturating_add(number.saturating_mul(3_600)),
            'M' => total = total.saturating_add(number.saturating_mul(60)),
            'S' => total = total.saturating_add(number),
            _ => return None,
        }
    }
    if !digits.is_empty() {
        return None;
    }
    (total > 0).then_some(total)
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .and_then(non_empty)
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// A comparison form: ASCII letters/lower-case digits, other characters become spaces.
pub(crate) fn normalise(value: &str) -> String {
    let mut result = String::new();
    let mut pending_space = false;
    for character in value.chars() {
        let folded = fold_ascii(character)
            .filter(|character| character.is_ascii_alphanumeric())
            .map(|character| character.to_ascii_lowercase());
        match folded {
            Some(character) => {
                if pending_space && !result.is_empty() {
                    result.push(' ');
                }
                pending_space = false;
                result.push(character);
            }
            None => pending_space = true,
        }
    }
    result
}

/// Folds the common Latin-1 letters so `Café` and `Cafe` compare equal; every other non-ASCII
/// character is a separator.
fn fold_ascii(character: char) -> Option<char> {
    if character.is_ascii() {
        return Some(character);
    }
    let folded = match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'æ' => 'a',
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Æ' => 'A',
        'ç' => 'c',
        'Ç' => 'C',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'È' | 'É' | 'Ê' | 'Ë' => 'E',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
        'ñ' => 'n',
        'Ñ' => 'N',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' => 'O',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
        'ý' | 'ÿ' => 'y',
        'Ý' | 'Y' => 'Y',
        'ß' => 's',
        _ => return None,
    };
    Some(folded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(schema: &str, server: &str) -> String {
        format!(
            "<html><head><title>\u{200e}Example Apple Playlist - Playlist - Apple Music</title></head><body>\
             <script id=schema:music-playlist type=\"application/ld+json\">{schema}</script>\
             <script id=\"serialized-server-data\" type=\"application/json\">{server}</script>\
             </body></html>"
        )
    }

    #[test]
    fn the_schema_list_is_read_first_and_server_names_fill_the_artist() {
        let html = page(
            r#"{"@type":"MusicPlaylist","name":"Example Apple Playlist","numTracks":2,
               "track":[
                 {"@type":"MusicRecording","name":"Example Session One","duration":"PT3M34S","url":"https://music.apple.com/us/song/example/111"},
                 {"@type":"MusicRecording","name":"Example Session Two","byArtist":{"@type":"MusicGroup","name":"Demo Artist"},"duration":"PT4M1S","url":"https://music.apple.com/us/song/example/222"}
               ]}"#,
            r#"{"data":[{"data":{"sections":[{"items":[
                 {"id":"track-lockup - pl.example - 111","artistName":"Demo Artist","title":"Example Session One","duration":214000},
                 {"id":"track-lockup - pl.example - 222","artistName":"Guest Artist","title":"Example Session Two","duration":241000}
               ]}]}}]}"#,
        );
        let parsed = parse_page(&html).expect("the page");
        assert_eq!(parsed.title.as_deref(), Some("Example Apple Playlist"));
        assert_eq!(parsed.reported_total, Some(2));
        assert_eq!(parsed.tracks.len(), 2);
        assert_eq!(
            parsed.tracks[0].artist, "Demo Artist",
            "filled from the server document"
        );
        assert_eq!(parsed.tracks[0].catalog_id.as_deref(), Some("111"));
        assert_eq!(parsed.tracks[0].duration_seconds, Some(214));
        assert_eq!(
            parsed.tracks[1].artist, "Demo Artist",
            "byArtist wins over the server"
        );
        assert_eq!(parsed.tracks[1].duration_seconds, Some(241));
    }

    #[test]
    fn the_server_document_is_the_fallback_when_the_schema_script_is_missing() {
        let html = format!(
            "<html><head><title>\u{200e}Example Apple Album - Album - Apple Music</title></head>\
             <body><script id=\"serialized-server-data\" type=\"application/json\">{}</script></body></html>",
            r#"{"data":[{"data":{"sections":[{"items":[
                 {"artistName":"Demo Artist","title":"Example Session Three","duration":232000},
                 {"artistName":"Demo Artist","title":"Example Session Four","durationInMillis":201000},
                 {"artistName":"Demo Artist","title":"Short Blurb","duration":4000},
                 {"artistName":"Demo Artist","title":"Example Session Three","duration":232000}
               ]}]}}]}"#
        );
        let parsed = parse_page(&html).expect("the page");
        assert_eq!(parsed.title.as_deref(), Some("Example Apple Album"));
        assert_eq!(parsed.reported_total, Some(2));
        assert_eq!(parsed.tracks.len(), 2);
        assert_eq!(parsed.tracks[0].title, "Example Session Three");
        assert_eq!(parsed.tracks[0].duration_seconds, Some(232));
        assert_eq!(parsed.tracks[1].duration_seconds, Some(201));
    }

    #[test]
    fn a_schema_album_with_quoted_attributes_is_accepted() {
        let html = "<html><body><script id=\"schema:music-album\" type=\"application/ld+json\">\
             {\"@type\":\"MusicAlbum\",\"name\":\"Example Album\",\"numTracks\":1,\
              \"track\":[{\"name\":\"Example Session Five\",\"duration\":\"PT2M5S\"}]}\
             </script></body></html>";
        let parsed = parse_page(html).expect("the page");
        assert_eq!(parsed.title.as_deref(), Some("Example Album"));
        assert_eq!(parsed.tracks[0].title, "Example Session Five");
        assert_eq!(parsed.tracks[0].duration_seconds, Some(125));
        assert_eq!(parsed.tracks[0].artist, "Unknown artist");
    }

    #[test]
    fn a_page_without_tracks_is_an_error_not_an_empty_list() {
        let error = parse_page("<html><body>Nothing here</body></html>").expect_err("no tracks");
        assert!(error.to_string().contains("did not list any songs"));
    }

    #[test]
    fn iso_durations_parse_the_shapes_apple_prints() {
        assert_eq!(parse_iso_duration("PT3M44S"), Some(224));
        assert_eq!(parse_iso_duration("PT1H2M3S"), Some(3_723));
        assert_eq!(parse_iso_duration("PT45S"), Some(45));
        assert_eq!(parse_iso_duration("PT0S"), None);
        assert_eq!(parse_iso_duration("P1DT2M"), None);
        assert_eq!(parse_iso_duration("3:44"), None);
    }

    #[test]
    fn normalising_folds_case_accent_and_punctuation() {
        assert_eq!(normalise("Café  Session-One!"), "cafe session one");
        assert_eq!(normalise("Example (Live)"), "example live");
    }
}
