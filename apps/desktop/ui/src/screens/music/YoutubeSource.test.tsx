/**
 * The YouTube panel: the notice gate, the two tool states, the playlist math and preview, and
 * download progress.
 *
 * Rendering is static with a seeded query cache, like the Pocket Casts panel. The library that used
 * to sit in this tab now lives in Transfers; these tests assert it is gone from here.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type {
  LibrarySummary,
  LibraryTrack,
  MusicLibrary,
  YoutubeDownloadProgress,
  YoutubePlaylist,
  YoutubePlaylistItem,
  YoutubeToolStatus,
} from "../../data/types";
import { keys } from "../../lib/keys";
import { estimateTransferSeconds } from "../../lib/music-sources";
import type { MusicSourceProps } from "./sources";
import YoutubeSource from "./YoutubeSource";
import DownloadStatus from "./youtube/DownloadStatus";
import { PlaylistPreview } from "./youtube/PlaylistSection";
import {
  checkPlaylistUrl,
  downloadPlaylistContext,
  INVALID_PLAYLIST_URL,
  initialPlaylistSelection,
  isPlaylistItemSelectable,
  MIX_NOTE,
  summarizePlaylistSelection,
  UNSUPPORTED_PLAYLIST_URL,
} from "./youtube/logic";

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

const TRACK_ONE: LibraryTrack = {
  id: "demoTrack01",
  title: "Example Session One",
  artist: "Demo Channel",
  durationSeconds: 214,
  sizeBytes: 3_424_000,
  format: "mp3",
  source: "youtube",
  playlistTitle: "Example Playlist",
  downloadedAt: "2026-11-22T16:38:00+01:00",
  onWatch: true,
  watchFile: "00000000-0000-4000-8000-000000000001.mp3",
};

const TRACK_TWO: LibraryTrack = {
  ...TRACK_ONE,
  id: "demoTrack02",
  title: "Example Session Two",
  durationSeconds: 187,
  sizeBytes: 2_992_000,
  onWatch: false,
  watchFile: null,
};

const SUMMARY: LibrarySummary = {
  tracks: [TRACK_ONE, TRACK_TWO],
  totalBytes: TRACK_ONE.sizeBytes + TRACK_TWO.sizeBytes,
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
    problem: "yt-dlp was not found. Install it with `brew install yt-dlp`, then check again.",
  },
};

const FFMPEG_MISSING: YoutubeToolStatus = {
  ...READY,
  ffmpeg: {
    found: false,
    path: null,
    version: null,
    problem: "ffmpeg was not found. Install it with `brew install ffmpeg`, then check again.",
  },
};

function item(overrides: Partial<YoutubePlaylistItem>): YoutubePlaylistItem {
  return {
    videoId: "demoTrack01",
    title: "Example Session One",
    artist: "Demo Channel",
    durationSeconds: 214,
    estimatedBytes: 3_424_000,
    inLibrary: false,
    available: true,
    imageUrl: null,
    ...overrides,
  };
}

const PLAYLIST: YoutubePlaylist = {
  playlistId: "PLdemoPlaylist00000000000000000001",
  title: "Example Playlist",
  uploader: "Demo Channel",
  source: "youtube",
  items: [
    item({}),
    item({
      videoId: "demoTrack02",
      title: "Example Session Two",
      durationSeconds: 187,
      estimatedBytes: 2_992_000,
      inLibrary: true,
    }),
    item({
      videoId: "demoTrack03",
      title: "Example Session Three",
      durationSeconds: null,
      estimatedBytes: null,
      available: false,
    }),
  ],
  unavailableCount: 1,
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

function renderPanel({
  status = READY,
  summary = SUMMARY,
  prepare,
  extra = {},
}: {
  status?: YoutubeToolStatus;
  summary?: LibrarySummary;
  prepare?: (client: QueryClient) => void;
  extra?: Partial<MusicSourceProps>;
} = {}): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.youtubeToolStatus, status);
  client.setQueryData(keys.youtubeLibrary, summary);
  prepare?.(client);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <YoutubeSource {...props(extra)} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

/** The opening tag of the button whose visible label contains `label`. */
function buttonTag(markup: string, label: string): string {
  const index = markup.lastIndexOf(label);
  expect(index, `button label ${label}`).toBeGreaterThan(-1);
  const start = markup.lastIndexOf("<button", index);
  const end = markup.indexOf(">", start);
  return markup.slice(start, end + 1);
}

