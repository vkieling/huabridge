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
//! | `POST /up_next/list` → `episodes` (array or uuid-keyed map); each entry's `podcast` is a UUID string | `music-assistant/server` (`get_up_next_episodes`), `Automattic/pocket-casts-android` (`UpNextSyncResponse.Episode`) |
//! | `GET podcast-api.pocketcasts.com/podcast/full/<uuid>` → `podcast.episodes[]` (snake_case) | `music-assistant/server` (`get_podcast`, `get_podcast_episodes`) |
//! | `POST /user/playlist/list` (JSON) → `playlists[]` | `Automattic/pocket-casts-android` (`SyncService.kt`, `FilterListResponse`) |
//! | `POST /user/playlist/list` (protobuf) → `playlists[]` with `episodes[]` | `Automattic/pocket-casts-android` (`SyncService.kt`, `sync_api.proto` `UserPlaylistListResponse`, `PlaylistSyncResponse`) |
//! | `POST /user/podcast/episodes {uuid}` → `episodes[]` playing state | `Automattic/pocket-casts-android` (`SyncService.kt`, used by `SmartRules.kt`) |
//! | `POST /sync/update_episodes_archive {episodes,archive}` | `music-assistant/server` (`providers/pocketcasts/api_client.py`, `archive_episode`) |
//!
//! The podcast cache's `/podcast/full/<uuid>` route now answers `302` to
//! `https://podcasts.pocketcasts.com/<uuid>/episodes_full_<n>.json`, which is served with
//! `content-encoding: gzip` whether or not the request asked for it. The workspace `reqwest`
//! therefore enables `gzip`; without it every show's episode list failed as unreadable JSON.
//!
//! Episode parsing accepts both the camelCase shape (`fileType`, `podcastUuid`) used by the user
//! endpoints and the snake_case shape (`file_type`, `podcast_uuid`) used by the podcast cache, and
//! tolerates missing optional fields. Up Next's bare `podcast` field is a podcast UUID string, not
//! a title; it is used only when it validates as a UUID. The enclosure URL is the publisher's own
//! file.
//!
//! Privacy: neither a token, an e-mail, a password nor a publisher URL is logged or included in an
//! error string. The opt-in `HUABRIDGE_TRACE=1` line names only the endpoint path, the HTTP status,
//! the top-level JSON key names and counts. Playlist titles and ids stay out of the trace.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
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

const USER_AGENT: &str = "HuaBridge/0.1 (unofficial Pocket Casts client)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Largest provider response body read into memory.
///
/// One podcast's full feed or the protobuf playlist list is well under this; the cap stops an
/// endless or hostile stream from growing the app's memory without bound.
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// Sync API protocol version sent in the protobuf playlist request (`UserPlaylistListRequest.v`).
///
/// Source: `Automattic/pocket-casts-android` `SyncService.kt` builds
/// `UserPlaylistListRequest(v = "2", m = <model>)`. The value is unconfirmed against the live
/// service; see `examples/pocketcasts-probe.rs` for the read-only way to check it.
pub const SYNC_API_VERSION: &str = "2";
/// Sync API client model sent in `UserPlaylistListRequest.m`.
///
/// Android sends its build model (for example `Pixel 9`). The service uses it only for diagnostics,
/// so a stable desktop label is enough; this value needs live confirmation together with
/// [`SYNC_API_VERSION`].
pub const SYNC_API_MODEL: &str = "huabridge-desktop";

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
    /// The response body was larger than this app reads into memory.
    #[error("Pocket Casts returned a larger response than this app accepts.")]
    TooLarge,
    /// The response had no token where one is required.
    #[error("Pocket Casts returned no session token.")]
    NoToken,
}

/// One Pocket Casts playlist before its episodes are resolved.
///
/// Built from either the JSON `FilterListResponse` or the protobuf `PlaylistSyncResponse`; the
/// protobuf shape adds the manual playlist's episode entries. Field semantics follow
/// `automattic/pocket-casts-android` (`PlaylistSyncResponse` in `sync_api.proto`,
/// `SmartRules.kt` for the smart filters).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Playlist {
    /// Playlist UUID.
    pub id: String,
    /// Playlist title.
    pub title: String,
    /// Android's `is_deleted`: the account removed this playlist.
    pub is_deleted: bool,
    /// Manual playlist (true) or smart filter (false).
    pub manual: bool,
    /// `audioVideo`: 0 all, 1 audio, 2 video.
    pub audio_video: i64,
    /// Smart rule: only episodes not downloaded on the phone.
    pub not_downloaded: bool,
    /// Smart rule: only downloaded episodes.
    pub downloaded: bool,
    /// Smart rule: only episodes currently downloading.
    pub downloading: bool,
    /// Smart rule: only finished episodes.
    pub finished: bool,
    /// Smart rule: only partially played episodes.
    pub partially_played: bool,
    /// Smart rule: only unplayed episodes.
    pub unplayed: bool,
    /// Smart rule: only starred episodes.
    pub starred: bool,
    /// Drag order of the playlist in the account's sidebar.
    pub sort_position: i64,
    /// Episode sort: 0 newest first, 1 oldest first, 2 shortest, 3 longest.
    pub sort_type: i64,
    /// Cover/icon id chosen in the app.
    pub icon_id: i64,
    /// Smart rule: every subscribed podcast rather than [`Self::podcast_uuids`].
    pub all_podcasts: bool,
    /// Smart rule: release window in hours; 0 means any.
    pub filter_hours: i64,
    /// Podcast UUIDs the smart rule applies to.
    pub podcast_uuids: Vec<String>,
    /// Manual playlist episode UUIDs from the JSON response.
    pub episode_uuids: Vec<String>,
    /// Smart rule: enable the duration bounds.
    pub filter_duration: bool,
    /// Smart rule: lower duration bound in minutes; 0 means none.
    pub longer_than: i64,
    /// Smart rule: upper duration bound in minutes; 0 means none.
    pub shorter_than: i64,
    /// Smart rule: include archived episodes.
    pub show_archived: bool,
    /// Manual drag order of the episode UUIDs.
    pub episode_order: Vec<String>,
    /// Manual playlist entries from the protobuf response.
    pub episodes: Vec<PlaylistEpisode>,
}

/// One manual playlist entry from `SyncPlaylistEpisode`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaylistEpisode {
    /// Episode UUID.
    pub episode: String,
    /// Podcast UUID.
    pub podcast: String,
    /// Unix timestamp the episode was added, when present.
    pub added: Option<i64>,
    /// Publication Unix timestamp, when present.
    pub published: Option<i64>,
    /// Episode title from the playlist entry.
    pub title: Option<String>,
    /// Publisher enclosure URL from the playlist entry.
    pub url: Option<String>,
    /// Podcast slug.
    pub podcast_slug: Option<String>,
    /// Episode slug.
    pub episode_slug: Option<String>,
}

impl Playlist {
    /// `manual` or `smart`, the value the UI badge shows.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        if self.manual { "manual" } else { "smart" }
    }

    /// The episode count known without evaluating a smart filter.
    #[must_use]
    pub fn episode_count(&self) -> Option<u64> {
        if !self.manual {
            return None;
        }
        let count = if self.episodes.is_empty() {
            self.episode_uuids.len()
        } else {
            self.episodes.len()
        };
        Some(u64::try_from(count).unwrap_or(u64::MAX))
    }

    /// True when a smart playlist has a phone-local download rule this app cannot evaluate.
    #[must_use]
    pub fn ignored_download_rules(&self) -> bool {
        !self.manual && (self.not_downloaded || self.downloaded || self.downloading)
    }

    /// True when a manual playlist still has no episode entries after both parsers ran.
    #[must_use]
    fn lacks_manual_episodes(&self) -> bool {
        self.manual && self.episodes.is_empty() && self.episode_uuids.is_empty()
    }
}

/// One episode's playing state from `POST /user/podcast/episodes`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpisodeState {
    /// Episode UUID.
    pub uuid: String,
    /// Duration in seconds, when reported.
    pub duration: Option<u64>,
    /// Android `playingStatus`: 1 unplayed, 2 in progress, 3 played.
    pub playing_status: i64,
    /// Played position in seconds, when reported.
    pub played_up_to: Option<u64>,
    /// Android `isDeleted`: the episode is archived.
    pub archived: bool,
    /// The episode is starred.
    pub starred: bool,
}

