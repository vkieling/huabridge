/**
 * The Transfers tab: the shared queue first, then the YouTube library on this computer.
 *
 * The panel is rendered to static markup with pre-filled query caches. The batch is tested through
 * the pure `buildYoutubeLibraryJobs` and the real sequential queue, which is what the confirmation
 * dialog calls; no test starts an upload or touches the watch.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../../app-context";
import type {
  LibrarySummary,
  LibraryTrack,
  MusicLibrary,
  MusicUploadResult,
} from "../../data/types";
import { keys } from "../../lib/keys";
import { musicQueue, resetMusicQueueForTests } from "../../lib/music-queue";
import { TransferQueue } from "../../lib/transfer-queue";
import Transfers from "./Transfers";
import type { UploadLibraryTrackFn } from "./sources";
import { deleteConfirmCopy } from "./youtube/DeleteDialog";
import LibrarySection from "./youtube/LibrarySection";
import { buildYoutubeLibraryJobs, libraryTrackFileName } from "./youtube/logic";

const SCOPE = "live:AA:BB:CC:DD:EE:FF";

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

const RESULT: MusicUploadResult = {
  fileName: "Demo Channel - Example Session One.mp3",
  title: TRACK_ONE.title,
  artist: TRACK_ONE.artist,
  fileId: 3,
  songIndex: 3,
  metadataSent: true,
  watchFileName: "00000000-0000-4000-8000-000000000003.mp3",
  bytesSent: TRACK_ONE.sizeBytes,
};

const NO_UPLOAD: UploadLibraryTrackFn = () => Promise.reject(new Error("not used"));

function renderTransfers({
  summary = SUMMARY,
  unsupported = false,
}: {
  summary?: LibrarySummary;
  unsupported?: boolean;
} = {}): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.youtubeLibrary, summary);
  client.setQueryData(keys.youtubePlaylist, null);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <AppActionsContext.Provider
        value={{ openSync: () => {}, syncBusy: false, uploadBusy: false, manageBusy: false }}
      >
        <MemoryRouter initialEntries={["/music?tab=transfers"]}>
          <Transfers
            library={LIBRARY}
            unsupported={unsupported}
            syncBusy={false}
            uploadScope={SCOPE}
            demoOn={false}
            experimental={false}
            modelName="HUAWEI WATCH FIT 4"
            uploadLibraryTrack={NO_UPLOAD}
            enqueue={() => {}}
          />
        </MemoryRouter>
      </AppActionsContext.Provider>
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

describe("Transfers tab", () => {
  afterEach(async () => {
    await musicQueue.whenIdle();
    resetMusicQueueForTests();
  });

  it("shows the queue first and the library below it", async () => {
    musicQueue.enqueue([
      {
        id: "transfers-order-test",
        label: "sample.mp3",
        bytes: 100,
        scope: SCOPE,
        run: async () => RESULT,
      },
    ]);

    const markup = renderTransfers();

    expect(markup.indexOf("Transfer queue")).toBeGreaterThan(-1);
    expect(markup.indexOf("Transfer queue")).toBeLessThan(markup.indexOf("On this computer"));
    expect(markup).toContain("sample.mp3");
    expect(markup).not.toContain("No transfers yet");
  });

  it("says there are no transfers yet and points an empty library at the sources", () => {
    const markup = renderTransfers({ summary: { tracks: [], totalBytes: 0 } });

    expect(markup).toContain("No transfers yet");
    expect(markup).toContain("On this computer");
    expect(markup).toContain("No downloads on this computer yet");
    expect(markup).toContain(
      "Read a public playlist, mix or video on the YouTube &amp; Music tab or a link on the",
    );
    expect(markup.indexOf("No transfers yet")).toBeLessThan(markup.indexOf("On this computer"));
  });

  it("renders the library rows with their watch-fit action and the on-watch hint", () => {
    const markup = renderToStaticMarkup(
      <LibrarySection
        summary={SUMMARY}
        library={LIBRARY}
        pending={false}
        error={null}
        onRetry={() => {}}
        busy={false}
        busyReason={null}
        unsupported={false}
        selectedIds={[TRACK_ONE.id]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onSend={() => {}}
        onDelete={() => {}}
        onWatchHint="1 uploaded track is not in the watch's cached music list yet."
      />,
    );

    expect(markup).toContain("Example Session One");
    expect(markup).toContain('2 tracks · <span title="6,416,000 bytes">6.1 MB</span>');
    expect(markup).toContain("On watch");
    expect(buttonTag(markup, "Send to watch")).not.toContain("disabled");
    expect(buttonTag(markup, "Delete from this computer")).not.toContain("disabled");
    expect(markup).toContain("1 uploaded track is not in the watch");
  });

  it("advertises the send dialog's normal confirmation", () => {
    const markup = renderTransfers();

    expect(markup).toContain("Send to watch uses the normal confirmation.");
    expect(markup).toContain("Delete from this computer");
    expect(markup).toContain("Select tracks to send or delete them.");
  });

  it("warns that an unsupported watch cannot receive a library track", () => {
    const markup = renderTransfers({ unsupported: true });

    expect(markup).toContain("does not advertise music storage");
    expect(markup).toContain("The library on this computer still works");
  });

  it("asks for confirmation before deleting from this computer and says the watch is untouched", () => {
    const copy = deleteConfirmCopy(2);
    expect(copy.subtitle).toBe("Delete 2 tracks from this computer?");
    expect(copy.body).toContain("Nothing on the watch changes");
    expect(copy.confirmLabel).toBe("Delete 2 tracks");
    expect(deleteConfirmCopy(1).subtitle).toBe("Delete 1 track from this computer?");

    const markup = renderTransfers();
    expect(markup).toContain("Delete from this computer");
  });
});

describe("YouTube library send to watch", () => {
  it("builds one confirmed job per selected track and the queue runs them in order", async () => {
    const upload = vi.fn(async (id: string, confirmed: boolean) => {
      expect(confirmed).toBe(true);
      return {
        ...RESULT,
        title: id === TRACK_ONE.id ? TRACK_ONE.title : TRACK_TWO.title,
      };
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

  it("disables Send and Delete while another watch operation owns the connection", () => {
    const markup = renderToStaticMarkup(
      <LibrarySection
        summary={SUMMARY}
        library={LIBRARY}
        pending={false}
        error={null}
        onRetry={() => {}}
        busy
        busyReason="A sync or another watch operation is running."
        unsupported={false}
        selectedIds={[TRACK_ONE.id]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onSend={() => {}}
        onDelete={() => {}}
        onWatchHint={null}
      />,
    );

    expect(buttonTag(markup, "Send to watch")).toContain("disabled");
    expect(buttonTag(markup, "Delete from this computer")).toContain("disabled");
    expect(markup).toContain("A sync or another watch operation is running.");
  });

  it("explains why a track cannot be sent when the watch music area was never read", () => {
    const markup = renderToStaticMarkup(
      <LibrarySection
        summary={SUMMARY}
        library={{ ...LIBRARY, synced: false }}
        pending={false}
        error={null}
        onRetry={() => {}}
        busy={false}
        busyReason={null}
        unsupported={false}
        selectedIds={[TRACK_ONE.id]}
        onToggle={() => {}}
        onToggleAll={() => {}}
        onSend={() => {}}
        onDelete={() => {}}
        onWatchHint={null}
      />,
    );

    expect(buttonTag(markup, "Send to watch")).toContain("disabled");
    expect(markup).toContain("before uploading so its formats and free space are known");
  });
});
