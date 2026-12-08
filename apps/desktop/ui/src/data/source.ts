/**
 * The data contract every screen is written against.
 *
 * A Tauri-backed implementation (`tauri.ts`) is selected in `index.ts`; the screens
 * import `dataSource` from `./index` and the types from `./types`, never a concrete module. The
 * interface here is the seam: it names only what the screens need, in display units.
 */

import type { DayMetric } from "./derive";
import type {
  AboutInfo,
  AccountStatus,
  AlarmManageResult,
  AlarmUpdateRequest,
  AppleMusicDownloadRequest,
  AppleMusicDownloadResult,
  AppleMusicResolveProgress,
  AppleMusicResolveResult,
  AreaSyncStatus,
  CapabilityReport,
  ConnectionSnapshot,
  DayDetail,
  DaySummary,
  DemoModelOption,
  DemoStatus,
  DeviceInfo,
  DeviceSummary,
  ExportFile,
  ExportFormat,
  IsoDate,
  IsoInstant,
  LibrarySummary,
  MetricId,
  MetricSeries,
  MusicLibrary,
  MusicDeleteRequest,
  MusicDeleteResult,
  MusicUploadProgress,
  MusicUploadRequest,
  MusicUploadResult,
  PairOutcome,
  PairProgress,
  ProviderArchiveItem,
  ProviderDownloadProgress,
  ProviderId,
  ProviderItem,
  ProviderPlaylist,
  ProviderStatus,
  ProviderUploadRequest,
  RangeKey,
  SleepConsistency,
  SleepNight,
  SourceStatus,
  SpotifyDownloadRequest,
  SpotifyDownloadResult,
  SpotifyResolveProgress,
  SpotifyResolveResult,
  SpotifyToolStatus,
  StartupStatus,
  SyncProgress,
  SyncRequest,
  SyncRun,
  TraceEvent,
  WatchfaceManageRequest,
  WatchfaceManageResult,
  WorkoutDetail,
  WorkoutSummary,
  YoutubeDownloadProgress,
  YoutubeDownloadRequest,
  YoutubeDownloadResult,
  YoutubePlaylist,
  YoutubeToolStatus,
} from "./types";

export interface DataSource {
  /** The app's clock, in the watch's local offset. Screens format relative times against it. */
  now(): IsoInstant;

  /**
   * Opens an external HTTPS link in the system browser. The app window never navigates away from
   * the bundle; the Tauri navigation guard denies that, and this is the explicit route.
   */
  openExternal(url: string): Promise<void>;

  /* watch and link */
  listDevices(): Promise<DeviceSummary[]>;
  connection(): Promise<ConnectionSnapshot>;
  /** Fires when the link state changes. Returns an unsubscribe function. */
  onConnectionChange(listener: (snapshot: ConnectionSnapshot) => void): () => void;
  /** The remembered watch, the startup setting and this session's check result. */
  startupStatus(): Promise<StartupStatus>;
  /**
   * Runs the one read-only authenticated check. `manual` is an explicit recovery action and runs
   * even when the automatic setting is off. It never pairs or syncs.
   */
  startupCheck(manual?: boolean): Promise<StartupStatus>;
  /** Turns the automatic startup check on or off. */
  setStartupCheck(enabled: boolean): Promise<StartupStatus>;
  /** Whether reads come from the simulator or the watch. */
  demoStatus(): Promise<DemoStatus>;
  /** The simulator models the demo picker offers. */
  demoModels(): Promise<DemoModelOption[]>;
  /**
   * Switches between the simulator and the watch. Enabling demo seeds its throwaway store when it
   * is empty; the caller must invalidate its queries afterwards, because every screen now reads a
   * different store.
   */
  setDemoMode(enabled: boolean, model?: string): Promise<DemoStatus>;

  /* Huawei account */
  /** The configured account, masked, with its source and affected saved pairings. */
  accountStatus(): Promise<AccountStatus>;
  /**
   * Stores the app's account id. `confirmed` is required when a saved pairing belongs to another
   * id; the backend refuses the change without it.
   */
  setAccountId(userId: string, confirmed: boolean): Promise<AccountStatus>;
  /** Removes the app value, so the environment or nearest `.env` applies again. */
  clearAccountId(): Promise<AccountStatus>;

