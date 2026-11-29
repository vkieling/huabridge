/**
 * App settings: theme, data source and the map tile switch without a watch.
 *
 * The component is rendered to static markup. The screen deliberately has no device query, so a
 * missing or failed watch read must not affect it; that is asserted on the query client as well as
 * in the markup.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { AccountStatus, DemoStatus, StartupStatus } from "../data/types";
import { keys } from "../lib/keys";
import AppSettings from "./AppSettings";
import { ACCOUNT_CONFIRMATION, ChangeAccountBody } from "./AccountSettings";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const ACCOUNT: AccountStatus = {
  configured: true,
  masked: "•••••••••0123",
  source: "app",
  pairingsAffected: 0,
};
const DEMO: DemoStatus = {
  enabled: true,
  label: "Simulator · demo data",
  directory: "/tmp/huabridge-desktop-demo-example",
};
const STARTUP: StartupStatus = {
  knownWatch: true,
  checkOnOpen: true,
  automaticCheck: true,
  phase: "ready",
  detail: "Saved watch restored. Cached screens stay available.",
  checkedAt: "2026-11-22T16:29:00+01:00",
};

function render(
  status?: DemoStatus,
  account: AccountStatus | null = ACCOUNT,
  startup: StartupStatus | null = STARTUP,
): { markup: string; client: QueryClient } {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  if (status) client.setQueryData(keys.demo, status);
  if (account) client.setQueryData(keys.account, account);
  if (startup) client.setQueryData(keys.startup, startup);
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AppSettings />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return { markup, client };
}

describe("App settings without a watch", () => {
  it("renders every preference without reading the device", () => {
    const { markup, client } = render(LIVE);

    expect(markup).toContain("App settings");
    expect(markup).toContain("These controls work without a watch.");
    expect(markup).toContain("Appearance");
    expect(markup).toContain("Data source");
    expect(markup).toContain('id="maps"');
    expect(client.getQueryState(keys.device)).toBeUndefined();
  });
});

describe("App settings theme", () => {
  it("offers light, dark and system with the current choice pressed", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain("Light");
    expect(markup).toContain("Dark");
    expect(markup).toMatch(/aria-pressed="true"[^>]*>System<\/button>/);
  });
});

describe("App settings data source", () => {
  it("shows the live label and an off switch by default", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain("Current source");
    expect(markup).toContain("Live watch");
    expect(markup).toContain('aria-label="Use demo data (simulator, no Bluetooth)"');
    expect(markup).toContain('role="switch"');
    expect(markup).toContain('aria-checked="false"');
    expect(markup).not.toContain("Mock · lane H");
  });

  it("shows the simulator label and an on switch when demo is enabled", () => {
    const { markup } = render(DEMO);

    expect(markup).toContain("Simulator · demo data");
    expect(markup).toContain("/tmp/huabridge-desktop-demo-example");
    expect(markup).toContain('aria-checked="true"');
  });

  it("disables the switch until the current source has been read", () => {
    const { markup } = render(undefined);

    expect(markup).toContain("Reading the source…");
    expect(markup).toContain("disabled");
  });
});

describe("App settings map tiles", () => {
  it("keeps tiles on by default and ties the privacy description to the switch", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain('id="maps"');
    expect(markup).toContain("Route map tiles");
    expect(markup).toContain("On by default.");
    expect(markup).toContain("The GPS track itself stays on this machine.");
    expect(markup).toContain("tile.openstreetmap.org");
    expect(markup).toMatch(/role="switch"[^>]*aria-checked="true"[^>]*aria-label="Load map tiles"/);
    expect(markup).toMatch(/aria-label="Load map tiles"[^>]*aria-describedby="map-tiles-note"/);
    expect(markup).not.toContain("Turning tiles on shares where you were.");
    expect(markup).not.toContain("No network requests");
    expect(markup).not.toContain("Nothing calls the network");
  });

  it("lets the provider be configured independently of the switch", () => {
    const { markup } = render(LIVE);
    const tileInput = markup.match(/<input id="tile-url"[^>]*\/>/)?.[0] ?? "";

    expect(tileInput).toContain('value="https://tile.openstreetmap.org/{z}/{x}/{y}.png"');
    expect(tileInput).not.toContain("disabled");
    expect(markup).toContain("The provider is saved here even while tiles are off");
    expect(markup).toContain("requests go to this host whenever tiles are on");
  });
});

describe("App settings Huawei account", () => {
  it("shows the source and the masked id without the real id", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain("Huawei account");
    expect(markup).toContain("The numeric ID of the Huawei account the watch is bound to.");
    expect(markup).toContain("Set in this app · •••••••••0123");
    expect(markup).toContain("App setting");
    expect(markup).toContain("Change…");
    expect(markup).toContain("Remove app value");
    expect(markup).toContain('href="/help/huawei-account"');
    expect(markup).not.toContain("1234567890123");
  });

  it("explains a missing id and offers no Remove for an environment value", () => {
    const { markup } = render(LIVE, {
      configured: true,
      masked: "•••••••••9876",
      source: "environment",
      pairingsAffected: 0,
    });

    expect(markup).toContain("From HUABRIDGE_USER_ID in the environment · •••••••••9876");
    expect(markup).toContain("Environment");
    expect(markup).not.toContain("Remove app value");
  });

  it("says when no account is configured", () => {
    const { markup } = render(LIVE, {
      configured: false,
      masked: null,
      source: "none",
      pairingsAffected: 0,
    });

    expect(markup).toContain("Not set");
    expect(markup).not.toContain("Remove app value");
  });
});

describe("App settings startup", () => {
  it("shows the remembered watch and its default-on check setting", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain("Startup");
    expect(markup).toContain("Check the saved watch when HuaBridge opens");
    expect(markup).toContain("One read-only authenticated check");
    expect(markup).toMatch(
      /role="switch"[^>]*aria-checked="true"[^>]*aria-label="Check the saved watch when HuaBridge opens"/,
    );
    expect(markup).toContain("never pairs");
  });

  it("shows a saved off setting after the user turns it off", () => {
    const { markup } = render(LIVE, ACCOUNT, { ...STARTUP, checkOnOpen: false });

    expect(markup).toMatch(
      /role="switch"[^>]*aria-checked="false"[^>]*aria-label="Check the saved watch when HuaBridge opens"/,
    );
    expect(markup).toContain("turn it off here");
  });

  it("disables the switch in demo mode and without a known watch", () => {
    const demo = render(DEMO, ACCOUNT, STARTUP).markup;
    expect(demo).toContain("Unavailable while demo data is selected");

    const empty = render(LIVE, ACCOUNT, { ...STARTUP, knownWatch: false, checkOnOpen: false }).markup;
    expect(empty).toContain("Available after a watch has completed a pairing");
  });
});

describe("Change account form", () => {
  const STATUS: AccountStatus = {
    configured: true,
    masked: "•••••••••0123",
    source: "app",
    pairingsAffected: 1,
  };

  function body(acknowledged: boolean): string {
    return renderToStaticMarkup(
      <MemoryRouter>
        <ChangeAccountBody
          status={STATUS}
          value="1234567890123"
          acknowledged={acknowledged}
          needConfirmation={false}
          pending={false}
          failure={null}
          onValueChange={() => {}}
          onAcknowledgedChange={() => {}}
          onConfirm={() => {}}
          onCancel={() => {}}
        />
      </MemoryRouter>,
    );
  }

  it("warns about saved pairings and requires the acknowledgement", () => {
    const unchecked = body(false);
    const checked = body(true);

    expect(unchecked).toContain(ACCOUNT_CONFIRMATION);
    expect(unchecked).toContain("I understand the saved pairing will need to be made again.");
    expect(unchecked).toMatch(/<button[^>]*disabled[^>]*>Save account ID<\/button>/);
    expect(checked).not.toMatch(/<button[^>]*disabled[^>]*>Save account ID<\/button>/);
  });

  it("uses a numeric, non-persisted input", () => {
    const markup = body(false);
    const input = markup.match(/<input id="account-id"[^>]*\/>/)?.[0] ?? "";

    expect(input).toContain('inputMode="numeric"');
    expect(input).toContain('pattern="[0-9]*"');
    expect(input).toContain('autoComplete="off"');
    expect(input).toContain('value="1234567890123"');
    expect(markup).toContain("1–64 digits.");
  });
});
