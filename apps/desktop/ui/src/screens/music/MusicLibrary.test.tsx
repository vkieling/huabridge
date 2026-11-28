// @vitest-environment jsdom

/**
 * The On watch library and its delete selection.
 *
 * The static tests keep the markup promises (one table, a checkbox per row, the playlist list).
 * The interactive ones drive the real screen: a click anywhere on a track row toggles that row's
 * checkbox, the checkbox itself toggles once, a text selection or an inert row does not select, and
 * the delete bar counts what the row clicks selected.
 */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";

import type { MusicLibrary as MusicLibraryView } from "../../data/types";
import MusicLibrary, { DeleteFailureNotice } from "./MusicLibrary";

/** Mirrors `UNREACHABLE_DELETE_NOTE` in `crates/huabridge-session/src/music_manage.rs`. */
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

/** Three addressable tracks plus the unaddressable one, for row-selection tests. */
const INDEXED_LIBRARY: MusicLibraryView = {
  ...LIBRARY,
  tracks: [
    { index: 0, title: "Glass Harbour", artist: "Neon Ferry", file: "glass_harbour.mp3" },
    { index: 1, title: "Harbour Lights", artist: "Neon Ferry", file: "harbour_lights.mp3" },
    { index: 2, title: "Late Ferry", artist: "Neon Ferry", file: "late_ferry.mp3" },
    { index: null, title: "No index", artist: "Unknown artist", file: "no_index.mp3" },
  ],
};

type LibraryProps = ComponentProps<typeof MusicLibrary>;

function renderMusic(props: Partial<LibraryProps> = {}) {
  return render(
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
      {...props}
    />,
  );
}

function trackRows(container: HTMLElement): HTMLTableRowElement[] {
  return Array.from(
    container.querySelectorAll<HTMLTableRowElement>("table.table-selectable tbody tr"),
  );
}

function checkboxOf(row: HTMLTableRowElement): HTMLInputElement {
  const input = row.querySelector<HTMLInputElement>('input[type="checkbox"]');
  if (input === null) throw new Error("the row has no checkbox");
  return input;
}

afterEach(() => {
  cleanup();
  window.getSelection()?.removeAllRanges();
});

describe("DeleteFailureNotice", () => {
  it("shows the delete guidance verbatim instead of a raw timeout", () => {
    const markup = renderToStaticMarkup(<DeleteFailureNotice message={UNREACHABLE_DELETE_NOTE} />);

    expect(markup).toContain(UNREACHABLE_DELETE_NOTE);
    expect(markup).toContain('role="alert"');
    expect(markup).not.toContain("transport timed out");
  });
});

describe("MusicLibrary storage stats", () => {
  it("marks the storage figures with the music area cue", () => {
    const markup = renderLibrary();

    expect(markup.match(/class="stat-area-dot"/g)).toHaveLength(3);
    expect(markup).toContain("--area-color:var(--area-music)");
    expect(markup).toContain(">Tracks<");
    expect(markup).toContain(">Free space<");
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
    expect(markup).toContain('class="table table-selectable"');
  });
});

