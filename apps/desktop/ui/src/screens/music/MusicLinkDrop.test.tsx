// @vitest-environment jsdom

/**
 * The Music drop surface: one transient hint, tab routing with the current query preserved, and no
 * route out of a dialog portal.
 */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { createPortal } from "react-dom";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import MusicLinkDrop, { useMusicLinkDrop } from "./MusicLinkDrop";
import { DROP_UNSUPPORTED_MESSAGE } from "./link-drop";

const SPOTIFY_URL = "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC";

function transfer(uri: string): {
  types: string[];
  files: { length: number };
  getData: (type: string) => string;
} {
  return {
    types: ["text/uri-list"],
    files: { length: 0 },
    getData: (type) => (type === "text/uri-list" ? uri : ""),
  };
}

function effectTransfer(effectAllowed: string): ReturnType<typeof transfer> & {
  effectAllowed: string;
  dropEffect: string;
} {
  return { ...transfer(SPOTIFY_URL), effectAllowed, dropEffect: "none" };
}

function Probe() {
  const { intent } = useMusicLinkDrop();
  return <output data-testid="intent">{intent?.url ?? ""}</output>;
}

function LocationProbe() {
  const location = useLocation();
  return <output data-testid="location">{location.search}</output>;
}

function Harness() {
  const [portal] = useState(() => document.createElement("div"));
  if (!portal.isConnected) document.body.append(portal);
  return (
    <MusicLinkDrop>
      <Probe />
      <LocationProbe />
      {createPortal(<div data-testid="dialog">Dialog</div>, portal)}
    </MusicLinkDrop>
  );
}

function renderSurface() {
  return render(
    <MemoryRouter initialEntries={["/music?keep=yes"]}>
      <Harness />
    </MemoryRouter>,
  );
}

afterEach(cleanup);

describe("MusicLinkDrop", () => {
  it("shows one neutral hint while a drag is inside and clears it on leave", () => {
    renderSurface();
    const surface = screen.getByTestId("music-link-drop");

    fireEvent.dragEnter(surface, { dataTransfer: transfer(SPOTIFY_URL) });
    expect(screen.getByText("Drop a YouTube, Spotify or Apple Music link")).toBeTruthy();

    fireEvent.dragLeave(surface, { dataTransfer: transfer(SPOTIFY_URL) });
    expect(screen.queryByText("Drop a YouTube, Spotify or Apple Music link")).toBeNull();
  });

  it.each([
    { effectAllowed: "copy", expected: "copy" },
    { effectAllowed: "link", expected: "link" },
    { effectAllowed: "uninitialized", expected: "copy" },
  ])(
    "advertises a compatible drop effect for $effectAllowed drags",
    ({ effectAllowed, expected }) => {
      renderSurface();
      const dataTransfer = effectTransfer(effectAllowed);

      fireEvent.dragOver(screen.getByTestId("music-link-drop"), { dataTransfer });

      expect(dataTransfer.dropEffect).toBe(expected);
    },
  );

  it("routes a dropped link to its tab and preserves the other query parameters", () => {
    renderSurface();

    fireEvent.drop(screen.getByTestId("music-link-drop"), {
      dataTransfer: transfer(SPOTIFY_URL),
    });

    expect(screen.getByTestId("intent").textContent).toBe(SPOTIFY_URL);
    expect(screen.getByTestId("location").textContent).toContain("tab=spotify");
    expect(screen.getByTestId("location").textContent).toContain("keep=yes");
  });

  it("refuses an unsupported link without changing the route", () => {
    renderSurface();

    fireEvent.drop(screen.getByTestId("music-link-drop"), {
      dataTransfer: transfer("https://example.com/not-a-music-link"),
    });

    expect(screen.getByRole("alert").textContent).toContain(DROP_UNSUPPORTED_MESSAGE);
    expect(screen.getByTestId("intent").textContent).toBe("");
    expect(screen.getByTestId("location").textContent).toBe("?keep=yes");
  });

  it("does not route a drop that lands in a dialog portal", () => {
    renderSurface();

    fireEvent.drop(screen.getByTestId("dialog"), {
      dataTransfer: transfer(SPOTIFY_URL),
    });

    expect(screen.getByTestId("intent").textContent).toBe("");
    expect(screen.getByTestId("location").textContent).toBe("?keep=yes");
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
