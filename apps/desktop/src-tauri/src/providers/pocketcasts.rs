//! The Pocket Casts client: the unofficial JSON API the community clients use.
//!
//! Pocket Casts publishes no official API. The endpoints below are the ones documented and used by
//! community clients, and the field names are taken from their parsers:
//!
//! | Request | Source |
//! |---|---|
//! | `POST /user/login {email,password,scope:"webplayer"}` → `token`, `uuid` | `madisonrickert/pocketcasts-api` (`src/client.ts`, `src/types.ts`), `essoen/PocketCasts-mcp` (`src/api-client.ts`) |
//! | `POST /user/podcast/list {v:1}` → `podcasts[]` (`uuid`, `title`, `author`) | `essoen/PocketCasts-mcp`, `music-assistant/server` (`pocketcasts/api_client.py`) |
//! | `POST /user/new_releases` → `episodes[]` | `madisonrickert/pocketcasts-api`, `music-assistant/server` |
//! | `POST /up_next/list` → `episodes` (array or uuid-keyed map) | `music-assistant/server` (`get_up_next_episodes`) |
//! | `GET podcast-api.pocketcasts.com/podcast/full/<uuid>` → `podcast.episodes[]` (snake_case) | `music-assistant/server` (`get_podcast`, `get_podcast_episodes`) |
//!
//! Episode parsing accepts both the camelCase shape (`fileType`, `podcastUuid`) used by the user
//! endpoints and the snake_case shape (`file_type`, `podcast_uuid`) used by the podcast cache, and
//! tolerates missing optional fields. The enclosure URL is the publisher's own file.
//!
//! Privacy: neither a token, an e-mail, a password nor a publisher URL is logged or included in an
//! error string. The opt-in `HUAWEI_FIT_TRACE=1` line names only the endpoint path, the HTTP status
//! and the top-level JSON key names.

use std::time::Duration;

use serde_json::Value;

use super::{ProviderItem, extension_from};

/// The user API host.
pub const API_BASE: &str = "https://api.pocketcasts.com";
/// The podcast cache host used for a show's full episode list.
pub const PODCAST_API_BASE: &str = "https://podcast-api.pocketcasts.com";
/// The public host that serves a show's cover art by podcast UUID.
///
/// The same `discover/images/<size>/<uuid>.jpg` path the community clients and Music Assistant's
/// Pocket Casts provider use. `280` is their standard thumbnail size; a list row shows it at 40 px.
pub const ARTWORK_BASE: &str = "https://static.pocketcasts.com/discover/images/280";

const USER_AGENT: &str = "HuaweiFitCLI/0.1 (unofficial Pocket Casts client)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// A Pocket Casts request failed. Messages never contain credentials, tokens or response bodies.
#[derive(Debug, thiserror::Error)]
pub enum PocketCastsError {
    /// The API answered 401 or 403.
    #[error("Pocket Casts rejected the saved sign-in.")]
    Unauthorized,
    /// The API answered another non-success status.
    #[error("Pocket Casts answered HTTP {status} for {endpoint}.")]
    Http {
        /// Endpoint path, no query and no host.
        endpoint: String,
        /// HTTP status.
        status: u16,
    },
    /// The request never completed (offline, DNS, TLS, timeout).
    #[error("Pocket Casts could not be reached; check this Mac's network connection.")]
    Network,
    /// The body was not the expected JSON shape.
    #[error("Pocket Casts returned a response this app could not read.")]
    Json,
    /// The response had no token where one is required.
    #[error("Pocket Casts returned no session token.")]
    NoToken,
}

/// A client bound to two base URLs, so tests can point it at a local mock server.
#[derive(Debug, Clone)]
pub struct PocketCastsClient {
    http: reqwest::Client,
    api_base: String,
    podcast_base: String,
}

