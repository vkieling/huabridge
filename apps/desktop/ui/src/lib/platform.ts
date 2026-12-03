/**
 * The platform facts `about()` reports, and the one live-write gate every screen reads.
 *
 * The backend owns the decision (`apps/desktop/src-tauri/src/opener.rs`,
 * `LIVE_WATCH_WRITES_VERIFIED`) and reports it with the app info, so a screen never guesses from the
 * user agent. Live music and watch-face writes are verified on macOS only until the Linux Bluetooth
 * runbook in `docs/linux.md` is complete. Demo mode writes to the in-process simulator on every
 * platform: nothing there reaches a watch, so the gate never applies.
 */

import { useQuery } from "@tanstack/react-query";

import { dataSource } from "../data";
import type { AboutInfo } from "../data/types";
import { keys } from "./keys";

/** The connect screen's Linux note and the document it links to. */
export const LINUX_UNVERIFIED_NOTE = "Linux Bluetooth is unverified";
export const LINUX_DOC_URL = "https://github.com/vkieling/huabridge/blob/main/docs/linux.md";

/** Shown only if the backend withheld the reason while refusing writes; it should not happen. */
const WRITES_UNVERIFIED_FALLBACK =
  "Writing to the watch is off until Bluetooth is verified on real hardware.";

/** The app info query, shared by the About screen and every write control. */
export function useAbout() {
  return useQuery({
    queryKey: keys.about,
    queryFn: () => dataSource.about(),
    staleTime: Infinity,
  });
}

/**
 * The reason a live write control must show and disable itself, or `null` when a write may start.
 *
 * `demo` is the current demo-mode flag: a demo watch is the simulator, so its writes stay on on
 * every platform. While the app info is still loading the control keeps its normal state; the
 * backend gate is the authority and refuses with the same sentence.
 */
export function writeBlockedReason(
  demo: boolean,
  about: AboutInfo | undefined,
): string | null {
  if (demo) return null;
  if (about?.liveWatchWrites !== false) return null;
  return about.liveWriteBlockedReason ?? WRITES_UNVERIFIED_FALLBACK;
}

/** [`writeBlockedReason`] for a screen that already queried the app info. */
export function useWriteBlockedReason(demo: boolean): string | null {
  const about = useAbout();
  return writeBlockedReason(demo, about.data);
}
