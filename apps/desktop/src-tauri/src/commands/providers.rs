//! Pocket Casts, YouTube, Spotify and Apple Music commands.

use super::*;

/// Parses the provider id at the command boundary.
pub(crate) fn provider_kind(provider: &str) -> CommandResult<ProviderKind> {
    ProviderKind::parse(provider).map_err(CommandError::from)
}

/// The provider's account state. This makes no request.
///
/// # Errors
///
/// An unknown provider id, or the token file failing to read.
#[tauri::command]
#[specta::specta]
pub(crate) fn provider_status(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<ProviderStatus> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::status());
    }
    Ok(providers.status()?)
}

/// Records the one-time network notice and returns the new account state.
///
/// # Errors
///
/// An unknown provider id, or the token file failing to write.
#[tauri::command]
#[specta::specta]
pub(crate) fn provider_accept_notice(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<ProviderStatus> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::status());
    }
    Ok(providers.accept_notice()?)
}

/// Signs in to Pocket Casts and stores only the returned token.
///
/// The e-mail and password are consumed by this call and are never stored, returned or traced.
/// Demo mode refuses: its synthetic episodes need no account.
///
/// # Errors
///
/// [`CommandError::ProviderConsentRequired`] before the notice,
/// [`CommandError::Provider`] for a refused credential (including a Google/Apple-only account), a
/// network failure, or the token file failing to write.
#[tauri::command]
#[specta::specta]
pub(crate) async fn pocketcasts_sign_in(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    email: String,
    password: String,
) -> CommandResult<ProviderStatus> {
    if state.is_demo() {
        return Err(crate::providers::ProviderError::DemoSignIn.into());
    }
    Ok(providers.sign_in(&email, &password).await?)
}

/// Signs out of a provider, keeping its one-time network consent.
///
/// # Errors
///
/// An unknown provider id, or the token file failing to write.
#[tauri::command]
#[specta::specta]
pub(crate) fn provider_sign_out(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<ProviderStatus> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::status());
    }
    Ok(providers.sign_out()?)
}

/// The subscribed podcasts as provider rows.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (which is cleared), or a network
/// or parse failure.
#[tauri::command]
#[specta::specta]
pub(crate) async fn provider_subscriptions(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::subscriptions());
    }
    Ok(providers.subscriptions().await?)
}

/// One podcast's episodes.
///
/// # Errors
///
/// An unknown provider id, no consent, or a network/parse failure.
#[tauri::command]
#[specta::specta]
pub(crate) async fn provider_podcast_episodes(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
    podcast_id: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::podcast_episodes(&podcast_id));
    }
    Ok(providers.podcast_episodes(&podcast_id).await?)
}

/// New episodes from the subscriptions.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), or a network failure.
#[tauri::command]
#[specta::specta]
pub(crate) async fn provider_new_releases(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::new_releases());
    }
    Ok(providers.new_releases().await?)
}

/// The Up Next queue.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), or a network failure.
#[tauri::command]
#[specta::specta]
pub(crate) async fn provider_up_next(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::up_next());
    }
    Ok(providers.up_next().await?)
}

/// The account's manual and smart playlists.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), or a network failure.
#[tauri::command]
#[specta::specta]
pub(crate) async fn provider_playlists(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderPlaylist>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::playlists());
    }
    Ok(providers.playlists().await?)
}

/// One playlist's episodes, with a smart playlist's rules applied.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), a network failure, or
/// a playlist id that is no longer in the account.
#[tauri::command]
#[specta::specta]
pub(crate) async fn provider_playlist_episodes(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
    playlist_id: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::playlist_episodes(&playlist_id));
    }
    Ok(providers.playlist_episodes(&playlist_id).await?)
}

/// Archives or restores episodes in the user's Pocket Casts account.
///
/// The watch is not touched. Demo mode answers without a request; the mock data source removes
/// the episodes from its own lists.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), a network failure, or a
/// selection missing its podcast id.
#[tauri::command]
#[specta::specta]
pub(crate) async fn provider_archive_episodes(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
    items: Vec<ProviderArchiveItem>,
    archive: bool,
) -> CommandResult<()> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(());
    }
    providers.archive_episodes(&items, archive).await?;
    Ok(())
}

