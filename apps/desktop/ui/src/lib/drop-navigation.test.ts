// @vitest-environment jsdom

/**
 * The shell's window-level drop guard.
 *
 * WKWebView's default for an external URL or file drop is to navigate. These tests assert that the
 * guard cancels that default for the document, still lets text land in an ordinary editable field,
 * and never blocks propagation (so the Music screen can keep handling its own drops).
 */

import { afterEach, describe, expect, it, vi } from "vitest";

import {
  installDropNavigationGuard,
  isSafeInternalTextDrop,
} from "./drop-navigation";

interface FakeTransfer {
  types: string[];
  files: { length: number };
}

function dragEvent(type: string, transfer: FakeTransfer): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", { value: transfer });
  return event;
}

const externalLink: FakeTransfer = { types: ["text/uri-list", "text/plain"], files: { length: 0 } };
const audioFile: FakeTransfer = { types: ["Files"], files: { length: 1 } };
const plainText: FakeTransfer = { types: ["text/plain"], files: { length: 0 } };

let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
  document.body.replaceChildren();
});

describe("installDropNavigationGuard", () => {
  it("cancels navigation for an external link drop on the page", () => {
    cleanup = installDropNavigationGuard(window);
    const event = dragEvent("drop", externalLink);

    document.body.dispatchEvent(event);

    expect(event.defaultPrevented).toBe(true);
  });

  it("also cancels dragover so the browser still delivers a drop", () => {
    cleanup = installDropNavigationGuard(window);
    const event = dragEvent("dragover", externalLink);

    document.body.dispatchEvent(event);

    expect(event.defaultPrevented).toBe(true);
  });

  it("does not stop propagation, so the Music screen can still route its drop", () => {
    cleanup = installDropNavigationGuard(window);
    const seen = vi.fn();
    window.addEventListener("drop", seen);
    const event = dragEvent("drop", externalLink);

    document.body.dispatchEvent(event);

    expect(seen).toHaveBeenCalledTimes(1);
    window.removeEventListener("drop", seen);
  });

  it("lets text drop into an ordinary editable field", () => {
    cleanup = installDropNavigationGuard(window);
    const input = document.createElement("input");
    document.body.append(input);
    const event = dragEvent("drop", plainText);

    input.dispatchEvent(event);

    expect(event.defaultPrevented).toBe(false);
  });

  it("still blocks a file dropped onto an input, so no audio file is imported", () => {
    cleanup = installDropNavigationGuard(window);
    const input = document.createElement("input");
    document.body.append(input);
    const event = dragEvent("drop", audioFile);

    input.dispatchEvent(event);

    expect(event.defaultPrevented).toBe(true);
  });

  it("classifies editable text and every file drop correctly", () => {
    const input = document.createElement("input");
    const bodyDrop = dragEvent("drop", plainText);

    expect(
      isSafeInternalTextDrop({
        ...(bodyDrop as unknown as DragEvent),
        target: input,
        dataTransfer: plainText as unknown as DataTransfer,
      }),
    ).toBe(true);
    expect(
      isSafeInternalTextDrop({
        ...(bodyDrop as unknown as DragEvent),
        target: input,
        dataTransfer: audioFile as unknown as DataTransfer,
      }),
    ).toBe(false);
    expect(
      isSafeInternalTextDrop({
        ...(bodyDrop as unknown as DragEvent),
        target: document.body,
        dataTransfer: plainText as unknown as DataTransfer,
      }),
    ).toBe(false);
  });

  it("stops guarding after cleanup", () => {
    const stop = installDropNavigationGuard(window);
    stop();
    const event = dragEvent("drop", externalLink);

    document.body.dispatchEvent(event);

    expect(event.defaultPrevented).toBe(false);
  });
});
