/**
 * The About screen: identity, licence and links, the no-affiliation line and the bundled notices
 * dialog.
 *
 * Static markup covers the page; a jsdom render opens the Radix dialog to prove the notices
 * document reaches a scrollable region. Both use cache seeds, so no mock latency is involved.
 */

// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import type { AboutInfo } from "../data/types";
import { keys } from "../lib/keys";
import About, { DOCUMENTATION, ThirdPartyNoticesDialog } from "./About";

const ABOUT: AboutInfo = {
  name: "HuaBridge",
  tagline: "An unofficial desktop and CLI companion for Huawei watches",
  version: "0.1.0",
  license: "AGPL-3.0-or-later",
  sourceUrl: "https://github.com/vkieling/huabridge",
  platform: "macos",
  liveWatchWrites: true,
  liveWriteBlockedReason: null,
};

const NOTICES = `# Third-party notices

HuaBridge is licensed under AGPL-3.0-or-later.

## Bundled or vendored assets

| Component | License |
|---|---|
| uPlot | MIT |
`;

function client(): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.about, ABOUT);
  client.setQueryData(keys.notices, NOTICES);
  return client;
}

function renderPage(): string {
  return renderToStaticMarkup(
    <QueryClientProvider client={client()}>
      <MemoryRouter>
        <About />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(cleanup);

describe("About HuaBridge", () => {
  it("names the app, version, licence and source through the external-link component", () => {
    const markup = renderPage();

    expect(markup).toContain("About HuaBridge");
    expect(markup).toContain(ABOUT.tagline);
    expect(markup).toContain("0.1.0");
    expect(markup).toContain("AGPL-3.0-or-later");
    expect(markup).toContain(`href="${ABOUT.sourceUrl}"`);
    expect(markup).toContain(`href="${DOCUMENTATION}"`);
    expect(markup).toContain('rel="noopener noreferrer"');
  });

  it("states the no-affiliation line and credits Gadgetbridge", () => {
    const markup = renderPage();

    expect(markup).toContain(
      "Unofficial; not affiliated with Huawei, Honor, Google/YouTube, Spotify, Apple or Pocket Casts.",
    );
    expect(markup).toContain("Protocol knowledge from");
    expect(markup).toContain("Gadgetbridge");
    expect(markup).toContain("codeberg.org/Freeyourgadget/Gadgetbridge");
  });

  it("offers the third-party notices and names the bundled files", () => {
    const markup = renderPage();

    expect(markup).toContain("Third-party notices");
    expect(markup).toContain("Open notices");
    expect(markup).toContain("THIRD_PARTY_NOTICES.md");
    expect(markup).toContain("LICENSES/");
  });
});

describe("Third-party notices dialog", () => {
  it("shows the bundled document in a scrollable region", () => {
    render(
      <QueryClientProvider client={client()}>
        <ThirdPartyNoticesDialog open onClose={() => {}} />
      </QueryClientProvider>,
    );

    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.getByText(/Bundled or vendored assets/)).toBeTruthy();
    expect(screen.getByRole("region", { name: "Third-party notices text" })).toBeTruthy();
  });
});
