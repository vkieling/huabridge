/**
 * YouTube's confirmed library upload, shared with the Transfers tab.
 *
 * It is the same path as Files and Pocket Casts: `withWatchWrite` refreshes every watch-derived
 * screen after the upload closes its connection, and `onUploaded` records that the On watch
 * snapshot predates this file. Without the marker a YouTube upload would leave the Music screen
 * showing the cached list as if it had been read after the write.
 */

import type { QueryClient } from "@tanstack/react-query";

import { dataSource } from "../../data";
import { withWatchWrite } from "../../lib/refresh";
import type { UploadLibraryTrackFn } from "./sources";

export function createLibraryUpload(
  queryClient: QueryClient,
  onUploaded: () => void,
): UploadLibraryTrackFn {
  return async (id, confirmed, experimentalConfirmed, onProgress) => {
    const result = await withWatchWrite(queryClient, () =>
      dataSource.uploadLibraryTrack(id, confirmed, experimentalConfirmed, onProgress),
    );
    onUploaded();
    return result;
  };
}