describe("YouTube notice gate", () => {
  it("shows the notice and accept button before any playlist or download control", () => {
    const markup = renderPanel({ status: NOTICE_PENDING });

    expect(markup).toContain("YouTube needs network access");
    expect(markup).toContain("against YouTube&#x27;s Terms of Service");
    expect(markup).toContain("only content you have the right to keep and use");
    expect(markup).toContain("Files stay in a library on this computer");
    expect(markup).toContain("send them to the watch from Transfers");
    expect(markup).toContain("I understand");
    expect(markup).not.toContain("Read link");
    expect(markup).not.toContain('id="youtube-playlist-url"');
    expect(markup).not.toContain("Download 0 to this computer");
  });
});

describe("YouTube tools", () => {
  it("collapses both ready tools into one line with a disclosure for the paths", () => {
    const markup = renderPanel();

    expect(markup).toContain("yt-dlp 2026.11.23 and ffmpeg 8.0.1 ready");
    expect(markup).toContain("Show paths");
    expect(markup).toContain("<details");
    expect(markup).toContain("/opt/homebrew/bin/yt-dlp");
    expect(markup).toContain("/opt/homebrew/bin/ffmpeg");
    expect(markup).not.toMatch(/<section class="youtube-block stack-sm" aria-labelledby="youtube-tools-heading">/);
    expect(markup).not.toContain(">Ready</span>");
    expect(markup).toContain("Read link");
    expect(markup).toContain("Playlist or video link");
  });

  it.each([
    ["yt-dlp", YT_DLP_MISSING, "brew install yt-dlp"],
    ["ffmpeg", FFMPEG_MISSING, "brew install ffmpeg"],
  ])("keeps the full card for a missing %s with the Homebrew command", (_name, status, command) => {
    const markup = renderPanel({ status });

    expect(markup).toContain(`${_name} was not found`);
    expect(markup).toContain(`<code>${command}</code>`);
    expect(markup).toContain(`aria-label="Copy ${command}"`);
    expect(markup).toContain("Check again");
    expect(markup).not.toContain("Show paths");
    expect(buttonTag(markup, "Read link")).toContain("disabled");
  });
});

describe("YouTube library moved to Transfers", () => {
  it("no longer renders the library or its actions on the YouTube tab", () => {
    const markup = renderPanel();

    expect(markup).not.toContain("On this computer");
    expect(markup).not.toContain("Example Session One");
    expect(markup).not.toContain("Delete from this computer");
    expect(markup).not.toContain("Send to watch");
    expect(markup).not.toContain("Select all 2 library tracks");
  });

  it("keeps the library independent of the missing tools", () => {
    const markup = renderPanel({ status: YT_DLP_MISSING });

    expect(markup).toContain("brew install yt-dlp");
    expect(markup).not.toContain("On this computer");
  });
});

