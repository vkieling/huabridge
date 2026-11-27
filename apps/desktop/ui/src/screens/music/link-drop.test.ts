// @vitest-environment jsdom

/**
 * The drop parser and its per-panel consumer.
 *
 * The parser is the only place that looks at a `DataTransfer`: one URI-list entry (comments
 * ignored) or one whitespace-free plain-text value, never HTML or files. The consumer is the guard
 * that keeps an in-flight read's result from being paired with a newly dropped URL.
 */

import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  DROP_BUSY_MESSAGE,
  DROP_CHARACTERS_MESSAGE,
  DROP_CREDENTIALS_MESSAGE,
  DROP_EMPTY_MESSAGE,
  DROP_FILES_MESSAGE,
  DROP_HTML_MESSAGE,
  DROP_MULTIPLE_MESSAGE,
  DROP_PROTOCOL_MESSAGE,
  DROP_UNSUPPORTED_MESSAGE,
  parseMusicLinkDrop,
  preferredDropEffect,
  useDroppedLink,
} from "./link-drop";
import type { DropData, DroppedLinkOptions } from "./link-drop";

const YOUTUBE_URL = "https://www.youtube.com/playlist?list=PLdemoPlaylist00000000000000000001";
const SPOTIFY_URL = "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC";
const APPLE_MUSIC_URL =
  "https://music.apple.com/us/playlist/example-apple-music-playlist/pl.demoAppleMusic0000000000000001";

function data(
  formats: Record<string, string>,
  options: { types?: string[]; files?: number } = {},
): { drop: DropData; asked: string[] } {
  const asked: string[] = [];
  const drop: DropData = {
    types: options.types ?? Object.keys(formats),
    files: { length: options.files ?? 0 },
    getData: (format) => {
      asked.push(format);
      return formats[format] ?? "";
    },
  };
  return { drop, asked };
}

afterEach(cleanup);