  /* sync */
  startSync(request: SyncRequest): Promise<SyncRun>;
  cancelSync(): Promise<void>;
  onSyncProgress(listener: (progress: SyncProgress) => void): () => void;
  syncLog(limit: number): Promise<SyncRun[]>;
  /** The last finished run of every area, from the store (not just the recent log). */
  syncStatus(): Promise<AreaSyncStatus[]>;
  /**
   * The durable read status of basic sleep, detailed sleep and stress.
   *
   * This is separate from `syncStatus`: one Files run can leave detailed sleep stored while its
   * stress sub-read failed, and a later failure must not erase an earlier successful read.
   */
  sourceStatus(): Promise<SourceStatus[]>;

  /* health */
  daySummary(date: IsoDate): Promise<DaySummary>;
  /** One day at minute resolution: stored minutes, stress, the night and workout spans. */
  dayDetail(date: IsoDate): Promise<DayDetail>;
  /** Daily or monthly buckets for one metric, aggregated by `derive.aggregateMetric`. */
  metricSeries(metric: MetricId, range: RangeKey): Promise<MetricSeries>;
  /**
   * The raw per-day rows for a date window, so several metrics can share one read.
   *
   * Trends asks for its 30-day window once and runs `derive.aggregateMetric` over the same rows for
   * every measure and for the week chart. A screen that only needs one series keeps using
   * `metricSeries`; both paths read the same store command.
   */
  dailyMetrics(from: IsoDate, to: IsoDate): Promise<DayMetric[]>;
  sleepConsistency(limit: number): Promise<SleepConsistency>;
  sleepNights(limit: number): Promise<SleepNight[]>;
  /** Rejects when the dictionary file did not cover that night. */
  sleepNight(date: IsoDate): Promise<SleepNight>;

  workouts(): Promise<WorkoutSummary[]>;
  workout(id: string): Promise<WorkoutDetail>;
  /**
   * Saves one workout to HuaBridge's private exports folder. The command chooses the folder;
   * the screen never supplies a path. GPX rejects a workout without usable GPS points.
   */
  exportWorkout(id: string, format: ExportFormat): Promise<ExportFile>;
  /**
   * Saves the daily rows for `from`..`to` inclusive (the same query the Trends chart reads).
   * Missing measurements are empty CSV cells, and every header names its unit.
   */
  exportDailyMetrics(from: IsoDate, to: IsoDate): Promise<ExportFile>;
  /** Reveals the one backend-chosen exports folder in the system file manager. */
  revealExports(): Promise<void>;

  /* watch */
  deviceInfo(): Promise<DeviceInfo>;
  capabilities(): Promise<CapabilityReport>;
  /** Stored music: capabilities, tracks and playlists. */
  music(): Promise<MusicLibrary>;
  /**
   * Uploads one music file. A real watch needs `request.confirmed`; the simulator does not.
   * Progress arrives through `onProgress`, the result after the watch's completion step.
   */
  uploadMusic(
    request: MusicUploadRequest,
    onProgress: (progress: MusicUploadProgress) => void,
  ): Promise<MusicUploadResult>;
  /**
   * Deletes selected songs and playlists from the watch's music storage.
   *
   * A real watch needs `request.confirmed`; the simulator does not. Resolves with the ids the
   * watch acknowledged. The caller removes those rows from its cached snapshot and marks it
   * changed after the last read; this never opens a second connection to re-read the list.
   */
  deleteMusic(request: MusicDeleteRequest): Promise<MusicDeleteResult>;
  /**
   * Activates or deletes one installed watchface (`27/03`).
   *
   * A real watch needs `request.confirmed`; the simulator does not. The backend re-reads the list
   * on the same connection and writes it to the watchfaces cache, so a `deviceInfo()` refetch after
   * the command shows the new state. A watch refusal rejects with its message, which the dialog
   * shows inline.
   */
  manageWatchface(request: WatchfaceManageRequest): Promise<WatchfaceManageResult>;
  /**
   * Changes one existing event alarm (`08/01`): time, enabled flag and repeat days only.
   *
   * A real watch needs `request.confirmed`; the simulator does not. The backend reads the list
   * fresh, refuses a target that changed since `expected`, writes the full list with every other
   * alarm preserved, and reads it back before resolving. A timeout or a readback that disagrees
   * rejects as unconfirmed and is never retried. The caller refetches `deviceInfo()` afterwards.
   */
  updateAlarm(request: AlarmUpdateRequest): Promise<AlarmManageResult>;

