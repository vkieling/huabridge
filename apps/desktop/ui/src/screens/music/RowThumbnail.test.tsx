// @vitest-environment jsdom

/**
 * The fixed row cover: its decorative, lazy `<img>` and the icon fallback.
 *
 * The fallback is exercised with a real `error` event and with a missing URL; both must keep the
 * same 40 px box and show the source's tab icon.
 */

import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { RowThumbnail, ROW_THUMBNAIL_SIZE } from "./RowThumbnail";

afterEach(cleanup);

describe("RowThumbnail", () => {
  it("renders a decorative lazy image with no referrer and a fixed size", () => {
    const { container } = render(
      <RowThumbnail
        src="https://i.ytimg.com/vi/demoTrack01/default.jpg"
        source="youtube"
      />,
    );

    const image = container.querySelector("img");
    expect(image).not.toBeNull();
    expect(image?.getAttribute("src")).toBe(
      "https://i.ytimg.com/vi/demoTrack01/default.jpg",
    );
    expect(image?.getAttribute("alt")).toBe("");
    expect(image?.getAttribute("loading")).toBe("lazy");
    expect(image?.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(image?.getAttribute("width")).toBe(String(ROW_THUMBNAIL_SIZE));
    expect(image?.getAttribute("height")).toBe(String(ROW_THUMBNAIL_SIZE));
    expect(container.querySelector(".row-thumb-fallback")).toBeNull();
  });

  it("falls back to the source tab icon when no image was reported", () => {
    const { container } = render(<RowThumbnail src={null} source="pocket-casts" />);

    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector('[data-icon="pocket-casts"]')).not.toBeNull();
  });

  it("replaces a failed image with the source tab icon without resizing the row", () => {
    const { container } = render(
      <RowThumbnail src="https://i.scdn.co/image/example" source="spotify" />,
    );

    const image = container.querySelector("img");
    expect(image).not.toBeNull();
    fireEvent.error(image!);

    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector('[data-icon="spotify"]')).not.toBeNull();
    expect(container.querySelector(".row-thumb")).not.toBeNull();
  });
});