describe("YouTube URL validation", () => {
  const DEMO_PLAYLIST = "PLdemoPlaylist00000001";
  const MIX = "RDAMVMdemoMix00000000001";

  it("accepts playlists, mixes and videos on every public host", () => {
    for (const host of ["youtube.com", "www.youtube.com", "m.youtube.com"]) {
      const playlist = checkPlaylistUrl(`https://${host}/playlist?list=${DEMO_PLAYLIST}`);
      expect(playlist.ok, host).toBe(true);
      if (playlist.ok) {
        expect(playlist.source).toBe("youtube");
        expect(playlist.kind).toBe("playlist");
      }

      const video = checkPlaylistUrl(`https://${host}/watch?v=demoVideo01`);
      expect(video.ok, host).toBe(true);
      if (video.ok) expect(video.kind).toBe("video");
    }

    const music = checkPlaylistUrl(
      `https://music.youtube.com/playlist?list=${DEMO_PLAYLIST}`,
    );
    expect(music.ok).toBe(true);
    if (music.ok) {
      expect(music.source).toBe("youtubeMusic");
      expect(music.kind).toBe("playlist");
    }

    const short = checkPlaylistUrl("https://youtu.be/demoVideo01?si=tracking-example");
    expect(short.ok).toBe(true);
    if (short.ok) {
      expect(short.kind).toBe("video");
      expect(short.source).toBe("youtube");
    }

    const shorts = checkPlaylistUrl("https://www.youtube.com/shorts/demoShort01?feature=share");
    expect(shorts.ok).toBe(true);
    if (shorts.ok) expect(shorts.kind).toBe("video");

    const youtuPlaylist = checkPlaylistUrl(
      `https://youtu.be/playlist?list=${DEMO_PLAYLIST}&si=tracking`,
    );
    expect(youtuPlaylist.ok).toBe(true);
    if (youtuPlaylist.ok) expect(youtuPlaylist.kind).toBe("playlist");

    const sharedShort = checkPlaylistUrl(
      `https://youtu.be/demoVideo01?list=${DEMO_PLAYLIST}&si=tracking`,
    );
    expect(sharedShort.ok).toBe(true);
    if (sharedShort.ok) {
      expect(sharedShort.kind).toBe("playlist");
      expect(sharedShort.preselectVideoId).toBe("demoVideo01");
    }

    const sharedShorts = checkPlaylistUrl(
      `https://www.youtube.com/shorts/demoShort01?list=${DEMO_PLAYLIST}`,
    );
    expect(sharedShorts.ok).toBe(true);
    if (sharedShorts.ok) {
      expect(sharedShorts.kind).toBe("playlist");
      expect(sharedShorts.preselectVideoId).toBe("demoShort01");
    }

    const shortMix = checkPlaylistUrl(`https://youtu.be/demoVideo01?list=${MIX}`);
    expect(shortMix.ok).toBe(true);
    if (shortMix.ok) expect(shortMix.kind).toBe("video");

    const shortsMix = checkPlaylistUrl(`https://www.youtube.com/shorts/demoShort01?list=${MIX}`);
    expect(shortsMix.ok).toBe(true);
    if (shortsMix.ok) expect(shortsMix.kind).toBe("video");
  });

  it("classifies curated, radio and bare mixes, but treats a watch mix link as one video", () => {
    for (const id of ["RDCLAK5uy_demoRadio01", MIX, "RDAOdemoRadio00000000001"]) {
      const check = checkPlaylistUrl(`https://www.youtube.com/playlist?list=${id}`);
      expect(check.ok, id).toBe(true);
      if (check.ok) expect(check.kind).toBe("mix");
    }

    const seeded = checkPlaylistUrl(
      `https://www.youtube.com/playlist?list=${MIX}&v=demoSeed001`,
    );
    expect(seeded.ok).toBe(true);
    if (seeded.ok) expect(seeded.kind).toBe("mix");

    const listOnly = checkPlaylistUrl(`https://www.youtube.com/watch?list=${MIX}`);
    expect(listOnly.ok).toBe(true);
    if (listOnly.ok) expect(listOnly.kind).toBe("mix");

    const watched = checkPlaylistUrl(
      `https://www.youtube.com/watch?v=demoVideo01&list=${MIX}&start_radio=1`,
    );
    expect(watched.ok).toBe(true);
    if (watched.ok) {
      expect(watched.kind).toBe("video");
      expect(watched.preselectVideoId).toBeNull();
    }
  });

  it("preselects a v= row beside a real playlist and nothing otherwise", () => {
    const withVideo = checkPlaylistUrl(
      `https://www.youtube.com/watch?v=demoTrack02&list=${DEMO_PLAYLIST}&index=4`,
    );
    expect(withVideo.ok).toBe(true);
    if (!withVideo.ok) return;
    expect(withVideo.kind).toBe("playlist");
    expect(withVideo.preselectVideoId).toBe("demoTrack02");

    const loaded: YoutubePlaylist = {
      ...PLAYLIST,
      items: [
        item({ videoId: "demoTrack02", title: "Example Session Two" }),
        item({ videoId: "demoTrack03", title: "Example Session Three" }),
      ],
    };
    expect(initialPlaylistSelection(loaded, withVideo, LIBRARY)).toEqual(["demoTrack02"]);

    const sharedShort = checkPlaylistUrl(
      `https://youtu.be/demoTrack03?list=${DEMO_PLAYLIST}`,
    );
    expect(sharedShort.ok).toBe(true);
    if (sharedShort.ok) {
      expect(sharedShort.preselectVideoId).toBe("demoTrack03");
      expect(initialPlaylistSelection(loaded, sharedShort, LIBRARY)).toEqual(["demoTrack03"]);
    }

    const noPreselect = checkPlaylistUrl(`https://www.youtube.com/playlist?list=${DEMO_PLAYLIST}`);
    expect(noPreselect.ok).toBe(true);
    if (noPreselect.ok) {
      expect(initialPlaylistSelection(loaded, noPreselect, LIBRARY)).toEqual([]);
    }
  });

  it("refuses malformed links, look-alikes, ports and channel paths", () => {
    for (const url of [
      "https://example.com/playlist?list=PLdemoPlaylist00000001",
      "https://www.youtube.com.evil.example/watch?v=demoVideo01",
      "https://www.youtube.com:443/playlist?list=PLdemoPlaylist00000001",
      "https://www.youtube.com./playlist?list=PLdemoPlaylist00000001",
      "http://www.youtube.com/playlist?list=PLdemoPlaylist00000001",
      "https://www.youtube.com/playlist?list=short",
      "https://www.youtube.com/playlist?list=PLdemo%41Playlist00000001",
      "https://www.youtube.com/channel/UCexample",
      "https://www.youtube.com/watch",
      "https://www.youtube.com/shorts/",
      "https://youtu.be/playlist",
      "https://youtu.be/demoVideo01/extra",
      "https://youtu.be/demoVideo01?list=",
      "https://www.youtube.com/shorts/demoShort01?list=",
      "https://www.youtube.com/shorts/demoShort01?list=PLdemoPlaylist00000001&list=PLotherPlaylist00000001",
      `https://www.youtube.com/playlist?list=${DEMO_PLAYLIST}&list=PLotherPlaylist00000001`,
      "not a url",
    ]) {
      const check = checkPlaylistUrl(url);
      expect(check.ok, url).toBe(false);
      if (!check.ok) expect(check.message).toBe(INVALID_PLAYLIST_URL);
    }
  });

  it("explains that Watch Later, Liked and My Mix lists need a sign-in", () => {
    for (const url of [
      "https://www.youtube.com/playlist?list=WL",
      "https://www.youtube.com/playlist?list=LL",
      "https://www.youtube.com/playlist?list=RDMMdemoPersonal00000001",
      "https://www.youtube.com/watch?v=demoVideo01&list=WL",
      "https://youtu.be/demoVideo01?list=LL",
      "https://www.youtube.com/shorts/demoShort01?list=LM",
      "https://youtu.be/demoVideo01?list=RDMMdemoPersonal00000001",
    ]) {
      const check = checkPlaylistUrl(url);
      expect(check.ok, url).toBe(false);
      if (!check.ok) expect(check.message).toBe(UNSUPPORTED_PLAYLIST_URL);
    }
    expect(UNSUPPORTED_PLAYLIST_URL).toBe(
      "This list needs your YouTube sign-in, which isn't supported yet.",
    );
  });
});