  /* music providers (Pocket Casts) */
  /** Account state and the one-time network consent. Never a token. */
  providerStatus(provider: ProviderId): Promise<ProviderStatus>;
  /** Records the one-time network notice; no request is made before it. */
  acceptProviderNotice(provider: ProviderId): Promise<ProviderStatus>;
  /** Signs in with a password account. Google/Apple-only accounts have no password. */
  pocketCastsSignIn(email: string, password: string): Promise<ProviderStatus>;
  /** Forgets the saved token but keeps the consent. */
  providerSignOut(provider: ProviderId): Promise<ProviderStatus>;
  providerSubscriptions(provider: ProviderId): Promise<ProviderItem[]>;
  providerPodcastEpisodes(provider: ProviderId, podcastId: string): Promise<ProviderItem[]>;
  providerNewReleases(provider: ProviderId): Promise<ProviderItem[]>;
  providerUpNext(provider: ProviderId): Promise<ProviderItem[]>;
  /** Manual and smart playlists, without their episodes. */
  providerPlaylists(provider: ProviderId): Promise<ProviderPlaylist[]>;
  /** One playlist's episodes; a smart playlist is evaluated by the backend. */
  providerPlaylistEpisodes(provider: ProviderId, playlistId: string): Promise<ProviderItem[]>;
  /**
   * Archives (`archive: true`) or restores episodes in the user's Pocket Casts account.
   * Never touches the watch; the panel confirms first and offers Undo.
   */
  providerArchiveEpisodes(
    provider: ProviderId,
    items: ProviderArchiveItem[],
    archive: boolean,
  ): Promise<void>;
  /**
   * Downloads one episode to a temporary file, then uploads it through the ordinary watch path.
   * The backend claims the watch operation before the download starts.
   */
  uploadProviderEpisode(
    request: ProviderUploadRequest,
    onDownloadProgress: (progress: ProviderDownloadProgress) => void,
    onProgress: (progress: MusicUploadProgress) => void,
  ): Promise<MusicUploadResult>;

  /* YouTube source (desktop only) */
  /**
   * Tool discovery and the one-time notice state. Makes no request and starts no process.
   * The panel reads this first: a missing `yt-dlp`/`ffmpeg` is a state, not an error.
   */
  youtubeToolStatus(): Promise<YoutubeToolStatus>;
  /** Records the one-time YouTube notice; every YouTube read and download refuses before it. */
  youtubeAcceptNotice(): Promise<YoutubeToolStatus>;
  /**
   * Validates and reads one public playlist with the user's own `yt-dlp`.
   * Private/Liked playlists (cookies) are out of scope.
   */
  youtubeResolvePlaylist(url: string): Promise<YoutubePlaylist>;
  /**
   * Downloads the checked videos into the app-local library and reports one result per id.
   * Progress arrives through `onProgress`; the watch is not touched until `uploadLibraryTrack`.
   */
  youtubeDownload(
    request: YoutubeDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ): Promise<YoutubeDownloadResult>;
  /** Asks the running batch to stop; a finished batch is a no-op. Also stops a Spotify batch. */
  youtubeCancelDownload(): Promise<void>;

  /* Spotify source (desktop only) */
  /**
   * Tool discovery and the one-time Spotify notice state. Makes no request and starts no process.
   * A missing spotDL/yt-dlp/ffmpeg is a state, not an error.
   */
  spotifyToolStatus(): Promise<SpotifyToolStatus>;
  /** Records the one-time Spotify notice; every resolve and download refuses before it. */
  spotifyAcceptNotice(): Promise<SpotifyToolStatus>;
  /**
   * Validates and resolves one public Spotify playlist, album or track with the user's own spotDL.
   * The audio is always the matched YouTube video; nothing is downloaded here. Progress arrives
   * through `onProgress` and carries phases and integer counts only.
   */
  spotifyResolve(
    url: string,
    onProgress: (progress: SpotifyResolveProgress) => void,
  ): Promise<SpotifyResolveResult>;
  /**
   * Stops the running Spotify read. The backend kills spotDL's process group and the pending
   * `spotifyResolve` rejects with the distinct cancelled sentence; a finished read is a no-op.
   */
  spotifyCancelResolve(): Promise<void>;
  /**
   * Downloads the checked rows through the existing YouTube runner. Progress uses the same
   * `youtubeDownloadProgress` event, keyed by the matched video id.
   */
  spotifyDownload(
    request: SpotifyDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ): Promise<SpotifyDownloadResult>;

