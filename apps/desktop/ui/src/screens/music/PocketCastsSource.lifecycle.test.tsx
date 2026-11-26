// @vitest-environment jsdom

/**
 * Pocket Casts tab lifecycle.
 *
 * The static test covers layout. These tests drive the real component and the real query cache:
 * which list is requested while the Music tab is visible, that a hidden tab requests nothing, that
 * a quick re-entry reuses the cache, that Refresh bypasses the stale window, and what a failed
 * refresh and a vanished selection do to the rows and the confirmation.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { dataSource } from "../../data";
import type {
  MusicLibrary,
  MusicUploadResult,
  ProviderItem,
  ProviderPlaylist,
  ProviderStatus,
  ProviderUploadRequest,
} from "../../data/types";
import { keys } from "../../lib/keys";
import PocketCastsSource, { POCKET_CASTS_LIST_STALE_MS } from "./PocketCastsSource";
import type { MusicSourceProps } from "./sources";

const LIBRARY: MusicLibrary = {
  tracks: [],
  playlists: [],
  formats: ["mp3", "aac"],
  maxTracks: 200,
  availableSpaceMb: 4_096,
  frameCount: 0,
  synced: true,
  readAt: "2026-11-22T16:38:00+01:00",
};

const SIGNED_IN: ProviderStatus = {
  provider: "pocket-casts",
  label: "Pocket Casts",
  available: true,
  demo: false,
  consentAccepted: true,
  signedIn: true,
  displayName: null,
  note: null,
};

const SIGNED_OUT: ProviderStatus = {
  ...SIGNED_IN,
  signedIn: false,
};

const PODCAST_ID = "11111111-1111-4111-8111-111111111111";

function item(overrides: Partial<ProviderItem>): ProviderItem {
  return {
    id: "episode-a",
    title: "Episode A",
    artist: "Example Show",
    url: "https://publisher.example/audio/episode-a.mp3",
    durationSeconds: 60,
    sizeBytes: 780_000,
    format: "mp3",
    publishedAt: "2026-11-21T09:00:00Z",
    imageUrl: null,
    podcastId: PODCAST_ID,
    ...overrides,
  };
}

const EPISODE_A = item({ id: "episode-a", title: "Episode A" });
const EPISODE_B = item({
  id: "episode-b",
  title: "Episode B",
  url: "https://publisher.example/audio/episode-b.mp3",
});
const NEW_RELEASE = item({
  id: "episode-new",
  title: "New Release",
  url: "https://publisher.example/audio/episode-new.mp3",
});
const SHOW_EPISODE = item({
  id: "episode-show",
  title: "Show Episode",
  url: "https://publisher.example/audio/episode-show.mp3",
});
const PODCAST = item({
  id: PODCAST_ID,
  title: "Example Show",
  artist: "Example Studio",
  url: "",
  durationSeconds: null,
  sizeBytes: null,
  format: null,
  publishedAt: null,
  podcastId: null,
});

const PLAYLISTS: ProviderPlaylist[] = [
  {
    id: "playlist-manual",
    title: "Demo commute",
    kind: "manual",
    episodeCount: 2,
    ignoredRules: false,
  },
  {
    id: "playlist-smart",
    title: "Short unplayed episodes",
    kind: "smart",
    episodeCount: null,
    ignoredRules: true,
  },
];

const UPLOAD_RESULT: MusicUploadResult = {
  fileName: "Example Show - Episode A.mp3",
  title: "Episode A",
  artist: "Example Show",
  fileId: 1,
  songIndex: 1,
  metadataSent: true,
  watchFileName: null,
  bytesSent: 780_000,
};

const PROPS: MusicSourceProps = {
  library: LIBRARY,
  unsupported: false,
  syncBusy: false,
  note: "",
  uploadMusic: () => Promise.reject(new Error("not used")),
  uploadProviderEpisode: (request: ProviderUploadRequest) =>
    Promise.resolve({ ...UPLOAD_RESULT, title: request.title, artist: request.artist }),
  uploadLibraryTrack: () => Promise.reject(new Error("not used")),
  enqueue: () => {},
};

function makeClient(): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.providerStatus("pocket-casts"), SIGNED_IN);
  return client;
}

function panel(
  client: QueryClient,
  active: boolean,
  overrides: Partial<MusicSourceProps> = {},
) {
  return (
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <PocketCastsSource {...PROPS} {...overrides} active={active} />
      </MemoryRouter>
    </QueryClientProvider>
  );
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function listQuery(client: QueryClient, list: "up-next" | "new-releases" | "podcasts") {
  return client.getQueryCache().find({
    queryKey: keys.providerList("pocket-casts", list),
    exact: true,
  });
}

let upNext: ReturnType<typeof vi.spyOn>;
let newReleases: ReturnType<typeof vi.spyOn>;
let subscriptions: ReturnType<typeof vi.spyOn>;
let podcastEpisodes: ReturnType<typeof vi.spyOn>;
let playlists: ReturnType<typeof vi.spyOn>;
let playlistEpisodes: ReturnType<typeof vi.spyOn>;
let archiveEpisodes: ReturnType<typeof vi.spyOn>;
let providerStatus: ReturnType<typeof vi.spyOn>;
let signOut: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  upNext = vi.spyOn(dataSource, "providerUpNext").mockResolvedValue([EPISODE_A]);
  newReleases = vi.spyOn(dataSource, "providerNewReleases").mockResolvedValue([NEW_RELEASE]);
  subscriptions = vi.spyOn(dataSource, "providerSubscriptions").mockResolvedValue([PODCAST]);
  podcastEpisodes = vi
    .spyOn(dataSource, "providerPodcastEpisodes")
    .mockResolvedValue([SHOW_EPISODE]);
  playlists = vi.spyOn(dataSource, "providerPlaylists").mockResolvedValue(PLAYLISTS);
  playlistEpisodes = vi
    .spyOn(dataSource, "providerPlaylistEpisodes")
    .mockResolvedValue([EPISODE_B]);
  archiveEpisodes = vi
    .spyOn(dataSource, "providerArchiveEpisodes")
    .mockResolvedValue(undefined);
  providerStatus = vi.spyOn(dataSource, "providerStatus").mockResolvedValue(SIGNED_IN);
  signOut = vi.spyOn(dataSource, "providerSignOut").mockResolvedValue(SIGNED_OUT);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Pocket Casts tab lifecycle", () => {
  it("requests only the current list while visible and nothing while hidden", async () => {
    const client = makeClient();
    const view = render(panel(client, true));

    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(upNext).toHaveBeenCalledTimes(1);
    expect(newReleases).not.toHaveBeenCalled();
    expect(subscriptions).not.toHaveBeenCalled();
    expect(podcastEpisodes).not.toHaveBeenCalled();
    expect(
      (listQuery(client, "up-next")?.options as { refetchInterval?: unknown }).refetchInterval,
    ).toBeUndefined();

    view.rerender(panel(client, false));
    await new Promise((resolve) => setTimeout(resolve, 25));

    expect(upNext).toHaveBeenCalledTimes(1);
    expect(newReleases).not.toHaveBeenCalled();
    expect(subscriptions).not.toHaveBeenCalled();
    expect(podcastEpisodes).not.toHaveBeenCalled();
  });

  it("does not run a hidden account-status refetch from a broad invalidation", async () => {
    const client = makeClient();
    const view = render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(providerStatus).not.toHaveBeenCalled();

    view.rerender(panel(client, false));
    await client.invalidateQueries({ queryKey: keys.providerStatus("pocket-casts") });
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(providerStatus).not.toHaveBeenCalled();

    view.rerender(panel(client, true));
    await waitFor(() => expect(providerStatus).toHaveBeenCalledTimes(1));
  });

  it("reuses the cached list on a quick re-entry and revalidates only after the stale window", async () => {
    const client = makeClient();
    const view = render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(upNext).toHaveBeenCalledTimes(1);

    view.rerender(panel(client, false));
    view.rerender(panel(client, true));
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(upNext).toHaveBeenCalledTimes(1);

    const query = listQuery(client, "up-next");
    expect(query).toBeDefined();
    query?.setState({ dataUpdatedAt: Date.now() - POCKET_CASTS_LIST_STALE_MS - 1 });

    view.rerender(panel(client, false));
    view.rerender(panel(client, true));
    await waitFor(() => expect(upNext).toHaveBeenCalledTimes(2));
    expect(newReleases).not.toHaveBeenCalled();
    expect(subscriptions).not.toHaveBeenCalled();
    expect(podcastEpisodes).not.toHaveBeenCalled();
  });

  it("switches the current list without starting the other lists", async () => {
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "New releases" }));
    expect(await screen.findByText("New Release")).toBeTruthy();
    expect(newReleases).toHaveBeenCalledTimes(1);
    expect(upNext).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Podcasts" }));
    expect(await screen.findByText("Example Show")).toBeTruthy();
    expect(subscriptions).toHaveBeenCalledTimes(1);
    expect(newReleases).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Episodes" }));
    expect(await screen.findByText("Show Episode")).toBeTruthy();
    expect(podcastEpisodes).toHaveBeenCalledWith("pocket-casts", PODCAST_ID);
    expect(subscriptions).toHaveBeenCalledTimes(1);
    // The episode list names the show it belongs to, like the playlist heading names its list.
    expect(
      screen.getByRole("heading", { name: "Example Show", level: 3 }),
    ).toBeTruthy();
  });

  it("shows the show cover on the podcast row and on its episode rows", async () => {
    const cover = "data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E";
    upNext.mockResolvedValue([{ ...EPISODE_A, imageUrl: cover }]);
    subscriptions.mockResolvedValue([{ ...PODCAST, imageUrl: cover }]);
    podcastEpisodes.mockResolvedValue([{ ...SHOW_EPISODE, imageUrl: cover }]);

    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(document.querySelector("img.row-thumb-image")?.getAttribute("src")).toBe(cover);

    fireEvent.click(screen.getByRole("button", { name: "Podcasts" }));
    expect(await screen.findByText("Example Show")).toBeTruthy();
    const podcastImage = document.querySelector("img.row-thumb-image");
    expect(podcastImage?.getAttribute("src")).toBe(cover);
    expect(podcastImage?.getAttribute("loading")).toBe("lazy");
    expect(podcastImage?.getAttribute("referrerpolicy")).toBe("no-referrer");

    fireEvent.click(screen.getByRole("button", { name: "Episodes" }));
    expect(await screen.findByText("Show Episode")).toBeTruthy();
    expect(document.querySelector("img.row-thumb-image")?.getAttribute("src")).toBe(cover);
  });

  it("lets the explicit Refresh bypass the stale window", async () => {
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(upNext).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Refresh this Pocket Casts list" }));

    await waitFor(() => expect(upNext).toHaveBeenCalledTimes(2));
  });

  it("keeps one manual refresh in flight across list switches", async () => {
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    const pending = deferred<ProviderItem[]>();
    upNext.mockReturnValueOnce(pending.promise);
    fireEvent.click(screen.getByRole("button", { name: "Refresh this Pocket Casts list" }));
    await waitFor(() => expect(upNext).toHaveBeenCalledTimes(2));
    expect(
      (screen.getByRole("button", { name: "Refresh this Pocket Casts list" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "New releases" }));
    expect(await screen.findByText("New Release")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Up Next" }));
    await new Promise((resolve) => setTimeout(resolve, 25));

    expect(upNext).toHaveBeenCalledTimes(2);
    expect(
      (screen.getByRole("button", { name: "Refresh this Pocket Casts list" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);

    pending.resolve([EPISODE_A]);
    await waitFor(() =>
      expect(
        (screen.getByRole("button", { name: "Refresh this Pocket Casts list" }) as HTMLButtonElement)
          .disabled,
      ).toBe(false),
    );
    expect(upNext).toHaveBeenCalledTimes(2);
  });

  it("keeps the old rows and selection with a warning when a refresh fails", async () => {
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Select Episode A"));

    upNext.mockRejectedValueOnce(
      new Error("Pocket Casts answered HTTP 500 for /user/up_next"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Refresh this Pocket Casts list" }));

    expect(await screen.findByText("The Pocket Casts list could not be refreshed")).toBeTruthy();
    expect(screen.getByText("Episode A")).toBeTruthy();
    expect((screen.getByLabelText("Select Episode A") as HTMLInputElement).checked).toBe(true);
    expect(screen.getByRole("button", { name: "Add 1 episode to watch" })).toBeTruthy();
    expect(upNext).toHaveBeenCalledTimes(2);
  });

  it("follows the sign-in flow on an expired session instead of showing stale rows", async () => {
    const client = makeClient();
    providerStatus.mockResolvedValue(SIGNED_OUT);
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    upNext.mockRejectedValueOnce(new Error("Sign in to Pocket Casts again."));
    fireEvent.click(screen.getByRole("button", { name: "Refresh this Pocket Casts list" }));

    expect(await screen.findByText("Your Pocket Casts session expired")).toBeTruthy();
    expect(screen.getByText("Sign in again")).toBeTruthy();
    expect(screen.queryByText("Episode A")).toBeNull();

    fireEvent.click(screen.getByText("Sign in again"));

    expect(await screen.findByLabelText("E-mail")).toBeTruthy();
    expect(signOut).toHaveBeenCalledTimes(1);
    expect(providerStatus).toHaveBeenCalled();
  });

  it("drops a vanished selection before it can reach the confirmation", async () => {
    const client = makeClient();
    upNext.mockResolvedValue([EPISODE_A, EPISODE_B]);
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(await screen.findByText("Episode B")).toBeTruthy();

    fireEvent.click(screen.getByLabelText("Select Episode A"));
    fireEvent.click(screen.getByLabelText("Select Episode B"));
    expect(screen.getByRole("button", { name: "Add 2 episodes to watch" })).toBeTruthy();

    upNext.mockResolvedValue([EPISODE_B]);
    fireEvent.click(screen.getByRole("button", { name: "Refresh this Pocket Casts list" }));

    await waitFor(() => expect(screen.queryByText("Episode A")).toBeNull());
    const add = screen.getByRole("button", { name: "Add 1 episode to watch" });
    expect(add).toBeTruthy();

    fireEvent.click(add);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).queryByText("Episode A")).toBeNull();
    expect(within(dialog).getAllByText(/Episode B/).length).toBeGreaterThan(0);
  });

  it("does not re-check an episode that disappears and later returns", async () => {
    const client = makeClient();
    upNext.mockResolvedValue([EPISODE_A, EPISODE_B]);
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    fireEvent.click(screen.getByLabelText("Select Episode A"));
    expect((screen.getByLabelText("Select Episode A") as HTMLInputElement).checked).toBe(true);

    upNext.mockResolvedValue([EPISODE_B]);
    fireEvent.click(screen.getByRole("button", { name: "Refresh this Pocket Casts list" }));
    await waitFor(() => expect(screen.queryByText("Episode A")).toBeNull());

    upNext.mockResolvedValue([EPISODE_A, EPISODE_B]);
    fireEvent.click(screen.getByRole("button", { name: "Refresh this Pocket Casts list" }));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    expect((screen.getByLabelText("Select Episode A") as HTMLInputElement).checked).toBe(false);
    expect(
      (screen.getByRole("button", { name: "Add episodes to watch" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("closes an open confirmation when a successful refresh changes its batch", async () => {
    const client = makeClient();
    const enqueue = vi.fn();
    render(panel(client, true, { enqueue }));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    fireEvent.click(screen.getByLabelText("Select Episode A"));
    fireEvent.click(screen.getByRole("button", { name: "Add 1 episode to watch" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getAllByText(/Episode A/).length).toBeGreaterThan(0);

    upNext.mockResolvedValue([
      item({
        id: "episode-a",
        title: "Episode A revised",
        url: "https://publisher.example/audio/episode-a-v2.mp3",
      }),
    ]);
    await client.invalidateQueries({
      queryKey: keys.providerList("pocket-casts", "up-next"),
    });

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(enqueue).not.toHaveBeenCalled();
    expect(screen.getByText("Episode A revised")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Add 1 episode to watch" }));
    const reviewed = await screen.findByRole("dialog");
    expect(within(reviewed).getAllByText(/Episode A revised/).length).toBeGreaterThan(0);

    fireEvent.click(within(reviewed).getByRole("button", { name: "Upload" }));
    expect(enqueue).toHaveBeenCalledTimes(1);
    const jobs = enqueue.mock.calls[0][0] as { detail: string }[];
    expect(jobs).toHaveLength(1);
    expect(jobs[0].detail).toContain("Episode A revised");
  });

  it("does not reopen a confirmation after the tab was hidden", async () => {
    const client = makeClient();
    const enqueue = vi.fn();
    const view = render(panel(client, true, { enqueue }));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    fireEvent.click(screen.getByLabelText("Select Episode A"));
    fireEvent.click(screen.getByRole("button", { name: "Add 1 episode to watch" }));
    expect(await screen.findByRole("dialog")).toBeTruthy();

    view.rerender(panel(client, false, { enqueue }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    view.rerender(panel(client, true, { enqueue }));
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(enqueue).not.toHaveBeenCalled();
    expect((screen.getByLabelText("Select Episode A") as HTMLInputElement).checked).toBe(true);
  });
});

describe("Pocket Casts playlists and archive", () => {
  it("lists manual and smart playlists and opens one playlist's episodes", async () => {
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(playlists).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Playlists" }));
    expect(await screen.findByText("Demo commute")).toBeTruthy();
    expect(screen.getByText("Manual")).toBeTruthy();
    expect(screen.getByText("Smart")).toBeTruthy();
    expect(screen.getByText("2 episodes")).toBeTruthy();
    expect(screen.getByText(/Download rules are ignored/)).toBeTruthy();
    expect(playlists).toHaveBeenCalledTimes(1);
    expect(playlistEpisodes).not.toHaveBeenCalled();

    const manualRow = screen.getByText("Demo commute").closest("li");
    expect(manualRow).toBeTruthy();
    fireEvent.click(within(manualRow as HTMLElement).getByRole("button", { name: "Episodes" }));

    expect(await screen.findByText("Episode B")).toBeTruthy();
    expect(playlistEpisodes).toHaveBeenCalledWith("pocket-casts", "playlist-manual");
    expect(playlists).toHaveBeenCalledTimes(1);
    // The episode list is headed by the playlist it belongs to, with its kind and count.
    expect(
      screen.getByRole("heading", { name: "Demo commute", level: 3 }),
    ).toBeTruthy();
    expect(screen.getByText("Manual")).toBeTruthy();
    expect(screen.getByText("2 episodes")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "All playlists" }));
    expect(await screen.findByText("Demo commute")).toBeTruthy();
    expect(screen.getByText("Short unplayed episodes")).toBeTruthy();

    const smartRow = screen.getByText("Short unplayed episodes").closest("li");
    expect(smartRow).toBeTruthy();
    fireEvent.click(within(smartRow as HTMLElement).getByRole("button", { name: "Episodes" }));
    expect(
      await screen.findByRole("heading", { name: "Short unplayed episodes", level: 3 }),
    ).toBeTruthy();
    expect(screen.getByText("Smart")).toBeTruthy();
    expect(screen.getByText(/Download rules are ignored/)).toBeTruthy();
  });

  it("archives one row after the dialog and restores it with Undo", async () => {
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Archive Episode A" }));
    const dialog = await screen.findByRole("dialog");
    expect(
      within(dialog).getByText(
        "Archive 1 episode in Pocket Casts? They leave Up Next and smart playlists.",
      ),
    ).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "Archive 1 episode" }));

    await waitFor(() =>
      expect(archiveEpisodes).toHaveBeenCalledWith(
        "pocket-casts",
        [{ id: "episode-a", podcastId: PODCAST_ID }],
        true,
      ),
    );
    expect(await screen.findByText(/Archived 1 episode in Pocket Casts/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() =>
      expect(archiveEpisodes).toHaveBeenLastCalledWith(
        "pocket-casts",
        [{ id: "episode-a", podcastId: PODCAST_ID }],
        false,
      ),
    );
  });

  it("archives the checked batch and disables the actions while busy", async () => {
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();

    fireEvent.click(screen.getByLabelText("Select Episode A"));
    fireEvent.click(screen.getByRole("button", { name: "Archive selected" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Archive 1 episode" }));
    await waitFor(() =>
      expect(archiveEpisodes).toHaveBeenCalledWith(
        "pocket-casts",
        [{ id: "episode-a", podcastId: PODCAST_ID }],
        true,
      ),
    );

    cleanup();
    render(panel(client, true, { syncBusy: true }));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    const archive = screen.getByRole("button", {
      name: "Archive Episode A",
    }) as HTMLButtonElement;
    expect(archive.disabled).toBe(true);
    expect(
      (screen.getByRole("button", { name: "Archive selected" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("shows a row action only when the episode names its podcast", async () => {
    upNext.mockResolvedValue([{ ...EPISODE_A, podcastId: null }]);
    const client = makeClient();
    render(panel(client, true));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Archive Episode A" })).toBeNull();
  });
});
