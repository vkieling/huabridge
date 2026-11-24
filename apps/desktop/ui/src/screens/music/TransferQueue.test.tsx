/**
 * The transfer queue panel's four honest states: waiting with an estimate, running with progress,
 * finished with a compact status badge, and failed without a retry button.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { MusicUploadProgress, MusicUploadResult } from "../../data/types";
import type { TransferItem, TransferQueueState } from "../../lib/transfer-queue";
import TransferQueue from "./TransferQueue";

function item(overrides: Partial<TransferItem>): TransferItem {
  return {
    id: "a",
    label: "sample-55s.mp3",
    detail: "Sample · Unknown artist",
    bytes: 880_266,
    scope: "live:AA:BB:CC:DD:EE:FF",
    status: "pending",
    progress: null,
    result: null,
    error: null,
    cancelReason: null,
    stalePairing: false,
    startedAt: null,
    finishedAt: null,
    ...overrides,
  };
}

function progress(overrides: Partial<MusicUploadProgress> = {}): MusicUploadProgress {
  return {
    stage: "transferring",
    sent: 440_133,
    total: 880_266,
    elapsedMs: 24_000,
    connection: 1,
    maxConnections: 1,
    fraction: 0.5,
    ...overrides,
  };
}

function result(overrides: Partial<MusicUploadResult> = {}): MusicUploadResult {
  return {
    fileName: "sample-55s.mp3",
    title: "Sample",
    artist: "Unknown artist",
    fileId: 1,
    songIndex: 1,
    metadataSent: true,
    watchFileName: "3f6c1f9e-0000-4000-8000-000000000001.mp3",
    bytesSent: 880_266,
    ...overrides,
  };
}

function render(state: TransferQueueState): string {
  return renderToStaticMarkup(
    <TransferQueue
      state={state}
      onCancelPending={() => {}}
      onClearFinished={() => {}}
    />,
  );
}

describe("TransferQueue", () => {
  it("estimates a waiting item at the observed rate", () => {
    const markup = render({
      items: [item({})],
      running: false,
      pending: 1,
      settled: 0,
    });

    expect(markup).toContain("Waiting");
    expect(markup).toContain("About 48 s when its turn comes");
    expect(markup).toContain("Cancel waiting");
  });

  it("shows the running stage, bytes, rate and remaining estimate", () => {
    const markup = render({
      items: [item({ status: "running", progress: progress() })],
      running: true,
      pending: 0,
      settled: 0,
    });

    expect(markup).toContain("Sending the audio");
    expect(markup).toContain("440,133 / 880,266");
    expect(markup).toContain("KB/s");
    expect(markup).toContain("About 24 s left");
    expect(markup).toContain('role="progressbar"');
    expect(markup).toContain('aria-valuenow="50"');
    expect(markup).not.toContain("Cancel waiting");
  });

  it.each([true, false])("shows only the Uploaded badge after success (metadataSent=%s)", (metadataSent) => {
    const markup = render({
      items: [
        item({
          status: "done",
          result: result({ metadataSent }),
        }),
      ],
      running: false,
      pending: 0,
      settled: 1,
    });

    expect(markup).toContain(">Uploaded</span>");
    expect(markup).toContain("sample-55s.mp3");
    expect(markup).not.toContain("notice-accent");
    expect(markup).not.toContain("bytes transferred");
    expect(markup).not.toContain("Use Sync now");
    expect(markup).toContain("Clear finished");
  });

  it("shows a failed item without offering an automatic retry", () => {
    const markup = render({
      items: [
        item({
          status: "failed",
          error: "the watch closed the connection after 471,240 bytes",
        }),
      ],
      running: false,
      pending: 0,
      settled: 1,
    });

    expect(markup).toContain("Failed");
    expect(markup).toContain("the watch closed the connection after 471,240 bytes");
    expect(markup).not.toContain("Retry");
  });

  it("reports a cancelled item as never sent", () => {
    const markup = render({
      items: [item({ status: "cancelled" })],
      running: false,
      pending: 0,
      settled: 1,
    });

    expect(markup).toContain("Cancelled before it started. Nothing was sent.");
  });
});
