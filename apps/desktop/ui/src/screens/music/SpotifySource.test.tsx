/**
 * The Spotify panel: the notice gate, the three tool states, the link rules, the resolved list's
 * warning rows and the download request.
 *
 * Rendering is static with a seeded query cache, like the YouTube panel. The library lives on
 * Transfers, so this tab only offers the list and its download.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type {
  LibraryTrack,
  MusicLibrary,
  SpotifyResolveResult,
  SpotifyToolStatus,
  SpotifyTrack,
} from "../../data/types";
import { keys } from "../../lib/keys";
import type { MusicSourceProps } from "./sources";
import SpotifySource from "./SpotifySource";
import {
  artistsLabel,
  buildSpotifyRequest,
  checkSpotifyUrl,
  defaultSpotifySelection,
  INVALID_SPOTIFY_URL,
  isSpotifyTrackSelectable,
  LIBRARY_SPOTIFY_URL,
  SHORT_SPOTIFY_URL,
} from "./spotify/logic";
import LibrarySection from "./youtube/LibrarySection";
import TrackSection from "./spotify/TrackSection";

const LIBRARY: MusicLibrary = {
  tracks: [],
  playlists: [],
  formats: ["mp3", "wav"],
  maxTracks: 200,
  availableSpaceMb: 4_096,
  frameCount: 0,
  synced: true,
  readAt: "2026-11-22T16:38:00+01:00",
};

function tool(path: string, version: string): SpotifyToolStatus["spotdl"] {
  return { found: true, path, version, problem: null };
}

const READY: SpotifyToolStatus = {
  spotdl: tool("/opt/homebrew/bin/spotdl", "4.2.11"),
  ytDlp: tool("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
  ffmpeg: tool("/opt/homebrew/bin/ffmpeg", "8.0.1"),
  noticeAccepted: true,
};

const NOTICE_PENDING: SpotifyToolStatus = { ...READY, noticeAccepted: false };

const SPOTDL_MISSING: SpotifyToolStatus = {
  ...READY,
  spotdl: {
    found: false,
    path: null,
    version: null,
    problem:
      "spotDL was not found. Install it with `brew install pipx`, then `pipx install spotdl`, then check again.",
  },
};

function track(overrides: Partial<SpotifyTrack> = {}): SpotifyTrack {
  return {
    spotifyId: "demoSpotifyTrack000001",
    title: "Example Session One",
    artists: ["Demo Artist"],
    durationSeconds: 214,
    album: "Example Album",
    match: {
      videoId: "demoTrack01",
      title: "Example Session One",
      durationSeconds: 214,
    },
    durationMismatch: false,
    inLibrary: false,
    imageUrl: null,
    ...overrides,
  };
}

const RESOLVED: SpotifyResolveResult = {
  kind: "playlist",
  spotifyId: "demoSpotifyPlaylist001",
  title: "Example Spotify Playlist",
  items: [
    track({}),
    track({
      spotifyId: "demoSpotifyTrack000002",
      title: "Example Session Three (Live)",
      durationSeconds: 232,
      match: {
        videoId: "demoTrack03",
        title: "Example Session Three",
        durationSeconds: 245,
      },
      durationMismatch: true,
    }),
    track({
      spotifyId: "demoSpotifyTrack000003",
      title: "Example Session Nine",
      durationSeconds: 201,
      album: null,
      match: null,
    }),
  ],
  unmatchedCount: 1,
};

function props(overrides: Partial<MusicSourceProps> = {}): MusicSourceProps {
  return {
    library: LIBRARY,
    unsupported: false,
    syncBusy: false,
    note: "",
    uploadMusic: () => Promise.reject(new Error("not used")),
    uploadProviderEpisode: () => Promise.reject(new Error("not used")),
    uploadLibraryTrack: () => Promise.reject(new Error("not used")),
    enqueue: () => {},
    ...overrides,
  };
}

function renderPanel(status: SpotifyToolStatus = READY): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.spotifyToolStatus, status);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SpotifySource {...props()} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function buttonTag(markup: string, label: string): string {
  const index = markup.lastIndexOf(label);
  expect(index, `button label ${label}`).toBeGreaterThan(-1);
  const start = markup.lastIndexOf("<button", index);
  const end = markup.indexOf(">", start);
  return markup.slice(start, end + 1);
}

describe("Spotify notice gate", () => {
  it("shows the notice and accept button before any link field or download", () => {
    const markup = renderPanel(NOTICE_PENDING);

    expect(markup).toContain("Spotify needs network access");
    expect(markup).toContain("The audio comes from YouTube, not Spotify");
    expect(markup).toContain("Matches can be wrong");
    expect(markup).toContain("break YouTube&#x27;s Terms of Service");
    expect(markup).toContain("not affiliated with Spotify");
    expect(markup).toContain("I understand");
    expect(markup).not.toContain('id="spotify-url"');
    expect(markup).not.toContain("Download 0 to this computer");
  });
});

describe("Spotify tools", () => {
  it("collapses the three ready tools into one line with a paths disclosure", () => {
    const markup = renderPanel();

    expect(markup).toContain(
      "spotDL 4.2.11, yt-dlp 2026.11.23 and ffmpeg 8.0.1 ready",
    );
    expect(markup).toContain("Show paths");
    expect(markup).toContain("/opt/homebrew/bin/spotdl");
    expect(markup).toContain("Spotify playlist, album or track link");
    expect(markup).not.toContain(">Not found</span>");
  });

  it("keeps the full card for a missing spotDL with both install commands", () => {
    const markup = renderPanel(SPOTDL_MISSING);

    expect(markup).toContain("spotDL was not found");
    expect(markup).toContain("<code>brew install pipx</code>");
    expect(markup).toContain("<code>pipx install spotdl</code>");
    expect(markup).toContain("Check again");
    expect(markup).not.toContain("Show paths");
    expect(buttonTag(markup, "Load")).toContain("disabled");
  });
});

describe("Spotify URL validation", () => {
  it("accepts playlist, album and track links with an optional locale and query", () => {
    for (const url of [
      "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
      "https://open.spotify.com/album/4uLU6hMCjMI75M1A2tKUQC?si=example",
      "https://open.spotify.com/intl-de/track/4uLU6hMCjMI75M1A2tKUQC",
    ]) {
      const check = checkSpotifyUrl(url);
      expect(check.ok, url).toBe(true);
    }
  });

  it("refuses another host, a non-https scheme and a malformed id", () => {
    for (const url of [
      "https://example.com/track/4uLU6hMCjMI75M1A2tKUQC",
      "http://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC",
      "https://open.spotify.com/artist/4uLU6hMCjMI75M1A2tKUQC",
      "https://open.spotify.com/track/short",
      "not a url",
    ]) {
      const check = checkSpotifyUrl(url);
      expect(check.ok, url).toBe(false);
      if (!check.ok) expect(check.message).toBe(INVALID_SPOTIFY_URL);
    }
  });

  it("explains short links and user-library links instead of the generic sentence", () => {
    const short = checkSpotifyUrl("https://spotify.link/AbCdEf123");
    expect(short.ok).toBe(false);
    if (!short.ok) expect(short.message).toBe(SHORT_SPOTIFY_URL);

    const library = checkSpotifyUrl("https://open.spotify.com/collection/tracks");
    expect(library.ok).toBe(false);
    if (!library.ok) expect(library.message).toBe(LIBRARY_SPOTIFY_URL);
  });
});

describe("Spotify selection", () => {
  it("selects only matched, not-yet-downloaded rows with a known duration", () => {
    const tracks = [
      track({}),
      track({ spotifyId: "b", inLibrary: true }),
      track({ spotifyId: "c", match: null }),
      track({ spotifyId: "d", durationSeconds: null }),
      track({ spotifyId: "e", durationMismatch: true }),
    ];
    expect(tracks.map((entry) => isSpotifyTrackSelectable(entry, LIBRARY))).toEqual([
      true,
      false,
      false,
      false,
      true,
    ]);
  });

  it("checks the no-warning rows by default and leaves a mismatch unchecked", () => {
    expect(defaultSpotifySelection(RESOLVED, LIBRARY)).toEqual([
      "demoSpotifyTrack000001",
    ]);
  });

  it("carries Spotify metadata and the validated video id into the request", () => {
    const request = buildSpotifyRequest(RESOLVED, [
      "demoSpotifyTrack000001",
      "demoSpotifyTrack000002",
      "demoSpotifyTrack000003",
    ]);
    expect(request).not.toBeNull();
    expect(request?.items).toHaveLength(2);
    expect(request?.items[0]).toEqual({
      spotifyId: "demoSpotifyTrack000001",
      videoId: "demoTrack01",
      title: "Example Session One",
      artist: "Demo Artist",
      durationSeconds: 214,
    });
    expect(request?.collection?.title).toBe("Example Spotify Playlist");
    expect(artistsLabel(RESOLVED.items[1])).toBe("Demo Artist");
  });
});

describe("Spotify track list", () => {
  it("shows the Spotify row beside its YouTube match and warns about a mismatch", () => {
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <TrackSection
          result={RESOLVED}
          library={LIBRARY}
          selectedIds={["demoSpotifyTrack000001"]}
          onToggle={() => {}}
          onToggleAll={() => {}}
          onDownload={() => {}}
          downloadRunning={false}
          downloadBlockedReason={null}
          unsupported={false}
        />
      </MemoryRouter>,
    );

    expect(markup).toContain("Example Spotify Playlist");
    expect(markup).toContain("YouTube match");
    expect(markup).toContain("Example Session Three");
    expect(markup).toContain("Durations differ by");
    expect(markup).toContain("No YouTube match");
    expect(markup).toContain("About");
    expect(markup).toContain("~3.3 MB");
    expect(markup).toContain('title="3,424,000 bytes (estimated)"');
    expect(markup).toContain("Download 1 to this computer");

    const mismatchRow = markup.slice(
      markup.indexOf('data-testid="spotify-track-demoSpotifyTrack000002"'),
      markup.indexOf('data-testid="spotify-track-demoSpotifyTrack000003"'),
    );
    expect(mismatchRow).not.toContain('checked=""');
    const noMatchRow = markup.slice(
      markup.indexOf('data-testid="spotify-track-demoSpotifyTrack000003"'),
    );
    expect(noMatchRow).toContain('disabled=""');
  });

  it("uses the shared select row so the checkbox centres on the title and subtitle", () => {
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <TrackSection
          result={RESOLVED}
          library={LIBRARY}
          selectedIds={[]}
          onToggle={() => {}}
          onToggleAll={() => {}}
          onDownload={() => {}}
          downloadRunning={false}
          downloadBlockedReason={null}
          unsupported={false}
        />
      </MemoryRouter>,
    );

    expect(markup.match(/class="select-row"/g)).toHaveLength(RESOLVED.items.length);
    expect(markup.match(/class="select-row-main"/g)).toHaveLength(RESOLVED.items.length);
    expect(markup.match(/class="select-row-extra"/g)).toHaveLength(RESOLVED.items.length);
    expect(markup).toContain('class="row-thumb"');
    expect(markup).not.toContain("youtube-item-row");
    expect(markup).not.toContain("youtube-item-body");
  });

  it("renders the Spotify cover and falls back to the Spotify icon", () => {
    const cover = "data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E";
    const result: SpotifyResolveResult = {
      ...RESOLVED,
      items: [
        track({ imageUrl: cover }),
        track({ spotifyId: "demoSpotifyTrack000009", imageUrl: null }),
      ],
    };
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <TrackSection
          result={result}
          library={LIBRARY}
          selectedIds={[]}
          onToggle={() => {}}
          onToggleAll={() => {}}
          onDownload={() => {}}
          downloadRunning={false}
          downloadBlockedReason={null}
          unsupported={false}
        />
      </MemoryRouter>,
    );

    expect(markup).toContain(`src="${cover}"`);
    expect(markup).toContain('loading="lazy"');
    expect(markup.toLowerCase()).toContain('referrerpolicy="no-referrer"');
    expect(markup).toContain('alt=""');
    expect(markup).toContain('data-icon="spotify"');
  });
});

describe("Spotify in the shared library", () => {
  it("labels a Spotify-sourced row and keeps the Transfers actions", () => {
    const track: LibraryTrack = {
      id: "demoTrack03",
      title: "Example Session Three (Live)",
      artist: "Demo Artist",
      durationSeconds: 232,
      sizeBytes: 3_712_000,
      format: "mp3",
      source: "spotify",
      playlistTitle: "Example Spotify Playlist",
      downloadedAt: "2026-11-22T16:38:00+01:00",
      onWatch: false,
      watchFile: null,
    };
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <LibrarySection
          summary={{ tracks: [track], totalBytes: track.sizeBytes }}
          library={LIBRARY}
          pending={false}
          error={null}
          onRetry={() => {}}
          busy={false}
          busyReason={null}
          unsupported={false}
          selectedIds={[]}
          onToggle={() => {}}
          onToggleAll={() => {}}
          onSend={() => {}}
          onDelete={() => {}}
          onWatchHint={null}
        />
      </MemoryRouter>,
    );
    expect(markup).toContain("Spotify → YouTube");
    expect(markup).toContain("Example Spotify Playlist");
    expect(markup).toContain("3.5 MB");
    expect(markup).toContain("Send to watch");
    expect(markup).toContain("Delete from this computer");
    expect(markup).toContain('class="select-row"');
    expect(markup).toContain('class="select-row-main"');
    expect(markup).toContain('class="select-row-extra"');
    expect(markup).not.toContain("youtube-item-row");
  });
});
