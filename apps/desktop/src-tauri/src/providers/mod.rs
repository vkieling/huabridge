//! Music-source providers behind the Tauri commands.
//!
//! Pocket Casts is the proof of concept. The module owns the unofficial Pocket Casts client, the
//! 0600 token file, the one-time network consent, the publisher download and the temporary files.
//! The watch still receives an ordinary `28/02`–`28/08` upload: [`crate::perform_music_upload`]
//! takes the downloaded bytes and does exactly what the Files source does.
//!
//! Design rules:
//!
//! - every network call is behind a command and refuses without the stored consent;
//! - the e-mail, password and token never leave this module, and a token is never returned to the
//!   webview or written to a trace;
//! - a 401/403 clears the saved token before the command returns "Sign in to Pocket Casts again";
//! - demo mode never constructs a request: [`demo`] answers with synthetic fixtures, and demo
//!   uploads send a generated 1-second silence WAV to the simulator.
//!
//! The API is unofficial and may change; [`pocketcasts`] documents the source of every field.
//!
//! [`youtube`] is the second source. It runs the user's own `yt-dlp` and `ffmpeg`, keeps its audio
//! in an app-local library, and never opens a watch connection: a library track goes through the
//! same upload body as a hand-picked file. Its design is `docs/desktop-youtube-source.md`.
//!
//! [`spotify`] is a resolver, not a downloader. It runs the user's own `spotdl` to read a public
//! Spotify link and find a YouTube match, then hands each match to the YouTube runner. The audio is
//! always YouTube's; its design is `docs/desktop-spotify-source.md`.
//!
//! [`apple_music`] reads a public Apple Music playlist or album page and searches YouTube with the
//! user's own `yt-dlp` for each track, then hands the chosen match to the same runner. Apple Music
//! supplies metadata only; DRM-protected subscription audio is out of scope. Its design is
//! `docs/desktop-apple-music-source.md`.

pub mod apple_music;
pub mod demo;
pub mod download;
pub mod pocketcasts;
pub mod spotify;
pub mod store;
pub mod youtube;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::CommandError;
use pocketcasts::{EpisodeState, Playlist, PocketCastsClient, PocketCastsError, PodcastFeed};
use store::{ProviderStore, ProviderStoreError};

/// Stable identifier the UI and commands use for Pocket Casts.
pub const POCKET_CASTS_ID: &str = "pocket-casts";
/// Hard ceiling for one episode download. The watch's free space can make the effective cap lower.
///
/// 128 MiB covers a long talk episode while keeping a single Bluetooth upload in the hours, not
/// days, at the observed ~18 KB/s watch rate.
pub const MAX_PROVIDER_DOWNLOAD_BYTES: u64 = 128 * 1024 * 1024;
/// The directory under the app's data directory that holds in-flight downloads.
pub const DOWNLOAD_DIRECTORY: &str = "provider-cache";
/// How many playlist feed/state requests may be in flight at once.
///
/// A smart playlist can name every subscribed podcast, and each needs a public feed plus a
/// playing-state call. Four keeps a large playlist responsive without opening dozens of sockets.
pub const MAX_PLAYLIST_REQUESTS: usize = 4;

static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A provider this build knows. Only Pocket Casts is available; the others stay UI placeholders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// Pocket Casts, the proof of concept.
    PocketCasts,
}

impl ProviderKind {
    /// Parses the command's provider id.
    ///
    /// # Errors
    ///
    /// [`ProviderError::UnknownProvider`] for any other id.
    pub fn parse(value: &str) -> Result<Self, ProviderError> {
        match value.trim() {
            POCKET_CASTS_ID => Ok(Self::PocketCasts),
            other => Err(ProviderError::UnknownProvider(other.to_owned())),
        }
    }

    /// The wire id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::PocketCasts => POCKET_CASTS_ID,
        }
    }

    /// The name a screen shows.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::PocketCasts => "Pocket Casts",
        }
    }
}

