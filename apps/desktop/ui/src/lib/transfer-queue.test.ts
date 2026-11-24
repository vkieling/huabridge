import { describe, expect, it } from "vitest";

import type { MusicUploadProgress, MusicUploadResult } from "../data/types";
import { STOPPED_AFTER_FAILURE, TransferQueue } from "./transfer-queue";
import type { TransferJob } from "./transfer-queue";

function result(fileName: string): MusicUploadResult {
  return {
    fileName,
    title: fileName,
    artist: "Unknown artist",
    fileId: 1,
    songIndex: 1,
    metadataSent: true,
    watchFileName: fileName,
    bytesSent: 1_024,
  };
}

function progress(overrides: Partial<MusicUploadProgress> = {}): MusicUploadProgress {
  return {
    stage: "transferring",
    sent: 512,
    total: 1_024,
    elapsedMs: 1_000,
    connection: 1,
    maxConnections: 1,
    fraction: 0.5,
    ...overrides,
  };
}

function job(
  id: string,
  run: TransferJob["run"],
): TransferJob {
  return { id, label: `${id}.mp3`, detail: "Artist", bytes: 1_024, run };
}

describe("TransferQueue", () => {
  it("runs confirmed jobs one at a time, in order", async () => {
    const order: string[] = [];
    const queue = new TransferQueue();

    queue.enqueue([
      job("a", async () => {
        order.push("a:start");
        await Promise.resolve();
        order.push("a:end");
        return result("a.mp3");
      }),
      job("b", async () => {
        order.push("b:start");
        await Promise.resolve();
        order.push("b:end");
        return result("b.mp3");
      }),
    ]);

    await queue.whenIdle();

    expect(order).toEqual(["a:start", "a:end", "b:start", "b:end"]);
    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual(["done", "done"]);
    expect(queue.getSnapshot().running).toBe(false);
    expect(queue.getSnapshot().pending).toBe(0);
  });

  it("shows the running item's progress and only one item at a time", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const queue = new TransferQueue();

    queue.enqueue([
      job("a", async (onProgress) => {
        onProgress(progress({ sent: 256, fraction: 0.25 }));
        await gate;
        return result("a.mp3");
      }),
      job("b", async () => result("b.mp3")),
    ]);

    const running = queue.getSnapshot();
    expect(running.items[0].status).toBe("running");
    expect(running.items[1].status).toBe("pending");
    expect(running.running).toBe(true);
    expect(running.pending).toBe(1);
    expect(running.items[0].progress?.sent).toBe(256);

    release();
    await queue.whenIdle();
    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual(["done", "done"]);
  });

  it("cancels waiting items but lets the running connection finish", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    let secondRan = false;
    const queue = new TransferQueue();

    queue.enqueue([
      job("a", async () => {
        await gate;
        return result("a.mp3");
      }),
      job("b", async () => {
        secondRan = true;
        return result("b.mp3");
      }),
    ]);

    queue.cancelPending();
    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual(["running", "cancelled"]);
    expect(queue.getSnapshot().pending).toBe(0);

    release();
    await queue.whenIdle();

    expect(secondRan).toBe(false);
    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual(["done", "cancelled"]);
  });

  it("stops the batch after a failed job and never retries it", async () => {
    let attempts = 0;
    let nextStarted = false;
    const queue = new TransferQueue();

    queue.enqueue([
      job("bad", async () => {
        attempts += 1;
        throw new Error("the watch closed the connection");
      }),
      job("next", async () => {
        nextStarted = true;
        return result("next.mp3");
      }),
    ]);

    await queue.whenIdle();

    expect(attempts).toBe(1);
    expect(nextStarted).toBe(false);
    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual([
      "failed",
      "cancelled",
    ]);
    expect(queue.getSnapshot().items[0].error).toBe("the watch closed the connection");
    expect(queue.getSnapshot().items[1].cancelReason).toBe(STOPPED_AFTER_FAILURE);
  });

  it("flags a stale-pairing failure for its own notice", async () => {
    const queue = new TransferQueue();

    queue.enqueue([
      job("stale", async () => {
        throw new Error(
          "The watch no longer accepts this computer's stored pairing (it was probably reset).",
        );
      }),
    ]);

    await queue.whenIdle();

    expect(queue.getSnapshot().items[0].status).toBe("failed");
    expect(queue.getSnapshot().items[0].stalePairing).toBe(true);
  });

  it("ignores a duplicate job ID so a double click cannot queue the same upload twice", async () => {
    let runs = 0;
    const queue = new TransferQueue();
    const duplicate = job("same", async () => {
      runs += 1;
      return result("same.mp3");
    });

    queue.enqueue([duplicate]);
    queue.enqueue([duplicate]);
    await queue.whenIdle();

    expect(runs).toBe(1);
    expect(queue.getSnapshot().items).toHaveLength(1);
  });

  it("cancels waiting items from another watch but keeps the current scope's queue", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const queue = new TransferQueue();

    queue.enqueue([
      { ...job("a", async () => {
        await gate;
        return result("a.mp3");
      }), scope: "live:A" },
      { ...job("b", async () => result("b.mp3")), scope: "live:A" },
      { ...job("c", async () => result("c.mp3")), scope: "live:B" },
    ]);

    queue.cancelPendingOutsideScope("live:B", "The selected watch changed.");

    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual([
      "running",
      "cancelled",
      "pending",
    ]);
    expect(queue.getSnapshot().items[1].cancelReason).toBe("The selected watch changed.");

    release();
    await queue.whenIdle();
    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual([
      "done",
      "cancelled",
      "done",
    ]);
  });

  it("ignores an empty scope so the first link snapshot cannot cancel a queue", async () => {
    const queue = new TransferQueue();
    queue.enqueue([{ ...job("a", async () => result("a.mp3")), scope: "" }]);

    queue.cancelPendingOutsideScope("", "The selected watch changed.");

    expect(queue.getSnapshot().items[0].status).toBe("running");
    await queue.whenIdle();
  });

  it("clears and cancels only the requested scope", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const queue = new TransferQueue();
    queue.enqueue([
      { ...job("a", async () => {
        await gate;
        return result("a.mp3");
      }), scope: "live:A" },
      { ...job("b", async () => result("b.mp3")), scope: "live:B" },
    ]);

    queue.cancelPending("live:B");
    expect(queue.getSnapshot().items[1].cancelReason).toBe(
      "Cancelled before it started. Nothing was sent.",
    );
    queue.clearFinished("live:A");
    expect(queue.getSnapshot().items).toHaveLength(2);

    release();
    await queue.whenIdle();
    queue.clearFinished("live:A");
    expect(queue.getSnapshot().items.map((item) => item.id)).toEqual(["b"]);
  });

  it("clears finished rows but keeps waiting ones", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const queue = new TransferQueue();

    queue.enqueue([
      job("a", async () => {
        await gate;
        return result("a.mp3");
      }),
      job("b", async () => result("b.mp3")),
    ]);

    queue.cancelPending();
    queue.clearFinished();
    expect(queue.getSnapshot().items.map((item) => item.status)).toEqual(["running"]);

    release();
    await queue.whenIdle();
    queue.clearFinished();
    expect(queue.getSnapshot().items).toHaveLength(0);
    expect(queue.getSnapshot().settled).toBe(0);
  });
});
