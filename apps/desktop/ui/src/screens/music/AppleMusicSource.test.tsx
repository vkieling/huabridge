/**
 * The Apple Music panel: the notice gate, the two tool states, the link rules, the resolved list's
 * confidence rows and the download request.
 *
 * Rendering is static with a seeded query cache, like the Spotify and YouTube panels. The library
 * lives on Transfers, so this tab only offers the list and its download.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type {
  AppleMusicResolveResult,
  AppleMusicTrack,
  MusicLibrary,
  YoutubeToolStatus,
} from "../../data/types";
import { keys } from "../../lib/keys";
import AppleMusicSource from "./AppleMusicSource";
import {
  buildAppleMusicRequest,
  checkAppleMusicUrl,
  defaultAppleMusicSelection,
  INVALID_APPLE_MUSIC_URL,
  isAppleMusicTrackSelectable,
  LIBRARY_APPLE_MUSIC_URL,
  truncationMessage,
} from "./appleMusic/logic";
import TrackSection from "./appleMusic/TrackSection";
import type { MusicSourceProps } from "./sources";

const LIBRARY: MusicLibrary = {
  tracks: [],
  playlists: [],
  formats: ["mp3", "wav"],
  maxTracks: 200,
  availableSpaceMb: 4_096,
  frameCount: 0,
  synced: true,
  readAt: "2026-11-26T10:24:00+01:00",
};

function tool(path: string, version: string): YoutubeToolStatus["ytDlp"] {
  return { found: true, path, version, problem: null };
}

const READY: YoutubeToolStatus = {
  ytDlp: tool("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
  ffmpeg: tool("/opt/homebrew/bin/ffmpeg", "8.0.1"),
  noticeAccepted: true,
};

const NOTICE_PENDING: YoutubeToolStatus = { ...READY, noticeAccepted: false };

const YT_DLP_MISSING: YoutubeToolStatus = {
  ...READY,
  ytDlp: {
    found: false,
    path: null,
    version: null,
    problem:
      "yt-dlp was not found. Install it with `brew install yt-dlp`, then check again.",
  },
};

function track(overrides: Partial<AppleMusicTrack> = {}): AppleMusicTrack {
  return {
    appleMusicId: "1111111111",
    title: "Example Session One",
    artist: "Demo Artist",
    durationSeconds: 214,
    match: {
      videoId: "demoTopic01",
      title: "Example Session One",
      channel: "Demo Artist - Topic",
      durationSeconds: 214,
      confidence: "high",
    },
    durationMismatch: false,
    inLibrary: false,
    ...overrides,
  };
}

const RESOLVED: AppleMusicResolveResult = {
  kind: "playlist",
  appleMusicId: "pl.demoAppleMusic0000000000000001",
  title: "Example Apple Music Playlist",
  items: [
    track({}),
    track({
      appleMusicId: "2222222222",
      title: "Example Session Three",
      durationSeconds: 245,
      match: {
        videoId: "demoLive03",
        title: "Example Session Three (Live)",
        channel: "Cover Channel",
        durationSeconds: 232,
        confidence: "low",
      },
      durationMismatch: true,
    }),
    track({
      appleMusicId: "3333333333",
      title: "Example Session Nine",
      durationSeconds: 201,
      match: null,
    }),
  ],
  unmatchedCount: 1,
  truncated: false,
  reportedTotal: 3,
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

function renderPanel(status: YoutubeToolStatus = READY): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.appleMusicToolStatus, status);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AppleMusicSource {...props()} />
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

describe("Apple Music notice gate", () => {
  it("shows the notice, the DRM limit and the accept button before any link field", () => {
    const markup = renderPanel(NOTICE_PENDING);

    expect(markup).toContain("Apple Music needs network access");
    expect(markup).toContain("The audio comes from YouTube, not Apple Music");
    expect(markup).toContain("Matches can be wrong");
    expect(markup).toContain("DRM-protected");
    expect(markup).toContain("Apple Media Services Terms");
    expect(markup).toContain("not affiliated with Apple");
    expect(markup).toContain("I understand");
    expect(markup).not.toContain('id="apple-music-url"');
    expect(markup).not.toContain("Download 0 to this computer");
  });
});

describe("Apple Music tools", () => {
  it("collapses yt-dlp and ffmpeg into one ready line with a paths disclosure", () => {
    const markup = renderPanel();

    expect(markup).toContain("yt-dlp 2026.11.23 and ffmpeg 8.0.1 ready");
    expect(markup).toContain("Show paths");
    expect(markup).toContain("/opt/homebrew/bin/yt-dlp");
    expect(markup).toContain("Apple Music playlist or album link");
    expect(markup).not.toContain(">Not found</span>");
  });

  it("states the DRM limit once, in the warning notice", () => {
    const markup = renderPanel();
    const occurrences = markup.split("DRM-protected").length - 1;
    expect(occurrences).toBe(1);
    expect(markup).toContain("matches can be wrong");
    expect(markup).toContain("low-confidence matches are unchecked");
  });

  it("keeps the full card for a missing yt-dlp and disables Load", () => {
    const markup = renderPanel(YT_DLP_MISSING);

    expect(markup).toContain("yt-dlp was not found");
    expect(markup).toContain("<code>brew install yt-dlp</code>");
    expect(markup).toContain("Check again");
    expect(buttonTag(markup, "Load")).toContain("disabled");
  });
});

describe("Apple Music URL validation", () => {
  it("accepts playlist and album links with a storefront, query and fragment", () => {
    for (const url of [
      "https://music.apple.com/us/playlist/example-apple-music-playlist/pl.demoAppleMusic0000000000000001",
      "https://music.apple.com/gb/album/example-album/1440833098?i=1440833099",
      "https://music.apple.com/de/playlist/example/pl.u-1234567890abcdef#tracks",
    ]) {
      const check = checkAppleMusicUrl(url);
      expect(check.ok, url).toBe(true);
    }
  });

  it("refuses another host, a non-https scheme and a malformed path", () => {
    for (const url of [
      "https://example.com/us/playlist/example/pl.demo",
      "https://www.music.apple.com/us/playlist/example/pl.demo",
      "http://music.apple.com/us/playlist/example/pl.demo",
      "https://music.apple.com/us/song/example/12345",
      "https://music.apple.com/us/playlist/example/1440833098",
      "https://music.apple.com/us/album/example/pl.demo",
      "https://music.apple.com/us/playlist/example",
      "https://music.apple.com:8443/us/playlist/example/pl.demo",
      "https://music.apple.com/us/playlist/example/pl.demo/",
      "not a url",
    ]) {
      const check = checkAppleMusicUrl(url);
      expect(check.ok, url).toBe(false);
      if (!check.ok) expect(check.message).toBe(INVALID_APPLE_MUSIC_URL);
    }
  });

  it("explains a library link instead of the generic sentence", () => {
    for (const url of [
      "https://music.apple.com/library/playlist/pl.example",
      "https://music.apple.com/us/library/playlist/pl.example",
    ]) {
      const check = checkAppleMusicUrl(url);
      expect(check.ok).toBe(false);
      if (!check.ok) expect(check.message).toBe(LIBRARY_APPLE_MUSIC_URL);
    }
  });
});

describe("Apple Music selection", () => {
  it("selects high-confidence rows only and leaves low confidence and no match off", () => {
    expect(defaultAppleMusicSelection(RESOLVED, LIBRARY)).toEqual(["1111111111"]);
    expect(RESOLVED.items.map((entry) => isAppleMusicTrackSelectable(entry, LIBRARY))).toEqual([
      true,
      true,
      false,
    ]);
  });

  it("carries Apple Music metadata and the validated video id into the request", () => {
    const request = buildAppleMusicRequest(RESOLVED, [
      "1111111111",
      "2222222222",
      "3333333333",
    ]);
    expect(request).not.toBeNull();
    expect(request?.items).toHaveLength(2);
    expect(request?.items[0]).toEqual({
      appleMusicId: "1111111111",
      videoId: "demoTopic01",
      title: "Example Session One",
      artist: "Demo Artist",
      durationSeconds: 214,
    });
    expect(request?.collection?.title).toBe("Example Apple Music Playlist");
  });

  it("names the first N tracks when Apple reports a longer list", () => {
    expect(truncationMessage(RESOLVED)).toBeNull();
    expect(
      truncationMessage({ ...RESOLVED, truncated: true, reportedTotal: 300 }),
    ).toBe("Apple Music lists only the first 3 tracks on its public page.");
  });
});

describe("Apple Music track list", () => {
  it("shows Apple's row beside the chosen YouTube match, its channel and confidence", () => {
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <TrackSection
          result={RESOLVED}
          library={LIBRARY}
          selectedIds={["1111111111"]}
          onToggle={() => {}}
          onToggleAll={() => {}}
          onDownload={() => {}}
          downloadRunning={false}
          downloadBlockedReason={null}
          unsupported={false}
        />
      </MemoryRouter>,
    );

    expect(markup).toContain("Example Apple Music Playlist");
    expect(markup).toContain("YouTube match");
    expect(markup).toContain("Example Session Three (Live)");
    expect(markup).toContain("Cover Channel");
    expect(markup).toContain("High confidence");
    expect(markup).toContain("Low confidence");
    expect(markup).toContain("Durations differ by");
    expect(markup).toContain("No YouTube match");
    expect(markup).toContain("About");
    expect(markup).toContain("~3.3 MB");
    expect(markup).toContain('title="3,424,000 bytes (estimated)"');
    expect(markup).toContain("Download 1 to this computer");

    const lowRow = markup.slice(
      markup.indexOf('data-testid="apple-music-track-2222222222"'),
      markup.indexOf('data-testid="apple-music-track-3333333333"'),
    );
    expect(lowRow).not.toContain('checked=""');
    const noMatchRow = markup.slice(
      markup.indexOf('data-testid="apple-music-track-3333333333"'),
    );
    expect(noMatchRow).toContain('disabled=""');
  });

  it("shows the defensive truncation notice when the page exposes fewer tracks", () => {
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <TrackSection
          result={{ ...RESOLVED, truncated: true, reportedTotal: 300 }}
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
    expect(markup).toContain("Apple Music lists only the first 3 tracks on its public page.");
  });
});