/// One episode or podcast the UI can list.
///
/// This is the wire shape of `ProviderItem` in `apps/desktop/ui/src/lib/music-sources.ts`.
/// `artist` is the show's author for a podcast row and the show's title for an episode row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderItem {
    /// Stable provider id; the transfer job id is derived from it.
    pub id: String,
    /// Episode or podcast title.
    pub title: String,
    /// Show title (episodes) or author (podcasts). The watch stores this as the artist.
    pub artist: String,
    /// The publisher enclosure URL from the listing (empty for a podcast row).
    ///
    /// This is public feed data, not a secret. It is used only by `upload_provider_episode` to
    /// download that episode; it is never logged, shown in the webview or sent anywhere else.
    pub url: String,
    /// Duration in seconds, when the provider reported one.
    #[specta(type = Option<specta_typescript::Number>)]
    pub duration_seconds: Option<u64>,
    /// Encoded audio size in bytes, when reported before download.
    #[specta(type = Option<specta_typescript::Number>)]
    pub size_bytes: Option<u64>,
    /// Lower-case audio extension derived from `fileType`/`file_type` or the enclosure URL.
    pub format: Option<String>,
    /// Publication instant as the provider wrote it.
    pub published_at: Option<String>,
    /// Public cover-art URL for this row, when the listing carried a podcast UUID this app can
    /// validate. `None` means the row shows the source's tab icon instead.
    pub image_url: Option<String>,
    /// Podcast UUID this episode belongs to, when the listing carried one. The archive command
    /// needs it; a podcast row leaves it empty.
    pub podcast_id: Option<String>,
}

/// One manual or smart playlist the Pocket Casts account holds.
///
/// The UI shows this row; the episodes themselves come from `provider_playlist_episodes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPlaylist {
    /// Playlist UUID.
    pub id: String,
    /// Playlist title.
    pub title: String,
    /// `manual` or `smart`.
    pub kind: String,
    /// Known episode count for a manual playlist; `None` where the smart rules must be evaluated.
    #[specta(type = Option<specta_typescript::Number>)]
    pub episode_count: Option<u64>,
    /// A smart playlist has a phone-local download rule this app ignores.
    pub ignored_rules: bool,
}

/// One episode the archive command addresses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderArchiveItem {
    /// Episode UUID.
    pub id: String,
    /// Podcast UUID the episode belongs to.
    pub podcast_id: String,
}

/// Account state and consent, never the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    /// Provider id.
    pub provider: String,
    /// Display name.
    pub label: String,
    /// False for a provider this build has no connector for.
    pub available: bool,
    /// True when the app runs on the simulator; the lists are synthetic and no request is made.
    pub demo: bool,
    /// The one-time network notice was accepted.
    pub consent_accepted: bool,
    /// A token is stored.
    pub signed_in: bool,
    /// Optional non-identifying display name. This build leaves it empty.
    pub display_name: Option<String>,
    /// A short explanation for the panel's state.
    pub note: Option<String>,
}

/// One requested episode upload from the UI.
///
/// The URL, title and artist came from a listing this app fetched; the command re-derives the
/// format, caps the download and checks the real size against the watch before uploading.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUploadRequest {
    /// Provider id.
    pub provider: String,
    /// Provider episode id, used for the download progress event and the trace.
    pub episode_id: String,
    /// Publisher enclosure URL from the listing.
    pub url: String,
    /// Episode title; becomes the watch's title.
    pub title: String,
    /// Show title; becomes the watch's artist.
    pub artist: String,
    /// Size the listing reported, when it did, for an early cap check.
    #[specta(type = Option<specta_typescript::Number>)]
    pub expected_size_bytes: Option<u32>,
    /// Audio extension or MIME type the listing reported.
    pub expected_format: Option<String>,
    /// Set only by the confirmation dialog, exactly as for `upload_music`.
    pub confirmed: bool,
    /// Set only after the experimental-model warning, exactly as for `upload_music`.
    #[serde(default)]
    pub experimental_confirmed: bool,
}

