/**
 * The Spotify read status: every phase, the counts, the fallback when counts never arrive, the
 * always-visible hint and the elapsed time.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { SpotifyResolveProgress } from "../../../data/types";
import { formatReadElapsed, spotifyReadStatus, SPOTIFY_READ_HINT } from "./logic";
import ResolveStatus from "./ResolveStatus";

function markup(progress: SpotifyResolveProgress | null, elapsedMs = 0): string {
  return renderToStaticMarkup(<ResolveStatus progress={progress} elapsedMs={elapsedMs} />);
}

const HINT = SPOTIFY_READ_HINT;

describe("the Spotify read status", () => {
  it("starts with a spinner, the Spotify sentence, the hint and the elapsed time", () => {
    const html = markup(null, 8_000);
    expect(html).toContain("Reading the playlist from Spotify…");
    expect(html).toContain(HINT);
    expect(html).toContain("8 s");
    expect(html).toContain("spotify-resolve-spinner");
    expect(html).not.toContain('role="progressbar"');
  });

  it("keeps reading the list while spotDL has not reported a total", () => {
    const html = markup({ stage: "readingList", completed: null, total: null }, 12_000);
    expect(html).toContain("Reading the playlist from Spotify…");
    expect(html).toContain(HINT);
    expect(html).not.toContain('role="progressbar"');
  });

  it("shows the matching counts and a determinate bar", () => {
    const html = markup({ stage: "matching", completed: 23, total: 80 }, 65_000);
    expect(html).toContain("Matching songs on YouTube Music: 23 of 80");
    expect(html).toContain('role="progressbar"');
    expect(html).toContain('aria-valuenow="29"');
    expect(html).toContain("width:29%");
    expect(html).toContain(HINT);
    expect(html).toContain("1 min 05 s");
  });

  it("offers Cancel only while the panel passes a handler, and shows the pressed state", () => {
    const html = renderToStaticMarkup(
      <ResolveStatus
        progress={{ stage: "matching", completed: 23, total: 80 }}
        elapsedMs={65_000}
        onCancel={() => {}}
      />,
    );
    expect(html).toContain('aria-label="Cancel the Spotify read"');
    expect(html).toContain(">Cancel</button>");

    const pressed = renderToStaticMarkup(
      <ResolveStatus
        progress={null}
        elapsedMs={8_000}
        onCancel={() => {}}
        cancelling
      />,
    );
    expect(pressed).toContain("Cancelling…");
    expect(pressed).toContain("disabled");
  });

  it("falls back to an indeterminate message when the counts never arrive", () => {
    const html = markup({ stage: "matching", completed: null, total: null }, 30_000);
    expect(html).toContain("Matching songs on YouTube Music…");
    expect(html).toContain(HINT);
    expect(html).toContain("30 s");
    expect(html).not.toContain('role="progressbar"');
  });

  it("says it is checking the matches after spotDL finishes", () => {
    const html = markup({ stage: "done", completed: 80, total: 80 }, 95_000);
    expect(html).toContain("Checking the YouTube matches…");
    expect(html).toContain(HINT);
    expect(html).not.toContain('role="progressbar"');
  });

  it("formats elapsed time in seconds and minutes", () => {
    expect(formatReadElapsed(0)).toBe("0 s");
    expect(formatReadElapsed(8_900)).toBe("8 s");
    expect(formatReadElapsed(65_000)).toBe("1 min 05 s");
    expect(formatReadElapsed(2 * 60_000 + 5_000)).toBe("2 min 05 s");
  });

  it("never invents a fraction without both counts", () => {
    expect(spotifyReadStatus({ stage: "matching", completed: 23, total: null }).fraction).toBeNull();
    expect(spotifyReadStatus({ stage: "matching", completed: null, total: 80 }).fraction).toBeNull();
    expect(spotifyReadStatus({ stage: "matching", completed: 84, total: 80 }).fraction).toBe(1);
  });
});
