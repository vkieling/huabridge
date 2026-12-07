/** Query keys in one place so a mutation can invalidate only what changed. */

import type { IsoDate, MetricId, RangeKey } from "../data/types";

export const keys = {
  devices: ["devices"] as const,
  connection: ["connection"] as const,
  startup: ["startup-status"] as const,
  demo: ["demo-status"] as const,
  demoModels: ["demo-models"] as const,
  account: ["account-status"] as const,
  /**
   * One day's headline read. The optional scope is the device/store key from `lib/data-scope.ts`;
   * a switch to another watch must not reuse the previous watch's cached day while the new read is
   * pending.
   */
  today: (date: IsoDate, scope?: string) =>
    scope ? (["day", scope, date] as const) : (["day", date] as const),
  /** One day's minute-resolution read for the Day details screen. */
  dayDetail: (date: IsoDate, scope?: string) =>
    scope ? (["day-detail", scope, date] as const) : (["day-detail", date] as const),
  series: (metric: MetricId, range: RangeKey) => ["series", metric, range] as const,
  /** Raw per-day rows for a window; Trends derives every measure from one of these reads. */
  dailyMetrics: (from: IsoDate, to: IsoDate, scope?: string) =>
    scope
      ? (["daily-metrics", scope, from, to] as const)
      : (["daily-metrics", from, to] as const),
  consistency: (limit: number) => ["sleep-consistency", limit] as const,
  nights: (limit: number) => ["sleep-nights", limit] as const,
  night: (date: IsoDate) => ["sleep-night", date] as const,
  /** The workout list, scoped to the watch/store that produced it. */
  workouts: (scope?: string) =>
    scope ? (["workouts", scope] as const) : (["workouts"] as const),
  workout: (id: string) => ["workout", id] as const,
  device: ["device"] as const,
  capabilities: ["capabilities"] as const,
  music: ["music"] as const,
  /**
   * The provider namespace root. Provider lists come from Pocket Casts, not the watch, so a sync
   * and an upload must not invalidate them (`lib/refresh.ts`).
   */
  providers: ["provider"] as const,
  providerStatus: (provider: string) => ["provider", provider, "status"] as const,
  providerList: (provider: string, list: "up-next" | "new-releases" | "podcasts") =>
    ["provider", provider, "list", list] as const,
  providerEpisodes: (provider: string, podcastId: string) =>
    ["provider", provider, "episodes", podcastId] as const,
  providerPlaylists: (provider: string) =>
    ["provider", provider, "playlists"] as const,
  providerPlaylistEpisodes: (provider: string, playlistId: string) =>
    ["provider", provider, "playlist-episodes", playlistId] as const,
  /**
   * The YouTube source namespace: tool state, the one resolved playlist and the app-local library.
   * A watch read can change the library's `onWatch`, so only that key stays in the default refresh
   * path; tool state and the playlist are not watch data (`lib/refresh.ts`). The playlist key is not
   * parameterised by the URL: one panel shows one playlist at a time.
   */
  youtube: ["youtube"] as const,
  youtubeToolStatus: ["youtube", "tools"] as const,
  youtubePlaylist: ["youtube", "playlist"] as const,
  youtubeLibrary: ["youtube", "library"] as const,
  /**
   * The Spotify source namespace: tool state and the one resolved link. The library is the same
   * manifest as YouTube, so it reuses `youtubeLibrary`.
   */
  spotifyToolStatus: ["spotify", "tools"] as const,
  spotifyResolve: ["spotify", "resolve"] as const,
  /**
   * The Apple Music source namespace: tool state and the one resolved link. The library is the same
   * manifest as YouTube, so it reuses `youtubeLibrary`.
   */
  appleMusicToolStatus: ["apple-music", "tools"] as const,
  appleMusicResolve: ["apple-music", "resolve"] as const,
  syncLog: (limit: number) => ["sync-log", limit] as const,
  syncStatus: ["sync-status"] as const,
  /** Durable read status of basic sleep, detailed sleep and stress. */
  sourceStatus: ["source-status"] as const,
  trace: ["trace"] as const,
  /** The running bundle's identity; it cannot change while the window is open. */
  about: ["about"] as const,
  /** The bundled third-party notices, read only when the dialog opens. */
  notices: ["about", "third-party-notices"] as const,
};
