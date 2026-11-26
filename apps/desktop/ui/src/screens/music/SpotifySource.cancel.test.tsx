// @vitest-environment jsdom

/**
 * The Spotify read's Cancel path: the button exists only while the read runs, the backend command
 * is called, and the rejected read returns to the idle state as a quiet "Cancelled" note rather
 * than an error.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { dataSource } from "../../data";
import type { MusicLibrary, SpotifyToolStatus } from "../../data/types";
import { keys } from "../../lib/keys";
import type { MusicSourceProps } from "./sources";
import SpotifySource from "./SpotifySource";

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

const PROPS: MusicSourceProps = {
  library: LIBRARY,
  unsupported: false,
  syncBusy: false,
  note: "",
  uploadMusic: () => Promise.reject(new Error("not used")),
  uploadProviderEpisode: () => Promise.reject(new Error("not used")),
  uploadLibraryTrack: () => Promise.reject(new Error("not used")),
  enqueue: () => {},
};

const PLAYLIST_URL = "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC";

function panel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.spotifyToolStatus, READY);
  return (
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SpotifySource {...PROPS} />
      </MemoryRouter>
    </QueryClientProvider>
  );
}

beforeEach(() => {
  vi.spyOn(dataSource, "spotifyToolStatus").mockResolvedValue(READY);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Spotify read cancellation", () => {
  it("shows Cancel while reading and returns to a quiet idle state after it", async () => {
    let rejectRead: ((error: Error) => void) | null = null;
    vi.spyOn(dataSource, "spotifyResolve").mockReturnValue(
      new Promise((_, reject) => {
        rejectRead = reject;
      }),
    );
    const cancel = vi.spyOn(dataSource, "spotifyCancelResolve").mockImplementation(async () => {
      rejectRead?.(new Error("The Spotify read was cancelled."));
    });

    render(panel());
    fireEvent.change(screen.getByLabelText("Spotify playlist, album or track link"), {
      target: { value: PLAYLIST_URL },
    });
    fireEvent.click(screen.getByRole("button", { name: "Load" }));

    const cancelButton = await screen.findByRole("button", {
      name: "Cancel the Spotify read",
    });
    expect(screen.queryByRole("alert")).toBeNull();

    fireEvent.click(cancelButton);

    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "Cancel the Spotify read" })).toBeNull(),
    );
    expect(cancel).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Cancelled")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(
      (screen.getByRole("button", { name: "Load" }) as HTMLButtonElement).disabled,
    ).toBe(false);
  });

  it("shows Cancelling… after the button is pressed", async () => {
    let rejectRead: ((error: Error) => void) | null = null;
    vi.spyOn(dataSource, "spotifyResolve").mockReturnValue(
      new Promise((_, reject) => {
        rejectRead = reject;
      }),
    );
    const state: { finish: (() => void) | null } = { finish: null };
    vi.spyOn(dataSource, "spotifyCancelResolve").mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          state.finish = () => {
            rejectRead?.(new Error("The Spotify read was cancelled."));
            resolve();
          };
        }),
    );

    render(panel());
    fireEvent.change(screen.getByLabelText("Spotify playlist, album or track link"), {
      target: { value: PLAYLIST_URL },
    });
    fireEvent.click(screen.getByRole("button", { name: "Load" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Cancel the Spotify read" }),
    );

    expect(screen.getByRole("button", { name: "Cancel the Spotify read" })).toHaveProperty(
      "disabled",
      true,
    );
    expect(screen.getByText("Cancelling…")).toBeTruthy();

    state.finish?.();
    await waitFor(() => expect(screen.getByText("Cancelled")).toBeTruthy());
  });
});