impl PocketCastsClient {
    /// Builds a client. `api_base` ends without a slash.
    #[must_use]
    pub fn new(api_base: impl Into<String>, podcast_base: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            // Redirects are on: publisher enclosure URLs commonly redirect to a CDN.
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            api_base: api_base.into().trim_end_matches('/').to_owned(),
            podcast_base: podcast_base.into().trim_end_matches('/').to_owned(),
        }
    }

    /// The HTTP client, shared with the publisher download.
    #[must_use]
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Signs in and returns the session token.
    ///
    /// The e-mail and password exist only in this call's arguments. Neither is stored or traced.
    ///
    /// # Errors
    ///
    /// [`PocketCastsError::Unauthorized`] for a rejected credential,
    /// [`PocketCastsError::Http`] for another status, or a transport/JSON error.
    pub async fn login(&self, email: &str, password: &str) -> Result<String, PocketCastsError> {
        let body = serde_json::json!({
            "email": email,
            "password": password,
            "scope": "webplayer",
        });
        let value = self
            .request(reqwest::Method::POST, "/user/login", None, Some(&body))
            .await?;
        trace_response("/user/login", 200, &value);
        value
            .get("token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .ok_or(PocketCastsError::NoToken)
    }

    /// The subscribed podcasts as provider items (`artist` is the show's author).
    ///
    /// # Errors
    ///
    /// A [`PocketCastsError`] for an HTTP, transport or parse failure.
    pub async fn subscriptions(&self, token: &str) -> Result<Vec<ProviderItem>, PocketCastsError> {
        let body = serde_json::json!({ "v": 1 });
        let value = self
            .request(
                reqwest::Method::POST,
                "/user/podcast/list",
                Some(token),
                Some(&body),
            )
            .await?;
        trace_response("/user/podcast/list", 200, &value);
        Ok(objects(value.get("podcasts"))
            .into_iter()
            .filter_map(|podcast| {
                let id = text(&podcast, &["uuid"])?;
                let title = text(&podcast, &["title"]).unwrap_or_else(|| "Untitled podcast".into());
                Some(ProviderItem {
                    image_url: artwork_url(Some(&id)),
                    id,
                    title,
                    artist: text(&podcast, &["author"]).unwrap_or_default(),
                    url: text(&podcast, &["url"]).unwrap_or_default(),
                    duration_seconds: None,
                    size_bytes: None,
                    format: None,
                    published_at: None,
                })
            })
            .collect())
    }

    /// New episodes from the user's subscriptions.
    ///
    /// # Errors
    ///
    /// A [`PocketCastsError`] for an HTTP, transport or parse failure.
    pub async fn new_releases(&self, token: &str) -> Result<Vec<ProviderItem>, PocketCastsError> {
        let value = self
            .request(
                reqwest::Method::POST,
                "/user/new_releases",
                Some(token),
                Some(&serde_json::json!({})),
            )
            .await?;
        trace_response("/user/new_releases", 200, &value);
        Ok(episodes(value.get("episodes")))
    }

    /// The Up Next queue.
    ///
    /// The endpoint returns an array on some accounts and a uuid-keyed object on others; both are
    /// normalised here.
    ///
    /// # Errors
    ///
    /// A [`PocketCastsError`] for an HTTP, transport or parse failure.
    pub async fn up_next(&self, token: &str) -> Result<Vec<ProviderItem>, PocketCastsError> {
        let value = self
            .request(
                reqwest::Method::POST,
                "/up_next/list",
                Some(token),
                Some(&serde_json::json!({})),
            )
            .await?;
        trace_response("/up_next/list", 200, &value);
        Ok(episodes(value.get("episodes")))
    }

    /// Every episode of one podcast, from the public podcast cache.
    ///
    /// The request carries no token, the same as the community clients: the cache only serves the
    /// public feed. The show's title is copied into each item's `artist`.
    ///
    /// # Errors
    ///
    /// [`PocketCastsError::Http`] for a non-success status (including 404), or a transport/JSON
    /// error.
    pub async fn podcast_episodes(
        &self,
        podcast_id: &str,
    ) -> Result<Vec<ProviderItem>, PocketCastsError> {
        let endpoint = format!("/podcast/full/{}", safe_segment(podcast_id));
        let url = format!("{}{endpoint}", self.podcast_base);
        let value = self.get_public(&url, &endpoint).await?;
        trace_response(&endpoint, 200, &value);
        let Some(podcast) = value.get("podcast") else {
            return Err(PocketCastsError::Json);
        };
        let show = text(podcast, &["title"]).unwrap_or_default();
        let show_uuid = text(podcast, &["uuid"]).unwrap_or_else(|| podcast_id.to_owned());
        Ok(objects(podcast.get("episodes"))
            .into_iter()
            .filter_map(|episode| {
                let mut item = episode_item(&episode, Some(&show))?;
                if item.image_url.is_none() {
                    item.image_url = artwork_url(Some(&show_uuid));
                }
                Some(item)
            })
            .collect())
    }

    async fn get_public(&self, url: &str, endpoint: &str) -> Result<Value, PocketCastsError> {
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|_| PocketCastsError::Network)?;
        let status = response.status().as_u16();
        if status == 401 || status == 403 {
            return Err(PocketCastsError::Unauthorized);
        }
        if !response.status().is_success() {
            return Err(PocketCastsError::Http {
                endpoint: endpoint.to_owned(),
                status,
            });
        }
        let value = response.json().await.map_err(|_| PocketCastsError::Json)?;
        trace_network(endpoint, status);
        Ok(value)
    }

    async fn request(
        &self,
        method: reqwest::Method,
        endpoint: &str,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Value, PocketCastsError> {
        let mut request = self
            .http
            .request(method, format!("{}{endpoint}", self.api_base))
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .map_err(|_| PocketCastsError::Network)?;
        let status = response.status().as_u16();
        if status == 401 || status == 403 {
            trace_network(endpoint, status);
            return Err(PocketCastsError::Unauthorized);
        }
        if !response.status().is_success() {
            trace_network(endpoint, status);
            return Err(PocketCastsError::Http {
                endpoint: endpoint.to_owned(),
                status,
            });
        }
        let value = response.json().await.map_err(|_| PocketCastsError::Json)?;
        trace_network(endpoint, status);
        Ok(value)
    }
}