/// A provider failure. Messages are safe to show and to store in the queue.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// The provider id is not one this build knows.
    #[error("The music provider `{0}` is not available in this build.")]
    UnknownProvider(String),
    /// No network request is allowed before the one-time notice is accepted.
    #[error(
        "Pocket Casts network access is off. Read and accept the network notice before signing in."
    )]
    ConsentRequired,
    /// There is no saved token.
    #[error("Sign in to Pocket Casts again.")]
    SignInRequired,
    /// The saved token expired or was revoked.
    #[error("Sign in to Pocket Casts again.")]
    Expired,
    /// Sign-in was refused.
    #[error(
        "Pocket Casts did not accept that email and password. If this account uses Google or Apple sign-in, it has no Pocket Casts password to enter here."
    )]
    Rejected,
    /// Demo mode has no sign-in.
    #[error(
        "Pocket Casts sign-in is not available in demo mode. The demo shows synthetic episodes and never contacts the network."
    )]
    DemoSignIn,
    /// The provider's own request failed.
    #[error(transparent)]
    Api(#[from] PocketCastsError),
    /// The token file failed.
    #[error(transparent)]
    Store(#[from] ProviderStoreError),
    /// The download failed.
    #[error(transparent)]
    Download(#[from] download::DownloadError),
    /// A caller-supplied value is unusable.
    #[error("{0}")]
    Invalid(String),
}

/// The live Pocket Casts runtime: HTTP client, token store and the temp-file directory.
#[derive(Debug, Clone)]
pub struct Providers {
    client: PocketCastsClient,
    store: ProviderStore,
}

impl Providers {
    /// The production runtime.
    #[must_use]
    pub fn live() -> Self {
        Self {
            client: PocketCastsClient::new(pocketcasts::API_BASE, pocketcasts::PODCAST_API_BASE),
            store: ProviderStore::default_pocketcasts(),
        }
    }

    /// A runtime pointed at a mock server and a temporary store, for tests.
    #[must_use]
    pub fn with_client(store: ProviderStore, client: PocketCastsClient) -> Self {
        Self { client, store }
    }

    /// The token file, for tests and for the command layer.
    #[must_use]
    pub fn store(&self) -> &ProviderStore {
        &self.store
    }

    /// The signed-in account state. This makes no request.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Store`] when the token file cannot be read.
    pub fn status(&self) -> Result<ProviderStatus, ProviderError> {
        Ok(ProviderStatus {
            provider: POCKET_CASTS_ID.to_owned(),
            label: ProviderKind::PocketCasts.label().to_owned(),
            available: true,
            demo: false,
            consent_accepted: self.store.consent()?,
            signed_in: self.store.token()?.is_some(),
            display_name: None,
            note: None,
        })
    }

    /// Records the one-time network consent and returns the new status.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Store`] when the file cannot be written.
    pub fn accept_notice(&self) -> Result<ProviderStatus, ProviderError> {
        self.store.set_consent(true)?;
        self.status()
    }

    /// Forgets the token, keeping the consent flag.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Store`] when the file cannot be written.
    pub fn sign_out(&self) -> Result<ProviderStatus, ProviderError> {
        self.store.clear_token()?;
        self.status()
    }

    /// Signs in and stores only the returned token.
    ///
    /// # Errors
    ///
    /// [`ProviderError::ConsentRequired`] before the notice, [`ProviderError::Rejected`] for a
    /// refused credential, [`ProviderError::Store`] for the token file, or [`ProviderError::Api`].
    pub async fn sign_in(
        &self,
        email: &str,
        password: &str,
    ) -> Result<ProviderStatus, ProviderError> {
        self.require_consent()?;
        if email.trim().is_empty() || password.is_empty() {
            return Err(ProviderError::Rejected);
        }
        let token = match self.client.login(email.trim(), password).await {
            Ok(token) => token,
            Err(PocketCastsError::Unauthorized) => return Err(ProviderError::Rejected),
            Err(error) => return Err(ProviderError::Api(error)),
        };
        self.store.set_token(&token)?;
        self.status()
    }

    /// The subscribed podcasts, as provider rows.
    ///
    /// # Errors
    ///
    /// Consent, sign-in, store or API failures.
    pub async fn subscriptions(&self) -> Result<Vec<ProviderItem>, ProviderError> {
        let token = self.token()?;
        self.with_token(self.client.subscriptions(&token)).await
    }

    /// New episodes from the subscriptions.
    ///
    /// # Errors
    ///
    /// Consent, sign-in, store or API failures.
    pub async fn new_releases(&self) -> Result<Vec<ProviderItem>, ProviderError> {
        let token = self.token()?;
        self.with_token(self.client.new_releases(&token)).await
    }

    /// The Up Next queue.
    ///
    /// # Errors
    ///
    /// Consent, sign-in, store or API failures.
    pub async fn up_next(&self) -> Result<Vec<ProviderItem>, ProviderError> {
        let token = self.token()?;
        self.with_token(self.client.up_next(&token)).await
    }

    /// One podcast's episodes from the public cache host.
    ///
    /// # Errors
    ///
    /// Consent, store or API failures. The cache request carries no token.
    pub async fn podcast_episodes(
        &self,
        podcast_id: &str,
    ) -> Result<Vec<ProviderItem>, ProviderError> {
        self.require_consent()?;
        self.client
            .podcast_episodes(podcast_id)
            .await
            .map_err(ProviderError::Api)
    }

    /// The account's manual and smart playlists as rows.
    ///
    /// # Errors
    ///
    /// Consent, sign-in, store or API failures.
    pub async fn playlists(&self) -> Result<Vec<ProviderPlaylist>, ProviderError> {
        let token = self.token()?;
        let playlists = self.with_token(self.client.playlists(&token)).await?;
        Ok(playlists
            .into_iter()
            .filter(|playlist| !playlist.is_deleted)
            .map(|playlist| {
                let kind = playlist.kind().to_owned();
                let episode_count = playlist.episode_count();
                let ignored_rules = playlist.ignored_download_rules();
                ProviderPlaylist {
                    id: playlist.id,
                    title: playlist.title,
                    kind,
                    episode_count,
                    ignored_rules,
                }
            })
            .collect())
    }

    /// One playlist's episodes, evaluated for a smart playlist.
    ///
    /// Manual entries carry their own title and URL; the public feeds only fill missing duration,
    /// size, format and artwork. A smart playlist's rules are applied against
    /// `POST /user/podcast/episodes` and the public feeds, with one cached read per podcast per
    /// refresh and at most [`MAX_PLAYLIST_REQUESTS`] requests in flight.
    ///
    /// # Errors
    ///
    /// Consent, sign-in, store or API failures, or an id that is no longer in the account.
    pub async fn playlist_episodes(
        &self,
        playlist_id: &str,
    ) -> Result<Vec<ProviderItem>, ProviderError> {
        let token = self.token()?;
        let playlists = self.with_token(self.client.playlists(&token)).await?;
        let playlist = playlists
            .iter()
            .find(|playlist| playlist.id == playlist_id)
            .ok_or_else(|| {
                ProviderError::Invalid(
                    "That Pocket Casts playlist is no longer in the account. Refresh the list."
                        .to_owned(),
                )
            })?;
        if playlist.manual {
            let feeds = self.playlist_feeds(manual_feed_ids(playlist)).await?;
            return Ok(pocketcasts::manual_playlist_items(playlist, &feeds));
        }
        let subscriptions = if playlist.all_podcasts {
            self.with_token(self.client.subscriptions(&token)).await?
        } else {
            Vec::new()
        };
        let podcast_ids = smart_podcast_ids(playlist, &subscriptions);
        let feeds = self.playlist_feeds(podcast_ids.clone()).await?;
        let states = self.playlist_states(&token, podcast_ids).await?;
        Ok(pocketcasts::smart_playlist_items(
            playlist,
            &subscriptions,
            &feeds,
            &states,
            chrono::Utc::now(),
        ))
    }

    /// Archives or restores the supplied episodes in the user's Pocket Casts account.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Invalid`] for an empty selection or a missing podcast id, or consent,
    /// sign-in, store or API failures.
    pub async fn archive_episodes(
        &self,
        items: &[ProviderArchiveItem],
        archive: bool,
    ) -> Result<(), ProviderError> {
        if items.is_empty() {
            return Err(ProviderError::Invalid(
                "Choose at least one episode to archive.".to_owned(),
            ));
        }
        let token = self.token()?;
        let mut pairs = Vec::with_capacity(items.len());
        for item in items {
            let episode = item.id.trim();
            let podcast = item.podcast_id.trim();
            if episode.is_empty() || podcast.is_empty() {
                return Err(ProviderError::Invalid(
                    "An episode is missing the podcast it belongs to.".to_owned(),
                ));
            }
            pairs.push((episode.to_owned(), podcast.to_owned()));
        }
        self.with_token(self.client.archive_episodes(&token, &pairs, archive))
            .await
    }

    /// Reads each podcast's public feed once, with bounded concurrency.
    async fn playlist_feeds(
        &self,
        ids: Vec<String>,
    ) -> Result<std::collections::HashMap<String, PodcastFeed>, ProviderError> {
        let mut unique = ids;
        unique.sort();
        unique.dedup();
        let semaphore = Arc::new(tokio::sync::Semaphore::new(MAX_PLAYLIST_REQUESTS));
        let mut tasks = tokio::task::JoinSet::new();
        for id in unique {
            let client = self.client.clone();
            let semaphore = Arc::clone(&semaphore);
            tasks.spawn(async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return (id, Err(PocketCastsError::Network));
                };
                let result = client.podcast_feed(&id).await;
                (id, result)
            });
        }
        let mut feeds = std::collections::HashMap::new();
        while let Some(joined) = tasks.join_next().await {
            let Ok((id, result)) = joined else {
                continue;
            };
            match result {
                Ok(feed) => {
                    feeds.insert(id, feed);
                }
                Err(PocketCastsError::Unauthorized) => {
                    self.store.clear_token()?;
                    return Err(ProviderError::Expired);
                }
                // One dead show must not hide the rest of a playlist.
                Err(_) => {}
            }
        }
        Ok(feeds)
    }

    /// Reads each podcast's playing state once, with bounded concurrency.
    async fn playlist_states(
        &self,
        token: &str,
        ids: Vec<String>,
    ) -> Result<std::collections::HashMap<String, Vec<EpisodeState>>, ProviderError> {
        let mut unique = ids;
        unique.sort();
        unique.dedup();
        let semaphore = Arc::new(tokio::sync::Semaphore::new(MAX_PLAYLIST_REQUESTS));
        let mut tasks = tokio::task::JoinSet::new();
        for id in unique {
            let client = self.client.clone();
            let token = token.to_owned();
            let semaphore = Arc::clone(&semaphore);
            tasks.spawn(async move {
                let Ok(_permit) = semaphore.acquire_owned().await else {
                    return (id, Err(PocketCastsError::Network));
                };
                let result = client.episode_states(&token, &id).await;
                (id, result)
            });
        }
        let mut states = std::collections::HashMap::new();
        while let Some(joined) = tasks.join_next().await {
            let Ok((id, result)) = joined else {
                continue;
            };
            match result {
                Ok(episodes) => {
                    states.insert(id, episodes);
                }
                Err(PocketCastsError::Unauthorized) => {
                    self.store.clear_token()?;
                    return Err(ProviderError::Expired);
                }
                Err(_) => {}
            }
        }
        Ok(states)
    }

    /// Downloads a publisher enclosure into `path`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Download`] for the size cap, the URL, an HTTP failure or a write failure.
    pub async fn download_episode(
        &self,
        url: &str,
        path: &Path,
        cap: u64,
        on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<u64, ProviderError> {
        download::download_episode(self.client.http(), url, path, cap, on_progress)
            .await
            .map_err(ProviderError::Download)
    }

    /// Refuses a network command before the one-time notice was accepted.
    ///
    /// # Errors
    ///
    /// [`ProviderError::ConsentRequired`] or a store failure.
    pub fn ensure_consent(&self) -> Result<(), ProviderError> {
        self.require_consent()
    }

    /// Whether a token is stored. This makes no request.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Store`] when the token file cannot be read.
    pub fn signed_in(&self) -> Result<bool, ProviderError> {
        Ok(self.store.token()?.is_some())
    }

    fn require_consent(&self) -> Result<(), ProviderError> {
        if self.store.consent()? {
            Ok(())
        } else {
            Err(ProviderError::ConsentRequired)
        }
    }

    fn token(&self) -> Result<String, ProviderError> {
        self.require_consent()?;
        self.store.token()?.ok_or(ProviderError::SignInRequired)
    }

    /// Runs one authenticated list request and clears the token on 401/403.
    async fn with_token<T>(
        &self,
        request: impl std::future::Future<Output = Result<T, PocketCastsError>>,
    ) -> Result<T, ProviderError> {
        match request.await {
            Ok(value) => Ok(value),
            Err(PocketCastsError::Unauthorized) => {
                // The saved token no longer works; keeping it would make every screen repeat the
                // same 401. The consent flag stays.
                self.store.clear_token()?;
                Err(ProviderError::Expired)
            }
            Err(error) => Err(ProviderError::Api(error)),
        }
    }
}

impl From<ProviderError> for CommandError {
    fn from(error: ProviderError) -> Self {
        match error {
            ProviderError::ConsentRequired => Self::ProviderConsentRequired,
            ProviderError::SignInRequired | ProviderError::Expired => {
                Self::ProviderAuth(error.to_string())
            }
            other => Self::Provider(other.to_string()),
        }
    }
}

/// The lower-case audio extension from a MIME type and/or an enclosure URL.
///
/// The MIME type wins when it names an audio format. A video MIME type yields `None` rather than
/// guessing an audio extension. An unknown or missing MIME type falls back to a known audio
/// extension in the URL, ignoring the query and fragment.
#[must_use]
pub fn extension_from(file_type: Option<&str>, url: &str) -> Option<String> {
    if let Some(raw) = file_type.map(str::trim).filter(|value| !value.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        // The listing DTO carries an extension (`mp3`), while Pocket Casts itself reports a MIME
        // type (`audio/mpeg`). A bare name is an extension only when the watch knows it.
        if !lower.contains('/') {
            let extension = lower.trim_start_matches('.');
            if url_extension_is_known(extension) {
                return Some(extension.to_owned());
            }
            if !extension.is_empty() {
                return None;
            }
        }
        let mime = lower.split(';').next().unwrap_or(&lower).trim().to_owned();
        if let Some(extension) = extension_for_mime(&mime) {
            return Some(extension.to_owned());
        }
        if mime.starts_with("video/") {
            return None;
        }
    }
    url_extension(url)
}

fn extension_for_mime(mime: &str) -> Option<&'static str> {
    match mime {
        "audio/mpeg" | "audio/mp3" | "audio/mpeg3" | "audio/x-mpeg-3" => Some("mp3"),
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => Some("m4a"),
        "audio/aac" | "audio/aacp" | "audio/x-aac" => Some("aac"),
        "audio/wav" | "audio/wave" | "audio/x-wav" => Some("wav"),
        "audio/flac" | "audio/x-flac" => Some("flac"),
        "audio/ogg" => Some("ogg"),
        "audio/opus" => Some("opus"),
        "audio/amr" => Some("amr"),
        _ => None,
    }
}

