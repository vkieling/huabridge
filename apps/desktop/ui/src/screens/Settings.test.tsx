/**
 * The Settings "Data source" panel.
 *
 * The component is rendered to static markup: the assertion is about what the screen offers, and
 * the switch's click path is covered by `switchDemoMode`'s test in `lib/demo.test.ts`.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { DemoStatus } from "../data/types";
import { keys } from "../lib/keys";
import Settings from "./Settings";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const DEMO: DemoStatus = {
  enabled: true,
  label: "Simulator · demo data",
  directory: "/tmp/huawei-desktop-demo-example",
};

function render(status?: DemoStatus): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  if (status) client.setQueryData(keys.demo, status);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <Settings />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Settings data source panel", () => {
  it("shows the live label and an off switch by default", () => {
    const markup = render(LIVE);

    expect(markup).toContain("Data source");
    expect(markup).toContain("Current source");
    expect(markup).toContain("Live watch");
    expect(markup).toContain('aria-label="Use demo data (simulator, no Bluetooth)"');
    expect(markup).toContain('role="switch"');
    expect(markup).toContain('aria-checked="false"');
    expect(markup).not.toContain("Mock · lane H");
  });

  it("shows the simulator label and an on switch when demo is enabled", () => {
    const markup = render(DEMO);

    expect(markup).toContain("Simulator · demo data");
    expect(markup).toContain("/tmp/huawei-desktop-demo-example");
    expect(markup).toContain('aria-checked="true"');
  });

  it("disables the switch until the current source has been read", () => {
    const markup = render(undefined);

    expect(markup).toContain("Reading the source…");
    expect(markup).toContain("disabled");
  });
});