/// A show's public feed, with each episode's `file_type` kept for the audio/video filter.
#[derive(Debug, Clone, Default)]
pub struct PodcastFeed {
    /// The episodes as provider rows.
    pub items: Vec<ProviderItem>,
    /// Episode UUID to lower-case MIME type, when the feed named one.
    pub file_types: HashMap<String, String>,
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
                    podcast_id: None,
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
        Ok(self.podcast_feed(podcast_id).await?.items)
    }

    /// One podcast's public feed plus each episode's MIME type.
    ///
    /// Same request as [`Self::podcast_episodes`]; the MIME map is what the smart playlist's
    /// `audioVideo` rule consults.
    ///
    /// # Errors
    ///
    /// [`PocketCastsError::Http`] for a non-success status (including 404), or a transport/JSON
    /// error.
    pub async fn podcast_feed(&self, podcast_id: &str) -> Result<PodcastFeed, PocketCastsError> {
        let endpoint = format!("/podcast/full/{}", safe_segment(podcast_id));
        let url = format!("{}{endpoint}", self.podcast_base);
        let value = self.get_public(&url, &endpoint).await?;
        trace_response(&endpoint, 200, &value);
        let Some(podcast) = value.get("podcast") else {
            return Err(PocketCastsError::Json);
        };
        let show = text(podcast, &["title"]).unwrap_or_default();
        let show_uuid = text(podcast, &["uuid"]).unwrap_or_else(|| podcast_id.to_owned());
        let mut feed = PodcastFeed::default();
        for raw in objects(podcast.get("episodes")) {
            let Some(mut item) = episode_item(&raw, Some(&show)) else {
                continue;
            };
            if let Some(file_type) = text(&raw, &["fileType", "file_type"]) {
                feed.file_types
                    .insert(item.id.clone(), file_type.to_ascii_lowercase());
            }
            if item.image_url.is_none() {
                item.image_url = artwork_url(Some(&show_uuid));
            }
            // The public feed is authoritative for which show the episode belongs to.
            item.podcast_id = Some(show_uuid.clone());
            feed.items.push(item);
        }
        Ok(feed)
    }

    /// The account's manual and smart playlists.
    ///
    /// The JSON endpoint answers `playlists[]` but not a manual playlist's episodes, so a manual
    /// playlist with no `episodeUuids` triggers the protobuf request on the same path. The
    /// protobuf body follows `UserPlaylistListRequest{1:string v, 2:string m}` from
    /// `automattic/pocket-casts-android`; the response is `UserPlaylistListResponse` with a
    /// repeated `PlaylistSyncResponse playlists = 1`.
    ///
    /// # Errors
    ///
    /// A [`PocketCastsError`] for an HTTP, transport or parse failure, including a malformed
    /// protobuf response when the fallback was needed.
    pub async fn playlists(&self, token: &str) -> Result<Vec<Playlist>, PocketCastsError> {
        let value = self
            .request(
                reqwest::Method::POST,
                "/user/playlist/list",
                Some(token),
                Some(&serde_json::json!({ "v": 1 })),
            )
            .await?;
        trace_response("/user/playlist/list", 200, &value);
        let mut playlists = parse_playlists_json(&value);
        if playlists.iter().any(Playlist::lacks_manual_episodes) {
            let body = encode_playlist_list_request(SYNC_API_VERSION, SYNC_API_MODEL);
            let bytes = self
                .request_raw(
                    reqwest::Method::POST,
                    "/user/playlist/list",
                    Some(token),
                    "application/octet-stream",
                    body,
                )
                .await?;
            playlists = parse_playlists_protobuf(&bytes)?;
            if trace_enabled() {
                tracing::debug!(
                    target: "huabridge_desktop_lib::providers",
                    endpoint = "/user/playlist/list",
                    status = 200_u16,
                    playlists = playlists.len(),
                    "playlist protobuf fallback"
                );
            }
        }
        Ok(playlists)
    }

    /// The playing state of one podcast's episodes.
    ///
    /// # Errors
    ///
    /// A [`PocketCastsError`] for an HTTP, transport or parse failure.
    pub async fn episode_states(
        &self,
        token: &str,
        podcast_uuid: &str,
    ) -> Result<Vec<EpisodeState>, PocketCastsError> {
        let value = self
            .request(
                reqwest::Method::POST,
                "/user/podcast/episodes",
                Some(token),
                Some(&serde_json::json!({ "uuid": podcast_uuid })),
            )
            .await?;
        trace_response("/user/podcast/episodes", 200, &value);
        Ok(parse_episode_states(&value))
    }

    /// Archives or restores episodes through `POST /sync/update_episodes_archive`.
    ///
    /// # Errors
    ///
    /// A [`PocketCastsError`] for an HTTP, transport or parse failure.
    pub async fn archive_episodes(
        &self,
        token: &str,
        items: &[(String, String)],
        archive: bool,
    ) -> Result<(), PocketCastsError> {
        let body = archive_request_body(items, archive);
        self.request(
            reqwest::Method::POST,
            "/sync/update_episodes_archive",
            Some(token),
            Some(&body),
        )
        .await?;
        trace_network("/sync/update_episodes_archive", 200);
        Ok(())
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
        let body = read_body_capped(response).await?;
        let value = serde_json::from_slice(&body).map_err(|_| PocketCastsError::Json)?;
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
        let body = read_body_capped(response).await?;
        let value = serde_json::from_slice(&body).map_err(|_| PocketCastsError::Json)?;
        trace_network(endpoint, status);
        Ok(value)
    }

    /// One authenticated request whose success body is bytes, not JSON.
    async fn request_raw(
        &self,
        method: reqwest::Method,
        endpoint: &str,
        token: Option<&str>,
        content_type: &str,
        body: Vec<u8>,
    ) -> Result<Vec<u8>, PocketCastsError> {
        let mut request = self
            .http
            .request(method, format!("{}{endpoint}", self.api_base))
            .header("Content-Type", content_type)
            .body(body);
        if let Some(token) = token {
            request = request.bearer_auth(token);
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
        let bytes = read_body_capped(response).await?;
        trace_network(endpoint, status);
        Ok(bytes)
    }
}