/// Downloads one episode, then uploads it through the ordinary watch music path.
///
/// The watch-operation lease is claimed **before** the download, so a sync cannot start while the
/// episode is still arriving and the later upload can never overlap one. The temporary file lives
/// under the app's data directory and is deleted on every return path by [`TempDownload`].
///
/// The download is capped at the smaller of the watch's reported free space and
/// [`providers::MAX_PROVIDER_DOWNLOAD_BYTES`]. The format is checked against the cached `25/04`
/// bitmap before any request, and again with the real size after the download.
///
/// Demo mode makes no request and uploads a generated one-second silence WAV to the simulator.
///
/// # Errors
///
/// [`CommandError::UploadConfirmationRequired`] for an unconfirmed live upload,
/// [`CommandError::ProviderConsentRequired`] before the notice, [`CommandError::ProviderAuth`] for
/// an expired token, a size/format/space refusal, a download failure, an occupied watch slot, or
/// the upload's own failure.
#[tauri::command]
#[specta::specta]
pub(crate) async fn upload_provider_episode(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    app: AppHandle,
    request: ProviderUploadRequest,
) -> CommandResult<MusicUploadResult> {
    let kind = provider_kind(&request.provider)?;
    let demo = state.is_demo();
    if !watch_write_confirmed(demo, request.confirmed) {
        return Err(CommandError::UploadConfirmationRequired);
    }
    let title = request.title.trim();
    let title = if title.is_empty() { "Episode" } else { title }.to_owned();
    let artist = request.artist.trim();
    let artist = if artist.is_empty() {
        "Unknown podcast".to_owned()
    } else {
        artist.to_owned()
    };
    let state = shared(&state);
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    state.require_write_support(request.experimental_confirmed)?;
    let cache = state.cache(&address)?;
    let library = crate::queries::music_library(&cache)?;
    let format = if let Some(declared) = request
        .expected_format
        .as_deref()
        .filter(|format| !format.trim().is_empty())
    {
        extension_from(Some(declared), &request.url).ok_or_else(|| {
            CommandError::Provider(
                "This episode does not name an audio format the watch can check.".to_owned(),
            )
        })?
    } else {
        extension_from(None, &request.url).ok_or_else(|| {
            CommandError::Provider(
                "This episode does not name an audio format the watch can check.".to_owned(),
            )
        })?
    };
    let file_name = episode_file_name(&artist, &title, &format);
    if let Some(problem) = music_upload_problem(&file_name, 0, &library) {
        return Err(CommandError::Upload(problem));
    }

    if demo {
        let payload = provider_demo::audio_payload();
        if let Some(problem) = music_upload_problem(
            &file_name,
            u64::try_from(payload.len()).unwrap_or(u64::MAX),
            &library,
        ) {
            return Err(CommandError::Upload(problem));
        }
        let _operation = state.begin_upload()?;
        return perform_music_upload(
            state,
            app,
            file_name,
            payload,
            title,
            artist,
            request.experimental_confirmed,
        )
        .await;
    }

    providers.ensure_consent()?;
    if !providers.signed_in()? {
        return Err(crate::providers::ProviderError::SignInRequired.into());
    }
    let cap = download::download_cap(library.available_space_mb);
    if let Some(expected) = request.expected_size_bytes
        && u64::from(expected) > cap
    {
        return Err(
            crate::providers::ProviderError::Download(download::DownloadError::TooLarge {
                limit: cap,
            })
            .into(),
        );
    }
    let cache_root =
        state.with_database(|database| Ok(database.data_dir().join(DOWNLOAD_DIRECTORY)))?;
    let path = temporary_episode_path(&cache_root, &format)?;

    // The lease is claimed before the first publisher byte: a sync that starts mid-download would
    // otherwise race this upload for the watch's single operation slot.
    let _operation = state.begin_upload()?;
    let guard = TempDownload::new(path);
    let progress_provider = kind.id().to_owned();
    let progress_episode = request.episode_id.clone();
    let progress_app = app.clone();
    let mut emitted = 0_u64;
    let received = providers
        .download_episode(&request.url, guard.path(), cap, |received, total| {
            // One event per 64 KiB keeps the webview work proportional to the file, not to the
            // socket's chunking; the last chunk always goes out.
            if received.saturating_sub(emitted) < 64 * 1024 && total != Some(received) {
                return;
            }
            emitted = received;
            let _ = ProviderDownloadProgress {
                provider: progress_provider.clone(),
                episode_id: progress_episode.clone(),
                received: u32::try_from(received).unwrap_or(u32::MAX),
                total: total.and_then(|total| u32::try_from(total).ok()),
                fraction: total
                    .filter(|total| *total > 0)
                    .map_or(0.0, |total| received as f64 / total as f64),
            }
            .emit(&progress_app);
        })
        .await?;

    if let Some(problem) = music_upload_problem(&file_name, received, &library) {
        return Err(CommandError::Upload(problem));
    }
    let data = std::fs::read(guard.path()).map_err(|_| {
        CommandError::Provider(
            "The downloaded episode could not be read back on this Mac.".to_owned(),
        )
    })?;
    drop(guard);
    perform_music_upload(
        state,
        app,
        file_name,
        data,
        title,
        artist,
        request.experimental_confirmed,
    )
    .await
}

