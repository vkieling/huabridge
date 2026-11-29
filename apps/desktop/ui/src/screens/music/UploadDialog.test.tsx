// @vitest-environment jsdom

/**
 * The shared upload confirmation.
 *
 * Radix only renders a dialog's portal in a real DOM, so these tests use jsdom and the client
 * renderer. They cover the promise the dialog makes to every source: one explicit confirmation,
 * a list in queue order, and closing or cancelling without sending anything.
 */

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";

import UploadDialog from "./UploadDialog";
import type { PendingUpload } from "./UploadDialog";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const SINGLE: PendingUpload = {
  fileName: "The Synthetic Signal - A one-second silence.mp3",
  title: "A one-second silence",
  artist: "The Synthetic Signal",
  bytes: 3_424_000,
};

const BATCH: PendingUpload[] = [
  {
    fileName:
      "An extremely long episode title that keeps going and has one unbroken_component_0123456789_abcdefghijklmnopqrstuvwxyz.mp3",
    title: "A long title",
    artist: "Demo Publisher",
    bytes: 1_000_000,
  },
  {
    fileName: "Harbour lights.mp3",
    title: "Harbour lights",
    artist: "Demo Harbour",
    bytes: 2_500_000,
  },
  {
    fileName: "The last episode.mp3",
    title: "The last episode",
    artist: "Demo Publisher",
    bytes: 500_000,
  },
];

let root: Root | null = null;
let container: HTMLDivElement | null = null;

function cleanup() {
  if (root !== null) {
    act(() => root?.unmount());
    root = null;
  }
  container?.remove();
  container = null;
  document.body.innerHTML = "";
}

function renderDialog({
  uploads = [SINGLE],
  demoOn = false,
  syncBusy = false,
  experimental = false,
  modelName = "HUAWEI WATCH FIT 4",
  onOpenChange = vi.fn<(open: boolean) => void>(),
  onConfirm = vi.fn<() => void>(),
}: {
  uploads?: PendingUpload[];
  demoOn?: boolean;
  syncBusy?: boolean;
  experimental?: boolean;
  modelName?: string;
  onOpenChange?: (open: boolean) => void;
  onConfirm?: () => void;
} = {}) {
  cleanup();
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
  act(() => {
    root?.render(
      <UploadDialog
        open
        onOpenChange={onOpenChange}
        uploads={uploads}
        demoOn={demoOn}
        syncBusy={syncBusy}
        experimental={experimental}
        modelName={modelName}
        onConfirm={onConfirm}
      />,
    );
  });
  return { onOpenChange, onConfirm };
}

function button(label: string): HTMLButtonElement {
  const match = Array.from(document.querySelectorAll("button")).find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  expect(match, `${label} button`).toBeDefined();
  return match as HTMLButtonElement;
}

function click(label: string) {
  act(() => button(label).click());
}

afterEach(cleanup);

describe("UploadDialog", () => {
  it("asks the one question, names a single file once, and keeps both actions exact", () => {
    renderDialog();
    const dialog = document.querySelector('[role="dialog"]');
    expect(dialog).not.toBeNull();
    expect(dialog?.getAttribute("aria-describedby")).toContain("music-upload-confirm-sub");
    expect(document.querySelector(".dialog-title")?.textContent).toBe("Upload to watch?");
    expect(document.getElementById("music-upload-confirm-sub")?.textContent).toBe(SINGLE.fileName);
    const occurrences = (document.body.textContent ?? "").split(SINGLE.fileName).length - 1;
    expect(occurrences).toBe(1);
    expect(document.body.textContent).toContain("3.3 MB · about 48 s");
    expect(button("Cancel")).toBeTruthy();
    expect(button("Upload")).toBeTruthy();
  });

  it("shows the batch count, total and approximate ETA above the ordered list", () => {
    renderDialog({ uploads: BATCH });

    expect(document.getElementById("music-upload-confirm-sub")?.textContent).toBe("3 tracks");
    expect(document.body.textContent).toContain("3.8 MB · about 56 s");
    const list = document.querySelector("ol.upload-confirm-list");
    expect(list).not.toBeNull();
    expect(Array.from(list?.querySelectorAll("li") ?? []).map((item) => item.textContent)).toEqual(
      BATCH.map((upload) => upload.fileName),
    );
    expect(list?.textContent).toContain(BATCH[0].fileName);
  });

  it("does not repeat the old connection, retry, replacement or playlist boilerplate", () => {
    renderDialog();

    for (const stale of [
      "This writes to your watch.",
      "Nothing is added to a playlist",
      "nothing already stored is replaced",
      "The watch must be connected",
      "A dropped connection is not retried",
      "each on its own Bluetooth connection",
      "excluding setup",
    ]) {
      expect(document.body.textContent).not.toContain(stale);
    }
  });

  it("shows demo and busy warnings only while they apply", () => {
    renderDialog();
    expect(document.body.textContent).not.toContain("Demo mode");
    expect(document.body.textContent).not.toContain("Another watch operation is running");
    expect(button("Upload").disabled).toBe(false);
    expect(button("Cancel").disabled).toBe(false);

    renderDialog({ demoOn: true });
    expect(document.body.textContent).toContain(
      "Demo mode sends this to the simulator, not a real watch.",
    );

    renderDialog({ syncBusy: true });
    expect(document.body.textContent).toContain(
      "Another watch operation is running. Wait for it to finish before uploading.",
    );
    expect(button("Upload").disabled).toBe(true);
    expect(button("Cancel").disabled).toBe(false);
    const busy = renderDialog({ syncBusy: true });
    click("Cancel");
    expect(busy.onOpenChange).toHaveBeenCalledWith(false);
  });

  it("confirms only on Upload and sends nothing when cancelled or dismissed", () => {
    const { onConfirm, onOpenChange } = renderDialog();
    expect(onConfirm).not.toHaveBeenCalled();

    click("Cancel");
    expect(onConfirm).not.toHaveBeenCalled();
    expect(onOpenChange).toHaveBeenCalledWith(false);

    act(() => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(onConfirm).not.toHaveBeenCalled();
    expect(onOpenChange).toHaveBeenCalledTimes(2);

    click("Upload");
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("shows the experimental warning only for the experimental tier", () => {
    renderDialog();
    expect(document.body.textContent).not.toContain("Experimental support");

    renderDialog({ experimental: true, modelName: "Huawei Watch Fit 3" });
    expect(document.body.textContent).toContain(
      "Experimental support: Huawei Watch Fit 3 hasn't been tested with this app; it uses a verified model's protocol behaviour. Continue?",
    );
    expect(document.body.textContent).toContain("docs/devices/verification.md");
    // Uploading still needs the confirmation; the warning adds a sentence, not a second step.
    expect(button("Upload").disabled).toBe(false);
  });

  it("keeps Upload disabled when there is nothing to send", () => {
    const { onConfirm } = renderDialog({ uploads: [] });

    expect(button("Upload").disabled).toBe(true);
    click("Upload");
    expect(onConfirm).not.toHaveBeenCalled();
  });
});
