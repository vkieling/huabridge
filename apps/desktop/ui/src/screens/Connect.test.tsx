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

import type { AccountStatus, DemoStatus, DeviceSummary } from "../data/types";
import { keys } from "../lib/keys";
import { DEFAULT_SYNC_AREAS } from "../app-context";
import Connect, {
  ACCOUNT_BEFORE_PAIRING,
  FIRST_SYNC_AREAS,
  accountSourceNote,
  canPairWithAccount,
  PAIRING_WATCH_WARNING,
  PHONE_DISCONNECTED_LABEL,
  PairingSteps,
  RepairPairingBody,
  WatchPicker,
  deviceDisplayName,
  pairView,
  pairingPill,
  repairDialogOpen,
  repairRequested,
  resolveDevice,
  showsSavedPairing,
  withRepairRequest,
  withoutRepairRequest,
  type PairAttempt,
} from "./Connect";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const ACCOUNT: AccountStatus = {
  configured: true,
  masked: "•••••••••0123",
  source: "app",
  pairingsAffected: 0,
};
const NO_ACCOUNT: AccountStatus = {
  configured: false,
  masked: null,
  source: "none",
  pairingsAffected: 0,
};
const DEMO: DemoStatus = { enabled: true, label: "Simulator · demo data", directory: "/tmp/demo" };

const FIRST: DeviceSummary = {
  id: "dev-first",
  name: "HUAWEI WATCH FIT 4-EXAMPLE",
  model: "HUAWEI WATCH FIT 4",
  firmware: "20.0.0.99",
  addressMasked: "FF:EE:DD:CC:BB:AA",
  pairing: "unpaired",
  lastSeen: "2026-11-21T09:15:00+01:00",
};

const SECOND: DeviceSummary = {
  id: "dev-second",
  name: "HUAWEI WATCH FIT 4 (second)",
  model: "HUAWEI WATCH FIT 4",
  firmware: "20.0.0.52",
  addressMasked: "11:22:33:44:55:66",
  pairing: "paired",
  lastSeen: null,
};

const THIRD: DeviceSummary = {
  id: "dev-third",
  name: "HUAWEI WATCH FIT 4 (phone again)",
  model: "HUAWEI WATCH FIT 4",
  firmware: "SIM-1.0.0.1",
  addressMasked: "22:33:44:55:66:77",
  pairing: "attention",
  lastSeen: "2026-11-19T08:10:00+01:00",
};

function render(
  status: DemoStatus,
  devices: DeviceSummary[],
  path = "/connect",
  account: AccountStatus | null = ACCOUNT,
): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.demo, status);
  client.setQueryData(keys.devices, devices);
  if (account) client.setQueryData(keys.account, account);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <Connect />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function makeAttempt(overrides: Partial<PairAttempt> = {}): PairAttempt {
  return {
    deviceId: FIRST.id,
    progress: null,
    outcome: null,
    failure: null,
    running: false,
    ...overrides,
  };
}