/* ------------------------------------------------------------------ youtube */

/// The YouTube service for the current app data directory and demo mode.
///
/// The demo workspace has its own data directory, so the service is built per command instead of
/// once at startup. Only the notice file and the process-wide download slot outlive a command.
pub(crate) fn youtube_for(state: &Arc<AppState>) -> CommandResult<Youtube> {
    let (library_root, cache_root) = state.with_database(|database| {
        let root = database.data_dir();
        Ok((
            root.join(crate::providers::youtube::LIBRARY_DIRECTORY),
            root.join(crate::providers::youtube::DOWNLOAD_CACHE_DIRECTORY),
        ))
    })?;
    Ok(Youtube::new(
        library_root,
        cache_root,
        crate::providers::store::ProviderStore::default_youtube(),
        state.is_demo(),
    ))
}

/// Tool discovery and the one-time notice state. Makes no request and starts no process.
///
/// # Errors
///
/// [`CommandError::Youtube`] when the notice file cannot be read.
#[tauri::command]
#[specta::specta]
pub(crate) fn youtube_tool_status(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(youtube_for(&state)?.status()?)
}

/// Records the one-time YouTube notice and returns the new tool status.
///
/// The notice names YouTube as a third party, says that downloading may be against YouTube's terms
/// of service and that the user is responsible for having the right to the content. The backend
/// refuses every YouTube read and download until it is stored, so a UI mistake is not enough.
///
/// # Errors
///
/// [`CommandError::Youtube`] when the notice file cannot be written.
#[tauri::command]
#[specta::specta]
pub(crate) fn youtube_accept_notice(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(youtube_for(&state)?.accept_notice()?)
}

