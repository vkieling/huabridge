/**
 * The Tauri-backed `DataSource`.
 *
 * Every command result is a Rust DTO from `src/bindings.ts`; this module maps the three payloads
 * that are not final view models (daily metrics, one workout, a sleep night's string-dispatched
 * source) onto `types.ts`, reusing `derive.ts` for the arithmetic the screens already trust:
 * `aggregateMetric` for trends, `buildSplits`/`buildZones` for a workout, and
 * `summarizeConsistency` for the sleep window.
 *
 * No screen imports this file directly; `index.ts` selects it when the page runs inside Tauri.
 */

import { commands, events } from "../bindings";
import type {
  AccountStatus,
  AlarmManageResult,
  AlarmUpdateRequest,
  AppleMusicDownloadRequest,
  AppleMusicDownloadResult,
  AppleMusicResolveProgress,
  AppleMusicResolveResult,
  AreaId,
  AreaProgress,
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
  HrZoneMethod,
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
  WorkoutSample,
  WorkoutSummary,
  YoutubeDownloadProgress,
  YoutubeDownloadRequest,
  YoutubeDownloadResult,
  YoutubePlaylist,
  YoutubeToolStatus,
} from "./types";
import {
  aggregateMetric,
  buildSplits,
  buildZones,
  summarizeConsistency,
  zoneConfigFromPrefs,
  type DayMetric,
} from "./derive";
import { DataSourceError, type DataSource } from "./source";
import { addDays, isoDateOf } from "./format";
import { getPrefs } from "../lib/prefs";

/** The Rust side serializes the account source as a string; the screens use the closed union. */
function toAccountStatus(status: Awaited<ReturnType<typeof commands.accountStatus>>): AccountStatus {
  return { ...status, source: status.source as AccountStatus["source"] };
}

/** One failed command becomes the message a screen prints in its error panel. */
function failure(error: unknown): never {
  if (error instanceof Error) throw new DataSourceError(error.message);
  if (typeof error === "string" && error.trim().length > 0) throw new DataSourceError(error);
  throw new DataSourceError("The app command failed without a message.");
}

/** Runs a command and normalises its rejection. */
async function call<T>(promise: Promise<T>): Promise<T> {
  try {
    return await promise;
  } catch (error) {
    failure(error);
  }
}

