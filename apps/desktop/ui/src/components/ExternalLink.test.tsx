// @vitest-environment jsdom

/**
 * The external-link component keeps a real href but routes the click through the data source, so
 * the app window never navigates to the provider's page.
 */

import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { dataSource } from "../data";
import { ExternalLink } from "./ExternalLink";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("ExternalLink", () => {
  it("renders the real link with noopener noreferrer and no target window", () => {
    const { container } = render(
      <ExternalLink href="https://www.openstreetmap.org/copyright">OpenStreetMap</ExternalLink>,
    );
    const anchor = container.querySelector("a");

    expect(anchor?.getAttribute("href")).toBe("https://www.openstreetmap.org/copyright");
    expect(anchor?.getAttribute("rel")).toBe("noopener noreferrer");
    expect(anchor?.getAttribute("target")).toBeNull();
    expect(anchor?.textContent).toBe("OpenStreetMap");
  });

  it("sends the click to the system browser instead of navigating the window", () => {
    const open = vi.spyOn(dataSource, "openExternal").mockResolvedValue(undefined);
    const { container } = render(<ExternalLink href="https://cloud.huawei.com/">Huawei</ExternalLink>);

    const anchor = container.querySelector("a");
    expect(anchor).not.toBeNull();
    const clicked = fireEvent.click(anchor as HTMLAnchorElement);

    expect(clicked).toBe(false);
    expect(open).toHaveBeenCalledWith("https://cloud.huawei.com/");
  });
});
