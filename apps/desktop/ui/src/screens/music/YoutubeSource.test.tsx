/**
 * The YouTube panel: the notice gate, the two tool states, the playlist math and preview, download
 * progress, and the library's delete and send paths.
 *
 * Rendering is static with a seeded query cache, like the Pocket Casts panel. The interactive
 * pieces that matter — URL validation, selection summary, the library batch — are pure functions or
 * the real sequential queue, so no test starts a tool, contacts YouTube or touches the watch.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";

import type {
  LibrarySummary,
  LibraryTrack,
  MusicLibrary,
  MusicUploadResult,
  YoutubeDownloadProgress,
  YoutubePlaylist,
  YoutubePlaylistItem,
  YoutubeToolStatus,
} from "../../data/types";
import { keys } from "../../lib/keys";
import { estimateTransferSeconds } from "../../lib/music-sources";
import { TransferQueue } from "../../lib/transfer-queue";
import type { MusicSourceProps } from "./sources";
import YoutubeSource from "./YoutubeSource";
import { deleteConfirmCopy } from "./youtube/DeleteDialog";
import DownloadStatus from "./youtube/DownloadStatus";
import LibrarySection from "./youtube/LibrarySection";
import { PlaylistPreview } from "./youtube/PlaylistSection";
import {
  buildYoutubeLibraryJobs,
  checkPlaylistUrl,
  INVALID_PLAYLIST_URL,
  isPlaylistItemSelectable,
  libraryTrackFileName,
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

function uploadResult(title: string, sizeBytes: number): MusicUploadResult {
  return {
    fileName: "Demo Channel - Example.mp3",
    title,
    artist: "Demo Channel",
    fileId: 3,
    songIndex: 3,
    metadataSent: true,
    watchFileName: "00000000-0000-4000-8000-000000000003.mp3",
    bytesSent: sizeBytes,
  };
}

describe("YouTube notice gate", () => {
  it("shows the notice and accept button before any playlist or download control", () => {
    const markup = renderPanel({ status: NOTICE_PENDING });

    expect(markup).toContain("YouTube needs network access");
    expect(markup).toContain("against YouTube&#x27;s Terms of Service");
    expect(markup).toContain("only content you have the right to keep and use");
    expect(markup).toContain("Files stay in a library on this Mac");
    expect(markup).toContain("I understand");
    expect(markup).not.toContain("Read playlist");
    expect(markup).not.toContain('id="youtube-playlist-url"');
    expect(markup).not.toContain("Download 0 to this Mac");
    // The local library is not part of the download area and stays usable.
    expect(markup).toContain("On this Mac");
    expect(markup).toContain("Example Session One");
  });

  it("shows both tools and their versions when they are ready", () => {
    const markup = renderPanel();

    expect(markup).toContain("2026.11.23");
    expect(markup).toContain("8.0.1");
    expect(markup).toContain("/opt/homebrew/bin/yt-dlp");
    expect(markup).toContain("Read playlist");
    expect(markup).toContain("Playlist link");
  });
});

describe("YouTube missing tools", () => {
  it.each([
    ["yt-dlp", YT_DLP_MISSING, "brew install yt-dlp"],
    ["ffmpeg", FFMPEG_MISSING, "brew install ffmpeg"],
  ])("names %s, makes the Homebrew command copyable and keeps the library", (_name, status, command) => {
    const markup = renderPanel({ status });

    expect(markup).toContain(`${_name} was not found`);
    expect(markup).toContain(`<code>${command}</code>`);
    expect(markup).toContain(`aria-label="Copy ${command}"`);
    expect(markup).toContain("Check again");
    expect(markup).toContain("Example Session One");
    expect(markup).toContain("On this Mac");
    expect(markup).toContain("Send to watch");
    expect(buttonTag(markup, "Read playlist")).toContain("disabled");
  });
});

describe("YouTube URL validation", () => {
  it("accepts the five public hosts and identifies YouTube Music", () => {
    for (const host of ["youtube.com", "www.youtube.com", "m.youtube.com", "youtu.be"]) {
      const check = checkPlaylistUrl(`https://${host}/playlist?list=PLdemoPlaylist00000001`);
      expect(check.ok, host).toBe(true);
      if (check.ok) expect(check.source).toBe("youtube");
    }
    const music = checkPlaylistUrl(
      "https://music.youtube.com/playlist?list=PLdemoPlaylist00000001",
    );
    expect(music.ok).toBe(true);
    if (music.ok) expect(music.source).toBe("youtubeMusic");
  });

  it("refuses a non-YouTube link, a bare video, a non-https scheme and a missing list id", () => {
    for (const url of [
      "https://example.com/playlist?list=PLdemoPlaylist00000001",
      "https://www.youtube.com/watch?v=abc123",
      "http://www.youtube.com/playlist?list=PLdemoPlaylist00000001",
      "https://www.youtube.com/playlist?list=short",
      "not a url",
    ]) {
      const check = checkPlaylistUrl(url);
      expect(check.ok, url).toBe(false);
      if (!check.ok) expect(check.message).toBe(INVALID_PLAYLIST_URL);
    }
  });

  it("explains that Mix, Watch Later and Liked playlists need a sign-in", () => {
    for (const id of ["WL", "LL", "RDCLAK5uy_demoRadio01"]) {
      const check = checkPlaylistUrl(`https://www.youtube.com/playlist?list=${id}`);
      expect(check.ok, id).toBe(false);
      if (!check.ok) expect(check.message).toBe(UNSUPPORTED_PLAYLIST_URL);
    }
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
    expect(markup).toContain("~3,424,000 bytes");
    expect(markup).toContain("In library");
    expect(markup).toContain("Unavailable");
    expect(markup).toContain("1 unavailable entry");
    expect(markup).toContain("Select all available (1)");
    expect(markup).toContain("item selected · ~3,424,000 bytes");
    expect(markup).toContain("Download 1 to this Mac");
    expect(markup).not.toContain("disabled=\"\">Download 1 to this Mac");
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

    expect(markup).toContain("Downloaded 1 of 2 to this Mac");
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

    expect(markup).toContain("Downloaded 1 of 2 to this Mac");
    expect(markup).toContain("batch was cancelled");
  });
});

describe("YouTube library delete", () => {
  it("asks for confirmation with the exact count and says the watch is untouched", () => {
    const copy = deleteConfirmCopy(2);
    expect(copy.subtitle).toBe("Delete 2 tracks from this Mac?");
    expect(copy.body).toContain("Nothing on the watch changes");
    expect(copy.confirmLabel).toBe("Delete 2 tracks");
    expect(deleteConfirmCopy(1).subtitle).toBe("Delete 1 track from this Mac?");
  });
});

describe("YouTube send to watch", () => {
  it("builds one confirmed job per selected track and the queue runs them in order", async () => {
    const upload = vi.fn(async (id: string, confirmed: boolean) => {
      expect(confirmed).toBe(true);
      return uploadResult(id === TRACK_ONE.id ? TRACK_ONE.title : TRACK_TWO.title, TRACK_ONE.sizeBytes);
    });
    const jobs = buildYoutubeLibraryJobs([TRACK_ONE, TRACK_TWO], upload);

    expect(jobs).toHaveLength(2);
    expect(jobs[0].label).toBe(libraryTrackFileName(TRACK_ONE));
    expect(new Set(jobs.map((job) => job.id)).size).toBe(2);

    const queue = new TransferQueue(() => 0);
    queue.enqueue(jobs);
    await queue.whenIdle();

    expect(upload).toHaveBeenCalledTimes(2);
    expect(upload.mock.calls.map((call) => call[0])).toEqual([TRACK_ONE.id, TRACK_TWO.id]);
    for (const call of upload.mock.calls) expect(call[1]).toBe(true);
    expect(queue.getSnapshot().items.map((entry) => entry.status)).toEqual(["done", "done"]);
  });
});

describe("YouTube library section", () => {
  function renderLibrary(overrides: {
    selectedIds?: string[];
    busy?: boolean;
    busyReason?: string | null;
    summary?: LibrarySummary;
    library?: MusicLibrary;
  } = {}): string {
    return renderToStaticMarkup(
      <LibrarySection
        summary={overrides.summary ?? SUMMARY}
        library={overrides.library ?? LIBRARY}
        pending={false}
        error={null}
        onRetry={() => {}}
        busy={overrides.busy ?? false}
        busyReason={overrides.busyReason ?? null}
        unsupported={false}
        selectedIds={overrides.selectedIds ?? []}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onSend={() => {}}
        onDelete={() => {}}
        onWatchHint={null}
      />,
    );
  }

  it("shows the library total, source, playlist and the On watch badge", () => {
    const markup = renderLibrary();

    expect(markup).toContain("On this Mac");
    expect(markup).toContain("2 tracks · 6,416,000 bytes");
    expect(markup).toContain("Example Playlist");
    expect(markup).toContain("YouTube");
    expect(markup).toContain("On watch");
  });

  it("disables Send and Delete while another watch operation owns the connection", () => {
    const markup = renderLibrary({
      selectedIds: [TRACK_ONE.id],
      busy: true,
      busyReason: "A sync or another watch operation is running.",
    });

    expect(buttonTag(markup, "Send to watch")).toContain("disabled");
    expect(buttonTag(markup, "Delete from this Mac")).toContain("disabled");
    expect(markup).toContain("A sync or another watch operation is running.");
  });

  it("enables Send for a fitting selection and shows the transfer estimate", () => {
    const markup = renderLibrary({ selectedIds: [TRACK_ONE.id] });

    expect(buttonTag(markup, "Send to watch")).not.toContain("disabled");
    expect(markup).toContain("About 48 s to the watch");
    expect(markup).toContain("3,424,000 bytes");
  });

  it("explains why a track cannot be sent when the watch music area was never read", () => {
    const markup = renderLibrary({
      selectedIds: [TRACK_ONE.id],
      library: { ...LIBRARY, synced: false },
    });

    expect(buttonTag(markup, "Send to watch")).toContain("disabled");
    expect(markup).toContain("before uploading so its formats and free space are known");
  });
});
