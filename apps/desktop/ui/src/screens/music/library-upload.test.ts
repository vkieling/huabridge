/**
 * The YouTube library upload path that the Transfers tab does not build itself.
 *
 * YouTube's library upload must share Files/Pocket Casts' `withWatchWrite` refresh and the Music
 * screen's "changed after the last read" marker. The command is the data source's, so these tests
 * spy on it and assert the wrapper's observable effects rather than starting an upload.
 */

import { QueryClient } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";

import { dataSource } from "../../data";
import type { MusicUploadResult } from "../../data/types";
import { keys } from "../../lib/keys";
import { createLibraryUpload } from "./library-upload";

const RESULT: MusicUploadResult = {
  fileName: "Demo Channel - Example Session One.mp3",
  title: "Example Session One",
  artist: "Demo Channel",
  fileId: 3,
  songIndex: 3,
  metadataSent: true,
  watchFileName: "00000000-0000-4000-8000-000000000003.mp3",
  bytesSent: 3_424_000,
};

function client(): QueryClient {
  return new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
}

describe("YouTube library upload path", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("sends the confirmed file, refreshes watch data and records the upload marker", async () => {
    const upload = vi.spyOn(dataSource, "uploadLibraryTrack").mockResolvedValue(RESULT);
    const onUploaded = vi.fn();
    const queryClient = client();
    queryClient.setQueryData(keys.music, { seeded: true });

    const result = await createLibraryUpload(queryClient, onUploaded)(
      "demoTrack01",
      true,
      true,
      () => {},
    );

    expect(upload).toHaveBeenCalledTimes(1);
    expect(upload.mock.calls[0][0]).toBe("demoTrack01");
    expect(upload.mock.calls[0][1]).toBe(true);
    expect(onUploaded).toHaveBeenCalledTimes(1);
    expect(result).toEqual(RESULT);
    // The same withWatchWrite path as Files and Pocket Casts: the cached music list is stale.
    expect(queryClient.getQueryState(keys.music)?.isInvalidated).toBe(true);
  });

  it("does not record the marker when the watch upload fails", async () => {
    vi.spyOn(dataSource, "uploadLibraryTrack").mockRejectedValue(
      new Error("The watch stopped answering."),
    );
    const onUploaded = vi.fn();

    await expect(
      createLibraryUpload(client(), onUploaded)("demoTrack01", true, true, () => {}),
    ).rejects.toThrow("The watch stopped answering.");

    expect(onUploaded).not.toHaveBeenCalled();
  });
});