/// Reads a response body into memory, aborting as soon as it would exceed
/// [`MAX_RESPONSE_BYTES`].
///
/// The `Content-Length` is checked first, then every chunk is counted before it is appended, so a
/// publisher that lies about (or omits) the length still cannot stream without bound.
async fn read_body_capped(mut response: reqwest::Response) -> Result<Vec<u8>, PocketCastsError> {
    if let Some(length) = response.content_length()
        && length > MAX_RESPONSE_BYTES as u64
    {
        return Err(PocketCastsError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| PocketCastsError::Network)?
    {
        if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(PocketCastsError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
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
        podcast_id: episode_podcast_uuid(value),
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

/// The podcast a raw episode belongs to, in every endpoint's shape.
///
/// New releases names the show in `podcastUuid`/`podcast_uuid`, and some responses nest a
/// `podcast` object. Up Next instead puts a bare `podcast` string on each queue entry: the episode
/// sync shape in `Automattic/pocket-casts-android` (`UpNextSyncResponse.Episode`) and Music
/// Assistant's `_get_special_folder_episodes` both read that field. The string is accepted only
/// when it is a canonical UUID, so a slug, title or URL in that slot can never become artwork or
/// an archive id. A row without a usable show id keeps `image_url: None` and the tab-icon fallback.
fn episode_podcast_uuid(value: &Value) -> Option<String> {
    // Prefer any named field that is a real UUID; a malformed first alias must not hide a valid
    // later one. With no valid UUID, keep the first named value for the archive id, exactly as
    // before, but never adopt the bare queue string unless it validated.
    let named = [
        text(value, &["podcastUuid"]),
        text(value, &["podcast_uuid"]),
        value
            .get("podcast")
            .and_then(|podcast| text(podcast, &["uuid"])),
    ];
    let mut fallback = None;
    for candidate in named.into_iter().flatten() {
        if is_podcast_uuid(&candidate) {
            return Some(candidate);
        }
        fallback.get_or_insert(candidate);
    }
    if let Some(queue_uuid) = text(value, &["podcast"]).filter(|uuid| is_podcast_uuid(uuid)) {
        return Some(queue_uuid);
    }
    fallback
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

/* --------------------------------------------------------------- playlists */

/// Parses the JSON `FilterListResponse` into playlists, skipping deleted ones.
///
/// Every field is optional; an entry without a UUID is skipped rather than failing the list.
#[must_use]
pub fn parse_playlists_json(value: &Value) -> Vec<Playlist> {
    objects(value.get("playlists"))
        .into_iter()
        .filter_map(playlist_from_json)
        .collect()
}

fn playlist_from_json(value: Value) -> Option<Playlist> {
    let id = text(&value, &["uuid"])?;
    if boolean(value.get("isDeleted")).unwrap_or(false) {
        return None;
    }
    let mut playlist = Playlist {
        id,
        title: text(&value, &["title"]).unwrap_or_else(|| "Untitled playlist".to_owned()),
        is_deleted: false,
        manual: boolean(value.get("manual")).unwrap_or(false),
        audio_video: integer(value.get("audioVideo")).unwrap_or(0),
        not_downloaded: boolean(value.get("notDownloaded")).unwrap_or(false),
        downloaded: boolean(value.get("downloaded")).unwrap_or(false),
        downloading: boolean(value.get("downloading")).unwrap_or(false),
        finished: boolean(value.get("finished")).unwrap_or(false),
        partially_played: boolean(value.get("partiallyPlayed")).unwrap_or(false),
        unplayed: boolean(value.get("unplayed")).unwrap_or(false),
        starred: boolean(value.get("starred")).unwrap_or(false),
        sort_position: integer(value.get("sortPosition")).unwrap_or(0),
        sort_type: integer(value.get("sortType")).unwrap_or(0),
        icon_id: integer(value.get("iconId")).unwrap_or(0),
        all_podcasts: boolean(value.get("allPodcasts")).unwrap_or(false),
        filter_hours: integer(value.get("filterHours")).unwrap_or(0),
        podcast_uuids: uuid_list(value.get("podcastUuids")),
        episode_uuids: uuid_list(value.get("episodeUuids")),
        filter_duration: boolean(value.get("filterDuration")).unwrap_or(false),
        longer_than: integer(value.get("longerThan")).unwrap_or(0),
        shorter_than: integer(value.get("shorterThan")).unwrap_or(0),
        show_archived: boolean(value.get("showArchived")).unwrap_or(false),
        episode_order: uuid_list(value.get("episodeOrder")),
        episodes: Vec::new(),
    };
    playlist.episodes = objects(value.get("episodes"))
        .into_iter()
        .filter_map(|entry| {
            let episode = text(&entry, &["uuid", "episode"])?;
            Some(PlaylistEpisode {
                episode,
                podcast: text(&entry, &["podcast", "podcastUuid"]).unwrap_or_default(),
                added: integer(entry.get("added")).or_else(|| integer(entry.get("addedAt"))),
                published: integer(entry.get("published")),
                title: text(&entry, &["title"]),
                url: text(&entry, &["url"]),
                podcast_slug: text(&entry, &["podcastSlug", "podcast_slug"]),
                episode_slug: text(&entry, &["episodeSlug", "episode_slug"]),
            })
        })
        .collect();
    Some(playlist)
}

/// Parses a `UserPlaylistListResponse` protobuf body.
///
/// Unknown fields and wire types are skipped, and deleted playlists are dropped. A malformed
/// message is [`PocketCastsError::Json`].
///
/// # Errors
///
/// [`PocketCastsError::Json`] when the bytes are not a decodable protobuf message.
pub fn parse_playlists_protobuf(bytes: &[u8]) -> Result<Vec<Playlist>, PocketCastsError> {
    let mut reader = pb::Reader::new(bytes);
    let mut playlists = Vec::new();
    while let Some((field, wire)) = reader.field() {
        if field == 1 && wire == pb::WIRE_LENGTH_DELIMITED {
            let message = reader.length_delimited().ok_or(PocketCastsError::Json)?;
            if let Some(playlist) = decode_playlist(message)?
                && !playlist.is_deleted
            {
                playlists.push(playlist);
            }
        } else {
            reader.skip(wire).ok_or(PocketCastsError::Json)?;
        }
    }
    Ok(playlists)
}

fn decode_playlist(bytes: &[u8]) -> Result<Option<Playlist>, PocketCastsError> {
    let mut reader = pb::Reader::new(bytes);
    let mut playlist = Playlist::default();
    let mut has_id = false;
    while let Some((field, wire)) = reader.field() {
        match field {
            1 if wire == pb::WIRE_LENGTH_DELIMITED => {
                playlist.id = reader.string().ok_or(PocketCastsError::Json)?;
                has_id = !playlist.id.is_empty();
            }
            2 => playlist.is_deleted = decode_bool(&mut reader, wire)?,
            3 if wire == pb::WIRE_LENGTH_DELIMITED => {
                playlist.title = reader.string().ok_or(PocketCastsError::Json)?;
            }
            4 => playlist.audio_video = decode_int32(&mut reader, wire)?,
            5 => playlist.not_downloaded = decode_bool(&mut reader, wire)?,
            6 => playlist.downloaded = decode_bool(&mut reader, wire)?,
            8 => playlist.finished = decode_bool(&mut reader, wire)?,
            9 => playlist.partially_played = decode_bool(&mut reader, wire)?,
            10 => playlist.unplayed = decode_bool(&mut reader, wire)?,
            11 => playlist.starred = decode_bool(&mut reader, wire)?,
            12 => playlist.manual = decode_bool(&mut reader, wire)?,
            13 => playlist.sort_position = decode_int32(&mut reader, wire)?,
            14 => playlist.sort_type = decode_int32(&mut reader, wire)?,
            15 => playlist.icon_id = decode_int32(&mut reader, wire)?,
            16 => playlist.all_podcasts = decode_bool(&mut reader, wire)?,
            17 => playlist.filter_hours = decode_int32(&mut reader, wire)?,
            18 if wire == pb::WIRE_LENGTH_DELIMITED => {
                playlist.podcast_uuids =
                    split_uuids(&reader.string().ok_or(PocketCastsError::Json)?);
            }
            21 => playlist.filter_duration = decode_bool(&mut reader, wire)?,
            22 => playlist.longer_than = decode_int32(&mut reader, wire)?,
            23 => playlist.shorter_than = decode_int32(&mut reader, wire)?,
            24 if wire == pb::WIRE_LENGTH_DELIMITED => {
                let order = reader.string().ok_or(PocketCastsError::Json)?;
                if !order.trim().is_empty() {
                    playlist.episode_order.push(order);
                }
            }
            25 if wire == pb::WIRE_LENGTH_DELIMITED => {
                let message = reader.length_delimited().ok_or(PocketCastsError::Json)?;
                if let Some(episode) = decode_playlist_episode(message)? {
                    playlist.episodes.push(episode);
                }
            }
            26 => playlist.show_archived = decode_bool(&mut reader, wire)?,
            _ => reader.skip(wire).ok_or(PocketCastsError::Json)?,
        }
    }
    Ok(has_id.then_some(playlist))
}

fn decode_playlist_episode(bytes: &[u8]) -> Result<Option<PlaylistEpisode>, PocketCastsError> {
    let mut reader = pb::Reader::new(bytes);
    let mut episode = PlaylistEpisode::default();
    let mut has_id = false;
    while let Some((field, wire)) = reader.field() {
        match field {
            1 if wire == pb::WIRE_LENGTH_DELIMITED => {
                episode.episode = reader.string().ok_or(PocketCastsError::Json)?;
                has_id = !episode.episode.is_empty();
            }
            2 if wire == pb::WIRE_LENGTH_DELIMITED => {
                episode.podcast = reader.string().ok_or(PocketCastsError::Json)?;
            }
            3 => episode.added = decode_int64(&mut reader, wire)?,
            4 if wire == pb::WIRE_LENGTH_DELIMITED => {
                let message = reader.length_delimited().ok_or(PocketCastsError::Json)?;
                episode.published = decode_timestamp(message)?;
            }
            5 => {
                episode.title = decode_string_wrapper(&mut reader, wire)?;
            }
            6 => {
                episode.url = decode_string_wrapper(&mut reader, wire)?;
            }
            7 if wire == pb::WIRE_LENGTH_DELIMITED => {
                episode.podcast_slug = Some(reader.string().ok_or(PocketCastsError::Json)?);
            }
            8 if wire == pb::WIRE_LENGTH_DELIMITED => {
                episode.episode_slug = Some(reader.string().ok_or(PocketCastsError::Json)?);
            }
            _ => reader.skip(wire).ok_or(PocketCastsError::Json)?,
        }
    }
    Ok(has_id.then_some(episode))
}

/// Reads a protobuf wrapper (`{1: value}`) or a bare scalar, tolerating both encodings.
fn decode_int32(reader: &mut pb::Reader<'_>, wire: u8) -> Result<i64, PocketCastsError> {
    match wire {
        pb::WIRE_VARINT => {
            Ok(i64::try_from(reader.varint().ok_or(PocketCastsError::Json)?).unwrap_or(0))
        }
        pb::WIRE_LENGTH_DELIMITED => {
            let message = reader.length_delimited().ok_or(PocketCastsError::Json)?;
            let mut inner = pb::Reader::new(message);
            match inner.field() {
                Some((1, pb::WIRE_VARINT)) => {
                    Ok(i64::try_from(inner.varint().ok_or(PocketCastsError::Json)?).unwrap_or(0))
                }
                None => Ok(0),
                Some((_, wire)) => {
                    inner.skip(wire).ok_or(PocketCastsError::Json)?;
                    Ok(0)
                }
            }
        }
        _ => Err(PocketCastsError::Json),
    }
}

/// Reads a protobuf `BoolValue` (`{1: bool}`) or a bare varint.
fn decode_bool(reader: &mut pb::Reader<'_>, wire: u8) -> Result<bool, PocketCastsError> {
    match wire {
        pb::WIRE_VARINT => Ok(reader.varint().ok_or(PocketCastsError::Json)? != 0),
        pb::WIRE_LENGTH_DELIMITED => {
            let message = reader.length_delimited().ok_or(PocketCastsError::Json)?;
            let mut inner = pb::Reader::new(message);
            match inner.field() {
                Some((1, pb::WIRE_VARINT)) => {
                    Ok(inner.varint().ok_or(PocketCastsError::Json)? != 0)
                }
                None => Ok(false),
                Some((_, wire)) => {
                    inner.skip(wire).ok_or(PocketCastsError::Json)?;
                    Ok(false)
                }
            }
        }
        _ => Err(PocketCastsError::Json),
    }
}

/// Reads a protobuf `Int64Value` (`{1: int64}`) or a bare varint.
fn decode_int64(reader: &mut pb::Reader<'_>, wire: u8) -> Result<Option<i64>, PocketCastsError> {
    match wire {
        pb::WIRE_VARINT => Ok(Some(
            i64::try_from(reader.varint().ok_or(PocketCastsError::Json)?).unwrap_or(i64::MAX),
        )),
        pb::WIRE_LENGTH_DELIMITED => {
            let message = reader.length_delimited().ok_or(PocketCastsError::Json)?;
            let mut inner = pb::Reader::new(message);
            match inner.field() {
                Some((1, pb::WIRE_VARINT)) => Ok(Some(
                    i64::try_from(inner.varint().ok_or(PocketCastsError::Json)?)
                        .unwrap_or(i64::MAX),
                )),
                None => Ok(None),
                Some((_, wire)) => {
                    inner.skip(wire).ok_or(PocketCastsError::Json)?;
                    Ok(None)
                }
            }
        }
        _ => Err(PocketCastsError::Json),
    }
}

/// Reads a protobuf `StringValue` (`{1: string}`) or a bare length-delimited string.
fn decode_string_wrapper(
    reader: &mut pb::Reader<'_>,
    wire: u8,
) -> Result<Option<String>, PocketCastsError> {
    if wire != pb::WIRE_LENGTH_DELIMITED {
        return Err(PocketCastsError::Json);
    }
    let message = reader.length_delimited().ok_or(PocketCastsError::Json)?;
    let mut inner = pb::Reader::new(message);
    match inner.field() {
        Some((1, pb::WIRE_LENGTH_DELIMITED)) => {
            Ok(Some(inner.string().ok_or(PocketCastsError::Json)?))
        }
        None => Ok(None),
        Some((_, wire)) => {
            inner.skip(wire).ok_or(PocketCastsError::Json)?;
            Ok(None)
        }
    }
}

/// A `google.protobuf.Timestamp`'s seconds field, as a Unix instant.
fn decode_timestamp(bytes: &[u8]) -> Result<Option<i64>, PocketCastsError> {
    let mut reader = pb::Reader::new(bytes);
    let mut seconds = None;
    while let Some((field, wire)) = reader.field() {
        if field == 1 && wire == pb::WIRE_VARINT {
            seconds = Some(
                i64::try_from(reader.varint().ok_or(PocketCastsError::Json)?).unwrap_or(i64::MAX),
            );
        } else {
            reader.skip(wire).ok_or(PocketCastsError::Json)?;
        }
    }
    Ok(seconds)
}

/// The protobuf request body for `POST /user/playlist/list`.
#[must_use]
pub fn encode_playlist_list_request(version: &str, model: &str) -> Vec<u8> {
    let mut body = Vec::new();
    pb::write_string(&mut body, 1, version);
    pb::write_string(&mut body, 2, model);
    body
}

/// The JSON body of `POST /sync/update_episodes_archive`.
#[must_use]
pub fn archive_request_body(items: &[(String, String)], archive: bool) -> Value {
    let episodes: Vec<Value> = items
        .iter()
        .map(|(episode, podcast)| serde_json::json!({ "uuid": episode, "podcast": podcast }))
        .collect();
    serde_json::json!({ "episodes": episodes, "archive": archive })
}

/// Parses `POST /user/podcast/episodes` into playing states.
#[must_use]
pub fn parse_episode_states(value: &Value) -> Vec<EpisodeState> {
    objects(value.get("episodes"))
        .into_iter()
        .filter_map(|value| {
            let uuid = text(&value, &["uuid"])?;
            Some(EpisodeState {
                uuid,
                duration: number(value.get("duration")),
                playing_status: integer(value.get("playingStatus"))
                    .or_else(|| integer(value.get("playing_status")))
                    .unwrap_or(1),
                played_up_to: number(value.get("playedUpTo"))
                    .or_else(|| number(value.get("played_up_to"))),
                archived: boolean(value.get("isDeleted"))
                    .or_else(|| boolean(value.get("is_deleted")))
                    .or_else(|| boolean(value.get("archived")))
                    .unwrap_or(false),
                starred: boolean(value.get("starred")).unwrap_or(false),
            })
        })
        .collect()
}

/// Whether the episode is a video, from the feed's MIME type or, failing that, its URL.
fn is_video(item: &ProviderItem, file_type: Option<&str>) -> bool {
    if let Some(file_type) = file_type {
        return file_type.trim().to_ascii_lowercase().starts_with("video/");
    }
    const VIDEO: [&str; 5] = ["mp4", "m4v", "mov", "webm", "mkv"];
    let path = item.url.split(['?', '#']).next().unwrap_or_default();
    path.rsplit_once('.')
        .map(|(_, extension)| VIDEO.contains(&extension.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Applies a smart playlist's rules to the account's episode state and public feeds.
///
/// Download flags are phone-local and deliberately ignored; [`Playlist::ignored_download_rules`]
/// lets the UI say so. Archived episodes are excluded unless `showArchived` is set.
#[must_use]
pub fn smart_playlist_items(
    playlist: &Playlist,
    subscriptions: &[ProviderItem],
    feeds: &HashMap<String, PodcastFeed>,
    states: &HashMap<String, Vec<EpisodeState>>,
    now: DateTime<Utc>,
) -> Vec<ProviderItem> {
    let mut podcast_ids: Vec<String> = if playlist.all_podcasts {
        subscriptions.iter().map(|show| show.id.clone()).collect()
    } else {
        playlist.podcast_uuids.clone()
    };
    podcast_ids.retain(|id| !id.trim().is_empty());
    podcast_ids.sort();
    podcast_ids.dedup();

    let statuses = allowed_statuses(playlist);
    let release_after =
        (playlist.filter_hours > 0).then(|| now - chrono::Duration::hours(playlist.filter_hours));
    let longer_than = (playlist.filter_duration && playlist.longer_than > 0)
        .then_some(playlist.longer_than.saturating_mul(60));
    let shorter_than = (playlist.filter_duration && playlist.shorter_than > 0)
        .then_some(playlist.shorter_than.saturating_mul(60));

    let mut items = Vec::new();
    for podcast_id in &podcast_ids {
        let feed = feeds.get(podcast_id);
        let by_id: HashMap<&str, &ProviderItem> = feed
            .map(|feed| {
                feed.items
                    .iter()
                    .map(|item| (item.id.as_str(), item))
                    .collect()
            })
            .unwrap_or_default();
        let Some(podcast_states) = states.get(podcast_id) else {
            continue;
        };
        for state in podcast_states {
            if state.archived && !playlist.show_archived {
                continue;
            }
            if !statuses.is_empty() && !statuses.contains(&state.playing_status) {
                continue;
            }
            if playlist.starred && !state.starred {
                continue;
            }
            let feed_item = by_id.get(state.uuid.as_str()).copied();
            let file_type = feed
                .and_then(|feed| feed.file_types.get(&state.uuid))
                .map(String::as_str);
            let mut item = match feed_item {
                Some(item) => item.clone(),
                None => ProviderItem {
                    id: state.uuid.clone(),
                    title: "Untitled episode".to_owned(),
                    artist: String::new(),
                    url: String::new(),
                    duration_seconds: None,
                    size_bytes: None,
                    format: None,
                    published_at: None,
                    image_url: artwork_url(Some(podcast_id)),
                    podcast_id: Some(podcast_id.clone()),
                },
            };
            if item.podcast_id.is_none() {
                item.podcast_id = Some(podcast_id.clone());
            }
            if item.duration_seconds.is_none() {
                item.duration_seconds = state.duration;
            }
            match playlist.audio_video {
                1 if is_video(&item, file_type) => continue,
                2 if !is_video(&item, file_type) => continue,
                _ => {}
            }
            if let Some(release_after) = release_after {
                let Some(published) = item.published_at.as_deref().and_then(parse_instant) else {
                    continue;
                };
                if published < release_after {
                    continue;
                }
            }
            if longer_than.is_some() || shorter_than.is_some() {
                let Some(duration) = item.duration_seconds else {
                    continue;
                };
                if longer_than.is_some_and(|bound| duration < u64::try_from(bound).unwrap_or(0)) {
                    continue;
                }
                if shorter_than
                    .is_some_and(|bound| duration > u64::try_from(bound).unwrap_or(u64::MAX))
                {
                    continue;
                }
            }
            items.push(item);
        }
    }
    sort_items(playlist.sort_type, &mut items);
    items
}

fn allowed_statuses(playlist: &Playlist) -> Vec<i64> {
    let mut statuses = Vec::new();
    if playlist.unplayed {
        statuses.push(1);
    }
    if playlist.partially_played {
        statuses.push(2);
    }
    if playlist.finished {
        statuses.push(3);
    }
    statuses
}

/// Resolves a manual playlist's entries to provider rows, using the public feeds only to fill
/// fields the playlist entry did not carry.
#[must_use]
pub fn manual_playlist_items(
    playlist: &Playlist,
    feeds: &HashMap<String, PodcastFeed>,
) -> Vec<ProviderItem> {
    let by_id: HashMap<&str, &ProviderItem> = feeds
        .values()
        .flat_map(|feed| feed.items.iter())
        .map(|item| (item.id.as_str(), item))
        .collect();
    let mut items = Vec::new();
    for entry in &playlist.episodes {
        let feed_item = by_id.get(entry.episode.as_str()).copied();
        let podcast_id = (!entry.podcast.is_empty())
            .then(|| entry.podcast.clone())
            .or_else(|| feed_item.and_then(|item| item.podcast_id.clone()));
        items.push(ProviderItem {
            id: entry.episode.clone(),
            title: entry
                .title
                .clone()
                .filter(|title| !title.trim().is_empty())
                .or_else(|| feed_item.map(|item| item.title.clone()))
                .unwrap_or_else(|| "Untitled episode".to_owned()),
            artist: feed_item
                .map(|item| item.artist.clone())
                .unwrap_or_default(),
            url: entry
                .url
                .clone()
                .filter(|url| !url.trim().is_empty())
                .or_else(|| feed_item.map(|item| item.url.clone()))
                .unwrap_or_default(),
            duration_seconds: feed_item.and_then(|item| item.duration_seconds),
            size_bytes: feed_item.and_then(|item| item.size_bytes),
            format: feed_item.and_then(|item| item.format.clone()),
            published_at: feed_item
                .and_then(|item| item.published_at.clone())
                .or_else(|| entry.published.and_then(instant_from_epoch)),
            image_url: feed_item
                .and_then(|item| item.image_url.clone())
                .or_else(|| artwork_url(podcast_id.as_deref())),
            podcast_id,
        });
    }
    if items.is_empty() && !playlist.episode_uuids.is_empty() {
        items = playlist
            .episode_uuids
            .iter()
            .filter_map(|id| by_id.get(id.as_str()).map(|item| (*item).clone()))
            .collect();
    }
    order_manual_items(playlist, &mut items);
    items
}

fn order_manual_items(playlist: &Playlist, items: &mut [ProviderItem]) {
    if playlist.episode_order.is_empty() {
        return;
    }
    let order: HashMap<&str, usize> = playlist
        .episode_order
        .iter()
        .enumerate()
        .map(|(index, id)| (id.as_str(), index))
        .collect();
    items.sort_by_key(|item| order.get(item.id.as_str()).copied().unwrap_or(usize::MAX));
}

fn sort_items(sort_type: i64, items: &mut [ProviderItem]) {
    match sort_type {
        1 => items.sort_by_key(|item| {
            item.published_at
                .as_deref()
                .and_then(parse_instant)
                .map_or(i64::MAX, |instant| instant.timestamp())
        }),
        2 => items.sort_by_key(|item| item.duration_seconds.unwrap_or(u64::MAX)),
        3 => items.sort_by_key(|item| std::cmp::Reverse(item.duration_seconds.unwrap_or(0))),
        _ => items.sort_by_key(|item| {
            std::cmp::Reverse(
                item.published_at
                    .as_deref()
                    .and_then(parse_instant)
                    .map_or(i64::MIN, |instant| instant.timestamp()),
            )
        }),
    }
}

fn parse_instant(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|instant| instant.with_timezone(&Utc))
}

fn instant_from_epoch(seconds: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(seconds, 0).map(|instant| instant.to_rfc3339())
}

fn split_uuids(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn uuid_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(values)) => values
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(Value::String(value)) => split_uuids(value),
        _ => Vec::new(),
    }
}

fn integer(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite())
                .map(|value| value as i64)
        }),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn boolean(value: Option<&Value>) -> Option<bool> {
    match value? {
        Value::Bool(value) => Some(*value),
        Value::Number(number) => number.as_i64().map(|value| value != 0),
        Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Minimal protobuf reader/writer, enough for `sync_api.proto`'s playlist messages.
mod pb {
    pub const WIRE_VARINT: u8 = 0;
    pub const WIRE_FIXED64: u8 = 1;
    pub const WIRE_LENGTH_DELIMITED: u8 = 2;
    pub const WIRE_FIXED32: u8 = 5;

    pub struct Reader<'a> {
        bytes: &'a [u8],
        position: usize,
    }

    impl<'a> Reader<'a> {
        pub fn new(bytes: &'a [u8]) -> Self {
            Self { bytes, position: 0 }
        }

        pub fn field(&mut self) -> Option<(u64, u8)> {
            let tag = self.varint()?;
            let field = tag >> 3;
            let wire = u8::try_from(tag & 0x7).ok()?;
            (field != 0).then_some((field, wire))
        }

        pub fn varint(&mut self) -> Option<u64> {
            let mut value = 0_u64;
            for shift in (0..64).step_by(7) {
                let byte = *self.bytes.get(self.position)?;
                self.position += 1;
                value |= u64::from(byte & 0x7f) << shift;
                if byte & 0x80 == 0 {
                    return Some(value);
                }
            }
            None
        }

        pub fn length_delimited(&mut self) -> Option<&'a [u8]> {
            let length = usize::try_from(self.varint()?).ok()?;
            let end = self.position.checked_add(length)?;
            let slice = self.bytes.get(self.position..end)?;
            self.position = end;
            Some(slice)
        }

        pub fn string(&mut self) -> Option<String> {
            String::from_utf8(self.length_delimited()?.to_vec()).ok()
        }

        pub fn skip(&mut self, wire: u8) -> Option<()> {
            match wire {
                WIRE_VARINT => {
                    self.varint()?;
                }
                WIRE_FIXED64 => {
                    self.position = self.position.checked_add(8)?;
                    self.bytes.get(self.position - 8..self.position)?;
                }
                WIRE_LENGTH_DELIMITED => {
                    self.length_delimited()?;
                }
                WIRE_FIXED32 => {
                    self.position = self.position.checked_add(4)?;
                    self.bytes.get(self.position - 4..self.position)?;
                }
                _ => return None,
            }
            Some(())
        }
    }

    pub fn write_string(out: &mut Vec<u8>, field: u64, value: &str) {
        write_varint(out, (field << 3) | u64::from(WIRE_LENGTH_DELIMITED));
        write_varint(out, u64::try_from(value.len()).unwrap_or(u64::MAX));
        out.extend_from_slice(value.as_bytes());
    }

    pub fn write_varint(out: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            out.push(u8::try_from(value & 0x7f).unwrap_or(0) | 0x80);
            value >>= 7;
        }
        out.push(u8::try_from(value).unwrap_or(0));
    }
}

fn trace_enabled() -> bool {
    huabridge_proto::trace::enabled()
}

/// Logs a request outcome: endpoint, status and top-level key names only.
fn trace_network(endpoint: &str, status: u16) {
    if trace_enabled() {
        tracing::debug!(
            target: "huabridge_desktop_lib::providers",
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
        target: "huabridge_desktop_lib::providers",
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
    fn an_episode_uses_its_podcast_uuid_in_every_shape() {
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
            serde_json::json!({
                "uuid": "ep-1",
                "title": "Up Next queue",
                "podcast": show,
            }),
        ] {
            let item = episode_item(&value, None).expect("item");
            assert_eq!(
                item.image_url, expected,
                "the show cover must not depend on the endpoint's spelling: {value}"
            );
            assert_eq!(item.podcast_id.as_deref(), Some(show));
        }

        let invalid = serde_json::json!({
            "uuid": "ep-1",
            "title": "Bad host input",
            "podcastUuid": "https://evil.example/cover.jpg",
        });
        assert_eq!(episode_item(&invalid, None).expect("item").image_url, None);
    }

    #[test]
    fn a_queue_podcast_field_must_be_a_uuid_but_a_valid_alias_still_wins() {
        let show = "11111111-1111-4111-8111-111111111111";
        for podcast in [
            serde_json::json!("Example Show"),
            serde_json::json!("11111111-1111-4111-8111-11111111111"),
            serde_json::json!("https://evil.example/cover.jpg"),
            serde_json::json!("../../11111111-1111-4111-8111-111111111111"),
            serde_json::json!(null),
        ] {
            let value = serde_json::json!({
                "uuid": "ep-1",
                "title": "Unproven show id",
                "podcast": podcast,
            });
            let item = episode_item(&value, None).expect("item");
            assert_eq!(item.image_url, None, "refused artwork for {value}");
            assert_eq!(item.podcast_id, None, "refused archive id for {value}");
        }

        let fallback = serde_json::json!({
            "uuid": "ep-1",
            "title": "Valid alias",
            "podcast": "not-a-uuid",
            "podcastUuid": show,
        });
        let item = episode_item(&fallback, None).expect("item");
        assert_eq!(item.image_url, artwork_url(Some(show)));
        assert_eq!(item.podcast_id.as_deref(), Some(show));

        let later_alias = serde_json::json!({
            "uuid": "ep-1",
            "title": "Later valid alias",
            "podcastUuid": "not-a-uuid",
            "podcast_uuid": show,
        });
        let item = episode_item(&later_alias, None).expect("item");
        assert_eq!(item.image_url, artwork_url(Some(show)));
        assert_eq!(item.podcast_id.as_deref(), Some(show));

        let nested = serde_json::json!({
            "uuid": "ep-1",
            "title": "Nested object",
            "podcast": { "uuid": show, "title": "Example Show" },
        });
        let item = episode_item(&nested, None).expect("item");
        assert_eq!(item.image_url, artwork_url(Some(show)));
        assert_eq!(item.podcast_id.as_deref(), Some(show));
    }

    #[test]
    fn the_up_next_queue_shape_matches_new_releases_cover_and_keeps_queue_order() {
        let show = "11111111-1111-4111-8111-111111111111";
        let episode = |uuid: &str, title: &str, extra: Value| {
            let mut value = serde_json::json!({
                "uuid": uuid,
                "title": title,
                "url": format!("https://publisher.example/{uuid}.mp3"),
            });
            if let Value::Object(fields) = extra {
                for (key, field) in fields {
                    value[key] = field;
                }
            }
            value
        };
        let new_releases = serde_json::json!({
            "episodes": [
                episode(
                    "ep-1",
                    "The same episode",
                    serde_json::json!({
                        "podcastUuid": show,
                        "podcastTitle": "Example Show",
                        "duration": 60,
                    }),
                ),
                episode(
                    "ep-2",
                    "Another episode",
                    serde_json::json!({
                        "podcastUuid": show,
                        "podcastTitle": "Example Show",
                    }),
                ),
            ]
        });
        // The real queue shape: an ordered array whose show reference is the `podcast` string.
        let up_next = serde_json::json!({
            "episodes": [
                episode("ep-1", "The same episode", serde_json::json!({
                    "podcast": show,
                    "published": "2026-11-20T10:00:00Z",
                })),
                episode("ep-2", "Another episode", serde_json::json!({
                    "podcast": show,
                })),
            ]
        });

        let releases = episodes(new_releases.get("episodes"));
        let queue = episodes(up_next.get("episodes"));
        assert_eq!(
            queue
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["ep-1", "ep-2"],
            "queue order is the response order"
        );
        assert_eq!(queue.len(), releases.len());
        for (queued, released) in queue.iter().zip(&releases) {
            assert_eq!(queued.id, released.id);
            assert_eq!(queued.title, released.title);
            assert_eq!(queued.url, released.url);
            assert_eq!(queued.image_url, released.image_url);
            assert_eq!(queued.podcast_id.as_deref(), Some(show));
            assert_eq!(queued.image_url, artwork_url(Some(show)));
        }
    }

    #[test]
    fn the_up_next_queue_map_shape_keeps_ids_and_reads_the_podcast_string() {
        let show = "11111111-1111-4111-8111-111111111111";
        let value = serde_json::json!({
            "episodes": {
                "ep-1": {
                    "title": "One",
                    "url": "https://publisher.example/ep-1.mp3",
                    "podcast": show,
                },
                "ep-2": {
                    "uuid": "ep-2",
                    "title": "Two",
                    "url": "https://publisher.example/ep-2.mp3",
                    "podcast": show,
                }
            }
        });
        let items = episodes(value.get("episodes"));
        assert_eq!(items.len(), 2);
        let first = items.iter().find(|item| item.id == "ep-1").expect("ep-1");
        let second = items.iter().find(|item| item.id == "ep-2").expect("ep-2");
        assert_eq!(first.title, "One");
        assert_eq!(second.title, "Two");
        for item in [first, second] {
            assert_eq!(
                item.url,
                format!("https://publisher.example/{}.mp3", item.id)
            );
            assert_eq!(item.image_url, artwork_url(Some(show)));
            assert_eq!(item.podcast_id.as_deref(), Some(show));
        }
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

    #[test]
    fn json_playlists_parse_manual_and_smart_rules_and_skip_deleted() {
        let value = serde_json::json!({
            "playlists": [
                {
                    "uuid": "playlist-manual",
                    "title": "Commute",
                    "manual": true,
                    "sortPosition": 1,
                    "episodeUuids": ["ep-1", "ep-2"],
                    "podcastUuids": "show-1, show-2"
                },
                {
                    "uuid": "playlist-smart",
                    "title": "Short unplayed",
                    "manual": false,
                    "audioVideo": 1,
                    "unplayed": true,
                    "starred": true,
                    "allPodcasts": true,
                    "filterHours": 24,
                    "podcastUuids": "show-1",
                    "filterDuration": true,
                    "longerThan": 10,
                    "shorterThan": 30,
                    "sortType": 2,
                    "notDownloaded": true,
                    "downloaded": false
                },
                { "uuid": "playlist-deleted", "title": "Gone", "isDeleted": true }
            ]
        });
        let playlists = parse_playlists_json(&value);
        assert_eq!(playlists.len(), 2);
        let manual = &playlists[0];
        assert!(manual.manual);
        assert_eq!(manual.kind(), "manual");
        assert_eq!(manual.episode_uuids, vec!["ep-1", "ep-2"]);
        assert_eq!(manual.podcast_uuids, vec!["show-1", "show-2"]);
        assert_eq!(manual.episode_count(), Some(2));
        assert!(!manual.ignored_download_rules());

        let smart = &playlists[1];
        assert!(!smart.manual);
        assert_eq!(smart.kind(), "smart");
        assert_eq!(smart.audio_video, 1);
        assert!(smart.unplayed && smart.starred && smart.all_podcasts);
        assert_eq!(smart.filter_hours, 24);
        assert_eq!(smart.longer_than, 10);
        assert_eq!(smart.shorter_than, 30);
        assert_eq!(smart.sort_type, 2);
        assert_eq!(smart.episode_count(), None);
        assert!(
            smart.ignored_download_rules(),
            "a download rule is phone-local and flagged for the UI"
        );
    }

    #[test]
    fn a_malformed_json_playlist_without_an_id_is_skipped_not_fatal() {
        let value = serde_json::json!({ "playlists": [{ "title": "No id" }, { "uuid": "ok" }] });
        let playlists = parse_playlists_json(&value);
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].id, "ok");
    }

    fn wrapper_varint(field: u64, value: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        pb::write_varint(&mut bytes, (field << 3) | u64::from(pb::WIRE_VARINT));
        pb::write_varint(&mut bytes, value);
        bytes
    }

    fn wrapper_bool(value: bool) -> Vec<u8> {
        wrapper_varint(1, u64::from(value))
    }

    fn wrapper_int(value: u64) -> Vec<u8> {
        wrapper_varint(1, value)
    }

    fn wrapper_string(value: &str) -> Vec<u8> {
        let mut bytes = Vec::new();
        pb::write_string(&mut bytes, 1, value);
        bytes
    }

    fn message_field(field: u64, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        pb::write_varint(
            &mut out,
            (field << 3) | u64::from(pb::WIRE_LENGTH_DELIMITED),
        );
        pb::write_varint(&mut out, u64::try_from(bytes.len()).expect("length"));
        out.extend_from_slice(bytes);
        out
    }

    fn playlist_message() -> Vec<u8> {
        let mut episode = Vec::new();
        episode.extend(message_field(1, b"episode-1"));
        episode.extend(message_field(2, b"show-1"));
        episode.extend(message_field(3, &wrapper_int(1_700_000_000)));
        episode.extend(message_field(5, &wrapper_string("Playlist title")));
        episode.extend(message_field(
            6,
            &wrapper_string("https://publisher.example/one.mp3"),
        ));
        let mut playlist = Vec::new();
        playlist.extend(message_field(1, b"playlist-1"));
        playlist.extend(message_field(2, &wrapper_bool(false)));
        playlist.extend(message_field(3, b"Commute"));
        playlist.extend(message_field(4, &wrapper_int(1)));
        playlist.extend(message_field(9, &wrapper_bool(true)));
        playlist.extend(message_field(12, &wrapper_bool(true)));
        playlist.extend(message_field(14, &wrapper_int(0)));
        playlist.extend(message_field(16, &wrapper_bool(false)));
        playlist.extend(message_field(18, b"show-1,show-2"));
        playlist.extend(message_field(24, b"episode-1"));
        playlist.extend(message_field(25, &episode));
        playlist
    }

    #[test]
    fn protobuf_playlists_decode_wrappers_episodes_and_unknown_fields() {
        let mut body = message_field(1, &playlist_message());
        body.extend(message_field(1, b""));
        // An unknown field number must be skipped, not fail the list.
        body.extend(message_field(99, b"ignored"));
        let playlists = parse_playlists_protobuf(&body).expect("protobuf");
        assert_eq!(playlists.len(), 1);
        let playlist = &playlists[0];
        assert_eq!(playlist.id, "playlist-1");
        assert_eq!(playlist.title, "Commute");
        assert!(playlist.manual);
        assert!(playlist.partially_played);
        assert_eq!(playlist.audio_video, 1);
        assert_eq!(playlist.podcast_uuids, vec!["show-1", "show-2"]);
        assert_eq!(playlist.episode_order, vec!["episode-1"]);
        assert_eq!(playlist.episodes.len(), 1);
        let episode = &playlist.episodes[0];
        assert_eq!(episode.episode, "episode-1");
        assert_eq!(episode.podcast, "show-1");
        assert_eq!(episode.added, Some(1_700_000_000));
        assert_eq!(episode.title.as_deref(), Some("Playlist title"));
        assert_eq!(
            episode.url.as_deref(),
            Some("https://publisher.example/one.mp3")
        );
    }

    #[test]
    fn a_deleted_protobuf_playlist_is_skipped_and_a_truncated_one_is_an_error() {
        let mut deleted = Vec::new();
        deleted.extend(message_field(1, b"gone"));
        deleted.extend(message_field(2, &wrapper_bool(true)));
        let mut body = message_field(1, &deleted);
        assert!(
            parse_playlists_protobuf(&body)
                .expect("protobuf")
                .is_empty()
        );

        body = message_field(1, b"playlist-1");
        body.push(0x0a); // a length-delimited field with no length
        assert!(matches!(
            parse_playlists_protobuf(&body),
            Err(PocketCastsError::Json)
        ));
    }

    #[test]
    fn the_playlist_request_body_is_version_then_model() {
        let body = encode_playlist_list_request("2", "desktop");
        let mut expected = Vec::new();
        pb::write_string(&mut expected, 1, "2");
        pb::write_string(&mut expected, 2, "desktop");
        assert_eq!(body, expected);
    }

    fn feed(show: &str, episodes: &[(&str, &str, Option<&str>)]) -> PodcastFeed {
        let mut feed = PodcastFeed::default();
        for &(id, published, file_type) in episodes {
            if let Some(file_type) = file_type {
                feed.file_types.insert(id.to_owned(), file_type.to_owned());
            }
            let is_video = file_type.is_some_and(|kind| kind.starts_with("video/"));
            feed.items.push(ProviderItem {
                id: id.to_owned(),
                title: format!("Title {id}"),
                artist: show.to_owned(),
                url: format!(
                    "https://publisher.example/{id}.{}",
                    if is_video { "mp4" } else { "mp3" }
                ),
                duration_seconds: Some(600),
                size_bytes: Some(1_000),
                format: (!is_video).then(|| "mp3".to_owned()),
                published_at: Some(published.to_owned()),
                image_url: artwork_url(Some("11111111-1111-4111-8111-111111111111")),
                podcast_id: Some("11111111-1111-4111-8111-111111111111".to_owned()),
            });
        }
        feed
    }

    fn state(uuid: &str, status: i64, starred: bool, archived: bool) -> EpisodeState {
        EpisodeState {
            uuid: uuid.to_owned(),
            duration: Some(600),
            playing_status: status,
            played_up_to: None,
            archived,
            starred,
        }
    }

    #[test]
    fn smart_rules_filter_status_star_archive_and_sort_newest_first() {
        let playlist = Playlist {
            id: "smart".to_owned(),
            title: "Smart".to_owned(),
            unplayed: true,
            sort_type: 0,
            podcast_uuids: vec!["11111111-1111-4111-8111-111111111111".to_owned()],
            ..Playlist::default()
        };
        let mut feeds = HashMap::new();
        feeds.insert(
            "11111111-1111-4111-8111-111111111111".to_owned(),
            feed(
                "Example Show",
                &[
                    ("old", "2026-11-01T00:00:00Z", None),
                    ("new", "2026-11-22T00:00:00Z", None),
                    ("archived", "2026-11-20T00:00:00Z", None),
                    ("played", "2026-11-21T00:00:00Z", None),
                ],
            ),
        );
        let mut states = HashMap::new();
        states.insert(
            "11111111-1111-4111-8111-111111111111".to_owned(),
            vec![
                state("old", 1, false, false),
                state("new", 1, false, false),
                state("archived", 1, false, true),
                state("played", 3, false, false),
            ],
        );
        let items = smart_playlist_items(
            &playlist,
            &[],
            &feeds,
            &states,
            DateTime::parse_from_rfc3339("2026-11-25T00:00:00Z")
                .expect("now")
                .with_timezone(&Utc),
        );
        assert_eq!(
            items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["new", "old"],
            "played and archived are out, newest first"
        );
    }

    #[test]
    fn smart_rules_apply_star_audio_video_release_window_duration_and_archive_opt_in() {
        let podcast = "11111111-1111-4111-8111-111111111111".to_owned();
        let mut feeds = HashMap::new();
        feeds.insert(
            podcast.clone(),
            feed(
                "Example Show",
                &[
                    ("starred", "2026-11-24T00:00:00Z", None),
                    ("plain", "2026-11-24T01:00:00Z", None),
                    ("archived", "2026-11-24T02:00:00Z", None),
                    ("video", "2026-11-24T03:00:00Z", Some("video/mp4")),
                ],
            ),
        );
        let mut states = HashMap::new();
        states.insert(
            podcast.clone(),
            vec![
                state("starred", 1, true, false),
                state("plain", 1, false, false),
                state("archived", 1, true, true),
                state("video", 1, true, false),
            ],
        );
        let now = DateTime::parse_from_rfc3339("2026-11-25T00:00:00Z")
            .expect("now")
            .with_timezone(&Utc);

        let starred_audio = Playlist {
            starred: true,
            audio_video: 1,
            filter_hours: 48,
            podcast_uuids: vec![podcast.clone()],
            ..Playlist::default()
        };
        let items = smart_playlist_items(&starred_audio, &[], &feeds, &states, now);
        assert_eq!(
            items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["starred"],
            "starred and audio only; the archived one opts out"
        );

        let show_archived = Playlist {
            starred: true,
            show_archived: true,
            podcast_uuids: vec![podcast.clone()],
            ..Playlist::default()
        };
        let items = smart_playlist_items(&show_archived, &[], &feeds, &states, now);
        assert_eq!(
            items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["video", "archived", "starred"]
        );

        let short_window = Playlist {
            filter_hours: 1,
            podcast_uuids: vec![podcast.clone()],
            ..Playlist::default()
        };
        assert!(
            smart_playlist_items(&short_window, &[], &feeds, &states, now).is_empty(),
            "nothing was released in the last hour"
        );

        let duration = Playlist {
            filter_duration: true,
            longer_than: 11,
            podcast_uuids: vec![podcast],
            ..Playlist::default()
        };
        assert!(
            smart_playlist_items(&duration, &[], &feeds, &states, now).is_empty(),
            "all sample episodes are 10 minutes, shorter than the 11-minute floor"
        );
    }

    #[test]
    fn smart_sort_types_cover_oldest_shortest_and_longest() {
        let now = DateTime::parse_from_rfc3339("2026-11-25T00:00:00Z")
            .expect("now")
            .with_timezone(&Utc);
        let playlist = Playlist {
            podcast_uuids: vec!["11111111-1111-4111-8111-111111111111".to_owned()],
            ..Playlist::default()
        };
        let mut feeds = HashMap::new();
        feeds.insert(
            "11111111-1111-4111-8111-111111111111".to_owned(),
            feed(
                "Example Show",
                &[
                    ("a", "2026-11-01T00:00:00Z", None),
                    ("b", "2026-11-20T00:00:00Z", None),
                ],
            ),
        );
        let mut states = HashMap::new();
        states.insert(
            "11111111-1111-4111-8111-111111111111".to_owned(),
            vec![state("a", 1, false, false), state("b", 1, false, false)],
        );
        if let Some(feed) = feeds.get_mut("11111111-1111-4111-8111-111111111111") {
            feed.items[0].duration_seconds = Some(900);
            feed.items[1].duration_seconds = Some(300);
        }
        let mut old = playlist.clone();
        old.sort_type = 1;
        assert_eq!(
            smart_playlist_items(&old, &[], &feeds, &states, now)
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        let mut shortest = playlist.clone();
        shortest.sort_type = 2;
        assert_eq!(
            smart_playlist_items(&shortest, &[], &feeds, &states, now)
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        let mut longest = playlist;
        longest.sort_type = 3;
        assert_eq!(
            smart_playlist_items(&longest, &[], &feeds, &states, now)
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );
    }

    #[test]
    fn manual_items_keep_the_entry_title_and_url_and_enrich_from_the_feed() {
        let playlist = Playlist {
            manual: true,
            episodes: vec![
                PlaylistEpisode {
                    episode: "ep-2".to_owned(),
                    podcast: "11111111-1111-4111-8111-111111111111".to_owned(),
                    title: Some("Entry title".to_owned()),
                    url: Some("https://publisher.example/entry.mp3".to_owned()),
                    ..PlaylistEpisode::default()
                },
                PlaylistEpisode {
                    episode: "ep-1".to_owned(),
                    podcast: "11111111-1111-4111-8111-111111111111".to_owned(),
                    ..PlaylistEpisode::default()
                },
            ],
            episode_order: vec!["ep-2".to_owned(), "ep-1".to_owned()],
            ..Playlist::default()
        };
        let mut feeds = HashMap::new();
        feeds.insert(
            "11111111-1111-4111-8111-111111111111".to_owned(),
            feed(
                "Example Show",
                &[
                    ("ep-1", "2026-11-01T00:00:00Z", None),
                    ("ep-2", "2026-11-02T00:00:00Z", None),
                ],
            ),
        );
        let items = manual_playlist_items(&playlist, &feeds);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "ep-2");
        assert_eq!(items[0].title, "Entry title");
        assert_eq!(items[0].url, "https://publisher.example/entry.mp3");
        assert_eq!(items[0].duration_seconds, Some(600));
        assert_eq!(items[0].format.as_deref(), Some("mp3"));
        assert_eq!(items[1].id, "ep-1");
        assert_eq!(items[1].title, "Title ep-1");
    }

    #[test]
    fn the_archive_body_names_each_episode_and_its_podcast() {
        let body = archive_request_body(
            &[
                ("ep-1".to_owned(), "show-1".to_owned()),
                ("ep-2".to_owned(), "show-2".to_owned()),
            ],
            true,
        );
        assert_eq!(
            body,
            serde_json::json!({
                "episodes": [
                    { "uuid": "ep-1", "podcast": "show-1" },
                    { "uuid": "ep-2", "podcast": "show-2" }
                ],
                "archive": true
            })
        );
        let restore = archive_request_body(&[], false);
        assert_eq!(restore["archive"], false);
        assert_eq!(restore["episodes"], serde_json::json!([]));
    }

    #[test]
    fn episode_states_parse_playing_status_archive_and_star() {
        let value = serde_json::json!({
            "episodes": [
                { "uuid": "ep-1", "duration": 60, "playingStatus": 2, "playedUpTo": 10, "isDeleted": true, "starred": true },
                { "uuid": "ep-2", "playing_status": 3 }
            ]
        });
        let states = parse_episode_states(&value);
        assert_eq!(states.len(), 2);
        assert_eq!(states[0].playing_status, 2);
        assert!(states[0].archived && states[0].starred);
        assert_eq!(states[0].played_up_to, Some(10));
        assert_eq!(states[1].playing_status, 3);
        assert!(!states[1].archived);
    }
}