describe("parseMusicLinkDrop", () => {
  it("accepts one URI-list entry and ignores comment lines", () => {
    const { drop, asked } = data({
      "text/uri-list": `# copied from the browser\r\n${SPOTIFY_URL}\r\n`,
    });

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: true, tab: "spotify", url: SPOTIFY_URL });
    expect(asked).not.toContain("text/html");
  });

  it("routes each provider to its own tab", () => {
    const youtube = data({ "text/uri-list": YOUTUBE_URL });
    const spotify = data({ "text/plain": SPOTIFY_URL });
    const apple = data({ "text/uri-list": APPLE_MUSIC_URL });

    expect(parseMusicLinkDrop(youtube.drop)).toEqual({
      ok: true,
      tab: "youtube",
      url: YOUTUBE_URL,
    });
    expect(parseMusicLinkDrop(spotify.drop)).toEqual({
      ok: true,
      tab: "spotify",
      url: SPOTIFY_URL,
    });
    expect(parseMusicLinkDrop(apple.drop)).toEqual({
      ok: true,
      tab: "apple-music",
      url: APPLE_MUSIC_URL,
    });
  });

  it("trims surrounding whitespace from one plain-text URL", () => {
    const { drop } = data({ "text/plain": `  ${YOUTUBE_URL}\n` });

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: true, tab: "youtube", url: YOUTUBE_URL });
  });

  it("refuses more than one URI, even when one of them is supported", () => {
    const { drop } = data({
      "text/uri-list": `${SPOTIFY_URL}\n${YOUTUBE_URL}\n`,
    });

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_MULTIPLE_MESSAGE });
  });

  it("refuses multi-link plain text instead of guessing", () => {
    const { drop } = data({ "text/plain": `${SPOTIFY_URL} ${YOUTUBE_URL}` });

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_MULTIPLE_MESSAGE });
  });

  it("refuses a nonempty URI list that has only comments instead of using plain text", () => {
    const { drop } = data({
      "text/uri-list": "# a comment\n\n# another\n",
      "text/plain": SPOTIFY_URL,
    });

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_EMPTY_MESSAGE });
  });

  it("falls back to plain text when the URI-list format is missing or empty", () => {
    const missing = data({ "text/plain": SPOTIFY_URL });
    const empty = data({ "text/uri-list": "  \r\n ", "text/plain": SPOTIFY_URL });

    expect(parseMusicLinkDrop(missing.drop)).toEqual({
      ok: true,
      tab: "spotify",
      url: SPOTIFY_URL,
    });
    expect(parseMusicLinkDrop(empty.drop)).toEqual({
      ok: true,
      tab: "spotify",
      url: SPOTIFY_URL,
    });
  });

  it("refuses credentials even when a provider validator would see a normalized host", () => {
    for (const value of [
      "https://user:secret@open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
      "https://user@www.youtube.com/playlist?list=PLdemoPlaylist00000000000000000001",
      "https://user:secret@music.apple.com/us/playlist/example/pl.demoAppleMusic0000000000000001",
    ]) {
      const { drop } = data({ "text/uri-list": value });
      expect(parseMusicLinkDrop(drop)).toEqual({
        ok: false,
        message: DROP_CREDENTIALS_MESSAGE,
      });
    }
  });

  it("refuses whitespace and control characters a URL parser would normalize away", () => {
    for (const value of [
      "https://open.spotify.com/playlist/4uLU6hM\tCjMI75M1A2tKUQC",
      "https://open.spotify.com/playlist/4uLU6hM CjMI75M1A2tKUQC",
      "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC ",
      "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC\t",
      " https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
      "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC\u0000",
      "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC\u007f",
      "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC\u009f",
    ]) {
      const { drop } = data({ "text/uri-list": value });
      expect(parseMusicLinkDrop(drop)).toEqual({
        ok: false,
        message: DROP_CHARACTERS_MESSAGE,
      });
    }
  });

  it("ignores HTML when a safe URI list is present", () => {
    const { drop, asked } = data(
      {
        "text/uri-list": SPOTIFY_URL,
        "text/html": `<a href="${SPOTIFY_URL}">Open</a>`,
      },
      { types: ["text/uri-list", "text/html"] },
    );

    expect(parseMusicLinkDrop(drop).ok).toBe(true);
    expect(asked).not.toContain("text/html");
  });

  it("refuses an HTML-only drop without parsing it", () => {
    const { drop, asked } = data(
      { "text/html": `<a href="${SPOTIFY_URL}">Open</a>` },
      { types: ["text/html"] },
    );

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_HTML_MESSAGE });
    expect(asked).not.toContain("text/html");
  });

  it("refuses any drop that carries files, even beside a supported link", () => {
    const { drop } = data(
      { "text/uri-list": SPOTIFY_URL, "text/plain": SPOTIFY_URL },
      { types: ["Files", "text/uri-list", "text/plain"], files: 1 },
    );

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_FILES_MESSAGE });
  });

  it("refuses unsafe and non-https protocols before provider validation", () => {
    for (const value of [
      "javascript:alert(1)",
      "file:///Users/example/song.mp3",
      "data:text/html,<p>song</p>",
      "http://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
    ]) {
      const { drop } = data({ "text/plain": value });
      expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_PROTOCOL_MESSAGE });
    }
  });

  it("refuses a public provider URL its own validator rejects", () => {
    for (const value of [
      "https://www.youtube.com/channel/example",
      "https://open.spotify.com/collection/tracks",
      "https://music.apple.com/us/library/playlist/pl.example",
      "https://example.com/playlist/example",
    ]) {
      const { drop } = data({ "text/uri-list": value });
      expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_UNSUPPORTED_MESSAGE });
    }
  });

  it("refuses an empty or missing drop safely", () => {
    expect(parseMusicLinkDrop(null)).toEqual({ ok: false, message: DROP_EMPTY_MESSAGE });
    expect(parseMusicLinkDrop(undefined)).toEqual({ ok: false, message: DROP_EMPTY_MESSAGE });
    expect(parseMusicLinkDrop(data({}).drop)).toEqual({ ok: false, message: DROP_EMPTY_MESSAGE });
  });

  it("treats a throwing getData as an empty drop", () => {
    const drop: DropData = {
      types: ["text/plain"],
      files: { length: 0 },
      getData: () => {
        throw new Error("format unavailable");
      },
    };

    expect(parseMusicLinkDrop(drop)).toEqual({ ok: false, message: DROP_EMPTY_MESSAGE });
  });
});