/// One raw response as an episode, or `None` when it has no usable id.
#[must_use]
pub fn episode_item(value: &Value, show_title: Option<&str>) -> Option<ProviderItem> {
    let id = text(value, &["uuid"])?;
    let title = text(value, &["title"]).unwrap_or_else(|| "Untitled episode".to_owned());
    let artist = text(value, &["podcastTitle", "podcast_title"])
        .or_else(|| {
            value
                .get("podcast")
                .and_then(|podcast| text(podcast, &["title"]))
        })
        .or_else(|| show_title.map(str::to_owned))
        .unwrap_or_default();
    let file_type = text(value, &["fileType", "file_type"]);
    let url = text(value, &["url"]).unwrap_or_default();
    let format = extension_from(file_type.as_deref(), &url);
    Some(ProviderItem {
        image_url: artwork_url(episode_podcast_uuid(value).as_deref()),
        id,
        title,
        artist,
        url,
        duration_seconds: number(value.get("duration")).filter(|value| *value > 0),
        size_bytes: number(value.get("fileSize"))
            .or_else(|| number(value.get("file_size")))
            .or_else(|| number(value.get("size")))
            .filter(|value| *value > 0),
        format,
        published_at: text(value, &["published", "published_at", "publishedAt"]),
    })
}

/// The podcast a raw episode belongs to, in either endpoint's shape.
fn episode_podcast_uuid(value: &Value) -> Option<String> {
    text(value, &["podcastUuid", "podcast_uuid"]).or_else(|| {
        value
            .get("podcast")
            .and_then(|podcast| text(podcast, &["uuid"]))
    })
}