describe("YouTube selection math", () => {
  it("selects only available, not-yet-downloaded rows with a checkable estimate", () => {
    const items = [
      item({ videoId: "a" }),
      item({ videoId: "b", inLibrary: true }),
      item({ videoId: "c", available: false }),
      item({ videoId: "d", estimatedBytes: null }),
      item({ videoId: "e", estimatedBytes: 5_000_000_000 }),
    ];
    expect(items.map((entry) => isPlaylistItemSelectable(entry, LIBRARY))).toEqual([
      true,
      false,
      false,
      false,
      false,
    ]);
  });

  it("sums the estimate, converts the transfer time and lists a blocked row's reason", () => {
    const items = [
      item({ videoId: "a", estimatedBytes: 3_424_000 }),
      item({ videoId: "b", estimatedBytes: null, durationSeconds: null }),
    ];
    const summary = summarizePlaylistSelection(items, ["a", "b"], LIBRARY);

    expect(summary.count).toBe(2);
    expect(summary.totalEstimatedBytes).toBe(3_424_000);
    expect(summary.transferSeconds).toBe(estimateTransferSeconds(3_424_000));
    expect(summary.blocked).toHaveLength(1);
    expect(summary.blocked[0].item.videoId).toBe("b");
    expect(summary.blocked[0].reasons.map((reason) => reason.code)).toContain("unknown-size");
  });
});

