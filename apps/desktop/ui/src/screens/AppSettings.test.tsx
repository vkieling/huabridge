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

import type { AccountStatus, DemoStatus, StartupStatus, WorkoutDetail, WorkoutSummary } from "../data/types";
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
  directory: "/tmp/huabridge-demo-example",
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
    expect(markup).toContain("Appearance");
    expect(markup).toContain("Data source");
    expect(markup).toContain('id="maps"');
    expect(client.getQueryState(keys.device)).toBeUndefined();
  });
});

describe("App settings data source", () => {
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
    expect(markup).toContain("GPS track stays on this machine.");
    expect(markup).toContain("tile.openstreetmap.org");
    expect(markup).toMatch(/role="switch"[^>]*aria-checked="true"[^>]*aria-label="Load map tiles"/);
    expect(markup).toMatch(/aria-label="Load map tiles"[^>]*aria-describedby="map-tiles-note"/);
    expect(markup).not.toContain("Turning tiles on shares where you were.");
    expect(markup).not.toContain("No network requests");
    expect(markup).not.toContain("Nothing calls the network");
  });
});

describe("App settings heart-rate zones", () => {
  function renderWithWorkout(): string {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(keys.demo, LIVE);
    client.setQueryData(keys.account, ACCOUNT);
    client.setQueryData(keys.startup, STARTUP);
    client.setQueryData(keys.workouts(), [WORKOUT_SUMMARY]);
    client.setQueryData(keys.workout(WORKOUT_SUMMARY.id), WORKOUT_DETAIL);
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <MemoryRouter>
          <AppSettings />
        </MemoryRouter>
      </QueryClientProvider>,
    );
  }

  it("offers the recorded default and a live preview from the newest workout", () => {
    const markup = renderWithWorkout();

    expect(markup).toContain("Heart-rate zones");
    expect(markup).toContain("Recorded in the workout (fallback: max HR)");
    expect(markup).toContain("Preview: Heart-rate reserve with max 200 bpm");
    expect(markup).toContain("resting 60 bpm (session minimum)");
    expect(markup).toContain("143–164 bpm");
  });

  it("shows the age and manual controls only for the chosen sources", () => {
    const markup = render(LIVE).markup;

    expect(markup).toContain("Observed (highest in the last 30 days)");
    expect(markup).toContain("Automatic (the session&#x27;s minimum)");
    expect(markup).not.toContain('id="max-hr-age"');
    expect(markup).not.toContain('id="max-hr-manual"');
    expect(markup).not.toContain('id="resting-hr-manual"');
  });
});

const WORKOUT_SUMMARY: WorkoutSummary = {
  id: "w-test",
  number: 7,
  kind: "running",
  kindLabel: "Running",
  start: "2026-11-20T08:00:00+01:00",
  durationSeconds: 1_800,
  distanceMeters: 5_000,
  elevationGainMeters: null,
  kcal: 320,
  avgHeartRate: 148,
  maxHeartRate: 200,
  minHeartRate: 60,
  paceSecondsPerKm: 360,
  vo2Max: 45.2,
  maxMet: 846_000,
  load: 82,
  aerobicTe: 3.1,
  anaerobicTe: 0.6,
  hasRoute: true,
  hrZoneMethod: "hrr",
};

const WORKOUT_DETAIL: WorkoutDetail = {
  ...WORKOUT_SUMMARY,
  splits: [],
  zones: [],
  samples: [],
  route: [],
  sections: [],
  elevation: null,
  vo2MaxBaseline: null,
  hrMaxBaseline: 200,
  hrZoneMethod: "hrr",
  hrZoneMethodSource: "workout",
  recordedHrZoneMethod: "hrr",
  hrMaxSource: "observed",
  restingHrSource: "auto",
  hrMaxReference: 200,
  restingHrReference: 60,
  export: { gpx: true, tcx: true, tcxReason: null },
  notes: [],
};

describe("App settings Huawei account", () => {
  it("shows the source and the masked id without the real id", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain("Huawei account");
    expect(markup).toContain("Stored only on this computer.");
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
    expect(markup).toMatch(
      /role="switch"[^>]*aria-checked="true"[^>]*aria-label="Check the saved watch when HuaBridge opens"/,
    );
    expect(markup).toContain("never pairs");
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
});