  /* Apple Music source (desktop only) */
  /**
   * Tool discovery and the one-time Apple Music notice state. Makes no request and starts no
   * process. The shape is the YouTube source's: both sources need yt-dlp and ffmpeg.
   */
  appleMusicToolStatus(): Promise<YoutubeToolStatus>;
  /** Records the one-time Apple Music notice; every read and download refuses before it. */
  appleMusicAcceptNotice(): Promise<YoutubeToolStatus>;
  /**
   * Reads one public Apple Music playlist or album page, then matches each track with the user's
   * own yt-dlp. Progress carries phases and integer counts only; nothing is downloaded here.
   */
  appleMusicResolve(
    url: string,
    onProgress: (progress: AppleMusicResolveProgress) => void,
  ): Promise<AppleMusicResolveResult>;
  /**
   * Downloads the checked rows through the existing YouTube runner. Progress uses the same
   * `youtubeDownloadProgress` event, keyed by the matched video id.
   */
  appleMusicDownload(
    request: AppleMusicDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ): Promise<AppleMusicDownloadResult>;

  /** The app-local library, with `onWatch` reconciled against the cached watch list. */
  libraryTracks(): Promise<LibrarySummary>;
  /** Deletes library tracks and their files. This never touches the watch. */
  libraryDelete(ids: string[]): Promise<LibrarySummary>;
  /**
   * Sends one library track to the watch through the ordinary music upload: one confirmation,
   * one connection, the same progress event and result as Files.
   */
  uploadLibraryTrack(
    id: string,
    confirmed: boolean,
    experimentalConfirmed: boolean,
    onProgress: (progress: MusicUploadProgress) => void,
  ): Promise<MusicUploadResult>;

  /* diagnostics */
  traceEvents(afterSeq: number): Promise<TraceEvent[]>;
  onTraceEvent(listener: (event: TraceEvent) => void): () => void;

  /* pairing */
  /**
   * The paired watches plus one nearby search, for a watch macOS has never paired.
   *
   * A found watch this computer has no credential for comes back as `nearby` and goes through the
   * ordinary `pair` flow. The search runs only when the user asks; it takes about ten seconds.
   */
  scanNearbyDevices(): Promise<DeviceSummary[]>;
  pair(deviceId: string, onProgress: (progress: PairProgress) => void): Promise<PairOutcome>;

  /* about */
  /** The running bundle's name, version, licence and source repository. */
  about(): Promise<AboutInfo>;
  /**
   * The third-party notices shipped in the bundle's resource directory. The command takes no path:
   * it can only read `THIRD_PARTY_NOTICES.md` (with a development fallback to the checkout).
   */
  thirdPartyNotices(): Promise<string>;
}

/** A data source failure the screens can show in a panel's error state. */
export class DataSourceError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "DataSourceError";
  }
}

export function errorMessage(error: unknown): string {
  if (error instanceof Error && error.message.trim().length > 0) return error.message;
  return "The read failed without a message.";
}

/**
 * True for the command boundary's `CommandError::NotRead` sentence.
 *
 * The Rust error reaches the webview as its message string only (`src-tauri/src/error.rs`
 * serializes `Display`): `The <area> read has not been made for this watch.` A screen uses this to
 * show the "not read yet" empty state instead of an error, because nothing failed — the watch was
 * simply never asked. The phrase is the one stable part of that sentence.
 */
export function isNotReadError(error: unknown): boolean {
  return errorMessage(error).includes("read has not been made for this watch");
}

/**
 * True for the command boundary's `CommandError::SpotifyCancelled` sentence.
 *
 * A cancelled Spotify read is a state, not a failure: the panel returns to idle with a quiet note
 * instead of error styling. The sentence is the one stable part of the serialized error.
 */
export function isSpotifyReadCancelled(error: unknown): boolean {
  return errorMessage(error) === "The Spotify read was cancelled.";
}