fn url_extension(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let (_, extension) = path.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    url_extension_is_known(&extension).then_some(extension)
}

fn url_extension_is_known(extension: &str) -> bool {
    const AUDIO: [&str; 12] = [
        "mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "amr", "sbc", "ape", "pcm", "imy",
    ];
    AUDIO.contains(&extension)
}

/// A watch-safe, ASCII-only `<podcast> - <episode>.<ext>` file name.
///
/// The watch announces this name in `28/02` and asks about it in `25/09`
/// (`docs/data/music-upload.md`). Non-ASCII characters become `-`, runs of separators collapse, and
/// the stem is capped so the name stays well below the wire's practical size. The extension is
/// supplied by [`extension_from`] and is already lower-case ASCII.
#[must_use]
pub fn episode_file_name(show: &str, episode: &str, extension: &str) -> String {
    let show = ascii_part(show, 60);
    let episode = ascii_part(episode, 60);
    let stem = match (show.is_empty(), episode.is_empty()) {
        (true, true) => "episode".to_owned(),
        (true, false) => episode,
        (false, true) => show,
        (false, false) => format!("{show} - {episode}"),
    };
    let stem: String = stem.chars().take(120).collect();
    let extension: String = extension
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let extension = if extension.is_empty() {
        "audio".to_owned()
    } else {
        extension.to_ascii_lowercase()
    };
    format!("{}.{}", stem.trim_end_matches([' ', '.', '-']), extension)
}