/// The public cover-art URL for a validated Pocket Casts podcast UUID.
///
/// Only a canonical 36-character UUID is accepted. The value becomes a path segment on
/// [`ARTWORK_BASE`], so a listing cannot choose another host or escape the directory.
#[must_use]
pub fn artwork_url(podcast_uuid: Option<&str>) -> Option<String> {
    let uuid = podcast_uuid?.trim();
    if !is_podcast_uuid(uuid) {
        return None;
    }
    Some(format!("{ARTWORK_BASE}/{uuid}.jpg"))
}

fn is_podcast_uuid(value: &str) -> bool {
    if value.len() != 36 {
        return false;
    }
    value.char_indices().all(|(index, character)| match index {
        8 | 13 | 18 | 23 => character == '-',
        _ => character.is_ascii_hexdigit(),
    })
}

/// Normalises an `episodes` value: an array, or a uuid-keyed object whose keys are the ids.
fn episodes(value: Option<&Value>) -> Vec<ProviderItem> {
    objects_with_keys(value)
        .into_iter()
        .filter_map(|(key, mut episode)| {
            if episode.get("uuid").is_none()
                && let Some(key) = key
            {
                episode["uuid"] = Value::String(key);
            }
            episode_item(&episode, None)
        })
        .collect()
}

/// Array elements, or an object's values.
fn objects(value: Option<&Value>) -> Vec<Value> {
    objects_with_keys(value)
        .into_iter()
        .map(|(_, value)| value)
        .collect()
}

/// Array elements paired with `None`, or an object's entries paired with their keys.
fn objects_with_keys(value: Option<&Value>) -> Vec<(Option<String>, Value)> {
    match value {
        Some(Value::Array(values)) => values.iter().cloned().map(|value| (None, value)).collect(),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, value)| (Some(key.clone()), value.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

/// The first non-empty string field among `keys`.
fn text(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    })
}

/// A non-negative whole number, accepting a JSON number or a numeric string.
fn number(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_u64().or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map(|value| value as u64)
        }),
        Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    }
}

/// One path segment, so a provider-supplied id cannot change the request's path.
fn safe_segment(segment: &str) -> String {
    segment
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
        .collect()
}

fn trace_enabled() -> bool {
    huawei_proto::trace::enabled()
}

/// Logs a request outcome: endpoint, status and top-level key names only.
fn trace_network(endpoint: &str, status: u16) {
    if trace_enabled() {
        tracing::debug!(
            target: "huawei_desktop_lib::providers",
            endpoint,
            status,
            "provider request"
        );
    }
}

