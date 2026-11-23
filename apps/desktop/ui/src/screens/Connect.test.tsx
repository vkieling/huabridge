/**
 * Connect's watch picker and preflight.
 *
 * The picker is a native radio group: each row is a label around one radio input, so the browser
 * supplies click, Space and arrow-key selection. These tests render static markup for the
 * structure and the controlled `checked` state; the click and keyboard paths themselves are native
 * browser behaviour.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { DemoStatus, DeviceSummary } from "../data/types";
import { keys } from "../lib/keys";
import { DEFAULT_SYNC_AREAS } from "../app-context";
import Connect, {
  FIRST_SYNC_AREAS,
  WatchPicker,
  deviceDisplayName,
  resolveDevice,
} from "./Connect";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const DEMO: DemoStatus = { enabled: true, label: "Simulator · demo data", directory: "/tmp/demo" };

const FIRST: DeviceSummary = {
  id: "dev-first",
  name: "HUAWEI WATCH FIT 4-EXAMPLE",
  model: "HUAWEI WATCH FIT 4",
  firmware: "20.0.0.99",
  addressMasked: "FF:EE:DD:CC:BB:AA",
  paired: false,
  lastSeen: "2026-11-21T09:15:00+01:00",
};

const SECOND: DeviceSummary = {
  id: "dev-second",
  name: "HUAWEI WATCH FIT 4 (second)",
  model: "HUAWEI WATCH FIT 4",
  firmware: "20.0.0.52",
  addressMasked: "11:22:33:44:55:66",
  paired: true,
  lastSeen: null,
};

function render(status: DemoStatus, devices: DeviceSummary[]): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.demo, status);
  client.setQueryData(keys.devices, devices);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/connect"]}>
        <Connect />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Connect demo offer", () => {
  it("offers the simulator when live and the list is empty", () => {
    const markup = render(LIVE, []);

    expect(markup).toContain("No paired watch found");
    expect(markup).toContain("Explore with demo data");
  });

  it("offers the simulator when every listed model is unknown", () => {
    const markup = render(LIVE, [{ ...FIRST, model: "Unknown" }]);

    expect(markup).toContain("None of these is a watch this build recognises.");
    expect(markup).toContain("Explore with demo data");
  });

  it("does not offer the simulator once a known watch is listed", () => {
    const markup = render(LIVE, [FIRST]);

    expect(markup).not.toContain("Explore with demo data");
    expect(markup).toContain("HUAWEI WATCH FIT 4");
  });

  it("does not offer the simulator while demo data is already on", () => {
    const markup = render(DEMO, []);

    expect(markup).not.toContain("Explore with demo data");
    expect(markup).toContain("Demo data · no Bluetooth is used");
  });
});

describe("Connect watch picker", () => {
  it("renders one native radio per watch and checks the first by default", () => {
    const markup = render(LIVE, [FIRST, SECOND]);

    expect(markup.match(/name="watch-to-pair"/g)).toHaveLength(2);
    expect(markup).toContain('checked="" value="dev-first"');
    expect(markup).not.toContain('checked="" value="dev-second"');
    expect(markup).not.toContain("aria-pressed");
  });

  it("keeps the chosen watch selected when it is the second row", () => {
    const markup = renderToStaticMarkup(
      <WatchPicker devices={[FIRST, SECOND]} selectedId={SECOND.id} onSelect={() => {}} />,
    );

    expect(markup).toContain('checked="" value="dev-second"');
    expect(markup).not.toContain('checked="" value="dev-first"');
  });

  it("uses the whole row as the label and keeps the radio focusable", () => {
    const markup = renderToStaticMarkup(
      <WatchPicker devices={[FIRST]} selectedId={FIRST.id} onSelect={() => {}} />,
    );

    expect(markup).toContain('<fieldset class="watch-picker">');
    expect(markup).toMatch(/<label class="radio-card is-selected"><input type="radio"/);
    expect(markup).toContain('type="radio"');
  });

  it("shows the display name and saved pairing status, not identifiers", () => {
    const markup = render(LIVE, [FIRST, SECOND]);

    expect(markup).toContain(FIRST.name);
    expect(markup).toContain(SECOND.name);
    expect(markup).toContain("Paired");
    expect(markup).toContain("Not paired");
    expect(markup).not.toContain(FIRST.addressMasked);
    expect(markup).not.toContain(SECOND.addressMasked);
    expect(markup).not.toContain(FIRST.firmware);
    expect(markup).not.toContain("seen ");
  });

  it("resolves the current choice, then the first listed watch, as a stable fallback", () => {
    expect(resolveDevice([FIRST, SECOND], null)?.id).toBe("dev-first");
    expect(resolveDevice([FIRST, SECOND], SECOND.id)?.id).toBe("dev-second");
    expect(resolveDevice([FIRST, SECOND], "removed-watch")?.id).toBe("dev-first");
    expect(resolveDevice([], null)).toBeNull();
  });

  it("falls back to the model only when the display name is empty", () => {
    expect(deviceDisplayName({ ...FIRST, name: "" })).toBe("HUAWEI WATCH FIT 4");
    expect(deviceDisplayName({ ...FIRST, name: "  ", model: "" })).toBe("This watch");
  });
});

describe("Connect preflight", () => {
  it("puts the on-watch warning before the disabled primary Pair action", () => {
    const markup = render(LIVE, [FIRST]);
    const warning = markup.indexOf(
      "On the watch, accept the pairing confirmation and decline any reset or restore prompt.",
    );
    const pairAction = markup.indexOf(`>Pair ${FIRST.name}</button>`);

    expect(warning).toBeGreaterThan(-1);
    expect(pairAction).toBeGreaterThan(warning);
    expect(markup).toMatch(/<button[^>]*disabled[^>]*>Pair /);
    expect(markup.match(/btn btn-primary/g)).toHaveLength(1);
  });

  it("keeps the old step checklist and failure theories off the screen", () => {
    const markup = render(LIVE, [FIRST]);

    expect(markup).not.toContain("Open Huawei Health on the phone and disconnect this watch");
    expect(markup).not.toContain("What pairing does");
    expect(markup).not.toContain("If the pair fails");
    expect(markup).not.toContain("almost always one of three things");
  });

  it("marks only a saved verified credential as Paired", () => {
    const markup = render(LIVE, [FIRST, SECOND]);

    expect(markup).toContain("Not paired");
    expect(markup).toContain("Paired");
    expect(markup).toContain("macOS pairing alone does not let it read");
  });
});

describe("Connect first sync", () => {
  it("reads workouts and files as part of the first sync", () => {
    expect(FIRST_SYNC_AREAS).toEqual(DEFAULT_SYNC_AREAS);
    expect(FIRST_SYNC_AREAS).toContain("device");
    expect(FIRST_SYNC_AREAS).toContain("activity");
    expect(FIRST_SYNC_AREAS).toContain("sleep");
    expect(FIRST_SYNC_AREAS).toContain("workouts");
    // The TruSleep dictionary only arrives with the files area.
    expect(FIRST_SYNC_AREAS).toContain("files");
  });
});
