/**
 * The top bar pill keeps the link (pairing/session/battery) and the sync status side by side.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot, SyncProgress } from "../data/types";
import { syncStatusView } from "../lib/sync-status";
import { ConnectionPill } from "./ConnectionPill";

const NOW = "2026-11-23T12:00:00+01:00";

const LINK: ConnectionSnapshot = {
  phase: "disconnected",
  deviceId: "AA:BB:CC:DD:EE:FF",
  deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
  since: "2026-11-23T11:00:00+01:00",
  detail: "No Bluetooth link; the saved pairing stays available",
  batteryPercent: 71,
  charging: false,
  pairing: "paired",
  lastSync: {
    finishedAt: "2026-11-23T11:58:00+01:00",
    outcome: "ok",
    failedAreas: 0,
    readAreas: 6,
    totalAreas: 6,
  },
};

function progress(): SyncProgress {
  return {
    id: "sync-progress",
    startedAt: "2026-11-23T11:58:00+01:00",
    stage: "Reading activity",
    areas: [
      { area: "activity", label: "Activity", state: "done", records: 12, message: null },
      { area: "sleep", label: "Sleep", state: "running", records: null, message: null },
      { area: "files", label: "Files", state: "pending", records: null, message: null },
    ],
    fraction: 0.33,
  };
}

function render(
  sync = syncStatusView({
    busy: false,
    cancelling: false,
    progress: null,
    run: null,
    error: null,
    last: LINK.lastSync,
    now: NOW,
  }),
  link: ConnectionSnapshot = LINK,
): string {
  return renderToStaticMarkup(<ConnectionPill link={link} now={NOW} sync={sync} />);
}

describe("ConnectionPill", () => {
  it("keeps the link words and battery next to the sync status", () => {
    const markup = render();

    expect(markup).toContain("Paired · idle");
    expect(markup).toContain("71%");
    expect(markup).toContain("Synced");
    expect(markup).toContain("2 min ago");
    expect(markup).toContain('role="status"');
    // Saved history appears once, in the link tooltip; the sync span adds no second copy.
    expect(markup.match(/synced 2 min ago/g)).toHaveLength(1);
  });

  it("shows the battery as a small level mark coloured by state", () => {
    const normal = render(undefined, LINK);
    const low = render(undefined, { ...LINK, batteryPercent: 15 });
    const critical = render(undefined, { ...LINK, batteryPercent: 8 });

    expect(normal).toContain('class="connection-battery"');
    expect(normal).toContain('data-battery-tone="ok"');
    expect(low).toContain('data-battery-tone="warning"');
    expect(critical).toContain('data-battery-tone="negative"');
  });

  it("does not turn no selection into 'Not synced'", () => {
    const noWatch = { ...LINK, deviceId: null, deviceName: "No watch", batteryPercent: null };
    const markup = render(
      syncStatusView({
        busy: false,
        cancelling: false,
        progress: null,
        run: null,
        error: null,
        last: null,
        now: NOW,
      }),
      noWatch,
    );

    expect(markup).toContain("No watch selected");
    expect(markup).not.toContain("Not synced");
    expect(markup).not.toContain("connection-sync");
    expect(markup).not.toContain("connection-divider");
  });

  it("shows a running read with a stable area count and a live region", () => {
    const markup = render(
      syncStatusView({
        busy: true,
        cancelling: false,
        progress: progress(),
        run: null,
        error: null,
        last: LINK.lastSync,
        now: NOW,
      }),
    );

    expect(markup).toContain('data-sync-state="busy"');
    expect(markup).toContain('data-busy="true"');
    expect(markup).toContain("Syncing");
    expect(markup).toContain("1 of 3");
    expect(markup).toContain("Reading activity");
    // The link is not overwritten by the read: the RFCOMM link is idle while the session reads.
    expect(markup).toContain("Paired · idle");
  });

  it("keeps a failed read visible without turning the link into a failure", () => {
    const markup = render(
      syncStatusView({
        busy: false,
        cancelling: false,
        progress: null,
        run: null,
        error: "The watch stopped answering after 3 blocks",
        last: LINK.lastSync,
        now: NOW,
      }),
    );

    expect(markup).toContain("Sync failed");
    expect(markup).toContain('data-sync-state="error"');
    expect(markup).toContain("The watch stopped answering after 3 blocks");
    expect(markup).toContain("Paired · idle");
    expect(markup).not.toContain("Session failed");
  });
});