fn ascii_part(value: &str, max: usize) -> String {
    let mut part = String::new();
    let mut last_separator = false;
    for character in value.chars() {
        let mapped = fold_ascii(character).filter(|character| character.is_ascii_alphanumeric());
        match mapped {
            Some(character) => {
                part.push(character);
                last_separator = false;
            }
            None => {
                if !last_separator && !part.is_empty() {
                    part.push(' ');
                    last_separator = true;
                }
            }
        }
        if part.chars().count() >= max {
            break;
        }
    }
    part.trim_matches([' ', '.', '-']).to_owned()
}

/// Folds the common Latin-1 letters to ASCII; every other non-ASCII character is a separator.
///
/// This is not a general transliteration. Podcast titles are mostly ASCII, and a title that is
/// not still produces a stable, checkable ASCII name rather than bytes the watch may mishandle.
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
        'Ý' => 'Y',
        'ß' => 's',
        _ => return None,
    };
    Some(folded)
}

/// A unique temporary path under the app's provider cache directory.
///
/// # Errors
///
/// [`ProviderError::Invalid`] when the directory cannot be created.
pub fn temporary_episode_path(
    cache_root: &Path,
    extension: &str,
) -> Result<PathBuf, ProviderError> {
    std::fs::create_dir_all(cache_root).map_err(|_| {
        ProviderError::Invalid("The provider download directory could not be created.".to_owned())
    })?;
    set_mode(cache_root, 0o700);
    let counter = TEMPORARY_COUNTER.fetch_add(1, Ordering::Relaxed);
    let extension: String = extension
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect();
    Ok(cache_root.join(format!(
        "episode-{}-{counter}.{extension}",
        std::process::id()
    )))
}