describe("YouTube playlist preview", () => {
  it("renders the playlist, source badge, rows, in-library marker and download summary", () => {
    const markup = renderToStaticMarkup(
      <PlaylistPreview
        playlist={PLAYLIST}
        kind="playlist"
        library={LIBRARY}
        selectedIds={["demoTrack01"]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onDownload={() => {}}
        downloadRunning={false}
        downloadBlockedReason={null}
      />,
    );

    expect(markup).toContain("Example Playlist");
    expect(markup).toContain("Demo Channel");
    expect(markup).toContain("YouTube");
    expect(markup).toContain("Example Session One");
    expect(markup).toContain("~3.3 MB");
    expect(markup).toContain('title="3,424,000 bytes (estimated)"');
    expect(markup).toContain("In library");
    expect(markup).toContain("Unavailable");
    expect(markup).toContain("1 unavailable entry");
    expect(markup).toContain("Select all available (1)");
    expect(markup).toContain(
      'item selected · <span title="3,424,000 bytes (estimated)">~3.3 MB</span>',
    );
    expect(markup).toContain("Download 1 to this computer");
    expect(markup).toContain("send them to the watch from Transfers");
    expect(markup).not.toContain("disabled=\"\">Download 1 to this computer");
  });

  it("uses the shared select row so the checkbox centres on the title and subtitle", () => {
    const markup = renderToStaticMarkup(
      <PlaylistPreview
        playlist={PLAYLIST}
        kind="playlist"
        library={LIBRARY}
        selectedIds={[]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onDownload={() => {}}
        downloadRunning={false}
        downloadBlockedReason={null}
      />,
    );

    expect(markup.match(/class="select-row"/g)).toHaveLength(PLAYLIST.items.length);
    expect(markup.match(/class="select-row-main"/g)).toHaveLength(PLAYLIST.items.length);
    expect(markup.match(/class="select-row-extra"/g)).toHaveLength(PLAYLIST.items.length);
    expect(markup).toContain('class="row-thumb"');
    expect(markup).not.toContain("youtube-item-row");
    expect(markup).not.toContain("youtube-item-body");
  });

  it("renders a validated thumbnail and falls back to the YouTube icon", () => {
    const cover = "data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E";
    const markup = renderToStaticMarkup(
      <PlaylistPreview
        playlist={{
          ...PLAYLIST,
          items: [
            item({ videoId: "demoCover1", imageUrl: cover }),
            item({ videoId: "demoCover2", imageUrl: null }),
          ],
        }}
        kind="playlist"
        library={LIBRARY}
        selectedIds={[]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onDownload={() => {}}
        downloadRunning={false}
        downloadBlockedReason={null}
      />,
    );

    expect(markup).toContain(`src="${cover}"`);
    expect(markup).toContain('loading="lazy"');
    expect(markup.toLowerCase()).toContain('referrerpolicy="no-referrer"');
    expect(markup).toContain('alt=""');
    expect(markup).toContain('data-icon="youtube"');
  });

  it("marks a mix and says it changes on every read", () => {
    const markup = renderToStaticMarkup(
      <PlaylistPreview
        playlist={{ ...PLAYLIST, playlistId: "RDdemoMix000000000001", title: "Mix - Demo Channel" }}
        kind="mix"
        library={LIBRARY}
        selectedIds={[]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onDownload={() => {}}
        downloadRunning={false}
        downloadBlockedReason={null}
      />,
    );

    expect(markup).toContain("Mix - Demo Channel");
    expect(markup).toContain(">Mix</span>");
    expect(markup).toContain(MIX_NOTE);
  });

  it("marks a single video and downloads it without a playlist title", () => {
    const single: YoutubePlaylist = {
      ...PLAYLIST,
      playlistId: "demoTrack02",
      title: "Example Session Two",
      items: [item({ videoId: "demoTrack02", title: "Example Session Two", inLibrary: false })],
      unavailableCount: 0,
    };
    const markup = renderToStaticMarkup(
      <PlaylistPreview
        playlist={single}
        kind="video"
        library={LIBRARY}
        selectedIds={["demoTrack02"]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onDownload={() => {}}
        downloadRunning={false}
        downloadBlockedReason={null}
      />,
    );

    expect(markup).toContain("Example Session Two");
    expect(markup).toContain("Single video");
    expect(downloadPlaylistContext(single, "video")).toBeNull();
    expect(downloadPlaylistContext(PLAYLIST, "playlist")?.title).toBe("Example Playlist");
    expect(downloadPlaylistContext(PLAYLIST, "mix")?.title).toBe("Example Playlist");
  });
});

describe("YouTube download progress", () => {
  const progress: Record<string, YoutubeDownloadProgress> = {
    demoTrack01: {
      videoId: "demoTrack01",
      stage: "downloading",
      fraction: 0.5,
      bytes: 1_712_000,
      message: null,
    },
    demoTrack02: {
      videoId: "demoTrack02",
      stage: "converting",
      fraction: null,
      bytes: 2_992_000,
      message: null,
    },
  };

  it("shows per-item stages, a fraction bar, a live line and Cancel", () => {
    const markup = renderToStaticMarkup(
      <DownloadStatus
        items={PLAYLIST.items.slice(0, 2)}
        progress={progress}
        running
        cancelling={false}
        result={null}
        error={null}
        onCancel={() => {}}
      />,
    );

    expect(markup).toContain("Downloading");
    expect(markup).toContain("Converting to MP3");
    expect(markup).toContain('aria-valuenow="50"');
    expect(markup).toContain("50%");
    expect(markup).toContain("Cancel download");
    expect(markup).toContain('aria-live="polite"');
    expect(markup).toContain("Download progress for Example Session One");
  });

  it("reports one failed item and the batch total without a retry", () => {
    const markup = renderToStaticMarkup(
      <DownloadStatus
        items={PLAYLIST.items.slice(0, 2)}
        progress={progress}
        running={false}
        cancelling={false}
        result={{
          items: [
            { videoId: "demoTrack01", ok: true, track: TRACK_ONE, error: null },
            {
              videoId: "demoTrack02",
              ok: false,
              track: null,
              error: "The audio could not be converted.",
            },
          ],
          cancelled: false,
        }}
        error={null}
        onCancel={() => {}}
      />,
    );

    expect(markup).toContain("Downloaded 1 of 2 to this computer");
    expect(markup).toContain("The audio could not be converted.");
    expect(markup).toContain("not retried");
    expect(markup).not.toContain("Cancel download");
  });

  it("says the batch was cancelled rather than implying a retry", () => {
    const markup = renderToStaticMarkup(
      <DownloadStatus
        items={PLAYLIST.items.slice(0, 2)}
        progress={progress}
        running={false}
        cancelling={false}
        result={{
          items: [{ videoId: "demoTrack01", ok: true, track: TRACK_ONE, error: null }],
          cancelled: true,
        }}
        error={null}
        onCancel={() => {}}
      />,
    );

    expect(markup).toContain("Downloaded 1 of 2 to this computer");
    expect(markup).toContain("batch was cancelled");
  });
});