describe("Connect demo offer", () => {
  it("offers the simulator when live and the list is empty", () => {
    const markup = render(LIVE, []);

    expect(markup).toContain("Choose a watch to pair");
    expect(markup).toContain("No paired watch found");
    expect(markup).toContain("Put the watch in pairing mode and check Bluetooth on this computer.");
    expect(markup).not.toContain("phone releases it");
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

  it("keeps no live pairing badge or repeated privacy footer", () => {
    const markup = render(LIVE, [FIRST]);

    expect(markup).not.toContain("Reads only");
    expect(markup).not.toContain("nothing is written to the watch");
    expect(markup).not.toContain("Bluetooth addresses, the account ID and health data");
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
    expect(markup).toContain("Choose the watch");
    expect(markup).toMatch(/<label class="radio-card is-selected"><input type="radio"/);
    expect(markup).toContain('type="radio"');
  });

  it("shows the display name and saved pairing status, not identifiers", () => {
    const markup = render(LIVE, [FIRST, SECOND, THIRD]);

    expect(markup).toContain(FIRST.name);
    expect(markup).toContain(SECOND.name);
    expect(markup).toContain(THIRD.name);
    expect(markup).toContain("Saved pairing");
    expect(markup).toContain("Pairing rejected");
    expect(markup).toContain("Not paired");
    expect(markup).not.toContain(FIRST.addressMasked);
    expect(markup).not.toContain(SECOND.addressMasked);
    expect(markup).not.toContain(FIRST.firmware);
    expect(markup).not.toContain("seen ");
  });

  it("labels the three pairing states and never says Connected", () => {
    expect(pairingPill("paired")).toEqual({ label: "Saved pairing", tone: "positive" });
    expect(pairingPill("attention")).toEqual({ label: "Pairing rejected", tone: "warning" });
    expect(pairingPill("unpaired")).toEqual({ label: "Not paired", tone: "neutral" });
    expect(pairingPill("pending").tone).toBe("neutral");

    const markup = renderToStaticMarkup(
      <WatchPicker devices={[FIRST, SECOND, THIRD]} selectedId={FIRST.id} onSelect={() => {}} />,
    );
    expect(markup).toContain("pill-positive");
    expect(markup).toContain("pill-warning");
    expect(markup).not.toContain("Connected");
  });

  it("resolves the current choice, then the first listed watch, as a stable fallback", () => {
    expect(resolveDevice([FIRST, SECOND], null)?.id).toBe("dev-first");
    expect(resolveDevice([FIRST, SECOND], SECOND.id)?.id).toBe("dev-second");
    expect(resolveDevice([SECOND, FIRST], FIRST.id)?.id).toBe("dev-first");
    expect(resolveDevice([FIRST, SECOND], "removed-watch")?.id).toBe("dev-first");
    expect(resolveDevice([SECOND], FIRST.id)?.id).toBe("dev-second");
    expect(resolveDevice([], null)).toBeNull();
  });

  it("uses a model or neutral label when the display name is missing or an address", () => {
    expect(deviceDisplayName({ ...FIRST, name: "" })).toBe("HUAWEI WATCH FIT 4");
    expect(deviceDisplayName({ ...FIRST, name: "AA:BB:CC:xx:xx:xx" })).toBe("HUAWEI WATCH FIT 4");
    expect(deviceDisplayName({ ...FIRST, name: "AA:BB:CC:DD:EE:FF", model: "Unknown" })).toBe("Huawei watch");
  });
});

describe("Connect pairing identity", () => {
  function attempt(overrides: Partial<PairAttempt> = {}): PairAttempt {
    return makeAttempt(overrides);
  }

  it("keeps a running attempt's progress off another effective choice", () => {
    const running = attempt({
      running: true,
      progress: {
        stage: "authenticating",
        fraction: 0.5,
        title: "Authenticating",
        detail: "Waiting for the watch to confirm.",
      },
    });

    const own = pairView(running, FIRST.id, FIRST.id);
    expect(own.active).toBe(running);
    expect(own.busy).toBe(true);
    expect(own.canPair).toBe(false);

    const refetched = pairView(running, SECOND.id, SECOND.id);
    expect(refetched.active).toBeNull();
    expect(refetched.busy).toBe(true);
    expect(refetched.canPair).toBe(false);
  });

  it("does not move a result or failure onto the newly selected watch", () => {
    const success = attempt({
      outcome: { ok: true, deviceName: FIRST.name, message: null },
    });
    const failed = attempt({
      outcome: { ok: false, deviceName: null, message: "The watch declined the pair." },
    });

    expect(pairView(success, SECOND.id, SECOND.id).success).toBeNull();
    expect(pairView(success, SECOND.id, SECOND.id).canPair).toBe(true);
    expect(pairView(success, FIRST.id, FIRST.id).success?.ok).toBe(true);
    expect(pairView(success, FIRST.id, FIRST.id).canPair).toBe(false);

    expect(pairView(failed, SECOND.id, SECOND.id).failureMessage).toBeNull();
    expect(pairView(failed, FIRST.id, FIRST.id).failureMessage).toBe(
      "The watch declined the pair.",
    );
  });

  it("keys confirmation to the effective watch", () => {
    expect(pairView(null, FIRST.id, FIRST.id).confirmed).toBe(true);
    expect(pairView(null, FIRST.id, FIRST.id).canPair).toBe(true);
    expect(pairView(null, FIRST.id, SECOND.id).confirmed).toBe(false);
    expect(pairView(null, FIRST.id, SECOND.id).canPair).toBe(false);
    expect(pairView(null, null, FIRST.id).confirmed).toBe(false);
  });

  it("leaves a fallback-first choice unconfirmed when the explicit choice disappears", () => {
    const fallback = resolveDevice([SECOND], FIRST.id);
    const success = attempt({
      outcome: { ok: true, deviceName: FIRST.name, message: null },
    });

    expect(fallback?.id).toBe(SECOND.id);
    expect(pairView(null, fallback?.id ?? null, FIRST.id).confirmed).toBe(false);
    expect(pairView(null, fallback?.id ?? null, FIRST.id).canPair).toBe(false);
    expect(pairView(success, fallback?.id ?? null, FIRST.id).success).toBeNull();
  });

  it("keeps an attempt on its watch across a reorder", () => {
    const reordered = resolveDevice([SECOND, FIRST], FIRST.id);
    const success = attempt({
      outcome: { ok: true, deviceName: FIRST.name, message: null },
    });

    expect(reordered?.id).toBe(FIRST.id);
    expect(pairView(success, reordered?.id ?? null, FIRST.id).success?.ok).toBe(true);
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

  it("explains a saved pairing without implying a connection", () => {
    const markup = render(LIVE, [FIRST, SECOND]);

    expect(markup).toContain("Not paired");
    expect(markup).toContain("Saved pairing");
    expect(markup).toContain(
      "means this computer has a credential for the watch. It does not mean the watch is connected.",
    );
  });
});

describe("Connect saved pairing", () => {
  it("settles a saved credential with Sync now, Pair again and Open device", () => {
    const markup = render(LIVE, [SECOND, FIRST]);

    expect(markup).not.toContain("Already paired");
    expect(markup).toContain(
      "This computer has a saved pairing for HUAWEI WATCH FIT 4 (second). It is not connected now.",
    );
    expect(markup).toMatch(/btn btn-primary[^>]*>Sync now<\/button>/);
    expect(markup).toMatch(/class="btn"[^>]*>Pair again…<\/button>/);
    expect(markup).not.toContain("btn-ghost");
    expect(markup).toContain('href="/device"');
    expect(markup).toContain(
      "Paired the watch with your phone again? The saved pairing may no longer work. Sync to check, or pair again.",
    );
    // No ready-to-click pairing action for a watch that still has a working credential.
    expect(markup).not.toContain(`Pair ${SECOND.name}</button>`);
    // The phone confirmation and the on-watch warning move into the dialog.
    expect(markup).not.toContain(PHONE_DISCONNECTED_LABEL);
    expect(markup).not.toContain(PAIRING_WATCH_WARNING);
    expect(markup).not.toContain(SECOND.addressMasked);
  });

  it("keeps the full preflight flow for an unpaired watch", () => {
    const markup = render(LIVE, [FIRST, SECOND]);

    expect(markup).toContain(`Pair ${FIRST.name}</button>`);
    expect(markup).toContain(PHONE_DISCONNECTED_LABEL);
    expect(markup).toContain(PAIRING_WATCH_WARNING);
    expect(markup).not.toContain("Already paired");
    expect(markup).not.toContain("Pair again…");
  });

  it("shows the ordinary pairing flow with a warning for a rejected pairing", () => {
    const markup = render(LIVE, [THIRD, FIRST]);

    expect(markup).toContain("Pairing rejected");
    expect(markup).toContain("The watch rejected the saved pairing.");
    expect(markup).toContain("Pair again to restore access.");
    expect(markup).toContain(PHONE_DISCONNECTED_LABEL);
    expect(markup).toContain(PAIRING_WATCH_WARNING);
    expect(markup).toContain(`Pair ${THIRD.name}</button>`);
    expect(markup).not.toContain("Already paired");
    expect(markup).not.toContain("It is not connected now.");
    expect(markup).not.toContain("Sync now");
    expect(markup).not.toContain("Pair again…");
  });

  it("opens the repair dialog for a saved pairing but not for a rejected one", () => {
    const requested = new URLSearchParams("repair=1");
    expect(repairDialogOpen(requested, SECOND, pairView(null, SECOND.id, null))).toBe(true);
    expect(repairDialogOpen(requested, THIRD, pairView(null, THIRD.id, null))).toBe(false);
    expect(repairDialogOpen(new URLSearchParams(), SECOND, pairView(null, SECOND.id, null))).toBe(
      false,
    );

    const rejected = render(LIVE, [THIRD], "/connect?repair=1");
    expect(rejected).toContain("The watch rejected the saved pairing.");
    expect(rejected).toContain(PHONE_DISCONNECTED_LABEL);
    expect(rejected).toContain(`Pair ${THIRD.name}</button>`);
  });

  it("switches the panel with the selected watch", () => {
    const devices = [FIRST, SECOND, THIRD];
    const unpaired = resolveDevice(devices, FIRST.id);
    const paired = resolveDevice(devices, SECOND.id);
    const rejected = resolveDevice(devices, THIRD.id);

    expect(showsSavedPairing(unpaired, pairView(null, unpaired?.id ?? null, null))).toBe(false);
    expect(showsSavedPairing(paired, pairView(null, paired?.id ?? null, null))).toBe(true);
    expect(showsSavedPairing(rejected, pairView(null, rejected?.id ?? null, null))).toBe(false);
  });

  it("keeps an attempt's flow on its own watch, paired or not", () => {
    const runningSecond = makeAttempt({ deviceId: SECOND.id, running: true });
    const successSecond = makeAttempt({
      deviceId: SECOND.id,
      outcome: { ok: true, deviceName: SECOND.name, message: null },
    });
    const paired = resolveDevice([FIRST, SECOND], SECOND.id);
    const unpaired = resolveDevice([FIRST, SECOND], FIRST.id);

    // A running or finished attempt for this watch keeps the ordinary progress and result view.
    expect(showsSavedPairing(paired, pairView(runningSecond, SECOND.id, null))).toBe(false);
    expect(showsSavedPairing(paired, pairView(successSecond, SECOND.id, null))).toBe(false);
    // An attempt for another watch never settles (or unsets) this row's panel.
    expect(showsSavedPairing(paired, pairView(runningSecond, FIRST.id, null))).toBe(true);
    expect(showsSavedPairing(unpaired, pairView(runningSecond, FIRST.id, null))).toBe(false);
  });

  it("derives and clears the repair request without losing other flags", () => {
    const requested = new URLSearchParams("mock=normal&repair=1");
    expect(repairRequested(requested)).toBe(true);

    const cleared = withoutRepairRequest(requested);
    expect(cleared?.get("repair")).toBeNull();
    expect(cleared?.get("mock")).toBe("normal");
    expect(repairRequested(cleared ?? new URLSearchParams())).toBe(false);

    expect(withoutRepairRequest(new URLSearchParams("mock=normal"))).toBeNull();
    expect(withoutRepairRequest(new URLSearchParams())).toBeNull();

    const added = withRepairRequest(new URLSearchParams("mock=normal"));
    expect(added.toString()).toBe("mock=normal&repair=1");
    expect(repairRequested(added)).toBe(true);
    expect(repairRequested(withRepairRequest(new URLSearchParams()))).toBe(true);
  });

  it("opens the repair dialog only when the stale notice asks for it", () => {
    expect(repairRequested(new URLSearchParams("repair=1"))).toBe(true);
    expect(repairRequested(new URLSearchParams("mock=normal&repair=1"))).toBe(true);
    expect(repairRequested(new URLSearchParams("repair=0"))).toBe(false);
    expect(repairRequested(new URLSearchParams("mock=normal"))).toBe(false);
    expect(repairRequested(new URLSearchParams())).toBe(false);
  });
});

describe("Connect repair dialog", () => {
  function repairBody(overrides: {
    confirmed: boolean;
    busy?: boolean;
    canConfirm: boolean;
    onConfirm?: () => void;
  }): string {
    return renderToStaticMarkup(
      <RepairPairingBody
        watchName={SECOND.name}
        confirmed={overrides.confirmed}
        busy={overrides.busy ?? false}
        canConfirm={overrides.canConfirm}
        onConfirmedChange={() => {}}
        onConfirm={overrides.onConfirm ?? (() => {})}
        onClose={() => {}}
      />,
    );
  }

  it("explains the replacement, the backup and when to use it", () => {
    const markup = repairBody({ confirmed: false, canConfirm: false });

    expect(markup).toContain(`Pairing again replaces the saved credential for ${SECOND.name}`);
    expect(markup).toContain("The old one is backed up first.");
    expect(markup).toContain(
      "Use this when a sync or upload reports that the watch rejected the saved pairing.",
    );
    expect(markup).not.toContain("after a reset");
    expect(markup).not.toContain("Huawei Health on the phone reconnected");
    expect(markup).toContain(PHONE_DISCONNECTED_LABEL);
    expect(markup).toContain(PAIRING_WATCH_WARNING);
    expect(markup).toContain("Cancel");
    expect(markup).not.toContain(SECOND.addressMasked);
  });

  it("requires the phone confirmation before the Pair again action can run", () => {
    const unchecked = repairBody({ confirmed: false, canConfirm: false });
    expect(unchecked).toMatch(/<button[^>]*disabled[^>]*>Pair again<\/button>/);
    expect(unchecked).not.toMatch(/<input[^>]*checked=""/);

    const checked = repairBody({ confirmed: true, canConfirm: true });
    expect(checked).toMatch(/<input[^>]*checked=""/);
    expect(checked).toMatch(/<button[^>]*>Pair again<\/button>/);
    expect(checked).not.toMatch(/<button[^>]*disabled[^>]*>Pair again<\/button>/);
  });

  it("cannot submit twice: one running or finished attempt blocks the same gate", () => {
    const idle = pairView(null, FIRST.id, FIRST.id);
    const running = pairView(makeAttempt({ running: true }), FIRST.id, FIRST.id);
    const success = pairView(
      makeAttempt({ outcome: { ok: true, deviceName: FIRST.name, message: null } }),
      FIRST.id,
      FIRST.id,
    );

    // The dialog passes `view.canPair` to its confirm button; the flow then re-checks the same
    // state plus a synchronous ref, so a second click in the same tick is ignored.
    expect(idle.canPair).toBe(true);
    expect(running.canPair).toBe(false);
    expect(success.canPair).toBe(false);
    expect(pairView(null, FIRST.id, null).canPair).toBe(false);
  });
});

describe("Connect first sync", () => {
  it("reads music, workouts and files as part of the first sync", () => {
    expect(FIRST_SYNC_AREAS).toEqual(DEFAULT_SYNC_AREAS);
    expect(FIRST_SYNC_AREAS).toContain("device");
    expect(FIRST_SYNC_AREAS).toContain("activity");
    expect(FIRST_SYNC_AREAS).toContain("sleep");
    expect(FIRST_SYNC_AREAS).toContain("workouts");
    // Music is read by the standard sync, so the Music screen has no scoped refresh of its own.
    expect(FIRST_SYNC_AREAS).toContain("music");
    // The TruSleep dictionary only arrives with the files area.
    expect(FIRST_SYNC_AREAS).toContain("files");
  });
});

describe("Connect Huawei account", () => {
  it("shows the masked account above the Pair action", () => {
    const markup = render(LIVE, [FIRST]);
    const line = markup.indexOf("Huawei account: <span class=\"mono\">•••••••••0123</span>");
    const pair = markup.indexOf(`>Pair ${FIRST.name}</button>`);

    expect(line).toBeGreaterThan(-1);
    expect(markup).toContain("(set in App settings)");
    expect(markup).toContain('href="/help/huawei-account"');
    expect(pair).toBeGreaterThan(line);
  });

  it("warns and disables Pair until an account is configured", () => {
    const markup = render(LIVE, [FIRST], "/connect", NO_ACCOUNT);

    expect(markup).toContain(ACCOUNT_BEFORE_PAIRING);
    expect(markup).toContain('href="/app-settings"');
    expect(markup).toMatch(/<button[^>]*disabled[^>]*>Pair /);

    const confirmed = pairView(null, FIRST.id, FIRST.id);
    expect(confirmed.canPair).toBe(true);
    expect(canPairWithAccount(confirmed, ACCOUNT)).toBe(true);
    expect(canPairWithAccount(confirmed, NO_ACCOUNT)).toBe(false);
    expect(canPairWithAccount(confirmed, undefined)).toBe(false);
  });

  it("names the source without claiming the app setting", () => {
    expect(accountSourceNote({ ...ACCOUNT, source: "app" })).toBe("set in App settings");
    expect(accountSourceNote({ ...ACCOUNT, source: "environment" })).toBe("from HUABRIDGE_USER_ID");
    expect(accountSourceNote({ ...ACCOUNT, source: "dotenv" })).toBe("from .env");
    expect(accountSourceNote(NO_ACCOUNT)).toBe("not set");
  });

  it("explains a credential from another account instead of a watch rejection", () => {
    const markup = render(LIVE, [{ ...THIRD, accountMismatch: true }]);

    expect(markup).toContain("Different account");
    expect(markup).toContain("made with a different Huawei account");
    expect(markup).toContain("Set the account ID it was paired with, or pair the watch again.");
    expect(markup).not.toContain("The watch rejected the saved pairing.");
  });
});

describe("PairingSteps", () => {
  it("marks earlier steps done and the reported stage current", () => {
    const markup = renderToStaticMarkup(<PairingSteps stage="connecting" />);

    expect(markup).toContain('class="pair-steps"');
    expect(markup.match(/data-state="done"/g)).toHaveLength(2);
    expect(markup.match(/data-state="current"/g)).toHaveLength(1);
    expect(markup).toContain('aria-current="step"');
    expect(markup).toContain("Connect</li>");
    expect(markup).toContain("Read the features");
  });

  it("renders nothing without a current stage", () => {
    expect(renderToStaticMarkup(<PairingSteps stage="failed" />)).toBe("");
    expect(renderToStaticMarkup(<PairingSteps stage="idle" />)).toBe("");
  });
});