/// Reads one public YouTube playlist, mix or video with the user's own `yt-dlp`.
///
/// The URL is validated and never passed to the process; the runner receives a canonical URL built
/// from the validated playlist, mix or video id. Demo mode answers from the synthetic fixture and
/// starts no process.
///
/// # Errors
///
/// [`CommandError::YoutubeInvalidUrl`] for a link that is not an allow-listed public playlist, mix
/// or video,
/// [`CommandError::YoutubeNoticeRequired`] before the notice,
/// [`CommandError::YoutubeToolMissing`] when `yt-dlp` or `ffmpeg` is missing, and
/// [`CommandError::Youtube`] for a process or parse failure.
#[tauri::command]
#[specta::specta]
pub(crate) async fn youtube_resolve_playlist(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> CommandResult<YoutubePlaylist> {
    let state = shared(&state);
    Ok(youtube_for(&state)?.resolve_playlist(&url).await?)
}

/// Downloads the checked videos into the app-local library, emitting progress per video.
///
/// The command returns when the batch is over, with one result per requested id. It does not touch
/// the watch: a later `upload_library_track` sends the finished files. Only one batch may run; a
/// second is refused until the first finishes or `youtube_cancel_download` stops it.
///
/// # Errors
///
/// [`CommandError::YoutubeNoticeRequired`], [`CommandError::YoutubeToolMissing`], the download's
/// own [`CommandError::Youtube`] failures, or the busy refusal when a batch is already running.
#[tauri::command]
#[specta::specta]
pub(crate) async fn youtube_download(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    downloads: State<'_, Arc<YoutubeDownloads>>,
    request: YoutubeDownloadRequest,
) -> CommandResult<YoutubeDownloadResult> {
    let state = shared(&state);
    let youtube = youtube_for(&state)?;
    let control = Arc::clone(downloads.inner());
    let _guard = control.begin()?;
    let result = youtube
        .download(
            &request,
            &control,
            &mut |progress: YoutubeDownloadProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?;
    Ok(result)
}

/// Asks the running download batch to stop.
///
/// # Errors
///
/// Never; a batch that already finished is a no-op.
#[tauri::command]
#[specta::specta]
pub(crate) fn youtube_cancel_download(
    downloads: State<'_, Arc<YoutubeDownloads>>,
) -> CommandResult<()> {
    downloads.cancel();
    Ok(())
}

/* ------------------------------------------------------------------ spotify */

/// The Spotify service for the current app data directory and demo mode.
///
/// It shares the app-local music library with the YouTube source; only the cache directory and the
/// notice file are its own.
pub(crate) fn spotify_for(state: &Arc<AppState>) -> CommandResult<Spotify> {
    let (library_root, cache_root) = state.with_database(|database| {
        let root = database.data_dir();
        Ok((
            root.join(crate::providers::youtube::LIBRARY_DIRECTORY),
            root.join(crate::providers::spotify::SPOTIFY_CACHE_DIRECTORY),
        ))
    })?;
    Ok(Spotify::new(
        library_root,
        cache_root,
        crate::providers::store::ProviderStore::default_spotify(),
        state.is_demo(),
    ))
}

/// Tool discovery and the one-time Spotify notice state. Makes no request and starts no process.
///
/// # Errors
///
/// [`CommandError::Spotify`] when the notice file cannot be read.
#[tauri::command]
#[specta::specta]
pub(crate) fn spotify_tool_status(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<SpotifyToolStatus> {
    let state = shared(&state);
    Ok(spotify_for(&state)?.status()?)
}

/// Records the one-time Spotify notice and returns the new tool status.
///
/// The notice names spotDL, Spotify and YouTube, says that the audio comes from YouTube, that
/// matches can be wrong, and that the user is responsible for having the right to the content. The
/// backend refuses every resolve and download until the flag is stored.
///
/// # Errors
///
/// [`CommandError::Spotify`] when the notice file cannot be written.
#[tauri::command]
#[specta::specta]
pub(crate) fn spotify_accept_notice(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<SpotifyToolStatus> {
    let state = shared(&state);
    Ok(spotify_for(&state)?.accept_notice()?)
}

/// Resolves one public Spotify playlist, album or track link with the user's own `spotdl`.
///
/// The link is validated and never passed to the process; spotDL receives a URL rebuilt from the
/// id. While spotDL reads the list, `spotify-resolve-progress` carries its phase and the matched /
/// total song counts; the parser drops every song name, artist and URL. Each match is then probed
/// with `yt-dlp -J` for its YouTube title and duration so the panel can show a duration mismatch.
/// Only one link resolves at a time; `spotify_cancel_resolve` kills the running spotDL process
/// group and the resolve returns [`CommandError::SpotifyCancelled`]. Demo mode answers from the
/// synthetic fixture and starts no process.
///
/// # Errors
///
/// [`CommandError::SpotifyInvalidUrl`] for a refused link, [`CommandError::SpotifyNoticeRequired`]
/// before the notice, [`CommandError::SpotifyToolMissing`] when `spotdl`, `yt-dlp` or `ffmpeg` is
/// missing, [`CommandError::Spotify`] for a process or parse failure, and
/// [`CommandError::SpotifyCancelled`] when the user stopped the read.
#[tauri::command]
#[specta::specta]
pub(crate) async fn spotify_resolve(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    resolves: State<'_, Arc<SpotifyResolves>>,
    url: String,
) -> CommandResult<SpotifyResolveResult> {
    let state = shared(&state);
    let control = Arc::clone(resolves.inner());
    let guard = control.begin()?;
    Ok(spotify_for(&state)?
        .resolve(
            &url,
            guard.control(),
            &mut |progress: SpotifyResolveProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?)
}

/// Asks the running Spotify read to stop.
///
/// It sets the resolve's cancellation flag and kills the spotDL child's process group, so spotDL's
/// own children stop with it. Its temporary save file and private environment are removed by the
/// resolver's guards. A read that already finished is a no-op.
///
/// # Errors
///
/// Never.
#[tauri::command]
#[specta::specta]
pub(crate) fn spotify_cancel_resolve(
    resolves: State<'_, Arc<SpotifyResolves>>,
) -> CommandResult<()> {
    resolves.cancel();
    Ok(())
}

/// Downloads the checked Spotify rows through the existing YouTube runner.
///
/// Progress arrives on the existing `youtube-download-progress` event, keyed by the matched YouTube
/// video id. The command returns one result per requested Spotify row. Only one batch may run across
/// both sources; `youtube_cancel_download` stops either.
///
/// # Errors
///
/// [`CommandError::SpotifyNoticeRequired`], [`CommandError::SpotifyToolMissing`], the download's own
/// [`CommandError::Spotify`] failures, or the busy refusal when a batch is already running.
#[tauri::command]
#[specta::specta]
pub(crate) async fn spotify_download(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    downloads: State<'_, Arc<YoutubeDownloads>>,
    request: SpotifyDownloadRequest,
) -> CommandResult<SpotifyDownloadResult> {
    let state = shared(&state);
    let spotify = spotify_for(&state)?;
    let control = Arc::clone(downloads.inner());
    let _guard = control.begin().map_err(|_| {
        CommandError::Spotify(
            "A download is already running. Wait for it to finish or cancel it.".to_owned(),
        )
    })?;
    let result = spotify
        .download(
            &request,
            &control,
            &mut |progress: YoutubeDownloadProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?;
    Ok(result)
}

/* ------------------------------------------------------------ apple music */

/// The Apple Music service for the current app data directory and demo mode.
///
/// It shares the app-local music library with the YouTube and Spotify sources; only the cache
/// directory and the notice file are its own.
pub(crate) fn apple_music_for(state: &Arc<AppState>) -> CommandResult<AppleMusic> {
    let (library_root, cache_root) = state.with_database(|database| {
        let root = database.data_dir();
        Ok((
            root.join(crate::providers::youtube::LIBRARY_DIRECTORY),
            root.join(crate::providers::apple_music::APPLE_MUSIC_CACHE_DIRECTORY),
        ))
    })?;
    Ok(AppleMusic::new(
        library_root,
        cache_root,
        crate::providers::apple_music::notice_store(),
        state.is_demo(),
    ))
}

/// Tool discovery and the one-time Apple Music notice state. Makes no request and starts no
/// process. The shape is the YouTube source's: both sources need `yt-dlp` and `ffmpeg`.
///
/// # Errors
///
/// [`CommandError::Provider`] when the notice file cannot be read.
#[tauri::command]
#[specta::specta]
pub(crate) fn apple_music_tool_status(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(apple_music_for(&state)?.status()?)
}

/// Records the one-time Apple Music notice and returns the new tool status.
///
/// The notice names Apple Music, YouTube and the user's own `yt-dlp`, says the audio comes from
/// YouTube, that matches can be wrong, that subscription downloads are DRM-protected and out of
/// scope, and that the user is responsible for having the right to the content. The backend
/// refuses every read and download until the flag is stored.
///
/// # Errors
///
/// [`CommandError::Provider`] when the notice file cannot be written.
#[tauri::command]
#[specta::specta]
pub(crate) fn apple_music_accept_notice(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(apple_music_for(&state)?.accept_notice()?)
}

/// Reads one public Apple Music playlist or album page and matches each track on YouTube.
///
/// The link is validated and never passed to a process; the page request uses the canonical URL
/// rebuilt from the validated storefront, kind, slug and id. The page's schema.org document is read
/// first, with the web player's serialized data as the fallback. Each track becomes one metadata
/// search (`ytsearch5:<artist> - <title>`) four at a time; `apple-music-resolve-progress` carries
/// phases and counts only. Demo mode answers from the synthetic fixture and starts no process.
///
/// # Errors
///
/// [`CommandError::Provider`] for a refused link, a missing notice or tool, a request or parse
/// failure, or a page with no tracks.
#[tauri::command]
#[specta::specta]
pub(crate) async fn apple_music_resolve(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    url: String,
) -> CommandResult<AppleMusicResolveResult> {
    let state = shared(&state);
    Ok(apple_music_for(&state)?
        .resolve(&url, &mut |progress: AppleMusicResolveProgress| {
            let _ = progress.emit(&app);
        })
        .await?)
}

/// Downloads the checked Apple Music rows through the existing YouTube runner.
///
/// Progress arrives on the existing `youtube-download-progress` event, keyed by the matched YouTube
/// video id. The command returns one result per requested row. Only one batch may run across the
/// three sources; `youtube_cancel_download` stops any of them.
///
/// # Errors
///
/// [`CommandError::Provider`] for a missing notice or tool, the download's own failures, or the busy
/// refusal when a batch is already running.
#[tauri::command]
#[specta::specta]
pub(crate) async fn apple_music_download(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    downloads: State<'_, Arc<YoutubeDownloads>>,
    request: AppleMusicDownloadRequest,
) -> CommandResult<AppleMusicDownloadResult> {
    let state = shared(&state);
    let apple = apple_music_for(&state)?;
    let control = Arc::clone(downloads.inner());
    let _guard = control.begin().map_err(|_| {
        CommandError::Provider(
            "A download is already running. Wait for it to finish or cancel it.".to_owned(),
        )
    })?;
    let result = apple
        .download(
            &request,
            &control,
            &mut |progress: YoutubeDownloadProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?;
    Ok(result)
}
