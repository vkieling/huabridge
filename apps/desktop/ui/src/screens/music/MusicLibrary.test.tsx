import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { MusicLibrary as MusicLibraryView } from "../../data/types";
import MusicLibrary, { DeleteFailureNotice } from "./MusicLibrary";

/** Mirrors `UNREACHABLE_DELETE_NOTE` in `crates/huawei-session/src/music_manage.rs`. */
const UNREACHABLE_DELETE_NOTE =
  "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then try again. Nothing was deleted, and there is no automatic retry.";

const LIBRARY: MusicLibraryView = {
  tracks: [
    { index: 0, title: "Glass Harbour", artist: "Neon Ferry", file: "glass_harbour.mp3" },
    { index: null, title: "No index", artist: "Unknown artist", file: "no_index.mp3" },
  ],
  playlists: [
    { id: 1, name: "Morning", tracks: 2 },
    { id: null, name: "Long run", tracks: 3 },
  ],
  formats: ["mp3", "wav"],
  maxTracks: 200,
  availableSpaceMb: 4_096,
  frameCount: 1,
  synced: true,
  readAt: "2026-11-22T16:38:00+01:00",
};

function renderLibrary(): string {
  return renderToStaticMarkup(
    <MusicLibrary
      library={LIBRARY}
      watchReadSkipped={false}
      localReadError={false}
      lastReadFailed={false}
      lastReadMessage={null}
      lastReadOk
      incomplete={false}
      staleKind={null}
      demoOn={false}
      experimental={false}
      modelName="Watch Fit 4"
      onDeleted={() => {}}
    />,
  );
}

describe("DeleteFailureNotice", () => {
  it("shows the delete guidance verbatim instead of a raw timeout", () => {
    const markup = renderToStaticMarkup(<DeleteFailureNotice message={UNREACHABLE_DELETE_NOTE} />);

    expect(markup).toContain(UNREACHABLE_DELETE_NOTE);
    expect(markup).toContain('role="alert"');
    expect(markup).not.toContain("transport timed out");
  });
});

describe("MusicLibrary selectable rows", () => {
  it("centres each playlist checkbox on the title and track-count pair", () => {
    const markup = renderLibrary();

    expect(markup.match(/class="select-row music-playlist-row"/g)).toHaveLength(2);
    expect(markup.match(/class="select-row-main"/g)).toHaveLength(2);
    expect(markup).toContain('<span class="list-title">Morning</span>');
    expect(markup).toContain('<span class="list-sub">2 tracks</span>');
    expect(markup).toContain("no id, cannot be deleted");
    expect(markup).not.toContain("music-select-row");
  });

  it("keeps the track table and its per-row checkbox for a watch without playlist ids", () => {
    const markup = renderLibrary();

    expect(markup).toContain('aria-label="Select track Glass Harbour"');
    expect(markup).toContain('aria-label="Select playlist Long run"');
    expect(markup).toContain('class="table"');
  });
});