/** The local instant with an explicit offset, so `format.ts` parses it as local time. */
function localNow(): IsoInstant {
  const now = new Date();
  const pad = (value: number) => String(value).padStart(2, "0");
  const offset = -now.getTimezoneOffset();
  const sign = offset >= 0 ? "+" : "-";
  const absolute = Math.abs(offset);
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}T${pad(now.getHours())}:${pad(
    now.getMinutes(),
  )}:${pad(now.getSeconds())}${sign}${pad(Math.floor(absolute / 60))}:${pad(absolute % 60)}`;
}

/** A listener subscription whose unlisten promise may still be pending at unsubscribe time. */
function subscribe<T>(listen: (handler: (event: { payload: T }) => void) => Promise<() => void>, handler: (payload: T) => void): () => void {
  let unlisten: (() => void) | null = null;
  let disposed = false;
  void listen((event) => handler(event.payload))
    .then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    })
    .catch(() => {
      // The window is closing or the event bridge is gone; nothing to unsubscribe.
    });
  return () => {
    disposed = true;
    unlisten?.();
    unlisten = null;
  };
}

type WireAreaProgress = Awaited<ReturnType<typeof commands.syncLog>>[number]["areas"][number];
type WireSyncRun = Awaited<ReturnType<typeof commands.syncLog>>[number];
type WireSyncProgress = Parameters<Parameters<typeof events.syncProgress.listen>[0]>[0]["payload"];
type WireUploadProgress = Parameters<Parameters<typeof events.musicUploadProgress.listen>[0]>[0]["payload"];

/** The generated event carries a free-form stage string; the screens use the closed union. */
function toUploadProgress(progress: WireUploadProgress): MusicUploadProgress {
  return {
    stage: progress.stage as MusicUploadProgress["stage"],
    sent: progress.sent,
    total: progress.total,
    elapsedMs: progress.elapsedMs,
    connection: progress.connection,
    maxConnections: progress.maxConnections,
    fraction: progress.fraction ?? 0,
  };
}

/** The Rust side names areas as strings; the request only ever sends these ten. */
function toAreaProgress(area: WireAreaProgress): AreaProgress {
  return { ...area, area: area.area as AreaId };
}

function toSyncRun(run: WireSyncRun): SyncRun {
  return { ...run, areas: run.areas.map(toAreaProgress) };
}

function toSyncProgress(progress: WireSyncProgress): SyncProgress {
  return { ...progress, areas: progress.areas.map(toAreaProgress) };
}

/** Narrows the store's outcome string to the view model's union. */
function toSyncOutcome(value: string | null): AreaSyncStatus["outcome"] {
  return value === "ok" || value === "skipped" || value === "error" ? value : null;
}

/** The trends window length each range covers. */
function windowDays(range: RangeKey): number {
  return range === "week" ? 7 : range === "year" ? 400 : 30;
}

/** The Rust daily row is already the view model's shape; this keeps the mapping in one place. */
function toDayMetric(row: Awaited<ReturnType<typeof commands.dailyMetrics>>[number]): DayMetric {
  return {
    date: row.date,
    steps: row.steps,
    kcal: row.kcal,
    distanceMeters: row.distanceMeters,
    stepsRecorded: row.stepsRecorded,
    kcalRecorded: row.kcalRecorded,
    distanceRecorded: row.distanceRecorded,
    heartRateAvg: row.heartRateAvg,
    restingHeartRate: row.restingHeartRate,
    stressAvg: row.stressAvg,
    spo2Avg: row.spo2Avg,
    sleepScore: row.sleepScore,
  };
}

async function readDailyMetrics(from: string, to: string): Promise<DayMetric[]> {
  const rows = await call(commands.dailyMetrics(from, to));
  return rows.map(toDayMetric);
}

/** Maps the Rust sleep document to the view model's discriminated source strings. */
function toSleepNight(night: Awaited<ReturnType<typeof commands.sleepNight>>): SleepNight {
  return {
    ...night,
    source: night.source === "basic" ? "basic" : "dictionary",
    stageSource: night.stageSource === "truSleep" ? "truSleep" : "basic",
  };
}

export const tauriSource: DataSource = {
  now: localNow,

  async openExternal(url: string): Promise<void> {
    await call(commands.openExternalUrl(url));
  },

  async listDevices(): Promise<DeviceSummary[]> {
    return call(commands.listDevices());
  },

  async connection(): Promise<ConnectionSnapshot> {
    return call(commands.connection());
  },

  onConnectionChange(listener: (snapshot: ConnectionSnapshot) => void): () => void {
    return subscribe(events.connectionChange.listen, listener);
  },

  async startupStatus(): Promise<StartupStatus> {
    return call(commands.startupStatus());
  },

  async startupCheck(manual = false): Promise<StartupStatus> {
    return call(commands.startupCheck(manual));
  },

  async setStartupCheck(enabled: boolean): Promise<StartupStatus> {
    return call(commands.setStartupCheck(enabled));
  },

  async demoStatus(): Promise<DemoStatus> {
    return call(commands.demoStatus());
  },

  async demoModels(): Promise<DemoModelOption[]> {
    return call(commands.demoModels());
  },

  async setDemoMode(enabled: boolean, model?: string): Promise<DemoStatus> {
    return call(commands.setDemoMode(enabled, model ?? null));
  },

  async accountStatus(): Promise<AccountStatus> {
    return call(commands.accountStatus()).then(toAccountStatus);
  },

  async setAccountId(userId: string, confirmed: boolean): Promise<AccountStatus> {
    return call(commands.setAccountId(userId, confirmed)).then(toAccountStatus);
  },

  async clearAccountId(): Promise<AccountStatus> {
    return call(commands.clearAccountId()).then(toAccountStatus);
  },

  async startSync(request: SyncRequest): Promise<SyncRun> {
    return call(commands.startSync(request)).then(toSyncRun);
  },

  async cancelSync(): Promise<void> {
    await call(commands.cancelSync());
  },

  onSyncProgress(listener: (progress: SyncProgress) => void): () => void {
    return subscribe(events.syncProgress.listen, (progress) => listener(toSyncProgress(progress)));
  },

  async syncLog(limit: number): Promise<SyncRun[]> {
    return call(commands.syncLog(limit)).then((runs) => runs.map(toSyncRun));
  },

  async syncStatus(): Promise<AreaSyncStatus[]> {
    const rows = await call(commands.syncStatus());
    return rows.map((row) => ({
      ...row,
      area: row.area as AreaId,
      outcome: toSyncOutcome(row.outcome),
    }));
  },

  async sourceStatus(): Promise<SourceStatus[]> {
    return call(commands.sourceStatus());
  },

  async daySummary(date: IsoDate): Promise<DaySummary> {
    return call(commands.daySummary(date));
  },

  async dayDetail(date: IsoDate): Promise<DayDetail> {
    const detail = await call(commands.dayDetail(date));
    return {
      ...detail,
      sleep: detail.sleep ? toSleepNight(detail.sleep) : null,
    };
  },

  async metricSeries(metric: MetricId, range: RangeKey): Promise<MetricSeries> {
    const today = isoDateOf(localNow());
    const from = addDays(today, -(windowDays(range) - 1));
    const days = await readDailyMetrics(from, today);
    return aggregateMetric(days, metric, range);
  },

  async dailyMetrics(from: IsoDate, to: IsoDate): Promise<DayMetric[]> {
    return readDailyMetrics(from, to);
  },

  async sleepConsistency(limit: number): Promise<SleepConsistency> {
    const nights = await call(commands.sleepNights(limit)).then((rows) => rows.map(toSleepNight));
    return summarizeConsistency(nights);
  },

  async sleepNights(limit: number): Promise<SleepNight[]> {
    return call(commands.sleepNights(limit)).then((rows) => rows.map(toSleepNight));
  },

  async sleepNight(date: IsoDate): Promise<SleepNight> {
    return call(commands.sleepNight(date)).then(toSleepNight);
  },

  async workouts(): Promise<WorkoutSummary[]> {
    return call(commands.workouts());
  },

  async exportWorkout(id: string, format: ExportFormat): Promise<ExportFile> {
    return call(commands.exportWorkout(id, format));
  },

  async exportDailyMetrics(from: IsoDate, to: IsoDate): Promise<ExportFile> {
    return call(commands.exportDailyMetrics(from, to));
  },

  async revealExports(): Promise<void> {
    await call(commands.revealExports());
  },

  async workout(id: string): Promise<WorkoutDetail> {
    const payload = await call(commands.workout(id));
    const samples: WorkoutSample[] = payload.samples.map((sample) => ({
      t: sample.t,
      heartRate: sample.heartRate,
      speedMps: sample.speedMps,
      altitudeMeters: sample.altitudeMeters,
      cadence: sample.cadence,
    }));
    // Read the recorded method through a narrow cast so this compiles against bindings from
    // before and after the field was added.
    const summary = payload.summary as typeof payload.summary & {
      hrZoneMethod?: HrZoneMethod | null;
    };
    const zones = buildZones(
      samples,
      zoneConfigFromPrefs(getPrefs(), {
        recordedMethod: summary.hrZoneMethod ?? null,
        observedMaxHeartRate: payload.hrMaxBaseline,
        sessionMaxHeartRate: payload.summary.maxHeartRate,
        autoRestingHeartRate: payload.summary.minHeartRate,
        postureType: summary.postureType ?? null,
        workoutKind: summary.kind,
      }),
    );
    return {
      ...payload.summary,
      splits: buildSplits(samples),
      zones: zones.zones,
      hrZoneMethod: zones.hrZoneMethod,
      hrZoneMethodSource: zones.hrZoneMethodSource,
      recordedHrZoneMethod: zones.recordedHrZoneMethod,
      hrMaxSource: zones.hrMaxSource,
      restingHrSource: zones.restingHrSource,
      hrMaxReference: zones.hrMaxReference,
      hrMaxCorrection: zones.hrMaxCorrection,
      restingHrReference: zones.restingHrReference,
      samples,
      route: payload.route,
      sections: payload.sections,
      elevation: payload.elevation,
      vo2MaxBaseline: payload.vo2MaxBaseline,
      hrMaxBaseline: payload.hrMaxBaseline,
      export: {
        gpx: payload.export.gpx,
        tcx: payload.export.tcx,
        tcxReason: payload.export.tcxReason ?? null,
      },
      notes: payload.notes,
    };
  },

  async deviceInfo(): Promise<DeviceInfo> {
    const info = await call(commands.deviceInfo());
    return {
      ...info,
      settings: info.settings.map((group) => ({
        ...group,
        rows: group.rows.map((row) => ({
          label: row.label,
          value: row.value,
          ...(row.hint === null || row.hint === undefined ? {} : { hint: row.hint }),
        })),
      })),
    };
  },

  async capabilities(): Promise<CapabilityReport> {
    return call(commands.capabilities());
  },

  async music(): Promise<MusicLibrary> {
    return call(commands.music());
  },

  async uploadMusic(
    request: MusicUploadRequest,
    onProgress: (progress: MusicUploadProgress) => void,
  ): Promise<MusicUploadResult> {
    const stop = subscribe(events.musicUploadProgress.listen, (progress: WireUploadProgress) =>
      onProgress(toUploadProgress(progress)),
    );
    try {
      return await call(
        commands.uploadMusic(
          request.fileName,
          Array.from(request.data),
          request.title,
          request.artist,
          request.confirmed,
          request.experimentalConfirmed,
        ),
      );
    } finally {
      stop();
    }
  },

  async providerStatus(provider: ProviderId): Promise<ProviderStatus> {
    return call(commands.providerStatus(provider));
  },

  async acceptProviderNotice(provider: ProviderId): Promise<ProviderStatus> {
    return call(commands.providerAcceptNotice(provider));
  },

  async pocketCastsSignIn(email: string, password: string): Promise<ProviderStatus> {
    return call(commands.pocketcastsSignIn(email, password));
  },

  async providerSignOut(provider: ProviderId): Promise<ProviderStatus> {
    return call(commands.providerSignOut(provider));
  },

  async providerSubscriptions(provider: ProviderId): Promise<ProviderItem[]> {
    return call(commands.providerSubscriptions(provider));
  },

  async providerPodcastEpisodes(
    provider: ProviderId,
    podcastId: string,
  ): Promise<ProviderItem[]> {
    return call(commands.providerPodcastEpisodes(provider, podcastId));
  },

  async providerNewReleases(provider: ProviderId): Promise<ProviderItem[]> {
    return call(commands.providerNewReleases(provider));
  },

  async providerUpNext(provider: ProviderId): Promise<ProviderItem[]> {
    return call(commands.providerUpNext(provider));
  },

  async providerPlaylists(provider: ProviderId): Promise<ProviderPlaylist[]> {
    const playlists = await call(commands.providerPlaylists(provider));
    return playlists.map((playlist) => ({
      ...playlist,
      kind: playlist.kind === "manual" ? "manual" : "smart",
    }));
  },

  async providerPlaylistEpisodes(
    provider: ProviderId,
    playlistId: string,
  ): Promise<ProviderItem[]> {
    return call(commands.providerPlaylistEpisodes(provider, playlistId));
  },

  async providerArchiveEpisodes(
    provider: ProviderId,
    items: ProviderArchiveItem[],
    archive: boolean,
  ): Promise<void> {
    await call(commands.providerArchiveEpisodes(provider, items, archive));
  },

  async uploadProviderEpisode(
    request: ProviderUploadRequest,
    onDownloadProgress: (progress: ProviderDownloadProgress) => void,
    onProgress: (progress: MusicUploadProgress) => void,
  ): Promise<MusicUploadResult> {
    const stopDownload = subscribe(events.providerDownloadProgress.listen, (progress) => {
      if (progress.episodeId === request.episodeId) {
        onDownloadProgress({ ...progress, fraction: progress.fraction ?? 0 });
      }
    });
    const stopUpload = subscribe(events.musicUploadProgress.listen, (progress: WireUploadProgress) =>
      onProgress(toUploadProgress(progress)),
    );
    try {
      return await call(commands.uploadProviderEpisode(request));
    } finally {
      stopDownload();
      stopUpload();
    }
  },

  async deleteMusic(request: MusicDeleteRequest): Promise<MusicDeleteResult> {
    return call(
      commands.deleteMusic(
        request.trackIds,
        request.playlistIds,
        request.confirmed,
        request.experimentalConfirmed,
      ),
    );
  },

  async manageWatchface(request: WatchfaceManageRequest): Promise<WatchfaceManageResult> {
    return call(
      commands.manageWatchface(
        request.fileName,
        request.operation,
        request.confirmed,
        request.experimentalConfirmed,
      ),
    );
  },

  async updateAlarm(request: AlarmUpdateRequest): Promise<AlarmManageResult> {
    return call(
      commands.updateAlarm(
        request.index,
        request.expected,
        request.updated,
        request.confirmed,
      ),
    );
  },

  async youtubeToolStatus(): Promise<YoutubeToolStatus> {
    return call(commands.youtubeToolStatus());
  },

  async youtubeAcceptNotice(): Promise<YoutubeToolStatus> {
    return call(commands.youtubeAcceptNotice());
  },

  async youtubeResolvePlaylist(url: string): Promise<YoutubePlaylist> {
    return call(commands.youtubeResolvePlaylist(url));
  },

  async youtubeDownload(
    request: YoutubeDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ): Promise<YoutubeDownloadResult> {
    const stop = subscribe(events.youtubeDownloadProgress.listen, onProgress);
    try {
      return await call(commands.youtubeDownload(request));
    } finally {
      stop();
    }
  },

  async youtubeCancelDownload(): Promise<void> {
    await call(commands.youtubeCancelDownload());
  },

  async spotifyToolStatus(): Promise<SpotifyToolStatus> {
    return call(commands.spotifyToolStatus());
  },

  async spotifyAcceptNotice(): Promise<SpotifyToolStatus> {
    return call(commands.spotifyAcceptNotice());
  },

  async spotifyResolve(
    url: string,
    onProgress: (progress: SpotifyResolveProgress) => void,
  ): Promise<SpotifyResolveResult> {
    const stop = subscribe(events.spotifyResolveProgress.listen, onProgress);
    try {
      return await call(commands.spotifyResolve(url));
    } finally {
      stop();
    }
  },

  async spotifyCancelResolve(): Promise<void> {
    await call(commands.spotifyCancelResolve());
  },

  async spotifyDownload(
    request: SpotifyDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ): Promise<SpotifyDownloadResult> {
    const stop = subscribe(events.youtubeDownloadProgress.listen, onProgress);
    try {
      return await call(commands.spotifyDownload(request));
    } finally {
      stop();
    }
  },

  async appleMusicToolStatus(): Promise<YoutubeToolStatus> {
    return call(commands.appleMusicToolStatus());
  },

  async appleMusicAcceptNotice(): Promise<YoutubeToolStatus> {
    return call(commands.appleMusicAcceptNotice());
  },

  async appleMusicResolve(
    url: string,
    onProgress: (progress: AppleMusicResolveProgress) => void,
  ): Promise<AppleMusicResolveResult> {
    const stop = subscribe(events.appleMusicResolveProgress.listen, onProgress);
    try {
      return await call(commands.appleMusicResolve(url));
    } finally {
      stop();
    }
  },

  async appleMusicDownload(
    request: AppleMusicDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ): Promise<AppleMusicDownloadResult> {
    const stop = subscribe(events.youtubeDownloadProgress.listen, onProgress);
    try {
      return await call(commands.appleMusicDownload(request));
    } finally {
      stop();
    }
  },

  async libraryTracks(): Promise<LibrarySummary> {
    return call(commands.libraryTracks());
  },

  async libraryDelete(ids: string[]): Promise<LibrarySummary> {
    return call(commands.libraryDelete(ids));
  },

  async uploadLibraryTrack(
    id: string,
    confirmed: boolean,
    experimentalConfirmed: boolean,
    onProgress: (progress: MusicUploadProgress) => void,
  ): Promise<MusicUploadResult> {
    const stop = subscribe(events.musicUploadProgress.listen, (progress: WireUploadProgress) =>
      onProgress(toUploadProgress(progress)),
    );
    try {
      return await call(
        commands.uploadLibraryTrack(id, confirmed, experimentalConfirmed),
      );
    } finally {
      stop();
    }
  },

  async traceEvents(afterSeq: number): Promise<TraceEvent[]> {
    return call(commands.traceEvents(afterSeq));
  },

  onTraceEvent(listener: (event: TraceEvent) => void): () => void {
    return subscribe(events.traceEvent.listen, listener);
  },

  async scanNearbyDevices(): Promise<DeviceSummary[]> {
    return call(commands.scanNearbyDevices());
  },

  async pair(deviceId: string, onProgress: (progress: PairProgress) => void): Promise<PairOutcome> {
    const stop = subscribe(events.pairProgress.listen, onProgress);
    try {
      // The Connect screen only enables the button after its preflight checkbox and shows the
      // on-watch reset/restore warning above it; passing `true` here is that explicit consent,
      // matching the CLI's `--confirm-same-account-pair`.
      return await call(commands.pair(deviceId, true));
    } finally {
      stop();
    }
  },

  async about() {
    return call(commands.about());
  },

  async thirdPartyNotices() {
    return call(commands.thirdPartyNotices());
  },
};