/// Deletes a downloaded temporary file on every return path.
#[derive(Debug)]
pub struct TempDownload {
    path: PathBuf,
}

impl TempDownload {
    /// Wraps a path; dropping the guard removes the file.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The guarded path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDownload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Sets POSIX permissions where the platform has them.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

/// Permissions are not modelled on non-Unix platforms.
#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

/// Podcasts whose feeds a manual playlist needs to enrich its entries.
fn manual_feed_ids(playlist: &Playlist) -> Vec<String> {
    if playlist.episodes.is_empty() {
        return playlist.podcast_uuids.clone();
    }
    let mut ids: Vec<String> = playlist
        .episodes
        .iter()
        .map(|entry| entry.podcast.clone())
        .filter(|id| !id.trim().is_empty())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Podcasts a smart playlist evaluates.
fn smart_podcast_ids(playlist: &Playlist, subscriptions: &[ProviderItem]) -> Vec<String> {
    if playlist.all_podcasts {
        return subscriptions.iter().map(|show| show.id.clone()).collect();
    }
    playlist.podcast_uuids.clone()
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn the_file_name_is_ascii_and_capped() {
        let name = episode_file_name("Über Café", "Episödé №5 / Part 2", "mp3");
        assert_eq!(name, "Uber Cafe - Episode 5 Part 2.mp3");
        assert!(name.is_ascii());

        let long = "é".repeat(300);
        let name = episode_file_name(&long, &long, "mp3");
        assert!(name.len() <= 128, "capped: {}", name.len());
        assert!(name.ends_with(".mp3"));
    }

    #[test]
    fn an_empty_title_still_produces_a_name() {
        assert_eq!(episode_file_name("", "", "wav"), "episode.wav");
        assert_eq!(episode_file_name(" Show ", "", "m4a"), "Show.m4a");
        assert_eq!(episode_file_name("", "Episode", "..mp3"), "Episode.mp3");
    }

    #[test]
    fn mime_types_win_over_the_extension() {
        assert_eq!(
            extension_from(Some("audio/mpeg"), "https://x.example/a.m4a").as_deref(),
            Some("mp3")
        );
        assert_eq!(
            extension_from(Some("audio/mp4"), "https://x.example/a").as_deref(),
            Some("m4a")
        );
        assert_eq!(
            extension_from(Some("video/mp4"), "https://x.example/a.mp3"),
            None
        );
        assert_eq!(
            extension_from(Some("MP3"), "https://cdn.example/download?id=example").as_deref(),
            Some("mp3")
        );
        assert_eq!(extension_from(Some("exe"), "https://x.example/a.mp3"), None);
        assert_eq!(
            extension_from(None, "https://x.example/a.flac?token=example#part").as_deref(),
            Some("flac")
        );
        assert_eq!(extension_from(None, "https://x.example/a.exe"), None);
        assert_eq!(extension_from(None, "https://x.example/a"), None);
    }

    #[test]
    fn a_provider_id_parses_or_is_refused() {
        assert_eq!(
            ProviderKind::parse("pocket-casts").expect("known"),
            ProviderKind::PocketCasts
        );
        assert!(matches!(
            ProviderKind::parse("spotify"),
            Err(ProviderError::UnknownProvider(_))
        ));
    }
}