describe("preferredDropEffect", () => {
  it("prefers copy whenever the source allows it", () => {
    for (const allowed of ["copy", "copyLink", "copyMove", "all", "uninitialized", ""]) {
      expect(preferredDropEffect(allowed)).toBe("copy");
    }
    expect(preferredDropEffect(undefined)).toBe("copy");
  });

  it("uses link only for link-only drags", () => {
    expect(preferredDropEffect("link")).toBe("link");
    expect(preferredDropEffect("linkMove")).toBe("link");
  });

  it("never forces an incompatible effect", () => {
    expect(preferredDropEffect("move")).toBe("none");
    expect(preferredDropEffect("none")).toBe("none");
    expect(preferredDropEffect("unexpected")).toBe("none");
  });
});

describe("useDroppedLink", () => {
  function options(overrides: Partial<DroppedLinkOptions> = {}): DroppedLinkOptions {
    return {
      intent: { tab: "spotify", url: SPOTIFY_URL, nonce: 1 },
      tab: "spotify",
      disabled: false,
      apply: () => {},
      onOutcome: () => {},
      ...overrides,
    };
  }

  it("applies a drop once and never again when busy state changes", () => {
    const apply = vi.fn();
    const outcome = vi.fn();
    const { rerender } = renderHook((props: DroppedLinkOptions) => useDroppedLink(props), {
      initialProps: options({ apply, onOutcome: outcome }),
    });

    expect(apply).toHaveBeenCalledTimes(1);
    expect(apply).toHaveBeenCalledWith(SPOTIFY_URL);
    expect(outcome).toHaveBeenLastCalledWith({ tab: "spotify", status: "applied" });

    rerender(options({ apply, onOutcome: outcome, disabled: true }));
    rerender(options({ apply, onOutcome: outcome, disabled: false }));
    expect(apply).toHaveBeenCalledTimes(1);
  });

  it("blocks a drop while a read runs and never replays it afterwards", () => {
    const apply = vi.fn();
    const outcome = vi.fn();
    const { rerender } = renderHook((props: DroppedLinkOptions) => useDroppedLink(props), {
      initialProps: options({ apply, onOutcome: outcome, disabled: true }),
    });

    expect(apply).not.toHaveBeenCalled();
    expect(outcome).toHaveBeenLastCalledWith({
      tab: "spotify",
      status: "blocked",
      message: DROP_BUSY_MESSAGE,
    });

    rerender(options({ apply, onOutcome: outcome, disabled: false }));
    expect(apply).not.toHaveBeenCalled();
  });

  it("focuses the field when it mounts after the drop", () => {
    const apply = vi.fn();
    const field: { current: HTMLInputElement | null } = { current: null };
    const { rerender } = renderHook((props: DroppedLinkOptions) => useDroppedLink(props), {
      initialProps: options({ apply, field }),
    });

    expect(apply).toHaveBeenCalledTimes(1);

    const input = document.createElement("input");
    document.body.append(input);
    field.current = input;
    rerender(options({ apply, field }));

    expect(document.activeElement).toBe(input);
  });

  it("applies the next nonce after an earlier one was consumed", () => {
    const apply = vi.fn();
    const { rerender } = renderHook((props: DroppedLinkOptions) => useDroppedLink(props), {
      initialProps: options({ apply }),
    });

    rerender(
      options({
        apply,
        intent: { tab: "spotify", url: `${SPOTIFY_URL}?si=2`, nonce: 2 },
      }),
    );
    expect(apply).toHaveBeenCalledTimes(2);
    expect(apply).toHaveBeenLastCalledWith(`${SPOTIFY_URL}?si=2`);
  });

  it("ignores a drop for another provider tab", () => {
    const apply = vi.fn();
    const outcome = vi.fn();
    renderHook((props: DroppedLinkOptions) => useDroppedLink(props), {
      initialProps: options({
        apply,
        onOutcome: outcome,
        intent: { tab: "youtube", url: YOUTUBE_URL, nonce: 3 },
      }),
    });

    expect(apply).not.toHaveBeenCalled();
    expect(outcome).not.toHaveBeenCalled();
  });
});
