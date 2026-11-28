/**
 * The Pocket Casts panel: consent gating, sign-in, list rendering and the confirmed batch.
 *
 * The panel is rendered to static markup with pre-filled query caches; the batch itself is tested
 * through the pure `buildProviderJobs` and the real sequential queue, which is what the confirm
 * button calls.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";

import type {
  MusicLibrary,
  MusicUploadResult,
  ProviderItem,
  ProviderStatus,
  ProviderUploadRequest,
} from "../../data/types";
import { keys } from "../../lib/keys";
import { TransferQueue } from "../../lib/transfer-queue";
import PocketCastsSource, { buildProviderJobs } from "./PocketCastsSource";
import type { MusicSourceProps } from "./sources";

const LIBRARY: MusicLibrary = {
  tracks: [],
  playlists: [],
  formats: ["mp3", "wav", "aac"],
  maxTracks: 200,
  availableSpaceMb: 4_096,
  frameCount: 0,
  synced: true,
  readAt: "2026-11-22T16:38:00+01:00",
};

const CONSENT_PENDING: ProviderStatus = {
  provider: "pocket-casts",
  label: "Pocket Casts",
  available: true,
  demo: false,
  consentAccepted: false,
  signedIn: false,
  displayName: null,
  note: null,
};

const SIGNED_OUT: ProviderStatus = { ...CONSENT_PENDING, consentAccepted: true };
const SIGNED_IN: ProviderStatus = { ...SIGNED_OUT, signedIn: true };

const DEMO: ProviderStatus = {
  ...SIGNED_IN,
  demo: true,
  note: "Demo mode: synthetic episodes. Nothing is sent to Pocket Casts or a publisher.",
};

const COVER = "data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E";

function item(overrides: Partial<ProviderItem>): ProviderItem {
  return {
    id: "episode-example",
    title: "A one-second silence",
    artist: "The Synthetic Signal",
    url: "https://publisher.example/audio/episode-example.mp3",
    durationSeconds: 42,
    sizeBytes: 780_000,
    format: "mp3",
    publishedAt: "2026-11-21T09:00:00Z",
    imageUrl: null,
    podcastId: null,
    ...overrides,
  };
}

function result(request: ProviderUploadRequest): MusicUploadResult {
  return {
    fileName: "The Synthetic Signal - A one second silence.mp3",
    title: request.title,
    artist: request.artist,
    fileId: 1,
    songIndex: 1,
    metadataSent: true,
    watchFileName: null,
    bytesSent: request.expectedSizeBytes ?? 0,
  };
}

function props(overrides: Partial<MusicSourceProps> = {}): MusicSourceProps {
  return {
    library: LIBRARY,
    unsupported: false,
    syncBusy: false,
    note: "",
    uploadMusic: () => Promise.reject(new Error("not used")),
    uploadProviderEpisode: (request) => Promise.resolve(result(request)),
    uploadLibraryTrack: () => Promise.reject(new Error("not used")),
    enqueue: () => {},
    ...overrides,
  };
}

function render(
  status: ProviderStatus,
  prepare?: (client: QueryClient) => void,
  extra: Partial<MusicSourceProps> = {},
): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.providerStatus("pocket-casts"), status);
  prepare?.(client);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <PocketCastsSource {...props(extra)} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Pocket Casts consent", () => {
  it("shows the network notice before any sign-in field", () => {
    const markup = render(CONSENT_PENDING);
    expect(markup).toContain("Pocket Casts needs network access");
    expect(markup).toContain("api.pocketcasts.com");
    expect(markup).toContain("podcast-api.pocketcasts.com");
    expect(markup).toContain("own server");
    expect(markup).toContain("Google or Apple sign-in");
    expect(markup).toContain("not affiliated with Pocket Casts");
    expect(markup).toContain("I understand, enable Pocket Casts");
    expect(markup).not.toContain('type="password"');
  });
});

describe("Pocket Casts sign-in", () => {
  it("shows email and a password input without ever keeping the password in state", () => {
    const markup = render(SIGNED_OUT);
    expect(markup).toContain('type="email"');
    expect(markup).toContain('type="password"');
    expect(markup).toContain("Sign in to Pocket Casts");
    expect(markup).toContain("never writes the password to disk");
    expect(markup).toContain("Google or Apple sign-in");
  });
});

describe("Pocket Casts lists", () => {
  it("renders episodes with show, date, duration, size, format, fit and the estimate", () => {
    const markup = render(SIGNED_IN, (client) => {
      client.setQueryData(keys.providerList("pocket-casts", "up-next"), [
        item({ imageUrl: COVER }),
        item({
          id: "episode-m4a",
          title: "Harbour lights",
          artist: "Demo Harbour",
          format: "m4a",
          sizeBytes: 1_540_000,
        }),
      ]);
    });

    expect(markup).toContain("A one-second silence");
    expect(markup).toContain("The Synthetic Signal");
    expect(markup).toContain("21 Nov 2026");
    expect(markup).toContain("762 KB");
    expect(markup).toContain("MP3");
    expect(markup).toContain("About 11 s");
    expect(markup).toContain("This watch does not accept m4a files (supported: mp3, wav, aac)");
    expect(markup).toContain("Sign out");
    expect(markup).toContain(`src="${COVER}"`);
    expect(markup).toContain('loading="lazy"');
    expect(markup.toLowerCase()).toContain('referrerpolicy="no-referrer"');
    expect(markup).toContain('alt=""');
    expect(markup).toContain('data-icon="pocket-casts"');
  });

  it("says an empty Up Next queue is empty, not broken", () => {
    const markup = render(SIGNED_IN, (client) => {
      client.setQueryData(keys.providerList("pocket-casts", "up-next"), []);
    });
    expect(markup).toContain("The Up Next queue is empty.");
  });

  it("keeps the checkbox and cover centred on the title and subtitle pair", () => {
    const markup = render(SIGNED_IN, (client) => {
      client.setQueryData(keys.providerList("pocket-casts", "up-next"), [
        item({ imageUrl: COVER }),
      ]);
    });
    expect(markup).toContain('class="select-row"');
    expect(markup).toContain('class="select-row-main"');
    expect(markup).toContain('class="select-row-extra"');
    expect(markup).toContain('class="row-check"');
    expect(markup).not.toContain("align-items:flex-start");
  });

  it("labels demo mode as synthetic and network-free", () => {
    const markup = render(DEMO, (client) => {
      client.setQueryData(keys.providerList("pocket-casts", "up-next"), [item({})]);
    });
    expect(markup).toContain("Demo mode.");
    expect(markup).toContain("Nothing is sent to Pocket Casts or a publisher.");
  });
});

describe("Pocket Casts batch", () => {
  it("builds one confirmed job per checked episode and the queue runs all of them", async () => {
    const requests: ProviderUploadRequest[] = [];
    const upload = vi.fn((request: ProviderUploadRequest) => {
      requests.push(request);
      return Promise.resolve(result(request));
    });
    const jobs = buildProviderJobs(
      [
        { item: item({ id: "episode-a" }), fileName: "Show - A.mp3" },
        { item: item({ id: "episode-b", title: "Episode B" }), fileName: "Show - B.mp3" },
      ],
      upload,
    );
    expect(jobs).toHaveLength(2);
    expect(new Set(jobs.map((job) => job.id)).size).toBe(2);

    const queue = new TransferQueue(() => 0);
    queue.enqueue(jobs);
    await queue.whenIdle();

    expect(upload).toHaveBeenCalledTimes(2);
    expect(requests.map((request) => request.episodeId)).toEqual(["episode-a", "episode-b"]);
    for (const request of requests) {
      expect(request.provider).toBe("pocket-casts");
      expect(request.confirmed).toBe(true);
      expect(request.url).toMatch(/^https:\/\/publisher\.example\//);
    }
  });
});