/// Logs a decoded success body's top-level key names. Never a value.
fn trace_response(endpoint: &str, status: u16, value: &Value) {
    if !trace_enabled() {
        return;
    }
    let keys: Vec<&str> = value
        .as_object()
        .map(|object| object.keys().map(String::as_str).collect())
        .unwrap_or_default();
    tracing::debug!(
        target: "huawei_desktop_lib::providers",
        endpoint,
        status,
        ?keys,
        "provider response"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camel_case_and_snake_case_episodes_parse_the_same_fields() {
        let camel = serde_json::json!({
            "uuid": "ep-1",
            "title": "Episode one",
            "url": "https://publisher.example/audio/ep1.mp3",
            "podcastUuid": "show-1",
            "podcastTitle": "Example Show",
            "duration": 1800,
            "fileType": "audio/mpeg",
            "fileSize": 43210,
            "published": "2026-11-20T10:00:00Z"
        });
        let snake = serde_json::json!({
            "uuid": "ep-1",
            "title": "Episode one",
            "url": "https://publisher.example/audio/ep1.mp3",
            "podcast_uuid": "show-1",
            "podcast_title": "Example Show",
            "duration": 1800,
            "file_type": "audio/mpeg",
            "file_size": "43210",
            "published_at": "2026-11-20T10:00:00Z"
        });
        let camel = episode_item(&camel, None).expect("camel");
        let snake = episode_item(&snake, None).expect("snake");
        assert_eq!(camel, snake);
        assert_eq!(camel.artist, "Example Show");
        assert_eq!(camel.format.as_deref(), Some("mp3"));
        assert_eq!(camel.size_bytes, Some(43_210));
        assert_eq!(camel.duration_seconds, Some(1_800));
    }

    #[test]
    fn a_missing_size_duration_or_date_is_tolerated() {
        let value = serde_json::json!({
            "uuid": "ep-2",
            "title": "Episode two",
            "url": "https://publisher.example/audio/ep2.m4a"
        });
        let item = episode_item(&value, Some("Example Show")).expect("item");
        assert_eq!(item.size_bytes, None);
        assert_eq!(item.duration_seconds, None);
        assert_eq!(item.published_at, None);
        assert_eq!(item.format.as_deref(), Some("m4a"));
        assert_eq!(item.artist, "Example Show");
    }

    #[test]
    fn an_episode_without_an_id_is_skipped() {
        let value = serde_json::json!({ "title": "No id" });
        assert!(episode_item(&value, None).is_none());
    }

    #[test]
    fn artwork_is_built_only_from_a_validated_podcast_uuid() {
        let show = "11111111-1111-4111-8111-111111111111";
        assert_eq!(
            artwork_url(Some(show)).as_deref(),
            Some(
                "https://static.pocketcasts.com/discover/images/280/11111111-1111-4111-8111-111111111111.jpg"
            )
        );
        for refused in [
            "11111111-1111-4111-8111-11111111111",
            "11111111-1111-4111-8111-1111111111111",
            "11111111x1111-4111-8111-111111111111",
            "../../11111111-1111-4111-8111-111111111111",
            "11111111-1111-4111-8111-11111111111g",
            "",
        ] {
            assert!(artwork_url(Some(refused)).is_none(), "refused: {refused}");
        }
        assert!(artwork_url(None).is_none());
    }

    #[test]
    fn an_episode_uses_its_podcast_uuid_in_either_shape() {
        let show = "11111111-1111-4111-8111-111111111111";
        let expected = artwork_url(Some(show));
        for value in [
            serde_json::json!({
                "uuid": "ep-1",
                "title": "Camel",
                "podcastUuid": show,
            }),
            serde_json::json!({
                "uuid": "ep-1",
                "title": "Snake",
                "podcast_uuid": show,
            }),
            serde_json::json!({
                "uuid": "ep-1",
                "title": "Nested",
                "podcast": { "uuid": show },
            }),
        ] {
            let item = episode_item(&value, None).expect("item");
            assert_eq!(item.image_url, expected);
        }

        let invalid = serde_json::json!({
            "uuid": "ep-1",
            "title": "Bad host input",
            "podcastUuid": "https://evil.example/cover.jpg",
        });
        assert_eq!(episode_item(&invalid, None).expect("item").image_url, None);
    }

    #[test]
    fn the_up_next_map_shape_uses_its_keys_as_ids() {
        let value = serde_json::json!({
            "episodes": {
                "ep-1": { "title": "One", "url": "https://publisher.example/one.mp3" },
                "ep-2": { "uuid": "ep-2", "title": "Two", "url": "https://publisher.example/two.mp3" }
            }
        });
        let items = episodes(value.get("episodes"));
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|item| item.id == "ep-1"));
        assert!(items.iter().any(|item| item.id == "ep-2"));
    }

    #[test]
    fn a_podcast_id_cannot_change_the_cache_path() {
        assert_eq!(safe_segment("../show/../../x"), "showx");
        assert_eq!(safe_segment("show-123"), "show-123");
    }

    #[test]
    fn a_video_enclosure_has_no_audio_format() {
        let value = serde_json::json!({
            "uuid": "ep-3",
            "title": "Video episode",
            "url": "https://publisher.example/video/ep3.mp4",
            "fileType": "video/mp4"
        });
        let item = episode_item(&value, None).expect("item");
        assert_eq!(item.format, None);
    }
}