describe("MusicLibrary track row selection", () => {
  it("toggles the row's checkbox when its text is clicked anywhere", () => {
    const { container } = renderMusic();
    const [first] = trackRows(container);
    const checkbox = checkboxOf(first);

    fireEvent.click(screen.getByText("Glass Harbour"));
    expect(checkbox.checked).toBe(true);
    expect(first.dataset.selected).toBe("true");

    fireEvent.click(screen.getByText("glass_harbour.mp3"));
    expect(checkbox.checked).toBe(false);
    expect(first.dataset.selected).toBeUndefined();
  });

  it("toggles once when the checkbox itself is clicked", () => {
    const { container } = renderMusic();
    const checkbox = checkboxOf(trackRows(container)[0]);

    // A real checkbox swallows its own click; the row handler must not toggle it back.
    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(true);

    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(false);
  });

  it("leaves a row without a watch id inert", () => {
    const { container } = renderMusic({ library: INDEXED_LIBRARY });
    const unaddressable = trackRows(container)[3];

    expect(unaddressable.dataset.selectable).toBe("false");
    expect(checkboxOf(unaddressable).disabled).toBe(true);

    fireEvent.click(screen.getByText("no_index.mp3"));
    expect(checkboxOf(unaddressable).checked).toBe(false);
    expect(unaddressable.dataset.selected).toBeUndefined();
  });

  it("leaves every row inert while selection is unavailable", () => {
    const { container } = renderMusic({ incomplete: true });
    const [first] = trackRows(container);

    expect(first.dataset.selectable).toBe("false");
    fireEvent.click(screen.getByText("Glass Harbour"));
    expect(checkboxOf(first).checked).toBe(false);
  });

  it("does not toggle when the click ends a text selection inside the row", () => {
    const { container } = renderMusic();
    const [first] = trackRows(container);
    const file = screen.getByText("glass_harbour.mp3");

    const range = document.createRange();
    range.selectNodeContents(file);
    const selection = window.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    expect(selection?.toString()).toBe("glass_harbour.mp3");

    fireEvent.click(file);
    expect(checkboxOf(first).checked).toBe(false);

    // Once the selection is gone the same row click selects the track again.
    selection?.removeAllRanges();
    fireEvent.click(file);
    expect(checkboxOf(first).checked).toBe(true);
  });

  it("updates the delete count from row clicks, not only from checkboxes", () => {
    const { container } = renderMusic({ library: INDEXED_LIBRARY });
    const rows = trackRows(container);

    fireEvent.click(screen.getByText("Glass Harbour"));
    fireEvent.click(screen.getByText("Late Ferry"));
    expect(screen.getByText("2 selected")).toBeTruthy();

    const deleteButton = screen.getByRole("button", { name: "Delete selected…" });
    expect(deleteButton.hasAttribute("disabled")).toBe(false);

    fireEvent.click(deleteButton);
    // The confirmation lists exactly the two rows the clicks selected.
    expect(screen.getByText("Delete 2 items?")).toBeTruthy();
    expect(screen.getByText(/^Track · Neon Ferry · late_ferry\.mp3$/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    fireEvent.click(rows[2]);
    expect(screen.getByText("1 selected")).toBeTruthy();
    expect(rows[2].dataset.selected).toBeUndefined();
  });

  it("treats Shift-click as a plain click, with no range selection", () => {
    const { container } = renderMusic({ library: INDEXED_LIBRARY });
    const rows = trackRows(container);

    fireEvent.click(screen.getByText("Glass Harbour"));
    fireEvent.click(screen.getByText("Late Ferry"), { shiftKey: true });

    expect(checkboxOf(rows[0]).checked).toBe(true);
    expect(checkboxOf(rows[1]).checked).toBe(false);
    expect(checkboxOf(rows[2]).checked).toBe(true);
    expect(screen.getByText("2 selected")).toBeTruthy();
  });

  it("keeps the checkbox the row's only focus stop and its Space activation intact", () => {
    const { container } = renderMusic();
    const [first] = trackRows(container);
    const checkbox = checkboxOf(first);

    // The row is a pointer target only: no tab stop, no widget role of its own.
    expect(first.hasAttribute("tabindex")).toBe(false);
    expect(first.getAttribute("role")).toBeNull();
    expect(first.querySelectorAll("a, button, input, select, textarea, [tabindex]")).toHaveLength(1);

    checkbox.focus();
    expect(document.activeElement).toBe(checkbox);

    // Nothing on the row cancels Space, so the browser still synthesises the checkbox click that
    // the row handler deliberately ignores.
    const space = new KeyboardEvent("keydown", { key: " ", bubbles: true, cancelable: true });
    expect(checkbox.dispatchEvent(space)).toBe(true);
    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(true);
  });

  it("still selects every track and playlist from the panel checkboxes", () => {
    const { container } = renderMusic({ library: INDEXED_LIBRARY });

    fireEvent.click(screen.getByLabelText("Select all tracks"));
    expect(trackRows(container).map((row) => checkboxOf(row).checked)).toEqual([
      true,
      true,
      true,
      false,
    ]);
    expect(screen.getByText("3 selected")).toBeTruthy();

    // The playlist panel's rows are labels around their checkbox and keep working.
    const playlistRow = screen.getByText("Morning").closest("label");
    if (playlistRow === null) throw new Error("the playlist row is not a label");
    fireEvent.click(playlistRow);
    expect(screen.getByText("4 selected")).toBeTruthy();
    expect((screen.getByLabelText("Select playlist Morning") as HTMLInputElement).checked).toBe(
      true,
    );
  });
});
